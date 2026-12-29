//! Combat tick, plus the named walks that lead up to one. `tick_combat` is
//! the per-tick top-of-loop call from `llm_driver` (chase, face, attack).
//! The walking itself belongs to `walk`, whose one loop serves all of these
//! — what differs between a chase, an approach and a pickup is a row in its
//! target table, not a loop of its own.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use onlinerpg_shared::{AttackRejectReason, ClientMessage, PlayerId};
use tokio::sync::Mutex;
use tracing::{error, info, warn};

use crate::state::{SharedState, DEFAULT_ATTACK_COOLDOWN};

const ANIMATION_DURATIONS_PATH: &str = "data/animation_durations.json";
const EMBEDDED_ANIMATION_DURATIONS: &str = include_str!("../../data/animation_durations.json");
const MAX_OUT_OF_RANGE_RETRIES: u8 = 2;

use super::skill_dodge::AutoPotion;
use super::walk::{walk, walk_with, LostReason, StopAfter, WalkOpts, WalkTo, Walked};

/// The server's gate for opening a chest or a prop (`CHEST_INTERACT_RANGE`,
/// `PROP_INTERACT_RANGE`), which it measures from the chest — not from where
/// we walked to.
pub(super) const CHEST_INTERACT_RANGE: f32 = 2.5;
/// Slack left under that gate for overshoot and for the lag between our
/// position and the server's.
const CHEST_ARRIVE_MARGIN: f32 = 0.5;

/// How close to stop to the walk target, given how far that target sits from
/// the thing being opened. A clutter prop is a collision pillar, so we walk to
/// the cell beside it instead — and that metre comes out of our margin.
pub(super) fn chest_arrive_range(gap: f32) -> f32 {
    (CHEST_INTERACT_RANGE - gap - CHEST_ARRIVE_MARGIN).max(0.5)
}

pub(super) fn load_attack_cooldown() -> Duration {
    static COOLDOWN: OnceLock<Duration> = OnceLock::new();
    *COOLDOWN.get_or_init(|| {
        let file_text = std::fs::read_to_string(ANIMATION_DURATIONS_PATH).ok();
        let text = file_text.as_deref().unwrap_or(EMBEDDED_ANIMATION_DURATIONS);
        let Ok(data) = serde_json::from_str::<HashMap<String, HashMap<String, f64>>>(text) else {
            warn!("Could not parse animation durations, using default attack cooldown");
            return DEFAULT_ATTACK_COOLDOWN;
        };
        if let Some(duration_secs) = data.get("combat_melee").and_then(|m| m.get("slash1")) {
            let ms = (*duration_secs * 1000.0) as u64;
            info!("Loaded attack cooldown from animation data: {ms}ms");
            Duration::from_millis(ms)
        } else {
            warn!("slash1 animation not found in animation durations, using default");
            DEFAULT_ATTACK_COOLDOWN
        }
    })
}

fn target_gone_note(monster_id: &str) -> String {
    format!(
        "[CombatEnded] {monster_id} is no longer there — you may have killed it, \
         or it left your sight. Check the ground for loot, then decide your \
         next move."
    )
}

/// The server refuses every swing of an ammo weapon with an empty bag, so
/// the attack is refused here instead of sent.
pub(super) fn no_ammo_note(monster_id: &str, kind: &str) -> String {
    format!(
        "[AttackRejected] {monster_id}: out_of_ammo — your weapon fires {kind}s and your \
         bag holds none. Get {kind}s or wield a melee weapon before attacking."
    )
}

/// Keep a server-driven auto-attack engaged on `monster_id`.
/// Returns false when combat has ended.
pub async fn tick_combat(
    state: &Arc<Mutex<SharedState>>,
    monster_id: &str,
    sprint: Option<bool>,
) -> bool {
    {
        let mut s = state.lock().await;
        if s.player_trade_in_progress()
            || s.mercenary_should_break_combat(monster_id)
            || s.self_player
                .as_ref()
                .is_none_or(|me| me.health == 0 || me.petrified)
        {
            let _ = s.stop_auto_attack().await;
            return false;
        }
        if let Some(kind) = s.missing_ammo() {
            info!("Combat ended: no {kind} left for monster {monster_id}");
            let _ = s.stop_auto_attack().await;
            s.push_agent_event(no_ammo_note(monster_id, kind));
            return false;
        }
        if !s.monster_alive(monster_id) && s.recent_monster(monster_id).is_none() {
            let _ = s.stop_auto_attack().await;
            s.push_agent_event(target_gone_note(monster_id));
            return false;
        }
        if let Some(stop) = s.take_auto_attack_stop(monster_id) {
            match stop.reason {
                Some(AttackRejectReason::OutOfRange) => {
                    if !s.note_out_of_range_retry(monster_id, MAX_OUT_OF_RANGE_RETRIES) {
                        s.clear_out_of_range_retries();
                        s.push_agent_event(format!(
                            "[CombatEnded] You broke off from {monster_id} — it stayed out of your reach."
                        ));
                        return false;
                    }
                }
                Some(AttackRejectReason::InvalidTarget) => {
                    s.clear_out_of_range_retries();
                    s.push_agent_event(target_gone_note(monster_id));
                    return false;
                }
                Some(AttackRejectReason::OutOfAmmo)
                | Some(AttackRejectReason::AttackerDead)
                | Some(AttackRejectReason::NotInGame)
                | None => {
                    s.clear_out_of_range_retries();
                    return false;
                }
            }
        } else if s.is_auto_attacking(monster_id) && s.within_attack_reach(monster_id) {
            if let Some(face_cmd) = s.face_monster_if_turned(monster_id) {
                let _ = s.send_background_command(face_cmd).await;
            }
            return true;
        }
    }

    match chase_monster(state, monster_id, sprint).await {
        ChaseResult::InRange => {}
        ChaseResult::Lost(reason) => {
            info!("Combat ended: monster {monster_id} lost during chase ({reason:?})");
            let mut s = state.lock().await;
            let _ = s.stop_auto_attack().await;
            let note = match reason {
                LostReason::TargetGone => target_gone_note(monster_id),
                other => format!(
                    "[CombatEnded] You broke off from {monster_id} — {}.",
                    other.clause()
                ),
            };
            s.push_agent_event(note);
            return false;
        }
        ChaseResult::Error => {
            info!("Combat ended: error during chase of {monster_id}");
            let mut s = state.lock().await;
            let _ = s.stop_auto_attack().await;
            s.push_agent_event(format!(
                "[CombatEnded] You lost {monster_id} — something went wrong on the way. \
                 Decide your next move."
            ));
            return false;
        }
    }

    let mut s = state.lock().await;
    if s.mercenary_should_break_combat(monster_id) {
        let _ = s.stop_auto_attack().await;
        return false;
    }
    face_and_send_attack(
        &mut s,
        monster_id,
        ClientMessage::StartPlayerAttack {
            monster_id: monster_id.to_string(),
            dagger_skill: false,
            request_id: 0,
        },
    )
    .await
}

async fn face_and_send_attack(s: &mut SharedState, monster_id: &str, cmd: ClientMessage) -> bool {
    if let Some(face_cmd) = s.face_monster_command(monster_id) {
        if let Err(e) = s.send_command(face_cmd).await {
            error!("Failed to send face-monster move: {e}");
            return false;
        }
    }
    if let Err(e) = s.send_command(cmd).await {
        error!("Failed to send attack: {e}");
        return false;
    }
    true
}

/// Strike back where the NPC stands, with no chase: a self-defending NPC
/// keeps its post, and its LLM may not even see monsters.
pub(super) async fn defend_self(state: &Arc<Mutex<SharedState>>) {
    let mut s = state.lock().await;
    // The LLM may not see combat, so an empty quiver stays silent here.
    if !s.player_attack_wait().is_zero()
        || s.player_trade_in_progress()
        || s.missing_ammo().is_some()
    {
        return;
    }
    let Some(monster_id) = s.self_defense_target() else {
        return;
    };
    let cmd = ClientMessage::PlayerAttack {
        monster_id: monster_id.clone(),
    };
    face_and_send_attack(&mut s, &monster_id, cmd).await;
}

pub(super) enum ChaseResult {
    InRange,
    Lost(LostReason),
    Error,
}

impl ChaseResult {
    /// Why the walk fell short, as a clause for the failure event; `None` on arrival.
    pub(super) fn shortfall(&self) -> Option<String> {
        match self {
            Self::InRange => None,
            Self::Lost(loss) => Some(format!(" — {}", loss.clause())),
            Self::Error => Some(String::new()),
        }
    }
}

impl From<Walked> for ChaseResult {
    fn from(w: Walked) -> Self {
        match w {
            Walked::Arrived => Self::InRange,
            Walked::Lost(reason) => Self::Lost(reason),
            Walked::Error => Self::Error,
        }
    }
}

pub(super) async fn walk_chase(
    state: &Arc<Mutex<SharedState>>,
    to: &WalkTo<'_>,
    sprint: Option<bool>,
    stop_after: StopAfter,
    auto_potion: Option<&AutoPotion>,
) -> ChaseResult {
    walk_with(
        state,
        to,
        WalkOpts {
            sprint,
            stop_after,
            auto_potion,
            ..Default::default()
        },
    )
    .await
    .into()
}

/// Chase the monster until we're in attack range.
async fn chase_monster(
    state: &Arc<Mutex<SharedState>>,
    monster_id: &str,
    sprint: Option<bool>,
) -> ChaseResult {
    walk(state, &WalkTo::Monster(monster_id), false, sprint)
        .await
        .into()
}

/// Walk up to another character and stop a polite metre short, following
/// them if they move.
pub(super) async fn approach_player(
    state: &Arc<Mutex<SharedState>>,
    player_id: &PlayerId,
    sprint: Option<bool>,
) -> ChaseResult {
    walk(state, &WalkTo::Character(player_id), false, sprint)
        .await
        .into()
}

/// The follow task's approach: the same walk, but its steps are background —
/// the task outlives the turn, and steps landing mid-settle must not pass for
/// the running action's result. Unset sprint walks: the target sets the pace,
/// so sprinting the catch-ups buys no ground for the food.
pub(super) async fn follow_player(
    state: &Arc<Mutex<SharedState>>,
    player_id: &PlayerId,
    sprint: Option<bool>,
) -> ChaseResult {
    walk(
        state,
        &WalkTo::Character(player_id),
        true,
        sprint.or(Some(false)),
    )
    .await
    .into()
}

/// Walk to a ground item and stop inside pickup range. The item vanishing
/// (picked up or despawned) ends it as `Lost`.
pub(super) async fn walk_to_ground_item(
    state: &Arc<Mutex<SharedState>>,
    instance_id: u64,
    sprint: Option<bool>,
) -> ChaseResult {
    walk(state, &WalkTo::GroundItem(instance_id), false, sprint)
        .await
        .into()
}

/// Walk to a fixed position on a floor, stopping within `arrive_range` of it.
pub(super) async fn walk_to_point(
    state: &Arc<Mutex<SharedState>>,
    pos: onlinerpg_shared::Position,
    floor_level: i8,
    arrive_range: f32,
    sprint: Option<bool>,
) -> ChaseResult {
    walk(
        state,
        &WalkTo::Point {
            pos,
            floor_level,
            arrive_range,
        },
        false,
        sprint,
    )
    .await
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wherever we stop, the server has to agree we are in range — it measures
    /// from the chest, we walk to a cell that can be a metre off it.
    #[test]
    fn a_chest_walk_ends_inside_the_server_range() {
        // 0.0: the treasure chest, walked onto directly. 1.0: the cell beside
        // a clutter prop, the only case `beside_prop` can produce.
        for gap in [0.0, 1.0] {
            let stop = gap + chest_arrive_range(gap);
            assert!(
                stop < CHEST_INTERACT_RANGE,
                "stopping {stop}m from a chest {gap}m off the walk target is outside the gate"
            );
        }
    }
}
