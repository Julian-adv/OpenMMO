use super::localization::{format_copper, localized};
use super::GameState;
use crate::types::{PlayerId, Position};
use onlinerpg_shared::meal::SAGES_BANQUET;

const ALDERMARK_INN: &str = "r-23_+74_2";

const BILL_RANGE_M: f32 = 2.5;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum InnVisit {
    Outside,
    Dining,
    Reminded,
}

impl GameState {
    pub(super) fn in_inn(&self, position: &Position, floor: i8) -> bool {
        floor == 0
            && self
                .passability_read()
                .get(ALDERMARK_INN)
                .is_some_and(|inn| inn.contains_building_floor(position.x, position.z, 0))
    }

    pub(crate) async fn restore_inn_bill(&self, id: &PlayerId, amount: i64, item: Option<&str>) {
        if let Some(data) = self.hunger.write().await.get_mut(id) {
            data.inn_bill = amount;
            data.inn_bill_item = Some(item.unwrap_or(SAGES_BANQUET).to_owned());
            data.inn_visit = InnVisit::Outside;
        }
    }

    pub(super) async fn remind_inn_guest(&self, id: &PlayerId, bill: i64) {
        let amount = format_copper(bill);
        let message = localized(
            "server.innDue",
            format!("Brigid: Please pay your last bill of {amount} before ordering again."),
        )
        .with_param("amount", amount);
        self.send_system_message(id, message).await;
    }

    pub(crate) async fn tick_inn_bills(&self) {
        use InnVisit::*;
        let chef_id = self.player_id_by_name("Brigid").await;
        let changes: Vec<_> = {
            let players = self.players.read().await;
            let hunger = self.hunger.read().await;
            let cache = self.passability_read();
            let Some(inn) = cache.get(ALDERMARK_INN) else {
                return;
            };
            // The double doors span metres 3–5 of the west wall.
            let entrance = Position {
                x: inn.house_origin_x,
                y: 0.,
                z: inn.house_origin_z + 4.,
            };
            let chef = chef_id
                .and_then(|id| players.get(&id))
                .filter(|p| p.is_official_npc && p.health > 0 && p.floor_level == 0);
            hunger
                .iter()
                .filter(|(_, d)| d.inn_bill > 0)
                .filter_map(|(id, d)| {
                    let p = players.get(id)?;
                    let inside = inn.contains_building_floor(p.position.x, p.position.z, 0);
                    let next = if !inside || p.floor_level < 0 {
                        Outside
                    } else if p.floor_level != 0 || p.health == 0 {
                        return None;
                    } else if d.inn_visit == Outside
                        || (d.inn_visit == Dining
                            && p.object_type.is_none()
                            && (p.position.dist_xz_sq(&entrance) <= BILL_RANGE_M.powi(2)
                                || chef.is_some_and(|c| {
                                    p.position.dist_xz_sq(&c.position) <= BILL_RANGE_M.powi(2)
                                })))
                    {
                        Reminded
                    } else {
                        return None;
                    };
                    (next != d.inn_visit).then_some((*id, d.inn_visit, next))
                })
                .collect()
        };
        if changes.is_empty() {
            return;
        }
        let mut reminders = Vec::new();
        {
            let mut hunger = self.hunger.write().await;
            for (id, previous, next) in changes {
                if let Some(data) = hunger
                    .get_mut(&id)
                    .filter(|d| d.inn_bill > 0 && d.inn_visit == previous)
                {
                    data.inn_visit = next;
                    if next == Reminded {
                        reminders.push((id, data.inn_bill, previous));
                    }
                }
            }
        }
        for (id, bill, previous) in reminders {
            if previous == Outside {
                self.remind_inn_guest(&id, bill).await;
            } else {
                let amount = format_copper(bill);
                let message = localized(
                    "server.innBill",
                    format!("Brigid: Your meal comes to {amount}. Please pay before you leave."),
                )
                .with_param("amount", amount);
                self.send_system_message(&id, message).await;
            }
        }
    }

    async fn at_inn_counter(&self, id: &PlayerId, chef: &PlayerId) -> bool {
        let inside = {
            let players = self.players.read().await;
            [id, chef].into_iter().all(|key| {
                players
                    .get(key)
                    .is_some_and(|p| p.health > 0 && self.in_inn(&p.position, p.floor_level))
            })
        };
        if !inside || self.at_registry_npc(id, chef, "chef").await.is_err() {
            self.send_system_message(
                id,
                localized(
                    "server.innOnly",
                    "Go to Brigid on the ground floor of the inn.",
                ),
            )
            .await;
            return false;
        }
        true
    }

    pub async fn view_inn_bill(&self, id: &PlayerId, chef: &PlayerId) {
        if !self.at_inn_counter(id, chef).await {
            return;
        }
        let (amount, item) = super::hunger::bill_for_save(&*self.hunger.read().await, id);
        if amount == 0 {
            self.send_system_message(
                id,
                localized("server.innClear", "Brigid: Your bill is clear."),
            )
            .await;
            return;
        }
        self.send_direct_message(
            id,
            onlinerpg_shared::ServerMessage::InnBill {
                npc_player_id: *chef,
                item_def_id: item.unwrap_or_else(|| SAGES_BANQUET.into()),
                amount,
            },
        )
        .await;
    }

    pub async fn pay_inn_bill(&self, id: &PlayerId, chef: &PlayerId) {
        if !self.at_inn_counter(id, chef).await {
            return;
        }
        let result = {
            let mut gold = self.player_gold.write().await;
            let mut hunger = self.hunger.write().await;
            let (Some(balance), Some(data)) = (gold.get_mut(id), hunger.get_mut(id)) else {
                return;
            };
            if data.inn_bill == 0 {
                Err(localized("server.innClear", "Brigid: Your bill is clear."))
            } else if *balance < data.inn_bill {
                Err(localized("server.insufficientGold", "Not enough gold"))
            } else {
                *balance -= data.inn_bill;
                Ok((
                    std::mem::take(&mut data.inn_bill),
                    data.inn_bill_item.take(),
                ))
            }
        };
        let (amount, item) = match result {
            Ok(amount) => amount,
            Err(msg) => return self.send_system_message(id, msg).await,
        };
        self.mark_dirty(id).await;
        self.send_gold_update(id).await;
        self.record_gold_sink(
            crate::metrics::GoldSink::ItemPurchase {
                item_def_id: item.unwrap_or_else(|| SAGES_BANQUET.into()),
            },
            1,
            amount,
        )
        .await;
        let amount = format_copper(amount);
        self.send_system_message(
            id,
            localized(
                "server.innPaid",
                format!("Brigid: That's {amount} paid. Safe travels!"),
            )
            .with_param("amount", amount),
        )
        .await;
    }
}
