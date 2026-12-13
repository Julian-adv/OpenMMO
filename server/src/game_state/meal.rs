//! Served meals: an inn maid sets a dish on the table in front of a seated
//! guest, or at the bedside of one lying down, who eats it in place
//! (doc/HUNGER.md, doc/INN_RECOVERY.md). Keyed by id, never persisted.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use onlinerpg_shared::furniture::{solid_occupancy, FurniturePlacement};
use onlinerpg_shared::meal::{
    is_servable, Meal, MealSlot, BED_TABLE_RADIUS_M, CHAIR_TABLE_RADIUS_M, ESTATE_NIGHTSTAND,
    MEAL_EDGE_INSET_M, MEAL_SERVICE_RADIUS_M, NIGHTSTAND, NIGHTSTAND_SURFACE_Y, TABLE_SURFACE_Y,
};
use onlinerpg_shared::{Player, PlayerId, ServerMessage};

use super::bed_rest::is_bed;
use super::passability::regions_around;
use super::player_interaction::placement_position;
use super::GameState;
use crate::types::Position;

/// How long a plate stays after its guest leaves the chair — the maid's walk
/// over to clear it, with margin.
const MEAL_LINGER: Duration = Duration::from_secs(90);
/// An untouched plate is cleared eventually even with the guest still seated.
const MEAL_MAX_AGE: Duration = Duration::from_secs(30 * 60);
/// The guest's broadcast position is where they stood when they took the
/// chair, so the chair placement must be about that close.
const CHAIR_NEAR_GUEST_M: f32 = 3.0;
/// A bed is long, so its origin can sit further from the lying guest.
pub(super) const BED_NEAR_GUEST_M: f32 = 3.5;

use super::localization::localized;
use onlinerpg_shared::maid::MAID_SOUP;
use onlinerpg_shared::meal::{CHAIR, SAGES_BANQUET, TABLE};
use onlinerpg_shared::respawn::AID_COT;

pub(super) struct InnOrder {
    id: u64,
    maid: PlayerId,
    chair: u32,
    expires: Instant,
}

pub(crate) struct MealEntry {
    pub meal: Meal,
    pub slot: MealSlot,
    pub expires_at: Instant,
}

fn is_inn_maid(official: bool, name: &str) -> bool {
    official && matches!(name, "Miriel" | "Cocoly")
}

fn banquet_waiting(meals: &HashMap<u64, MealEntry>, guest: PlayerId, chair: u32) -> bool {
    meals.values().any(|e| {
        e.meal.for_player == guest
            && e.meal.seat_object_id == chair
            && e.meal.item_def_id == SAGES_BANQUET
            && !e.meal.eaten
    })
}

/// Chairs, tables and nightstands by region, retained so a served plate can
/// be resolved to a table top or bedside server-side.
pub(crate) type DiningIndex = HashMap<(i32, i32), Vec<FurniturePlacement>>;

/// Sitting on the chair, or lying in the bed, `seat_object_id`.
fn using_seat(p: &Player, seat_object_id: u32, floor_level: i8) -> bool {
    p.object_type
        .as_deref()
        .is_some_and(|kind| kind == CHAIR || is_bed(kind))
        && p.object_id == Some(seat_object_id)
        && p.floor_level == floor_level
}

/// Using the seat a plate was served to: same id, same kind, same floor.
fn on_seat(p: &Player, meal: &Meal) -> bool {
    using_seat(p, meal.seat_object_id, meal.floor_level)
        && p.object_type.as_deref() == Some(meal.seat_kind.as_str())
}

/// The world point at `(lx, lz)` in a placement's local frame.
fn local_to_world(p: &FurniturePlacement, lx: f32, lz: f32) -> Position {
    let (s, c) = p.rotation_deg.to_radians().sin_cos();
    Position {
        x: p.x + lx * c + lz * s,
        y: p.y,
        z: p.z - lx * s + lz * c,
    }
}

/// Centre of a placement's footprint; its origin can sit at one end (beds).
fn footprint_centre(p: &FurniturePlacement) -> Position {
    solid_occupancy(&p.type_id).map_or_else(
        || placement_position(p),
        |occ| {
            local_to_world(
                p,
                (occ.min_x + occ.max_x) / 2.0,
                (occ.min_z + occ.max_z) / 2.0,
            )
        },
    )
}

/// The nearest placement within `radius` of `near`.
fn nearest_within<'a>(
    placements: impl Iterator<Item = &'a FurniturePlacement>,
    near: &Position,
    radius: f32,
) -> Option<&'a FurniturePlacement> {
    placements
        .map(|p| (p, placement_position(p).dist_xz_sq(near)))
        .filter(|(_, d)| *d <= radius * radius)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(p, _)| p)
}

/// Where a bedside dish goes: on the nearest nightstand top, or on the floor
/// beside the head of the bed when no nightstand is placed.
pub(crate) fn bedside_spot(
    bed: &FurniturePlacement,
    nightstand: Option<&FurniturePlacement>,
) -> (Position, f32) {
    if let Some(stand) = nightstand {
        let rotation =
            onlinerpg_shared::world::bearing_xz(bed.x - stand.x, bed.z - stand.z).unwrap_or(0.0);
        return (
            Position {
                x: stand.x,
                y: stand.y + NIGHTSTAND_SURFACE_Y,
                z: stand.z,
            },
            rotation,
        );
    }
    let head = local_to_world(bed, 0.0, -1.85);
    let beside = local_to_world(bed, 0.70, -1.85);
    let rotation =
        onlinerpg_shared::world::bearing_xz(head.x - beside.x, head.z - beside.z).unwrap_or(0.0);
    (beside, rotation)
}

/// Table-top point in front of `chair` on `table` for `slot`, and the yaw
/// facing the chair. The chair, shifted sideways for the slot, is mapped
/// into the table's local frame, clamped inside the edge, and mapped back —
/// so two chairs on one table get two spots, and a plate and a cup for one
/// chair sit side by side.
pub(crate) fn plate_spot(
    chair: &FurniturePlacement,
    table: &FurniturePlacement,
    slot: MealSlot,
) -> (Position, f32) {
    let occ = solid_occupancy(TABLE).expect("table footprint");
    let (s, c) = table.rotation_deg.to_radians().sin_cos();
    // The guest faces the table; their left is the forward vector turned
    // a quarter turn (rotation 0 faces +Z, so facing +Z puts left at +X).
    let (fx, fz) = {
        let (dx, dz) = (table.x - chair.x, table.z - chair.z);
        let len = (dx * dx + dz * dz).sqrt().max(1e-3);
        (dx / len, dz / len)
    };
    let lateral = slot.lateral_m();
    let dx = chair.x + fz * lateral - table.x;
    let dz = chair.z - fx * lateral - table.z;
    let lx = (dx * c - dz * s).clamp(occ.min_x + MEAL_EDGE_INSET_M, occ.max_x - MEAL_EDGE_INSET_M);
    let lz = (dx * s + dz * c).clamp(occ.min_z + MEAL_EDGE_INSET_M, occ.max_z - MEAL_EDGE_INSET_M);
    let mut spot = local_to_world(table, lx, lz);
    spot.y += TABLE_SURFACE_Y;
    let rotation =
        onlinerpg_shared::world::bearing_xz(chair.x - spot.x, chair.z - spot.z).unwrap_or(0.0);
    (spot, rotation)
}

impl GameState {
    pub(super) fn sync_dining(&self, rx: i32, rz: i32, placements: &[FurniturePlacement]) {
        let dining: Vec<FurniturePlacement> = placements
            .iter()
            .filter(|p| p.type_id == CHAIR || p.type_id == TABLE || p.type_id == NIGHTSTAND)
            .cloned()
            .collect();
        let mut index = self.dining.write().unwrap_or_else(|e| e.into_inner());
        if dining.is_empty() {
            index.remove(&(rx, rz));
        } else {
            index.insert((rx, rz), dining);
        }
    }

    /// The chair placement `chair_object_id` near the guest, and the table
    /// it belongs to. Ids are unique per region only, so both are found by
    /// proximity to a real position.
    fn resolve_table(
        &self,
        chair_object_id: u32,
        near: &Position,
        floor_level: i8,
    ) -> Option<(FurniturePlacement, FurniturePlacement)> {
        let floor = u8::try_from(floor_level).ok()?;
        let index = self.dining.read().unwrap_or_else(|e| e.into_inner());
        let nearby: Vec<&FurniturePlacement> = regions_around(near.x, near.z)
            .filter_map(|key| index.get(&key))
            .flatten()
            .filter(|p| p.floor_level == floor)
            .collect();
        let chair = nearest_within(
            nearby
                .iter()
                .copied()
                .filter(|p| p.type_id == CHAIR && p.id == chair_object_id),
            near,
            CHAIR_NEAR_GUEST_M,
        )?;
        let table = nearest_within(
            nearby.iter().copied().filter(|p| p.type_id == TABLE),
            &placement_position(chair),
            CHAIR_TABLE_RADIUS_M,
        )?;
        Some((chair.clone(), table.clone()))
    }

    /// The bed `bed_object_id` near the guest and the nightstand beside it,
    /// if any. Found by proximity like `resolve_table`.
    fn resolve_bedside(
        &self,
        bed_object_id: u32,
        near: &Position,
        floor_level: i8,
    ) -> Option<(FurniturePlacement, Option<FurniturePlacement>)> {
        let floor = u8::try_from(floor_level).ok()?;
        let bed = {
            let index = self.beds.read().unwrap_or_else(|e| e.into_inner());
            nearest_within(
                regions_around(near.x, near.z)
                    .filter_map(|key| index.get(&key))
                    .flatten()
                    .filter(|p| p.floor_level == floor && p.id == bed_object_id),
                near,
                BED_NEAR_GUEST_M,
            )?
            .clone()
        };
        let index = self.dining.read().unwrap_or_else(|e| e.into_inner());
        let nightstand = nearest_within(
            regions_around(bed.x, bed.z)
                .filter_map(|key| index.get(&key))
                .flatten()
                .filter(|p| p.floor_level == floor && p.type_id == NIGHTSTAND),
            &footprint_centre(&bed),
            BED_TABLE_RADIUS_M,
        )
        .cloned();
        Some((bed, nightstand))
    }

    async fn estate_nightstand_near(
        &self,
        cot: &onlinerpg_shared::estate_storage::EstateChest,
        bed: &FurniturePlacement,
    ) -> Option<FurniturePlacement> {
        let centre = footprint_centre(bed);
        let stand = {
            let chests = self.estate_chests.read().await;
            chests
                .around(&centre, BED_TABLE_RADIUS_M)
                .into_iter()
                .filter(|c| {
                    c.estate_id == cot.estate_id
                        && c.floor_level == cot.floor_level
                        && c.item_def_id == ESTATE_NIGHTSTAND
                })
                .min_by(|a, b| {
                    a.position
                        .dist_xz_sq(&centre)
                        .total_cmp(&b.position.dist_xz_sq(&centre))
                })
                .cloned()
        };
        stand.as_ref().map(super::estate_storage::placement)
    }

    pub async fn order_inn_meal(&self, guest: &PlayerId, maid: &PlayerId) {
        let seat = {
            let players = self.players.read().await;
            players
                .get(guest)
                .zip(players.get(maid))
                .and_then(|(p, m)| {
                    let chair = p.object_id?;
                    if p.health == 0
                        || m.health == 0
                        || p.is_official_npc
                        || !is_inn_maid(m.is_official_npc, &m.name)
                        || p.object_type.as_deref() != Some(CHAIR)
                        || !self.in_inn(&p.position, p.floor_level)
                        || !self.in_inn(&m.position, m.floor_level)
                    {
                        return None;
                    }
                    self.inn_table(chair, &p.position, p.floor_level)?;
                    Some((chair, p.name.clone()))
                })
        };
        let Some((chair, guest_name)) = seat else {
            self.send_system_message(
                guest,
                localized(
                    "server.innSeat",
                    "Sit at an inn table to order from a maid.",
                ),
            )
            .await;
            return;
        };
        if let Err(reason) = self.validate_trader(guest, maid).await {
            self.send_system_message(guest, reason).await;
            return;
        }
        let order_id = self.next_instance_id().await;
        let meals = self.meals.read().await;
        let mut hunger = self.hunger.write().await;
        let Some(data) = hunger.get_mut(guest) else {
            return;
        };
        if data.inn_bill > 0 {
            let bill = data.inn_bill;
            drop(hunger);
            drop(meals);
            self.remind_inn_guest(guest, bill).await;
            return;
        }
        let pending = data
            .inn_order
            .as_ref()
            .is_some_and(|order| order.chair == chair && order.expires > Instant::now());
        if pending || banquet_waiting(&meals, *guest, chair) {
            return;
        }
        data.inn_order = Some(InnOrder {
            id: order_id,
            chair,
            maid: *maid,
            expires: Instant::now() + Duration::from_secs(90),
        });
        drop(hunger);
        drop(meals);
        self.send_direct_message(
            maid,
            ServerMessage::InnMealOrdered {
                guest_id: *guest,
                guest_name,
                seat_object_id: chair,
                order_id,
            },
        )
        .await;
    }

    fn inn_table(
        &self,
        seat: u32,
        position: &Position,
        floor: i8,
    ) -> Option<(FurniturePlacement, FurniturePlacement)> {
        self.resolve_table(seat, position, floor)
            .filter(|(chair, table)| {
                self.in_inn(&placement_position(chair), floor)
                    && self.in_inn(&placement_position(table), floor)
            })
    }

    pub async fn deliver_inn_meal(&self, maid: &PlayerId, guest: PlayerId, order_id: u64) {
        let chair = {
            let hunger = self.hunger.read().await;
            let Some(order) = hunger
                .get(&guest)
                .and_then(|data| data.inn_order.as_ref())
                .filter(|o| o.id == order_id && o.maid == *maid && o.expires > Instant::now())
            else {
                return;
            };
            order.chair
        };
        self.serve_meal_for(maid, chair, SAGES_BANQUET, Some((guest, order_id)))
            .await;
    }

    /// An official NPC sets `item_def_id` in front of the guest on the chair
    /// or bed `seat_object_id`.
    pub async fn serve_meal(&self, player_id: &PlayerId, seat_object_id: u32, item_def_id: &str) {
        self.serve_meal_for(player_id, seat_object_id, item_def_id, None)
            .await;
    }

    async fn serve_meal_for(
        &self,
        player_id: &PlayerId,
        seat_object_id: u32,
        item_def_id: &str,
        order: Option<(PlayerId, u64)>,
    ) {
        let Some(def) = self.item_defs.get(item_def_id).filter(|d| {
            is_servable(
                item_def_id,
                d.category.as_deref(),
                d.world_model.as_deref(),
                d.nutrition,
                d.use_debuff.as_deref(),
            )
        }) else {
            self.send_system_message(
                player_id,
                format!("{item_def_id} is not a dish you can serve."),
            )
            .await;
            return;
        };
        let slot = MealSlot::for_category(def.category.as_deref());
        let Some((maid_name, maid_position, floor_level, official)) = ({
            let players = self.players.read().await;
            players
                .get(player_id)
                .map(|p| (p.name.clone(), p.position, p.floor_level, p.is_official_npc))
        }) else {
            return;
        };
        let near = self
            .players_within_position(&maid_position, floor_level, MEAL_SERVICE_RADIUS_M, None)
            .await;
        // Staff at their own meal serve the chair they sit on.
        let guest = {
            let players = self.players.read().await;
            players
                .get(player_id)
                .filter(|p| official && using_seat(p, seat_object_id, floor_level))
                .or_else(|| {
                    near.iter()
                        .filter_map(|(id, _)| players.get(id))
                        .find(|p| using_seat(p, seat_object_id, floor_level))
                })
                .map(|p| (p.id, p.name.clone(), p.position, p.object_type.clone()))
        };
        let Some((guest_id, guest_name, guest_position, seat_kind)) = guest else {
            let message = if official {
                "Nobody is on that chair or bed within reach — stand beside it first.".into()
            } else if item_def_id == MAID_SOUP {
                localized(
                    "server.maidStandBeside",
                    "Stand beside the guest's aid cot to set the soup down.",
                )
            } else {
                "Only the inn staff serve tables.".into()
            };
            self.send_system_message(player_id, message).await;
            return;
        };
        if order.is_some_and(|(id, _)| id != guest_id) {
            return;
        }
        let seat_kind = seat_kind.unwrap_or_default();
        if item_def_id == SAGES_BANQUET
            && (seat_kind != CHAIR
                || !is_inn_maid(official, &maid_name)
                || !self.in_inn(&maid_position, floor_level)
                || !self.in_inn(&guest_position, floor_level)
                || !self.hunger.read().await.contains_key(&guest_id))
        {
            self.send_system_message(
                player_id,
                "Only inn maids can serve Sage's Banquet to players seated at an inn table.",
            )
            .await;
            return;
        }
        // An estate's aid cot takes only the soup its maid carried from the pot.
        let estate_contract = if seat_kind == AID_COT {
            let Some(cot) = self
                .estate_chests
                .read()
                .await
                .get(i64::from(seat_object_id))
                .filter(|cot| cot.item_def_id == AID_COT && cot.floor_level == floor_level)
                .cloned()
            else {
                return;
            };
            if item_def_id != MAID_SOUP {
                let message = localized(
                    "server.maidCotSoupOnly",
                    "An aid cot takes only the soup from its estate's pot.",
                );
                self.send_system_message(player_id, message).await;
                return;
            }
            match self
                .maid_serves_cot(player_id, &guest_id, cot.estate_id)
                .await
            {
                Ok(contract) => Some((contract, cot)),
                Err(message) => {
                    self.send_system_message(player_id, message).await;
                    return;
                }
            }
        } else {
            if !official || item_def_id == MAID_SOUP {
                self.send_system_message(player_id, "Only the inn staff serve tables.")
                    .await;
                return;
            }
            None
        };
        let spot = match &estate_contract {
            Some((_, cot)) => {
                let bed = super::estate_storage::placement(cot);
                let stand = self.estate_nightstand_near(cot, &bed).await;
                Some(bedside_spot(&bed, stand.as_ref()))
            }
            None if seat_kind == CHAIR => (if item_def_id == SAGES_BANQUET {
                self.inn_table(seat_object_id, &guest_position, floor_level)
            } else {
                self.resolve_table(seat_object_id, &guest_position, floor_level)
            })
            .map(|(chair, table)| plate_spot(&chair, &table, slot)),
            None => self
                .resolve_bedside(seat_object_id, &guest_position, floor_level)
                .map(|(bed, stand)| bedside_spot(&bed, stand.as_ref())),
        };
        let Some((position, rotation)) = spot else {
            self.send_system_message(player_id, "There is nowhere by that seat to set a plate.")
                .await;
            return;
        };
        if estate_contract.is_some() && !self.take_one_maid_soup(player_id).await {
            let message = localized(
                "server.maidCarrySoup",
                "Carry a bowl from the estate's soup pot first.",
            );
            self.send_system_message(player_id, message).await;
            return;
        }
        let meal = Meal {
            id: self.next_instance_id().await,
            item_def_id: item_def_id.to_string(),
            seat_object_id,
            seat_kind: seat_kind.clone(),
            for_player: guest_id,
            position,
            rotation,
            floor_level,
            eaten: false,
        };

        // A second plate (or cup) for the same chair replaces the first.
        let replaced: Vec<Meal> = {
            let mut meals = self.meals.write().await;
            if estate_contract.is_none() {
                let bill = self
                    .hunger
                    .read()
                    .await
                    .get(&guest_id)
                    .map_or(0, |d| d.inn_bill);
                if bill > 0 {
                    drop(meals);
                    self.remind_inn_guest(&guest_id, bill).await;
                    self.send_system_message(
                        player_id,
                        format!(
                            "{guest_name} must pay Brigid first. Do not serve or retry until paid."
                        ),
                    )
                    .await;
                    return;
                }
            }
            if item_def_id == SAGES_BANQUET {
                if banquet_waiting(&meals, guest_id, seat_object_id) {
                    return;
                }
                let mut hunger = self.hunger.write().await;
                let Some(data) = hunger.get_mut(&guest_id) else {
                    return;
                };
                if order.is_some_and(|(_, id)| data.inn_order.as_ref().map(|o| o.id) != Some(id)) {
                    return;
                }
                data.inn_order = None;
            }
            let replaced = meals
                .extract_if(|_, e| {
                    e.slot == slot
                        && e.meal.seat_object_id == seat_object_id
                        && e.meal.floor_level == floor_level
                        && e.meal.position.dist_xz_sq(&position) <= CHAIR_TABLE_RADIUS_M.powi(2)
                })
                .map(|(_, e)| e.meal)
                .collect();
            meals.insert(
                meal.id,
                MealEntry {
                    meal: meal.clone(),
                    slot,
                    expires_at: Instant::now() + MEAL_MAX_AGE,
                },
            );
            replaced
        };
        for old in replaced {
            self.announce_meal_removed(&old).await;
        }
        self.publish_nearby(
            &meal.position,
            meal.floor_level,
            ServerMessage::MealPlaced { meal: meal.clone() },
            None,
        )
        .await;
        if item_def_id == SAGES_BANQUET {
            return;
        }
        let name = self.item_name(item_def_id);
        self.send_system_message(
            player_id,
            format!("You set the {name} down in front of {guest_name}."),
        )
        .await;
        self.send_system_message(
            &guest_id,
            format!("{maid_name} sets a {name} down in front of you."),
        )
        .await;
        if let Some((contract, _)) = estate_contract {
            self.maid_served(contract, &guest_id).await;
        }
    }

    pub async fn eat_meal(&self, player_id: &PlayerId, meal_id: u64) {
        if self
            .reject_if_defeated(player_id, "You can't eat while defeated")
            .await
        {
            return;
        }
        let Some(eater) = self.players.read().await.get(player_id).cloned() else {
            return;
        };
        let (meal, banquet) = {
            let mut meals = self.meals.write().await;
            let Some(e) = meals.get_mut(&meal_id) else {
                self.send_system_message(player_id, "That plate is gone.")
                    .await;
                return;
            };
            if !on_seat(&eater, &e.meal) {
                self.send_system_message(player_id, "Take the seat in front of the plate to eat.")
                    .await;
                return;
            }
            if e.meal.eaten {
                self.send_system_message(player_id, "You've already cleaned that plate.")
                    .await;
                return;
            }
            let banquet = if e.meal.item_def_id == SAGES_BANQUET {
                if e.meal.for_player != *player_id
                    || !self.in_inn(&eater.position, eater.floor_level)
                    || eater.position.dist_xz_sq(&e.meal.position) > MEAL_SERVICE_RADIUS_M.powi(2)
                {
                    return;
                }
                let Some(dish) = self.item_defs.get(SAGES_BANQUET) else {
                    return;
                };
                let (Some(price), Some(nutrition), Some(buff)) = (
                    dish.base_price.filter(|p| *p > 0),
                    dish.nutrition,
                    dish.use_debuff.as_deref(),
                ) else {
                    return;
                };
                Some((price, nutrition, buff))
            } else {
                None
            };
            if e.meal.seat_kind != AID_COT {
                let mut hunger = self.hunger.write().await;
                let bill = hunger.get(player_id).map_or(0, |data| data.inn_bill);
                if bill > 0 {
                    drop(hunger);
                    drop(meals);
                    self.remind_inn_guest(player_id, bill).await;
                    return;
                }
                if let Some((price, _, _)) = banquet {
                    let Some(data) = hunger.get_mut(player_id) else {
                        return;
                    };
                    data.inn_bill = price;
                    data.inn_visit = super::inn_bill::InnVisit::Dining;
                }
            }
            e.meal.eaten = true;
            (e.meal.clone(), banquet)
        };
        self.publish_nearby(
            &meal.position,
            meal.floor_level,
            ServerMessage::MealEaten { meal_id },
            None,
        )
        .await;
        if let Some((_, nutrition, buff)) = banquet {
            let (outcome, gained) = self.apply_eat(player_id, nutrition).await;
            self.settle_meal(player_id, outcome, gained).await;
            self.inflict_debuff(player_id, buff, None).await;
            return;
        }
        let name = self.item_name(&meal.item_def_id);
        let (amount, said, alcohol) = match self.item_defs.get(&meal.item_def_id) {
            Some(d) if MealSlot::for_category(d.category.as_deref()) == MealSlot::Drink => (
                d.nutrition.unwrap_or(0),
                format!("You drink the {name}."),
                d.alcohol,
            ),
            _ => (
                onlinerpg_shared::hunger::SATIATION_MAX,
                format!("You eat the {name}. You couldn't eat another bite."),
                None,
            ),
        };
        let (outcome, gained) = self.apply_eat(player_id, amount).await;
        self.send_system_message(player_id, said).await;
        self.settle_meal(player_id, outcome, gained).await;
        if let Some(units) = alcohol {
            self.apply_alcohol(player_id, units).await;
        }
        if let Some(minutes) = self.soup_minutes(&meal.item_def_id) {
            self.start_soup_buff(player_id, minutes).await;
        }
    }

    /// An official NPC takes a plate away.
    pub async fn clear_meal(&self, player_id: &PlayerId, meal_id: u64) {
        let Some((position, floor_level)) = ({
            let players = self.players.read().await;
            players
                .get(player_id)
                .filter(|p| p.is_official_npc)
                .map(|p| (p.position, p.floor_level))
        }) else {
            return;
        };
        let removed = {
            let mut meals = self.meals.write().await;
            let reachable = meals.get(&meal_id).is_some_and(|e| {
                e.meal.floor_level == floor_level
                    && e.meal.position.dist_xz_sq(&position)
                        <= MEAL_SERVICE_RADIUS_M * MEAL_SERVICE_RADIUS_M
            });
            reachable
                .then(|| meals.remove(&meal_id).map(|e| e.meal))
                .flatten()
        };
        match removed {
            Some(meal) => {
                self.announce_meal_removed(&meal).await;
                let name = self.item_name(&meal.item_def_id);
                self.send_system_message(player_id, format!("You clear the {name} away."))
                    .await;
            }
            None => {
                self.send_system_message(player_id, "No plate within reach to clear.")
                    .await;
            }
        }
    }

    /// A plate whose guest left the chair lingers for the maid, then goes;
    /// an untouched one goes on its own eventually.
    pub async fn tick_meals(&self) {
        let guests: Vec<(u64, PlayerId, u32, i8)> = {
            let meals = self.meals.read().await;
            if meals.is_empty() {
                return;
            }
            meals
                .values()
                .map(|e| {
                    (
                        e.meal.id,
                        e.meal.for_player,
                        e.meal.seat_object_id,
                        e.meal.floor_level,
                    )
                })
                .collect()
        };
        let left: Vec<u64> = {
            let players = self.players.read().await;
            guests
                .into_iter()
                .filter(|(_, pid, seat, floor)| {
                    !players
                        .get(pid)
                        .is_some_and(|p| using_seat(p, *seat, *floor))
                })
                .map(|(id, ..)| id)
                .collect()
        };
        let now = Instant::now();
        let expired: Vec<Meal> = {
            let mut meals = self.meals.write().await;
            // `min` is idempotent, so re-stamping on every absent tick is fine.
            for id in &left {
                if let Some(e) = meals.get_mut(id) {
                    e.expires_at = e.expires_at.min(now + MEAL_LINGER);
                }
            }
            meals
                .extract_if(|_, e| e.expires_at <= now)
                .map(|(_, e)| e.meal)
                .collect()
        };
        for meal in expired {
            self.announce_meal_removed(&meal).await;
        }
    }

    async fn announce_meal_removed(&self, meal: &Meal) {
        self.publish_nearby(
            &meal.position,
            meal.floor_level,
            ServerMessage::MealRemoved { meal_id: meal.id },
            None,
        )
        .await;
    }
}
