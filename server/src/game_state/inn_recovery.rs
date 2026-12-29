//! Recover a share of the last death's XP loss with soup and rest.

use std::time::Duration;

use onlinerpg_shared::messages::{XpRecoveryEnd, XpSource};
use onlinerpg_shared::xp::{
    inn_soup_bed_secs, soup_recovered_by, INN_SOUP_CAP_PERCENT, SOUP_BED_RATE_PERCENT,
    SOUP_EAT_WINDOW_MS,
};
use onlinerpg_shared::{PlayerId, ServerMessage};
use tracing::info;

use super::bed_rest::is_bed;
use super::combat::XpGrant;
use super::meal::BED_NEAR_GUEST_M;
use super::GameState;
use crate::auth::XpRecoverySave;
use crate::types::{CharacterClass, Player};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SoupBuff {
    pub base_xp: u64,
    pub cap: u32,
    percent: u32,
    progress: u32,
    units_per_percent: u32,
    in_bed: bool,
    since_ms: u64,
}

// Saved buffs identify estate soup by its souprecovery:65 cap.
const ESTATE_SOUP_CAP_PERCENT: u32 = 65;

impl SoupBuff {
    fn xp_left(&self) -> u64 {
        soup_recovered_by(self.base_xp, self.cap) - soup_recovered_by(self.base_xp, self.percent)
    }

    fn rate(&self, in_bed: bool) -> u32 {
        let rate = if in_bed {
            INN_SOUP_CAP_PERCENT
        } else {
            INN_SOUP_CAP_PERCENT * 100 / SOUP_BED_RATE_PERCENT
        };
        if self.cap == ESTATE_SOUP_CAP_PERCENT {
            rate * 3 / 2
        } else {
            rate
        }
    }

    fn secs_left(&self) -> u32 {
        ((self.cap - self.percent) * self.units_per_percent)
            .saturating_sub(self.progress)
            .div_ceil(self.rate(self.in_bed))
    }

    fn progress_after(&self, secs: u32, in_bed: bool) -> u32 {
        self.progress + secs * self.rate(in_bed)
    }

    fn run_for(&mut self, secs: u32, in_bed: bool) -> u64 {
        self.in_bed = in_bed;
        self.progress = self.progress_after(secs, in_bed);
        if self.progress < self.units_per_percent {
            return 0;
        }
        let before = self.percent;
        self.percent = (self.percent + self.progress / self.units_per_percent).min(self.cap);
        self.progress %= self.units_per_percent;
        soup_recovered_by(self.base_xp, self.percent) - soup_recovered_by(self.base_xp, before)
    }

    fn done(&self) -> bool {
        self.percent >= self.cap
    }
}

/// One character's last death loss waiting for soup, and the running buff.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct XpRecovery {
    death_level: u32,
    pub banked_xp: u64,
    /// When the soup must be eaten by; 0 until the player wakes.
    pub eat_by_ms: u64,
    pub buff: Option<SoupBuff>,
}

impl XpRecovery {
    /// One death, one buff: a death replaces any unclaimed loss and ends a
    /// running buff (dying is combat).
    pub fn bank_loss(&mut self, lost: u64, death_level: u32) {
        self.death_level = death_level;
        self.banked_xp = lost;
        self.eat_by_ms = 0;
        self.buff = None;
    }

    /// Waking from the death starts the time to eat the soup.
    fn wake(&mut self, now_ms: u64) -> bool {
        if self.banked_xp == 0 || self.eat_by_ms != 0 {
            return false;
        }
        self.eat_by_ms = now_ms + SOUP_EAT_WINDOW_MS;
        true
    }

    fn woke_at_ms(&self) -> u64 {
        self.eat_by_ms.saturating_sub(SOUP_EAT_WINDOW_MS)
    }

    /// Why the bank is lost by `now_ms`: a fight since waking, or no soup in
    /// time.
    fn bank_lost(&self, now_ms: u64, last_combat_at: u64) -> Option<XpRecoveryEnd> {
        if self.banked_xp == 0 || self.eat_by_ms == 0 {
            return None;
        }
        if last_combat_at > self.woke_at_ms() {
            Some(XpRecoveryEnd::CombatBeforeSoup)
        } else if now_ms > self.eat_by_ms {
            Some(XpRecoveryEnd::SoupLapsed)
        } else {
            None
        }
    }

    fn soup_secs_left(&self, now_ms: u64) -> u32 {
        if self.banked_xp == 0 {
            return 0;
        }
        (self.eat_by_ms.saturating_sub(now_ms).div_ceil(1000)) as u32
    }

    /// The soup turns the bank into a fresh buff, if eaten in time.
    fn start_buff(&mut self, now_ms: u64, last_combat_at: u64, cap: u32, in_bed: bool) -> bool {
        if self.banked_xp == 0
            || self.eat_by_ms == 0
            || self.bank_lost(now_ms, last_combat_at).is_some()
        {
            return false;
        }
        self.eat_by_ms = 0;
        self.buff = Some(SoupBuff {
            base_xp: std::mem::take(&mut self.banked_xp),
            cap,
            percent: 0,
            progress: 0,
            units_per_percent: inn_soup_bed_secs(self.death_level),
            in_bed,
            since_ms: now_ms,
        });
        true
    }

    fn save(&self) -> XpRecoverySave {
        let (buff_base_xp, buff_cap, buff_percent) = self
            .buff
            .map_or((0, 0, 0), |buff| (buff.base_xp, buff.cap, buff.percent));
        XpRecoverySave {
            death_level: self.death_level,
            banked_xp: self.banked_xp,
            eat_by_ms: self.eat_by_ms,
            buff_base_xp,
            buff_cap,
            buff_percent,
        }
    }
}

fn resting_in_bed(player: &Player) -> bool {
    player.object_type.as_deref().is_some_and(is_bed)
}

impl GameState {
    /// Whether `player` lies in a sick-room bed (`world.json` respawn beds).
    pub(super) fn in_sickbed(&self, player: &Player) -> bool {
        let (Some(kind), Some(id), Ok(floor)) = (
            player.object_type.as_deref(),
            player.object_id,
            u8::try_from(player.floor_level),
        ) else {
            return false;
        };
        is_bed(kind)
            && self
                .respawn_beds
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .any(|bed| {
                    bed.id == id
                        && bed.type_id == kind
                        && bed.floor_level == floor
                        && super::player_interaction::placement_position(bed)
                            .dist_xz_sq(&player.position)
                            <= BED_NEAR_GUEST_M.powi(2)
                })
    }

    /// Inn maids within earshot, on any floor, hear of a guest in a
    /// sick-room bed who is owed soup.
    pub(super) async fn call_sickbed_maids(&self, guest: &Player) {
        let (Some(bed_id), true) = (guest.object_id, self.in_sickbed(guest)) else {
            return;
        };
        let owed = self
            .xp_recovery
            .read()
            .await
            .get(&guest.id)
            .is_some_and(|pending| pending.banked_xp > 0);
        if !owed {
            return;
        }
        let radius = super::EVENT_DELIVERY_RADIUS;
        let maids: Vec<PlayerId> = {
            let players = self.players.read().await;
            let cells = self.player_spatial_cells.read().await;
            cells
                .keys_near(&guest.position, radius)
                .filter_map(|id| players.get(id))
                .filter(|maid| {
                    maid.is_official_npc
                        && maid.class == CharacterClass::Maid
                        && maid.health > 0
                        && maid.floor_level >= 0
                        && maid.position.dist_xz_sq(&guest.position) <= radius * radius
                })
                .map(|maid| maid.id)
                .collect()
        };
        self.send_direct_message_to_players(
            &maids,
            ServerMessage::SickBedGuest {
                player_id: guest.id,
                name: guest.name.clone(),
                bed_id,
                estate_id: None,
            },
        )
        .await;
    }

    /// Players only; official NPCs are never registered and bank nothing.
    /// A saved buff resumes; combat before this login does not count.
    pub async fn register_xp_recovery(&self, player_id: &PlayerId, saved: XpRecoverySave) {
        let cap = if saved.buff_cap == 0 {
            INN_SOUP_CAP_PERCENT
        } else {
            saved.buff_cap
        };
        let resumes = saved.buff_base_xp > 0 && saved.buff_percent < cap;
        let pending = XpRecovery {
            death_level: saved.death_level,
            banked_xp: saved.banked_xp,
            eat_by_ms: saved.eat_by_ms,
            buff: resumes.then(|| SoupBuff {
                base_xp: saved.buff_base_xp,
                cap,
                percent: saved.buff_percent,
                progress: 0,
                units_per_percent: inn_soup_bed_secs(saved.death_level),
                in_bed: false,
                since_ms: Self::now_ms(),
            }),
        };
        self.xp_recovery.write().await.insert(*player_id, pending);
        self.send_xp_recovery(player_id, pending, None).await;
    }

    /// The player woke from a death: the soup's ten minutes start now.
    pub(super) async fn start_soup_clock(&self, player_id: &PlayerId) {
        let woke = {
            let mut recovery = self.xp_recovery.write().await;
            recovery
                .get_mut(player_id)
                .and_then(|pending| pending.wake(Self::now_ms()).then_some(*pending))
        };
        if let Some(pending) = woke {
            self.send_xp_recovery(player_id, pending, None).await;
        }
    }

    pub(super) async fn forget_xp_recovery(&self, player_id: &PlayerId) {
        self.xp_recovery.write().await.remove(player_id);
    }

    pub(crate) fn xp_recovery_for_save(
        recovery: &std::collections::HashMap<PlayerId, XpRecovery>,
        player_id: &PlayerId,
    ) -> XpRecoverySave {
        recovery
            .get(player_id)
            .map(XpRecovery::save)
            .unwrap_or_default()
    }

    pub(super) async fn send_xp_recovery(
        &self,
        player_id: &PlayerId,
        pending: XpRecovery,
        ended: Option<XpRecoveryEnd>,
    ) {
        self.send_direct_message(
            player_id,
            ServerMessage::XpRecoveryUpdate {
                soup_xp: soup_recovered_by(pending.banked_xp, INN_SOUP_CAP_PERCENT),
                soup_secs_left: pending.soup_secs_left(Self::now_ms()),
                buff_xp_left: pending.buff.map_or(0, |buff| buff.xp_left()),
                buff_secs_left: pending.buff.map_or(0, |buff| buff.secs_left()),
                ended,
            },
        )
        .await;
    }

    pub(super) async fn start_soup_buff(&self, player_id: &PlayerId, cap: u32) {
        let Some((last_combat_at, in_bed)) = self
            .players
            .read()
            .await
            .get(player_id)
            .map(|p| (p.last_combat_at, resting_in_bed(p)))
        else {
            return;
        };
        let started = {
            let mut recovery = self.xp_recovery.write().await;
            recovery.get_mut(player_id).and_then(|pending| {
                pending
                    .start_buff(Self::now_ms(), last_combat_at, cap, in_bed)
                    .then_some(*pending)
            })
        };
        let Some(pending) = started else {
            return;
        };
        self.send_xp_recovery(player_id, pending, None).await;
        info!(
            "Player {} inn recovery: soup buff on {} lost XP",
            self.player_name_of(player_id).await,
            pending.buff.map_or(0, |buff| buff.base_xp)
        );
    }

    pub(super) fn soup_cap_percent(&self, item_def_id: &str) -> Option<u32> {
        self.item_defs
            .get(item_def_id)
            .and_then(|def| def.soup_cap_percent())
    }

    /// Calls the maids again for guests in a sick-room bed who are still owed
    /// soup and have no bowl at the bed: a notice can be lost to a busy or
    /// sleeping maid, or to an agent-client restart.
    pub async fn tick_sickbed_calls(&self) {
        let owed: Vec<PlayerId> = {
            let recovery = self.xp_recovery.read().await;
            recovery
                .iter()
                .filter(|(_, pending)| pending.banked_xp > 0)
                .map(|(id, _)| *id)
                .collect()
        };
        if owed.is_empty() {
            return;
        }
        let in_bed: Vec<Player> = {
            let players = self.players.read().await;
            owed.iter()
                .filter_map(|id| players.get(id))
                .filter(|p| p.health > 0 && self.in_sickbed(p))
                .cloned()
                .collect()
        };
        if in_bed.is_empty() {
            return;
        }
        let bowls: Vec<(PlayerId, u32)> = self
            .meals
            .read()
            .await
            .values()
            .filter(|entry| {
                !entry.meal.eaten && self.soup_cap_percent(&entry.meal.item_def_id).is_some()
            })
            .map(|entry| (entry.meal.for_player, entry.meal.seat_object_id))
            .collect();
        for guest in in_bed {
            if !bowls.contains(&(guest.id, guest.object_id.unwrap_or_default())) {
                self.call_sickbed_maids(&guest).await;
            }
        }
    }

    pub async fn tick_xp_recovery(&self, elapsed: Duration) {
        let secs = elapsed.as_secs().clamp(1, 60) as u32;
        let players = self.players.read().await;
        let payout_due = self.xp_recovery.read().await.iter().any(|(id, pending)| {
            pending.buff.is_some_and(|buff| {
                let resting = players.get(id).is_some_and(resting_in_bed);
                buff.progress_after(secs, resting) >= buff.units_per_percent
            })
        });
        let mut characters = if payout_due {
            Some(self.player_characters.write().await)
        } else {
            None
        };
        let mut grants = Vec::new();
        let mut updates = Vec::new();
        let now = Self::now_ms();
        {
            let mut recovery = self.xp_recovery.write().await;
            for (id, pending) in recovery.iter_mut() {
                if pending.banked_xp == 0 && pending.buff.is_none() {
                    continue;
                }
                let Some(player) = players.get(id) else {
                    continue;
                };
                // Back on their feet by any path: the soup's clock runs.
                if player.health > 0 && pending.wake(now) {
                    updates.push((*id, *pending, None));
                }
                if let Some(end) = pending.bank_lost(now, player.last_combat_at) {
                    info!(
                        "Player {} inn recovery: {}, {} XP lost",
                        player.name,
                        if end == XpRecoveryEnd::SoupLapsed {
                            "soup window lapsed"
                        } else {
                            "combat before soup"
                        },
                        pending.banked_xp
                    );
                    pending.banked_xp = 0;
                    pending.eat_by_ms = 0;
                    updates.push((*id, *pending, Some(end)));
                }
                let Some(buff) = pending.buff.as_mut() else {
                    continue;
                };
                if player.last_combat_at > buff.since_ms {
                    info!(
                        "Player {} inn recovery: combat ended the soup buff at {}% of {}%, {} XP not returned",
                        player.name,
                        buff.percent,
                        buff.cap,
                        buff.xp_left()
                    );
                    pending.buff = None;
                    updates.push((*id, *pending, Some(XpRecoveryEnd::BuffCombat)));
                    continue;
                }
                let resting = resting_in_bed(player);
                let changed_bed = buff.in_bed != resting;
                let paid = buff.run_for(secs, resting);
                if paid == 0 && !changed_bed && !buff.done() {
                    continue;
                }
                if buff.done() {
                    pending.buff = None;
                    info!("Player {} inn recovery: soup buff complete", player.name);
                }
                updates.push((*id, *pending, None));
                if paid == 0 {
                    continue;
                }
                let Some(entry) = characters.as_mut().and_then(|map| map.get_mut(id)) else {
                    continue;
                };
                let old_xp = entry.0;
                entry.0 = entry.0.saturating_add(paid);
                grants.push(XpGrant {
                    player_id: *id,
                    amount: paid,
                    old_xp,
                    new_xp: entry.0,
                    attributes: entry.1.clone(),
                });
            }
        }
        drop(characters);
        drop(players);
        for (id, pending, ended) in updates {
            if ended.is_some() {
                self.mark_dirty(&id).await;
            }
            self.send_xp_recovery(&id, pending, ended).await;
        }
        self.settle_xp_grants(&grants, XpSource::InnRecovery).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buff_pays_a_percent_a_minute_and_stops_at_sixty() {
        let mut pending = XpRecovery::default();
        pending.bank_loss(1_000_000, 50);
        assert!(!pending.start_buff(5, 0, 60, false), "still dead");
        assert!(pending.wake(5));
        assert!(pending.start_buff(5, 0, 60, false));
        assert_eq!(pending.banked_xp, 0);
        let buff = pending.buff.as_mut().unwrap();
        assert_eq!(buff.run_for(59, false), 0);
        assert_eq!(buff.run_for(1, false), 10_000);
        let mut paid = 10_000;
        for _ in 0..(INN_SOUP_CAP_PERCENT * 60) {
            paid += buff.run_for(1, false);
        }
        assert_eq!(paid, 600_000);
        assert!(buff.done());
        assert_eq!(buff.xp_left(), 0);
    }

    #[test]
    fn a_bed_brings_the_sixty_percent_in_fifty_minutes() {
        let mut pending = XpRecovery::default();
        pending.bank_loss(1_000_000, 50);
        pending.wake(1);
        pending.start_buff(1, 0, 60, false);
        let buff = pending.buff.as_mut().unwrap();
        let mut paid = 0;
        for _ in 0..(50 * 60) {
            paid += buff.run_for(1, true);
        }
        assert_eq!(paid, 600_000);
        assert!(buff.done());
    }

    #[test]
    fn soup_pays_exactly_the_cap_across_levels_and_beds() {
        for level in 1..=52 {
            for cap in [60, 65] {
                for in_bed in [false, true] {
                    let mut pending = XpRecovery::default();
                    pending.bank_loss(1081, level);
                    pending.wake(1);
                    assert!(pending.start_buff(1, 0, cap, in_bed));
                    let buff = pending.buff.as_mut().unwrap();
                    let rate = match (cap, in_bed) {
                        (65, true) => 90,
                        (65, false) => 75,
                        (_, true) => 60,
                        (_, false) => 50,
                    };
                    let seconds = (inn_soup_bed_secs(level) * cap).div_ceil(rate);
                    assert_eq!(buff.secs_left(), seconds);
                    let mut paid = buff.run_for(seconds - 1, in_bed);
                    assert_eq!(buff.secs_left(), 1);
                    assert!(!buff.done());
                    paid += buff.run_for(1, in_bed);
                    assert_eq!(paid, 1081 * u64::from(cap) / 100);
                    assert_eq!(buff.secs_left(), 0);
                    assert!(buff.done());
                }
            }
        }
    }

    #[test]
    fn town_recovery_beats_p90_hunting_after_a_minute_wait() {
        use onlinerpg_shared::xp::{apply_death_penalty, xp_for_level};

        // 90th percentile of character medians by level, Dec 21–28, 2026.
        let p90_xp_per_hour: [u64; 43] = [
            5704, 5492, 6889, 16263, 18020, 6940, 31256, 38655, 57723, 52478, 39434, 59351, 85921,
            90557, 78910, 58003, 76020, 62917, 72040, 67085, 58244, 62730, 54052, 80894, 71563,
            80972, 84901, 76725, 87448, 78434, 64164, 107437, 92570, 79971, 95726, 99799, 95638,
            90529, 107073, 91237, 91174, 85337, 102718,
        ];
        for (level, hourly_xp) in (10..=52).zip(p90_xp_per_hour) {
            let death = apply_death_penalty(xp_for_level(level));
            let mut pending = XpRecovery::default();
            pending.bank_loss(death.old_xp - death.new_xp, level);
            pending.wake(1);
            assert!(pending.start_buff(60_001, 0, INN_SOUP_CAP_PERCENT, false));
            let mut buff = pending.buff.unwrap();
            let seconds = buff.secs_left();
            let recovered = buff.run_for(seconds, false);
            assert!(buff.done());
            assert!(
                recovered * 3600 > hourly_xp * u64::from(seconds + 60),
                "level {level}"
            );
        }
    }

    #[test]
    fn each_death_replaces_the_last_one_and_ends_the_buff() {
        let mut pending = XpRecovery::default();
        pending.bank_loss(1000, 10);
        pending.bank_loss(300, 10);
        assert_eq!(pending.banked_xp, 300);
        pending.wake(1);
        pending.start_buff(1, 0, 60, false);
        pending.bank_loss(400, 10);
        assert_eq!(
            pending,
            XpRecovery {
                death_level: 10,
                banked_xp: 400,
                eat_by_ms: 0,
                buff: None
            }
        );
        assert_eq!(
            pending.save(),
            XpRecoverySave {
                death_level: 10,
                banked_xp: 400,
                ..Default::default()
            }
        );
    }

    #[test]
    fn the_soup_must_come_within_ten_minutes_of_waking_and_before_a_fight() {
        let mut pending = XpRecovery::default();
        pending.bank_loss(1000, 10);
        assert!(pending.wake(1_000));
        assert!(!pending.wake(2_000), "the clock starts once per death");
        assert_eq!(pending.soup_secs_left(1_000), 600);
        let late = 1_000 + SOUP_EAT_WINDOW_MS + 1;
        assert_eq!(pending.bank_lost(late, 0), Some(XpRecoveryEnd::SoupLapsed));
        assert!(!pending.start_buff(late, 0, 60, false));
        assert_eq!(
            pending.bank_lost(2_000, 1_500),
            Some(XpRecoveryEnd::CombatBeforeSoup)
        );
        assert!(!pending.start_buff(2_000, 1_500, 60, false));
        assert_eq!(pending.bank_lost(2_000, 900), None, "the death's own fight");
        assert!(pending.start_buff(2_000, 900, 60, false));
        assert_eq!(pending.eat_by_ms, 0);
        assert_eq!(pending.bank_lost(late, 0), None, "the buff is running");
    }
}
