use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;

use onlinerpg_shared::inventory::EquipSlot;
use onlinerpg_shared::mercenary::{
    base_hourly_rate, clamp_rate, contract_wage, level_allowed, office_fee, rate_band,
    MercenaryContractView, MercenaryDutyView, MercenaryEndReason, MercenaryOfferView,
    MercenaryPosting, MercenaryRosterEntry, MercenaryStance, ESCORT_RANGE_M, INTRO_MAX_CHARS,
    LEVEL_TOO_HIGH,
};
use tracing::{info, warn};

use crate::auth::{AuthService, MercenaryContractRow, MercenaryOfferRow, MercenaryPay};
use crate::npc_defs::npc_defs;
use crate::types::{PlayerId, Position, ServerMessage};

use super::combat::{reachable_dist_sq, top_damage_dealer};
use super::inventory::serialize_inventory;
use super::localization::{format_copper, localized, PlayerMessage};
use super::{auth_db, GameState};

const SURFACE_CATCHUP_DIST_M: f32 = 80.0;
const SURFACE_CATCHUP_WAIT_MS: i64 = 24_000;

type DutyKey = (bool, u32, MercenaryStance);

#[derive(Clone)]
struct ActiveMercenary {
    row: MercenaryContractRow,
    stance: MercenaryStance,
    checked_ticks: u32,
    official_died: bool,
    far_since_ms: Option<i64>,
    last_sent_duty: Option<DutyKey>,
}

fn elapsed_ticks(row: &MercenaryContractRow, now: i64) -> u32 {
    let duration = row.ends_ms - row.started_ms;
    let elapsed = (now - row.started_ms).clamp(0, duration);
    (elapsed * i64::from(row.total_ticks) / duration) as u32
}

impl ActiveMercenary {
    fn check_escort(&mut self, now: i64, in_range: bool) -> bool {
        let elapsed = elapsed_ticks(&self.row, now);
        if elapsed <= self.checked_ticks {
            return false;
        }
        // Only the latest interval has a position observation.
        self.checked_ticks = elapsed;
        if in_range {
            self.row.escorted_ticks = (self.row.escorted_ticks + 1).min(self.row.total_ticks);
        }
        true
    }
}

/// Leaf lock (`mercenary_office`): never hold across `.await` or acquire other locks while held.
#[derive(Default)]
pub(crate) struct MercenaryOfficeState {
    loaded: bool,
    contracts: HashMap<i64, ActiveMercenary>,
    by_employer: HashMap<PlayerId, i64>,
    by_mercenary: HashMap<PlayerId, i64>,
}

impl MercenaryOfficeState {
    fn insert(&mut self, contract: ActiveMercenary) {
        let id = contract.row.id;
        let emp = PlayerId::of_character(contract.row.employer_character_id);
        let merc = PlayerId::of_character(contract.row.mercenary_character_id);
        self.by_employer.insert(emp, id);
        self.by_mercenary.insert(merc, id);
        self.contracts.insert(id, contract);
    }

    fn remove(&mut self, contract_id: i64) -> Option<ActiveMercenary> {
        let removed = self.contracts.remove(&contract_id)?;
        let emp = PlayerId::of_character(removed.row.employer_character_id);
        let merc = PlayerId::of_character(removed.row.mercenary_character_id);
        self.by_employer.remove(&emp);
        self.by_mercenary.remove(&merc);
        Some(removed)
    }

    fn contract_for(&self, player_id: &PlayerId) -> Option<&ActiveMercenary> {
        self.by_employer
            .get(player_id)
            .or_else(|| self.by_mercenary.get(player_id))
            .and_then(|id| self.contracts.get(id))
    }

    fn employer_of(&self, merc_id: &PlayerId) -> Option<PlayerId> {
        let id = self.by_mercenary.get(merc_id)?;
        let contract = self.contracts.get(id)?;
        Some(PlayerId::of_character(contract.row.employer_character_id))
    }
}

fn official_mercenary_names() -> Vec<String> {
    npc_defs()
        .npcs()
        .filter(|(_, def)| def.mercenary_rate.is_some())
        .map(|(name, _)| name.to_string())
        .collect()
}

fn mercenary_refusal(reason: &'static str) -> PlayerMessage {
    let (code, fallback) = match reason {
        "That mercenary is no longer on the roster." => ("server.mercenaryGone", reason),
        "You cannot hire a character of your own account." => {
            ("server.mercenaryOwnAccount", reason)
        }
        LEVEL_TOO_HIGH => ("server.mercenaryLevelTooHigh", reason),
        "Either you or that mercenary is already under contract." => {
            ("server.mercenaryBusy", reason)
        }
        "That mercenary just finished a contract with you. Try again tomorrow." => {
            ("server.mercenaryRehireLater", reason)
        }
        "You do not have enough gold." | "You do not have enough gold to hire that mercenary." => (
            "server.mercenaryNoFunds",
            "You do not have enough gold to hire that mercenary.",
        ),
        "That offer has expired." => ("server.mercenaryOfferExpired", reason),
        "Your party is full." => ("server.mercenaryPartyFull", reason),
        "That mercenary is already in another party." => ("server.mercenaryInOtherParty", reason),
        r if r.starts_with("Finish your player trade") => (
            "server.mercenaryBusyTrade",
            "Finish your player trade before hiring a mercenary.",
        ),
        _ => return reason.into(),
    };
    localized(code, fallback)
}

fn now_ms() -> i64 {
    GameState::now_ms() as i64
}

fn secs_left(ends_ms: i64, now: i64) -> u32 {
    ((ends_ms - now).max(0) / 1000) as u32
}

fn offer_view(row: &MercenaryOfferRow, now: i64) -> MercenaryOfferView {
    MercenaryOfferView {
        offer_id: row.id,
        employer_name: row.employer_name.clone(),
        employer_level: row.employer_level,
        hourly_rate: row.hourly_rate,
        expires_in_secs: secs_left(row.expires_ms, now),
    }
}

fn contract_view(contract: &ActiveMercenary, viewer_cid: i64, now: i64) -> MercenaryContractView {
    let r = &contract.row;
    MercenaryContractView {
        contract_id: r.id,
        employer_name: r.employer_name.clone(),
        mercenary_name: r.mercenary_name.clone(),
        official: r.official,
        class: r.mercenary_class.clone(),
        level: r.mercenary_level,
        hourly_rate: r.hourly_rate,
        secs_left: secs_left(r.ends_ms, now),
        escorted_ticks: r.escorted_ticks,
        total_ticks: r.total_ticks,
        stance: contract.stance,
        as_employer: r.employer_character_id == viewer_cid,
    }
}

fn duty_view(
    contract: &ActiveMercenary,
    as_employer: bool,
    in_range: bool,
    now: i64,
) -> MercenaryDutyView {
    let r = &contract.row;
    MercenaryDutyView {
        contract_id: r.id,
        partner_name: if as_employer {
            r.mercenary_name.clone()
        } else {
            r.employer_name.clone()
        },
        partner_level: if as_employer {
            r.mercenary_level
        } else {
            r.employer_level
        },
        official: r.official,
        as_employer,
        secs_left: secs_left(r.ends_ms, now),
        escorted_ticks: r.escorted_ticks,
        total_ticks: r.total_ticks,
        in_range,
        stance: contract.stance,
    }
}

fn posting_for(contract: &ActiveMercenary) -> MercenaryPosting {
    MercenaryPosting {
        contract_id: contract.row.id,
        employer_id: PlayerId::of_character(contract.row.employer_character_id),
        employer_name: contract.row.employer_name.clone(),
        stance: contract.stance,
    }
}

impl GameState {
    async fn load_mercenary_office(&self, auth: &AuthService) -> bool {
        if self.mercenary_office_loaded.load(Ordering::Acquire) {
            return true;
        }
        let auth_copy = auth.clone();
        let rows = match auth_db(move || auth_copy.active_mercenary_contracts()).await {
            Ok(rows) => rows,
            Err(error) => {
                warn!(%error, "Failed to load active mercenary contracts");
                return false;
            }
        };
        let mut office = self
            .mercenary_office
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if office.loaded {
            return true;
        }
        let now = now_ms();
        for row in rows {
            office.insert(ActiveMercenary {
                checked_ticks: elapsed_ticks(&row, now),
                row,
                stance: MercenaryStance::Guard,
                official_died: false,
                far_since_ms: None,
                last_sent_duty: None,
            });
        }
        office.loaded = true;
        self.mercenary_office_loaded.store(true, Ordering::Release);
        true
    }

    pub(super) fn mercenary_employer_of(&self, merc_id: &PlayerId) -> Option<PlayerId> {
        self.mercenary_office
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .employer_of(merc_id)
    }

    pub(super) async fn notify_mercenary_floor_change(&self, employer: &PlayerId) {
        let merc = {
            let office = self
                .mercenary_office
                .read()
                .unwrap_or_else(|e| e.into_inner());
            let Some(contract) = office
                .by_employer
                .get(employer)
                .and_then(|id| office.contracts.get(id))
            else {
                return;
            };
            if !contract.row.official {
                return;
            }
            PlayerId::of_character(contract.row.mercenary_character_id)
        };
        self.send_party_positions(&merc).await;
    }

    pub(super) fn resolve_loot_owner(
        &self,
        damage_by: &[(PlayerId, u32)],
        fallback: PlayerId,
    ) -> PlayerId {
        let office = self
            .mercenary_office
            .read()
            .unwrap_or_else(|e| e.into_inner());
        if office.by_mercenary.is_empty() {
            drop(office);
            return top_damage_dealer(damage_by).unwrap_or(fallback);
        }
        let fb = office.employer_of(&fallback).unwrap_or(fallback);
        if !damage_by
            .iter()
            .any(|(pid, _)| office.by_mercenary.contains_key(pid))
        {
            drop(office);
            return top_damage_dealer(damage_by).unwrap_or(fb);
        }
        let mut totals: Vec<(PlayerId, u32)> = Vec::with_capacity(damage_by.len());
        for &(pid, dmg) in damage_by {
            let owner = office.employer_of(&pid).unwrap_or(pid);
            if let Some(slot) = totals.iter_mut().find(|(id, _)| *id == owner) {
                slot.1 = slot.1.saturating_add(dmg);
            } else {
                totals.push((owner, dmg));
            }
        }
        drop(office);
        top_damage_dealer(&totals).unwrap_or(fb)
    }

    pub(super) fn mark_official_mercenary_died(&self, player_id: &PlayerId) {
        let mut office = self
            .mercenary_office
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(&id) = office.by_mercenary.get(player_id) {
            if let Some(contract) = office.contracts.get_mut(&id) {
                if contract.row.official {
                    contract.official_died = true;
                }
            }
        }
    }

    async fn players_in_escort_range(&self, employer: PlayerId, merc: PlayerId) -> bool {
        let players = self.players.read().await;
        let (Some(e), Some(m)) = (players.get(&employer), players.get(&merc)) else {
            return false;
        };
        e.health > 0
            && m.health > 0
            && reachable_dist_sq(e.position, e.floor_level, m.position, m.floor_level)
                .is_some_and(|d2| d2 <= ESCORT_RANGE_M * ESCORT_RANGE_M)
    }

    async fn recall_official_mercenary(&self, row: &MercenaryContractRow) {
        let merc = PlayerId::of_character(row.mercenary_character_id);
        self.send_direct_message(&merc, ServerMessage::MercenaryPosting { posting: None })
            .await;
        let home = self
            .npc_schedules
            .read()
            .expect("npc schedules lock poisoned")
            .get(&row.mercenary_name)
            .and_then(|entries| entries.first().cloned());
        let (Some(home), true) = (home, self.players.read().await.contains_key(&merc)) else {
            return;
        };
        let position = Position {
            x: home.pos[0],
            y: home.pos[1],
            z: home.pos[2],
        };
        self.teleport_player_with_effects(
            &merc,
            position,
            home.rotation.to_radians(),
            i8::try_from(home.floor_level).unwrap_or(0),
        )
        .await;
    }

    async fn push_mercenary_duties(&self, contract: &ActiveMercenary) {
        let emp = PlayerId::of_character(contract.row.employer_character_id);
        let merc = PlayerId::of_character(contract.row.mercenary_character_id);
        let in_range = self.players_in_escort_range(emp, merc).await;
        let now = now_ms();
        let emp_duty = duty_view(contract, true, in_range, now);
        let merc_duty = duty_view(contract, false, in_range, now);
        self.send_direct_message(
            &emp,
            ServerMessage::MercenaryDuty {
                duty: Some(emp_duty),
            },
        )
        .await;
        self.send_direct_message(
            &merc,
            ServerMessage::MercenaryDuty {
                duty: Some(merc_duty),
            },
        )
        .await;
        if contract.row.official {
            self.send_direct_message(
                &merc,
                ServerMessage::MercenaryPosting {
                    posting: Some(posting_for(contract)),
                },
            )
            .await;
        }
        let mut office = self
            .mercenary_office
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(live) = office.contracts.get_mut(&contract.row.id) {
            live.last_sent_duty = Some((in_range, live.row.escorted_ticks, live.stance));
        }
    }

    pub(super) async fn mercenary_duty_message(
        &self,
        player_id: &PlayerId,
    ) -> Option<ServerMessage> {
        let contract = self
            .mercenary_office
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contract_for(player_id)
            .cloned()?;
        let emp = PlayerId::of_character(contract.row.employer_character_id);
        let merc = PlayerId::of_character(contract.row.mercenary_character_id);
        let in_range = self.players_in_escort_range(emp, merc).await;
        Some(ServerMessage::MercenaryDuty {
            duty: Some(duty_view(&contract, emp == *player_id, in_range, now_ms())),
        })
    }

    pub async fn resend_mercenary_state(&self, player_id: &PlayerId, auth: &AuthService) {
        if !self.load_mercenary_office(auth).await {
            return;
        }
        let Some(contract) = self
            .mercenary_office
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contract_for(player_id)
            .cloned()
        else {
            return;
        };
        let emp = PlayerId::of_character(contract.row.employer_character_id);
        let merc = PlayerId::of_character(contract.row.mercenary_character_id);
        let both_online = {
            let players = self.players.read().await;
            players.contains_key(&emp) && players.contains_key(&merc)
        };
        if both_online {
            self.join_mercenary_party(&emp, &merc).await;
        }
        let in_range = self.players_in_escort_range(emp, merc).await;
        self.send_direct_message(
            player_id,
            ServerMessage::MercenaryDuty {
                duty: Some(duty_view(&contract, emp == *player_id, in_range, now_ms())),
            },
        )
        .await;
        if contract.row.official && merc == *player_id {
            self.send_direct_message(
                player_id,
                ServerMessage::MercenaryPosting {
                    posting: Some(posting_for(&contract)),
                },
            )
            .await;
        }
    }

    async fn send_mercenary_roster(
        &self,
        player_id: &PlayerId,
        npc_player_id: &PlayerId,
        auth: &AuthService,
    ) {
        if !self.load_mercenary_office(auth).await {
            return;
        }
        let Some((viewer_level, viewer_cid)) = self
            .players
            .read()
            .await
            .get(player_id)
            .map(|p| (p.level.max(1), player_id.character_id()))
        else {
            return;
        };
        let official_names = official_mercenary_names();
        let auth_copy = auth.clone();
        let roster_data =
            match auth_db(move || auth_copy.mercenary_roster_data(&official_names, viewer_cid))
                .await
            {
                Ok(data) => data,
                Err(error) => {
                    warn!(%error, "Failed to read mercenary roster");
                    return;
                }
            };

        let now = now_ms();
        let (hired_pids, contracts) = {
            let office = self
                .mercenary_office
                .read()
                .unwrap_or_else(|e| e.into_inner());
            let hired: HashSet<PlayerId> = office.by_mercenary.keys().copied().collect();
            let mut mine = Vec::new();
            if let Some(c) = office
                .by_employer
                .get(player_id)
                .and_then(|id| office.contracts.get(id))
            {
                mine.push(contract_view(c, viewer_cid, now));
            }
            if let Some(c) = office
                .by_mercenary
                .get(player_id)
                .and_then(|id| office.contracts.get(id))
            {
                if !mine.iter().any(|v| v.contract_id == c.row.id) {
                    mine.push(contract_view(c, viewer_cid, now));
                }
            }
            (hired, mine)
        };

        let mut entries: Vec<MercenaryRosterEntry> =
            Vec::with_capacity(roster_data.officials.len() + roster_data.applicants.len());
        for (app, official) in roster_data
            .officials
            .into_iter()
            .map(|a| (a, true))
            .chain(roster_data.applicants.into_iter().map(|a| (a, false)))
        {
            let pid = PlayerId::of_character(app.character_id);
            entries.push(MercenaryRosterEntry {
                character_id: app.character_id,
                name: app.name,
                official,
                class: app.class,
                female: app.female,
                level: app.level,
                guard: app.guard,
                weapon_def_id: app.weapon_def_id,
                weapon_enchant: app.weapon_enchant,
                hourly_rate: app.hourly_rate,
                intro: app.intro,
                online: false,
                hired: hired_pids.contains(&pid),
                record: roster_data
                    .records
                    .get(&app.character_id)
                    .cloned()
                    .unwrap_or_default(),
            });
        }

        // Overlay live stats in four single non-nested read locks.
        {
            let players = self.players.read().await;
            for entry in &mut entries {
                let pid = PlayerId::of_character(entry.character_id);
                if let Some(p) = players.get(&pid) {
                    entry.online = true;
                    entry.level = p.level.max(1);
                }
                if !entry.official {
                    entry.hourly_rate = clamp_rate(entry.level, entry.hourly_rate);
                }
            }
        }
        let mut live_guards: Vec<Option<i32>> = vec![None; entries.len()];
        {
            let chars = self.player_characters.read().await;
            for (i, entry) in entries.iter().enumerate() {
                if entry.online {
                    let pid = PlayerId::of_character(entry.character_id);
                    let base = chars.get(&pid).map_or(10, |(_, a)| i32::from(a.guard));
                    live_guards[i] = Some(base);
                }
            }
        }
        {
            let inventories = self.inventories.read().await;
            for (i, entry) in entries.iter_mut().enumerate() {
                if !entry.online {
                    continue;
                }
                let pid = PlayerId::of_character(entry.character_id);
                if let Some(inv) = inventories.get(&pid) {
                    if let Some(g) = &mut live_guards[i] {
                        *g += self.equipped_guard(inv);
                    }
                    if let Some(item) = inv.equipped.get(&EquipSlot::MainHand) {
                        entry.weapon_def_id = Some(item.item_def_id.clone());
                        entry.weapon_enchant = item.enchant;
                    }
                }
            }
        }
        {
            let abilities = self.abilities.read().await;
            for (i, entry) in entries.iter_mut().enumerate() {
                if let Some(base) = live_guards[i] {
                    let pid = PlayerId::of_character(entry.character_id);
                    entry.guard = abilities.guard(&pid, base).clamp(0, 255) as u8;
                }
            }
        }

        let (min_rate, max_rate) = rate_band(viewer_level);
        let (listed, hourly_rate, intro) = match roster_data.listing {
            Some((rate, intro)) => (true, clamp_rate(viewer_level, rate), Some(intro)),
            None => (false, base_hourly_rate(viewer_level), None),
        };
        let offers = roster_data
            .offers
            .iter()
            .map(|o| offer_view(o, now))
            .collect();

        self.send_direct_message(
            player_id,
            ServerMessage::MercenaryRoster {
                npc_player_id: *npc_player_id,
                employer_level: viewer_level,
                entries,
                listed,
                hourly_rate,
                min_rate,
                max_rate,
                intro,
                offers,
                contracts,
            },
        )
        .await;
    }

    pub async fn mercenary_desk_visit(
        &self,
        player_id: &PlayerId,
        npc_player_id: &PlayerId,
        auth: &AuthService,
    ) {
        if !self.before_the_manager(player_id, npc_player_id).await {
            return;
        }
        self.send_mercenary_roster(player_id, npc_player_id, auth)
            .await;
    }

    pub async fn mercenary_apply(
        &self,
        player_id: &PlayerId,
        npc_player_id: &PlayerId,
        hourly_rate: i64,
        intro: &str,
        auth: &AuthService,
    ) {
        if !self.before_the_manager(player_id, npc_player_id).await {
            return;
        }
        let info = self
            .players
            .read()
            .await
            .get(player_id)
            .map(|p| (p.is_official_npc, p.level.max(1)));
        let Some((false, level)) = info else {
            return;
        };
        let intro: String = intro.trim().chars().take(INTRO_MAX_CHARS).collect();
        let character_id = player_id.character_id();
        let auth_copy = auth.clone();
        match auth_db(move || auth_copy.mercenary_apply(character_id, level, hourly_rate, &intro))
            .await
        {
            Ok(rate) => {
                info!(character_id, rate, "mercenary applicant listed");
                self.send_mercenary_roster(player_id, npc_player_id, auth)
                    .await;
            }
            Err(error) => {
                warn!(%error, "Failed to list mercenary applicant");
            }
        }
    }

    pub async fn mercenary_withdraw(&self, player_id: &PlayerId, auth: &AuthService) {
        let character_id = player_id.character_id();
        let auth_copy = auth.clone();
        if let Err(error) = auth_db(move || auth_copy.mercenary_withdraw(character_id)).await {
            warn!(%error, "Failed to withdraw mercenary listing");
            return;
        }
        self.send_system_message(
            player_id,
            localized(
                "server.mercenaryWithdrawn",
                "You are off the mercenary roster.",
            ),
        )
        .await;
    }

    pub async fn mercenary_offer(
        &self,
        player_id: &PlayerId,
        npc_player_id: &PlayerId,
        mercenary_character_id: i64,
        auth: &AuthService,
    ) {
        if !self.before_the_manager(player_id, npc_player_id).await
            || !self.load_mercenary_office(auth).await
        {
            return;
        }
        let merc_pid = PlayerId::of_character(mercenary_character_id);
        let (employer_info, merc_online_info) = {
            let players = self.players.read().await;
            let emp = players
                .get(player_id)
                .map(|p| (p.is_official_npc, p.level.max(1), p.name.clone()));
            let merc = players.get(&merc_pid).map(|p| {
                (
                    if p.is_official_npc {
                        npc_defs().mercenary_rate(&p.name)
                    } else {
                        None
                    },
                    p.level.max(1),
                    p.name.clone(),
                )
            });
            (emp, merc)
        };
        let Some((false, employer_level, employer_name)) = employer_info else {
            return;
        };
        let Some((official_rate, merc_level, merc_name)) = merc_online_info else {
            self.send_system_message(
                player_id,
                localized(
                    "server.mercenaryOffline",
                    "That mercenary is not online right now.",
                ),
            )
            .await;
            return;
        };

        if !level_allowed(employer_level, merc_level) {
            self.send_system_message(player_id, mercenary_refusal(LEVEL_TOO_HIGH))
                .await;
            return;
        }

        if let Err(reason) = self.can_join_mercenary_party(player_id, &merc_pid).await {
            self.send_system_message(player_id, mercenary_refusal(reason))
                .await;
            return;
        }

        if let Some(rate) = official_rate {
            let employer_cid = player_id.character_id();
            let auth_copy = auth.clone();
            let escrow = match auth_db(move || auth_copy.first_official_hire(employer_cid)).await {
                Ok(true) => 0,
                Ok(false) => rate,
                Err(error) => {
                    warn!(%error, "Failed to check official mercenary hire history");
                    return;
                }
            };
            let auth_copy = auth.clone();
            let signed = self
                .estate_gold_write(player_id, escrow, 0, move |mut character, rows| {
                    character.gold -= escrow;
                    auth_copy.sign_mercenary_contract(
                        employer_cid,
                        mercenary_character_id,
                        employer_level,
                        escrow,
                        true,
                        None,
                        (character, rows),
                    )
                })
                .await;
            match signed {
                Ok(row) => {
                    self.activate_mercenary_contract(row).await;
                    self.send_mercenary_roster(player_id, npc_player_id, auth)
                        .await;
                }
                Err(reason) => {
                    self.send_system_message(player_id, mercenary_refusal(reason))
                        .await;
                }
            }
            return;
        }

        let employer_gold = self
            .player_gold
            .read()
            .await
            .get(player_id)
            .copied()
            .unwrap_or(0);
        let employer_cid = player_id.character_id();
        let auth_copy = auth.clone();
        let offered = auth_db(move || {
            auth_copy.create_mercenary_offer(
                employer_cid,
                mercenary_character_id,
                employer_level,
                employer_gold,
            )
        })
        .await;
        match offered {
            Ok(Ok(offer_row)) => {
                let view = offer_view(&offer_row, now_ms());
                self.send_direct_message(
                    &merc_pid,
                    ServerMessage::MercenaryOfferReceived { offer: view },
                )
                .await;
                self.send_system_message(
                    player_id,
                    localized(
                        "server.mercenaryOfferSent",
                        format!("Hire offer sent to {merc_name}. Waiting for a response."),
                    )
                    .with_param("name", merc_name),
                )
                .await;
                self.send_system_message(
                    &merc_pid,
                    localized(
                        "server.mercenaryOfferIncoming",
                        format!(
                            "{employer_name} (Lv.{employer_level}) offered to hire you as a mercenary for {}.",
                            format_copper(offer_row.hourly_rate)
                        ),
                    )
                    .with_param("name", employer_name)
                    .with_param("level", employer_level.to_string())
                    .with_param("wage", format_copper(offer_row.hourly_rate)),
                )
                .await;
            }
            Ok(Err(reason)) => {
                self.send_system_message(player_id, mercenary_refusal(reason))
                    .await;
            }
            Err(error) => {
                warn!(%error, "Failed to create mercenary offer");
            }
        }
    }

    pub async fn mercenary_offer_respond(
        &self,
        player_id: &PlayerId,
        offer_id: i64,
        accept: bool,
        auth: &AuthService,
    ) {
        if !self.load_mercenary_office(auth).await {
            return;
        }
        let merc_cid = player_id.character_id();
        let auth_copy = auth.clone();
        let offer = match auth_db(move || auth_copy.get_mercenary_offer(offer_id, merc_cid)).await {
            Ok(Some(o)) => o,
            Ok(None) => {
                self.send_system_message(player_id, mercenary_refusal("That offer has expired."))
                    .await;
                return;
            }
            Err(error) => {
                warn!(%error, "Failed to load mercenary offer");
                return;
            }
        };

        let employer_pid = PlayerId::of_character(offer.employer_character_id);
        let (employer_level, merc_level, merc_name) = {
            let players = self.players.read().await;
            let emp_lvl = players.get(&employer_pid).map(|p| p.level.max(1));
            let (m_lvl, m_name) = players
                .get(player_id)
                .map(|p| (p.level.max(1), p.name.clone()))
                .unwrap_or_else(|| (1, String::new()));
            (emp_lvl, m_lvl, m_name)
        };

        if !accept {
            let auth_copy = auth.clone();
            let _ = auth_db(move || auth_copy.delete_mercenary_offer(offer_id, merc_cid)).await;
            self.send_system_message(
                &employer_pid,
                localized(
                    "server.mercenaryOfferDeclined",
                    format!("{merc_name} declined your mercenary offer."),
                )
                .with_param("name", merc_name),
            )
            .await;
            return;
        }

        let Some(employer_level) = employer_level else {
            let auth_copy = auth.clone();
            let _ = auth_db(move || auth_copy.delete_mercenary_offer(offer_id, merc_cid)).await;
            self.send_system_message(
                player_id,
                localized(
                    "server.mercenaryEmployerOffline",
                    "That employer is no longer online.",
                ),
            )
            .await;
            return;
        };
        if !level_allowed(employer_level, merc_level) {
            self.send_system_message(player_id, mercenary_refusal(LEVEL_TOO_HIGH))
                .await;
            return;
        }

        if let Err(reason) = self
            .can_join_mercenary_party(&employer_pid, player_id)
            .await
        {
            self.send_system_message(player_id, mercenary_refusal(reason))
                .await;
            return;
        }

        let escrow = clamp_rate(merc_level, offer.hourly_rate);
        let total_cost = escrow + office_fee(escrow);
        let auth_copy = auth.clone();
        let employer_cid = offer.employer_character_id;
        let signed = self
            .estate_gold_write(&employer_pid, total_cost, 0, move |mut character, rows| {
                character.gold -= total_cost;
                auth_copy.sign_mercenary_contract(
                    employer_cid,
                    merc_cid,
                    employer_level,
                    escrow,
                    false,
                    Some(offer_id),
                    (character, rows),
                )
            })
            .await;
        match signed {
            Ok(row) => {
                self.activate_mercenary_contract(row).await;
            }
            Err(reason) => {
                self.send_system_message(player_id, mercenary_refusal(reason))
                    .await;
                self.send_system_message(&employer_pid, mercenary_refusal(reason))
                    .await;
            }
        }
    }

    async fn activate_mercenary_contract(&self, row: MercenaryContractRow) {
        let emp = PlayerId::of_character(row.employer_character_id);
        let merc = PlayerId::of_character(row.mercenary_character_id);
        let contract = ActiveMercenary {
            row: row.clone(),
            stance: MercenaryStance::Guard,
            checked_ticks: 0,
            official_died: false,
            far_since_ms: None,
            last_sent_duty: None,
        };
        self.mercenary_office
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(contract.clone());
        self.join_mercenary_party(&emp, &merc).await;
        self.push_mercenary_duties(&contract).await;

        info!(
            contract = row.id,
            employer = %row.employer_name,
            mercenary = %row.mercenary_name,
            official = row.official,
            escrow = row.escrow,
            fee = row.fee,
            "mercenary contract signed"
        );
        self.send_system_message(
            &emp,
            localized(
                "server.mercenaryHired",
                format!(
                    "{} is now hired as your mercenary for 8 hours ({}).",
                    row.mercenary_name,
                    format_copper(row.escrow)
                ),
            )
            .with_param("name", row.mercenary_name.clone())
            .with_param("wage", format_copper(row.escrow)),
        )
        .await;
        self.send_system_message(
            &merc,
            localized(
                "server.mercenaryStarted",
                format!(
                    "You are now escorting {} for 8 hours ({}). Stay within 40m to earn full pay.",
                    row.employer_name,
                    format_copper(row.escrow)
                ),
            )
            .with_param("name", row.employer_name.clone())
            .with_param("wage", format_copper(row.escrow)),
        )
        .await;
    }

    pub async fn mercenary_set_stance(
        &self,
        player_id: &PlayerId,
        contract_id: i64,
        stance: MercenaryStance,
    ) {
        let updated = {
            let mut office = self
                .mercenary_office
                .write()
                .unwrap_or_else(|e| e.into_inner());
            let Some(contract) = office.contracts.get_mut(&contract_id) else {
                return;
            };
            if PlayerId::of_character(contract.row.employer_character_id) != *player_id {
                return;
            }
            contract.stance = stance;
            contract.clone()
        };
        self.push_mercenary_duties(&updated).await;
    }

    pub async fn mercenary_end_contract(
        &self,
        player_id: &PlayerId,
        contract_id: i64,
        auth: &AuthService,
    ) {
        if !self.load_mercenary_office(auth).await {
            return;
        }
        let reason = {
            let office = self
                .mercenary_office
                .read()
                .unwrap_or_else(|e| e.into_inner());
            let Some(contract) = office.contracts.get(&contract_id) else {
                return;
            };
            let cid = player_id.character_id();
            if contract.row.employer_character_id == cid {
                MercenaryEndReason::EmployerEnded
            } else if contract.row.mercenary_character_id == cid {
                MercenaryEndReason::MercenaryQuit
            } else {
                return;
            }
        };
        self.settle_and_end_mercenary(contract_id, reason, now_ms(), auth)
            .await;
    }

    async fn build_mercenary_pay(&self, player_id: &PlayerId, amount: i64) -> (bool, MercenaryPay) {
        if amount <= 0 {
            return (false, MercenaryPay::Offline);
        }
        let Some(mut save) = self.get_player_save_data(player_id).await else {
            return (false, MercenaryPay::Offline);
        };
        let rows = self
            .inventories
            .read()
            .await
            .get(player_id)
            .map(serialize_inventory)
            .unwrap_or_default();
        let cur = self
            .player_gold
            .read()
            .await
            .get(player_id)
            .copied()
            .unwrap_or(save.gold);
        save.gold = cur + amount;
        (true, MercenaryPay::Online(Box::new((save, rows))))
    }

    async fn credit_online_payout(&self, player_id: &PlayerId, amount: i64) {
        self.adjust_gold(player_id, amount).await;
        self.mark_dirty(player_id).await;
        self.send_gold_update(player_id).await;
    }

    async fn settle_and_end_mercenary(
        &self,
        contract_id: i64,
        reason: MercenaryEndReason,
        now: i64,
        auth: &AuthService,
    ) {
        let Some(mut contract) = self
            .mercenary_office
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(contract_id)
        else {
            return;
        };
        let emp_pid = PlayerId::of_character(contract.row.employer_character_id);
        let merc_pid = PlayerId::of_character(contract.row.mercenary_character_id);
        if matches!(
            reason,
            MercenaryEndReason::Completed | MercenaryEndReason::EmployerEnded
        ) {
            let in_range = self.players_in_escort_range(emp_pid, merc_pid).await;
            contract.check_escort(now, in_range);
        }
        let row = contract.row;
        let clamped_ticks = row.escorted_ticks.min(row.total_ticks);
        let wage = if reason == MercenaryEndReason::MercenaryQuit {
            0
        } else {
            contract_wage(row.escrow, clamped_ticks, row.total_ticks)
        };
        let refund = row.escrow.saturating_sub(wage);

        let settled = {
            let _persistence = self.persistence_lock.lock().await;
            let (emp_online, emp_pay) = self.build_mercenary_pay(&emp_pid, refund).await;
            let (merc_online, merc_pay) = if row.official {
                (false, MercenaryPay::Burn)
            } else {
                self.build_mercenary_pay(&merc_pid, wage).await
            };

            let auth_copy = auth.clone();
            let result = auth_db(move || {
                auth_copy.end_mercenary_contract(
                    contract_id,
                    clamped_ticks,
                    reason,
                    emp_pay,
                    merc_pay,
                )
            })
            .await;

            match result {
                Ok(Some((paid, refunded))) => {
                    if emp_online && refunded > 0 {
                        self.credit_online_payout(&emp_pid, refunded).await;
                    }
                    if merc_online && paid > 0 {
                        self.credit_online_payout(&merc_pid, paid).await;
                    }
                    Some((paid, refunded))
                }
                Ok(None) => None,
                Err(error) => {
                    warn!(%error, contract_id, "Failed to settle mercenary contract");
                    None
                }
            }
        };

        let Some((paid, refunded)) = settled else {
            return;
        };

        info!(
            contract = contract_id,
            employer = %row.employer_name,
            mercenary = %row.mercenary_name,
            reason = reason.code(),
            escorted = clamped_ticks,
            total = row.total_ticks,
            wage = paid,
            refund = refunded,
            "mercenary contract ended"
        );

        self.send_direct_message(&emp_pid, ServerMessage::MercenaryDuty { duty: None })
            .await;
        self.send_direct_message(&merc_pid, ServerMessage::MercenaryDuty { duty: None })
            .await;

        self.leave_party(&merc_pid).await;
        if row.official {
            self.recall_official_mercenary(&row).await;
        }

        let emp_msg = match reason {
            MercenaryEndReason::Completed => localized(
                "server.mercenaryCompletedEmployer",
                format!(
                    "{}'s mercenary contract finished ({}/{}). Refunded {}.",
                    row.mercenary_name,
                    clamped_ticks,
                    row.total_ticks,
                    format_copper(refunded)
                ),
            ),
            MercenaryEndReason::EmployerEnded => localized(
                "server.mercenaryEndedEmployer",
                format!(
                    "Ended {}'s mercenary contract ({}/{}). Refunded {}.",
                    row.mercenary_name,
                    clamped_ticks,
                    row.total_ticks,
                    format_copper(refunded)
                ),
            ),
            MercenaryEndReason::MercenaryQuit => localized(
                "server.mercenaryQuitEmployer",
                format!(
                    "{} quit the mercenary contract. Full escrow ({}) refunded.",
                    row.mercenary_name,
                    format_copper(refunded)
                ),
            ),
            MercenaryEndReason::OfficialDied => localized(
                "server.mercenaryDiedEmployer",
                format!(
                    "{} fell in battle and returned to the office ({}/{}). Refunded {}.",
                    row.mercenary_name,
                    clamped_ticks,
                    row.total_ticks,
                    format_copper(refunded)
                ),
            ),
        }
        .with_param("name", row.mercenary_name.clone())
        .with_param("escorted", clamped_ticks.to_string())
        .with_param("total", row.total_ticks.to_string())
        .with_param("refund", format_copper(refunded));
        self.send_system_message(&emp_pid, emp_msg).await;

        if !row.official {
            let merc_msg = match reason {
                MercenaryEndReason::MercenaryQuit => localized(
                    "server.mercenaryQuitSelf",
                    "You quit the mercenary contract and received no pay.",
                ),
                _ => localized(
                    "server.mercenaryPaidSelf",
                    format!(
                        "Mercenary contract with {} ended ({}/{}). Earned {}.",
                        row.employer_name,
                        clamped_ticks,
                        row.total_ticks,
                        format_copper(paid)
                    ),
                )
                .with_param("name", row.employer_name.clone())
                .with_param("escorted", clamped_ticks.to_string())
                .with_param("total", row.total_ticks.to_string())
                .with_param("wage", format_copper(paid)),
            };
            self.send_system_message(&merc_pid, merc_msg).await;
        }
    }

    pub async fn tick_mercenaries(&self, auth: &AuthService) {
        if !self.load_mercenary_office(auth).await {
            return;
        }
        self.tick_mercenaries_at(auth, now_ms()).await;
    }

    pub(super) async fn tick_mercenaries_at(&self, auth: &AuthService, now: i64) {
        let (to_end, active) = {
            let office = self
                .mercenary_office
                .read()
                .unwrap_or_else(|e| e.into_inner());
            if office.contracts.is_empty() {
                return;
            }
            let mut to_end = Vec::new();
            let mut active = Vec::with_capacity(office.contracts.len());
            for c in office.contracts.values() {
                if c.official_died {
                    to_end.push((c.row.id, MercenaryEndReason::OfficialDied));
                } else if now >= c.row.ends_ms {
                    to_end.push((c.row.id, MercenaryEndReason::Completed));
                } else {
                    active.push((
                        c.row.id,
                        PlayerId::of_character(c.row.employer_character_id),
                        PlayerId::of_character(c.row.mercenary_character_id),
                        c.row.official,
                    ));
                }
            }
            (to_end, active)
        };

        for (cid, reason) in to_end {
            self.settle_and_end_mercenary(cid, reason, now, auth).await;
        }
        if active.is_empty() {
            return;
        }

        let escort_range_sq = ESCORT_RANGE_M * ESCORT_RANGE_M;
        let catchup_dist_sq = SURFACE_CATCHUP_DIST_M * SURFACE_CATCHUP_DIST_M;
        let observations: Vec<_> = {
            let players = self.players.read().await;
            active
                .into_iter()
                .map(|(cid, emp, merc, official)| {
                    let (in_range, catchup_dest) = match (players.get(&emp), players.get(&merc)) {
                        (Some(e), Some(m)) if e.health > 0 && m.health > 0 => {
                            let d2 = reachable_dist_sq(
                                e.position,
                                e.floor_level,
                                m.position,
                                m.floor_level,
                            );
                            let in_range = d2.is_some_and(|v| v <= escort_range_sq);
                            let catchup = if official && e.floor_level >= 0 {
                                let far = d2.is_none_or(|v| v > catchup_dist_sq);
                                far.then_some((e.position, e.floor_level))
                            } else {
                                None
                            };
                            (in_range, catchup)
                        }
                        _ => (false, None),
                    };
                    (cid, emp, merc, in_range, catchup_dest)
                })
                .collect()
        };

        let mut teleports = Vec::new();
        let mut dirty_ticks = Vec::new();
        let mut duty_updates = Vec::new();
        {
            let mut office = self
                .mercenary_office
                .write()
                .unwrap_or_else(|e| e.into_inner());
            for (cid, emp, merc, in_range, catchup_dest) in observations {
                let Some(live) = office.contracts.get_mut(&cid) else {
                    continue;
                };
                if live.row.official {
                    if let Some(dest) = catchup_dest {
                        let since = *live.far_since_ms.get_or_insert(now);
                        if now - since >= SURFACE_CATCHUP_WAIT_MS {
                            live.far_since_ms = None;
                            teleports.push((merc, dest.0, dest.1));
                        }
                    } else {
                        live.far_since_ms = None;
                    }
                }

                let ticked = live.check_escort(now, in_range);
                if ticked && in_range {
                    dirty_ticks.push((cid, live.row.escorted_ticks));
                }

                let key = (in_range, live.row.escorted_ticks, live.stance);
                if ticked || live.last_sent_duty != Some(key) {
                    live.last_sent_duty = Some(key);
                    duty_updates.push((
                        emp,
                        duty_view(live, true, in_range, now),
                        merc,
                        duty_view(live, false, in_range, now),
                    ));
                }
            }
        }

        if !dirty_ticks.is_empty() {
            let auth_copy = auth.clone();
            if let Err(error) =
                auth_db(move || auth_copy.save_mercenary_ticks_batch(&dirty_ticks)).await
            {
                warn!(%error, "Failed to save mercenary escort ticks");
            }
        }
        for (merc, pos, floor) in teleports {
            self.teleport_player_with_effects(&merc, pos, 0.0, floor)
                .await;
        }
        for (emp, emp_duty, merc, merc_duty) in duty_updates {
            self.send_direct_message(
                &emp,
                ServerMessage::MercenaryDuty {
                    duty: Some(emp_duty),
                },
            )
            .await;
            self.send_direct_message(
                &merc,
                ServerMessage::MercenaryDuty {
                    duty: Some(merc_duty),
                },
            )
            .await;
        }
    }
}
