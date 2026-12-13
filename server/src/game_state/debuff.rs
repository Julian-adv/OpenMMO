//! Timed debuffs on players (doc/DEBUFF.md): food poisoning, bleeding, wet,
//! cold, alcohol.
//!
//! Active debuffs ride in `HungerData` so one lock answers "what multipliers
//! apply to this player" and official NPCs stay exempt for free. Rolls,
//! expiry and damage ticks are server-side; the owner gets `DebuffUpdate` on
//! change only.

use crate::debuff_defs::{debuff_def, DebuffDef};
use futures_util::{stream, StreamExt};
use onlinerpg_shared::ability::BATTLE_HYMN_SPEED_MULT;
use onlinerpg_shared::debuff::ActiveDebuffState;
use onlinerpg_shared::weather::{precip_at, Precip};
use onlinerpg_shared::{PlayerId, Position, ServerMessage};
use rand::Rng;
use std::time::Duration;
use tokio::time::Instant;

use super::hunger::HungerData;

pub(crate) const WET_DEBUFF_ID: &str = "wet";
pub(crate) const COLD_DEBUFF_ID: &str = "cold";
/// Drinks within this window count together toward the next stage.
const ALCOHOL_WINDOW: Duration = Duration::from_secs(10 * 60);
/// One unit lifts, two slow, three and beyond stagger — a beer is one unit,
/// a wine two (`items.csv` `alcohol`).
const ALCOHOL_STAGES: [&str; 3] = ["tipsy", "drunk", "wasted"];
/// Water this deep at a step's end soaks the walker: ankle-deep puddles and
/// the shallowest river margins don't count.
const WET_DEPTH_M: f32 = 0.4;
/// Wet or cold is only refreshed once its remaining time drops below this, so
/// wading costs one terrain sample per player per refresh window instead of
/// one per movement tick.
const REFRESH_BELOW: Duration = Duration::from_secs(300);
const RAIN_SOAK_SECS: f32 = 10.0 * 60.0 / super::time::GAME_SECONDS_PER_REAL_SECOND as f32;
const COLD_SOAK_SECS: f32 = 2.0 * RAIN_SOAK_SECS;
const EXPOSURE_MIN: f32 = 0.02;
/// Debuffs a lit campfire dries or warms off.
const CAMPFIRE_CLEARS: [&str; 2] = [WET_DEBUFF_ID, COLD_DEBUFF_ID];
/// Movement ticks (200 ms) per water-check round: every mover is checked on
/// one of them, so an unsoaked crowd samples terrain at ~1 Hz each.
const WATER_CHECK_TICKS: u64 = 5;
/// Depth samples in flight at once. Warm tiles make each one microseconds, so
/// this only matters on a cold cache — where it turns a reconnect wave's
/// first-touch tile reads from a serial stall into a bounded fan-out.
const WATER_CHECK_CONCURRENCY: usize = 16;
/// Seconds burned off the soaking (or chill) per second spent by a lit
/// campfire, clearing a full 450 s in 45 s of sitting.
const CAMPFIRE_DRY_SECS_PER_SEC: u32 = 10;

pub(crate) struct ActiveDebuff {
    pub def: &'static DebuffDef,
    pub until: Instant,
}

impl HungerData {
    /// Inclusive so a sweep landing exactly on `until` still ticks once
    /// before `tick_debuffs` drops it.
    fn active(&self, now: Instant) -> impl Iterator<Item = &ActiveDebuff> {
        self.debuffs.iter().filter(move |d| d.until >= now)
    }

    pub(super) fn hymn_active(&self, now: Instant) -> bool {
        self.hymn_until.is_some_and(|until| until >= now)
    }

    /// Battle Hymn rides along: a buff, but the same multiplier.
    pub(super) fn debuff_mults(&self, now: Instant) -> (f32, f32, f32) {
        let hymn = if self.hymn_active(now) {
            BATTLE_HYMN_SPEED_MULT
        } else {
            1.0
        };
        self.active(now).fold((hymn, hymn, 1.0), |(m, a, c), d| {
            (
                m * d.def.move_mult,
                a * d.def.attack_mult,
                c * d.def.carry_mult,
            )
        })
    }

    pub(super) fn next_attack_mult_change(&self, now: Instant) -> Option<Duration> {
        self.active(now)
            .filter(|d| d.def.attack_mult != 1.0)
            .map(|d| d.until)
            .chain(self.hymn_until.filter(|until| *until >= now))
            .map(|until| until.duration_since(now))
            .min()
    }

    pub(super) fn guard_bonus(&self, now: Instant) -> i32 {
        self.active(now).map(|d| d.def.guard_bonus).sum()
    }

    /// (max mana, mana regen) multipliers.
    pub(super) fn mana_mults(&self, now: Instant) -> (f32, f32) {
        self.active(now).fold((1.0, 1.0), |(max, regen), d| {
            (max * d.def.max_mana_mult, regen * d.def.mana_regen_mult)
        })
    }

    pub(super) fn combat_mods(&self, now: Instant) -> (i32, i32) {
        self.active(now).fold((0, 0), |(hit, damage), d| {
            (hit + d.def.hit_mod, damage + d.def.weapon_damage)
        })
    }

    pub(super) fn debuff_drain_mult(&self, now: Instant) -> f32 {
        self.active(now).map(|d| d.def.drain_mult).product()
    }

    pub(super) fn xp_mult(&self, now: Instant) -> f32 {
        self.active(now).map(|d| d.def.xp_mult).product()
    }

    /// The `lasting` buff and its whole seconds left, for the character row.
    pub(super) fn lasting_for_save(&self, now: Instant) -> Option<(String, u32)> {
        self.active(now).find(|d| d.def.lasting).and_then(|d| {
            let secs = d.until.saturating_duration_since(now).as_secs() as u32;
            (secs > 0).then(|| (d.def.id.clone(), secs))
        })
    }

    pub(super) fn debuff_blocks_regen(&self, now: Instant) -> bool {
        self.active(now).any(|d| d.def.blocks_regen)
    }

    /// One entry per id, so the first match is the answer.
    fn remaining(&self, id: &str, now: Instant) -> Duration {
        self.active(now)
            .find(|d| d.def.id == id)
            .map_or(Duration::ZERO, |d| d.until.saturating_duration_since(now))
    }

    fn armor_weight_mult(&self, now: Instant) -> f32 {
        self.active(now).map(|d| d.def.armor_weight_mult).product()
    }

    fn petrified(&self) -> bool {
        self.debuffs.iter().any(|d| d.def.petrifies)
    }

    fn carries(&self, id: &str, now: Instant) -> bool {
        self.active(now).any(|d| d.def.id == id)
    }

    fn debuff_dps(&self, now: Instant) -> u32 {
        self.active(now).map(|d| d.def.dps).sum()
    }

    fn damaging_debuff_ids(&self, now: Instant) -> String {
        self.active(now)
            .filter(|d| d.def.dps > 0)
            .map(|d| d.def.id.as_str())
            .collect::<Vec<_>>()
            .join("+")
    }

    fn debuff_msg(&self, now: Instant) -> ServerMessage {
        ServerMessage::DebuffUpdate {
            debuffs: self
                .active(now)
                .map(|d| ActiveDebuffState {
                    id: d.def.id.clone(),
                    remaining_ms: d.until.saturating_duration_since(now).as_millis() as u64,
                })
                .collect(),
        }
    }

    /// Both owner-only status messages: debuffs also move the multipliers.
    pub(super) fn status_msgs(&self, now: Instant) -> [ServerMessage; 2] {
        [self.debuff_msg(now), self.hunger_msg(now)]
    }
}

impl super::GameState {
    /// Roll `def_id`'s chance and apply (or refresh) it. `force` pins the
    /// roll for tests. False when it didn't land or the player is exempt.
    pub(crate) async fn inflict_debuff(
        &self,
        player_id: &PlayerId,
        def_id: &str,
        force: Option<bool>,
    ) -> bool {
        let Some(def) = debuff_def(def_id) else {
            return false;
        };
        // thread_rng is !Send — roll before any await.
        if !force.unwrap_or_else(|| rand::thread_rng().gen_range(0..100) < def.chance) {
            return false;
        }
        let now = Instant::now();
        let mut replaced = None;
        let msgs = {
            let mut hunger = self.hunger.write().await;
            let Some(data) = hunger.get_mut(player_id) else {
                return false;
            };
            let until = now + Duration::from_secs(def.duration_secs);
            match data.debuffs.iter_mut().find(|d| d.def.id == def.id) {
                // A refresh moves no multiplier, so the hunger side stays quiet.
                Some(active) => {
                    active.until = until;
                    vec![data.debuff_msg(now)]
                }
                None => {
                    if let Some(group) = &def.group {
                        replaced = data
                            .debuffs
                            .extract_if(.., |d| d.def.group.as_ref() == Some(group))
                            .next()
                            .map(|d| d.def);
                    }
                    data.debuffs.push(ActiveDebuff { def, until });
                    data.status_msgs(now).into()
                }
            }
        };
        self.wake_player_attack(player_id).await;
        for msg in msgs {
            self.send_direct_message(player_id, msg).await;
        }
        if def.lasting {
            self.refresh_meal_stats(player_id, def, replaced).await;
        }
        // Mirrored here rather than at the call site: every way of applying
        // `wet` comes through this function, and the flag must not depend on
        // which one did.
        if def.id == WET_DEBUFF_ID {
            self.set_player_wet(player_id, true).await;
        }
        if def.petrifies {
            self.turn_to_stone(player_id).await;
        }
        true
    }

    /// `units` of drink just went down: add them to the recent ones and move
    /// the player to that stage (the `alcohol` group makes it exclusive).
    /// No hunger entry (official NPC) means no drinking either.
    pub(crate) async fn apply_alcohol(&self, player_id: &PlayerId, units: u32) {
        if units == 0 {
            return;
        }
        let now = Instant::now();
        let total: u32 = {
            let mut hunger = self.hunger.write().await;
            let Some(data) = hunger.get_mut(player_id) else {
                return;
            };
            data.recent_drinks
                .retain(|(at, _)| now.duration_since(*at) < ALCOHOL_WINDOW);
            data.recent_drinks.push((now, units));
            data.recent_drinks.iter().map(|(_, u)| u).sum()
        };
        let stage = ALCOHOL_STAGES[(total as usize).min(ALCOHOL_STAGES.len()) - 1];
        self.inflict_debuff(player_id, stage, Some(true)).await;
    }

    async fn refresh_meal_stats(
        &self,
        id: &PlayerId,
        meal: &DebuffDef,
        replaced: Option<&DebuffDef>,
    ) {
        self.mark_dirty(id).await;
        if meal.max_mana_mult != 1.0 || replaced.is_some_and(|d| d.max_mana_mult != 1.0) {
            self.refresh_player_mana(id).await;
        }
        if meal.guard_bonus != 0 || replaced.is_some_and(|d| d.guard_bonus != 0) {
            self.send_direct_message(id, self.effective_stats(id).await.into())
                .await;
        }
    }

    /// Put a saved `lasting` buff back at login with the time it had left.
    pub(crate) async fn restore_lasting_buff(&self, player_id: &PlayerId, def_id: &str, secs: u32) {
        let Some(def) = debuff_def(def_id).filter(|def| def.lasting && secs > 0) else {
            return;
        };
        let secs = u64::from(secs).min(def.duration_secs);
        if let Some(data) = self.hunger.write().await.get_mut(player_id) {
            data.debuffs.retain(|d| d.def.id != def.id);
            data.debuffs.push(ActiveDebuff {
                def,
                until: Instant::now() + Duration::from_secs(secs),
            });
        }
    }

    /// Death drops every debuff but the `lasting` ones, and a Battle Hymn
    /// with them.
    pub(crate) async fn clear_debuffs(&self, player_id: &PlayerId) {
        let now = Instant::now();
        let (msgs, was_wet, was_stone, hymn) = {
            let mut hunger = self.hunger.write().await;
            let Some(data) = hunger.get_mut(player_id) else {
                return;
            };
            data.rain_exposure_secs = 0.0;
            data.cold_exposure_secs = 0.0;
            let hymn = data.hymn_until.take().is_some();
            if data.debuffs.iter().all(|d| d.def.lasting) && !hymn {
                return;
            }
            let was_wet = data.carries(WET_DEBUFF_ID, now);
            let was_stone = data.petrified();
            data.debuffs.retain(|d| d.def.lasting);
            (data.status_msgs(now), was_wet, was_stone, hymn)
        };
        self.wake_player_attack(player_id).await;
        for msg in msgs {
            self.send_direct_message(player_id, msg).await;
        }
        if hymn {
            self.send_buff_update(player_id).await;
        }
        if was_wet {
            self.set_player_wet(player_id, false).await;
        }
        if was_stone {
            self.set_player_petrified(player_id, false).await;
        }
    }

    /// 1s sweep: deal each active debuff's dps and each expiring one's
    /// `end_damage`, then drop the expired ones and expired Battle Hymns.
    /// Read-locked bail-out first: only a due tick or expiry may write-lock
    /// the 5,000 entries — a lingering dps-less debuff (food poisoning)
    /// must not, and an expired hymn touches only its own entry.
    pub async fn tick_debuffs(&self) {
        let now = Instant::now();
        let mut due = false;
        let mut spent_hymns: Vec<PlayerId> = Vec::new();
        {
            let hunger = self.hunger.read().await;
            for (pid, data) in hunger.iter() {
                if !due {
                    due = data.debuffs.iter().any(|d| d.until <= now || d.def.dps > 0);
                }
                if data.hymn_until.is_some_and(|until| until < now) {
                    spent_hymns.push(*pid);
                }
            }
        }
        if !due && spent_hymns.is_empty() {
            return;
        }
        let mut damage: Vec<(PlayerId, u32, String)> = Vec::new();
        let mut updates: Vec<(PlayerId, [ServerMessage; 2])> = Vec::new();
        let mut dried: Vec<PlayerId> = Vec::new();
        let mut thawed: Vec<PlayerId> = Vec::new();
        let mut unsung: Vec<PlayerId> = Vec::new();
        let mut expired_buffs = Vec::new();
        {
            let mut hunger = self.hunger.write().await;
            if due {
                for (pid, data) in hunger.iter_mut() {
                    if data.debuffs.is_empty() {
                        continue;
                    }
                    let dps = data.debuff_dps(now);
                    if dps > 0 {
                        damage.push((*pid, dps, data.damaging_debuff_ids(now)));
                    }
                    // The raw list, not `active()`: a timer already run down (or
                    // pulled into the past by a campfire) is still listed until
                    // the retain below drops it, and that drop is the drying.
                    for spent in data.debuffs.iter().filter(|d| d.until <= now) {
                        if spent.def.id == WET_DEBUFF_ID {
                            dried.push(*pid);
                        }
                        if spent.def.petrifies {
                            thawed.push(*pid);
                        }
                        if spent.def.lasting {
                            expired_buffs.push((*pid, spent.def));
                        }
                        if let Some(dice) = &spent.def.end_damage {
                            let hurt = crate::game::combat::roll_dice(dice);
                            damage.push((*pid, hurt, spent.def.id.clone()));
                        }
                    }
                    let before = data.debuffs.len();
                    data.debuffs.retain(|d| d.until > now);
                    if data.debuffs.len() != before {
                        updates.push((*pid, data.status_msgs(now)));
                    }
                }
            }
            for pid in spent_hymns {
                let Some(data) = hunger.get_mut(&pid) else {
                    continue;
                };
                // A bard may have renewed it since the read.
                if data.hymn_until.take_if(|until| *until < now).is_some() {
                    unsung.push(pid);
                    updates.push((pid, data.status_msgs(now)));
                }
            }
        }
        for (pid, msgs) in updates {
            self.wake_player_attack(&pid).await;
            for msg in msgs {
                self.send_direct_message(&pid, msg).await;
            }
        }
        for pid in unsung {
            self.send_buff_update(&pid).await;
        }
        for (pid, meal) in expired_buffs {
            self.refresh_meal_stats(&pid, meal, None).await;
        }
        self.clear_wet_flags(dried).await;
        for pid in thawed {
            self.set_player_petrified(&pid, false).await;
        }
        if !damage.is_empty() {
            self.apply_debuff_damage(damage).await;
        }
    }

    /// Movement-coupled soaking: a step ending in water (sea or river)
    /// applies `wet`, and wading refreshes it. A step onto a bridge deck is
    /// exempt by the server's own deck index and Y. Runs after
    /// `tick_player_movement` drops its locks — terrain sampling never
    /// happens under them — and skips anyone already soaked with time to
    /// spare, so only entries and near-expiry refreshes touch a tile.
    pub(super) async fn soak_movers(&self, steps: &[super::ambient_spawn::MoveStep]) {
        if steps.is_empty() {
            return;
        }
        let bucket = self
            .water_check_tick
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            % WATER_CHECK_TICKS;
        let now = Instant::now();
        let candidates: Vec<(PlayerId, onlinerpg_shared::Position)> = {
            let hunger = self.hunger.read().await;
            let decks = self.bridge_decks_read();
            steps
                .iter()
                .filter(|s| s.floor_level == 0 && s.player_id.get() % WATER_CHECK_TICKS == bucket)
                // A boat rides above the water it crosses.
                .filter(|s| !s.mount.is_some_and(|kind| kind.floats()))
                // No hunger entry (official NPCs) is the exemption, as
                // everywhere else in this module.
                .filter(|s| {
                    hunger
                        .get(&s.player_id)
                        .is_some_and(|d| d.remaining(WET_DEBUFF_ID, now) < REFRESH_BELOW)
                })
                // The mover's Y is server-derived, so it says whether they
                // are on the deck above or in the river beneath it.
                .filter(|s| {
                    let wx = onlinerpg_shared::wrap_world_x(s.to.x);
                    super::passability::bridge_deck_y(&decks, wx, s.to.z, s.to.y).is_none()
                })
                .map(|s| (s.player_id, s.to))
                .collect()
        };
        // Concurrently, and bounded: a cold tile costs two file reads, and
        // awaiting a tickful of them one by one would stall the movement tick
        // behind the IO that fishing.rs keeps out of ticks for the same reason.
        let soaked: Vec<PlayerId> = stream::iter(candidates)
            .map(|(player_id, at)| async move {
                let wx = onlinerpg_shared::wrap_world_x(at.x);
                let depth = self.water_depth_at(wx, at.z).await.unwrap_or(0.0);
                (depth > WET_DEPTH_M).then_some(player_id)
            })
            .buffer_unordered(WATER_CHECK_CONCURRENCY)
            .filter_map(|hit| async move { hit })
            .collect()
            .await;
        for player_id in soaked {
            self.inflict_debuff(&player_id, WET_DEBUFF_ID, None).await;
        }
    }

    /// The active debuffs' combined armour-weight factor, from the
    /// authoritative hunger map rather than the broadcast mirror. Ranks with
    /// `max_carry_weight`: read it before taking `inventories`, never under it.
    pub(super) async fn armor_weight_mult(&self, player_id: &PlayerId) -> f32 {
        let now = Instant::now();
        self.hunger
            .read()
            .await
            .get(player_id)
            .map_or(1.0, |d| d.armor_weight_mult(now))
    }

    /// Mirror the soaking onto the broadcast `Player` so nearby clients can
    /// draw wet footprints, and tell them when it flips. Compare-and-set keeps
    /// a wading player's per-step refresh off the wire.
    async fn set_player_wet(&self, player_id: &PlayerId, wet: bool) {
        let changed = {
            let mut players = self.players.write().await;
            Self::flip_flag(&mut players, player_id, |p| &mut p.wet, wet)
        };
        if let Some((position, floor_level)) = changed {
            self.announce_wet(player_id, position, floor_level, wet)
                .await;
        }
    }

    /// The batch form: one write lock for a whole sweep's worth of drying.
    async fn clear_wet_flags(&self, player_ids: Vec<PlayerId>) {
        if player_ids.is_empty() {
            return;
        }
        let flipped: Vec<_> = {
            let mut players = self.players.write().await;
            player_ids
                .iter()
                .filter_map(|pid| {
                    Some((
                        *pid,
                        Self::flip_flag(&mut players, pid, |p| &mut p.wet, false)?,
                    ))
                })
                .collect()
        };
        for (pid, (position, floor_level)) in flipped {
            self.announce_wet(&pid, position, floor_level, false).await;
        }
    }

    /// Set a broadcast flag; the position to announce from when it moved.
    fn flip_flag(
        players: &mut std::collections::HashMap<PlayerId, onlinerpg_shared::Player>,
        player_id: &PlayerId,
        flag: fn(&mut onlinerpg_shared::Player) -> &mut bool,
        value: bool,
    ) -> Option<(onlinerpg_shared::Position, i8)> {
        let player = players.get_mut(player_id)?;
        (*flag(player) != value).then(|| {
            *flag(player) = value;
            (player.position, player.floor_level)
        })
    }

    /// Skips the owner: their own trail rides `DebuffUpdate`, and the client
    /// drops this message for itself anyway.
    async fn announce_wet(
        &self,
        player_id: &PlayerId,
        position: onlinerpg_shared::Position,
        floor_level: i8,
        wet: bool,
    ) {
        self.publish_nearby(
            &position,
            floor_level,
            ServerMessage::PlayerWetToggled {
                player_id: *player_id,
                wet,
            },
            Some(player_id),
        )
        .await;
    }

    /// A blow broke the player's stone: drop it before the blow lands.
    pub(crate) async fn shatter_stone(&self, player_id: &PlayerId) {
        let now = Instant::now();
        let msgs = {
            let mut hunger = self.hunger.write().await;
            let Some(data) = hunger.get_mut(player_id) else {
                return;
            };
            data.debuffs.retain(|d| !d.def.petrifies);
            data.status_msgs(now)
        };
        for msg in msgs {
            self.send_direct_message(player_id, msg).await;
        }
        self.set_player_petrified(player_id, false).await;
    }

    pub(crate) async fn is_petrified(&self, player_id: &PlayerId) -> bool {
        self.players
            .read()
            .await
            .get(player_id)
            .is_some_and(|p| p.petrified)
    }

    /// Stop whatever the player was doing, then set the stone flag. No
    /// `stop_player_attack`: a caller may hold the attack session lock.
    async fn turn_to_stone(&self, player_id: &PlayerId) {
        self.stop_bed_rest(player_id).await;
        self.clear_player_movement(player_id, "petrified").await;
        self.cancel_concentration_if_active(player_id).await;
        self.set_player_petrified(player_id, true).await;
    }

    /// Broken to death as stone: the body stays standing as stone until it rises.
    pub(super) async fn leave_stone_corpse(&self, player_id: &PlayerId) {
        self.set_player_petrified(player_id, true).await;
    }

    /// A stone corpse turns back to flesh as it rises. Stone with no debuff
    /// behind it is a corpse's, so a living player's is left alone.
    pub(super) async fn clear_stone_corpse(&self, player_id: &PlayerId) {
        if !self.is_petrified(player_id).await {
            return;
        }
        let debuffed = self
            .hunger
            .read()
            .await
            .get(player_id)
            .is_some_and(|data| data.petrified());
        if !debuffed {
            self.set_player_petrified(player_id, false).await;
        }
    }

    /// Mirror `petrifies` onto the broadcast `Player`; unlike `wet` the owner
    /// hears it too, since it gates their own input.
    async fn set_player_petrified(&self, player_id: &PlayerId, petrified: bool) {
        let changed = {
            let mut players = self.players.write().await;
            Self::flip_flag(&mut players, player_id, |p| &mut p.petrified, petrified)
        };
        if let Some((position, floor_level)) = changed {
            self.publish_nearby(
                &position,
                floor_level,
                ServerMessage::PlayerPetrifiedToggled {
                    player_id: *player_id,
                    petrified,
                },
                None,
            )
            .await;
        }
    }

    /// Rain feeds `wet` and snow feeds `cold`, each through its own exposure.
    pub async fn tick_rain_soaking(&self, elapsed: Duration) {
        let candidates: Vec<PlayerId> = self.hunger.read().await.keys().copied().collect();
        if candidates.is_empty() {
            return;
        }
        let (rain_override, cells) = self.current_rain_cells();
        let now_ms = Self::now_ms();
        let exposure: Vec<(PlayerId, Precip)> = {
            let players = self.players.read().await;
            let shelters = self.rain_shelters.read().unwrap_or_else(|e| e.into_inner());
            candidates
                .iter()
                .filter_map(|id| players.get(id))
                .map(|player| {
                    let Position { x, z, .. } = player.position;
                    if player.floor_level != 0 || !player.is_damageable(now_ms) {
                        return (player.id, Precip::default());
                    }
                    let precip = rain_override.unwrap_or_else(|| precip_at(&cells, x, z));
                    if precip.total() > EXPOSURE_MIN
                        && shelters.values().flatten().any(|s| s.contains(x, z))
                    {
                        return (player.id, Precip::default());
                    }
                    (player.id, precip)
                })
                .collect()
        };
        let now = Instant::now();
        let seconds = elapsed.as_secs_f32();
        let mut soaked = Vec::new();
        let mut chilled = Vec::new();
        {
            let mut hunger = self.hunger.write().await;
            for (id, precip) in exposure {
                let Some(data) = hunger.get_mut(&id) else {
                    continue;
                };
                let (wet_left, cold_left) = (
                    data.remaining(WET_DEBUFF_ID, now),
                    data.remaining(COLD_DEBUFF_ID, now),
                );
                if expose(
                    &mut data.rain_exposure_secs,
                    precip.rain,
                    seconds,
                    RAIN_SOAK_SECS,
                    wet_left,
                ) {
                    soaked.push(id);
                }
                if expose(
                    &mut data.cold_exposure_secs,
                    precip.snow,
                    seconds,
                    COLD_SOAK_SECS,
                    cold_left,
                ) {
                    chilled.push(id);
                }
            }
        }
        for id in soaked {
            self.inflict_debuff(&id, WET_DEBUFF_ID, None).await;
        }
        for id in chilled {
            self.inflict_debuff(&id, COLD_DEBUFF_ID, None).await;
        }
    }

    /// Accelerate drying and warming by a lit campfire; `tick_debuffs`
    /// handles expiry.
    pub async fn tick_campfire_drying(&self, elapsed: Duration) {
        let now = Instant::now();
        let affected: Vec<PlayerId> = {
            let hunger = self.hunger.read().await;
            hunger
                .iter()
                .filter(|(_, d)| CAMPFIRE_CLEARS.iter().any(|id| d.carries(id, now)))
                .map(|(pid, _)| *pid)
                .collect()
        };
        if affected.is_empty() {
            return;
        }
        let fires: Vec<(onlinerpg_shared::Position, i8)> = {
            let campfires = self.campfires.read().await;
            campfires
                .values()
                .map(|e| (e.campfire.position, e.campfire.floor_level))
                .collect()
        };
        if fires.is_empty() {
            return;
        }
        let radius_sq = onlinerpg_shared::hunger::CAMPFIRE_GRILL_RADIUS.powi(2);
        let by_fire: Vec<PlayerId> = {
            let players = self.players.read().await;
            affected
                .into_iter()
                .filter(|pid| {
                    players.get(pid).is_some_and(|p| {
                        fires.iter().any(|(pos, floor)| {
                            *floor == p.floor_level && pos.dist_xz_sq(&p.position) <= radius_sq
                        })
                    })
                })
                .collect()
        };
        if by_fire.is_empty() {
            return;
        }
        // The countdown the owner is watching just sped up, so it has to be
        // resent; expiry itself is left to `tick_debuffs`.
        let pulled = elapsed * (CAMPFIRE_DRY_SECS_PER_SEC - 1);
        let updates: Vec<(PlayerId, ServerMessage)> = {
            let mut hunger = self.hunger.write().await;
            by_fire
                .into_iter()
                .filter_map(|pid| {
                    let data = hunger.get_mut(&pid)?;
                    let mut any = false;
                    for active in data
                        .debuffs
                        .iter_mut()
                        .filter(|d| CAMPFIRE_CLEARS.contains(&d.def.id.as_str()))
                    {
                        active.until = active.until.checked_sub(pulled).unwrap_or(now);
                        any = true;
                    }
                    any.then(|| (pid, data.debuff_msg(now)))
                })
                .collect()
        };
        for (pid, msg) in updates {
            self.wake_player_attack(&pid).await;
            self.send_direct_message(&pid, msg).await;
        }
    }

    /// Damage outside a monster's blow (debuffs, a rolling cart); `cause`
    /// names it in the death log.
    pub(super) async fn apply_debuff_damage(&self, damage: Vec<(PlayerId, u32, String)>) {
        struct Hit {
            pid: PlayerId,
            cause: String,
            position: onlinerpg_shared::Position,
            floor: i8,
            health: u32,
            max_health: u32,
            shield_hit: bool,
        }
        let now = Self::now_ms();
        let hits: Vec<Hit> = {
            let mut players = self.players.write().await;
            damage
                .into_iter()
                .filter_map(|(pid, amount, cause)| {
                    let player = players.get_mut(&pid)?;
                    if !player.is_damageable(now) {
                        return None;
                    }
                    let old_health = player.health;
                    let shield_hit = !player.invulnerable && player.absorb_damage(amount);
                    self.combat_audit.health(old_health, player, "debuff");
                    Some(Hit {
                        pid,
                        cause,
                        position: player.position,
                        floor: player.floor_level,
                        health: player.health,
                        max_health: player.max_health,
                        shield_hit,
                    })
                })
                .collect()
        };
        if hits.is_empty() {
            return;
        }
        let ids: Vec<PlayerId> = hits.iter().map(|h| h.pid).collect();
        self.dirty_players.write().await.extend(ids.iter());
        self.party_vitals_dirty.write().await.extend(ids);
        for hit in hits {
            self.stop_bed_rest(&hit.pid).await;
            if hit.shield_hit {
                self.send_temp_health(&hit.pid).await;
            }
            self.publish_nearby(
                &hit.position,
                hit.floor,
                ServerMessage::PlayerHealthUpdate {
                    player_id: hit.pid,
                    health: hit.health,
                    max_health: hit.max_health,
                },
                None,
            )
            .await;
            if hit.health == 0 {
                self.announce_player_death(&hit.pid, hit.position, hit.floor, &hit.cause)
                    .await;
            }
        }
    }
}

/// Accumulate one kind of exposure; true when its debuff should be applied or
/// refreshed. Light precipitation resets the build-up.
fn expose(
    exposure_secs: &mut f32,
    amount: f32,
    seconds: f32,
    soak_secs: f32,
    remaining: Duration,
) -> bool {
    if amount <= EXPOSURE_MIN {
        *exposure_secs = 0.0;
        return false;
    }
    *exposure_secs = (*exposure_secs + seconds * amount).min(soak_secs);
    (*exposure_secs >= soak_secs || !remaining.is_zero()) && remaining < REFRESH_BELOW
}
