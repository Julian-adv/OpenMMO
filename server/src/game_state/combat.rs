use super::combat_audit::PlayerAttackWindow;
use crate::game::{character_hp, combat};
use crate::item_defs::ItemEffect;

#[derive(Debug, Clone, Copy)]
pub struct EffectiveStats {
    pub str: i32,
    pub guard: i32,
    pub cha: i32,
    pub int: i32,
    pub max_hp_bonus: u32,
    pub critical_chance_percent: u8,
}

impl From<EffectiveStats> for ServerMessage {
    fn from(s: EffectiveStats) -> Self {
        ServerMessage::EffectiveStatsUpdated {
            str: s.str,
            guard: s.guard,
            cha: s.cha,
            int: s.int,
            max_hp_bonus: s.max_hp_bonus,
            critical_chance_percent: s.critical_chance_percent,
        }
    }
}
use crate::types::{
    AttackRejectReason, CharacterAttributes, CharacterClass, MonsterLifecycle, MonsterState,
    PlayerId, Position, ServerMessage,
};
use onlinerpg_shared::ability::AbilityId;
use onlinerpg_shared::interest::{Bounds, Space, SubjectArea};
use onlinerpg_shared::inventory::{EquipSlot, GroundItem, ItemInstance, PlayerInventory};
use onlinerpg_shared::messages::{SkillVictim, XpSource};
use onlinerpg_shared::monster_ai::{SkillArea, SkillDamage, GROUND_STRIKE_RADIUS, REACH_SLACK};
use onlinerpg_shared::monster_body::reach_point;
use onlinerpg_shared::reach::{PLAYER_MELEE_REACH_METERS, REACH_SLACK_METERS};
use onlinerpg_shared::xp;
use rand::Rng;
use std::f32::consts::TAU;
use std::sync::LazyLock;
use std::time::Duration;
use tracing::{debug, info, warn};

/// XP already added under `player_characters`, awaiting `settle_xp_grants`.
pub(super) struct XpGrant {
    pub player_id: PlayerId,
    pub amount: u64,
    pub old_xp: u64,
    pub new_xp: u64,
    pub attributes: CharacterAttributes,
}

const WEAPON_DROP_OFFSET_METERS: f32 = 2.0;
// Out-of-range swings may still pull aggro when the monster is plausibly
// nearby, but farther requests are ignored to prevent remote provocation.
pub(super) const PLAYER_ATTACK_PROVOKE_RANGE_METERS: f32 = 10.0;
// Allow for positions changing between the brain tick and attack resolution.
const MONSTER_ATTACK_RANGE_TOLERANCE_METERS: f32 = 4.0;
/// A body straddling the eruption's edge is still caught.
const GROUND_STRIKE_REACH_M: f32 = GROUND_STRIKE_RADIUS + REACH_SLACK;
// Authored timing data the clients also import (data-src/player_anim_timing.csv),
// so server delays can never drift from the animations.
static PLAYER_ANIM_TIMING: LazyLock<serde_json::Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../data/player_anim_timing.json"))
        .expect("player_anim_timing.json parses")
});

fn anim_delay_ms(id: &str) -> u64 {
    PLAYER_ANIM_TIMING[id]["delayMs"]
        .as_u64()
        .unwrap_or_else(|| panic!("{id}.delayMs is a number"))
}

fn dagger_cooldown_remaining(last: Option<&u64>, now: u64) -> u64 {
    last.map_or(0, |last| {
        anim_delay_ms("dagger_skill_cooldown").saturating_sub(now.saturating_sub(*last))
    })
}

/// The blink of the `stare` clip (tools/blender-scripts/rig_floating_eye.py).
pub(super) const STARE_BLINK: Duration = Duration::from_millis(600);

// How long into the swing the blade lands.
pub(super) static PLAYER_ATTACK_IMPACT_DELAY: LazyLock<Duration> =
    LazyLock::new(|| Duration::from_millis(anim_delay_ms("player_attack_impact")));

// How long into the shot the arrow leaves, plus how long it then flies. A bow
// looses much later in its clip than a blade lands, and the arrow the clients
// draw takes a further moment to arrive, so loot must not fall while the
// archer is still drawing or the shaft is still in the air. The flight is the
// allowance at full range: the clients scale theirs by the actual distance,
// and loot landing up to that much later than a close shot's arrow is not
// something anyone can see.
pub(super) static PLAYER_RANGED_IMPACT_DELAY: LazyLock<Duration> = LazyLock::new(|| {
    Duration::from_millis(
        anim_delay_ms("player_ranged_impact") + anim_delay_ms("player_ranged_flight"),
    )
});

pub(super) static PLAYER_ATTACK_INTERVAL_MS: LazyLock<u64> =
    LazyLock::new(|| anim_delay_ms("player_attack_interval"));

/// Shared by every healing potion tier (doc/COMBAT.md).
pub(super) static HEALING_POTION_COOLDOWN_MS: LazyLock<u64> =
    LazyLock::new(|| anim_delay_ms("healing_potion_cooldown"));

// Hand-measured length of the ChestOpen clip in chest_animated.glb (re-measure
// if the GLB is re-exported): how long treasure-chest loot is withheld before
// bursting out, so the lid is open by the time the drops exist.
pub(super) static CHEST_LOOT_EJECT_DELAY: LazyLock<Duration> =
    LazyLock::new(|| Duration::from_millis(anim_delay_ms("chest_loot_eject")));

pub(super) static PROP_SWING_IMPACT_DELAY: LazyLock<Duration> =
    LazyLock::new(|| Duration::from_millis(anim_delay_ms("prop_swing_impact")));

fn dropped_weapon_position(monster_position: Position) -> Position {
    let angle = rand::thread_rng().gen_range(0.0..TAU);
    offset_position_at_angle(monster_position, angle, WEAPON_DROP_OFFSET_METERS)
}

/// Who a kill's loot and key roll belong to: the most damage dealt, the
/// earliest hitter on a tie (`max_by_key` keeps the last of equals).
pub(super) fn top_damage_dealer(damage_by: &[(PlayerId, u32)]) -> Option<PlayerId> {
    damage_by
        .iter()
        .rev()
        .max_by_key(|(_, dealt)| *dealt)
        .map(|(id, _)| *id)
}

struct MonsterAttackSnapshot {
    attack_bonus: i32,
    damage_roll: String,
    weapon_damage_roll: Option<String>,
    position: Position,
    floor_level: i8,
    attack_range: f32,
    attack_impact_delay: u32,
    hit_debuff: Option<String>,
    monster_type: String,
    rotation: f32,
    body: Option<onlinerpg_shared::monster_body::BodyFootprint>,
    field_raid: bool,
    /// Its plain swing breaks stone (`SkillSet::shatter`) this many times over.
    shatter: Option<u32>,
    /// An estate-defense raider's grade to-hit, in place of the ground's.
    place_bonus: Option<i32>,
}

enum GazeWard {
    Unseen,
    Mirror,
}

#[derive(Clone, Copy)]
enum MonsterReach<'a> {
    Melee(f32),
    /// A ranged swing's eruption: whoever stands in it, walls aside.
    Ground {
        origin: Position,
    },
    Skill {
        skill: &'a onlinerpg_shared::monster_ai::MonsterSkill,
        origin: Position,
        rotation: f32,
        spots: &'a [Position],
    },
    /// A tick of the magma a skill left on its spots.
    Burn {
        skill: &'a onlinerpg_shared::monster_ai::MonsterSkill,
        spots: &'a [Position],
    },
}

impl MonsterReach<'_> {
    /// Ground eruptions, magma and zone or spot skills strike whoever stands
    /// in them.
    fn ignores_walls(&self) -> bool {
        match self {
            Self::Ground { .. } | Self::Burn { .. } => true,
            Self::Skill { skill, .. } => !matches!(skill.area, SkillArea::Fan { .. }),
            Self::Melee(_) => false,
        }
    }
}

/// A monster's blow that reached its target, HP already applied.
struct LandedHit {
    player_id: PlayerId,
    result: combat::AttackResult,
    current_health: u32,
    /// Where the target stood, unless it left mid-blow.
    at: Option<(Position, i8)>,
    /// A skill freed its target from stone to land.
    broke_stone: bool,
}

impl LandedHit {
    /// A target already down is never landed on, so zero means this blow.
    fn died(&self) -> bool {
        self.at.is_some() && self.current_health == 0
    }
}

/// Squared XZ distance between two participants, or `None` when they sit on
/// different floors or a position is non-finite. Attack and trade paths gate on
/// this before applying their own reach: floors are stacked (a dungeon depth
/// runs directly under the overworld), so a same-XZ neighbour one floor away
/// must never read as reachable.
pub(super) fn reachable_dist_sq(a: Position, a_floor: i8, b: Position, b_floor: i8) -> Option<f32> {
    if a_floor != b_floor {
        return None;
    }
    let dist_sq = a.dist_xz_sq(&b);
    dist_sq.is_finite().then_some(dist_sq)
}

/// Attack collision against a wire floor level.
pub(super) fn wall_between(
    cache: &onlinerpg_shared::pathfinding::PassabilityCache,
    from: Position,
    to: Position,
    floor_level: i8,
    ranged: bool,
) -> bool {
    let blocked = if ranged {
        onlinerpg_shared::pathfinding::ranged_attack_line_blocked
    } else {
        onlinerpg_shared::pathfinding::attack_line_blocked
    };
    blocked(
        cache,
        from.x,
        from.z,
        to.x,
        to.z,
        onlinerpg_shared::dungeon::passability_floor_for_level(floor_level),
    )
}

pub(super) fn offset_position_at_angle(origin: Position, angle: f32, distance: f32) -> Position {
    Position {
        x: origin.x + angle.cos() * distance,
        y: origin.y,
        z: origin.z + angle.sin() * distance,
    }
}

/// Everything the attack roll needs once a `PlayerAttack` request has cleared
/// every gate in `validate_player_attack`.
pub(super) struct PlayerAttackContext {
    monster_type: String,
    monster_position: Position,
    monster_floor_level: i8,
    monster_level_override: Option<u8>,
    player_name: String,
    player_level: u32,
    weapon: EquippedWeapon,
    /// The round this shot spends, for weapons that spend one.
    ammo: Option<LoadedAmmo>,
    from_behind: bool,
}

/// A monster a player's blow or prayer lands on.
pub(super) struct StruckMonster<'a> {
    pub(super) monster_id: &'a str,
    pub(super) monster_type: &'a str,
    pub(super) position: Position,
    pub(super) floor_level: i8,
    pub(super) level_override: Option<u8>,
}

/// The wielded main-hand weapon as combat reads it. Resolved once per request,
/// under the one `inventories` read the range gate already needs.
pub(super) struct EquippedWeapon {
    dagger_instance: Option<u64>,
    weapon_type: Option<crate::item_defs::WeaponType>,
    /// Unarmed falls back to D&D 5e improvised 1d2.
    dice: String,
    /// An enchanted weapon (+N) adds its enchant to attack and damage rolls.
    enchant: i32,
    /// Reach in meters, or `None` for melee.
    range: Option<f32>,
    attack_interval_ms: Option<u64>,
    /// Declares `rangedAbility`, so it shoots over fences.
    ranged: bool,
    /// Ability the hit and damage bonus read.
    attack_ability: crate::item_defs::Ability,
    /// What this weapon spends per shot, or `None` when firing is free.
    ammo_kind: Option<String>,
    /// Wearing a blindfold (`ItemEffect::CoversEyes`).
    pub(super) covers_eyes: bool,
    /// Attack-roll change from worn gear (`ItemEffect::Hit`).
    pub(super) hit_mod: i32,
}

/// The round a ranged shot spends: the bag stack it comes out of, and the
/// die it adds. Ammunition carries no enchant — it never sits in a slot, so
/// no scroll can reach it.
struct LoadedAmmo {
    instance_id: u64,
    item_def_id: String,
    dice: String,
}

impl Default for EquippedWeapon {
    fn default() -> Self {
        Self {
            dagger_instance: None,
            weapon_type: None,
            dice: "1d2".to_string(),
            enchant: 0,
            range: None,
            attack_interval_ms: None,
            ranged: false,
            attack_ability: crate::item_defs::Ability::Str,
            ammo_kind: None,
            covers_eyes: false,
            hit_mod: 0,
        }
    }
}

pub(super) struct DaggerAttack {
    monster_id: String,
    character_id: i64,
    weapon_instance: u64,
    origin: Position,
    floor: i8,
    action_version: u64,
    started: tokio::time::Instant,
}

/// Longer than one basic-attack interval, shorter than two.
const FRESH_CORPSE_MS: u64 = 2_000;

pub(super) fn corpse_is_fresh(dead_for_ms: u64) -> bool {
    dead_for_ms <= FRESH_CORPSE_MS
}

struct PlayerAttackTarget {
    state: MonsterState,
    dead_for_ms: Option<u64>,
    monster_type: String,
    position: Position,
    rotation: f32,
    floor_level: i8,
    level_override: Option<u8>,
}

impl super::GameState {
    /// Delay loot and key grants until impact so clients cannot pick up items early.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn spawn_kill_loot_after_impact(
        &self,
        weapon_drop: Option<GroundItem>,
        monster_drops: Vec<String>,
        origin: Position,
        floor_level: i8,
        monster_level: Option<u8>,
        owner: PlayerId,
        key_grant: Option<(PlayerId, String)>,
        impact_delay: Duration,
        drops_horns: bool,
    ) {
        let game_state = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(impact_delay).await;
            if let Some((recipient, key)) = key_grant {
                game_state.grant_dungeon_key(&recipient, &key, true).await;
            }
            if let Some(item) = weapon_drop {
                game_state.spawn_ground_item(item).await;
            }
            game_state
                .spawn_world_drops(
                    origin,
                    floor_level,
                    monster_level,
                    monster_drops,
                    owner,
                    drops_horns,
                    true,
                )
                .await;
        });
    }

    pub(super) async fn player_attack_interval_ms(&self, player_id: &PlayerId) -> u64 {
        let weapon_interval = self
            .inventories
            .read()
            .await
            .get(player_id)
            .and_then(|inv| self.main_hand_def(inv))
            .and_then(|(_, def)| def.weapon_attack_interval_ms());
        self.scaled_attack_interval_ms(player_id, weapon_interval)
            .await
    }

    async fn scaled_attack_interval_ms(
        &self,
        player_id: &PlayerId,
        weapon_interval: Option<u64>,
    ) -> u64 {
        let base = weapon_interval.unwrap_or(*PLAYER_ATTACK_INTERVAL_MS);
        let attack_mult = self.hunger_attack_mult(player_id).await.max(f32::EPSILON);
        (base as f32 / attack_mult).ceil() as u64
    }

    async fn last_player_attack(&self, player_id: &PlayerId) -> u64 {
        self.last_player_attacks
            .read()
            .await
            .get(player_id)
            .copied()
            .unwrap_or(0)
    }

    /// Combat breaks invisibility.
    pub(super) async fn mark_in_combat(&self, player_id: &PlayerId) {
        self.mark_in_combat_facing(player_id, None).await;
    }

    /// A swing also turns its maker to `target`; a mirror shield reads this.
    async fn mark_in_combat_facing(&self, player_id: &PlayerId, target: Option<&Position>) {
        let revealed = {
            let mut players = self.players.write().await;
            players.get_mut(player_id).is_some_and(|player| {
                player.last_combat_at = Self::now_ms();
                if let Some(bearing) = target.and_then(|at| player.position.bearing_xz_to(at)) {
                    player.rotation = bearing;
                }
                self.reveal_locked(player)
            })
        };
        if revealed {
            self.notify_invisibility(player_id, false).await;
        }
    }

    pub(super) async fn player_attack_hold(&self, player_id: &PlayerId) -> u64 {
        self.player_attack_holds
            .read()
            .await
            .get(player_id)
            .copied()
            .unwrap_or(0)
    }

    pub(super) async fn player_attack_ready(&self, player_id: &PlayerId) -> bool {
        let now = Self::now_ms();
        now.saturating_sub(self.last_player_attack(player_id).await)
            >= self.player_attack_interval_ms(player_id).await
            && now >= self.player_attack_hold(player_id).await
    }

    pub(super) async fn player_attack_remaining_ms(&self, player_id: &PlayerId) -> u64 {
        let last = self.last_player_attack(player_id).await;
        let ready_at = (last + self.player_attack_interval_ms(player_id).await)
            .max(self.player_attack_hold(player_id).await);
        let remaining = ready_at.saturating_sub(Self::now_ms());
        let next_change = self
            .hunger
            .read()
            .await
            .get(player_id)
            .and_then(|data| data.next_attack_mult_change(tokio::time::Instant::now()))
            .map(|until| until.as_millis() as u64 + 1);
        remaining.min(next_change.unwrap_or(remaining))
    }

    /// No swing until `ms` from now. Returns that moment, for a release.
    pub(super) async fn hold_player_attack(&self, player_id: &PlayerId, ms: u64) -> u64 {
        let until = Self::now_ms() + ms;
        let mut holds = self.player_attack_holds.write().await;
        let hold = holds.entry(*player_id).or_insert(0);
        *hold = (*hold).max(until);
        until
    }

    /// Lift the hold `until` unless a later one replaced it.
    pub(super) async fn release_player_attack_hold(&self, player_id: &PlayerId, until: u64) {
        let mut holds = self.player_attack_holds.write().await;
        if holds.get(player_id) == Some(&until) {
            holds.remove(player_id);
        }
    }

    /// The swing just landed counts as the player's last basic attack.
    pub(super) async fn restart_player_attack_interval(&self, player_id: &PlayerId) {
        self.last_player_attacks
            .write()
            .await
            .insert(*player_id, Self::now_ms());
    }

    async fn claim_player_attack_window(
        &self,
        player_id: &PlayerId,
        weapon: &EquippedWeapon,
    ) -> PlayerAttackWindow {
        let now = Self::now_ms();
        let checked_interval_ms = self
            .scaled_attack_interval_ms(player_id, weapon.attack_interval_ms)
            .await;
        let held = now < self.player_attack_hold(player_id).await;
        let mut last_attacks = self.last_player_attacks.write().await;
        let last = last_attacks.entry(*player_id).or_insert(0);
        let result = PlayerAttackWindow {
            checked_at_ms: now,
            since_accepted_ms: (*last != 0).then(|| now.saturating_sub(*last)),
            checked_interval_ms,
            accepted: !held && now.saturating_sub(*last) >= checked_interval_ms,
        };
        if result.accepted {
            *last = now;
        }
        result
    }

    pub(super) fn main_hand_def<'a>(
        &'a self,
        inv: &'a PlayerInventory,
    ) -> Option<(&'a ItemInstance, &'a crate::item_defs::ItemDefinition)> {
        let item = inv.equipped.get(&EquipSlot::MainHand)?;
        Some((item, self.item_defs.get(&item.item_def_id)?))
    }

    /// A player's worn gear paired with its defs — the single place that
    /// resolves equipped items to their definitions.
    fn equipped_pairs<'a>(
        &'a self,
        inv: &'a PlayerInventory,
    ) -> impl Iterator<Item = (&'a ItemInstance, &'a crate::item_defs::ItemDefinition)> {
        inv.equipped
            .values()
            .filter_map(|item| Some((item, self.item_defs.get(&item.item_def_id)?)))
    }

    /// The defs behind a player's worn gear, for callers that don't need the
    /// instance (and so its enchant).
    pub(super) fn equipped_defs<'a>(
        &'a self,
        inv: &'a PlayerInventory,
    ) -> impl Iterator<Item = &'a crate::item_defs::ItemDefinition> {
        self.equipped_pairs(inv).map(|(_, def)| def)
    }

    /// Equipped `guard` plus worn-armor enchant levels. A weapon's enchant
    /// stays on attack and damage rolls and never protects.
    pub(super) fn equipped_guard(&self, inv: &PlayerInventory) -> i32 {
        self.equipped_pairs(inv)
            .map(|(item, def)| {
                def.guard.unwrap_or(0) + if def.is_armor() { item.enchant } else { 0 }
            })
            .sum()
    }

    /// Server-computed stats, shared by gameplay and the character panel.
    pub async fn effective_stats(&self, player_id: &PlayerId) -> EffectiveStats {
        let (mut stats, level) = {
            let chars = self.player_characters.read().await;
            chars
                .get(player_id)
                .map(|(xp, a)| {
                    let stats = EffectiveStats {
                        str: i32::from(a.r#str),
                        guard: i32::from(a.guard),
                        cha: i32::from(a.cha),
                        int: i32::from(a.int),
                        max_hp_bonus: 0,
                        critical_chance_percent: combat::BASE_CRITICAL_CHANCE_PERCENT,
                    };
                    (stats, xp::level_from_xp(*xp))
                })
                .unwrap_or((
                    EffectiveStats {
                        str: 10,
                        guard: 10,
                        cha: 10,
                        int: 10,
                        max_hp_bonus: 0,
                        critical_chance_percent: combat::BASE_CRITICAL_CHANCE_PERCENT,
                    },
                    1,
                ))
        };
        stats.guard += self.hunger_guard_bonus(player_id).await;
        if let Some(inv) = self.inventories.read().await.get(player_id) {
            stats.guard += self.equipped_guard(inv);
            stats.critical_chance_percent = self.equipped_critical_chance_percent(inv);
            // Same formula as `Player::set_base_max_health`; read from here so
            // a login reports it before the player joins the roster.
            stats.max_hp_bonus = self.equipped_max_health_per_level(inv) * level;
            for effect in self.equipped_defs(inv).flat_map(|d| d.effects()) {
                match effect {
                    ItemEffect::Cha(amount) => stats.cha += amount,
                    ItemEffect::Int(amount) => stats.int += amount,
                    ItemEffect::Light
                    | ItemEffect::Invisibility
                    | ItemEffect::Sustenance
                    | ItemEffect::TeleportControl
                    | ItemEffect::GazeReflect
                    | ItemEffect::CoversEyes
                    | ItemEffect::Hit(_)
                    | ItemEffect::Telepathy
                    | ItemEffect::SoupRecovery(_)
                    | ItemEffect::CriticalChance(_)
                    | ItemEffect::CarryCapacity(_)
                    | ItemEffect::MaxHpPerLevel(_) => {}
                }
            }
        }
        stats.guard = self.abilities.read().await.guard(player_id, stats.guard);
        stats
    }

    pub fn wears_invisibility(&self, inv: &PlayerInventory) -> bool {
        self.equipped_defs(inv).any(|d| d.has_invisibility())
    }

    pub fn wears_stethoscope(inv: &PlayerInventory) -> bool {
        onlinerpg_shared::inventory::wears_stethoscope(&inv.equipped)
    }

    pub fn equipped_max_health_per_level(&self, inv: &PlayerInventory) -> u32 {
        self.equipped_defs(inv).map(|d| d.max_hp_per_level()).sum()
    }

    pub(super) fn equipped_critical_chance_percent(&self, inv: &PlayerInventory) -> u8 {
        let mut seen = std::collections::HashSet::new();
        self.equipped_defs(inv)
            .filter(|def| {
                def.effects().iter().any(
                    |effect| matches!(effect, ItemEffect::CriticalChance(amount) if *amount > 0),
                )
            })
            .filter(|def| seen.insert(&def.id))
            .flat_map(|def| def.effects())
            .filter_map(|effect| match effect {
                ItemEffect::CriticalChance(amount) => Some(*amount),
                _ => None,
            })
            .fold(combat::BASE_CRITICAL_CHANCE_PERCENT, u8::saturating_add)
            .min(100)
    }

    /// The to-hit the place lends a monster standing there: the shared depth
    /// and distance rule, or what a dungeon makes of it.
    pub(super) fn place_attack_bonus(&self, position: &Position, floor_level: i8) -> i32 {
        let shared = combat::place_attack_bonus(floor_level, self.town_distance(position));
        (floor_level < 0)
            .then(|| self.dungeon_defs.entrance_at(position.x, position.z))
            .flatten()
            .map_or(shared, |entrance| {
                entrance.place_attack_bonus(floor_level.unsigned_abs(), shared)
            })
    }

    pub async fn effective_guard(&self, player_id: &PlayerId) -> i32 {
        self.effective_stats(player_id).await.guard
    }

    pub(super) async fn effective_cha(&self, player_id: &PlayerId) -> i32 {
        self.effective_stats(player_id).await.cha
    }

    pub(super) async fn equipped_weapon(&self, player_id: &PlayerId) -> EquippedWeapon {
        let mut weapon = self.wielded_weapon(player_id).await;
        if let Some(inv) = self.inventories.read().await.get(player_id) {
            for effect in self.equipped_defs(inv).flat_map(|d| d.effects()) {
                match effect {
                    ItemEffect::CoversEyes => weapon.covers_eyes = true,
                    ItemEffect::Hit(amount) => weapon.hit_mod += amount,
                    _ => {}
                }
            }
        }
        weapon
    }

    async fn wielded_weapon(&self, player_id: &PlayerId) -> EquippedWeapon {
        let weapon = {
            let inventories = self.inventories.read().await;
            inventories
                .get(player_id)
                .and_then(|inv| self.main_hand_def(inv))
                .and_then(|(item, def)| {
                    def.damage_dice().map(|dice| EquippedWeapon {
                        dagger_instance: (def.weapon_type
                            == Some(crate::item_defs::WeaponType::Dagger))
                        .then_some(item.instance_id),
                        weapon_type: def.weapon_type,
                        dice: dice.to_string(),
                        enchant: item.enchant,
                        range: def.weapon_range(),
                        attack_interval_ms: def.weapon_attack_interval_ms(),
                        ranged: def.ranged_ability().is_some(),
                        attack_ability: def.attack_ability(),
                        ammo_kind: def.ammo_kind.clone(),
                        ..EquippedWeapon::default()
                    })
                })
        };
        if let Some(weapon) = weapon {
            return weapon;
        }
        let mut unarmed = EquippedWeapon::default();
        if let Some(dice) = self
            .official_npc_def(player_id)
            .await
            .and_then(|def| def.unarmed_damage_roll.as_ref())
        {
            unarmed.dice.clone_from(dice);
        }
        unarmed
    }

    /// Use the chosen stack, or select and remember the strongest matching ammo.
    async fn loaded_ammo(&self, player_id: &PlayerId, kind: &str) -> Option<LoadedAmmo> {
        let mut inventories = self.inventories.write().await;
        let inv = inventories.get_mut(player_id)?;

        let of_kind = |item: &ItemInstance| {
            self.item_defs
                .get(&item.item_def_id)
                .filter(|def| def.is_ammo() && def.ammo_kind.as_deref() == Some(kind))
        };
        let round = |item: &ItemInstance| {
            of_kind(item).map(|def| LoadedAmmo {
                instance_id: item.instance_id,
                item_def_id: item.item_def_id.clone(),
                dice: def.dice.clone().unwrap_or_default(),
            })
        };

        if let Some(chosen) = inv.active_ammo_stack().and_then(round) {
            return Some(chosen);
        }

        let best = self.best_ammo_in_bag(inv, kind).and_then(round)?;
        inv.active_ammo = Some(best.item_def_id.clone());
        Some(best)
    }

    /// Runs every gate on a `PlayerAttack` request. `Err` is the coarse reason
    /// acked back to the attacker plus the gate detail the single call site
    /// logs, so a new gate can never silently drop a request. Side effect: an
    /// out-of-range swing within provoke range still aggros the monster onto
    /// the attacker.
    pub(super) async fn validate_player_attack(
        &self,
        player_id: &PlayerId,
        monster_id: &str,
    ) -> Result<PlayerAttackContext, (AttackRejectReason, String)> {
        let now = Self::now_ms();
        let monster = {
            let monsters = self.monsters.read().await;
            monsters.get(monster_id).map(|monster| PlayerAttackTarget {
                state: monster.state,
                dead_for_ms: monsters.dead_for_ms(monster_id, now),
                monster_type: monster.monster_type.clone(),
                position: monster.position,
                rotation: monster.rotation,
                floor_level: monster.floor_level,
                level_override: monster.level_override,
            })
        };
        let Some(monster) = monster else {
            return Err((
                AttackRejectReason::InvalidTarget,
                "absent from registry".into(),
            ));
        };
        if monster.state == MonsterState::Dead {
            let age = monster
                .dead_for_ms
                .map(|ms| format!(", dead {:.1}s", ms as f32 / 1000.0))
                .unwrap_or_default();
            return Err((
                AttackRejectReason::InvalidTarget,
                format!(
                    "corpse ({}, floor {}{age})",
                    monster.monster_type, monster.floor_level
                ),
            ));
        }
        let player_snapshot = {
            let players = self.players.read().await;
            players
                .get(player_id)
                .filter(|p| p.is_ready(now))
                .map(|p| (p.name.clone(), p.level, p.floor_level, p.position, p.health))
        };
        let Some((player_name, player_level, player_floor, player_position, player_health)) =
            player_snapshot
        else {
            return Err((
                AttackRejectReason::NotInGame,
                "not in game or still loading".into(),
            ));
        };

        // A dead attacker deals no damage. The monster-attack path already
        // gates on the target's HP; mirror it here so a 0-HP player can't
        // keep swinging while awaiting respawn.
        if player_health == 0 {
            return Err((AttackRejectReason::AttackerDead, "attacker hp 0".into()));
        }
        // Delivery filtering keeps a player from ever learning about
        // monsters on another floor, but gate here too so a stale monster
        // id can't drive a cross-floor hit (the original bug: a surface
        // guard striking a monster on the dungeon floor beneath it).
        // A weapon's `range` (items.csv) is its reach, shorter or longer than
        // melee; clients swing from inside it, so the slack only covers lag.
        let weapon = self.equipped_weapon(player_id).await;
        let mut attack_range = weapon.range.unwrap_or(PLAYER_MELEE_REACH_METERS);
        // Eyes covered and no telepathy to see by: arm's reach only.
        if weapon.covers_eyes
            && !self
                .has_skill(player_id, onlinerpg_shared::skills::SkillId::Telepathy)
                .await
        {
            attack_range = attack_range.min(PLAYER_MELEE_REACH_METERS);
        }
        let attack_range = attack_range + REACH_SLACK_METERS;
        let def = self.monster_defs.get(&monster.monster_type);
        let body = def.and_then(|d| d.body);
        let radius = def.map_or(0.0, |d| d.body_radius);
        let surface = |at: Position| {
            let point = reach_point(body, at, monster.rotation, &player_position);
            onlinerpg_shared::monster_body::radial_point(point, radius, &player_position)
        };
        let reach = |target: Position| {
            reachable_dist_sq(player_position, player_floor, target, monster.floor_level)
        };
        let unreachable_detail = |label: &str, target: Position| {
            format!(
                "{} alive but unreachable ({label}): player floor {player_floor} at ({:.1},{:.1}), monster floor {} at ({:.1},{:.1})",
                monster.monster_type, player_position.x, player_position.z, monster.floor_level, target.x, target.z
            )
        };
        let Some(mut distance_sq) = reach(surface(monster.position)) else {
            return Err((
                AttackRejectReason::InvalidTarget,
                unreachable_detail("registry", monster.position),
            ));
        };
        // The registry trails a running monster by up to a sync interval, so
        // a swing it refuses is re-judged where the brain has the monster.
        let mut gate_position = surface(monster.position);
        if distance_sq > attack_range.powi(2) {
            if let Some(now) = self.brain_position_now(monster_id).await {
                let now = surface(now);
                let Some(d) = reach(now) else {
                    return Err((
                        AttackRejectReason::InvalidTarget,
                        unreachable_detail("brain", now),
                    ));
                };
                gate_position = now;
                distance_sq = d;
            }
        }
        let walled_off = || {
            wall_between(
                &self.passability_read(),
                player_position,
                gate_position,
                player_floor,
                weapon.ranged,
            )
        };
        if distance_sq > attack_range.powi(2) {
            // A swing at a monster behind a shut door must not reach it as
            // aggro either.
            if distance_sq <= PLAYER_ATTACK_PROVOKE_RANGE_METERS.powi(2) && !walled_off() {
                self.brain_hit(monster_id, player_id, false, 0).await;
            }
            return Err((
                AttackRejectReason::OutOfRange,
                format!("dist {:.1}m > {:.1}m", distance_sq.sqrt(), attack_range),
            ));
        }
        if walled_off() {
            return Err((AttackRejectReason::OutOfRange, "walled off".into()));
        }

        // Report target restrictions before checking ammunition.
        let ammo = if let Some(kind) = weapon.ammo_kind.as_deref() {
            let round = self.loaded_ammo(player_id, kind).await.ok_or_else(|| {
                (
                    AttackRejectReason::OutOfAmmo,
                    format!("no {kind} in the bag"),
                )
            })?;
            if self
                .reject_if_trade_reserved(player_id, round.instance_id, "use")
                .await
            {
                return Err((
                    AttackRejectReason::OutOfAmmo,
                    "ammunition is reserved for trade".into(),
                ));
            }
            Some(round)
        } else {
            None
        };

        let from_behind = monster
            .position
            .bearing_xz_to(&player_position)
            .is_some_and(|bearing| combat::is_behind(monster.rotation, bearing));
        Ok(PlayerAttackContext {
            monster_type: monster.monster_type,
            monster_position: monster.position,
            monster_floor_level: monster.floor_level,
            monster_level_override: monster.level_override,
            player_name,
            player_level,
            weapon,
            ammo,
            from_behind,
        })
    }

    /// One more swing can already be in flight when the target dies.
    pub(super) async fn is_fresh_corpse(&self, monster_id: &str) -> bool {
        self.monsters
            .read()
            .await
            .dead_for_ms(monster_id, Self::now_ms())
            .is_some_and(corpse_is_fresh)
    }

    #[cfg(test)]
    pub async fn broadcast_player_attack(&self, player_id: &PlayerId, monster_id: String) {
        self.player_attack(player_id, monster_id, None).await;
    }

    /// `auth` persists boss-kill titles; tests pass None and keep them in
    /// memory. False when the attack is invalid, not merely on cooldown.
    pub async fn player_attack(
        &self,
        player_id: &PlayerId,
        monster_id: String,
        auth: Option<&crate::auth::AuthService>,
    ) -> bool {
        self.stop_bed_rest(player_id).await;
        let audit = self.combat_audit.player_attack(*player_id, &monster_id);
        let context = match self.validate_player_attack(player_id, &monster_id).await {
            Ok(ctx) => ctx,
            Err((reason, detail)) => {
                let message = format!(
                    "Rejected player attack: {player_id} -> {monster_id} ({reason:?}: {detail})"
                );
                if matches!(reason, AttackRejectReason::InvalidTarget)
                    && self.is_fresh_corpse(&monster_id).await
                {
                    info!("{message}");
                } else {
                    warn!("{message}");
                }
                if let Some(audit) = audit {
                    audit.finish(reason.to_string(), Some(detail), None);
                }
                let resync = if matches!(reason, AttackRejectReason::OutOfRange) {
                    self.monsters
                        .read()
                        .await
                        .get(&monster_id)
                        .filter(|m| m.state.is_stationary())
                        .map(super::monster_ai::stationary_monster_moved)
                } else {
                    None
                };
                self.send_direct_message(
                    player_id,
                    ServerMessage::PlayerAttackRejected { monster_id, reason },
                )
                .await;
                if let Some(msg) = resync {
                    self.send_direct_message(player_id, msg).await;
                }
                return false;
            }
        };
        let timing = self
            .claim_player_attack_window(player_id, &context.weapon)
            .await;
        let accepted = timing.accepted;
        if let Some(audit) = audit {
            audit.finish(
                if accepted { "accepted" } else { "cooldown" }.into(),
                None,
                Some(timing),
            );
        }
        if !accepted {
            return true;
        }
        self.resolve_player_attack(player_id, monster_id, context, auth, None, false)
            .await;
        true
    }

    pub(super) async fn dagger_skill_cooldown_ms(&self, character_id: i64) -> u64 {
        let cooldowns = self.last_dagger_skills.read().await;
        dagger_cooldown_remaining(cooldowns.get(&character_id), Self::now_ms())
    }

    async fn reject_dagger_skill(
        &self,
        player_id: &PlayerId,
        monster_id: String,
        reason: &str,
        cooldown_ms: u64,
    ) {
        self.send_direct_message(
            player_id,
            ServerMessage::DaggerDoubleSlashRejected {
                monster_id,
                reason: reason.to_string(),
                cooldown_ms,
            },
        )
        .await;
    }

    pub async fn dagger_double_slash(
        &self,
        player_id: &PlayerId,
        monster_id: String,
        auth: Option<&crate::auth::AuthService>,
    ) {
        if let Some(attack) = self
            .prepare_dagger_double_slash(player_id, monster_id)
            .await
        {
            self.resolve_dagger_double_slash(player_id, attack, auth)
                .await;
        }
    }

    pub(super) async fn prepare_dagger_double_slash(
        &self,
        player_id: &PlayerId,
        monster_id: String,
    ) -> Option<DaggerAttack> {
        self.stop_bed_rest(player_id).await;
        let character_id = self.character_id_of(player_id).await;
        let Some(character_id) = character_id else {
            self.reject_dagger_skill(player_id, monster_id, "not_in_game", 0)
                .await;
            return None;
        };
        if !self
            .players
            .read()
            .await
            .get(player_id)
            .is_some_and(|player| player.class == CharacterClass::Rogue)
        {
            self.reject_dagger_skill(player_id, monster_id, "rogue_required", 0)
                .await;
            return None;
        }
        let context = match self.validate_player_attack(player_id, &monster_id).await {
            Ok(context) => context,
            Err((reason, _)) => {
                self.reject_dagger_skill(player_id, monster_id, &reason.to_string(), 0)
                    .await;
                return None;
            }
        };
        let Some(weapon_instance) = context.weapon.dagger_instance else {
            self.reject_dagger_skill(player_id, monster_id, "dagger_required", 0)
                .await;
            return None;
        };
        let origin = self
            .players
            .read()
            .await
            .get(player_id)
            .filter(|p| !p.is_mounted() && p.object_type.is_none())
            .map(|p| (p.position, p.floor_level));
        let Some((origin, floor)) = origin else {
            self.reject_dagger_skill(player_id, monster_id, "busy", 0)
                .await;
            return None;
        };
        let action_version = self.action_version(player_id).await;
        let mut cooldowns = self.last_dagger_skills.write().await;
        let now = Self::now_ms();
        let cooldown_ms = anim_delay_ms("dagger_skill_cooldown");
        let remaining = dagger_cooldown_remaining(cooldowns.get(&character_id), now);
        if remaining > 0 {
            drop(cooldowns);
            self.reject_dagger_skill(player_id, monster_id, "cooldown", remaining)
                .await;
            return None;
        }
        if !self
            .claim_player_attack_window(player_id, &context.weapon)
            .await
            .accepted
        {
            drop(cooldowns);
            self.reject_dagger_skill(player_id, monster_id, "attack_cooldown", 0)
                .await;
            return None;
        }
        cooldowns.insert(character_id, now);
        drop(cooldowns);
        self.log_ability_use(player_id, AbilityId::DaggerDoubleSlash, 1)
            .await;
        self.cancel_concentration_if_active(player_id).await;
        self.reveal(player_id).await;
        self.publish_nearby(
            &origin,
            floor,
            ServerMessage::DaggerDoubleSlashStarted {
                player_id: *player_id,
                monster_id: monster_id.clone(),
                cooldown_ms,
            },
            None,
        )
        .await;

        Some(DaggerAttack {
            monster_id,
            character_id,
            weapon_instance,
            origin,
            floor,
            action_version,
            started: tokio::time::Instant::now(),
        })
    }

    pub(super) async fn resolve_dagger_double_slash(
        &self,
        player_id: &PlayerId,
        attack: DaggerAttack,
        auth: Option<&crate::auth::AuthService>,
    ) {
        let DaggerAttack {
            monster_id,
            character_id,
            weapon_instance,
            origin,
            floor,
            action_version,
            started,
        } = attack;
        let mut interrupted = false;
        for (index, impact) in ["dagger_skill_first_hit", "dagger_skill_second_hit"]
            .into_iter()
            .enumerate()
        {
            let strike = index as u8 + 1;
            tokio::time::sleep_until(started + Duration::from_millis(anim_delay_ms(impact))).await;
            if self.character_id_of(player_id).await != Some(character_id) {
                break;
            }
            let ready = self.players.read().await.get(player_id).is_some_and(|p| {
                p.health > 0 && !p.is_mounted() && p.object_type.is_none() && p.floor_level == floor
            });
            let action_changed = self.action_version(player_id).await != action_version;
            interrupted |= !ready || action_changed;
            let target_dead = self
                .monsters
                .read()
                .await
                .get(&monster_id)
                .is_some_and(|m| m.state == MonsterState::Dead);
            let skip = if interrupted {
                Some("interrupted")
            } else if self.equipped_weapon(player_id).await.dagger_instance != Some(weapon_instance)
            {
                interrupted = true;
                Some("weapon_changed")
            } else if target_dead {
                Some("target_defeated")
            } else {
                match self.validate_player_attack(player_id, &monster_id).await {
                    Ok(context) if context.weapon.dagger_instance == Some(weapon_instance) => {
                        self.resolve_player_attack(
                            player_id,
                            monster_id.clone(),
                            context,
                            auth,
                            Some(strike),
                            false,
                        )
                        .await;
                        None
                    }
                    Err((AttackRejectReason::OutOfRange, _)) => Some("out_of_range"),
                    _ => Some("invalid_target"),
                }
            };
            if let Some(reason) = skip {
                self.publish_nearby(
                    &origin,
                    floor,
                    ServerMessage::DaggerDoubleSlashSkipped {
                        player_id: *player_id,
                        monster_id: monster_id.clone(),
                        strike,
                        reason: reason.into(),
                    },
                    None,
                )
                .await;
            }
        }
    }

    pub(super) async fn resolve_player_attack(
        &self,
        player_id: &PlayerId,
        monster_id: String,
        context: PlayerAttackContext,
        auth: Option<&crate::auth::AuthService>,
        dagger_strike: Option<u8>,
        charge: bool,
    ) -> bool {
        let PlayerAttackContext {
            monster_type,
            monster_position,
            monster_floor_level,
            monster_level_override,
            player_name,
            player_level,
            weapon,
            ammo,
            from_behind,
        } = context;
        // Spent once the swing is committed, so a shot refused by any gate
        // above — or one thrown inside the cooldown — costs nothing.
        if let Some(round) = &ammo {
            self.consume_one_and_sync(player_id, round.instance_id)
                .await;
        }
        // A landed attack (not a rejected one) breaks concentration.
        self.cancel_concentration_if_active(player_id).await;
        self.clear_player_pose(player_id, "attack").await;
        debug!("Player {} attacking monster {}", player_name, monster_id);

        let ability_mod = {
            let chars = self.player_characters.read().await;
            chars
                .get(player_id)
                .map(|(_, attrs)| combat::ability_modifier(weapon.attack_ability.score(attrs)))
                .unwrap_or(0)
        };

        let (hit_mod, damage_mod) = self.hunger_combat_mods(player_id).await;
        let weapon_bonus = if weapon.weapon_type.is_some() {
            damage_mod
        } else {
            0
        };
        let (guaranteed, raging) = {
            let abilities = self.abilities.read().await;
            (
                abilities.marks_target(player_id, &monster_id),
                abilities.raging(player_id),
            )
        };
        let rage_bonus = if raging {
            onlinerpg_shared::ability::rage_damage_bonus(player_level)
        } else {
            0
        };

        let critical_chance_percent = if from_behind && !self.brain_in_combat(&monster_id).await {
            combat::BACK_ATTACK_CRITICAL_CHANCE_PERCENT
        } else {
            self.inventories
                .read()
                .await
                .get(player_id)
                .map(|inv| self.equipped_critical_chance_percent(inv))
                .unwrap_or(combat::BASE_CRITICAL_CHANCE_PERCENT)
        };
        let (result, stare) = {
            let def = self.monster_defs.get(&monster_type);
            let target_guard = def.map(|d| i32::from(d.guard)).unwrap_or(10);
            let attack_bonus = combat::level_attack_bonus(player_level)
                + ability_mod
                + weapon.enchant
                + weapon.hit_mod
                + hit_mod;
            let mut result = combat::roll_attack_with_accuracy(
                attack_bonus,
                target_guard,
                &weapon.dice,
                ammo.as_ref().map(|round| round.dice.as_str()),
                ability_mod + weapon.enchant + rage_bonus + weapon_bonus,
                guaranteed,
            );
            if result.hit {
                result.apply_critical(critical_chance_percent, &mut rand::thread_rng());
                result.apply_weakness(def.is_some_and(|d| d.is_weak_to(weapon.weapon_type)));
            }
            let stare = def
                .and_then(|d| d.stare_debuff.as_deref())
                .filter(|_| !weapon.ranged)
                .map(str::to_string);
            (result, stare)
        };

        debug!(
            "Dice roll: {}, Hit: {}, Damage: {}",
            result.roll, result.hit, result.damage
        );

        self.mark_in_combat_facing(player_id, Some(&monster_position))
            .await;

        // Send attack result
        self.publish_nearby(
            &monster_position,
            monster_floor_level,
            ServerMessage::PlayerAttacked {
                player_id: *player_id,
                monster_id: monster_id.clone(),
                hit: result.hit,
                roll: result.roll,
                damage: result.damage,
                critical: result.critical,
                ammo_item_def_id: ammo.map(|round| round.item_def_id),
                dagger_strike,
                charge,
                effective: result.effective,
            },
            None,
        )
        .await;

        if !result.hit {
            self.brain_hit(&monster_id, player_id, false, 0).await;
            return false;
        }
        let impact_delay = if dagger_strike.is_some() || charge {
            Duration::ZERO
        } else if weapon.ranged {
            *PLAYER_RANGED_IMPACT_DELAY
        } else {
            *PLAYER_ATTACK_IMPACT_DELAY
        };
        if let Some(debuff) = stare.filter(|_| !weapon.covers_eyes) {
            let game_state = self.clone();
            let player_id = *player_id;
            let monster_id = monster_id.clone();
            tokio::spawn(async move {
                tokio::time::sleep(impact_delay).await;
                game_state
                    .publish_nearby(
                        &monster_position,
                        monster_floor_level,
                        ServerMessage::MonsterStared {
                            monster_id,
                            player_id,
                        },
                        None,
                    )
                    .await;
                tokio::time::sleep(STARE_BLINK).await;
                let alive = game_state
                    .players
                    .read()
                    .await
                    .get(&player_id)
                    .is_some_and(|p| p.health > 0);
                if alive && game_state.inflict_debuff(&player_id, &debuff, None).await {
                    game_state.stop_player_attack(&player_id).await;
                }
            });
        }
        self.damage_monster(
            player_id,
            &player_name,
            StruckMonster {
                monster_id: &monster_id,
                monster_type: &monster_type,
                position: monster_position,
                floor_level: monster_floor_level,
                level_override: monster_level_override,
            },
            result.damage,
            impact_delay,
            auth,
        )
        .await
    }

    /// A blow without a swing (a prayer, a rolling cart): reveals the striker,
    /// puts them in combat and lands `damage`, its loot `loot_delay` later.
    pub(super) async fn strike_monster(
        &self,
        player_id: &PlayerId,
        player_name: &str,
        target: StruckMonster<'_>,
        damage: u32,
        loot_delay: Duration,
        auth: Option<&crate::auth::AuthService>,
    ) -> bool {
        self.reveal(player_id).await;
        self.mark_in_combat(player_id).await;
        self.damage_monster(player_id, player_name, target, damage, loot_delay, auth)
            .await
    }

    /// Take `damage` off a monster for `player_id`; a kill runs its death,
    /// loot and XP. False when it was already dead.
    pub(super) async fn damage_monster(
        &self,
        player_id: &PlayerId,
        player_name: &str,
        target: StruckMonster<'_>,
        damage: u32,
        loot_delay: Duration,
        auth: Option<&crate::auth::AuthService>,
    ) -> bool {
        let StruckMonster {
            monster_id,
            monster_type,
            position: monster_position,
            floor_level: monster_floor_level,
            level_override: monster_level_override,
        } = target;
        // Damage and the kill claim share one guard, so a second attacker
        // landing at the same instant sees Dead and stops.
        let mut dealt = 0;
        let mut health_update = None;
        let mut lifecycle = MonsterLifecycle::default();
        let linked;
        let mut damage_by = Vec::new();
        let is_dead = {
            let mut monsters = self.monsters.write().await;
            let mut died = false;

            if let Some(monster) = monsters.get_mut(monster_id) {
                if monster.state == MonsterState::Dead {
                    return false;
                }

                dealt = damage.min(monster.health);
                lifecycle = monster.lifecycle;
                monster.health = monster.health.saturating_sub(damage);
                if dealt > 0 && monster.health > 0 {
                    health_update = Some(ServerMessage::MonsterHealthUpdate {
                        monster_id: monster_id.to_string(),
                        health: monster.health,
                        max_health: monster.max_health,
                    });
                }
                self.interest_lock().refresh_monster(monster);
                debug!(
                    "Monster {} HP: {}/{}",
                    monster_id, monster.health, monster.max_health
                );

                died = monster.health == 0;
            }
            linked = dealt > 0 && monsters.wildlife_group(lifecycle).is_some();
            if dealt > 0 {
                monsters.record_damage(monster_id, *player_id, dealt);
            }
            if died {
                damage_by = monsters.take_damage(monster_id);
                self.combat_audit.kill(player_id, monster_id, monster_type);
                // Through the registry so the kill frees its spawn slot now,
                // not when the corpse is swept 60s later.
                monsters.mark_dead(monster_id);
            }
            died
        };
        if lifecycle == MonsterLifecycle::EstateDefense {
            self.record_estate_defense_hit(monster_id, player_id, dealt)
                .await;
        }
        if monster_floor_level < 0 {
            self.record_boss_damage(monster_id, player_id, dealt).await;
        } else if lifecycle == MonsterLifecycle::FieldRaid && is_dead {
            // Off the kill path, like a dungeon boss's titles.
            let game_state = self.clone();
            let player_id = *player_id;
            let auth = auth.cloned();
            tokio::spawn(async move {
                game_state
                    .settle_field_raid_kill(&player_id, dealt, auth.as_ref())
                    .await;
            });
        } else if lifecycle == MonsterLifecycle::FieldRaid {
            self.record_field_raid_hit(player_id, dealt).await;
        }
        if !is_dead {
            if let Some(update) = health_update {
                self.publish_nearby(&monster_position, monster_floor_level, update, None)
                    .await;
            }
            self.brain_hit(monster_id, player_id, true, damage).await;
        }
        if linked {
            self.alert_wildlife(monster_id, *player_id).await;
        }
        if is_dead {
            // A moving target can be ahead of its last registry position.
            let corpse_position = self
                .brain_position_now(monster_id)
                .await
                .unwrap_or(monster_position);
            self.release_body(monster_id, monster_type);
            self.brain_death(monster_id).await;
            let def = self.monster_defs.get(monster_type);
            let dungeon = crate::dungeon_defs::dungeon_at(&monster_position, monster_floor_level);
            let no_loot = dungeon.is_some_and(|d| d.no_loot);
            // Depth-scaled dungeon monsters count as their effective level.
            let effective_level = monster_level_override.or(def.map(|d| d.level));
            let drops_loot = !no_loot && !matches!(lifecycle, MonsterLifecycle::Wildlife { .. });
            let dropped_weapon_item_def_id = def
                .filter(|_| drops_loot)
                .filter(|def| {
                    def.weapon_drop_chance >= 1.0
                        || rand::thread_rng().gen::<f32>() < def.weapon_drop_chance
                })
                .and_then(|def| def.weapon.as_deref())
                .and_then(|weapon| self.item_defs.item_def_id_for_weapon_ref(weapon));

            let loot_owner = self.resolve_loot_owner(&damage_by, *player_id);
            let owner_name = if loot_owner == *player_id {
                player_name.to_string()
            } else {
                self.player_name_of(&loot_owner).await
            };
            // The loot owner, not the final blow: audits read this as the kill's.
            info!(
                "Player {} killed {} (lvl {}) at ({:.1},{:.1}) {}; weapon drop: {}",
                owner_name,
                monster_type,
                effective_level.unwrap_or(0),
                corpse_position.x,
                corpse_position.z,
                crate::dungeon_defs::place_label(&corpse_position, monster_floor_level),
                dropped_weapon_item_def_id.as_deref().unwrap_or("none")
            );
            self.record_monster_kill(monster_type, effective_level.unwrap_or(0));
            self.publish_nearby(
                &monster_position,
                monster_floor_level,
                ServerMessage::MonsterDead {
                    monster_id: monster_id.to_owned(),
                    dropped_weapon_item_def_id: dropped_weapon_item_def_id.clone(),
                },
                None,
            )
            .await;

            if drops_loot {
                let weapon_drop = if let Some(item_def_id) = dropped_weapon_item_def_id {
                    let instance_id = self.next_instance_id().await;
                    // Keep scattered weapons on walkable floor.
                    let drop_position = self
                        .loot_drop_position(
                            corpse_position,
                            monster_floor_level,
                            dropped_weapon_position(corpse_position),
                        )
                        .await;
                    Some(GroundItem {
                        instance_id,
                        item_def_id,
                        position: drop_position,
                        floor_level: monster_floor_level,
                        quantity: 1,
                        enchant: 0,
                        dropped_by: None,
                        claimed_by: Some(loot_owner),
                        cape_color: None,
                        cape_texture: None,
                    })
                } else {
                    None
                };
                let monster_drops = def.map_or_else(Vec::new, |def| {
                    crate::world_drop_defs::roll_independent(
                        def.drop_entries().iter().map(|(id, c)| (id.as_str(), *c)),
                        &mut rand::thread_rng(),
                    )
                });
                let key_grant = self
                    .on_dungeon_monster_dead(monster_id, &loot_owner, monster_position, auth)
                    .await;
                self.spawn_kill_loot_after_impact(
                    weapon_drop,
                    monster_drops,
                    corpse_position,
                    monster_floor_level,
                    effective_level,
                    loot_owner,
                    key_grant,
                    loot_delay,
                    lifecycle != MonsterLifecycle::EstateDefense,
                );
            } else if no_loot {
                // Still frees the slot for its respawn.
                self.on_dungeon_monster_dead(monster_id, &loot_owner, monster_position, auth)
                    .await;
            }

            if let Some(dungeon) = dungeon {
                self.count_dungeon_kill(&loot_owner, dungeon, auth).await;
            }

            self.drain_hunger_for_kill(player_id).await;
            if let (Some(def), Some(effective_level)) = (def, effective_level) {
                let base_xp = xp::scaled_xp(
                    xp::monster_xp(effective_level, def.guard),
                    dungeon.map_or(100, |d| d.xp_percent),
                );
                let grants = self
                    .kill_xp_grants(base_xp, &damage_by, monster_position, monster_floor_level)
                    .await;
                self.grant_monster_kill_xp(&grants, monster_id).await;
            }

            // A corpse lies for a minute, or until its slot refills if sooner.
            let corpse_secs = dungeon.and_then(|d| d.respawn_secs).map_or(60, u64::from);
            let game_state = self.clone();
            let id_to_remove = monster_id.to_owned();
            tokio::spawn(async move {
                tokio::time::sleep(tokio::time::Duration::from_secs(corpse_secs)).await;
                let still_dead = game_state
                    .monsters
                    .read()
                    .await
                    .get(&id_to_remove)
                    .is_some_and(|monster| monster.state == MonsterState::Dead);
                if still_dead {
                    debug!("Monster {} removed after its corpse time", id_to_remove);
                    game_state.despawn_monsters(vec![id_to_remove]).await;
                }
            });
        }
        true
    }

    /// Credit every recipient of a monster kill: cumulative XP, any level-ups
    /// (HP rolls plus the full heal), dirty marks, and the direct XpGained
    /// notice. Batched over all recipients so one kill takes each lock once.
    async fn grant_monster_kill_xp(&self, recipients: &[(PlayerId, u32)], monster_id: &str) {
        // Read-modify-write under one lock: a member can receive two kills'
        // shares concurrently, and a split read/write would lose one.
        let recipients = self.boost_kill_xp(recipients).await;
        let mut grants = Vec::with_capacity(recipients.len());
        {
            let mut map = self.player_characters.write().await;
            for &(player_id, xp_amount) in &recipients {
                if let Some(entry) = map.get_mut(&player_id) {
                    let old_xp = entry.0;
                    entry.0 += u64::from(xp_amount);
                    grants.push(XpGrant {
                        player_id,
                        amount: u64::from(xp_amount),
                        old_xp,
                        new_xp: entry.0,
                        attributes: entry.1.clone(),
                    });
                }
            }
        }
        self.settle_xp_grants(
            &grants,
            XpSource::Kill {
                monster_id: monster_id.to_string(),
            },
        )
        .await;
    }

    /// Everything after XP was added under `player_characters`: level-ups
    /// (HP rolls plus the full heal), dirty marks and the XpGained notice.
    pub(super) async fn settle_xp_grants(&self, grants: &[XpGrant], source: XpSource) {
        if grants.is_empty() {
            return;
        }

        let recovery = matches!(source, XpSource::InnRecovery);
        // Release `player_characters` before taking `players` to match regen lock order.
        let mut notices = Vec::with_capacity(grants.len());
        let mut leveled = Vec::new();
        {
            let mut players = self.players.write().await;
            for XpGrant {
                player_id,
                amount: xp_amount,
                old_xp,
                new_xp,
                attributes,
            } in grants
            {
                let old_level = xp::level_from_xp(*old_xp);
                let new_level = xp::level_from_xp(*new_xp);
                let leveled_up = new_level > old_level;
                let Some(p) = players.get_mut(player_id) else {
                    continue;
                };
                if leveled_up {
                    // Concurrent grants may reach this lock out of XP order;
                    // the HP rolls cover disjoint level spans either way, but
                    // the level itself must never move backwards. This guards
                    // authoritative state only — the client clamps the notices,
                    // which can be sent out of order after the lock is dropped.
                    if new_level > p.level {
                        p.level = new_level;
                    }
                    let mut updated_max_hp = p.base_max_health();
                    for _ in 0..new_level.saturating_sub(old_level) {
                        match character_hp::level_up_max_hp(
                            updated_max_hp,
                            &p.class,
                            attributes.con,
                        ) {
                            Ok(next_max_hp) => updated_max_hp = next_max_hp,
                            Err(err) => {
                                warn!("Failed to roll level-up HP for player {}: {}", p.name, err);
                                break;
                            }
                        }
                    }
                    p.set_base_max_health(updated_max_hp);
                    let old_health = p.health;
                    p.health = p.max_health;
                    self.combat_audit.health(old_health, p, "level_up");
                    leveled.push(*player_id);
                }
                if leveled_up || !recovery {
                    self.interest_lock().refresh_player(p);
                }
                notices.push((
                    *player_id,
                    *xp_amount,
                    p.name.clone(),
                    *new_xp,
                    new_level,
                    leveled_up.then_some((p.position, p.floor_level)),
                    p.max_health,
                    p.health,
                ));
            }
        }

        self.dirty_players
            .write()
            .await
            .extend(grants.iter().map(|grant| grant.player_id));
        for id in &leveled {
            // A level-up heals even the dead back to full.
            self.clear_stone_corpse(id).await;
            self.refresh_player_mana(id).await;
            self.send_direct_message(id, self.effective_stats(id).await.into())
                .await;
        }
        if !leveled.is_empty() {
            self.party_vitals_dirty.write().await.extend(leveled);
        }

        for (player_id, xp_amount, name, new_xp, new_level, leveled_at, max_hp, current_hp) in
            notices
        {
            if leveled_at.is_some() || !recovery {
                self.publish_subject_change(ServerMessage::PlayerHealthUpdate {
                    player_id,
                    health: current_hp,
                    max_health: max_hp,
                });
            }
            self.send_direct_message(
                &player_id,
                ServerMessage::XpGained {
                    player_id,
                    xp_amount,
                    xp_lost: 0,
                    total_xp: new_xp,
                    new_level,
                    leveled_up: leveled_at.is_some(),
                    max_hp,
                    current_hp,
                    source: source.clone(),
                },
            )
            .await;

            if let Some((position, floor_level)) = leveled_at {
                info!("Player {} reached level {}", name, new_level);
                self.publish_nearby(
                    &position,
                    floor_level,
                    ServerMessage::PlayerLeveledUp { player_id },
                    Some(&player_id),
                )
                .await;
                self.refresh_party_state(&player_id).await;
            } else {
                debug!(
                    "Player {} gained {} XP (total: {}, level: {})",
                    name, xp_amount, new_xp, new_level
                );
            }
        }
    }

    /// A swing's roll inputs, read under the monster lock.
    fn monster_attack_snapshot(&self, monster: &crate::types::Monster) -> MonsterAttackSnapshot {
        let def = self.monster_defs.get(&monster.monster_type);
        let weapon_damage_roll = def
            .and_then(|d| d.weapon.as_deref())
            .and_then(|weapon| self.item_defs.damage_dice_for_weapon_model(weapon));
        let (attack_bonus, damage_roll) = match monster.level_override {
            Some(level) => (
                def.map_or_else(
                    || combat::monster_attack_bonus(level),
                    |d| d.attack_bonus_at(level),
                ),
                def.map_or_else(
                    || combat::monster_damage_roll_for_level(level).to_string(),
                    |d| d.damage_roll_at(level),
                ),
            ),
            None => (
                def.map(|d| d.attack_bonus())
                    .unwrap_or_else(|| combat::monster_attack_bonus(1)),
                def.map(|d| d.damage_roll())
                    .unwrap_or_else(|| "1d6".to_string()),
            ),
        };
        MonsterAttackSnapshot {
            attack_bonus,
            damage_roll,
            weapon_damage_roll,
            position: monster.position,
            floor_level: monster.floor_level,
            attack_range: def
                .map(|d| d.attack_range)
                .unwrap_or(onlinerpg_shared::monster_ai::DEFAULT_ATTACK_RANGE),
            attack_impact_delay: def.map_or(0, |d| d.attack_impact_delay),
            hit_debuff: def.and_then(|d| d.hit_debuff.clone()),
            monster_type: monster.monster_type.clone(),
            rotation: monster.rotation,
            body: def.and_then(|d| d.body),
            field_raid: monster.lifecycle == MonsterLifecycle::FieldRaid,
            shatter: onlinerpg_shared::monster_ai::skills_for(&monster.monster_type)
                .and_then(|set| set.shatter)
                .map(|shatter| shatter.multiplier),
            place_bonus: monster.siege.as_ref().map(|siege| siege.place_bonus),
        }
    }

    /// The monster's snapshot if its swing is off cooldown, which it then starts.
    async fn ready_swing(
        &self,
        monster_id: &str,
        target_player_id: &PlayerId,
    ) -> Option<(MonsterAttackSnapshot, super::combat_audit::Attack<'_>)> {
        let now = Self::now_ms();
        let mut audit = self.combat_audit.attack(*target_player_id);
        let mut monsters = self.monsters.write().await;
        let monster = monsters.get_mut(monster_id)?;
        audit.monster(monster_id, &monster.monster_type);
        audit.reason = "dead";
        if monster.state == MonsterState::Dead {
            return None;
        }
        audit.reason = "cooldown";
        let attack_cooldown_ms = self
            .monster_defs
            .get(&monster.monster_type)
            .map(|d| u64::from(d.attack_cooldown))
            .unwrap_or(1500);
        if now.saturating_sub(monster.last_attack_at) < attack_cooldown_ms {
            return None;
        }
        monster.last_attack_at = now;
        Some((self.monster_attack_snapshot(monster), audit))
    }

    pub(super) async fn monster_attack(&self, monster_id: &str, target_player_id: &PlayerId) {
        let Some((snapshot, audit)) = self.ready_swing(monster_id, target_player_id).await else {
            return;
        };
        let reach =
            MonsterReach::Melee(snapshot.attack_range + MONSTER_ATTACK_RANGE_TOLERANCE_METERS);
        self.monster_hit_player(monster_id, &snapshot, target_player_id, reach, audit)
            .await;
    }

    /// Mark the ground under a distant target; it erupts after the swing's
    /// impact delay, so stepping off the mark dodges it.
    pub(super) async fn monster_ground_strike(
        &self,
        monster_id: &str,
        target_player_id: &PlayerId,
        reach: f32,
    ) {
        let Some((snapshot, mut audit)) = self.ready_swing(monster_id, target_player_id).await
        else {
            return;
        };
        let now = Self::now_ms();
        audit.reason = "target_not_damageable";
        let Some((position, floor_level)) = self
            .players
            .read()
            .await
            .get(target_player_id)
            .filter(|p| p.is_damageable(now))
            .map(|p| (p.position, p.floor_level))
        else {
            return;
        };
        let origin = reach_point(
            snapshot.body,
            snapshot.position,
            snapshot.rotation,
            &position,
        );
        audit.reason = "out_of_range";
        let max_range = reach + MONSTER_ATTACK_RANGE_TOLERANCE_METERS;
        if !reachable_dist_sq(origin, snapshot.floor_level, position, floor_level)
            .is_some_and(|d| d <= max_range.powi(2))
        {
            return;
        }
        audit.reason = "wall";
        if wall_between(
            &self.passability_read(),
            origin,
            position,
            snapshot.floor_level,
            true,
        ) {
            return;
        }
        audit.deferred();

        let impact_ms = snapshot.attack_impact_delay;
        self.interest_lock().publish_effect(
            SubjectArea {
                bounds: Bounds::Segment(origin, position),
                space: Space::at(&position, floor_level),
            },
            &ServerMessage::MonsterGroundStrike {
                monster_id: monster_id.to_string(),
                target_player_id: *target_player_id,
                position,
                floor_level,
                radius: GROUND_STRIKE_RADIUS,
                impact_ms,
            },
            None,
        );
        let game_state = self.clone();
        let monster_id = monster_id.to_string();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(u64::from(impact_ms))).await;
            game_state
                .erupt_ground(&monster_id, &snapshot, position, floor_level)
                .await;
        });
    }

    async fn erupt_ground(
        &self,
        monster_id: &str,
        snapshot: &MonsterAttackSnapshot,
        origin: Position,
        floor_level: i8,
    ) {
        if !self
            .monsters
            .read()
            .await
            .get(monster_id)
            .is_some_and(|m| m.state != MonsterState::Dead)
        {
            return;
        }
        let reach = MonsterReach::Ground { origin };
        for (victim, _) in self
            .players_within_position(&origin, floor_level, GROUND_STRIKE_REACH_M, None)
            .await
        {
            let mut audit = self.combat_audit.attack(victim);
            audit.monster(monster_id, &snapshot.monster_type);
            self.monster_hit_player(monster_id, snapshot, &victim, reach, audit)
                .await;
        }
    }

    /// Land a cast's strike on everyone standing in its area, then leave its
    /// magma burning on the spots.
    pub(super) async fn monster_skill_strike(
        &self,
        monster_id: &str,
        skill: &'static onlinerpg_shared::monster_ai::MonsterSkill,
        origin: Position,
        rotation: f32,
        spots: Vec<Position>,
    ) {
        let snapshot = {
            let monsters = self.monsters.read().await;
            match monsters.get(monster_id) {
                Some(m) if m.state != MonsterState::Dead => self.monster_attack_snapshot(m),
                _ => return,
            }
        };
        let reach = MonsterReach::Skill {
            skill,
            origin,
            rotation,
            spots: &spots,
        };
        let radius = skill.full_reach() + snapshot.body.map_or(0.0, |b| b.reach_radius());
        self.strike_skill_victims(monster_id, &snapshot, origin, radius, reach)
            .await;

        let Some(pools) = skill.pools.filter(|_| !spots.is_empty()) else {
            return;
        };
        let game_state = self.clone();
        let monster_id = monster_id.to_string();
        tokio::spawn(async move {
            for _ in 0..pools.ticks {
                tokio::time::sleep(Duration::from_millis(pools.tick_ms as u64)).await;
                let alive = game_state
                    .monsters
                    .read()
                    .await
                    .get(&monster_id)
                    .is_some_and(|m| m.state != MonsterState::Dead);
                if !alive {
                    return;
                }
                let reach = MonsterReach::Burn {
                    skill,
                    spots: &spots,
                };
                game_state
                    .strike_skill_victims(&monster_id, &snapshot, origin, radius, reach)
                    .await;
            }
        });
    }

    /// Land one blow on each player within `radius` of `origin` that `reach`
    /// covers, and announce them in one `MonsterSkillStruck`.
    async fn strike_skill_victims(
        &self,
        monster_id: &str,
        snapshot: &MonsterAttackSnapshot,
        origin: Position,
        radius: f32,
        reach: MonsterReach<'_>,
    ) {
        let (MonsterReach::Skill { skill, .. } | MonsterReach::Burn { skill, .. }) = reach else {
            return;
        };
        let burn = matches!(reach, MonsterReach::Burn { .. });
        let nearby = self
            .players_within_position(&origin, snapshot.floor_level, radius, None)
            .await;
        let mut landed = Vec::new();
        for (victim, _) in nearby {
            let mut audit = self.combat_audit.attack(victim);
            audit.monster(monster_id, &snapshot.monster_type);
            landed.extend(
                self.land_monster_hit(monster_id, snapshot, &victim, reach, audit)
                    .await,
            );
        }
        let victims: Vec<_> = landed
            .iter()
            .filter(|h| h.result.hit && skill.damage != SkillDamage::None)
            .map(|h| SkillVictim {
                player_id: h.player_id,
                damage: h.result.damage,
                current_health: h.current_health,
            })
            .collect();
        if !victims.is_empty() {
            // Whoever can see any victim hears of the strike.
            let points: Vec<_> = landed
                .iter()
                .filter(|h| h.result.hit)
                .filter_map(|h| h.at.map(|(position, _)| Bounds::Point(position)))
                .collect();
            self.interest_lock().publish_effect(
                SubjectArea {
                    bounds: Bounds::Union(points),
                    space: Space::at(&snapshot.position, snapshot.floor_level),
                },
                &ServerMessage::MonsterSkillStruck {
                    monster_id: monster_id.to_string(),
                    skill: skill.id,
                    victims,
                    burn,
                },
                None,
            );
        }
        for hit in &landed {
            self.finish_monster_hit(snapshot, hit, reach).await;
        }
    }

    async fn monster_hit_player(
        &self,
        monster_id: &str,
        snapshot: &MonsterAttackSnapshot,
        target_player_id: &PlayerId,
        reach: MonsterReach<'_>,
        audit: super::combat_audit::Attack<'_>,
    ) {
        let Some(landed) = self
            .land_monster_hit(monster_id, snapshot, target_player_id, reach, audit)
            .await
        else {
            return;
        };
        let attack_msg = ServerMessage::MonsterAttackedPlayer {
            monster_id: monster_id.to_string(),
            player_id: landed.player_id,
            hit: landed.result.hit,
            roll: landed.result.roll,
            damage: landed.result.damage,
            current_health: landed.current_health,
            ranged: matches!(reach, MonsterReach::Ground { .. }),
        };
        match landed.at {
            Some((position, floor)) => {
                self.publish_nearby(&position, floor, attack_msg, None)
                    .await
            }
            None => self.send_direct_message(target_player_id, attack_msg).await,
        }
        self.finish_monster_hit(snapshot, &landed, reach).await;
    }

    /// What follows the blow's announcement: its debuff, or the death. A
    /// skill's strike carries its own debuff in place of the swing's.
    async fn finish_monster_hit(
        &self,
        snapshot: &MonsterAttackSnapshot,
        hit: &LandedHit,
        reach: MonsterReach<'_>,
    ) {
        let debuff = match reach {
            MonsterReach::Skill { skill, .. } => skill.debuff,
            _ => snapshot.hit_debuff.as_deref(),
        };
        if let Some(debuff_id) = debuff.filter(|_| hit.result.hit && !hit.died()) {
            self.inflict_debuff(&hit.player_id, debuff_id, None).await;
        }
        if let (true, Some((position, floor))) = (hit.died(), hit.at) {
            if hit.broke_stone {
                self.leave_stone_corpse(&hit.player_id).await;
                self.keep_statue_of(&hit.player_id).await;
            }
            self.announce_player_death(&hit.player_id, position, floor, &snapshot.monster_type)
                .await;
        }
    }

    /// What a player's gear does to a gaze from `origin`: covered eyes never
    /// meet it, and a mirror turned within 45° of it throws it back.
    async fn gaze_ward(&self, player_id: &PlayerId, origin: &Position) -> Option<GazeWard> {
        let (covered, mirror) = {
            let inventories = self.inventories.read().await;
            let inv = inventories.get(player_id)?;
            let worn = |effect| {
                self.equipped_defs(inv)
                    .any(|d| d.effects().contains(&effect))
            };
            (worn(ItemEffect::CoversEyes), worn(ItemEffect::GazeReflect))
        };
        if covered {
            return Some(GazeWard::Unseen);
        }
        if !mirror {
            return None;
        }
        let players = self.players.read().await;
        let player = players.get(player_id)?;
        let bearing = player.position.bearing_xz_to(origin)?;
        let off = onlinerpg_shared::mount_movement::angle_delta(player.rotation, bearing);
        (off.abs() <= std::f32::consts::FRAC_PI_4).then_some(GazeWard::Mirror)
    }

    /// Boxed: the blow it lands can wake the monster's own strikes again.
    fn reflect_gaze<'a>(
        &'a self,
        monster_id: &'a str,
        player_id: &'a PlayerId,
        skill: &'a onlinerpg_shared::monster_ai::MonsterSkill,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
        Box::pin(self.reflect_gaze_inner(monster_id, player_id, skill))
    }

    /// A third of a stone-break roll goes back to the gaze's caster. The mirror wounds
    /// but never kills, so the kill stays a blow someone struck.
    async fn reflect_gaze_inner(
        &self,
        monster_id: &str,
        player_id: &PlayerId,
        skill: &onlinerpg_shared::monster_ai::MonsterSkill,
    ) {
        let Some(monster) = self.monsters.read().await.get(monster_id).cloned() else {
            return;
        };
        let roll = combat::roll_dice(onlinerpg_shared::monster_ai::STONE_BREAK_ROLL);
        let damage = (roll / 3).min(monster.health.saturating_sub(1));
        let Some(name) = self
            .players
            .read()
            .await
            .get(player_id)
            .map(|p| p.name.clone())
        else {
            return;
        };
        self.publish_nearby(
            &monster.position,
            monster.floor_level,
            ServerMessage::MonsterSkillReflected {
                monster_id: monster_id.to_string(),
                skill: skill.id,
                player_id: *player_id,
                damage,
            },
            None,
        )
        .await;
        let target = StruckMonster {
            monster_id,
            monster_type: &monster.monster_type,
            position: monster.position,
            floor_level: monster.floor_level,
            level_override: monster.level_override,
        };
        self.strike_monster(player_id, &name, target, damage, Duration::ZERO, None)
            .await;
    }

    /// Roll a monster's blow and apply it to the target's HP, or `None` when
    /// the target is out of its reach.
    async fn land_monster_hit(
        &self,
        monster_id: &str,
        snapshot: &MonsterAttackSnapshot,
        target_player_id: &PlayerId,
        reach: MonsterReach<'_>,
        mut audit: super::combat_audit::Attack<'_>,
    ) -> Option<LandedHit> {
        let MonsterAttackSnapshot {
            attack_bonus,
            ref damage_roll,
            ref weapon_damage_roll,
            position: monster_position,
            floor_level: monster_floor_level,
            rotation: monster_rotation,
            body,
            ..
        } = *snapshot;
        let now = Self::now_ms();
        audit.reason = "target_not_damageable";
        let (target_player_name, target_position, target_floor_level, shatters);
        {
            let players = self.players.read().await;
            let player = players.get(target_player_id)?;
            // Stone takes no blow but a shattering swing (`SkillSet::shatter`)
            // or a skill made to break it (`MonsterSkill::breaks_stone`).
            shatters = match reach {
                MonsterReach::Melee(_) => snapshot.shatter.map(|multiplier| SkillDamage::Scaled {
                    multiplier,
                    ignores_guard: true,
                }),
                MonsterReach::Skill { skill, .. } => skill.breaks_stone.map(SkillDamage::Roll),
                _ => None,
            }
            .filter(|_| player.petrified && player.health > 0);
            if !player.is_damageable(now) && shatters.is_none() {
                return None;
            }
            target_player_name = player.name.clone();
            target_position = player.position;
            target_floor_level = player.floor_level;
        }

        let monster_position =
            reach_point(body, monster_position, monster_rotation, &target_position);
        audit.reason = "unreachable_floor";
        let distance_sq = reachable_dist_sq(
            monster_position,
            monster_floor_level,
            target_position,
            target_floor_level,
        )?;
        let in_reach = match reach {
            MonsterReach::Melee(max_range) => distance_sq <= max_range.powi(2),
            MonsterReach::Ground { origin } => {
                origin.dist_xz_sq(&target_position) <= GROUND_STRIKE_REACH_M.powi(2)
            }
            MonsterReach::Skill {
                skill,
                origin,
                rotation,
                spots,
            } => match skill.area {
                SkillArea::Fan { .. } => skill.fan_contains(&origin, rotation, &target_position),
                SkillArea::Zone { radius } => distance_sq <= radius.powi(2),
                SkillArea::Spots => skill.spots_contain(spots, &target_position),
            },
            MonsterReach::Burn { skill, spots, .. } => skill.spots_contain(spots, &target_position),
        };
        if !in_reach {
            audit.reason = "out_of_range";
            debug!(
                "Rejected monster attack {:.0}m away: monster {} -> player {}",
                distance_sq.sqrt(),
                monster_id,
                target_player_name
            );
            return None;
        }
        if !reach.ignores_walls()
            && wall_between(
                &self.passability_read(),
                monster_position,
                target_position,
                monster_floor_level,
                false,
            )
        {
            audit.reason = "wall";
            debug!(
                "Rejected monster attack through a wall: monster {} -> player {}",
                monster_id, target_player_name
            );
            return None;
        }
        if let MonsterReach::Skill { skill, .. } = reach {
            if skill.gaze {
                match self.gaze_ward(target_player_id, &monster_position).await {
                    Some(GazeWard::Unseen) => {
                        audit.reason = "gaze_unseen";
                        return None;
                    }
                    Some(GazeWard::Mirror) => {
                        audit.reason = "gaze_reflected";
                        self.reflect_gaze(monster_id, target_player_id, skill).await;
                        return None;
                    }
                    None => {}
                }
            }
        }
        if shatters.is_some() {
            self.shatter_stone(target_player_id).await;
        }
        let damage = match reach {
            _ if let Some(damage) = shatters => damage,
            MonsterReach::Skill { skill, .. } => skill.damage,
            MonsterReach::Burn { skill, .. } => {
                SkillDamage::Fixed(skill.pools.map_or(0, |pools| pools.damage))
            }
            MonsterReach::Melee(_) | MonsterReach::Ground { .. } => SkillDamage::Scaled {
                multiplier: 1,
                ignores_guard: false,
            },
        };
        let sure_hit = |damage| combat::AttackResult {
            hit: true,
            roll: 0,
            damage,
            critical: false,
            effective: false,
        };
        let result = match damage {
            SkillDamage::Fixed(damage) => sure_hit(damage),
            SkillDamage::Roll(dice) => sure_hit(combat::roll_dice(dice)),
            SkillDamage::None => sure_hit(0),
            SkillDamage::Scaled {
                multiplier,
                ignores_guard,
            } => {
                let target_guard = self.effective_guard(target_player_id).await;
                let place_bonus = snapshot.place_bonus.unwrap_or_else(|| {
                    self.place_attack_bonus(&monster_position, monster_floor_level)
                });
                let mut result = combat::roll_attack_with_accuracy(
                    attack_bonus + place_bonus,
                    target_guard,
                    damage_roll,
                    weapon_damage_roll.as_deref(),
                    0,
                    ignores_guard,
                );
                result.damage *= multiplier;
                result
            }
        };

        debug!(
            "Monster {} attacks player {}: Roll {}, Hit: {}, Damage: {}",
            monster_id, target_player_name, result.roll, result.hit, result.damage
        );

        // Update player HP and combat timestamp
        let mut current_health = 0;
        let mut lost = 0;
        let mut shield_hit = false;
        let mut target_loc: Option<(Position, i8)> = None;
        let mut strumming = false;
        audit.reason = "target_disappeared_or_dead";

        {
            let mut players = self.players.write().await;
            if let Some(player) = players.get_mut(target_player_id) {
                if player.health == 0 {
                    return None;
                }

                player.last_combat_at = now;
                let old_health = player.health;

                if result.hit && !player.invulnerable {
                    shield_hit = player.absorb_damage(result.damage);
                }
                current_health = player.health;
                lost = old_health.saturating_sub(player.health);
                audit.resolved(old_health, player, result.hit);
                target_loc = Some((player.position, player.floor_level));
                strumming =
                    player.object_type.as_deref() == Some(onlinerpg_shared::messages::MUSIC_EMOTE);
            }
        }

        self.stop_bed_rest(target_player_id).await;
        if snapshot.field_raid {
            self.record_field_raid_taken(target_player_id, lost).await;
        }
        if shield_hit {
            self.send_temp_health(target_player_id).await;
        }
        if result.hit {
            self.cancel_live_instrument_if_active(target_player_id)
                .await;
            if strumming && self.interrupt_battle_hymn(target_player_id).await {
                self.clear_player_pose(target_player_id, "hit").await;
            }
            self.cancel_food_regeneration(target_player_id).await;
            self.mark_dirty(target_player_id).await;
            self.mark_party_vitals_dirty(target_player_id).await;
        }

        if target_loc.is_some() {
            if let Some(player) = self.players.read().await.get(target_player_id) {
                self.publish_subject_change(ServerMessage::PlayerHealthUpdate {
                    player_id: *target_player_id,
                    health: player.health,
                    max_health: player.max_health,
                });
            }
        }
        Some(LandedHit {
            player_id: *target_player_id,
            result,
            current_health,
            at: target_loc,
            broke_stone: shatters.is_some() && matches!(reach, MonsterReach::Skill { .. }),
        })
    }

    /// Run the death chokepoint and tell the area.
    pub(super) async fn announce_player_death(
        &self,
        player_id: &PlayerId,
        position: Position,
        floor_level: i8,
        cause: &str,
    ) {
        self.on_player_died(player_id, cause).await;
        self.publish_nearby(
            &position,
            floor_level,
            ServerMessage::PlayerDead {
                player_id: *player_id,
            },
            None,
        )
        .await;
    }

    pub async fn tick_regeneration(&self) {
        self.end_invalid_bed_rests().await;
        self.tick_mana_regeneration().await;
        let mut updates = Vec::new();

        {
            let players = self.players.read().await;
            let player_chars = self.player_characters.read().await;
            let now = Self::now_ms();

            for (player_id, player) in players.iter() {
                if player.is_damageable(now) && player.health < player.max_health {
                    if now.saturating_sub(player.last_combat_at) < super::OUT_OF_COMBAT_MS {
                        continue;
                    }
                    let con = player_chars
                        .get(player_id)
                        .map(|(_, attrs)| attrs.con)
                        .unwrap_or(10); // Default to 10 if not found

                    let con_mod = (i16::from(con) - 10) / 2;
                    let amount = (1 + (player.level as i32 / 5) + con_mod as i32).max(1) as u32;

                    updates.push((*player_id, amount));
                }
            }
        }

        if updates.is_empty() {
            return;
        }

        let candidates: Vec<PlayerId> = updates.iter().map(|(pid, _)| *pid).collect();
        let include_hungry = self
            .regen_ticks
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            % 2
            == 1;
        let regen_ready = self.hunger_regen_ready(&candidates, include_hungry).await;
        updates.retain(|(pid, _)| regen_ready.contains(pid));
        if updates.is_empty() {
            return;
        }

        let mut regen_dirty: Vec<PlayerId> = Vec::new();
        let mut regen_messages = Vec::new();
        {
            let mut players = self.players.write().await;
            for (player_id, amount) in updates {
                if let Some(player) = players.get_mut(&player_id) {
                    if player.is_damageable(Self::now_ms())
                        && player.health < player.max_health
                        && Self::now_ms().saturating_sub(player.last_combat_at)
                            >= super::OUT_OF_COMBAT_MS
                    {
                        let old_health = player.health;
                        let multiplier = self.bed_rest_multiplier(player).await;
                        player.health = player
                            .health
                            .saturating_add(amount * multiplier)
                            .min(player.max_health);
                        self.combat_audit.health(old_health, player, "natural");

                        if player.health != old_health {
                            regen_dirty.push(player_id);
                            let position = player.position;
                            let floor_level = player.floor_level;
                            regen_messages.push((
                                position,
                                floor_level,
                                ServerMessage::PlayerHealthUpdate {
                                    player_id,
                                    health: player.health,
                                    max_health: player.max_health,
                                },
                            ));
                        }
                    }
                }
            }
        }
        for (position, floor_level, msg) in regen_messages {
            self.publish_nearby(&position, floor_level, msg, None).await;
        }
        if !regen_dirty.is_empty() {
            self.dirty_players.write().await.extend(regen_dirty.iter());
            self.party_vitals_dirty.write().await.extend(regen_dirty);
        }
    }

    /// Everything that stops when a player drops: movement intent, any
    /// fishing session (a dead angler can't keep a line wet — doc/FISHING.md),
    /// then the XP penalty. One chokepoint so future death sources can't
    /// forget a side effect.
    pub(super) async fn on_player_died(&self, player_id: &PlayerId, cause: &str) {
        self.stop_player_attack(player_id).await;
        self.stop_bed_rest(player_id).await;
        self.mark_official_mercenary_died(player_id);
        self.combat_audit.death(player_id);
        if let Some((position, _, floor_level, name)) = self.player_pose(player_id).await {
            let place = crate::dungeon_defs::place_label(&position, floor_level);
            info!(
                "Player {name} died to {cause} at ({:.1},{:.1}) {place}",
                position.x, position.z
            );
        }
        self.record_field_raid_death(player_id).await;
        self.clear_player_movement(player_id, "death").await;
        self.cancel_concentration_if_active(player_id).await;
        self.end_dance_beat(player_id).await;
        self.cancel_food_regeneration(player_id).await;
        self.clear_debuffs(player_id).await;
        self.clear_buffs(player_id).await;
        self.drop_player_trade(player_id, "They were defeated.")
            .await;
        self.apply_player_death_penalty(player_id).await;
    }

    async fn apply_player_death_penalty(&self, player_id: &PlayerId) {
        let npc_def = self.official_npc_def(player_id).await;
        // Read-modify-write under one lock, like the kill-XP grant: a shared
        // kill can land while the penalty is computed, and a split read/write
        // would drop it.
        let applied = {
            let mut map = self.player_characters.write().await;
            let mut recovery = self.xp_recovery.write().await;
            map.get_mut(player_id).and_then(|entry| {
                let mut penalty = xp::apply_death_penalty(entry.0);
                if let Some(def) = npc_def {
                    penalty.new_xp = penalty
                        .new_xp
                        .max(xp::xp_for_level(def.min_level).min(penalty.old_xp));
                    penalty.new_level = xp::level_from_xp(penalty.new_xp);
                    penalty.xp_penalty = penalty.old_xp - penalty.new_xp;
                    penalty.leveled_down = penalty.new_level < penalty.old_level;
                }
                let progression_changed =
                    penalty.new_xp != penalty.old_xp || penalty.new_level != penalty.old_level;
                if !progression_changed {
                    return None;
                }
                entry.0 = penalty.new_xp;
                // Official NPCs are never registered, so they bank nothing.
                let banked = recovery.get_mut(player_id).map(|pending| {
                    pending.bank_loss(penalty.old_xp - penalty.new_xp, penalty.old_level);
                    *pending
                });
                Some((penalty, entry.1.clone(), banked))
            })
        };
        let Some((penalty, attributes, banked)) = applied else {
            return;
        };
        if let Some(pending) = banked {
            self.send_xp_recovery(player_id, pending, None).await;
        }

        let player_name = self.player_name_of(player_id).await;

        let mut current_hp_for_msg = 0;
        let mut max_hp_for_msg = 0;
        let mut level_for_msg = penalty.new_level;

        {
            let mut players = self.players.write().await;
            if let Some(player) = players.get_mut(player_id) {
                player.level = penalty.new_level;

                if penalty.leveled_down {
                    let level_one_floor = match character_hp::level_one_max_hp(
                        character_hp::DEFAULT_CHARACTER_RACE,
                        &player.class,
                        attributes.con,
                    ) {
                        Ok(value) => value,
                        Err(err) => {
                            warn!(
                                "Failed to compute level 1 HP floor for player {}: {}",
                                player_name, err
                            );
                            1
                        }
                    };

                    match character_hp::roll_level_hp_delta(&player.class, attributes.con) {
                        Ok(hp_loss) => {
                            let candidate =
                                i64::from(player.base_max_health()) - i64::from(hp_loss);
                            let bounded = candidate
                                .max(i64::from(level_one_floor))
                                .clamp(1, i64::from(u32::MAX))
                                as u32;
                            player.set_base_max_health(bounded);
                        }
                        Err(err) => {
                            warn!(
                                "Failed to roll level-down HP delta for player {}: {}",
                                player_name, err
                            );
                            player.refresh_max_health();
                        }
                    }
                }

                if let Some(def) = npc_def {
                    player.set_base_max_health(player.base_max_health().max(def.min_max_hp));
                }
                let old_health = player.health;
                if player.health > player.max_health {
                    player.health = player.max_health;
                }
                self.combat_audit
                    .health(old_health, player, "death_penalty");

                current_hp_for_msg = player.health;
                max_hp_for_msg = player.max_health;
                level_for_msg = player.level;
            }
        }

        self.refresh_player_mana(player_id).await;
        if penalty.leveled_down {
            self.send_direct_message(player_id, self.effective_stats(player_id).await.into())
                .await;
        }
        self.mark_dirty(player_id).await;
        self.mark_party_vitals_dirty(player_id).await;

        self.send_direct_message(
            player_id,
            ServerMessage::XpGained {
                player_id: *player_id,
                xp_amount: 0,
                xp_lost: penalty.old_xp.saturating_sub(penalty.new_xp),
                total_xp: penalty.new_xp,
                new_level: level_for_msg,
                leveled_up: false,
                max_hp: max_hp_for_msg,
                current_hp: current_hp_for_msg,
                source: XpSource::DeathPenalty,
            },
        )
        .await;
        if penalty.leveled_down {
            self.refresh_party_state(player_id).await;
        }

        info!(
            "Player {} death penalty: XP {} -> {} (penalty {}), level {} -> {}{}",
            player_name,
            penalty.old_xp,
            penalty.new_xp,
            penalty.xp_penalty,
            penalty.old_level,
            level_for_msg,
            if penalty.leveled_down {
                ", level down"
            } else {
                ""
            }
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn ysolde_trowel_uses_its_combat_damage_only_for_the_official_npc() {
        use crate::game_state::tests::{make_player, make_test_game_state};

        for official in [false, true] {
            let game = make_test_game_state(&format!("ysolde_trowel_{official}"));
            let mut player = make_player("ysolde", 0.0, 0.0);
            player.name = "Ysolde".into();
            player.is_official_npc = official;
            let id = player.id;
            game.add_player(player).await;
            assert_eq!(
                game.equipped_weapon(&id).await.dice,
                if official { "4d8" } else { "1d2" }
            );
        }
    }

    fn pos(x: f32, y: f32, z: f32) -> Position {
        Position { x, y, z }
    }

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 0.0001,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn weapon_drop_offsets_two_meters_at_angle() {
        let drop_pos = offset_position_at_angle(pos(10.0, 3.0, 20.0), 0.0, 2.0);

        assert_close(drop_pos.x, 12.0);
        assert_close(drop_pos.y, 3.0);
        assert_close(drop_pos.z, 20.0);
    }
}
