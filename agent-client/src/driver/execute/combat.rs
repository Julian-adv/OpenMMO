use std::sync::Arc;

use tokio::sync::Mutex;
use tracing::{info, warn};

use crate::state::SharedState;

use super::super::action::{attack_command, AgentAbility, AgentAction};
use super::super::combat::{no_ammo_note, walk_chase, ChaseResult};
use super::super::skill_dodge::AutoPotion;
use super::super::walk::{LostReason, StopAfter, WalkTo};
use super::{send_or_log, wait_for_answer, TurnCtx};

pub(super) async fn try_handle(
    state: &Arc<Mutex<SharedState>>,
    action: &AgentAction,
    ctx: &mut TurnCtx,
) -> bool {
    match action {
        AgentAction::Attack {
            monster_id,
            sprint,
            skill,
            potion_hp_percent,
            potion,
            hits,
            ..
        } => {
            let resolved_id = {
                let mut s = state.lock().await;
                let id = if monster_id.eq_ignore_ascii_case("nearest") {
                    let Some(id) = s.nearest_combat_target() else {
                        s.push_agent_event(
                            "[AttackFailed] No living monster in sight to attack.".to_string(),
                        );
                        return true;
                    };
                    id
                } else {
                    monster_id.clone()
                };
                if let Some(kind) = s.missing_ammo() {
                    info!("Agent has no {kind}, skipping attack on {id}");
                    s.push_agent_event(no_ammo_note(&id, kind));
                    return true;
                }
                id
            };
            info!("Agent attacking monster {resolved_id}, chasing...");
            let auto_potion = AutoPotion::new(*potion_hp_percent, potion.as_deref());
            match walk_chase(
                state,
                &WalkTo::Monster(&resolved_id),
                *sprint,
                StopAfter::default(),
                auto_potion.as_ref(),
            )
            .await
            {
                ChaseResult::InRange => {
                    let mut s = state.lock().await;
                    if let Some(face_cmd) = s.face_monster_command(&resolved_id) {
                        send_or_log(&mut s, face_cmd, "face-monster move").await;
                    }
                    let cmd = attack_command(resolved_id.clone(), skill.as_ref());
                    if hits.is_some() {
                        s.record_attack_baseline(&resolved_id);
                    }
                    send_or_log(&mut s, cmd, "attack command").await;
                }
                ChaseResult::Lost(loss) => {
                    warn!("Could not reach monster {resolved_id} ({loss:?}), skipping attack");
                    let mut s = state.lock().await;
                    s.push_agent_event(unreachable_note(&resolved_id, &loss));
                    return true;
                }
                ChaseResult::Error => {
                    warn!("Error while chasing monster {resolved_id}, skipping attack");
                    let mut s = state.lock().await;
                    s.push_agent_event(format!(
                        "[Unreachable] Could not reach monster {resolved_id}: something went \
                         wrong on the way."
                    ));
                    return true;
                }
            }
            ctx.last_attack_target = Some((resolved_id, *sprint));
        }
        AgentAction::UseAbility {
            ability: AgentAbility::HealingPrayer,
            monster_id: target,
        } => {
            let mut s = state.lock().await;
            let target = target.as_deref().map(str::trim).unwrap_or_default();
            let (monster_id, target_player_id) = if target.is_empty() || s.names_self(target) {
                (None, None)
            } else if s.nearby_monsters.contains_key(target) {
                (Some(target.to_string()), None)
            } else if let Some((id, _)) = s.resolve_nearby_player(target) {
                (None, Some(id))
            } else {
                s.push_agent_event(format!(
                    "[HealingPrayerFailed] No player or monster '{target}' is nearby; nothing was sent."
                ));
                return true;
            };
            let cmd = onlinerpg_shared::ClientMessage::UseAbility {
                ability: onlinerpg_shared::ability::AbilityId::HealingPrayer,
                monster_id,
                target_player_id,
            };
            send_ability_and_wait(state, s, cmd, "healing_prayer").await;
        }
        _ => return false,
    }
    true
}

pub(super) fn unreachable_note(monster_id: &str, loss: &LostReason) -> String {
    match loss {
        LostReason::TargetGone => {
            format!("[Unreachable] Monster {monster_id} is gone. Pick a different target.")
        }
        LostReason::PlayerDied => {
            format!("[Unreachable] You died before reaching monster {monster_id}.")
        }
        LostReason::TooFar(d) => format!(
            "[Unreachable] Monster {monster_id} is {d:.0}m away, beyond your chase range. \
             Move closer first, or pick a nearer monster."
        ),
        LostReason::Timeout => format!(
            "[Unreachable] The chase for monster {monster_id} ran out of time — the way \
             may be blocked. Move first, or pick a different target."
        ),
        LostReason::NoPath => format!(
            "[Unreachable] No route leads to monster {monster_id} from here — it is \
             behind walls or on another floor. Pick a reachable monster."
        ),
        LostReason::LockedDoor
        | LostReason::Attacked
        | LostReason::Aggroed
        | LostReason::Desynced => format!(
            "[Unreachable] You could not reach monster {monster_id} — {}. Move first, or \
             pick a different target.",
            loss.clause()
        ),
    }
}

pub(super) async fn send_ability_and_wait(
    state: &Arc<Mutex<SharedState>>,
    mut s: tokio::sync::MutexGuard<'_, SharedState>,
    cmd: onlinerpg_shared::ClientMessage,
    label: &str,
) {
    let seen = s.ability_replies;
    let sent_before = s.action_progress().commands_sent;
    let wait_seen = if send_or_log(&mut s, cmd, label).await {
        (s.action_progress().commands_sent > sent_before).then_some(seen)
    } else {
        None
    };
    drop(s);
    if let Some(seen) = wait_seen {
        wait_for_answer(state, seen, |s| s.ability_replies).await;
    }
}
