//! Debuff definitions from data-src/debuffs.csv (doc/DEBUFF.md).

use serde::Deserialize;
use std::collections::HashMap;
use std::sync::LazyLock;

fn one() -> f32 {
    1.0
}

#[derive(Debug, Clone, Deserialize)]
pub struct DebuffDef {
    pub id: String,
    /// Percent chance to apply when the trigger lands.
    pub chance: u32,
    #[serde(rename = "durationSecs")]
    pub duration_secs: u64,
    /// Damage dealt every second while active.
    #[serde(default)]
    pub dps: u32,
    #[serde(rename = "moveMult", default = "one")]
    pub move_mult: f32,
    #[serde(rename = "attackMult", default = "one")]
    pub attack_mult: f32,
    #[serde(rename = "carryMult", default = "one")]
    pub carry_mult: f32,
    /// Weight multiplier on `armor` items, worn and packed (doc/DEBUFF.md).
    #[serde(rename = "armorWeightMult", default = "one")]
    pub armor_weight_mult: f32,
    /// Satiation activity drain multiplier.
    #[serde(rename = "drainMult", default = "one")]
    pub drain_mult: f32,
    #[serde(rename = "blocksRegen", default)]
    pub blocks_regen: bool,
    /// Debuffs sharing a group are exclusive: applying one drops the others
    /// (the tipsy → drunk → wasted ladder).
    #[serde(default)]
    pub group: Option<String>,
    /// Flat change to the player's attack bonus on the hit roll (doc/COMBAT.md).
    #[serde(rename = "hitMod", default)]
    pub hit_mod: i32,
    /// Turns the player to stone while it lasts (`Player.petrified`).
    #[serde(default)]
    pub petrifies: bool,
    /// Dice rolled for damage once as it runs out.
    #[serde(rename = "endDamage", default)]
    pub end_damage: Option<String>,
    /// Added to the damage of a landed weapon hit.
    #[serde(rename = "damageBonus", default)]
    pub damage_bonus: i32,
    #[serde(rename = "guardBonus", default)]
    pub guard_bonus: i32,
    #[serde(rename = "maxManaMult", default = "one")]
    pub max_mana_mult: f32,
    #[serde(rename = "manaRegenMult", default = "one")]
    pub mana_regen_mult: f32,
    /// Multiplier on monster-kill XP.
    #[serde(rename = "xpMult", default = "one")]
    pub xp_mult: f32,
    /// Survives death and logout; the remaining time is saved with the
    /// character (doc/BUFF_FOOD.md).
    #[serde(default)]
    pub lasting: bool,
}

static DEFS: LazyLock<HashMap<String, DebuffDef>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../data/debuffs.json"))
        .expect("Failed to parse debuffs.json")
});

pub fn debuff_def(id: &str) -> Option<&'static DebuffDef> {
    DEFS.get(id)
}

/// Boot-time check for CSV columns that reference a debuff id.
pub fn assert_debuff_exists(id: &str, referrer: &str) {
    assert!(
        DEFS.contains_key(id),
        "{referrer}: unknown debuff '{id}' (see data-src/debuffs.csv)"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meal_buffs_last_an_hour_and_exclude_each_other() {
        let meals: Vec<_> = DEFS
            .values()
            .filter(|d| d.id.starts_with("meal_"))
            .collect();
        assert_eq!(meals.len(), 7);
        for meal in meals {
            assert_eq!(
                (meal.chance, meal.duration_secs),
                (100, 3600),
                "{}",
                meal.id
            );
            assert_eq!(meal.group.as_deref(), Some("meal"), "{}", meal.id);
            assert!(meal.lasting && meal.dps == 0 && !meal.blocks_regen);
        }
        assert_eq!(debuff_def("meal_might").unwrap().damage_bonus, 2);
        assert_eq!(debuff_def("meal_guard").unwrap().guard_bonus, 2);
        assert_eq!(debuff_def("meal_swift").unwrap().move_mult, 1.1);
        assert_eq!(debuff_def("meal_fervor").unwrap().attack_mult, 1.1);
        assert_eq!(debuff_def("meal_depth").unwrap().max_mana_mult, 1.2);
        assert_eq!(debuff_def("meal_flow").unwrap().mana_regen_mult, 1.5);
        assert_eq!(debuff_def("meal_insight").unwrap().xp_mult, 1.1);
        assert!(!debuff_def("wet").unwrap().lasting);
    }

    #[test]
    fn the_shipped_debuffs_parse_with_defaults() {
        let poison = debuff_def("food_poisoning").unwrap();
        assert_eq!((poison.chance, poison.dps), (70, 0));
        assert_eq!(poison.drain_mult, 4.0);
        assert!(poison.blocks_regen && poison.move_mult < 1.0);
        let wet = debuff_def(crate::game_state::WET_DEBUFF_ID).unwrap();
        assert_eq!((wet.chance, wet.duration_secs), (100, 450));
        assert!(wet.move_mult < 1.0 && wet.dps == 0 && !wet.blocks_regen);
        assert!(wet.armor_weight_mult > 1.0);
        assert_eq!(poison.armor_weight_mult, 1.0);
        let bleed = debuff_def("bleed").unwrap();
        assert_eq!((bleed.dps, bleed.duration_secs), (1, 8));
        assert_eq!(
            (
                bleed.move_mult,
                bleed.attack_mult,
                bleed.carry_mult,
                bleed.drain_mult
            ),
            (1.0, 1.0, 1.0, 1.0)
        );
    }
}
