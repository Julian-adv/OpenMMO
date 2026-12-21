use std::sync::OnceLock;

use super::*;

const POTION_COOLDOWN_SLACK_MS: u64 = 50;

fn remaining(until: Option<&tokio::time::Instant>) -> std::time::Duration {
    until.map_or(std::time::Duration::ZERO, |end| {
        end.saturating_duration_since(tokio::time::Instant::now())
    })
}

pub(super) fn animation_delay_ms(key: &str) -> Option<u64> {
    static TIMING: OnceLock<serde_json::Value> = OnceLock::new();
    TIMING
        .get_or_init(|| {
            serde_json::from_str(include_str!("../../../data/player_anim_timing.json"))
                .unwrap_or_default()
        })
        .get(key)?
        .get("delayMs")?
        .as_u64()
}

fn auto_potion_cooldown() -> std::time::Duration {
    static COOLDOWN: OnceLock<std::time::Duration> = OnceLock::new();
    *COOLDOWN.get_or_init(|| {
        let base_ms = animation_delay_ms("healing_potion_cooldown").unwrap_or(1000);
        std::time::Duration::from_millis(base_ms + POTION_COOLDOWN_SLACK_MS)
    })
}

/// A mark of an action's paper trail, taken before it runs and compared
/// after: where its event window starts, and the action-attributed event and
/// command counts.
#[derive(Clone, Copy)]
pub struct ActionProgress {
    pub events_start: usize,
    pub action_events: u64,
    pub commands_sent: u64,
}

pub struct AttackHitWatchGuard {
    counter: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl Drop for AttackHitWatchGuard {
    fn drop(&mut self) {
        self.counter
            .fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

impl SharedState {
    pub fn player_attack_wait(&self) -> std::time::Duration {
        self.last_player_attack_at
            .map_or(std::time::Duration::ZERO, |last| {
                self.attack_interval().saturating_sub(last.elapsed())
            })
    }

    pub fn potion_wait(&self) -> std::time::Duration {
        self.last_potion_sent_at
            .map_or(std::time::Duration::ZERO, |last| {
                auto_potion_cooldown().saturating_sub(last.elapsed())
            })
    }

    pub fn is_auto_attacking(&self, monster_id: &str) -> bool {
        self.active_auto_attack
            .as_ref()
            .is_some_and(|a| a.monster_id == monster_id)
    }

    pub(crate) fn take_auto_attack_stop(&mut self, monster_id: &str) -> Option<AutoAttackStop> {
        self.last_auto_attack_stop
            .take_if(|stop| stop.monster_id == monster_id)
    }

    pub fn note_out_of_range_retry(&mut self, monster_id: &str, max_retries: u8) -> bool {
        let count = match &mut self.out_of_range_retries {
            Some((id, count)) if id == monster_id => {
                *count = count.saturating_add(1);
                *count
            }
            slot => {
                *slot = Some((monster_id.to_string(), 1));
                1
            }
        };
        count <= max_retries
    }

    pub fn clear_out_of_range_retries(&mut self) {
        self.out_of_range_retries = None;
    }

    pub fn retry_closer_for(&self, monster_id: &str) -> bool {
        self.out_of_range_retries
            .as_ref()
            .is_some_and(|(id, count)| id == monster_id && *count > 0)
    }

    pub fn attack_hits_on(&self, monster_id: &str) -> u64 {
        self.attack_hit_counts.get(monster_id).copied().unwrap_or(0)
    }

    pub fn record_attack_baseline(&mut self, monster_id: &str) {
        let count = self.attack_hits_on(monster_id);
        self.attack_start_hits = Some((monster_id.to_string(), count));
    }

    pub fn take_attack_baseline(&mut self, monster_id: &str) -> u64 {
        match self.attack_start_hits.take() {
            Some((id, count)) if id == monster_id => count,
            _ => self.attack_hits_on(monster_id),
        }
    }

    pub fn watch_attack_hits(&self) -> AttackHitWatchGuard {
        self.watch_attack_hits
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        AttackHitWatchGuard {
            counter: std::sync::Arc::clone(&self.watch_attack_hits),
        }
    }

    pub async fn stop_auto_attack(&mut self) -> anyhow::Result<()> {
        self.last_attack_rejected = None;
        self.last_auto_attack_stop = None;
        self.out_of_range_retries = None;
        let Some(active) = self.active_auto_attack.take() else {
            return Ok(());
        };
        self.send_background_command(ClientMessage::StopPlayerAttack {
            request_id: active.request_id,
        })
        .await
    }

    pub fn double_slash_wait(&self) -> std::time::Duration {
        self.ability_wait(AbilityId::DaggerDoubleSlash)
    }

    pub(super) fn buff_remaining(&self, ability: AbilityId) -> std::time::Duration {
        remaining(self.buff_expires_at.get(&ability))
    }

    pub fn ability_wait(&self, ability: AbilityId) -> std::time::Duration {
        remaining(self.ability_ready_at.get(&ability))
    }

    pub(super) fn update_ability_cooldown(&mut self, ability: AbilityId, remaining_ms: u64) {
        self.ability_ready_at.insert(
            ability,
            tokio::time::Instant::now() + std::time::Duration::from_millis(remaining_ms),
        );
    }

    pub async fn send_command(&mut self, msg: ClientMessage) -> anyhow::Result<()> {
        self.dispatch_command(msg, true).await
    }

    /// Send something the agent did not ask for. The heartbeat, monster-AI
    /// tick, follow steps and height syncs fire mid-action, and counting
    /// their traffic would rob a dropped action of its `[NoResult]`.
    pub async fn send_background_command(&mut self, msg: ClientMessage) -> anyhow::Result<()> {
        self.dispatch_command(msg, false).await
    }

    /// Send on whichever lane the caller's flag names — for the movers that
    /// walk both for actions and for background tasks like the follow.
    pub async fn send_flagged_command(
        &mut self,
        msg: ClientMessage,
        background: bool,
    ) -> anyhow::Result<()> {
        self.dispatch_command(msg, !background).await
    }

    async fn dispatch_command(
        &mut self,
        msg: ClientMessage,
        from_action: bool,
    ) -> anyhow::Result<()> {
        let used_def = match &msg {
            ClientMessage::UseItem { instance_id }
            | ClientMessage::TeleportToBookmark { instance_id, .. } => self
                .self_bag
                .iter()
                .find(|item| item.instance_id == *instance_id)
                .and_then(|item| crate::item_defs::get(&item.item_def_id)),
            _ => None,
        };
        let drinking_potion = matches!(&msg, ClientMessage::UseItem { .. })
            && used_def.is_some_and(crate::item_defs::ItemDef::is_healing_potion);
        let teleporting = matches!(&msg, ClientMessage::PartySummonRespond { accept: true, .. })
            || used_def.is_some_and(crate::item_defs::ItemDef::is_teleport_scroll);
        if self.teleport_pending()
            && (teleporting
                || matches!(
                    &msg,
                    ClientMessage::PlayerMoveGoal { .. }
                        | ClientMessage::PlayerMoveDirection { .. }
                        | ClientMessage::PlayerFace { .. }
                        | ClientMessage::PlayerAttack { .. }
                        | ClientMessage::StartPlayerAttack { .. }
                        | ClientMessage::UseAbility { .. }
                ))
        {
            return Err(anyhow::anyhow!("Waiting for teleport completion"));
        }
        if self.self_player.as_ref().is_some_and(|me| me.petrified)
            && msg.blocked_while_petrified(false)
        {
            return Err(anyhow::anyhow!("Turned to stone; wait for it to wear off"));
        }
        if teleporting {
            self.invalidate_position();
            self.cmd_tx
                .send(ClientMessage::PlayerMoveStop {
                    request_id: self.move_request_id,
                })
                .await
                .map_err(|e| anyhow::anyhow!("Command channel closed: {e}"))?;
        }
        let double_slash = matches!(
            &msg,
            ClientMessage::UseAbility {
                ability: onlinerpg_shared::ability::AbilityId::DaggerDoubleSlash,
                ..
            }
        );
        let player_attack = double_slash || matches!(&msg, ClientMessage::PlayerAttack { .. });
        let fishing_cast = matches!(&msg, ClientMessage::FishingCast { .. });
        let fishing_stop = matches!(&msg, ClientMessage::FishingStop);
        if let ClientMessage::UseAbility { ability, .. } = &msg {
            let wait = self.ability_wait(*ability);
            if let Some(info) = super::buff_ability(*ability).filter(|_| !wait.is_zero()) {
                if *ability == AbilityId::GuardianWard && !self.buff_remaining(*ability).is_zero() {
                    self.push_agent_event(format!(
                        "[GuardianWardSkipped] Your ward is already active. Recast available in {:.1}s.",
                        wait.as_secs_f32()
                    ));
                    return Ok(());
                }
                self.push_agent_event(format!(
                    "[{}Failed] Wait {:.1}s before casting {} again.",
                    info.tag,
                    wait.as_secs_f32(),
                    info.name
                ));
                return Ok(());
            }
        }
        if let ClientMessage::UseAbility {
            ability: AbilityId::ValhallaCharge,
            ..
        } = &msg
        {
            let wait = self.player_attack_wait();
            if !wait.is_zero() {
                self.push_agent_event(format!(
                    "[ValhallaChargeFailed] Your basic attack is still recovering; wait {:.1}s before charging.",
                    wait.as_secs_f32()
                ));
                return Ok(());
            }
        }
        if double_slash {
            let wait = self.double_slash_wait().max(self.player_attack_wait());
            if !wait.is_zero() {
                self.push_agent_event(format!(
                    "[DoubleSlashFailed] Still recovering; wait {:.1}s before trying Double Slash again.",
                    wait.as_secs_f32()
                ));
                return Ok(());
            }
        }
        if player_attack && !self.player_attack_wait().is_zero() {
            // The combat loop retries the latest target after the cooldown.
            return Ok(());
        }
        let mut started_auto_attack: Option<ActiveAutoAttack> = None;
        let face_rotation = match &msg {
            ClientMessage::PlayerFace { rotation } => Some(*rotation),
            _ => None,
        };
        let msg = match msg {
            ClientMessage::CloseStall => {
                self.open_stall = None;
                ClientMessage::CloseStall
            }
            ClientMessage::StartPlayerAttack {
                monster_id,
                dagger_skill,
                ..
            } => {
                let next_id = self.attack_request_id.wrapping_add(1);
                self.attack_request_id = if next_id == 0 { 1 } else { next_id };
                started_auto_attack = Some(ActiveAutoAttack {
                    monster_id: monster_id.clone(),
                    request_id: self.attack_request_id,
                });
                ClientMessage::StartPlayerAttack {
                    monster_id,
                    dagger_skill,
                    request_id: self.attack_request_id,
                }
            }
            ClientMessage::StopPlayerAttack { request_id } => {
                if self
                    .active_auto_attack
                    .as_ref()
                    .is_some_and(|a| a.request_id == request_id)
                {
                    self.active_auto_attack = None;
                }
                ClientMessage::StopPlayerAttack { request_id }
            }
            ClientMessage::PlayerMoveGoal {
                x,
                z,
                y,
                sprinting,
                stop_at_entrance,
                chase_monster_id,
                stop_range,
                ..
            } => {
                self.active_auto_attack = None;
                self.move_request_id = self.move_request_id.wrapping_add(1);
                self.move_status = Some(onlinerpg_shared::messages::MoveStatus::Searching);
                ClientMessage::PlayerMoveGoal {
                    request_id: self.move_request_id,
                    x,
                    z,
                    y,
                    sprinting,
                    stop_at_entrance,
                    client_position: self
                        .self_player
                        .as_ref()
                        .map(|p| [p.position.x, p.position.z]),
                    chase_monster_id,
                    stop_range,
                }
            }
            other @ ClientMessage::PlayerMoveDirection { .. } => {
                self.active_auto_attack = None;
                other
            }
            ClientMessage::PlayerMoveStop { .. } => {
                self.active_auto_attack = None;
                self.move_request_id = self.move_request_id.wrapping_add(1);
                self.move_status = Some(onlinerpg_shared::messages::MoveStatus::Searching);
                ClientMessage::PlayerMoveStop {
                    request_id: self.move_request_id,
                }
            }
            ClientMessage::InteractObject {
                object_type,
                object_id,
            } => {
                // Mirror the pose on send, not on the server echo: a stale
                // LLM response can run this same tick, and
                // refuses_play_command must already see the bed under us or
                // its /play_music replaces the pose.
                self.set_self_pose(Some(object_type.clone()), Some(object_id));
                ClientMessage::InteractObject {
                    object_type,
                    object_id,
                }
            }
            ClientMessage::StopInteraction => {
                self.set_self_pose(None, None);
                ClientMessage::StopInteraction
            }
            other => other,
        };
        self.cmd_tx
            .send(msg)
            .await
            .map_err(|e| anyhow::anyhow!("Command channel closed: {e}"))?;
        if teleporting {
            self.teleport_pending_until = Some(tokio::time::Instant::now() + TELEPORT_ACK_TIMEOUT);
        }
        if let Some(rotation) = face_rotation {
            self.last_face_rotation = Some(rotation);
        }
        if let Some(active) = started_auto_attack {
            if self
                .out_of_range_retries
                .as_ref()
                .is_some_and(|(id, _)| id != &active.monster_id)
            {
                self.out_of_range_retries = None;
            }
            if self.player_attack_wait().is_zero() {
                self.last_player_attack_at = Some(tokio::time::Instant::now());
            }
            self.active_auto_attack = Some(active);
            self.last_attack_rejected = None;
            self.last_auto_attack_stop = None;
        }
        if player_attack {
            self.last_player_attack_at = Some(tokio::time::Instant::now());
        }
        if drinking_potion {
            self.last_potion_sent_at = Some(tokio::time::Instant::now());
        }
        if fishing_cast {
            self.fishing_retry_at = Some(tokio::time::Instant::now() + FISHING_CAST_ACK_TIMEOUT);
        } else if fishing_stop {
            self.set_self_fishing(false);
            self.fishing_retry_at = Some(tokio::time::Instant::now() + FISHING_RECAST_DELAY);
        }
        if from_action {
            self.action_commands_sent += 1;
        }
        Ok(())
    }

    /// How much an action has done so far. Neither counter moving between two
    /// marks means it left no trace — see the `[NoResult]` backstop in
    /// `handle_response`. Ambient events and background commands stay out of
    /// the counters so concurrent traffic cannot pass for a result.
    pub fn action_progress(&self) -> ActionProgress {
        ActionProgress {
            events_start: self.agent_events.len(),
            action_events: self.action_events_pushed,
            commands_sent: self.action_commands_sent,
        }
    }

    pub fn record_action_progress(&mut self) {
        self.action_events_pushed += 1;
    }

    /// Drain pending commands (from monster AI reactions, spawn requests, etc.)
    pub fn drain_pending_commands(&mut self) -> Vec<ClientMessage> {
        std::mem::take(&mut self.pending_commands)
    }
}
