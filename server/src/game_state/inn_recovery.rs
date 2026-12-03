//! Death loss won back with the inn maid's soup (doc/INN_RECOVERY.md): the
//! last death banks its actual loss; eating the soup within ten minutes of
//! waking, with no fight first, starts a buff that returns 1% of the bank each
//! minute out of combat, at most 60%. Combat ends it and the rest is gone.

use std::time::Duration;

use onlinerpg_shared::messages::{XpRecoveryEnd, XpSource};
use onlinerpg_shared::xp::{
    soup_recovered_by, SOUP_BED_RATE_PERCENT, SOUP_EAT_WINDOW_MS, SOUP_RECOVERY_MINUTES,
};
use onlinerpg_shared::{PlayerId, ServerMessage};
use tracing::info;

use super::bed_rest::is_bed;
use super::combat::XpGrant;
use super::meal::BED_NEAR_GUEST_M;
use super::GameState;
use crate::auth::XpRecoverySave;
use crate::types::{CharacterClass, Player};

/// Buff progress is kept in tenths of a second so the faster bed rate adds up.
const TENTHS_PER_MINUTE: u32 = 600;

/// A running soup buff. `minutes` are paid out; `tenths` (toward the next
/// minute) and `since_ms` live in memory only, so a relog restarts the
/// current minute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SoupBuff {
    pub base_xp: u64,
    /// Minutes the buff runs, 1% each (60 for the inn's soup).
    pub cap: u32,
    pub minutes: u32,
    pub tenths: u32,
    /// Combat after this ends the buff.
    pub since_ms: u64,
}

impl SoupBuff {
    fn xp_left(&self) -> u64 {
        soup_recovered_by(self.base_xp, self.cap) - soup_recovered_by(self.base_xp, self.minutes)
    }

    /// Time left at the normal (out of bed) rate.
    fn secs_left(&self) -> u32 {
        ((self.cap - self.minutes) * TENTHS_PER_MINUTE - self.tenths).div_ceil(10)
    }

    /// Buff tenths for `secs` of real time, faster in bed.
    fn tenths_for(secs: u32, in_bed: bool) -> u32 {
        let rate = if in_bed { SOUP_BED_RATE_PERCENT } else { 100 };
        secs * rate / 10
    }

    /// Add `secs` of real time; returns the XP of every minute completed.
    fn run_for(&mut self, secs: u32, in_bed: bool) -> u64 {
        let before = self.minutes;
        self.tenths += Self::tenths_for(secs, in_bed);
        self.minutes = (self.minutes + self.tenths / TENTHS_PER_MINUTE).min(self.cap);
        self.tenths %= TENTHS_PER_MINUTE;
        soup_recovered_by(self.base_xp, self.minutes) - soup_recovered_by(self.base_xp, before)
    }

    fn done(&self) -> bool {
        self.minutes >= self.cap
    }
}

/// One character's last death loss waiting for soup, and the running buff.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct XpRecovery {
    pub banked_xp: u64,
    /// When the soup must be eaten by; 0 until the player wakes.
    pub eat_by_ms: u64,
    pub buff: Option<SoupBuff>,
}

impl XpRecovery {
    /// One death, one buff: a death replaces any unclaimed loss and ends a
    /// running buff (dying is combat).
    pub fn bank_loss(&mut self, lost: u64) {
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
    fn start_buff(&mut self, now_ms: u64, last_combat_at: u64, cap: u32) -> bool {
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
            minutes: 0,
            tenths: 0,
            since_ms: now_ms,
        });
        true
    }

    fn save(&self) -> XpRecoverySave {
        let (buff_base_xp, buff_cap, buff_minutes) = self
            .buff
            .map_or((0, 0, 0), |buff| (buff.base_xp, buff.cap, buff.minutes));
        XpRecoverySave {
            banked_xp: self.banked_xp,
            eat_by_ms: self.eat_by_ms,
            buff_base_xp,
            buff_cap,
            buff_minutes,
        }
    }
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
            SOUP_RECOVERY_MINUTES
        } else {
            saved.buff_cap
        };
        let resumes = saved.buff_base_xp > 0 && saved.buff_minutes < cap;
        let pending = XpRecovery {
            banked_xp: saved.banked_xp,
            eat_by_ms: saved.eat_by_ms,
            buff: resumes.then(|| SoupBuff {
                base_xp: saved.buff_base_xp,
                cap,
                minutes: saved.buff_minutes,
                tenths: 0,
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
                soup_xp: soup_recovered_by(pending.banked_xp, SOUP_RECOVERY_MINUTES),
                soup_secs_left: pending.soup_secs_left(Self::now_ms()),
                buff_xp_left: pending.buff.map_or(0, |buff| buff.xp_left()),
                buff_secs_left: pending.buff.map_or(0, |buff| buff.secs_left()),
                ended,
            },
        )
        .await;
    }

    /// A soup was eaten: the bank becomes a soup buff of `cap` minutes, if in
    /// time.
    pub(super) async fn start_soup_buff(&self, player_id: &PlayerId, cap: u32) {
        let Some(last_combat_at) = self
            .players
            .read()
            .await
            .get(player_id)
            .map(|p| p.last_combat_at)
        else {
            return;
        };
        let started = {
            let mut recovery = self.xp_recovery.write().await;
            recovery.get_mut(player_id).and_then(|pending| {
                pending
                    .start_buff(Self::now_ms(), last_combat_at, cap)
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

    /// The soup buff's minutes for a dish, if it is a soup.
    pub(super) fn soup_minutes(&self, item_def_id: &str) -> Option<u32> {
        self.item_defs
            .get(item_def_id)
            .and_then(|def| def.soup_minutes())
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
                !entry.meal.eaten && self.soup_minutes(&entry.meal.item_def_id).is_some()
            })
            .map(|entry| (entry.meal.for_player, entry.meal.seat_object_id))
            .collect();
        for guest in in_bed {
            if !bowls.contains(&(guest.id, guest.object_id.unwrap_or_default())) {
                self.call_sickbed_maids(&guest).await;
            }
        }
    }

    /// Runs every soup buff: each minute out of combat returns 1% of its
    /// base, and minutes pass faster in a bed. Combat since the buff
    /// began ends it; paid XP stays.
    /// `player_characters` is taken only on a tick where a minute completes.
    pub async fn tick_xp_recovery(&self, elapsed: Duration) {
        let secs = elapsed.as_secs().clamp(1, 60) as u32;
        let players = self.players.read().await;
        let in_bed = |id: &PlayerId| {
            players
                .get(id)
                .and_then(|p| p.object_type.as_deref())
                .is_some_and(is_bed)
        };
        let payout_due = self.xp_recovery.read().await.iter().any(|(id, pending)| {
            pending.buff.is_some_and(|buff| {
                buff.tenths + SoupBuff::tenths_for(secs, in_bed(id)) >= TENTHS_PER_MINUTE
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
                        "Player {} inn recovery: combat ended the soup buff at minute {} of {}, {} XP not returned",
                        player.name,
                        buff.minutes,
                        buff.cap,
                        buff.xp_left()
                    );
                    pending.buff = None;
                    updates.push((*id, *pending, Some(XpRecoveryEnd::BuffCombat)));
                    continue;
                }
                let paid = buff.run_for(secs, in_bed(id));
                if paid == 0 {
                    continue;
                }
                if buff.done() {
                    pending.buff = None;
                    info!("Player {} inn recovery: soup buff complete", player.name);
                }
                updates.push((*id, *pending, None));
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
        pending.bank_loss(1_000_000);
        assert!(!pending.start_buff(5, 0, 60), "still dead");
        assert!(pending.wake(5));
        assert!(pending.start_buff(5, 0, 60));
        assert_eq!(pending.banked_xp, 0);
        let buff = pending.buff.as_mut().unwrap();
        assert_eq!(buff.run_for(59, false), 0);
        assert_eq!(buff.run_for(1, false), 10_000);
        let mut paid = 10_000;
        for _ in 0..(SOUP_RECOVERY_MINUTES * 60) {
            paid += buff.run_for(1, false);
        }
        assert_eq!(paid, 600_000);
        assert!(buff.done());
        assert_eq!(buff.xp_left(), 0);
    }

    #[test]
    fn a_bed_brings_the_sixty_percent_in_fifty_minutes() {
        let mut pending = XpRecovery::default();
        pending.bank_loss(1_000_000);
        pending.wake(1);
        pending.start_buff(1, 0, 60);
        let buff = pending.buff.as_mut().unwrap();
        let mut paid = 0;
        for _ in 0..(50 * 60) {
            paid += buff.run_for(1, true);
        }
        assert_eq!(paid, 600_000);
        assert!(buff.done());
    }

    #[test]
    fn each_death_replaces_the_last_one_and_ends_the_buff() {
        let mut pending = XpRecovery::default();
        pending.bank_loss(1000);
        pending.bank_loss(300);
        assert_eq!(pending.banked_xp, 300);
        pending.wake(1);
        pending.start_buff(1, 0, 60);
        pending.bank_loss(400);
        assert_eq!(
            pending,
            XpRecovery {
                banked_xp: 400,
                eat_by_ms: 0,
                buff: None
            }
        );
        assert_eq!(
            pending.save(),
            XpRecoverySave {
                banked_xp: 400,
                ..Default::default()
            }
        );
    }

    #[test]
    fn the_soup_must_come_within_ten_minutes_of_waking_and_before_a_fight() {
        let mut pending = XpRecovery::default();
        pending.bank_loss(1000);
        assert!(pending.wake(1_000));
        assert!(!pending.wake(2_000), "the clock starts once per death");
        assert_eq!(pending.soup_secs_left(1_000), 600);
        let late = 1_000 + SOUP_EAT_WINDOW_MS + 1;
        assert_eq!(pending.bank_lost(late, 0), Some(XpRecoveryEnd::SoupLapsed));
        assert!(!pending.start_buff(late, 0, 60));
        assert_eq!(
            pending.bank_lost(2_000, 1_500),
            Some(XpRecoveryEnd::CombatBeforeSoup)
        );
        assert!(!pending.start_buff(2_000, 1_500, 60));
        assert_eq!(pending.bank_lost(2_000, 900), None, "the death's own fight");
        assert!(pending.start_buff(2_000, 900, 60));
        assert_eq!(pending.eat_by_ms, 0);
        assert_eq!(pending.bank_lost(late, 0), None, "the buff is running");
    }
}
