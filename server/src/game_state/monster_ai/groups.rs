use super::{Active, Entry, ServerBrains};
use crate::types::PlayerId;
use onlinerpg_shared::monster_ai::GroupOrder;
use std::time::Instant;

pub(super) type GroupSlots = [Option<usize>; super::super::wildlife::MAX_GROUP_SIZE];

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
