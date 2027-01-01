use super::{Active, Entry, ServerBrains};
use crate::types::PlayerId;
use onlinerpg_shared::monster_ai::{AiState, GroupOrder};
use rand::Rng;
use std::time::Instant;

pub(super) type GroupSlots = [Option<usize>; super::super::wildlife::MAX_GROUP_SIZE];

impl Entry {
    pub(super) fn should_howl(
        &mut self,
        previous: Option<GroupOrder>,
        night: bool,
        delta_ms: f32,
        rng: &mut impl Rng,
    ) -> bool {
        // A leader outside the target's view waits while the pack hunts.
        let hunting = |order| matches!(order, Some(GroupOrder::Hunt { .. } | GroupOrder::Wait));
        if hunting(self.brain.group_order) {
            self.night_howl_ms = None;
            return !hunting(previous);
        }
        if !night || self.brain.in_combat() {
            self.night_howl_ms = None;
            return false;
        }
        let remaining = self
            .night_howl_ms
            .get_or_insert_with(|| rng.gen_range(45_000.0..90_000.0));
        *remaining -= delta_ms;
        if *remaining > 0.0 || self.brain.state() != AiState::Idle {
            return false;
        }
        self.night_howl_ms = None;
        true
    }
}

impl ServerBrains {
    pub(super) fn coordinate_group(&self, slots: &GroupSlots, active: &mut [Active]) {
        let members = slots.iter().flatten().copied();
        let Some(lead) = members.clone().next() else {
            return;
        };
        let count = members.clone().count();
        if count < 2
            || !members
                .clone()
                .any(|i| active[i].tick_alone || !active[i].players.is_empty())
        {
            return;
        }
        let leader = &self.entries[&active[lead].id].brain;
        let hunt = if leader.behavior == super::AGGRESSIVE_BEHAVIOR {
            self.pack_target(leader, members.clone().map(|i| &active[i]))
        } else {
            None
        };
        for (slot, index) in members.enumerate() {
            let member = &mut active[index];
            member.wolf_caller &= slot == 0;
            member.tick_alone = true;
            member.order = Some(match hunt {
                Some((target, angle)) if member.players.iter().any(|p| p.id == target) => {
                    GroupOrder::Hunt {
                        target,
                        angle: angle + std::f32::consts::TAU * slot as f32 / count as f32,
                    }
                }
                Some(_) => GroupOrder::Wait,
                None if index == lead => GroupOrder::Lead,
                None => self.entries[&member.id].brain.follow_order(leader),
            });
        }
    }

    fn pack_target<'a>(
        &self,
        leader: &super::MonsterBrain,
        members: impl Iterator<Item = &'a Active>,
    ) -> Option<(PlayerId, f32)> {
        let preferred = leader.target_player_id();
        let (_, _, player) = members
            .flat_map(|member| {
                let brain = &self.entries[&member.id].brain;
                let range_sq = brain.sight_range().powi(2);
                member.players.iter().filter_map(move |p| {
                    let distance = brain.position.dist_xz_sq(&p.position);
                    (p.health > 0 && !p.petrified && distance <= range_sq).then_some((
                        Some(p.id) != preferred,
                        distance,
                        p,
                    ))
                })
            })
            .min_by(|a, b| {
                a.0.cmp(&b.0)
                    .then(a.1.total_cmp(&b.1))
                    .then(a.2.id.get().cmp(&b.2.id.get()))
            })?;
        let angle = match leader.group_order {
            Some(GroupOrder::Hunt { target, angle }) if target == player.id => angle,
            _ => player
                .position
                .bearing_xz_to(&leader.position)
                .unwrap_or(0.0),
        };
        Some((player.id, angle))
    }
}

impl super::super::GameState {
    pub(in crate::game_state) async fn alert_wildlife(&self, victim: &str, attacker: PlayerId) {
        let mut brains = self.monster_brains.lock().await;
        let monsters = self.monsters.read().await;
        let Some(struck) = monsters.get(victim) else {
            return;
        };
        let Some((_, members)) = monsters.wildlife_group(struck.lifecycle) else {
            return;
        };
        let now = Instant::now();
        for id in members {
            let Some(m) = monsters.get(id).filter(|m| !m.is_dead()) else {
                continue;
            };
            let entry = brains
                .entries
                .entry(id.clone())
                .or_insert_with(|| Entry::new(self.new_brain(m), now));
            if m.monster_type == "wolf" {
                entry.brain.resume_chase(attacker);
            } else if m.monster_type == "doe" || struck.monster_type == "doe" {
                entry.brain.alert_herd(attacker);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::game_state::tests::RegisterDirectChannel;
    use crate::game_state::tests::{
        drain, make_flat_world_game_state, make_monster, make_player, pid,
    };
    use crate::types::{Position, ServerMessage};

    #[tokio::test]
    async fn an_idle_wolf_howls_only_at_night_and_waits_between_calls() {
        let game = make_flat_world_game_state("wolf_night_howl");
        game.add_player(make_player("listener", 22.0, 0.0)).await;
        let mut rx = game.register_direct_channel(&pid("listener")).await;
        let mut wolf = make_monster(
            "wolf",
            Position {
                x: 0.0,
                y: 5.0,
                z: 0.0,
            },
            0,
        );
        wolf.monster_type = "wolf".into();
        game.monsters.write().await.insert(wolf.id.clone(), wolf);
        game.insert_brain("wolf", true).await;
        for (hour, expected) in [(12, 0), (0, 1)] {
            game.debug_set_time(hour, 0);
            game.monster_brains
                .lock()
                .await
                .entries
                .get_mut("wolf")
                .unwrap()
                .night_howl_ms = Some(150.0);
            game.tick_monster_ai_by(100.0).await;
            assert!(!drain(&mut rx)
                .iter()
                .any(|m| matches!(m, ServerMessage::WolfHowled { .. })));
            game.tick_monster_ai_by(100.0).await;
            game.tick_monster_ai_by(100.0).await;
            assert_eq!(
                drain(&mut rx)
                    .iter()
                    .filter(|m| matches!(m, ServerMessage::WolfHowled { .. }))
                    .count(),
                expected
            );
        }
    }
}
