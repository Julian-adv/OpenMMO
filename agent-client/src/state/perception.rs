use super::*;

const COMBAT_IDLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
const ASSIST_RANGE_M: f32 = 20.0;
const RETALIATE_RANGE_M: f32 = 10.0;
const ESCORT_LEASH_M: f32 = 20.0;
const ESCORT_ENGAGE_M: f32 = 10.0;
const OUTWARD_CHASE_WEIGHT: f32 = 0.5;

fn set_id(slot: &mut Option<String>, value: &str) {
    match slot {
        Some(id) if id == value => {}
        Some(id) => {
            id.clear();
            id.push_str(value);
        }
        None => *slot = Some(value.to_owned()),
    }
}

impl SharedState {
    pub(crate) fn dialogue_only(&self) -> bool {
        self.self_player.as_ref().is_some_and(|player| {
            player.is_official_npc && crate::shop_info::dialogue_only(&player.name)
        })
    }

    pub(crate) fn dialogue_ignores_event(&self, event: &ServerMessage) -> bool {
        self.dialogue_only()
            && matches!(
                event,
                ServerMessage::MonsterSpawned { .. }
                    | ServerMessage::MonsterMoved { .. }
                    | ServerMessage::MonsterRemoved { .. }
                    | ServerMessage::MonsterDead { .. }
                    | ServerMessage::MonsterAttackedPlayer { .. }
                    | ServerMessage::MonsterSkillStarted { .. }
                    | ServerMessage::MonsterSkillStruck { .. }
                    | ServerMessage::MonsterGroundStrike { .. }
                    | ServerMessage::PlayerAttacked { .. }
                    | ServerMessage::PlayerAttackRejected { .. }
                    | ServerMessage::PlayerAttackStopped { .. }
                    | ServerMessage::PlayerDead { .. }
                    | ServerMessage::PlayerHealthUpdate { .. }
                    | ServerMessage::XpGained { .. }
                    | ServerMessage::DaggerDoubleSlashStarted { .. }
                    | ServerMessage::DaggerDoubleSlashRejected { .. }
                    | ServerMessage::DaggerDoubleSlashSkipped { .. }
            )
    }

    fn set_monster_chasing(&mut self, monster_id: &str, pid: PlayerId) -> Option<PlayerId> {
        if let Some(slot) = self.monster_chasing.get_mut(monster_id) {
            Some(std::mem::replace(slot, pid))
        } else {
            self.monster_chasing.insert(monster_id.to_owned(), pid);
            None
        }
    }

    pub(super) fn record_self_combat(&mut self, monster_id: &str, attacked_self: bool) {
        if attacked_self {
            self.self_attacked_count = self.self_attacked_count.wrapping_add(1);
            set_id(&mut self.last_attacker_id, monster_id);
            if let Some(self_id) = self.self_player_id {
                let live = !self.dialogue_only()
                    && self
                        .nearby_monsters
                        .get(monster_id)
                        .is_some_and(|m| live_on_floor(m, self.self_floor_level));
                if live && self.set_monster_chasing(monster_id, self_id) != Some(self_id) {
                    self.record_self_aggro(monster_id);
                }
            }
        }
        let now = tokio::time::Instant::now();
        self.combat_monsters
            .retain(|_, (at, _)| now.saturating_duration_since(*at) < COMBAT_IDLE_TIMEOUT);
        if let Some((at, struck)) = self.combat_monsters.get_mut(monster_id) {
            *at = now;
            *struck |= attacked_self;
        } else {
            self.combat_monsters
                .insert(monster_id.into(), (now, attacked_self));
        }
    }

    pub(super) fn record_monster_chase(
        &mut self,
        monster_id: &str,
        state: MonsterState,
        chasing: Option<PlayerId>,
    ) {
        let Some(pid) = chasing else {
            if self.monster_chasing.is_empty()
                || matches!(state, MonsterState::Attack | MonsterState::Hit)
            {
                return;
            }
            let Some(prev) = self.monster_chasing.remove(monster_id) else {
                return;
            };
            if state != MonsterState::Walk
                || self.self_player_id != Some(prev)
                || self.dialogue_only()
                || !self.self_player.as_ref().is_some_and(|me| me.health > 0)
            {
                return;
            }
            if let Some(m) = self
                .nearby_monsters
                .get(monster_id)
                .filter(|m| live_on_floor(m, self.self_floor_level))
            {
                let name = crate::monster_defs::monster_name(&m.monster_type);
                self.push_ambient_event(format!(
                    "[Leash] {name} [{monster_id}] broke off pursuit and is walking back."
                ));
            }
            return;
        };
        let Some(monster_pos) = self
            .nearby_monsters
            .get(monster_id)
            .filter(|m| live_on_floor(m, self.self_floor_level))
            .map(|m| m.position)
        else {
            if !self.monster_chasing.is_empty() {
                self.monster_chasing.remove(monster_id);
            }
            return;
        };
        let prev = self.set_monster_chasing(monster_id, pid);
        if self.self_player_id != Some(pid) || prev == Some(pid) || self.dialogue_only() {
            return;
        }
        let name = self
            .nearby_monsters
            .get(monster_id)
            .map(|m| crate::monster_defs::monster_name(&m.monster_type))
            .unwrap_or(monster_id);
        let msg = match self.self_player.as_ref() {
            Some(me) => {
                let d = crate::geom::PlanarDelta::between(&me.position, &monster_pos).dist;
                format!(
                    "[MonsterAggro] {name} [{monster_id}] noticed you ({d:.0}m away) and is closing in."
                )
            }
            None => format!("[MonsterAggro] {name} [{monster_id}] noticed you and is closing in."),
        };
        self.record_self_aggro(monster_id);
        self.push_ambient_event(msg);
    }

    fn record_self_aggro(&mut self, monster_id: &str) {
        self.self_aggroed_count = self.self_aggroed_count.wrapping_add(1);
        set_id(&mut self.last_aggro_id, monster_id);
    }

    pub(crate) fn self_attacked_count(&self) -> u64 {
        self.self_attacked_count
    }

    pub(crate) fn self_aggroed_count(&self) -> u64 {
        self.self_aggroed_count
    }

    fn monster_label(&self, id: &str) -> String {
        match self.nearby_monsters.get(id) {
            Some(m) => format!(
                "{} [{id}]",
                crate::monster_defs::monster_name(&m.monster_type)
            ),
            None => format!("[{id}]"),
        }
    }

    pub fn last_attacker_label(&self) -> Option<String> {
        let id = self.last_attacker_id.as_deref()?;
        Some(self.monster_label(id))
    }

    pub fn last_aggro_label(&self) -> Option<String> {
        let id = self.last_aggro_id.as_deref()?;
        Some(self.monster_label(id))
    }

    /// Nearest live monster on our floor that recently attacked us.
    pub fn next_attacker(&self) -> Option<String> {
        if self.player_trade_in_progress() || self.missing_ammo().is_some() {
            return None;
        }
        let player = self
            .self_player
            .as_ref()
            .filter(|p| p.health > 0 && !p.petrified)?;
        self.nearest_recent_combat(player, self.attack_reach().max(RETALIATE_RANGE_M), true)
    }

    pub fn nearest_combat_target(&self) -> Option<String> {
        self.next_attacker()
            .or_else(|| self.nearest_chaser())
            .or_else(|| self.nearest_live_monster())
    }

    fn nearest_chaser(&self) -> Option<String> {
        if self.player_trade_in_progress() || self.monster_chasing.is_empty() {
            return None;
        }
        let self_id = self.self_player_id?;
        let player = self
            .self_player
            .as_ref()
            .filter(|p| p.health > 0 && !p.petrified)?;
        self.monster_chasing
            .iter()
            .filter(|(_, pid)| **pid == self_id)
            .filter_map(|(id, _)| {
                let m = self.nearby_monsters.get(id)?;
                live_on_floor(m, self.self_floor_level)
                    .then(|| (m.position.dist_xz_sq(&player.position), id))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id)| id.clone())
    }

    fn nearest_live_monster(&self) -> Option<String> {
        if self.player_trade_in_progress() {
            return None;
        }
        let player = self
            .self_player
            .as_ref()
            .filter(|p| p.health > 0 && !p.petrified)?;
        self.nearby_monsters
            .values()
            .filter(|m| live_on_floor(m, self.self_floor_level))
            .min_by(|a, b| {
                a.position
                    .dist_xz_sq(&player.position)
                    .total_cmp(&b.position.dist_xz_sq(&player.position))
            })
            .map(|m| m.id.clone())
    }

    /// The nearest live monster that recently struck a self-defending
    /// official NPC and is still within weapon reach on its floor.
    pub(crate) fn self_defense_target(&self) -> Option<String> {
        let player = self
            .live_official_npc()
            .filter(|p| crate::shop_info::self_defense(&p.name))?;
        if self.mercenary_posting.is_some() && self.escort_combat_anchor(player).is_none() {
            return None;
        }
        let reach = self.attack_reach();
        self.nearest_recent_combat(player, reach, false)
    }

    /// Whether we join the fights of those around us.
    pub(crate) fn protects(&self) -> bool {
        self.live_official_npc()
            .is_some_and(|p| crate::shop_info::protects(&p.name))
    }

    /// Whether we walk with the weapon put away and draw it only to fight.
    pub(crate) fn stows_weapon(&self) -> bool {
        self.live_official_npc().is_some_and(|p| {
            crate::shop_info::protects(&p.name) || crate::shop_info::self_defense(&p.name)
        })
    }

    pub(crate) fn mercenary_employer_location(&self) -> Option<(Position, i8)> {
        let emp_id = self.mercenary_posting.as_ref()?.employer_id;
        let party = self.party_positions.get(&emp_id).copied();
        self.nearby_players
            .get(&emp_id)
            .filter(|p| party.is_none_or(|(_, floor)| floor == p.floor_level))
            .map(|p| (p.position, p.floor_level))
            .or(party)
    }

    fn escort_combat_anchor(&self, me: &Player) -> Option<Position> {
        let (anchor, floor) = self.mercenary_employer_location()?;
        (floor == me.floor_level
            && anchor.dist_xz_sq(&me.position) <= ESCORT_ENGAGE_M * ESCORT_ENGAGE_M)
            .then_some(anchor)
    }

    pub(crate) fn mercenary_should_break_combat(&self, monster_id: &str) -> bool {
        self.mercenary_posting.is_some()
            && self.should_abandon_chase(self.chase_monster_location(monster_id))
    }

    pub(crate) fn should_abandon_chase(&self, target: Option<(Position, i8, bool)>) -> bool {
        let Some(post) = &self.mercenary_posting else {
            return false;
        };
        let Some(me) = self.live_official_npc() else {
            return false;
        };
        let Some((employer, floor)) = self.mercenary_employer_location() else {
            return true;
        };
        let gap = employer.dist_xz_sq(&me.position).sqrt();
        if floor != me.floor_level
            || gap >= ESCORT_LEASH_M
            || post.stance == onlinerpg_shared::mercenary::MercenaryStance::Follow
        {
            return true;
        }
        let Some((target, target_floor, _)) = target else {
            return false;
        };
        let outward = (employer.dist_xz_sq(&target).sqrt() - self.attack_reach() - gap).max(0.0);
        target_floor != floor || gap + OUTWARD_CHASE_WEIGHT * outward >= ESCORT_LEASH_M
    }

    pub(crate) fn assist_target(&self) -> Option<String> {
        let me = self.live_official_npc()?;
        let Some(post) = &self.mercenary_posting else {
            if !crate::shop_info::protects(&me.name) {
                return None;
            }
            return self.nearest_recent_combat(me, ASSIST_RANGE_M, false);
        };
        if post.stance == onlinerpg_shared::mercenary::MercenaryStance::Follow {
            return None;
        }
        let anchor = self.escort_combat_anchor(me)?;
        if let Some(id) = self.nearest_recent_combat(me, ASSIST_RANGE_M, false) {
            return Some(id);
        }
        if post.stance != onlinerpg_shared::mercenary::MercenaryStance::Aggressive {
            return None;
        }
        const AGGRESSIVE_RANGE_SQ: f32 = 12.0 * 12.0;
        self.nearby_monsters
            .iter()
            .filter(|(_, m)| live_on_floor(m, me.floor_level))
            .filter_map(|(id, m)| {
                let d = anchor.dist_xz_sq(&m.position);
                (d <= AGGRESSIVE_RANGE_SQ).then_some((d, id))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id)| id.clone())
    }

    pub(crate) fn mercenary_ability(
        &self,
        in_combat: bool,
    ) -> Option<(onlinerpg_shared::ability::AbilityId, Option<PlayerId>)> {
        use onlinerpg_shared::ability::AbilityId;
        use onlinerpg_shared::CharacterClass;
        let post = self.mercenary_posting.as_ref()?;
        let me = self.live_official_npc()?;
        if self.mercenary_employer_location()?.1 != me.floor_level {
            return None;
        }
        let now = tokio::time::Instant::now();
        let ready = |a: AbilityId| {
            self.self_mana
                .is_some_and(|(mana, _)| mana >= a.mana_cost())
                && self.ability_wait(a).is_zero()
                && self.buff_expires_at.get(&a).is_none_or(|&end| end <= now)
        };
        match me.class {
            CharacterClass::Knight if in_combat && ready(AbilityId::GuardianWard) => {
                Some((AbilityId::GuardianWard, None))
            }
            CharacterClass::Barbarian if in_combat && ready(AbilityId::Rage) => {
                Some((AbilityId::Rage, None))
            }
            CharacterClass::Priest if ready(AbilityId::HealingPrayer) => {
                let emp_low = self.nearby_players.get(&post.employer_id).is_some_and(|e| {
                    e.floor_level == me.floor_level
                        && e.health > 0
                        && e.max_health > 0
                        && e.health * 4 < e.max_health * 3
                });
                if emp_low {
                    return Some((AbilityId::HealingPrayer, Some(post.employer_id)));
                }
                let self_low = me.max_health > 0 && me.health * 4 < me.max_health * 3;
                self_low.then_some((AbilityId::HealingPrayer, self.self_player_id))
            }
            _ => None,
        }
    }

    fn live_official_npc(&self) -> Option<&Player> {
        self.self_player
            .as_ref()
            .filter(|p| p.is_official_npc && p.health > 0)
    }

    fn nearest_recent_combat(
        &self,
        player: &Player,
        range: f32,
        attacked_self_only: bool,
    ) -> Option<String> {
        let now = tokio::time::Instant::now();
        let range_sq = range * range;
        self.combat_monsters
            .iter()
            .filter(|(_, (at, struck))| {
                (!attacked_self_only || *struck)
                    && now.saturating_duration_since(*at) < COMBAT_IDLE_TIMEOUT
            })
            .filter_map(|(id, _)| {
                let monster = self
                    .nearby_monsters
                    .get(id)
                    .filter(|m| live_on_floor(m, player.floor_level))?;
                let dist_sq = player.position.dist_xz_sq(&monster.position);
                (dist_sq <= range_sq).then_some((dist_sq, id))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id)| id.clone())
    }

    pub(super) fn record_combat_victims<'a>(
        &mut self,
        monster_id: &str,
        victims: impl IntoIterator<Item = &'a PlayerId>,
    ) -> bool {
        let mut hit_self = false;
        let mut assist = false;
        let protector = self
            .live_official_npc()
            .filter(|p| crate::shop_info::protects(&p.name))
            .map(|p| (p.floor_level, p.position));
        let merc_employer = self.mercenary_posting.as_ref().map(|p| p.employer_id);
        for player_id in victims {
            if self.self_player_id.as_ref() == Some(player_id) {
                hit_self = true;
            } else if merc_employer == Some(*player_id) {
                assist = true;
            } else if !hit_self && !assist {
                if let (Some((floor, pos)), Some(other)) =
                    (protector, self.nearby_players.get(player_id))
                {
                    if other.floor_level == floor
                        && other.position.dist_xz_sq(&pos) <= ASSIST_RANGE_M * ASSIST_RANGE_M
                    {
                        assist = true;
                    }
                }
            }
        }
        if hit_self || assist {
            self.record_self_combat(monster_id, hit_self);
        }
        hit_self
    }

    /// A blow traded with `player_id`: ours always counts, and a protector
    /// takes up the fight of anyone within `ASSIST_RANGE_M`.
    pub(super) fn record_combat(
        &mut self,
        monster_id: &str,
        player_id: &PlayerId,
        monster_attacked: bool,
    ) {
        let mine = self.self_player_id.as_ref() == Some(player_id);
        let near = || {
            let me = self.live_official_npc()?;
            let other = self.nearby_players.get(player_id)?;
            Some(
                other.floor_level == me.floor_level
                    && other.position.dist_xz_sq(&me.position) <= ASSIST_RANGE_M.powi(2),
            )
        };
        let merc_employer = self
            .mercenary_posting
            .as_ref()
            .is_some_and(|p| p.employer_id == *player_id);
        if mine {
            self.record_self_combat(monster_id, monster_attacked);
        } else if (self.protects() || merc_employer) && near() == Some(true) {
            self.record_self_combat(monster_id, false);
        }
    }

    /// A chase that failed leaves the monster alone until it strikes again.
    pub fn forget_combat(&mut self, monster_id: &str) {
        self.combat_monsters.remove(monster_id);
    }

    /// Draw or put away the main-hand weapon; `None` when already so.
    pub(crate) fn weapon_command(&self, armed: bool) -> Option<onlinerpg_shared::ClientMessage> {
        use onlinerpg_shared::inventory::EquipSlot;
        if armed == self.main_hand_weapon().is_some() {
            return None;
        }
        if !armed {
            return Some(onlinerpg_shared::ClientMessage::UnequipItem {
                slot: EquipSlot::MainHand,
            });
        }
        self.self_bag
            .iter()
            .find(|item| {
                crate::item_defs::get(&item.item_def_id).is_some_and(|def| {
                    def.equip_slot == Some(EquipSlot::MainHand)
                        && def.category.as_deref() == Some("weapon")
                })
            })
            .map(|item| onlinerpg_shared::ClientMessage::EquipItem {
                instance_id: item.instance_id,
            })
    }

    pub(crate) fn schedule_combat_active(&self) -> bool {
        let Some(player) = self.live_official_npc() else {
            return false;
        };
        let now = tokio::time::Instant::now();
        self.combat_monsters.iter().any(|(id, (at, _))| {
            now.saturating_duration_since(*at) < COMBAT_IDLE_TIMEOUT
                && self
                    .nearby_monsters
                    .get(id)
                    .is_none_or(|m| live_on_floor(m, player.floor_level))
        })
    }

    /// How much farther than us a living named player in sight stands from `(x, z)`.
    pub(crate) fn lag_of_named(&self, name: &str, x: f32, z: f32) -> Option<f32> {
        let me = self.self_player.as_ref()?.position;
        let target = onlinerpg_shared::Position { x, y: me.y, z };
        self.players_on_my_floor()
            .map(|(_, player)| player)
            .find(|player| player.name == name && player.health > 0)
            .map(|player| {
                player.position.dist_xz_sq(&target).sqrt() - me.dist_xz_sq(&target).sqrt()
            })
    }

    pub(crate) fn is_dead(&self) -> bool {
        self.self_player.as_ref().is_some_and(|p| p.health == 0)
    }

    /// Characters on our own floor we can reach or name; what the LLM sees
    /// goes through `players_in_my_space`.
    pub(super) fn players_on_my_floor(&self) -> impl Iterator<Item = (&PlayerId, &Player)> {
        self.nearby_players
            .iter()
            .filter(|(_, p)| p.floor_level == self.self_floor_level)
    }

    /// Whether `other` is in our house, or outdoors with us: walls hide the rest.
    pub(super) fn shares_space(&self, other: &Player) -> bool {
        let world = self.world_cache.read().unwrap();
        self.my_house(&world).is_none_or(|mine| {
            mine == world.house_at(other.position.x, other.position.z, other.floor_level)
        })
    }

    /// Our house, or `None` outdoors; the outer `None` means we have no position yet.
    fn my_house<'w>(&self, world: &'w super::WorldCache) -> Option<Option<&'w str>> {
        let me = self.self_player.as_ref()?;
        Some(world.house_at(me.position.x, me.position.z, self.self_floor_level))
    }

    /// Characters on our floor we can see past the walls.
    pub(super) fn players_in_my_space(&self) -> impl Iterator<Item = (&PlayerId, &Player)> {
        let world = self.world_cache.read().unwrap();
        let mine = self.my_house(&world);
        let seen: Vec<_> = self
            .players_on_my_floor()
            .filter(|(_, p)| {
                mine.is_none_or(|h| h == world.house_at(p.position.x, p.position.z, p.floor_level))
            })
            .collect();
        seen.into_iter()
    }

    /// Monsters on our own floor — cross-floor ones read to the LLM as
    /// phantom respawns.
    pub(super) fn monsters_on_my_floor(&self) -> impl Iterator<Item = &Monster> {
        self.nearby_monsters
            .values()
            .filter(|m| m.floor_level == self.self_floor_level)
    }

    /// Emit a [Sighted] event when any point of interest — a monster, dropped
    /// loot, a dungeon entrance — enters EVENT_DELIVERY_RADIUS on our floor, and
    /// forget it once it drifts well past the edge so a re-entry announces
    /// again. Without this the agent walks straight past everything between
    /// scheduled turns. Only an aggressive monster wakes the driver; the rest
    /// ride to the next prompt so a long walk isn't cut every few metres.
    pub(super) fn check_sightings(&mut self) {
        let (self_pos, self_floor) = match self.self_player.as_ref() {
            Some(p) => (p.position, self.self_floor_level),
            None => return,
        };

        // (typed key, description, wakes_driver)
        let mut newly: Vec<(String, String, bool)> = Vec::new();
        // Keys still close enough to stay "seen" — a wider ring than the entry
        // radius so a POI hovering at the edge doesn't announce every tick.
        let mut nearby: HashSet<String> = HashSet::new();
        let dialogue_only = self.dialogue_only();
        let sighted = &self.sighted_pois;
        // Ring bookkeeping shared by every POI kind; hands the key back only
        // when the POI just entered sight.
        let mut track = |key: String| -> Option<String> {
            let new = !sighted.contains(&key);
            nearby.insert(key.clone());
            new.then_some(key)
        };

        // Only aggressive monsters get a sighting event: they are the ones
        // worth waking the driver for, and CURRENT STATE already lists every
        // monster in sight — one event line per grazing mob would flood the
        // prompt in a dense spawn field.
        for (id, m) in &self.nearby_monsters {
            if dialogue_only || !m.aggressive || !live_on_floor(m, self_floor) {
                continue;
            }
            if let Some(key) = track(format!("m:{id}")) {
                newly.push((key, format_monster_sighting(&self_pos, id, m), true));
            }
        }

        for (iid, item) in &self.ground_items {
            if item.floor_level != self_floor {
                continue;
            }
            if self.self_player_id.is_some() && item.dropped_by == self.self_player_id {
                continue;
            }
            if let Some(key) = track(format!("i:{iid}")) {
                newly.push((
                    key,
                    format_ground_item_sighting(&self_pos, *iid, item),
                    false,
                ));
            }
        }

        if self_floor >= 0 {
            let wc = self.world_cache.read().unwrap();
            for dg in wc.all_dungeons() {
                let d = crate::geom::PlanarDelta::to_xz(&self_pos, dg.entrance.x, dg.entrance.z);
                if d.dist > EVENT_DELIVERY_RADIUS {
                    continue;
                }
                if let Some(key) = track(format!("d:{}", dg.name)) {
                    newly.push((key, format_dungeon_sighting(&self_pos, dg), false));
                }
            }
        }

        // Re-entry announces again after the subject leaves the active view.
        self.sighted_pois.retain(|k| nearby.contains(k));

        for (key, note, wake) in newly {
            self.sighted_pois.insert(key);
            if wake {
                self.push_ambient_event(note);
            } else {
                self.push_ambient_event_quiet(note);
            }
        }
    }

    pub(super) fn refresh_sighting_line(&self, line: String) -> Option<String> {
        let Some(body) = line.strip_prefix("[Sighted] ") else {
            return Some(line);
        };
        let Some(self_pos) = self.self_player.as_ref().map(|p| p.position) else {
            return Some(line);
        };
        if let Some(rest) = body.strip_prefix("loot on the ground: ") {
            return rest
                .split_once("[id ")
                .and_then(|(_, tail)| tail.split_once(']'))
                .and_then(|(num, _)| num.parse::<u64>().ok())
                .and_then(|iid| {
                    self.ground_items
                        .get(&iid)
                        .filter(|item| item.floor_level == self.self_floor_level)
                        .map(|item| format_ground_item_sighting(&self_pos, iid, item))
                })
                .or(Some(line));
        }
        if let Some((name, _)) = body.split_once(" entrance (") {
            if self.self_floor_level >= 0 {
                let wc = self.world_cache.read().unwrap();
                if let Some(dg) = wc.all_dungeons().iter().find(|d| d.name == name) {
                    return Some(format_dungeon_sighting(&self_pos, dg));
                }
            }
            return Some(line);
        }
        let Some((id, _)) = body
            .split_once(" — ")
            .and_then(|(head, _)| head.split_once(" ["))
            .and_then(|(_, tail)| tail.split_once(']'))
        else {
            return Some(line);
        };
        if self.dead_monster_ids.contains_key(id) {
            return None;
        }
        self.nearby_monsters
            .get(id)
            .filter(|m| live_on_floor(m, self.self_floor_level))
            .map(|m| format_monster_sighting(&self_pos, id, m))
            .or(Some(line))
    }

    /// Remember an item on the ground.
    pub(crate) fn remember_ground_item(&mut self, item: GroundItem) {
        self.ground_items.insert(item.instance_id, item);
    }

    /// One ground item by instance id.
    pub fn ground_item(&self, instance_id: u64) -> Option<&GroundItem> {
        self.ground_items.get(&instance_id)
    }

    /// Who else alone may pick this ground item up for now.
    pub fn loot_claimant(&self, item: &GroundItem) -> Option<String> {
        let owner = item.claimed_by?;
        (self.self_player_id != Some(owner)).then(|| self.visible_name(&owner))
    }

    /// Active ground items on our floor, closest first.
    pub fn ground_items_in_sight(&self) -> Vec<(f32, &GroundItem)> {
        let Some(sp) = self.self_player.as_ref() else {
            return Vec::new();
        };
        let mut in_sight: Vec<_> = self
            .ground_items
            .values()
            .filter(|item| item.floor_level == self.self_floor_level)
            .map(|item| (item.position.dist_xz_sq(&sp.position), item))
            .collect();
        in_sight.sort_by(|a, b| a.0.total_cmp(&b.0));
        in_sight
    }

    /// The ground item in sight that `asked` names: exact def id or display
    /// name, then substring, nearest first. The one matcher for pickup and
    /// move-by-name, so what pickup would take, move walks to.
    pub fn ground_item_named(&self, asked: &str) -> Option<(u64, String)> {
        let in_sight = self.ground_items_in_sight();
        let ids: Vec<&str> = in_sight
            .iter()
            .map(|(_, i)| i.item_def_id.as_str())
            .collect();
        let def_id = crate::item_defs::resolve_named(&ids, asked)?;
        // The nearest one we may take, else the nearest at all.
        let (_, item) = in_sight
            .iter()
            .filter(|(_, i)| i.item_def_id == def_id)
            .min_by_key(|(_, i)| self.loot_claimant(i).is_some())?;
        Some((item.instance_id, item.item_def_id.clone()))
    }
}

fn format_sighting(self_pos: &Position, x: f32, z: f32, subject: String) -> String {
    let d = crate::geom::PlanarDelta::to_xz(self_pos, x, z);
    format!(
        "[Sighted] {subject} — at ({x:.0}, {z:.0}), {:.0}m {}.",
        d.dist,
        compass(d.dx, d.dz),
    )
}

fn format_monster_sighting(self_pos: &Position, id: &str, m: &Monster) -> String {
    format_sighting(
        self_pos,
        m.position.x,
        m.position.z,
        format!(
            "{} [{id}] {}",
            crate::monster_defs::monster_name(&m.monster_type),
            crate::state::hp_text(m.health, m.max_health),
        ),
    )
}

fn format_ground_item_sighting(self_pos: &Position, iid: u64, item: &GroundItem) -> String {
    format_sighting(
        self_pos,
        item.position.x,
        item.position.z,
        format!("loot on the ground: {} [id {iid}]", item.item_def_id),
    )
}

fn format_dungeon_sighting(self_pos: &Position, dg: &crate::dungeon::Dungeon) -> String {
    format_sighting(
        self_pos,
        dg.entrance.x,
        dg.entrance.z,
        format!("{} entrance ({} floors)", dg.name, dg.max_depth()),
    )
}

fn live_on_floor(monster: &Monster, floor: i8) -> bool {
    !monster.is_dead() && monster.floor_level == floor
}
