//! Item definitions from `data/items.json`, mirroring the server's
//! `item_defs.rs`. Lets the agent work out what "use this item" means —
//! equip it, take it off, or drink it. Embedded at compile time like the
//! rest of the game data, so no runtime path to `data/` is needed.

use std::collections::HashMap;
use std::sync::OnceLock;

use onlinerpg_shared::inventory::EquipSlot;
use serde::Deserialize;

#[derive(Deserialize)]
pub struct ItemDef {
    pub name: String,
    #[serde(rename = "basePrice")]
    pub base_price: Option<i64>,
    #[serde(rename = "equipSlot")]
    pub equip_slot: Option<EquipSlot>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(rename = "weaponType", default)]
    pub weapon_type: Option<String>,
    #[serde(rename = "armorType", default)]
    pub armor_type: Option<String>,
    pub hands: Option<u8>,
    #[serde(default)]
    pub untradeable: bool,
    /// Usable straight from the bag — the items.csv flag, which the server
    /// validates against its `use_effect` dispatch at boot.
    #[serde(default)]
    pub consumable: bool,
    #[serde(rename = "worldModel", default)]
    pub world_model: Option<String>,
    #[serde(default)]
    pub nutrition: Option<u32>,
    #[serde(rename = "useDebuff", default)]
    pub use_debuff: Option<String>,
    #[serde(rename = "grillsInto", default)]
    pub grills_into: Option<String>,
    #[serde(default)]
    pub weight: f32,
    #[serde(default)]
    pub range: Option<f32>,
    #[serde(rename = "attackIntervalMs", default)]
    pub attack_interval_ms: Option<u64>,
    /// On a weapon, the ammo it fires; on ammo, the weapons it fits.
    #[serde(rename = "ammoKind", default)]
    pub ammo_kind: Option<String>,
    #[serde(default)]
    pub dice: Option<String>,
    #[serde(default)]
    effects: Option<String>,
}

impl ItemDef {
    pub fn is_consumable(&self) -> bool {
        self.consumable
    }

    pub fn carry_bonus_kg(&self) -> u32 {
        self.effects
            .iter()
            .flat_map(|effects| effects.split(';'))
            .filter_map(onlinerpg_shared::inventory::carry_bonus_token)
            .map(u32::from)
            .sum()
    }

    fn has_effect(&self, name: &str) -> bool {
        self.effects
            .iter()
            .flat_map(|effects| effects.split(';'))
            .any(|token| token == name)
    }

    /// A blindfold: worn, nothing past arm's reach can be struck without
    /// telepathy.
    pub fn covers_eyes(&self) -> bool {
        self.has_effect("blindfold")
    }

    /// Worn, lets any teleport scroll go to a bookmark.
    pub fn controls_teleport(&self) -> bool {
        self.has_effect("teleportcontrol")
    }

    pub fn is_two_handed(&self) -> bool {
        self.hands.unwrap_or(1) >= 2
    }

    pub fn is_teleport_scroll(&self) -> bool {
        matches!(
            self.category.as_deref(),
            Some("return_scroll" | "estate_return_scroll" | "teleport_scroll")
        )
    }

    /// Food an inn maid can set on a table (the server's `meal::is_servable`).
    pub fn is_dish(&self, id: &str) -> bool {
        onlinerpg_shared::meal::is_servable(
            id,
            self.category.as_deref(),
            self.world_model.as_deref(),
            self.nutrition,
            self.use_debuff.as_deref(),
        )
    }

    /// What `/play_music` requires the performer to carry.
    pub fn is_instrument(&self) -> bool {
        self.category.as_deref() == Some("instrument")
    }

    /// Using it sets a tip hat down or picks it back up (server's toggle).
    pub fn is_tip_hat(&self) -> bool {
        self.category.as_deref() == Some("tip_hat")
    }

    /// A dungeon floor key (doc/DUNGEON_REWARD.md): worth grabbing on sight.
    pub fn is_dungeon_key(&self) -> bool {
        self.category.as_deref() == Some("dungeon_key")
    }

    pub fn is_ammo(&self) -> bool {
        self.category.as_deref() == Some("ammo")
    }

    pub fn is_healing_potion(&self) -> bool {
        self.category.as_deref() == Some("healing_potion")
    }

    pub fn max_heal(&self) -> Option<u32> {
        if !self.is_healing_potion() {
            return None;
        }
        let dice = self.dice.as_deref()?;
        let (count, sides) = dice.split_once('d')?;
        let count: u32 = count.parse().ok()?;
        let sides: u32 = sides.parse().ok()?;
        count.checked_mul(sides)
    }
}

fn defs() -> &'static HashMap<String, ItemDef> {
    static CACHE: OnceLock<HashMap<String, ItemDef>> = OnceLock::new();
    CACHE.get_or_init(|| {
        serde_json::from_str(include_str!("../../data/items.json")).unwrap_or_default()
    })
}

pub fn all_ids() -> Vec<&'static str> {
    defs().keys().map(String::as_str).collect()
}

pub fn get(item_def_id: &str) -> Option<&'static ItemDef> {
    defs().get(item_def_id)
}

/// Ids of every kind `asked` names, an exact match alone, as a pawnshop filter.
pub fn kinds_named(asked: &str) -> Vec<String> {
    let wanted = asked.to_lowercase();
    let mut found = Vec::new();
    for (id, def) in defs() {
        let name = def.name.to_lowercase();
        if *id == wanted || name == wanted {
            return vec![id.clone()];
        }
        if id.contains(&wanted) || name.contains(&wanted) {
            found.push(id.clone());
        }
    }
    found.sort_unstable();
    found.truncate(onlinerpg_shared::pawnshop::PAWN_FILTER_MAX);
    found
}

/// Everything an inn maid may set on a table.
fn dish_ids() -> &'static [&'static str] {
    static DISHES: OnceLock<Vec<&'static str>> = OnceLock::new();
    DISHES.get_or_init(|| {
        let mut ids: Vec<&str> = defs()
            .iter()
            .filter(|(id, d)| d.is_dish(id))
            .map(|(id, _)| id.as_str())
            .collect();
        ids.sort_unstable();
        ids
    })
}

/// A meal buff's subject and what it gives, by debuff id.
pub fn meal_buff(debuff: &str) -> Option<(&'static str, &'static str)> {
    Some(match debuff {
        "meal_insight" => ("Sage's Insight gives", "5% more XP from kills"),
        "meal_hunt" => ("Hunter's Roast gives", "+1 weapon damage"),
        "meal_guard" => ("Ironpot Stew gives", "+1 guard"),
        "meal_swift" => ("Swiftfoot Curry gives", "+10% movement speed"),
        "meal_fervor" => ("Firepepper Skewers give", "+10% attack speed"),
        "meal_depth" => ("Moonberry Tart gives", "+20% max mana"),
        "meal_flow" => (
            "Honey Herb Porridge gives",
            "+50% natural mana regeneration",
        ),
        _ => return None,
    })
}

/// The inn specials with what each one gives.
pub fn specials_menu() -> String {
    dish_ids()
        .iter()
        .filter(|id| onlinerpg_shared::meal::is_inn_special(id))
        .map(|id| {
            let effect = get(id)
                .and_then(|d| d.use_debuff.as_deref())
                .and_then(meal_buff)
                .map_or(String::new(), |(_, effect)| format!(" ({effect})"));
            format!("{id}{effect}")
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn menu_line() -> String {
    dish_ids().join(", ")
}

/// The dish id an LLM named — by id or display name — among servable food.
pub fn resolve_dish(asked: &str) -> Option<&'static str> {
    match asked.trim() {
        "현자의 정식" => Some(onlinerpg_shared::meal::SAGES_BANQUET),
        "사냥꾼의 구이" | "사냥꾼의 로스트" | "Hunter’s Roast" => {
            Some(onlinerpg_shared::meal::HUNTERS_ROAST)
        }
        "무쇠솥 스튜" => Some("ironpot_stew"),
        "날랜발 카레" => Some("swiftfoot_curry"),
        "불고추 꼬치" => Some("firepepper_skewers"),
        "달딸기 타르트" => Some("moonberry_tart"),
        "꿀 약초죽" => Some("honey_herb_porridge"),
        name => resolve_named(dish_ids(), name),
    }
}

/// Pick the item the agent meant out of a candidate list — what it carries,
/// or what lies in front of it. An exact def id or display name wins; failing
/// that, the first candidate whose id or name contains the request, so an
/// agent that says "torch" while holding a worn_torch means that one. Never
/// names something outside the list.
pub fn resolve_named<'a>(candidates: &[&'a str], asked: &str) -> Option<&'a str> {
    let exact = |id: &str| {
        id.eq_ignore_ascii_case(asked)
            || get(id).is_some_and(|d| d.name.eq_ignore_ascii_case(asked))
    };
    if let Some(id) = candidates.iter().find(|id| exact(id)).copied() {
        return Some(id);
    }
    let asked = asked.to_lowercase();
    candidates
        .iter()
        .find(|id| {
            id.to_lowercase().contains(&asked)
                || get(id).is_some_and(|d| d.name.to_lowercase().contains(&asked))
        })
        .copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banquet_orders_resolve_in_both_languages() {
        for name in ["현자의 정식", "Sage's Banquet", "sages_banquet"] {
            assert_eq!(resolve_dish(name), Some("sages_banquet"));
        }
        assert!(menu_line().contains("sages_banquet"));
        for name in ["사냥꾼의 구이", "Hunter's Roast", "hunters_roast"] {
            assert_eq!(resolve_dish(name), Some("hunters_roast"));
        }
    }

    #[test]
    fn torch_is_off_hand_gear_not_a_consumable() {
        let def = get("torch").expect("torch is defined");
        assert_eq!(def.equip_slot, Some(EquipSlot::OffHand));
        assert!(!def.is_consumable());
    }

    #[test]
    fn potions_are_consumable() {
        let def = get("healing_potion").expect("healing potion is defined");
        assert!(def.is_consumable());
        assert!(def.equip_slot.is_none());
        assert_eq!(def.max_heal(), Some(24));
        assert_eq!(
            get("greater_healing_potion").and_then(ItemDef::max_heal),
            Some(48)
        );
        assert_eq!(
            get("supreme_healing_potion").and_then(ItemDef::max_heal),
            Some(96)
        );
    }

    /// The hand-kept category list this flag replaced had drifted — it
    /// missed coin_catch. The data flag covers it.
    #[test]
    fn coin_catches_are_consumable() {
        let def = get("sunken_coin_pouch").expect("coin pouch is defined");
        assert!(def.is_consumable());
    }

    #[test]
    fn carried_lookup_prefers_an_exact_match() {
        let bag = ["torch", "worn_torch"];
        assert_eq!(resolve_named(&bag, "torch"), Some("torch"));
        assert_eq!(resolve_named(&bag, "Torch"), Some("torch"));
        assert_eq!(resolve_named(&bag, "worn_torch"), Some("worn_torch"));
    }

    /// A starter character carries a worn_torch, not a torch — asking for
    /// "torch" must find the one it actually has.
    #[test]
    fn carried_lookup_falls_back_to_what_is_held() {
        let bag = ["worn_torch", "healing_potion"];
        assert_eq!(resolve_named(&bag, "torch"), Some("worn_torch"));
        assert_eq!(
            resolve_named(&bag, "Healing Potion"),
            Some("healing_potion")
        );
    }

    #[test]
    fn carried_lookup_never_invents_an_item() {
        assert!(resolve_named(&["worn_torch"], "iron_sword").is_none());
        assert!(resolve_named(&[], "torch").is_none());
    }
}
