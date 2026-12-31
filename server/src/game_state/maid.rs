//! Estate maids (doc/MAID_HIRE.md): contracts signed at the hiring office,
//! shifts worked on the estate, soup carried from the estate's pot to its
//! aid cots, and the wage settled at each shift's end.

use std::collections::{HashMap, HashSet};

use onlinerpg_shared::inventory::{EquipSlot, ItemInstance, PlayerInventory};
use onlinerpg_shared::maid::{
    next_shift, shift_number, shift_of, shift_wage, MaidContractView, MaidDutyView, MaidEndReason,
    MaidOfferView, MaidPosting, MaidRosterEntry, MaidShift, MaidSpot, MaidUniformState,
    MaidWaitingGuest, UniformWardrobeItem, UniformWardrobeView, ABSENT_SHIFTS_END, INTRO_MAX_CHARS,
    LOST_UNIFORM_WAGE, MAID_MANAGER, MAID_RETURN_SCROLL, MAID_SOUP, MAX_DAYS, OFFICIAL_MAX_DAYS,
    SERVE_WINDOW_MS, SOUP_POT, UNIFORM_WARDROBE,
};
use onlinerpg_shared::respawn::{ShelterAccess, AID_COT};
use onlinerpg_terrain::land::plot_addr;
use tracing::{info, warn};

use crate::auth::{AuthService, MaidContractRow, MaidPay, MaidSettlement};
use crate::npc_defs::npc_defs;
use crate::types::{PlayerId, ServerMessage};

use super::inventory::draw_from_bag;
use super::land::plot_key;
use super::localization::{format_copper, localized, PlayerMessage};
use super::road_patrol::{is_registry_npc, NpcReach};
use super::{auth_db, GameState};

/// A guest on one of the estate's aid cots, owed soup by `deadline_ms`.
#[derive(Clone, Debug)]
struct WaitingGuest {
    player_id: PlayerId,
    name: String,
    cot_id: i64,
    deadline_ms: u64,
    /// Which death's soup: the guest's eat-by time when first seen.
    eat_by_ms: u64,
    called_ms: u64,
}

#[derive(Clone)]
pub(crate) struct MaidContract {
    pub row: MaidContractRow,
    plots: HashSet<(i32, i32, u8)>,
    waiting: Vec<WaitingGuest>,
    last_duty: Option<MaidDutyView>,
    /// Shift progress not yet saved.
    dirty: bool,
    /// An official maid's post as last sent to her agent.
    posted: Option<MaidPosting>,
    /// When she was last carried to the estate.
    dispatched_ms: u64,
}

impl MaidContract {
    fn new(row: MaidContractRow, plots: HashSet<(i32, i32, u8)>) -> Self {
        Self {
            row,
            plots,
            waiting: Vec::new(),
            last_duty: None,
            dirty: false,
            posted: None,
            dispatched_ms: 0,
        }
    }

    fn guest_calls(&mut self, now_ms: u64, layout_changed: bool) -> Vec<ServerMessage> {
        let mut calls = Vec::new();
        for guest in &mut self.waiting {
            if guest.called_ms != 0 && !layout_changed && now_ms < guest.called_ms + 60_000 {
                continue;
            }
            guest.called_ms = now_ms;
            calls.push(ServerMessage::SickBedGuest {
                player_id: guest.player_id,
                name: guest.name.clone(),
                bed_id: guest.cot_id as u32,
                estate_id: Some(self.row.estate_id),
            });
        }
        calls
    }

    fn covers(&self, shift: i64) -> bool {
        shift >= self.row.first_shift
            && shift <= self.row.last_shift()
            && shift_of(shift) == self.row.maid_shift()
    }

    fn on_shift(&self, now_shift: i64) -> bool {
        self.row.cur_shift == now_shift && self.covers(now_shift)
    }

    fn pending_uniform_return(&self, now_shift: i64) -> bool {
        !self.row.official
            && self.row.cur_shift >= self.row.first_shift
            && self.row.cur_shift < now_shift
            && self.row.settled_through < self.row.cur_shift
            && self.row.clocked_in
            && self.row.has_uniform()
    }
}

/// Guarded by `maid_office`, a leaf: no other lock is taken while it is held.
#[derive(Default)]
pub(crate) struct MaidOfficeState {
    loaded: bool,
    contracts: HashMap<i64, MaidContract>,
    /// Guests this estate's soup is not for: (guest, cot, the death's
    /// eat-by time). Never added to a shift.
    refused: HashSet<(PlayerId, i64, u64)>,
    /// Guests already told the maid is off shift or the estate has no pot;
    /// they still join the shift when it starts.
    told: HashSet<(PlayerId, i64, u64)>,
    /// Guests already brought this death's soup: (guest, eat-by time).
    served: HashSet<(PlayerId, u64)>,
}

/// An owed guest lying on an aid cot.
struct CotGuest {
    player_id: PlayerId,
    name: String,
    cot_id: i64,
    estate_id: i64,
    shelter: ShelterAccess,
    eat_by_ms: u64,
}

const MAID_CLEAR_ITEMS: [(&str, u32); 2] = [(MAID_SOUP, 0), (MAID_RETURN_SCROLL, 0)];

fn surface_plot(player: &crate::types::Player) -> Option<(i32, i32, u8)> {
    (player.health > 0 && player.floor_level >= 0)
        .then(|| plot_key(plot_addr(player.position.x, player.position.z)))
}

fn on_estate(plots: &HashSet<(i32, i32, u8)>, player: &crate::types::Player) -> bool {
    surface_plot(player).is_some_and(|plot| plots.contains(&plot))
}

/// The office's refusals, translated.
fn maid_refusal(reason: &'static str) -> PlayerMessage {
    let code = match reason {
        "Claim a homestead before hiring a maid." => "server.maidNeedEstate",
        "Pay the estate's overdue tax before hiring a maid." => "server.maidOverdue",
        "That maid is no longer on the roster." => "server.maidGone",
        "You cannot hire a character of your own account." => "server.maidOwnAccount",
        "That maid is already hired, or your estate already has a maid for that shift." => {
            "server.maidBusy"
        }
        "She has only just come back from your estate. Hire her again tomorrow." => {
            "server.maidRehireLater"
        }
        "Your estate's tax account does not hold the wages for those days." => "server.maidNoFunds",
        _ => return reason.into(),
    };
    localized(code, reason)
}

fn official_maid_names() -> Vec<String> {
    npc_defs()
        .npcs()
        .filter(|(_, def)| def.maid_office.as_deref() == Some("maid"))
        .map(|(name, _)| name.to_string())
        .collect()
}

impl GameState {
    async fn load_maid_office(&self, auth: &AuthService) -> bool {
        if self.maid_office.lock().await.loaded {
            return true;
        }
        let auth_copy = auth.clone();
        let rows = match auth_db(move || auth_copy.active_maid_contracts()).await {
            Ok(rows) => rows,
            Err(error) => {
                warn!(%error, "Failed to load maid contracts");
                return false;
            }
        };
        let mut contracts = HashMap::new();
        for row in rows {
            let plots = self.load_estate_plots(row.estate_id, auth).await;
            contracts.insert(row.id, MaidContract::new(row, plots));
        }
        let mut office = self.maid_office.lock().await;
        if !office.loaded {
            office.contracts = contracts;
            office.loaded = true;
        }
        true
    }

    async fn load_estate_plots(
        &self,
        estate_id: i64,
        auth: &AuthService,
    ) -> HashSet<(i32, i32, u8)> {
        let auth = auth.clone();
        auth_db(move || auth.maid_estate_plots(estate_id))
            .await
            .map(|plots| plots.into_iter().collect())
            .unwrap_or_else(|error| {
                warn!(%error, estate_id, "Failed to load estate plots for a maid");
                HashSet::new()
            })
    }

    async fn save_maid_shift(&self, row: MaidContractRow, auth: &AuthService) {
        let auth = auth.clone();
        if let Err(error) = auth_db(move || auth.save_maid_shift(&row)).await {
            warn!(%error, "Failed to save a maid's shift");
        }
    }

    /// Owed guests lying on aid cots, wherever they are.
    async fn cot_guests(&self) -> Vec<CotGuest> {
        let owed: Vec<(PlayerId, u64)> = self
            .xp_recovery
            .read()
            .await
            .iter()
            .filter(|(_, pending)| pending.banked_xp > 0 && pending.eat_by_ms > 0)
            .map(|(id, pending)| (*id, pending.eat_by_ms))
            .collect();
        if owed.is_empty() {
            return Vec::new();
        }
        let lying: Vec<(PlayerId, String, i64, u64)> = {
            let players = self.players.read().await;
            owed.iter()
                .filter_map(|(id, eat_by)| {
                    let player = players.get(id)?;
                    let cot = player.object_id?;
                    (player.health > 0 && player.object_type.as_deref() == Some(AID_COT))
                        .then(|| (*id, player.name.clone(), i64::from(cot), *eat_by))
                })
                .collect()
        };
        let chests = self.estate_chests.read().await;
        lying
            .into_iter()
            .filter_map(|(player_id, name, cot_id, eat_by_ms)| {
                let cot = chests
                    .get(cot_id)
                    .filter(|cot| cot.item_def_id == AID_COT)?;
                Some(CotGuest {
                    player_id,
                    name,
                    cot_id,
                    estate_id: cot.estate_id,
                    shelter: cot.shelter.unwrap_or_default(),
                    eat_by_ms,
                })
            })
            .collect()
    }

    /// Whether `guest` may have this estate's soup: whoever may wake on its
    /// aid cots (doc/RESPAWN_POINT.md 공개 설정).
    async fn may_have_estate_soup(
        &self,
        guest: &PlayerId,
        estate_id: i64,
        shelter: ShelterAccess,
        auth: &AuthService,
    ) -> bool {
        if shelter == ShelterAccess::Public {
            return true;
        }
        let own = self.own_shelters(guest.character_id(), auth).await;
        own.estate.is_some_and(|site| site.estate_id == estate_id)
            || own
                .family_seat
                .is_some_and(|site| site.estate_id == estate_id)
    }

    async fn estate_has_soup_pot(&self, estate_id: i64) -> bool {
        self.estate_chests
            .read()
            .await
            .all()
            .any(|chest| chest.estate_id == estate_id && chest.item_def_id == SOUP_POT)
    }

    /// Every few seconds: start and settle shifts, clock maids in, follow the
    /// guests on aid cots and the soup carried to them.
    pub async fn tick_maid_shifts(&self, auth: &AuthService) {
        if !self.load_maid_office(auth).await {
            return;
        }
        let ids: Vec<i64> = self
            .maid_office
            .lock()
            .await
            .contracts
            .keys()
            .copied()
            .collect();
        if ids.is_empty() {
            self.estate_chests.write().await.take_layout_changes();
            return;
        }
        let now_shift = shift_number(self.game_minutes_now());
        let now_ms = Self::now_ms();
        for id in ids {
            self.advance_maid_contract(id, now_shift, auth).await;
        }
        self.save_dirty_maid_shifts(auth).await;
        let no_pot_calls = self.follow_cot_guests(now_shift, now_ms, auth).await;
        self.tidy_maid_soup(now_shift).await;
        self.send_maid_duties(now_shift, now_ms).await;
        self.post_official_maids(now_shift, now_ms).await;
        for (maid, call) in no_pot_calls {
            self.send_direct_message(&maid, call).await;
        }
    }

    async fn maid_posting(&self, contract: &MaidContract) -> MaidPosting {
        self.maid_posting_with_rugs(contract, false).await.0
    }

    async fn maid_posting_with_rugs(
        &self,
        contract: &MaidContract,
        collect_rugs: bool,
    ) -> (MaidPosting, Vec<(crate::types::Position, f32, i8)>) {
        let chests = self.estate_chests.read().await;
        let spot = |chest: &onlinerpg_shared::estate_storage::EstateChest| MaidSpot {
            id: chest.id,
            position: chest.position,
            rotation_deg: chest.rotation_deg,
            floor_level: chest.floor_level,
        };
        let mut pot: Option<MaidSpot> = None;
        let mut cots = Vec::new();
        let mut rug_refs = Vec::new();
        for chest in chests
            .all()
            .filter(|chest| chest.estate_id == contract.row.estate_id)
        {
            match chest.item_def_id.as_str() {
                SOUP_POT if pot.as_ref().is_none_or(|p| chest.id < p.id) => pot = Some(spot(chest)),
                AID_COT => cots.push(spot(chest)),
                crate::auth::ESTATE_RETURN_RUG if collect_rugs => rug_refs.push(chest),
                _ => {}
            }
        }
        cots.sort_unstable_by_key(|cot| cot.id);
        rug_refs.sort_unstable_by_key(|chest| chest.id);
        let rugs = rug_refs
            .into_iter()
            .map(|chest| (chest.position, chest.rotation_deg, chest.floor_level))
            .collect();
        (
            MaidPosting {
                contract_id: contract.row.id,
                estate_name: contract.row.estate_name.clone(),
                shift: contract.row.maid_shift(),
                pot,
                cots,
            },
            rugs,
        )
    }

    async fn post_official_maids(&self, now_shift: i64, now_ms: u64) {
        let changed_layouts = self.estate_chests.write().await.take_layout_changes();
        let contracts: Vec<MaidContract> = {
            let office = self.maid_office.lock().await;
            office
                .contracts
                .values()
                .filter(|c| c.row.official)
                .cloned()
                .collect()
        };
        for contract in contracts {
            let maid = PlayerId::of_character(contract.row.maid_character_id);
            let away = match self.players.read().await.get(&maid) {
                Some(player) => player.health > 0 && !on_estate(&contract.plots, player),
                None => continue,
            };
            let carry = away && now_ms >= contract.dispatched_ms + 30_000;
            let layout_changed = changed_layouts.contains(&contract.row.estate_id);
            if carry || layout_changed || contract.posted.is_none() {
                self.refresh_maid_post(&contract, maid, carry, now_ms).await;
            }
            if contract.waiting.is_empty() {
                continue;
            }
            let calls = {
                let mut office = self.maid_office.lock().await;
                let Some(live) = office
                    .contracts
                    .get_mut(&contract.row.id)
                    .filter(|c| c.on_shift(now_shift))
                else {
                    continue;
                };
                live.guest_calls(now_ms, layout_changed)
            };
            for call in calls {
                self.send_direct_message(&maid, call).await;
            }
        }
    }

    async fn refresh_maid_post(
        &self,
        contract: &MaidContract,
        maid: PlayerId,
        carry: bool,
        now_ms: u64,
    ) {
        let (posting, rugs) = self.maid_posting_with_rugs(contract, carry).await;
        if contract.posted.as_ref() != Some(&posting) {
            self.send_direct_message(
                &maid,
                ServerMessage::MaidPosting {
                    posting: Some(posting.clone()),
                },
            )
            .await;
        }
        let anchor_plot = carry
            .then(|| {
                posting
                    .pot
                    .as_ref()
                    .or_else(|| posting.cots.first())
                    .map(|spot| plot_key(plot_addr(spot.position.x, spot.position.z)))
            })
            .flatten();
        {
            let mut office = self.maid_office.lock().await;
            let Some(live) = office.contracts.get_mut(&contract.row.id) else {
                return;
            };
            live.posted = Some(posting);
            if carry {
                live.dispatched_ms = now_ms;
            }
        }
        if !carry {
            return;
        }
        let mut plots: Vec<_> = contract.plots.iter().copied().collect();
        plots.sort_unstable_by_key(|&plot| (Some(plot) != anchor_plot, plot));
        if let Some((arrival, rotation, floor_level)) =
            self.estate_arrival_destination(&plots, &rugs).await
        {
            info!(maid = %contract.row.maid_name, estate = contract.row.estate_id, "official maid sent to her estate");
            self.teleport_player_with_effects(&maid, arrival, rotation, floor_level)
                .await;
        }
    }

    /// An official maid back from her estate returns to the office.
    async fn recall_official_maid(&self, row: &MaidContractRow) {
        let maid = PlayerId::of_character(row.maid_character_id);
        self.send_direct_message(&maid, ServerMessage::MaidPosting { posting: None })
            .await;
        let home = self
            .npc_schedules
            .read()
            .expect("npc schedules lock poisoned")
            .get(&row.maid_name)
            .and_then(|entries| entries.first().cloned());
        let (Some(home), true) = (home, self.players.read().await.contains_key(&maid)) else {
            return;
        };
        let position = crate::types::Position {
            x: home.pos[0],
            y: home.pos[1],
            z: home.pos[2],
        };
        self.teleport_player_with_effects(
            &maid,
            position,
            home.rotation.to_radians(),
            i8::try_from(home.floor_level).unwrap_or(0),
        )
        .await;
    }

    /// Settle finished shifts, start the one due, clock the maid in, and end
    /// the contract when its days are worked or she keeps not coming.
    async fn advance_maid_contract(&self, id: i64, now_shift: i64, auth: &AuthService) {
        loop {
            let due = {
                let office = self.maid_office.lock().await;
                let Some(contract) = office.contracts.get(&id) else {
                    return;
                };
                let next = (contract.row.settled_through + 2).max(contract.row.first_shift);
                if !(next < now_shift && next <= contract.row.last_shift()) {
                    None
                } else if next == contract.row.cur_shift
                    && !contract.row.official
                    && contract.row.has_uniform()
                {
                    if contract.row.clocked_in && now_shift < next + 2 {
                        None
                    } else {
                        Some((
                            next,
                            contract.row.clocked_in,
                            true,
                            PlayerId::of_character(contract.row.maid_character_id),
                        ))
                    }
                } else {
                    Some((
                        next,
                        false,
                        false,
                        PlayerId::of_character(contract.row.maid_character_id),
                    ))
                }
            };
            let Some((shift, overdue_uniform, reclaim_uniform, maid_id)) = due else {
                break;
            };
            if reclaim_uniform {
                self.reclaim_contract_uniforms_and_sync(id, &maid_id, auth)
                    .await;
            }
            if !self
                .settle_maid_contract_shift(id, shift, overdue_uniform, auth)
                .await
            {
                return;
            }
        }
        let ended = {
            let office = self.maid_office.lock().await;
            office.contracts.get(&id).and_then(|contract| {
                if contract.row.settled_through >= contract.row.last_shift() {
                    Some(MaidEndReason::Completed)
                } else if contract.row.absent_streak >= ABSENT_SHIFTS_END {
                    Some(MaidEndReason::Absent)
                } else {
                    None
                }
            })
        };
        if let Some(reason) = ended {
            self.end_maid_contract(id, reason, auth).await;
            return;
        }
        let starts = {
            let office = self.maid_office.lock().await;
            office
                .contracts
                .get(&id)
                .filter(|contract| {
                    contract.covers(now_shift) && contract.row.cur_shift != now_shift
                })
                .map(|contract| (contract.row.estate_id, contract.row.official))
        };
        if let Some((estate_id, official)) = starts {
            let plots = self.load_estate_plots(estate_id, auth).await;
            let has_wardrobe = !official
                && self
                    .estate_chests
                    .read()
                    .await
                    .all()
                    .any(|c| c.estate_id == estate_id && c.item_def_id == UNIFORM_WARDROBE);
            let uniform_slots = if !has_wardrobe {
                Vec::new()
            } else {
                let auth_copy = auth.clone();
                auth_db(move || auth_copy.estate_wardrobe_slots(estate_id))
                    .await
                    .unwrap_or_default()
            };
            let row = {
                let mut office = self.maid_office.lock().await;
                office.contracts.get_mut(&id).map(|contract| {
                    contract.plots = plots;
                    contract.waiting.clear();
                    contract.row.cur_shift = now_shift;
                    contract.row.clocked_in = false;
                    contract.row.guests = 0;
                    contract.row.served = 0;
                    contract.row.set_uniform_slots(&uniform_slots);
                    contract.row.clone()
                })
            };
            if let Some(row) = row {
                info!(
                    contract = row.id,
                    estate = row.estate_id,
                    maid = %row.maid_name,
                    shift = now_shift,
                    uniform = %row.shift_uniform_slots,
                    "maid shift began"
                );
                self.save_maid_shift(row, auth).await;
            }
        }
        let clock_in = {
            let office = self.maid_office.lock().await;
            office
                .contracts
                .get(&id)
                .filter(|contract| {
                    contract.on_shift(now_shift)
                        && !contract.row.clocked_in
                        && (contract.row.official || !contract.row.has_uniform())
                })
                .map(|contract| (contract.row.maid_character_id, contract.plots.clone()))
        };
        if let Some((maid, plots)) = clock_in {
            let arrived = self
                .players
                .read()
                .await
                .get(&PlayerId::of_character(maid))
                .is_some_and(|player| on_estate(&plots, player));
            if arrived {
                let row = {
                    let mut office = self.maid_office.lock().await;
                    office.contracts.get_mut(&id).map(|contract| {
                        contract.row.clocked_in = true;
                        contract.row.clone()
                    })
                };
                if let Some(row) = row {
                    info!(contract = row.id, maid = %row.maid_name, "maid clocked in");
                    self.save_maid_shift(row, auth).await;
                }
            }
        }
    }

    /// Whether the maid is at work right now: clocked in, in the world and
    /// on the estate.
    async fn maid_at_work(&self, contract: &MaidContract) -> bool {
        contract.row.clocked_in
            && self
                .players
                .read()
                .await
                .get(&PlayerId::of_character(contract.row.maid_character_id))
                .is_some_and(|player| on_estate(&contract.plots, player))
    }

    /// Pay one finished shift. False when it could not be saved yet.
    async fn settle_maid_contract_shift(
        &self,
        id: i64,
        shift: i64,
        cap_unreturned: bool,
        auth: &AuthService,
    ) -> bool {
        let snapshot = {
            let office = self.maid_office.lock().await;
            office.contracts.get(&id).map(|contract| {
                (
                    contract.row.clone(),
                    contract.row.cur_shift == shift,
                    contract.waiting.clone(),
                    contract.plots.clone(),
                )
            })
        };
        let Some((row, live, waiting, plots)) = snapshot else {
            return false;
        };
        let (clocked_in, mut guests, served) = if live {
            (row.clocked_in, row.guests, row.served)
        } else {
            (false, 0, 0)
        };
        // Guests still waiting as the shift ends count only if she was away.
        if live && !waiting.is_empty() {
            let present = clocked_in
                && self
                    .players
                    .read()
                    .await
                    .get(&PlayerId::of_character(row.maid_character_id))
                    .is_some_and(|player| on_estate(&plots, player));
            if !present {
                guests += waiting.len() as u32;
            }
        }
        let raw_wage = shift_wage(row.official, clocked_in, guests, served);
        let wage = if cap_unreturned {
            raw_wage.min(LOST_UNIFORM_WAGE)
        } else {
            raw_wage
        };
        let settlement = MaidSettlement {
            contract_id: id,
            shift,
            clocked_in,
            guests,
            served,
            wage,
        };
        let maid = PlayerId::of_character(row.maid_character_id);
        let paid = if row.official {
            let auth = auth.clone();
            let settlement = settlement.clone();
            auth_db(move || auth.settle_maid_shift(&settlement, MaidPay::Burn)).await
        } else {
            self.pay_maid_wage(&maid, &settlement, auth).await
        };
        let paid = match paid {
            Ok(paid) => paid,
            Err(error) => {
                warn!(%error, contract = id, "Failed to settle a maid's shift; will retry");
                return false;
            }
        };
        {
            let mut office = self.maid_office.lock().await;
            if let Some(contract) = office.contracts.get_mut(&id) {
                let row = &mut contract.row;
                row.settled_through = shift;
                if paid {
                    row.escrow -= settlement.wage;
                    row.paid_total += settlement.wage;
                    row.guests_total += guests;
                    row.served_total += served;
                    if clocked_in {
                        row.shifts_done += 1;
                        row.absent_streak = 0;
                    } else {
                        row.shifts_absent += 1;
                        row.absent_streak += 1;
                    }
                }
                if live {
                    row.clocked_in = false;
                    row.guests = 0;
                    row.served = 0;
                    row.shift_uniform_slots.clear();
                    contract.waiting.clear();
                }
            }
        }
        if paid {
            info!(
                contract = id,
                estate = row.estate_id,
                maid = %row.maid_name,
                official = row.official,
                served,
                guests,
                clocked_in,
                wage = settlement.wage,
                "maid shift settled"
            );
            if !row.official && settlement.wage > 0 {
                let message = localized(
                    "server.maidPaid",
                    format!(
                        "Your shift at {} is over. Served {served} of {guests}: you are paid {}.",
                        row.estate_name,
                        format_copper(settlement.wage)
                    ),
                )
                .with_param("estate", row.estate_name.clone())
                .with_param("served", served.to_string())
                .with_param("guests", guests.to_string())
                .with_param("amount", settlement.wage.to_string());
                self.send_system_message(&maid, message).await;
            }
        }
        true
    }

    /// A player maid's wage: into her save if she is in the world, else
    /// straight into her row. The session lock keeps a login from reading
    /// the row in between.
    async fn pay_maid_wage(
        &self,
        maid: &PlayerId,
        settlement: &MaidSettlement,
        auth: &AuthService,
    ) -> Result<bool, crate::auth::AuthError> {
        let wage = settlement.wage;
        let _sessions = self.character_session_lock.lock().await;
        let online = self.players.read().await.contains_key(maid);
        if online && wage > 0 {
            let auth = auth.clone();
            let settlement = settlement.clone();
            let outcome = self
                .estate_gold_write(maid, 0, wage, move |mut character, rows| {
                    character.gold += wage;
                    let paid = auth.settle_maid_shift(
                        &settlement,
                        MaidPay::Online(Box::new((character, rows))),
                    )?;
                    Ok(if paid { Ok(true) } else { Err("settled") })
                })
                .await;
            return Ok(match outcome {
                Ok(paid) => paid,
                Err("settled") => false,
                Err(reason) => {
                    return Err(crate::auth::AuthError::Database(reason.to_string()));
                }
            });
        }
        let _persistence = self.persistence_lock.lock().await;
        let auth = auth.clone();
        let settlement = settlement.clone();
        auth_db(move || auth.settle_maid_shift(&settlement, MaidPay::Offline)).await
    }

    async fn end_maid_contract(&self, id: i64, reason: MaidEndReason, auth: &AuthService) {
        if let Some(row) = self.close_maid_contract(id, reason, auth).await {
            if row.official {
                self.recall_official_maid(&row).await;
            }
        }
    }

    /// Ends the contract but leaves an official maid where she stands.
    async fn close_maid_contract(
        &self,
        id: i64,
        reason: MaidEndReason,
        auth: &AuthService,
    ) -> Option<MaidContractRow> {
        let auth_copy = auth.clone();
        let refund = match auth_db(move || auth_copy.end_maid_contract(id, reason)).await {
            Ok(refund) => refund.unwrap_or(0),
            Err(error) => {
                warn!(%error, contract = id, "Failed to end a maid contract");
                return None;
            }
        };
        let row = self.maid_office.lock().await.contracts.remove(&id)?.row;
        info!(
            contract = id,
            estate = row.estate_id,
            maid = %row.maid_name,
            reason = reason.code(),
            refund,
            "maid contract ended"
        );
        let maid = PlayerId::of_character(row.maid_character_id);
        if !row.official {
            self.reclaim_contract_uniforms_and_sync(id, &maid, auth)
                .await;
        }
        self.remove_maid_items(&maid, &MAID_CLEAR_ITEMS).await;
        self.send_direct_message(
            &maid,
            ServerMessage::UniformWardrobeState {
                state: None,
                error: None,
            },
        )
        .await;
        self.send_direct_message(&maid, ServerMessage::MaidDuty { duty: None })
            .await;
        let (code, text) = match reason {
            MaidEndReason::Completed => (
                "server.maidContractDone",
                "Your contract at {estate} is over.",
            ),
            MaidEndReason::OwnerEnded => (
                "server.maidContractEndedByOwner",
                "The owner of {estate} ended your contract.",
            ),
            MaidEndReason::MaidQuit => {
                ("server.maidContractQuit", "You left your post at {estate}.")
            }
            MaidEndReason::Absent => (
                "server.maidContractAbsent",
                "You missed three shifts at {estate} in a row, so the contract has ended.",
            ),
            MaidEndReason::Foreclosed => (
                "server.maidContractForeclosed",
                "{estate} was foreclosed, so your contract has ended.",
            ),
        };
        let note = |code: &str, text: &str| {
            localized(code, text.replace("{estate}", &row.estate_name))
                .with_param("estate", row.estate_name.clone())
                .with_param("maid", row.maid_name.clone())
        };
        if !row.official {
            self.send_system_message(&maid, note(code, text)).await;
        }
        let owner_text = format!(
            "{}'s contract at {{estate}} has ended. The unpaid wages, {}, are back in the tax account.",
            row.maid_name,
            format_copper(refund)
        );
        if let Some(owner) = self.online_account_character(&row.owner_account).await {
            let message = note("server.maidContractEndedOwner", &owner_text)
                .with_param("amount", refund.to_string());
            self.send_system_message(&owner, message).await;
        }
        Some(row)
    }

    /// The account's character in the world now, if any.
    async fn online_account_character(&self, account: &str) -> Option<PlayerId> {
        self.account_sessions
            .read()
            .await
            .get(&account.to_ascii_lowercase())?
            .player_id
    }

    /// The account a character plays under.
    async fn account_name_of(&self, player_id: &PlayerId, auth: &AuthService) -> Option<String> {
        let character_id = player_id.character_id();
        let auth = auth.clone();
        auth_db(move || auth.character_account(character_id))
            .await
            .ok()
            .flatten()
    }

    /// Register eligible guests and remove those who left or ran out of time.
    async fn follow_cot_guests(
        &self,
        now_shift: i64,
        now_ms: u64,
        auth: &AuthService,
    ) -> Vec<(PlayerId, ServerMessage)> {
        let guests = self.cot_guests().await;
        let mut no_pot_calls = Vec::new();
        // New guests: whoever may have the soup joins the shift's list.
        {
            let mut office = self.maid_office.lock().await;
            office.refused.retain(|key| key.2 > now_ms);
            office.told.retain(|key| key.2 > now_ms);
            office.served.retain(|key| key.1 > now_ms);
        }
        for guest in &guests {
            let key = (guest.player_id, guest.cot_id, guest.eat_by_ms);
            let (on_shift, hired, known, refused, told) = {
                let office = self.maid_office.lock().await;
                let contract = office.contracts.values().find(|contract| {
                    contract.row.estate_id == guest.estate_id && contract.on_shift(now_shift)
                });
                let hired = contract.is_some()
                    || office
                        .contracts
                        .values()
                        .any(|contract| contract.row.estate_id == guest.estate_id);
                let known = contract.is_some_and(|contract| {
                    contract
                        .waiting
                        .iter()
                        .any(|w| w.player_id == guest.player_id && w.eat_by_ms == guest.eat_by_ms)
                });
                (
                    contract.map(|c| c.row.id),
                    hired,
                    known || office.served.contains(&(guest.player_id, guest.eat_by_ms)),
                    office.refused.contains(&key),
                    office.told.contains(&key),
                )
            };
            if known || refused || !hired {
                continue;
            }
            // A told guest already passed this check.
            if !told
                && !self
                    .may_have_estate_soup(&guest.player_id, guest.estate_id, guest.shelter, auth)
                    .await
            {
                self.maid_office.lock().await.refused.insert(key);
                continue;
            }
            if told && on_shift.is_none() {
                continue;
            }
            let has_pot = self.estate_has_soup_pot(guest.estate_id).await;
            if on_shift.is_none() || !has_pot {
                if !told {
                    let message = if !has_pot {
                        localized(
                            "server.maidNoPot",
                            "This estate has no soup pot, so its maid has no soup to bring. Eat the inn's soup within ten minutes of waking to win back your loss.",
                        )
                    } else {
                        localized(
                            "server.maidOffShift",
                            "This estate's maid is not on shift now. Eat the inn's soup within ten minutes of waking to win back your loss.",
                        )
                    };
                    let official_maid = {
                        let mut office = self.maid_office.lock().await;
                        office.told.insert(key);
                        if !has_pot {
                            on_shift
                                .and_then(|cid| office.contracts.get(&cid))
                                .filter(|c| c.row.official)
                                .map(|c| PlayerId::of_character(c.row.maid_character_id))
                        } else {
                            None
                        }
                    };
                    self.send_system_message(&guest.player_id, message).await;
                    if let Some(maid) = official_maid {
                        no_pot_calls.push((
                            maid,
                            ServerMessage::SickBedGuest {
                                player_id: guest.player_id,
                                name: guest.name.clone(),
                                bed_id: guest.cot_id as u32,
                                estate_id: Some(guest.estate_id),
                            },
                        ));
                    }
                }
                continue;
            }
            let Some(contract_id) = on_shift else {
                continue;
            };
            let maid = {
                let mut office = self.maid_office.lock().await;
                office.contracts.get_mut(&contract_id).map(|contract| {
                    contract.waiting.push(WaitingGuest {
                        player_id: guest.player_id,
                        name: guest.name.clone(),
                        cot_id: guest.cot_id,
                        deadline_ms: now_ms + SERVE_WINDOW_MS,
                        eat_by_ms: guest.eat_by_ms,
                        called_ms: 0,
                    });
                    (
                        contract.row.maid_character_id,
                        contract.row.official,
                        contract.row.maid_name.clone(),
                    )
                })
            };
            if let Some((maid, official, maid_name)) = maid {
                info!(contract = contract_id, guest = %guest.name, maid = %maid_name, "maid guest arrived");
                if !official {
                    let message = localized(
                        "server.maidGuestArrived",
                        format!("{} is lying on an aid cot. Bring soup from the pot within five minutes.", guest.name),
                    )
                    .with_param("name", guest.name.clone());
                    self.send_system_message(&PlayerId::of_character(maid), message)
                        .await;
                }
            }
        }
        // Waiting guests who left, were fed elsewhere, or ran out of time.
        let snapshot: Vec<(i64, MaidContract)> = {
            let office = self.maid_office.lock().await;
            office
                .contracts
                .iter()
                .filter(|(_, contract)| !contract.waiting.is_empty())
                .map(|(id, contract)| (*id, contract.clone()))
                .collect()
        };
        for (id, contract) in snapshot {
            let at_work = self.maid_at_work(&contract).await;
            let mut missed = Vec::new();
            let mut gone = Vec::new();
            for guest in &contract.waiting {
                let still_there = guests.iter().any(|g| {
                    g.player_id == guest.player_id
                        && g.cot_id == guest.cot_id
                        && g.eat_by_ms == guest.eat_by_ms
                });
                if now_ms >= guest.deadline_ms || (!still_there && !at_work) {
                    missed.push(guest.player_id);
                } else if !still_there {
                    gone.push(guest.player_id);
                }
            }
            if missed.is_empty() && gone.is_empty() {
                continue;
            }
            let row = {
                let mut office = self.maid_office.lock().await;
                office.contracts.get_mut(&id).map(|live| {
                    live.waiting
                        .retain(|g| !missed.contains(&g.player_id) && !gone.contains(&g.player_id));
                    live.row.guests += missed.len() as u32;
                    live.row.clone()
                })
            };
            let Some(row) = row else {
                continue;
            };
            for guest in &missed {
                info!(contract = id, maid = %row.maid_name, guest = %guest, "maid guest missed");
            }
            if !missed.is_empty() {
                self.save_maid_shift(row, auth).await;
            }
        }
        no_pot_calls
    }

    /// Soup a maid may hold: one per guest still waiting for hers, and none
    /// off shift or off the estate.
    async fn maid_soup_allowance(&self, contract: &MaidContract, now_shift: i64) -> u32 {
        if !contract.on_shift(now_shift) || !self.maid_at_work(contract).await {
            return 0;
        }
        let placed = self
            .meals
            .read()
            .await
            .values()
            .filter(|entry| {
                !entry.meal.eaten
                    && entry.meal.item_def_id == MAID_SOUP
                    && contract
                        .waiting
                        .iter()
                        .any(|g| g.player_id == entry.meal.for_player)
            })
            .count();
        (contract.waiting.len().saturating_sub(placed)) as u32
    }

    fn maid_item_count(
        inventory: &onlinerpg_shared::inventory::PlayerInventory,
        item_def_id: &str,
    ) -> u32 {
        inventory
            .bag
            .iter()
            .filter(|item| item.item_def_id == item_def_id)
            .map(|item| item.quantity)
            .sum()
    }

    fn maid_soup_count(inventory: &onlinerpg_shared::inventory::PlayerInventory) -> u32 {
        Self::maid_item_count(inventory, MAID_SOUP)
    }

    async fn remove_maid_items(&self, maid: &PlayerId, limits: &[(&str, u32)]) {
        let excess = {
            let inventories = self.inventories.read().await;
            let Some(inventory) = inventories.get(maid) else {
                return;
            };
            limits
                .iter()
                .any(|&(kind, keep)| Self::maid_item_count(inventory, kind) > keep)
        };
        if !excess {
            return;
        }
        let snapshot = {
            let mut inventories = self.inventories.write().await;
            let Some(inventory) = inventories.get_mut(maid) else {
                return;
            };
            let mut changed = false;
            for &(kind, keep) in limits {
                let held = Self::maid_item_count(inventory, kind);
                if held > keep {
                    draw_from_bag(&mut inventory.bag, kind, held - keep, true);
                    changed = true;
                }
            }
            if !changed {
                return;
            }
            inventory.clone()
        };
        self.mark_inventory_dirty(maid).await;
        self.send_inventory_snapshot(maid, snapshot).await;
    }

    /// Soup leaves a maid's bag when her shift ends or she leaves the estate,
    /// and never outnumbers the guests waiting for it.
    async fn tidy_maid_soup(&self, now_shift: i64) {
        let maids: Vec<(i64, PlayerId)> = {
            let office = self.maid_office.lock().await;
            office
                .contracts
                .values()
                .filter(|c| !c.row.official)
                .map(|c| (c.row.id, PlayerId::of_character(c.row.maid_character_id)))
                .collect()
        };
        for (id, maid) in maids {
            let held = self
                .inventories
                .read()
                .await
                .get(&maid)
                .map_or(0, Self::maid_soup_count);
            if held == 0 {
                continue;
            }
            let Some(contract) = self.maid_office.lock().await.contracts.get(&id).cloned() else {
                continue;
            };
            let keep = self.maid_soup_allowance(&contract, now_shift).await;
            self.remove_maid_items(&maid, &[(MAID_SOUP, keep)]).await;
        }
    }

    fn uniform_state(
        &self,
        contract: &MaidContract,
        now_shift: i64,
        inventory: Option<&PlayerInventory>,
    ) -> MaidUniformState {
        if contract.row.official || !contract.row.has_uniform() {
            return MaidUniformState::None;
        }
        if contract.pending_uniform_return(now_shift) {
            return MaidUniformState::NeedReturn;
        }
        if !contract.on_shift(now_shift) {
            return MaidUniformState::None;
        }
        let Some(inv) = inventory else {
            return MaidUniformState::NeedDraw;
        };
        let required = contract.row.uniform_slots();
        let all_worn = required
            .iter()
            .all(|slot| inv.equipped.get(slot).is_some_and(|item| item.lent));
        if all_worn {
            return MaidUniformState::Worn;
        }
        let held = self.held_lent_slots(inv);
        if required.iter().all(|slot| held.contains(slot)) {
            MaidUniformState::NeedWear
        } else {
            MaidUniformState::NeedDraw
        }
    }

    fn duty_view(
        contract: &MaidContract,
        now_shift: i64,
        now_ms: u64,
        at_estate: bool,
        uniform: MaidUniformState,
    ) -> MaidDutyView {
        let active = contract.on_shift(now_shift);
        MaidDutyView {
            contract_id: contract.row.id,
            estate_id: contract.row.estate_id,
            estate_name: contract.row.estate_name.clone(),
            shift: contract.row.maid_shift(),
            on_shift: active,
            on_estate: at_estate,
            clocked_in: active && contract.row.clocked_in,
            uniform,
            guests: if active { contract.row.guests } else { 0 },
            served: if active { contract.row.served } else { 0 },
            waiting: if active {
                contract
                    .waiting
                    .iter()
                    .map(|g| MaidWaitingGuest {
                        player_id: g.player_id,
                        name: g.name.clone(),
                        cot_id: g.cot_id,
                        secs_left: (g.deadline_ms.saturating_sub(now_ms) / 1000) as u32,
                    })
                    .collect()
            } else {
                Vec::new()
            },
        }
    }

    fn duty_matches(
        prev: &MaidDutyView,
        contract: &MaidContract,
        now_shift: i64,
        at_estate: bool,
        uniform: MaidUniformState,
    ) -> bool {
        let active = contract.on_shift(now_shift);
        prev.on_shift == active
            && prev.on_estate == at_estate
            && prev.clocked_in == (active && contract.row.clocked_in)
            && prev.uniform == uniform
            && prev.guests == if active { contract.row.guests } else { 0 }
            && prev.served == if active { contract.row.served } else { 0 }
            && if active {
                prev.waiting
                    .iter()
                    .map(|w| w.player_id)
                    .eq(contract.waiting.iter().map(|g| g.player_id))
            } else {
                prev.waiting.is_empty()
            }
    }

    fn uniform_state_for_slots(
        &self,
        required: &[EquipSlot],
        inv: Option<&PlayerInventory>,
    ) -> MaidUniformState {
        let Some(inv) = inv else {
            return MaidUniformState::NeedDraw;
        };
        if required
            .iter()
            .all(|slot| inv.equipped.get(slot).is_some_and(|item| item.lent))
        {
            return MaidUniformState::Worn;
        }
        let held = self.held_lent_slots(inv);
        if required.iter().all(|slot| held.contains(slot)) {
            MaidUniformState::NeedWear
        } else {
            MaidUniformState::NeedDraw
        }
    }

    async fn send_maid_duty_now(&self, contract_id: i64) {
        let now_shift = shift_number(self.game_minutes_now());
        let target = {
            let office = self.maid_office.lock().await;
            office
                .contracts
                .get(&contract_id)
                .filter(|c| !c.row.official)
                .map(|c| {
                    let needed = if c.on_shift(now_shift) && c.row.has_uniform() {
                        Some(c.row.uniform_slots())
                    } else {
                        None
                    };
                    (PlayerId::of_character(c.row.maid_character_id), needed)
                })
        };
        let Some((maid, needed_slots)) = target else {
            return;
        };
        let plot = {
            let players = self.players.read().await;
            let Some(player) = players.get(&maid) else {
                return;
            };
            surface_plot(player)
        };
        let computed_uniform = if let Some(required) = needed_slots {
            let inventories = self.inventories.read().await;
            Some(self.uniform_state_for_slots(&required, inventories.get(&maid)))
        } else {
            None
        };
        let now_ms = Self::now_ms();
        let duty = {
            let mut office = self.maid_office.lock().await;
            let Some(contract) = office.contracts.get_mut(&contract_id) else {
                return;
            };
            let at_estate = plot.is_some_and(|p| contract.plots.contains(&p));
            let uniform =
                computed_uniform.unwrap_or_else(|| self.uniform_state(contract, now_shift, None));
            let view = Self::duty_view(contract, now_shift, now_ms, at_estate, uniform);
            contract.last_duty = Some(view.clone());
            view
        };
        self.send_direct_message(&maid, ServerMessage::MaidDuty { duty: Some(duty) })
            .await;
    }

    /// Tell player maids how their contract goes, when it changed.
    async fn send_maid_duties(&self, now_shift: i64, now_ms: u64) {
        let tracked: Vec<(i64, PlayerId, Option<Vec<EquipSlot>>)> = {
            let office = self.maid_office.lock().await;
            office
                .contracts
                .values()
                .filter(|c| !c.row.official)
                .map(|c| {
                    let needed = if c.on_shift(now_shift) && c.row.has_uniform() {
                        Some(c.row.uniform_slots())
                    } else {
                        None
                    };
                    (
                        c.row.id,
                        PlayerId::of_character(c.row.maid_character_id),
                        needed,
                    )
                })
                .collect()
        };
        if tracked.is_empty() {
            return;
        }
        let presence: Vec<_> = {
            let players = self.players.read().await;
            tracked
                .into_iter()
                .filter_map(|(id, maid, needed)| {
                    players
                        .get(&maid)
                        .map(|p| (id, maid, surface_plot(p), needed))
                })
                .collect()
        };
        if presence.is_empty() {
            return;
        }
        let uniforms: HashMap<i64, MaidUniformState> =
            if presence.iter().any(|(_, _, _, needed)| needed.is_some()) {
                let inventories = self.inventories.read().await;
                presence
                    .iter()
                    .filter_map(|(id, maid, _, needed)| {
                        needed.as_ref().map(|required| {
                            (
                                *id,
                                self.uniform_state_for_slots(required, inventories.get(maid)),
                            )
                        })
                    })
                    .collect()
            } else {
                HashMap::new()
            };
        let mut sends = Vec::new();
        {
            let mut office = self.maid_office.lock().await;
            for (id, maid, plot, _) in presence {
                let Some(contract) = office.contracts.get_mut(&id) else {
                    continue;
                };
                let at_estate = plot.is_some_and(|p| contract.plots.contains(&p));
                let uniform = uniforms
                    .get(&id)
                    .copied()
                    .unwrap_or_else(|| self.uniform_state(contract, now_shift, None));
                let unchanged = contract.last_duty.as_ref().is_some_and(|prev| {
                    Self::duty_matches(prev, contract, now_shift, at_estate, uniform)
                });
                if !unchanged {
                    let duty = Self::duty_view(contract, now_shift, now_ms, at_estate, uniform);
                    contract.last_duty = Some(duty.clone());
                    sends.push((maid, duty));
                }
            }
        }
        for (maid, duty) in sends {
            self.send_direct_message(&maid, ServerMessage::MaidDuty { duty: Some(duty) })
                .await;
        }
    }

    /// On login: the maid's chip again, and an official maid's post at once
    /// so her agent walks to it instead of to the office.
    pub async fn resend_maid_duty(&self, player_id: &PlayerId) {
        let found = {
            let mut office = self.maid_office.lock().await;
            office
                .contracts
                .values_mut()
                .find(|c| c.row.maid_character_id == player_id.character_id())
                .map(|contract| {
                    contract.last_duty = None;
                    contract.posted = None;
                    contract.dispatched_ms = 0;
                    (
                        contract.row.id,
                        contract.row.official.then(|| contract.clone()),
                    )
                })
        };
        let Some((contract_id, official)) = found else {
            self.remove_maid_items(player_id, &MAID_CLEAR_ITEMS).await;
            return;
        };
        let Some(contract) = official else {
            self.send_maid_duty_now(contract_id).await;
            return;
        };
        let posting = self.maid_posting(&contract).await;
        self.send_direct_message(
            player_id,
            ServerMessage::MaidPosting {
                posting: Some(posting.clone()),
            },
        )
        .await;
        if let Some(live) = self
            .maid_office
            .lock()
            .await
            .contracts
            .get_mut(&contract.row.id)
        {
            live.posted = Some(posting);
        }
    }

    /// A maid on shift ladles a bowl from her estate's pot.
    pub async fn take_maid_soup(&self, player_id: &PlayerId, furniture_id: i64) {
        let pot = match self.reachable_furniture(player_id, furniture_id).await {
            Ok(pot) if pot.item_def_id == SOUP_POT => pot,
            Ok(_) => return,
            Err(reason) => {
                self.send_system_message(player_id, reason).await;
                return;
            }
        };
        let now_shift = shift_number(self.game_minutes_now());
        let contract = {
            let office = self.maid_office.lock().await;
            office
                .contracts
                .values()
                .find(|c| {
                    c.row.maid_character_id == player_id.character_id()
                        && c.row.estate_id == pot.estate_id
                })
                .cloned()
        };
        let Some(contract) = contract.filter(|c| c.on_shift(now_shift)) else {
            let message = localized(
                "server.maidPotNotYours",
                "Only this estate's maid, on her shift, ladles soup from the pot.",
            );
            self.send_system_message(player_id, message).await;
            return;
        };
        if !contract.row.official && contract.row.has_uniform() {
            let worn = {
                let inventories = self.inventories.read().await;
                self.uniform_state(&contract, now_shift, inventories.get(player_id))
                    == MaidUniformState::Worn
            };
            if !worn {
                let message = localized(
                    "server.maidWearUniform",
                    "Put on the full uniform from the wardrobe before ladling soup.",
                );
                self.send_system_message(player_id, message).await;
                return;
            }
        }
        let allowance = self.maid_soup_allowance(&contract, now_shift).await;
        let held = self
            .inventories
            .read()
            .await
            .get(player_id)
            .map_or(0, Self::maid_soup_count);
        if held >= allowance {
            let message = localized(
                "server.maidPotNoGuest",
                "Nobody on the aid cots is waiting for soup.",
            );
            self.send_system_message(player_id, message).await;
            return;
        }
        if let Err(error) = self.give_items(player_id, MAID_SOUP, 1).await {
            warn!(%error, "Failed to hand a maid her soup");
            return;
        }
        let message = localized(
            "server.maidSoupTaken",
            "You ladle a bowl of hearty soup. Set it by the guest's aid cot.",
        );
        self.send_system_message(player_id, message).await;
    }

    /// May `maid` set soup by the aid cot `cot_id` for `guest`? Returns the
    /// contract when the cot is on her estate, she is on shift there and the
    /// guest is one she is waited on by.
    pub(super) async fn maid_serves_cot(
        &self,
        maid: &PlayerId,
        guest: &PlayerId,
        estate_id: i64,
    ) -> Result<i64, PlayerMessage> {
        let now_shift = shift_number(self.game_minutes_now());
        let office = self.maid_office.lock().await;
        let contract = office
            .contracts
            .values()
            .find(|c| {
                c.row.maid_character_id == maid.character_id()
                    && c.row.estate_id == estate_id
                    && c.on_shift(now_shift)
            })
            .ok_or_else(|| {
                localized(
                    "server.maidNotOnShift",
                    "Only this estate's maid, on her shift, serves its aid cots.",
                )
            })?;
        if maid == guest || !contract.waiting.iter().any(|g| g.player_id == *guest) {
            return Err(localized(
                "server.maidNotAGuest",
                "That guest is not waiting for this estate's soup.",
            ));
        }
        Ok(contract.row.id)
    }

    /// The soup is by the guest's cot: one guest served in time. Saved on
    /// the next shift tick.
    pub(super) async fn maid_served(&self, contract_id: i64, guest: &PlayerId) {
        let mut office = self.maid_office.lock().await;
        let Some(contract) = office.contracts.get_mut(&contract_id) else {
            return;
        };
        let fed: Vec<u64> = contract
            .waiting
            .iter()
            .filter(|g| g.player_id == *guest)
            .map(|g| g.eat_by_ms)
            .collect();
        contract.waiting.retain(|g| g.player_id != *guest);
        if !fed.is_empty() {
            contract.row.guests += 1;
            contract.row.served += 1;
            contract.dirty = true;
            info!(contract = contract_id, maid = %contract.row.maid_name, guest = %guest, "maid served soup");
            office
                .served
                .extend(fed.into_iter().map(|eat_by| (*guest, eat_by)));
        }
    }

    /// Take one bowl of the pot's soup out of the maid's bag.
    pub(super) async fn take_one_maid_soup(&self, maid: &PlayerId) -> bool {
        let snapshot = {
            let mut inventories = self.inventories.write().await;
            let Some(inventory) = inventories.get_mut(maid) else {
                return false;
            };
            if draw_from_bag(&mut inventory.bag, MAID_SOUP, 1, true).is_empty() {
                return false;
            }
            inventory.clone()
        };
        self.mark_inventory_dirty(maid).await;
        self.send_inventory_snapshot(maid, snapshot).await;
        true
    }

    /// Save shift progress noted outside the tick.
    async fn save_dirty_maid_shifts(&self, auth: &AuthService) {
        let rows: Vec<MaidContractRow> = {
            let mut office = self.maid_office.lock().await;
            office
                .contracts
                .values_mut()
                .filter_map(|c| std::mem::take(&mut c.dirty).then(|| c.row.clone()))
                .collect()
        };
        for row in rows {
            self.save_maid_shift(row, auth).await;
        }
    }

    /// Of `estates`, those with a maid at work now and a soup pot to ladle from.
    pub(super) async fn estates_with_maid_at_work(&self, estates: &[i64]) -> Vec<i64> {
        if estates.is_empty() {
            return Vec::new();
        }
        let now_shift = shift_number(self.game_minutes_now());
        let working: Vec<MaidContract> = self
            .maid_office
            .lock()
            .await
            .contracts
            .values()
            .filter(|c| estates.contains(&c.row.estate_id) && c.on_shift(now_shift))
            .cloned()
            .collect();
        let mut out = Vec::new();
        for contract in working {
            if self.estate_has_soup_pot(contract.row.estate_id).await
                && self.maid_at_work(&contract).await
                && !out.contains(&contract.row.estate_id)
            {
                out.push(contract.row.estate_id);
            }
        }
        out
    }

    /// An estate left to foreclosure takes its maids' contracts with it.
    /// The caller holds `persistence_lock`, so official maids wait for
    /// `recall_foreclosed_maids`.
    pub(super) async fn end_maid_contracts_of_estate(&self, estate_id: i64, auth: &AuthService) {
        let ids: Vec<i64> = self
            .maid_office
            .lock()
            .await
            .contracts
            .values()
            .filter(|c| c.row.estate_id == estate_id)
            .map(|c| c.row.id)
            .collect();
        for id in ids {
            let closed = self
                .close_maid_contract(id, MaidEndReason::Foreclosed, auth)
                .await;
            if let Some(row) = closed.filter(|row| row.official) {
                self.pending_maid_recalls
                    .lock()
                    .expect("pending maid recalls lock poisoned")
                    .push(row);
            }
        }
    }

    pub(super) async fn recall_foreclosed_maids(&self) {
        let recalls = std::mem::take(
            &mut *self
                .pending_maid_recalls
                .lock()
                .expect("pending maid recalls lock poisoned"),
        );
        for row in recalls {
            let rehired = self
                .maid_office
                .lock()
                .await
                .contracts
                .values()
                .any(|c| c.row.maid_character_id == row.maid_character_id);
            if !rehired {
                self.recall_official_maid(&row).await;
            }
        }
    }

    // ---- The office: roster, applications, offers ----

    pub(super) async fn before_the_manager(
        &self,
        player_id: &PlayerId,
        npc_player_id: &PlayerId,
    ) -> bool {
        match self
            .at_registry_npc(player_id, npc_player_id, MAID_MANAGER)
            .await
        {
            Ok(()) => true,
            Err(reach) => {
                let message = match reach {
                    NpcReach::TooFar => localized(
                        "server.maidDeskTooFar",
                        "Stand with the hiring office's manager to see the roster.",
                    ),
                    NpcReach::Asleep => localized(
                        "server.maidDeskAsleep",
                        "The hiring office is closed for the night. Come back in the morning.",
                    ),
                };
                self.send_system_message(player_id, message).await;
                false
            }
        }
    }

    fn contract_view(row: &MaidContractRow, viewer: i64, viewer_account: &str) -> MaidContractView {
        MaidContractView {
            contract_id: row.id,
            estate_name: row.estate_name.clone(),
            owner_name: row.owner_name.clone(),
            maid_name: row.maid_name.clone(),
            official: row.official,
            shift: row.maid_shift(),
            days: row.days,
            shifts_done: row.shifts_done + row.shifts_absent,
            escrow: row.escrow,
            paid: row.paid_total,
            as_owner: row.owner_account.eq_ignore_ascii_case(viewer_account)
                && row.maid_character_id != viewer,
        }
    }

    async fn maid_contract_views(
        &self,
        player_id: &PlayerId,
        auth: &AuthService,
    ) -> Vec<MaidContractView> {
        let character_id = player_id.character_id();
        let account = self
            .account_name_of(player_id, auth)
            .await
            .unwrap_or_default();
        self.maid_office
            .lock()
            .await
            .contracts
            .values()
            .filter(|c| {
                c.row.maid_character_id == character_id
                    || c.row.owner_account.eq_ignore_ascii_case(&account)
            })
            .map(|c| Self::contract_view(&c.row, character_id, &account))
            .collect()
    }

    /// The roster window at the manager.
    pub async fn send_maid_roster(
        &self,
        player_id: &PlayerId,
        npc_player_id: &PlayerId,
        auth: &AuthService,
    ) {
        if !self.load_maid_office(auth).await {
            return;
        }
        let character_id = player_id.character_id();
        let names = official_maid_names();
        let auth_copy = auth.clone();
        let loaded = auth_db(move || {
            Ok::<_, crate::auth::AuthError>((
                auth_copy.maid_candidates(&names)?,
                auth_copy.maid_records()?,
                auth_copy.maid_applicant_intro(character_id)?,
                auth_copy.maid_offers_for(character_id)?,
                auth_copy.land_account(character_id)?.plots > 0,
            ))
        })
        .await;
        let (candidates, records, intro, offers, owns_estate) = match loaded {
            Ok(loaded) => loaded,
            Err(error) => {
                warn!(%error, "Failed to load the maid roster");
                return;
            }
        };
        let hired: HashMap<i64, MaidShift> = self
            .maid_office
            .lock()
            .await
            .contracts
            .values()
            .map(|c| (c.row.maid_character_id, c.row.maid_shift()))
            .collect();
        let entries = candidates
            .into_iter()
            .map(|(applicant, official)| MaidRosterEntry {
                character_id: applicant.character_id,
                record: records
                    .get(&applicant.character_id)
                    .cloned()
                    .unwrap_or_default(),
                hired: hired.get(&applicant.character_id).copied(),
                name: applicant.name,
                official,
                female: applicant.female,
                level: applicant.level,
                intro: applicant.intro,
            })
            .collect();
        let offers = offers
            .into_iter()
            .map(|offer| MaidOfferView {
                offer_id: offer.id,
                estate_name: offer.estate_name,
                owner_name: offer.owner_name,
                shift: MaidShift::from_code(offer.shift),
                days: offer.days,
            })
            .collect();
        let contracts = self.maid_contract_views(player_id, auth).await;
        self.send_direct_message(
            player_id,
            ServerMessage::MaidRoster {
                npc_player_id: *npc_player_id,
                entries,
                intro,
                offers,
                contracts,
                owns_estate,
            },
        )
        .await;
    }

    pub async fn maid_desk_visit(
        &self,
        player_id: &PlayerId,
        npc_player_id: &PlayerId,
        auth: &AuthService,
    ) {
        if self.before_the_manager(player_id, npc_player_id).await {
            self.send_maid_roster(player_id, npc_player_id, auth).await;
        }
    }

    /// The manager, asked aloud, opens the roster for the player.
    pub async fn offer_maid_desk(
        &self,
        npc_player_id: &PlayerId,
        target: &PlayerId,
        auth: &AuthService,
    ) {
        let is_manager = self
            .players
            .read()
            .await
            .get(npc_player_id)
            .is_some_and(|npc| is_registry_npc(npc, MAID_MANAGER));
        if is_manager
            && self
                .at_registry_npc(target, npc_player_id, MAID_MANAGER)
                .await
                .is_ok()
        {
            self.send_maid_roster(target, npc_player_id, auth).await;
        }
    }

    pub async fn maid_apply(
        &self,
        player_id: &PlayerId,
        npc_player_id: &PlayerId,
        intro: &str,
        auth: &AuthService,
    ) {
        if !self.before_the_manager(player_id, npc_player_id).await {
            return;
        }
        let official = self
            .players
            .read()
            .await
            .get(player_id)
            .is_none_or(|p| p.is_official_npc);
        if official {
            return;
        }
        let intro: String = intro.trim().chars().take(INTRO_MAX_CHARS).collect();
        let character_id = player_id.character_id();
        let auth_copy = auth.clone();
        if let Err(error) = auth_db(move || auth_copy.maid_apply(character_id, &intro)).await {
            warn!(%error, "Failed to list a maid applicant");
            return;
        }
        info!(character_id, "maid applicant listed");
        self.send_maid_roster(player_id, npc_player_id, auth).await;
    }

    pub async fn maid_withdraw(&self, player_id: &PlayerId, auth: &AuthService) {
        let character_id = player_id.character_id();
        let auth_copy = auth.clone();
        if let Err(error) = auth_db(move || auth_copy.maid_withdraw(character_id)).await {
            warn!(%error, "Failed to take a maid off the roster");
            return;
        }
        let message = localized("server.maidWithdrawn", "You are off the maid roster.");
        self.send_system_message(player_id, message).await;
    }

    /// The owner offers a contract: an official maid takes it at once, an
    /// applicant gets the offer.
    pub async fn maid_offer(
        &self,
        player_id: &PlayerId,
        npc_player_id: &PlayerId,
        maid_character_id: i64,
        shift: MaidShift,
        days: u32,
        auth: &AuthService,
    ) {
        if !self.before_the_manager(player_id, npc_player_id).await
            || !self.load_maid_office(auth).await
        {
            return;
        }
        let maid_name = {
            let names = official_maid_names();
            let auth_copy = auth.clone();
            auth_db(move || auth_copy.maid_candidates(&names))
                .await
                .ok()
                .and_then(|list| {
                    list.into_iter()
                        .find(|(entry, _)| entry.character_id == maid_character_id)
                })
        };
        let Some((maid, official)) = maid_name else {
            self.send_system_message(
                player_id,
                maid_refusal("That maid is no longer on the roster."),
            )
            .await;
            return;
        };
        let max_days = if official {
            OFFICIAL_MAX_DAYS
        } else {
            MAX_DAYS
        };
        if days == 0 || days > max_days {
            let message = localized(
                "server.maidBadDays",
                format!("Hire for 1 to {max_days} days."),
            )
            .with_param("max", max_days.to_string());
            self.send_system_message(player_id, message).await;
            return;
        }
        let owner = player_id.character_id();
        if official {
            self.sign_maid_contract(player_id, owner, maid_character_id, shift, days, true, auth)
                .await;
        } else {
            let auth_copy = auth.clone();
            match auth_db(move || auth_copy.make_maid_offer(owner, maid_character_id, shift, days))
                .await
            {
                Ok(Ok(())) => {
                    info!(owner, maid = maid_character_id, days, "maid offer made");
                    let message = localized(
                        "server.maidOfferSent",
                        format!(
                            "Your offer is with {}. They answer it at the office.",
                            maid.name
                        ),
                    )
                    .with_param("name", maid.name.clone());
                    self.send_system_message(player_id, message).await;
                    let applicant = PlayerId::of_character(maid_character_id);
                    let owner_name = self.player_name_of(player_id).await;
                    let message = localized(
                        "server.maidOfferReceived",
                        format!(
                            "{owner_name} offers you work as a maid. Answer at the hiring office."
                        ),
                    )
                    .with_param("name", owner_name);
                    self.send_system_message(&applicant, message).await;
                }
                Ok(Err(reason)) => {
                    self.send_system_message(player_id, maid_refusal(reason))
                        .await
                }
                Err(error) => warn!(%error, "Failed to record a maid offer"),
            }
        }
        self.send_maid_roster(player_id, npc_player_id, auth).await;
    }

    /// Sign and post a contract; `tell` asked for it and hears a refusal.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn sign_maid_contract(
        &self,
        tell: &PlayerId,
        owner: i64,
        maid: i64,
        shift: MaidShift,
        days: u32,
        official: bool,
        auth: &AuthService,
    ) -> bool {
        let first_shift = next_shift(self.game_minutes_now(), shift);
        let auth_copy = auth.clone();
        let signed = auth_db(move || {
            auth_copy.sign_maid_contract(owner, maid, shift, days, first_shift, official)
        })
        .await;
        let row = match signed {
            Ok(Ok(row)) => row,
            Ok(Err(reason)) => {
                let owner_id = PlayerId::of_character(owner);
                self.send_system_message(&owner_id, maid_refusal(reason))
                    .await;
                if *tell != owner_id {
                    let message = localized(
                        "server.maidOfferFailed",
                        "The owner's estate can no longer take up that offer.",
                    );
                    self.send_system_message(tell, message).await;
                }
                return false;
            }
            Err(error) => {
                warn!(%error, "Failed to sign a maid contract");
                return false;
            }
        };
        info!(
            contract = row.id,
            estate = row.estate_id,
            maid = %row.maid_name,
            official = row.official,
            shift = ?row.maid_shift(),
            days = row.days,
            escrow = row.escrow,
            fee = row.fee,
            "maid contract signed"
        );
        let plots = self.load_estate_plots(row.estate_id, auth).await;
        let (contract_id, estate, maid_name) =
            (row.id, row.estate_name.clone(), row.maid_name.clone());
        self.maid_office
            .lock()
            .await
            .contracts
            .insert(row.id, MaidContract::new(row, plots));
        let maid_id = PlayerId::of_character(maid);
        let message = localized(
            "server.maidHired",
            format!("{maid_name} is hired for {estate}."),
        )
        .with_param("name", maid_name)
        .with_param("estate", estate.clone());
        for id in [PlayerId::of_character(owner), maid_id] {
            self.send_system_message(&id, message.clone()).await;
        }
        if !official {
            match self.give_items(&maid_id, MAID_RETURN_SCROLL, days).await {
                Ok(()) => {
                    let scrolls = localized(
                        "server.maidScrollsIssued",
                        format!("You received {days} maid return scroll(s) for {estate}."),
                    )
                    .with_param("count", days.to_string())
                    .with_param("estate", estate);
                    self.send_system_message(&maid_id, scrolls).await;
                }
                Err(error) => {
                    warn!(%error, contract = contract_id, "Failed to issue maid return scrolls")
                }
            }
            self.send_maid_duty_now(contract_id).await;
        }
        true
    }

    pub async fn maid_offer_respond(
        &self,
        player_id: &PlayerId,
        npc_player_id: &PlayerId,
        offer_id: i64,
        accept: bool,
        auth: &AuthService,
    ) {
        if !self.before_the_manager(player_id, npc_player_id).await
            || !self.load_maid_office(auth).await
        {
            return;
        }
        let maid = player_id.character_id();
        let auth_copy = auth.clone();
        let offer = match auth_db(move || auth_copy.take_maid_offer(offer_id, maid)).await {
            Ok(Some(offer)) => offer,
            Ok(None) => {
                let message = localized("server.maidOfferGone", "That offer is no longer open.");
                self.send_system_message(player_id, message).await;
                return;
            }
            Err(error) => {
                warn!(%error, "Failed to answer a maid offer");
                return;
            }
        };
        if accept {
            self.sign_maid_contract(
                player_id,
                offer.owner_character_id,
                maid,
                MaidShift::from_code(offer.shift),
                offer.days,
                false,
                auth,
            )
            .await;
        }
        self.send_maid_roster(player_id, npc_player_id, auth).await;
    }

    /// The owner ends the contract, or the maid quits it. A shift under way
    /// is paid by what was done so far when the owner ends it, and not at
    /// all when the maid quits.
    pub async fn maid_end_contract(
        &self,
        player_id: &PlayerId,
        contract_id: i64,
        auth: &AuthService,
    ) {
        if !self.load_maid_office(auth).await {
            return;
        }
        let account = self
            .account_name_of(player_id, auth)
            .await
            .unwrap_or_default();
        let now_shift = shift_number(self.game_minutes_now());
        let role = {
            let office = self.maid_office.lock().await;
            office.contracts.get(&contract_id).map(|c| {
                let as_maid = c.row.maid_character_id == player_id.character_id();
                let as_owner = c.row.owner_account.eq_ignore_ascii_case(&account);
                let shift_to_pay = if c.on_shift(now_shift) && c.row.clocked_in {
                    Some(now_shift)
                } else if c.pending_uniform_return(now_shift) {
                    Some(c.row.cur_shift)
                } else {
                    None
                };
                (as_maid, as_owner, shift_to_pay)
            })
        };
        let Some((as_maid, as_owner, shift_to_pay)) = role else {
            return;
        };
        let reason = if as_owner {
            MaidEndReason::OwnerEnded
        } else if as_maid {
            MaidEndReason::MaidQuit
        } else {
            return;
        };
        if reason == MaidEndReason::OwnerEnded {
            if let Some(shift) = shift_to_pay {
                if !self
                    .settle_maid_contract_shift(contract_id, shift, false, auth)
                    .await
                {
                    return;
                }
            }
        }
        self.end_maid_contract(contract_id, reason, auth).await;
        let contracts = self.maid_contract_views(player_id, auth).await;
        self.send_direct_message(player_id, ServerMessage::MaidContracts { contracts })
            .await;
    }

    async fn reclaim_contract_uniforms_and_sync(
        &self,
        contract_id: i64,
        maid: &PlayerId,
        auth: &AuthService,
    ) {
        let auth_copy = auth.clone();
        let reclaimed =
            match auth_db(move || auth_copy.reclaim_contract_uniforms(contract_id)).await {
                Ok(ids) => ids,
                Err(error) => {
                    warn!(%error, contract = contract_id, "Failed to reclaim lent uniforms");
                    return;
                }
            };
        if reclaimed.is_empty() {
            return;
        }
        let reclaimed_set: HashSet<u64> = reclaimed.into_iter().collect();
        let snapshot = {
            let mut inventories = self.inventories.write().await;
            let Some(inv) = inventories.get_mut(maid) else {
                return;
            };
            let before_bag = inv.bag.len();
            let before_eq = inv.equipped.len();
            inv.bag
                .retain(|item| !(item.lent && reclaimed_set.contains(&item.instance_id)));
            inv.equipped
                .retain(|_, item| !(item.lent && reclaimed_set.contains(&item.instance_id)));
            if inv.bag.len() == before_bag && inv.equipped.len() == before_eq {
                return;
            }
            inv.clone()
        };
        self.send_inventory_snapshot(maid, snapshot).await;
    }

    async fn wardrobe_for_maid(
        &self,
        player_id: &PlayerId,
        wardrobe_id: i64,
        auth: &AuthService,
    ) -> Result<(onlinerpg_shared::estate_storage::EstateChest, MaidContract), String> {
        if !self.load_maid_office(auth).await {
            return Err("The maid office is unavailable.".to_string());
        }
        let chest = self
            .reachable_furniture(player_id, wardrobe_id)
            .await
            .map_err(str::to_string)?;
        if chest.item_def_id != UNIFORM_WARDROBE {
            return Err("That is not a uniform wardrobe.".to_string());
        }
        let contract = {
            let office = self.maid_office.lock().await;
            office
                .contracts
                .values()
                .find(|c| {
                    !c.row.official
                        && c.row.maid_character_id == player_id.character_id()
                        && c.row.estate_id == chest.estate_id
                })
                .cloned()
        };
        let Some(contract) = contract else {
            return Err("Only this estate's hired maid may draw uniforms here.".to_string());
        };
        Ok((chest, contract))
    }

    fn held_lent_slots(&self, inv: &PlayerInventory) -> HashSet<EquipSlot> {
        let mut slots = HashSet::new();
        for (&slot, item) in &inv.equipped {
            if item.lent {
                slots.insert(slot);
            }
        }
        for item in &inv.bag {
            if item.lent {
                if let Some(slot) = self
                    .item_defs
                    .get(&item.item_def_id)
                    .and_then(|d| d.equip_slot)
                {
                    slots.insert(slot);
                }
            }
        }
        slots
    }

    fn borrowed_uniform_views(inv: &PlayerInventory) -> Vec<UniformWardrobeItem> {
        inv.items()
            .filter(|item| item.lent)
            .map(|item| UniformWardrobeItem {
                item_id: item.instance_id,
                item_def_id: item.item_def_id.clone(),
                enchant: item.enchant,
                cape_color: item.cape_color.clone(),
                cape_texture: item.cape_texture.clone(),
            })
            .collect()
    }

    async fn build_wardrobe_view(
        &self,
        player_id: &PlayerId,
        wardrobe_id: i64,
        contract: &MaidContract,
        auth: &AuthService,
    ) -> Result<UniformWardrobeView, String> {
        let now_shift = shift_number(self.game_minutes_now());
        let on_shift = contract.on_shift(now_shift);
        let returnable = contract.pending_uniform_return(now_shift);
        let (borrowed, held_slots) = {
            let inventories = self.inventories.read().await;
            match inventories.get(player_id) {
                Some(inv) => (Self::borrowed_uniform_views(inv), self.held_lent_slots(inv)),
                None => (Vec::new(), HashSet::new()),
            }
        };
        let available = if on_shift && contract.row.has_uniform() {
            let required: HashSet<EquipSlot> = contract.row.uniform_slots().into_iter().collect();
            let auth_copy = auth.clone();
            let raw = auth_db(move || auth_copy.wardrobe_uniform_items(wardrobe_id))
                .await
                .map_err(|_| "Could not read the uniform wardrobe.".to_string())?;
            raw.into_iter()
                .filter(|item| {
                    self.item_defs
                        .get(&item.item_def_id)
                        .and_then(|d| d.equip_slot)
                        .is_some_and(|slot| required.contains(&slot) && !held_slots.contains(&slot))
                })
                .collect()
        } else {
            Vec::new()
        };
        Ok(UniformWardrobeView {
            wardrobe_id,
            estate_name: contract.row.estate_name.clone(),
            available,
            borrowed,
            returnable,
        })
    }

    pub async fn uniform_wardrobe_open(
        &self,
        player_id: &PlayerId,
        wardrobe_id: i64,
        auth: &AuthService,
    ) {
        let result = match self.wardrobe_for_maid(player_id, wardrobe_id, auth).await {
            Ok((_, contract)) => {
                self.build_wardrobe_view(player_id, wardrobe_id, &contract, auth)
                    .await
            }
            Err(error) => Err(error),
        };
        let msg = match result {
            Ok(view) => ServerMessage::UniformWardrobeState {
                state: Some(view),
                error: None,
            },
            Err(error) => ServerMessage::UniformWardrobeState {
                state: None,
                error: Some(error),
            },
        };
        self.send_direct_message(player_id, msg).await;
    }

    async fn clock_in_with_uniform(&self, contract_id: i64, auth: &AuthService) {
        let row = {
            let mut office = self.maid_office.lock().await;
            office
                .contracts
                .get_mut(&contract_id)
                .filter(|c| !c.row.clocked_in)
                .map(|c| {
                    c.row.clocked_in = true;
                    c.row.clone()
                })
        };
        if let Some(row) = row {
            info!(contract = row.id, maid = %row.maid_name, "maid clocked in with uniform");
            self.save_maid_shift(row, auth).await;
        }
    }

    async fn try_borrow_one_uniform(
        &self,
        player_id: &PlayerId,
        wardrobe_id: i64,
        contract: &MaidContract,
        item_id: u64,
        equip: bool,
        auth: &AuthService,
    ) -> Result<(), String> {
        let now_shift = shift_number(self.game_minutes_now());
        if !contract.on_shift(now_shift) || !contract.row.has_uniform() {
            return Err("You can draw uniforms only during your shift.".to_string());
        }
        let required = contract.row.uniform_slots();
        let held_slots: Vec<EquipSlot> = {
            let inventories = self.inventories.read().await;
            inventories
                .get(player_id)
                .map(|inv| self.held_lent_slots(inv).into_iter().collect())
                .unwrap_or_default()
        };
        let fallback_id = self.reserve_instance_ids(1).await;
        let maid_char_id = player_id.character_id();
        let contract_id = contract.row.id;
        let required_db = required.clone();
        let auth_copy = auth.clone();
        let borrowed = auth_db(move || {
            auth_copy.borrow_uniform_item(
                wardrobe_id,
                item_id,
                maid_char_id,
                contract_id,
                &required_db,
                &held_slots,
                equip,
                fallback_id,
            )
        })
        .await
        .map_err(|_| "Could not borrow that uniform piece.".to_string())?;
        let (lasting_id, slot, row) = borrowed.map_err(str::to_string)?;
        let item = ItemInstance {
            instance_id: lasting_id,
            item_def_id: row.item_def_id,
            quantity: 1,
            enchant: row.enchant,
            cape_color: row.cape_color,
            cape_texture: row.cape_texture,
            locked: row.locked,
            lent: true,
        };
        let (snapshot, all_held) = {
            let mut inventories = self.inventories.write().await;
            let Some(inv) = inventories.get_mut(player_id) else {
                return Err("Inventory not found.".to_string());
            };
            if equip {
                if let Some(old) = inv.equipped.insert(slot, item) {
                    inv.bag.push(old);
                }
            } else {
                inv.bag.push(item);
            }
            let held_now = self.held_lent_slots(inv);
            let all_held = required.iter().all(|s| held_now.contains(s));
            (inv.clone(), all_held)
        };
        self.mark_inventory_dirty(player_id).await;
        self.send_inventory_snapshot(player_id, snapshot).await;
        if all_held {
            self.clock_in_with_uniform(contract_id, auth).await;
        }
        Ok(())
    }

    async fn settle_returned_shift(
        &self,
        contract_id: i64,
        shift: i64,
        auth: &AuthService,
    ) -> bool {
        if self
            .settle_maid_contract_shift(contract_id, shift, false, auth)
            .await
        {
            let done = {
                let office = self.maid_office.lock().await;
                office
                    .contracts
                    .get(&contract_id)
                    .is_some_and(|c| c.row.settled_through >= c.row.last_shift())
            };
            if done {
                self.end_maid_contract(contract_id, MaidEndReason::Completed, auth)
                    .await;
                return true;
            }
        }
        false
    }

    async fn try_return_one_uniform(
        &self,
        player_id: &PlayerId,
        contract: &MaidContract,
        item_id: u64,
        auth: &AuthService,
    ) -> Result<bool, String> {
        let now_shift = shift_number(self.game_minutes_now());
        if !contract.pending_uniform_return(now_shift) {
            return Err("You can return the uniform once your shift ends.".to_string());
        }
        let has_lent = {
            let inventories = self.inventories.read().await;
            inventories
                .get(player_id)
                .is_some_and(|inv| inv.items().any(|i| i.lent && i.instance_id == item_id))
        };
        if !has_lent {
            return Err("You do not hold that borrowed uniform piece.".to_string());
        }
        let maid_char_id = player_id.character_id();
        let contract_id = contract.row.id;
        let auth_copy = auth.clone();
        let returned =
            auth_db(move || auth_copy.return_uniform_item(item_id, maid_char_id, contract_id))
                .await
                .map_err(|_| "Could not return that uniform piece.".to_string())?;
        if returned.is_none() {
            return Err("Could not return that uniform piece.".to_string());
        }
        let (snapshot, remaining_lent) = {
            let mut inventories = self.inventories.write().await;
            let Some(inv) = inventories.get_mut(player_id) else {
                return Err("Inventory not found.".to_string());
            };
            inv.bag
                .retain(|item| !(item.lent && item.instance_id == item_id));
            inv.equipped
                .retain(|_, item| !(item.lent && item.instance_id == item_id));
            let remaining = inv.items().any(|item| item.lent);
            (inv.clone(), remaining)
        };
        self.send_inventory_snapshot(player_id, snapshot).await;
        if !remaining_lent {
            return Ok(self
                .settle_returned_shift(contract_id, contract.row.cur_shift, auth)
                .await);
        }
        Ok(false)
    }

    async fn send_wardrobe_view(
        &self,
        player_id: &PlayerId,
        wardrobe_id: i64,
        contract_id: i64,
        auth: &AuthService,
    ) {
        let updated = self
            .maid_office
            .lock()
            .await
            .contracts
            .get(&contract_id)
            .cloned();
        if let Some(updated) = updated {
            if let Ok(view) = self
                .build_wardrobe_view(player_id, wardrobe_id, &updated, auth)
                .await
            {
                self.send_direct_message(
                    player_id,
                    ServerMessage::UniformWardrobeState {
                        state: Some(view),
                        error: None,
                    },
                )
                .await;
            }
        }
    }

    pub async fn uniform_wardrobe_move(
        &self,
        player_id: &PlayerId,
        wardrobe_id: i64,
        item_id: u64,
        take: bool,
        equip: bool,
        auth: &AuthService,
    ) {
        let (_, contract) = match self.wardrobe_for_maid(player_id, wardrobe_id, auth).await {
            Ok(found) => found,
            Err(error) => {
                self.send_system_message(player_id, error).await;
                return;
            }
        };
        let contract_id = contract.row.id;
        let outcome = if take {
            self.try_borrow_one_uniform(player_id, wardrobe_id, &contract, item_id, equip, auth)
                .await
                .map(|_| false)
        } else {
            self.try_return_one_uniform(player_id, &contract, item_id, auth)
                .await
        };
        match outcome {
            Ok(contract_ended) => {
                if !contract_ended {
                    self.send_wardrobe_view(player_id, wardrobe_id, contract_id, auth)
                        .await;
                    self.send_maid_duty_now(contract_id).await;
                }
            }
            Err(error) => {
                self.send_system_message(player_id, error).await;
            }
        }
    }

    pub async fn uniform_wardrobe_use(
        &self,
        player_id: &PlayerId,
        wardrobe_id: i64,
        auth: &AuthService,
    ) {
        let (_, contract) = match self.wardrobe_for_maid(player_id, wardrobe_id, auth).await {
            Ok(found) => found,
            Err(error) => {
                self.send_system_message(player_id, error).await;
                return;
            }
        };
        let contract_id = contract.row.id;
        let now_shift = shift_number(self.game_minutes_now());
        if contract.pending_uniform_return(now_shift) {
            self.reclaim_contract_uniforms_and_sync(contract_id, player_id, auth)
                .await;
            let ended = self
                .settle_returned_shift(contract_id, contract.row.cur_shift, auth)
                .await;
            if !ended {
                self.send_wardrobe_view(player_id, wardrobe_id, contract_id, auth)
                    .await;
                self.send_maid_duty_now(contract_id).await;
            }
            self.send_system_message(
                player_id,
                localized(
                    "server.maidUniformReturned",
                    "You returned the borrowed uniform to the wardrobe.",
                ),
            )
            .await;
            return;
        }
        if !contract.on_shift(now_shift) {
            self.send_system_message(
                player_id,
                localized(
                    "server.maidWardrobeOffShift",
                    "You can draw the uniform once your shift begins.",
                ),
            )
            .await;
            return;
        }
        if !contract.row.has_uniform() {
            self.send_system_message(
                player_id,
                localized(
                    "server.maidNoUniform",
                    "No uniform is required for this shift.",
                ),
            )
            .await;
            return;
        }
        let required = contract.row.uniform_slots();
        let needed: Vec<EquipSlot> = {
            let inventories = self.inventories.read().await;
            let held = inventories
                .get(player_id)
                .map(|inv| self.held_lent_slots(inv))
                .unwrap_or_default();
            required
                .iter()
                .copied()
                .filter(|slot| !held.contains(slot))
                .collect()
        };
        let borrowed = if needed.is_empty() {
            Vec::new()
        } else {
            let fallback_start = self.reserve_instance_ids(needed.len() as u64).await;
            let maid_char_id = player_id.character_id();
            let auth_copy = auth.clone();
            match auth_db(move || {
                auth_copy.borrow_uniform_batch(
                    wardrobe_id,
                    maid_char_id,
                    contract_id,
                    &needed,
                    fallback_start,
                )
            })
            .await
            {
                Ok(items) => items,
                Err(_) => {
                    self.send_system_message(
                        player_id,
                        "Could not borrow uniforms from the wardrobe.".to_string(),
                    )
                    .await;
                    return;
                }
            }
        };
        let (snapshot, all_held, changed) = {
            let mut inventories = self.inventories.write().await;
            let Some(inv) = inventories.get_mut(player_id) else {
                return;
            };
            let mut changed = !borrowed.is_empty();
            for (lasting_id, slot, row) in borrowed {
                let item = ItemInstance {
                    instance_id: lasting_id,
                    item_def_id: row.item_def_id,
                    quantity: 1,
                    enchant: row.enchant,
                    cape_color: row.cape_color,
                    cape_texture: row.cape_texture,
                    locked: row.locked,
                    lent: true,
                };
                if let Some(old) = inv.equipped.insert(slot, item) {
                    inv.bag.push(old);
                }
            }
            let mut bag_idx = 0;
            while bag_idx < inv.bag.len() {
                let slot = if inv.bag[bag_idx].lent {
                    self.item_defs
                        .get(&inv.bag[bag_idx].item_def_id)
                        .and_then(|d| d.equip_slot)
                } else {
                    None
                };
                if let Some(slot) = slot {
                    let item = inv.bag.remove(bag_idx);
                    if let Some(old) = inv.equipped.insert(slot, item) {
                        inv.bag.push(old);
                    }
                    changed = true;
                } else {
                    bag_idx += 1;
                }
            }
            let held_now = self.held_lent_slots(inv);
            let all_held = required.iter().all(|s| held_now.contains(s));
            (changed.then(|| inv.clone()), all_held, changed)
        };
        if let Some(snapshot) = snapshot {
            self.mark_inventory_dirty(player_id).await;
            self.send_inventory_snapshot(player_id, snapshot).await;
        }
        if all_held {
            self.clock_in_with_uniform(contract_id, auth).await;
        }
        if changed || all_held {
            self.send_wardrobe_view(player_id, wardrobe_id, contract_id, auth)
                .await;
            self.send_maid_duty_now(contract_id).await;
        }
        self.send_system_message(
            player_id,
            localized(
                "server.maidUniformWorn",
                "You put on the uniform from the wardrobe.",
            ),
        )
        .await;
    }

    #[cfg(test)]
    pub(super) async fn maid_contract_row(&self, id: i64) -> Option<MaidContractRow> {
        self.maid_office
            .lock()
            .await
            .contracts
            .get(&id)
            .map(|c| c.row.clone())
    }

    #[cfg(test)]
    pub(super) async fn maid_waiting(&self, id: i64) -> usize {
        self.maid_office
            .lock()
            .await
            .contracts
            .get(&id)
            .map_or(0, |c| c.waiting.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_changes_restart_the_guest_reminder_timer() {
        let mut contract = MaidContract::new(
            MaidContractRow {
                estate_id: 4,
                ..Default::default()
            },
            HashSet::new(),
        );
        contract.waiting.push(WaitingGuest {
            player_id: PlayerId::from(1),
            name: "Guest".into(),
            cot_id: 12,
            deadline_ms: 300_000,
            eat_by_ms: 600_000,
            called_ms: 0,
        });
        assert_eq!(contract.guest_calls(8_000, false).len(), 1);
        assert!(contract.guest_calls(16_000, false).is_empty());
        assert_eq!(contract.guest_calls(24_000, true).len(), 1);
        assert!(contract.guest_calls(83_999, false).is_empty());
        assert_eq!(contract.guest_calls(84_000, false).len(), 1);
    }
}
