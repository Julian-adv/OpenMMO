use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use tracing::info;

use crate::game::combat;
use crate::item_defs::WeaponType;
use onlinerpg_shared::monster_body::BodyFootprint;
use onlinerpg_shared::occupancy::BODY_RADIUS_M;

const WEAKNESS_BLUNT: u8 = 1 << 0;
const WEAKNESS_PICKAXE: u8 = 1 << 1;

fn weapon_weakness_bit(weapon_type: WeaponType) -> u8 {
    match weapon_type {
        WeaponType::Mace | WeaponType::Club => WEAKNESS_BLUNT,
        WeaponType::Pickaxe => WEAKNESS_PICKAXE,
        _ => 0,
    }
}

fn parse_weaknesses<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let Some(raw) = Option::<String>::deserialize(d)? else {
        return Ok(0);
    };
    let mut mask = 0u8;
    for token in raw.split('|').filter(|s| !s.is_empty()) {
        mask |= match token {
            "blunt" => WEAKNESS_BLUNT,
            "pickaxe" => WEAKNESS_PICKAXE,
            _ => {
                return Err(serde::de::Error::custom(format!(
                    "unknown weakness '{token}'"
                )))
            }
        };
    }
    Ok(mask)
}

fn default_weapon_drop_chance() -> f32 {
    0.09
}

/// Parse a `drops` column ("id:chance|id:chance"); a malformed entry fails
/// the boot here rather than a kill later.
fn parse_drops(id: &str, drops: Option<&str>) -> Vec<(String, f32)> {
    drops
        .unwrap_or("")
        .split('|')
        .filter(|s| !s.is_empty())
        .map(|entry| {
            let (item, chance) = entry.split_once(':').unwrap_or_else(|| {
                panic!("monster '{id}': drops entry '{entry}' must be id:chance")
            });
            let chance: f32 = chance.parse().unwrap_or_else(|_| {
                panic!("monster '{id}': drops entry '{entry}' has a bad chance")
            });
            assert!(
                (0.0..=1.0).contains(&chance),
                "monster '{id}': drops entry '{entry}' chance out of [0,1]"
            );
            (item.to_string(), chance)
        })
        .collect()
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct MonsterDefinition {
    pub id: String,
    pub name: String,
    pub model: String,
    #[serde(default)]
    pub health: Option<u32>,
    pub level: u8,
    pub guard: u8,
    #[serde(rename = "attackBonus", default)]
    pub attack_bonus: Option<i32>,
    #[serde(rename = "walkSpeed")]
    pub walk_speed: f32,
    #[serde(rename = "runSpeed")]
    pub run_speed: f32,
    #[serde(rename = "attackRange")]
    pub attack_range: f32,
    #[serde(rename = "chaseRange")]
    pub chase_range: f32,
    /// Plain swings past `attack_range` reach this far; 0 for melee only.
    #[serde(rename = "rangedAttackRange", default)]
    pub ranged_attack_range: f32,
    #[serde(rename = "staggerImmune", default)]
    pub stagger_immune: bool,
    /// How long a player must stay in sight before it gives chase.
    #[serde(rename = "reactionMs", default)]
    pub reaction_ms: f32,
    #[serde(default)]
    pub boss: bool,
    /// Healing Prayer harms it instead of healing.
    #[serde(default)]
    pub undead: bool,
    #[serde(rename = "attackCooldown")]
    pub attack_cooldown: u32,
    /// Behavior tree name (data-src/behavior_trees.json).
    #[serde(default)]
    pub behavior: Option<String>,
    #[serde(rename = "attackImpactDelay", default)]
    pub attack_impact_delay: u32,
    #[serde(rename = "attackDamageTextDelay", default)]
    pub attack_damage_text_delay: u32,
    #[serde(rename = "damageRoll")]
    #[serde(default)]
    pub damage_roll: Option<String>,
    /// Debuff id rolled on every hit (doc/DEBUFF.md).
    #[serde(rename = "hitDebuff", default)]
    pub hit_debuff: Option<String>,
    /// Debuff put on whoever lands a melee blow on it with their eyes
    /// uncovered (a floating eye's stare).
    #[serde(rename = "stareDebuff", default)]
    pub stare_debuff: Option<String>,
    /// Spawns as stone and wakes when a player comes this close; 0 never sleeps.
    #[serde(rename = "ambushRange", default)]
    pub ambush_range: f32,
    #[serde(default)]
    pub weapon: Option<String>,
    #[serde(rename = "weaponDropChance", default = "default_weapon_drop_chance")]
    pub weapon_drop_chance: f32,
    #[serde(rename = "weaponBone", default)]
    pub weapon_bone: Option<String>,
    #[serde(rename = "animIdle")]
    pub anim_idle: String,
    #[serde(rename = "animWalk")]
    pub anim_walk: String,
    #[serde(rename = "animRun")]
    pub anim_run: String,
    #[serde(rename = "animAttack")]
    pub anim_attack: String,
    #[serde(rename = "animAttackIdle", default)]
    pub anim_attack_idle: Option<String>,
    // Empty for monsters on the shared character packs — those have no hit clip.
    #[serde(rename = "animHit", default)]
    pub anim_hit: String,
    #[serde(rename = "animDie")]
    pub anim_die: String,
    #[serde(rename = "animDead")]
    pub anim_dead: String,
    #[serde(default)]
    pub material: Option<String>,
    /// Bonus drops rolled per kill, as "item_id:chance|item_id:chance".
    #[serde(default)]
    pub drops: Option<String>,
    /// `drops` parsed once at load; handlers never re-split the string.
    #[serde(skip)]
    drop_entries: Vec<(String, f32)>,
    /// Solid body, csv `footprint` "halfWidth|front|back" meters; see `monster_body`.
    #[serde(rename = "footprint", default, deserialize_with = "parse_footprint")]
    pub body: Option<BodyFootprint>,
    /// csv `bodyRadius` m: players reach the monster this far short of its
    /// centre, so a long body is struck from outside it.
    #[serde(rename = "bodyRadius", default)]
    pub body_radius: f32,
    /// csv `hoverRadius` m: the body's footprint on the ground.
    #[serde(rename = "hoverRadius", default)]
    pub hover_radius: f32,
    #[serde(rename = "weakness", default, deserialize_with = "parse_weaknesses")]
    weakness_mask: u8,
}

fn parse_footprint<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<BodyFootprint>, D::Error> {
    Option::<String>::deserialize(d)?
        .map(|text| {
            BodyFootprint::parse(&text).ok_or_else(|| {
                serde::de::Error::custom(format!("footprint '{text}' must be halfWidth|front|back"))
            })
        })
        .transpose()
}

impl MonsterDefinition {
    /// Round body radius on the ground, for separation. Footprint bodies are
    /// walls in passability instead.
    pub fn standing_radius(&self) -> f32 {
        if self.body.is_some() {
            return BODY_RADIUS_M;
        }
        self.hover_radius.max(self.body_radius).max(BODY_RADIUS_M)
    }

    pub fn max_health(&self) -> u32 {
        self.health
            .unwrap_or_else(|| combat::monster_max_health_for_level(self.level))
    }

    pub fn attack_bonus(&self) -> i32 {
        self.attack_bonus
            .unwrap_or_else(|| combat::monster_attack_bonus(self.level))
    }

    /// Depth-scaled copy: carries any csv override up by the levels depth
    /// added, instead of discarding it.
    pub fn attack_bonus_at(&self, level: u8) -> i32 {
        self.attack_bonus() + combat::monster_attack_bonus(level)
            - combat::monster_attack_bonus(self.level)
    }

    /// Parsed `drops` column: (item_def_id, chance) pairs.
    pub fn drop_entries(&self) -> &[(String, f32)] {
        &self.drop_entries
    }

    pub fn is_weak_to(&self, weapon_type: Option<WeaponType>) -> bool {
        weapon_type.is_some_and(|wt| (self.weakness_mask & weapon_weakness_bit(wt)) != 0)
    }

    pub fn damage_roll(&self) -> String {
        self.damage_roll
            .clone()
            .unwrap_or_else(|| combat::monster_damage_roll_for_level(self.level).to_string())
    }

    /// A csv `damageRoll` is the monster's own and holds at any depth; only
    /// the level-based default follows depth.
    pub fn damage_roll_at(&self, level: u8) -> String {
        self.damage_roll
            .clone()
            .unwrap_or_else(|| combat::monster_damage_roll_for_level(level).to_string())
    }
}

#[derive(Debug, Clone)]
pub struct MonsterDefs {
    defs: Arc<HashMap<String, MonsterDefinition>>,
    max_standing_radius: f32,
}

pub fn monster_defs() -> &'static MonsterDefs {
    static DEFS: OnceLock<MonsterDefs> = OnceLock::new();
    DEFS.get_or_init(MonsterDefs::load)
}

impl MonsterDefs {
    pub fn load() -> Self {
        let data = include_str!("../../data/monsters.json");
        let mut defs: HashMap<String, MonsterDefinition> =
            serde_json::from_str(data).expect("Failed to parse monsters.json");
        for (id, def) in defs.iter_mut() {
            def.drop_entries = parse_drops(id, def.drops.as_deref());
        }

        info!("Loaded {} monster definitions", defs.len());
        for (id, def) in &defs {
            for debuff in def.hit_debuff.iter().chain(&def.stare_debuff) {
                crate::debuff_defs::assert_debuff_exists(debuff, &format!("monster '{id}'"));
            }
            let skills = onlinerpg_shared::monster_ai::skills_for(id);
            for (skill, _) in skills.into_iter().flat_map(|set| set.skills) {
                if let Some(debuff) = skill.debuff {
                    crate::debuff_defs::assert_debuff_exists(
                        debuff,
                        &format!("monster '{id}' skill"),
                    );
                }
            }
            for (item_id, _) in def.drop_entries() {
                assert!(
                    crate::item_defs::item_defs().get(item_id).is_some(),
                    "monster '{id}' drops unknown item '{item_id}'"
                );
            }
            info!(
                "  {} - level:{} HP:{} guard:{} attackBonus:{} walkSpeed:{} runSpeed:{} attackRange:{} chaseRange:{} cooldown:{}ms damage:{}",
                id, def.level, def.max_health(), def.guard, def.attack_bonus(), def.walk_speed, def.run_speed,
                def.attack_range, def.chase_range, def.attack_cooldown,
                def.damage_roll()
            );
        }

        let max_standing_radius = defs
            .values()
            .map(MonsterDefinition::standing_radius)
            .fold(0.0, f32::max);
        Self {
            defs: Arc::new(defs),
            max_standing_radius,
        }
    }

    pub fn max_standing_radius(&self) -> f32 {
        self.max_standing_radius
    }

    pub fn standing_radius(&self, monster_type: &str) -> f32 {
        self.get(monster_type)
            .map_or(BODY_RADIUS_M, MonsterDefinition::standing_radius)
    }

    pub fn get(&self, monster_type: &str) -> Option<&MonsterDefinition> {
        self.defs.get(monster_type)
    }

    pub fn ids(&self) -> Vec<&str> {
        let mut ids: Vec<&str> = self.defs.keys().map(String::as_str).collect();
        ids.sort_unstable();
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kobolds_drop_apples_rarely() {
        let defs = MonsterDefs::load();
        let kobold = defs.get("kobold").expect("kobold def");
        assert_eq!(kobold.drop_entries(), [("apple".to_string(), 0.01)]);
    }

    #[test]
    fn only_thieves_and_miners_drop_blindfolds() {
        let defs = MonsterDefs::load();
        let drops = |id: &str| {
            defs.get(id)
                .unwrap()
                .drop_entries()
                .iter()
                .any(|(item, _)| item == "blindfold")
        };
        for id in [
            "kobold_cutpurse",
            "thief_king",
            "shadow_master",
            "mine_remnant",
        ] {
            assert!(drops(id), "{id}");
        }
        for id in ["goblin", "orc", "skeleton", "garden_handmaiden", "medusa"] {
            assert!(!drops(id), "{id}");
        }
    }

    #[test]
    fn deeper_miners_drop_the_harness_more_often() {
        let defs = MonsterDefs::load();
        let chance = |id: &str| {
            defs.get(id)
                .unwrap()
                .drop_entries()
                .iter()
                .find(|(item, _)| item == "miner_harness")
                .map(|(_, chance)| *chance)
        };
        assert_eq!(chance("mine_remnant"), Some(0.0003));
        assert_eq!(chance("mine_crystal"), Some(0.0006));
        assert_eq!(chance("mine_twisted"), Some(0.001));
        assert_eq!(chance("mine_foreman"), Some(0.03));
        assert_eq!(chance("mine_veinfused"), None);
        assert_eq!(chance("mine_predator"), None);
    }

    #[test]
    fn the_gnoll_claws_inflict_bleeding() {
        let defs = MonsterDefs::load();
        let gnoll = defs.get("gnoll").expect("gnoll def");
        assert_eq!(gnoll.hit_debuff.as_deref(), Some("bleed"));
        assert_eq!(gnoll.damage_roll(), "2d6");
    }

    #[test]
    fn depth_scaling_carries_a_hand_tuned_attack_bonus() {
        let defs = MonsterDefs::load();
        let hobgoblin = defs.get("hobgoblin").expect("hobgoblin def");
        let depth_gain = i32::from(8 - hobgoblin.level);
        assert_eq!(
            hobgoblin.attack_bonus_at(8) - hobgoblin.attack_bonus(),
            depth_gain,
            "depth adds its levels on top of whatever the row says"
        );

        let mut tuned = hobgoblin.clone();
        tuned.attack_bonus = Some(hobgoblin.attack_bonus() + 2);
        assert_eq!(
            tuned.attack_bonus_at(8),
            hobgoblin.attack_bonus_at(8) + 2,
            "the override survives the scaling"
        );
    }

    #[test]
    fn depth_scaling_keeps_a_hand_tuned_damage_roll() {
        let defs = MonsterDefs::load();
        let gnoll = defs.get("gnoll").expect("gnoll def");
        assert_eq!(gnoll.damage_roll_at(20), "2d6");

        let kobold = defs.get("kobold").expect("kobold def");
        assert_eq!(kobold.damage_roll_at(kobold.level), kobold.damage_roll());
        assert_eq!(
            kobold.damage_roll_at(9),
            combat::monster_damage_roll_for_level(9)
        );
    }

    #[test]
    fn weapon_weaknesses_match_expected_monsters() {
        let defs = MonsterDefs::load();
        for id in [
            "skeleton_weak",
            "skeleton",
            "skeleton_warrior",
            "skeleton_knight",
        ] {
            let def = defs.get(id).unwrap();
            assert!(def.is_weak_to(Some(WeaponType::Mace)), "{id}");
            assert!(def.is_weak_to(Some(WeaponType::Club)), "{id}");
            assert!(!def.is_weak_to(Some(WeaponType::Pickaxe)), "{id}");
            assert!(!def.is_weak_to(Some(WeaponType::Sword)), "{id}");
            assert!(!def.is_weak_to(None), "{id}");
        }
        for id in ["stone_golem", "garden_statue", "mine_crystal"] {
            let def = defs.get(id).unwrap();
            assert!(def.is_weak_to(Some(WeaponType::Mace)), "{id}");
            assert!(def.is_weak_to(Some(WeaponType::Club)), "{id}");
            assert!(def.is_weak_to(Some(WeaponType::Pickaxe)), "{id}");
            assert!(!def.is_weak_to(Some(WeaponType::Sword)), "{id}");
        }
        for id in [
            "goblin",
            "orc",
            "garden_digger",
            "garden_guardian",
            "mine_veinfused",
            "terraclash",
        ] {
            let def = defs.get(id).unwrap();
            assert!(!def.is_weak_to(Some(WeaponType::Mace)), "{id}");
            assert!(!def.is_weak_to(Some(WeaponType::Pickaxe)), "{id}");
        }
    }
}
