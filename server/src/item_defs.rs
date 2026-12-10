use onlinerpg_shared::inventory::EquipSlot;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use tracing::info;

/// Chest roll chance for items whose home tier is below the dungeon's
/// (doc/ITEM_TIERS.md "하위 티어 이월템").
const CHEST_CARRYOVER_CHANCE: f32 = 0.10;

/// One token of the items.csv `effects` column. Special effects live here
/// rather than in a column apiece; dense core stats (`guard`) keep theirs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemEffect {
    /// CHA bonus, added to the base attribute wherever CHA is read
    /// (haggling bands, doc/ITEM_TIERS.md).
    Cha(i32),
    /// INT bonus. No rule reads INT yet; the stats panel shows it.
    Int(i32),
    /// Hides the wearer from players and monsters until they attack
    /// (doc/INVISIBILITY.md).
    Invisibility,
    /// Lights the wearer's surroundings; drawn by clients only.
    Light,
    /// Max HP bonus per character level (doc/TIER5_FIELD_RAID.md).
    MaxHpPerLevel(u32),
    CriticalChance(u8),
    /// Carry limit bonus in kg while equipped.
    CarryCapacity(u8),
    /// Slows satiation drain while equipped (doc/HUNGER.md).
    Sustenance,
    /// Lets a teleport scroll go to a bookmark (doc/TELEPORTATION.md).
    TeleportControl,
    /// Turns Medusa's gaze back on her while its bearer faces her
    /// (doc/STONE_GARDEN.md 거울 방패).
    GazeReflect,
    /// A blindfold: no gaze or stare finds the eyes, and without telepathy
    /// nothing past arm's reach can be struck.
    CoversEyes,
    /// Added to the wearer's attack rolls.
    Hit(i32),
    /// Food that teaches telepathy to whoever eats it.
    Telepathy,
    /// Served by a maid, starts the soup buff that wins back death loss for
    /// up to this many minutes, 1% each (doc/INN_RECOVERY.md).
    SoupRecovery(u32),
}

impl ItemEffect {
    fn parse(token: &str) -> Option<Self> {
        if let Some(amount) = token
            .strip_prefix("crit+")
            .and_then(|s| s.strip_suffix('%'))
        {
            return amount
                .parse::<u8>()
                .ok()
                .filter(|n| *n <= 100)
                .map(ItemEffect::CriticalChance);
        }
        if let Some(kg) = onlinerpg_shared::inventory::carry_bonus_token(token) {
            return Some(ItemEffect::CarryCapacity(kg));
        }
        if let Some(amount) = token.strip_prefix("cha") {
            return amount.parse().ok().map(ItemEffect::Cha);
        }
        if let Some(amount) = token.strip_prefix("hit") {
            return amount.parse().ok().map(ItemEffect::Hit);
        }
        if token == "souprecovery" {
            return Some(ItemEffect::SoupRecovery(
                onlinerpg_shared::xp::SOUP_RECOVERY_MINUTES,
            ));
        }
        if let Some(minutes) = token.strip_prefix("souprecovery:") {
            return minutes
                .parse()
                .ok()
                .filter(|m| (1..=100).contains(m))
                .map(ItemEffect::SoupRecovery);
        }
        if let Some(amount) = token.strip_prefix("int") {
            return amount.parse().ok().map(ItemEffect::Int);
        }
        if let Some(amount) = token
            .strip_prefix("maxhp+")
            .and_then(|rest| rest.strip_suffix("/lv"))
        {
            return amount.parse().ok().map(ItemEffect::MaxHpPerLevel);
        }
        match token {
            "sustenance" => Some(ItemEffect::Sustenance),
            "light" => Some(ItemEffect::Light),
            "invisibility" => Some(ItemEffect::Invisibility),
            "teleportcontrol" => Some(ItemEffect::TeleportControl),
            "gazereflect" => Some(ItemEffect::GazeReflect),
            "blindfold" => Some(ItemEffect::CoversEyes),
            "telepathy" => Some(ItemEffect::Telepathy),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeaponType {
    Sword,
    GreatSword,
    Dagger,
    Axe,
    Staff,
    Spear,
    Mace,
    Club,
    Bow,
    Crossbow,
    Torch,
    Pickaxe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArmorType {
    Shield,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthenticatedUseAction {
    EstateStorage,
    EstateFence,
    LandClaim,
    EstateReturn,
    FamilyReturn,
    MaidReturn,
    EstateDefense,
}

impl AuthenticatedUseAction {
    /// The return scrolls that land on an estate.
    pub fn returns_to_estate(action: Option<Self>) -> bool {
        matches!(
            action,
            Some(Self::EstateReturn | Self::FamilyReturn | Self::MaidReturn)
        )
    }
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct ItemDefinition {
    pub id: String,
    pub name: String,
    pub description: String,
    pub weight: f32,
    #[serde(rename = "equipSlot")]
    pub equip_slot: Option<EquipSlot>,
    #[serde(default)]
    pub stackable: bool,
    #[serde(rename = "worldModel")]
    pub world_model: Option<String>,
    /// Item kind that decides how `dice` is interpreted ("weapon" → damage,
    /// "consumable" → healing) plus broad classification (armor, accessory,
    /// currency).
    #[serde(default)]
    pub category: Option<String>,
    #[serde(rename = "weaponType", default)]
    pub weapon_type: Option<WeaponType>,
    #[serde(rename = "armorType", default)]
    pub armor_type: Option<ArmorType>,
    /// Dice notation whose meaning depends on `category`.
    #[serde(default)]
    pub dice: Option<String>,
    #[serde(default)]
    pub material: Option<String>,
    /// Base price in the smallest currency unit. Items without a price
    /// cannot be bought or sold.
    #[serde(rename = "basePrice")]
    pub base_price: Option<i64>,
    /// Guard (AC) bonus granted while this item is equipped. Summed across all
    /// equipped items and added to the wearer's base guard when attacked.
    #[serde(default)]
    pub guard: Option<i32>,
    /// Special effects granted while equipped. Resolved into `effects` at
    /// load; an unknown token fails the boot.
    #[serde(
        rename = "effects",
        default,
        deserialize_with = "crate::semicolon_list::deserialize"
    )]
    effect_tokens: Vec<String>,
    #[serde(skip)]
    effects: Vec<ItemEffect>,
    /// Fish rarity 1–5 controls fight difficulty; flotsam uses 0.
    #[serde(rename = "rarityTier", default)]
    pub rarity_tier: Option<u32>,
    /// Relative weight within the fish or flotsam catch pool.
    #[serde(rename = "catchWeight", default)]
    pub catch_weight: Option<u32>,

    /// Fish only — dice notation for rolled length in centimeters.
    #[serde(rename = "sizeDice", default)]
    pub size_dice: Option<String>,
    /// Fish only — rolled length at or above this is a trophy catch.
    #[serde(rename = "trophyCm", default)]
    pub trophy_cm: Option<u32>,
    /// Equipment only — the dungeon `chestTier` (dungeons.csv) this drops at.
    /// Opt-in: absent means never in any chest pool (doc/ITEM_TIERS.md).
    #[serde(rename = "chestTier", default)]
    pub chest_tier: Option<u8>,
    /// Per-chest-open roll chance at the item's home tier. Absent = 0
    /// (signature drops are guaranteed via dungeons.csv `chestDrops` instead).
    #[serde(rename = "chestChance", default)]
    pub chest_chance: Option<f32>,
    /// Usable from the bag. The clients read this flag; `load()` fails the
    /// boot if it ever disagrees with the `use_effect` dispatch.
    #[serde(default)]
    pub consumable: bool,
    #[serde(rename = "useAction", default)]
    pub authenticated_use_action: Option<AuthenticatedUseAction>,
    /// Satiation restored when eaten (doc/HUNGER.md). Present on food and fish.
    #[serde(default)]
    pub nutrition: Option<u32>,
    /// Fish only — the item def this grills into at a campfire.
    #[serde(rename = "grillsInto", default)]
    pub grills_into: Option<String>,
    /// Debuff id rolled when eaten (raw fish → food poisoning, doc/DEBUFF.md).
    #[serde(rename = "useDebuff", default)]
    pub use_debuff: Option<String>,
    /// Drinks only — how many units count toward the tipsy/drunk/wasted
    /// stages (doc/DEBUFF.md 취기). Absent or 0: no effect.
    #[serde(default)]
    pub alcohol: Option<u32>,
    /// Blocks player-to-player trading (doc/TRADE.md).
    #[serde(default)]
    pub untradeable: bool,
    /// Cape only — the cloth colour of the procedural sheet. Its presence is
    /// what makes a back-slot item a cape (doc/CAPE_CUSTOMIZATION.md).
    #[serde(rename = "capeColor", default)]
    pub cape_color: Option<String>,
    /// Phoenix talisman only — max-HP percentage restored by a revive.
    #[serde(rename = "reviveHpPercent", default)]
    pub revive_hp_percent: Option<u32>,
    /// Weapon reach in meters. Absent means melee reach (shared `reach`).
    #[serde(default)]
    pub range: Option<f32>,
    /// Swing interval; absent keeps `player_attack_interval`.
    #[serde(rename = "attackIntervalMs", default)]
    attack_interval_ms: Option<u64>,
    /// Ability whose modifier drives a ranged weapon's hit and damage rolls
    /// instead of STR.
    #[serde(rename = "rangedAbility", default)]
    ranged_ability: Option<String>,
    /// Hands the weapon occupies. Absent = 1; 2 locks the off-hand slot.
    #[serde(default)]
    pub hands: Option<u8>,
    /// What a ranged weapon spends, and what a piece of ammunition feeds.
    /// Both sides name the same kind ("arrow"), so a crossbow can want bolts
    /// without either knowing about the other. Absent on a weapon means it
    /// costs nothing to fire.
    #[serde(rename = "ammoKind", default)]
    pub ammo_kind: Option<String>,
}

/// The attribute a weapon's attack and damage bonus is read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ability {
    Str,
    Dex,
    Con,
    Int,
    Wis,
    Cha,
}

impl Ability {
    fn parse(token: &str) -> Option<Self> {
        match token {
            "str" => Some(Ability::Str),
            "dex" => Some(Ability::Dex),
            "con" => Some(Ability::Con),
            "int" => Some(Ability::Int),
            "wis" => Some(Ability::Wis),
            "cha" => Some(Ability::Cha),
            _ => None,
        }
    }

    pub fn score(&self, attrs: &onlinerpg_shared::character::CharacterAttributes) -> u8 {
        match self {
            Ability::Str => attrs.r#str,
            Ability::Dex => attrs.dex,
            Ability::Con => attrs.con,
            Ability::Int => attrs.int,
            Ability::Wis => attrs.wis,
            Ability::Cha => attrs.cha,
        }
    }
}

/// Eating food or fish: what it feeds, whether it grills first, and what
/// it may inflict (doc/HUNGER.md, doc/DEBUFF.md).
#[derive(Debug, Clone, PartialEq)]
pub struct EatEffect {
    pub nutrition: u32,
    pub raw_fish: bool,
    pub debuff: Option<String>,
    pub alcohol: Option<u32>,
    /// Learned for good by eating it.
    pub teaches: Option<onlinerpg_shared::skills::SkillId>,
}

/// The effect produced by consuming a usable item via `use_item`, decided by
/// the item's `category`. One place to extend when a new consumable lands.
pub enum UseEffect {
    /// Board or leave the mount this item carries.
    ToggleMount(onlinerpg_shared::mount::MountKind),
    /// Call or dismiss the companion pet this item is (doc/PETS.md).
    TogglePet(onlinerpg_shared::pet::PetKind),
    /// Restore HP by rolling the given dice notation.
    Heal(String),
    /// Restore satiation and regenerate HP from nutrition; `debuff` is
    /// rolled afterwards. Raw fish grills instead near a campfire.
    Eat(EatEffect),
    /// Light a campfire near the user.
    PlaceCampfire,
    /// Teleport the user back to the town spawn point.
    TeleportTown,
    TeleportRandom,
    /// Add +1 enchantment to the wielded weapon (NetHack style).
    EnchantWeapon,
    /// Add +1 enchantment to one random worn armor piece.
    EnchantArmor,
    /// Ask every party member to teleport to the reader's side.
    SummonParty,
    /// Open a fished-up coin pouch: roll the given dice for its copper.
    OpenCoinPouch(String),
    /// Set a tip hat down in front of the user, or pick theirs back up.
    ToggleTipHat,
    /// Lay the user's stall out in front of them, or fold it back up.
    ToggleStall,
    /// Ask the client to open the colour picker. Consumes nothing — the
    /// chosen colour comes back as `DyeCape`.
    PromptCapeDye,
    /// Ask the client to open the image picker. Consumes nothing — the
    /// uploaded picture's hash comes back as `ApplyCapeTexture`.
    PromptCapeTexture,
    /// Bring a defeated user back where they fell with this percentage of
    /// their max HP (phoenix talisman).
    ReviveInPlace(u32),
    /// Open placement mode for one of the fixed house scrolls.
    PlaceHouse,
}

impl ItemDefinition {
    pub fn effects(&self) -> &[ItemEffect] {
        &self.effects
    }

    /// The soup buff's length in minutes, for a soup.
    pub fn soup_minutes(&self) -> Option<u32> {
        self.effects.iter().find_map(|effect| match effect {
            ItemEffect::SoupRecovery(minutes) => Some(*minutes),
            _ => None,
        })
    }

    pub fn has_sustenance(&self) -> bool {
        self.effects.contains(&ItemEffect::Sustenance)
    }

    pub fn has_invisibility(&self) -> bool {
        self.effects.contains(&ItemEffect::Invisibility)
    }

    pub fn max_hp_per_level(&self) -> u32 {
        self.effects
            .iter()
            .map(|effect| match effect {
                ItemEffect::MaxHpPerLevel(amount) => *amount,
                _ => 0,
            })
            .sum()
    }

    pub fn carry_bonus_kg(&self) -> u32 {
        self.effects
            .iter()
            .map(|effect| match effect {
                ItemEffect::CarryCapacity(kg) => u32::from(*kg),
                _ => 0,
            })
            .sum()
    }

    pub fn is_weapon(&self) -> bool {
        self.category.as_deref() == Some("weapon")
    }

    /// Worn protection — what an enchant-armor scroll can target.
    pub fn is_armor(&self) -> bool {
        self.category.as_deref() == Some("armor")
    }

    /// Main-hand tool that enables casting (`ClientMessage::FishingCast`).
    /// Not a weapon: no damage dice, so attacking with it rod-in-hand uses
    /// the bare-handed path.
    pub fn is_fishing_rod(&self) -> bool {
        self.category.as_deref() == Some("fishing_rod")
    }

    pub fn is_fish(&self) -> bool {
        self.category.as_deref() == Some("fish")
    }

    pub fn is_worthless_junk(&self) -> bool {
        self.base_price.is_none() && self.category.as_deref() == Some("junk")
    }

    /// A back-slot item that renders as the procedural cloth sheet, and so
    /// can be dyed.
    pub fn is_cape(&self) -> bool {
        self.cape_color.is_some()
    }

    /// What `/play_music` requires the performer to carry.
    pub fn is_instrument(&self) -> bool {
        self.category.as_deref() == Some("instrument")
    }

    /// A catch that lands in the bag sealed and pays out coins when opened
    /// (`use_item`). Its `dice` column is the copper roll (the
    /// category-decides-meaning pattern: weapon → damage, potion → heal,
    /// coin_catch → gold). Production code dispatches through
    /// `use_effect`; the tests keep this named predicate for the economy
    /// guardrail.
    #[cfg(test)]
    pub fn is_coin_catch(&self) -> bool {
        self.category.as_deref() == Some("coin_catch")
    }

    /// Only fish become trophies, from the trophy roll or the size threshold.
    pub fn trophy_at(&self, size_cm: u16, trophy_roll: bool) -> bool {
        self.is_fish()
            && (trophy_roll
                || self
                    .trophy_cm
                    .is_some_and(|threshold| u32::from(size_cm) >= threshold))
    }

    /// Damage dice if this item is a weapon, else `None`.
    pub fn damage_dice(&self) -> Option<&str> {
        if self.is_weapon() {
            self.dice.as_deref()
        } else {
            None
        }
    }

    pub fn weapon_attack_interval_ms(&self) -> Option<u64> {
        self.attack_interval_ms
            .filter(|ms| self.is_weapon() && *ms > 0)
    }

    /// Reach in meters if this weapon declares one, else `None` (melee).
    pub fn weapon_range(&self) -> Option<f32> {
        if self.is_weapon() {
            self.range.filter(|r| r.is_finite() && *r > 0.0)
        } else {
            None
        }
    }

    /// The ability a ranged weapon rolls with; `None` for melee weapons, which
    /// keep STR. An unknown token fails the boot in `load()`.
    pub fn ranged_ability(&self) -> Option<Ability> {
        if self.is_weapon() {
            self.ranged_ability.as_deref().and_then(Ability::parse)
        } else {
            None
        }
    }

    /// The ability the hit and damage bonus read: the ranged one declared,
    /// DEX for a dagger, STR otherwise.
    pub fn attack_ability(&self) -> Ability {
        self.ranged_ability().unwrap_or(match self.weapon_type {
            Some(WeaponType::Dagger) => Ability::Dex,
            _ => Ability::Str,
        })
    }

    /// Occupies both hands, so the off-hand slot must stay empty.
    pub fn is_two_handed(&self) -> bool {
        self.hands.unwrap_or(1) >= 2
    }

    pub fn is_ammo(&self) -> bool {
        self.category.as_deref() == Some("ammo")
    }

    /// Mean roll of this item's `dice`, for ranking ammunition. Ranked from
    /// the dice rather than a tier column so the order can never disagree
    /// with the damage it stands for.
    pub fn average_damage(&self) -> f32 {
        let Some(dice) = self.dice.as_deref() else {
            return 0.0;
        };
        let (count, sides) = dice.split_once('d').unwrap_or(("1", "6"));
        let count: f32 = count.parse().unwrap_or(1.0);
        let sides: f32 = sides.parse().unwrap_or(6.0);
        count * (sides + 1.0) / 2.0
    }

    /// The effect of using this item from the bag, or `None` if it isn't a
    /// consumable.
    pub fn use_effect(&self) -> Option<UseEffect> {
        match self.category.as_deref()? {
            "healing_potion" => self.dice.clone().map(UseEffect::Heal),
            "fish" => Some(UseEffect::Eat(EatEffect {
                nutrition: self
                    .nutrition
                    .unwrap_or(onlinerpg_shared::hunger::RAW_FISH_NUTRITION),
                raw_fish: true,
                debuff: self.use_debuff.clone(),
                alcohol: None,
                teaches: None,
            })),
            "food" | "drink" => self.nutrition.map(|nutrition| {
                UseEffect::Eat(EatEffect {
                    nutrition,
                    raw_fish: false,
                    debuff: self.use_debuff.clone(),
                    alcohol: self.alcohol,
                    teaches: self
                        .effects
                        .contains(&ItemEffect::Telepathy)
                        .then_some(onlinerpg_shared::skills::SkillId::Telepathy),
                })
            }),
            "campfire_kit" => Some(UseEffect::PlaceCampfire),
            "return_scroll" => Some(UseEffect::TeleportTown),
            "teleport_scroll" => Some(UseEffect::TeleportRandom),
            "enchant_scroll" => Some(UseEffect::EnchantWeapon),
            "enchant_armor_scroll" => Some(UseEffect::EnchantArmor),
            "party_summon_scroll" => Some(UseEffect::SummonParty),
            "coin_catch" => self.dice.clone().map(UseEffect::OpenCoinPouch),
            "tip_hat" => Some(UseEffect::ToggleTipHat),
            "peddler_stall" => Some(UseEffect::ToggleStall),
            "cape_dye" => Some(UseEffect::PromptCapeDye),
            "cape_texture" => Some(UseEffect::PromptCapeTexture),
            "phoenix_talisman" => self.revive_hp_percent.map(UseEffect::ReviveInPlace),
            "house_scroll" => Some(UseEffect::PlaceHouse),
            "pet" => {
                onlinerpg_shared::pet::PetKind::from_item_id(&self.id).map(UseEffect::TogglePet)
            }
            category => onlinerpg_shared::mount::MountKind::from_item_id(category)
                .map(UseEffect::ToggleMount),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ItemDefs {
    defs: Arc<HashMap<String, ItemDefinition>>,
    /// Precomputed at load — defs are immutable, and bites roll every ~5-12 s
    /// per angler.
    catch_table: Arc<Vec<crate::game_state::fishing::CatchCandidate>>,
}

/// Process-wide shared instance; `load()` remains for isolated tests.
pub fn item_defs() -> &'static ItemDefs {
    static DEFS: OnceLock<ItemDefs> = OnceLock::new();
    DEFS.get_or_init(ItemDefs::load)
}

impl ItemDefs {
    pub fn load() -> Self {
        let data = include_str!("../../data/items.json");
        let mut defs: HashMap<String, ItemDefinition> =
            serde_json::from_str(data).expect("Failed to parse items.json");

        if let Some(deed) = defs.get_mut("land_deed") {
            deed.description = deed.description.replace(
                "{{landClaimMinLevel}}",
                &onlinerpg_shared::land::LAND_CLAIM_MIN_LEVEL.to_string(),
            );
        }

        for storage in onlinerpg_shared::estate_storage::estate_storage_defs().values() {
            let item = defs.get(&storage.id).unwrap_or_else(|| {
                panic!("estate storage '{}' has no item definition", storage.id)
            });
            assert_eq!(
                item.category.as_deref(),
                Some("furniture"),
                "estate storage '{}' must be furniture",
                storage.id
            );
            assert!(
                item.consumable,
                "estate storage '{}' must be usable from the bag",
                storage.id
            );
            assert_eq!(
                item.authenticated_use_action,
                Some(AuthenticatedUseAction::EstateStorage),
                "estate storage '{}' must use the estate_storage action",
                storage.id
            );
        }

        // A typo in `effects` would silently strip an item's whole point, so
        // resolve the tokens up front and fail the boot on an unknown one.
        for def in defs.values_mut() {
            let effects: Vec<_> = def
                .effect_tokens
                .iter()
                .map(|token| {
                    ItemEffect::parse(token)
                        .unwrap_or_else(|| panic!("item '{}': unknown effect '{token}'", def.id))
                })
                .collect();
            def.effects = effects;
        }

        for def in defs.values() {
            if let Some(id) = &def.use_debuff {
                crate::debuff_defs::assert_debuff_exists(id, &format!("item '{}'", def.id));
            }
        }

        // A chestTier opt-in on a non-equippable or a fishing rod (bought
        // tool, doc/FISHING.md) is a data error — fail the boot, don't
        // silently filter it out of every chest.
        for def in defs.values() {
            assert!(
                def.chest_tier.is_none() || (def.equip_slot.is_some() && !def.is_fishing_rod()),
                "item '{}' has a chestTier but is not chest-eligible equipment",
                def.id
            );
            let authenticated_use = def.authenticated_use_action.is_some();
            assert!(
                def.consumable
                    == (def.use_effect().is_some()
                        || authenticated_use
                        || onlinerpg_shared::landscaping::is_landscaping_item(&def.id)),
                "item '{}': consumable flag out of step with its use handler",
                def.id
            );
            if def.authenticated_use_action == Some(AuthenticatedUseAction::EstateStorage) {
                assert!(
                    onlinerpg_shared::estate_storage::is_estate_storage_item(&def.id),
                    "item '{}': estate_storage action needs an estate storage definition",
                    def.id
                );
            }
            // `equip_item` moves a whole bag entry into the slot and equipped
            // rows save as quantity 1, so the rest of a stack would vanish.
            assert!(
                !(def.stackable && def.equip_slot.is_some()),
                "item '{}' is both stackable and equippable",
                def.id
            );
            // A typo would silently drop the shot back onto STR.
            assert!(
                def.ranged_ability.is_none() || def.ranged_ability().is_some(),
                "item '{}': unknown rangedAbility '{}'",
                def.id,
                def.ranged_ability.as_deref().unwrap_or_default()
            );
            assert!(
                def.hands.is_none_or(|hands| (1..=2).contains(&hands)),
                "item '{}': hands must be 1 or 2",
                def.id
            );
            // Ammunition is spent a unit at a time out of the bag and rolls
            // its own damage die, so a piece missing either is inert.
            assert!(
                !def.is_ammo() || (def.stackable && def.dice.is_some() && def.ammo_kind.is_some()),
                "item '{}': ammo must be stackable with dice and an ammoKind",
                def.id
            );
            assert_eq!(
                def.is_weapon(),
                def.weapon_type.is_some(),
                "item '{}': category weapon and weaponType must be set together",
                def.id
            );
            if def.armor_type == Some(ArmorType::Shield) {
                assert!(
                    def.is_armor() && def.equip_slot == Some(EquipSlot::OffHand),
                    "item '{}': armorType shield requires off-hand armor",
                    def.id
                );
            }
        }

        info!("Loaded {} item definitions", defs.len());
        for (id, def) in &defs {
            info!(
                "  {} - weight:{} equipSlot:{:?} stackable:{}",
                id, def.weight, def.equip_slot, def.stackable
            );
        }

        let mut catch_table: Vec<_> = defs
            .values()
            .filter_map(|def| {
                Some(crate::game_state::fishing::CatchCandidate {
                    item_def_id: def.id.clone(),
                    rarity: def.rarity_tier.unwrap_or(1),
                    catch_weight: def.catch_weight?,
                })
            })
            .collect();
        catch_table.sort_by(|a, b| a.item_def_id.cmp(&b.item_def_id));

        Self {
            defs: Arc::new(defs),
            catch_table: Arc::new(catch_table),
        }
    }

    pub fn get(&self, item_def_id: &str) -> Option<&ItemDefinition> {
        self.defs.get(item_def_id)
    }

    pub fn all(&self) -> impl Iterator<Item = &ItemDefinition> {
        self.defs.values()
    }

    pub fn item_def_id_for_weapon_ref(&self, weapon_ref: &str) -> Option<String> {
        if self.defs.contains_key(weapon_ref) {
            return Some(weapon_ref.to_string());
        }

        if let Some(item_id) = weapon_ref
            .strip_suffix(".glb")
            .filter(|item_id| self.defs.contains_key(*item_id))
        {
            return Some(item_id.to_string());
        }

        self.defs
            .values()
            .find(|def| def.world_model.as_deref() == Some(weapon_ref))
            .map(|def| def.id.clone())
    }

    pub fn damage_dice_for_weapon_model(&self, weapon_model: &str) -> Option<String> {
        self.item_def_id_for_weapon_ref(weapon_model)
            .and_then(|item_id| self.defs.get(&item_id))
            .and_then(|def| def.damage_dice().map(str::to_string))
    }

    /// The chest roll table for a dungeon tier: every opted-in item
    /// (`chestTier` set) at or below the tier, paired with its per-open roll
    /// chance — its own `chestChance` at its home tier, a flat carryover
    /// chance below it so missed pieces can still be filled in upstairs.
    /// Independent per-item rolls keep set-completion odds stable as the
    /// pool grows (doc/ITEM_TIERS.md). Sorted for determinism. `chestTier`
    /// is the sole membership predicate — `load` rejects opt-ins that are
    /// not chest-eligible equipment.
    pub fn chest_roll_table(&self, dungeon_tier: u8) -> Vec<(String, f32)> {
        let mut rows: Vec<(String, f32)> = self
            .defs
            .values()
            .filter_map(|def| {
                let tier = def.chest_tier?;
                let chance = if tier == dungeon_tier {
                    def.chest_chance.unwrap_or(0.0)
                } else if tier < dungeon_tier {
                    CHEST_CARRYOVER_CHANCE
                } else {
                    return None;
                };
                Some((def.id.clone(), chance))
            })
            .collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        rows
    }

    /// Final-floor chest loot: signature drops at 1.0, the dungeon's own
    /// `chestRolls`, then the rest of the tier roll table. Dungeon rolls keep
    /// a blank chestChance, so their zero-chance tier rows drop out here.
    pub fn dungeon_chest_chances(
        &self,
        entrance: &crate::dungeon_defs::DungeonEntranceDef,
    ) -> Vec<(String, f32)> {
        let signatures = entrance.chest_drops.iter().map(|id| (id.clone(), 1.0));
        let own_rolls = entrance.chest_rolls.iter().cloned();
        let tier_rolls = self
            .chest_roll_table(entrance.chest_tier)
            .into_iter()
            .filter(|(id, chance)| *chance > 0.0 && !entrance.chest_drops.contains(id));
        signatures.chain(own_rolls).chain(tier_rolls).collect()
    }

    pub fn weight(&self, item_def_id: &str) -> f32 {
        self.weight_with(item_def_id, 1.0)
    }

    /// Weight with the carrier's armour factor applied (doc/DEBUFF.md). Every
    /// weight that meets a carry cap goes through here, so a soaked total and
    /// the item being added to it are always measured the same way.
    pub fn weight_with(&self, item_def_id: &str, armor_mult: f32) -> f32 {
        match self.defs.get(item_def_id) {
            Some(def) if def.is_armor() => def.weight * armor_mult,
            Some(def) => def.weight,
            None => 1.0,
        }
    }

    pub fn stackable(&self, item_def_id: &str) -> bool {
        self.defs.get(item_def_id).is_some_and(|d| d.stackable)
    }

    /// Unknown ids count as untradeable: a def that isn't loaded can't be
    /// weighed or priced, so it has no business crossing between players.
    pub fn untradeable(&self, item_def_id: &str) -> bool {
        self.defs
            .get(item_def_id)
            .map(|d| d.untradeable)
            .unwrap_or(true)
    }

    /// All fish and flotsam with a `catchWeight`, sorted by item ID.
    pub fn catch_table(&self) -> &[crate::game_state::fishing::CatchCandidate] {
        &self.catch_table
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table_ids(defs: &ItemDefs, tier: u8) -> Vec<String> {
        defs.chest_roll_table(tier)
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    }

    #[test]
    fn helm_of_brilliance_grants_int_and_stays_out_of_chests() {
        let defs = ItemDefs::load();
        let helm = defs.get("helm_of_brilliance").expect("helm def");
        assert_eq!(helm.equip_slot, Some(EquipSlot::Head));
        assert_eq!(helm.effects, vec![ItemEffect::Int(1), ItemEffect::Light]);
        for tier in 1..=5 {
            assert!(!table_ids(&defs, tier).contains(&helm.id));
        }
    }

    #[test]
    fn miner_harness_raises_the_carry_limit_and_stays_out_of_chests() {
        let defs = ItemDefs::load();
        let harness = defs.get("miner_harness").unwrap();
        assert_eq!(harness.equip_slot, Some(EquipSlot::Belt));
        assert_eq!(harness.effects(), &[ItemEffect::CarryCapacity(30)]);
        assert!(!harness.untradeable);
        for tier in 1..=5 {
            assert!(!table_ids(&defs, tier).contains(&harness.id));
        }
    }

    #[test]
    fn rift_ring_grants_critical_chance_and_is_exchange_only() {
        let defs = ItemDefs::load();
        let ring = defs.get("rift_ring").unwrap();
        assert_eq!(ring.equip_slot, Some(EquipSlot::Ring));
        assert_eq!(ring.effects(), &[ItemEffect::CriticalChance(5)]);
        for tier in 1..=5 {
            assert!(!table_ids(&defs, tier).contains(&ring.id));
        }
        assert_eq!(ItemEffect::parse("crit+101%"), None);
        assert_eq!(ItemEffect::parse("crit+-5%"), None);
        assert_eq!(ItemEffect::parse("crit+5"), None);
    }

    #[test]
    fn earth_amulet_adds_max_hp_and_drops_only_from_the_bastion_chest() {
        let defs = ItemDefs::load();
        let amulet = defs.get("earth_amulet").expect("amulet def");
        assert_eq!(amulet.equip_slot, Some(EquipSlot::Neck));
        assert_eq!(amulet.effects, vec![ItemEffect::MaxHpPerLevel(1)]);
        let chances = |id: &str| -> HashMap<_, _> {
            let entrance = onlinerpg_shared::dungeon::entrance(id).unwrap();
            defs.dungeon_chest_chances(entrance).into_iter().collect()
        };
        assert_eq!(chances("sundered_bastion")["earth_amulet"], 0.1);
        assert!(!chances("shadow_guild").contains_key("earth_amulet"));
    }

    #[test]
    fn invisibility_cloak_is_an_untradeable_back_item_outside_chests() {
        let defs = ItemDefs::load();
        let cloak = defs.get("invisibility_cloak").expect("cloak def");
        assert_eq!(cloak.equip_slot, Some(EquipSlot::Back));
        assert!(cloak.has_invisibility());
        assert!(cloak.untradeable);
        assert!(cloak.cape_color.is_some());
        assert!((1..=5).all(|tier| defs
            .chest_roll_table(tier)
            .iter()
            .all(|(id, _)| id != "invisibility_cloak")));
    }

    /// The three ranged columns come off items.csv, and an empty `range`
    /// leaves a weapon melee — the backward-compatible default.
    #[test]
    fn ranged_columns_parse_and_default_to_melee() {
        let defs = ItemDefs::load();

        let bow = defs.get("bow").expect("bow item def");
        assert_eq!(bow.weapon_range(), Some(10.0));
        assert_eq!(bow.ranged_ability(), Some(Ability::Dex));
        assert!(bow.is_two_handed());

        let sword = defs.get("iron_sword").expect("iron_sword item def");
        assert_eq!(sword.weapon_range(), None);
        assert_eq!(sword.ranged_ability(), None);
        assert!(!sword.is_two_handed());
    }

    #[test]
    fn daggers_attack_on_dex_and_other_melee_weapons_on_str() {
        let defs = ItemDefs::load();
        for (id, ability) in [
            ("dagger", Ability::Dex),
            ("worn_dagger", Ability::Dex),
            ("cutthroat_dirk", Ability::Dex),
            ("shadowfang", Ability::Dex),
            ("iron_sword", Ability::Str),
            ("bow", Ability::Dex),
        ] {
            assert_eq!(defs.get(id).unwrap().attack_ability(), ability, "{id}");
        }
    }

    #[test]
    fn authenticated_item_use_is_data_driven() {
        let defs = ItemDefs::load();
        let description = &defs.get("land_deed").unwrap().description;
        assert!(description.contains(&format!(
            "Requires level {}.",
            onlinerpg_shared::land::LAND_CLAIM_MIN_LEVEL
        )));
        assert!(!description.contains("{{"));
        assert_eq!(
            defs.get("storage_chest").unwrap().authenticated_use_action,
            Some(AuthenticatedUseAction::EstateStorage)
        );
        assert_eq!(
            defs.get("wooden_fence").unwrap().authenticated_use_action,
            Some(AuthenticatedUseAction::EstateFence)
        );
        assert_eq!(
            defs.get("land_deed").unwrap().authenticated_use_action,
            Some(AuthenticatedUseAction::LandClaim)
        );
    }

    /// Pool membership and chances are laws derived from the defs, so adding
    /// an item can't stale this test. The doc/ITEM_TIERS.md placement is
    /// pinned only by the debut anchors, which move when the design does.
    #[test]
    fn chest_tiers_gate_endgame_loot_by_dungeon() {
        let defs = ItemDefs::load();
        let max_tier = defs.all().filter_map(|d| d.chest_tier).max().unwrap();

        for tier in 1..=max_tier {
            let mut expected: Vec<String> = defs
                .all()
                .filter(|def| def.chest_tier.is_some_and(|home| home <= tier))
                .map(|def| def.id.clone())
                .collect();
            expected.sort();
            assert_eq!(table_ids(&defs, tier), expected, "tier {tier} pool");

            for (id, chance) in defs.chest_roll_table(tier) {
                let def = defs.get(&id).unwrap();
                let want = if def.chest_tier == Some(tier) {
                    def.chest_chance.unwrap_or(0.0)
                } else {
                    CHEST_CARRYOVER_CHANCE
                };
                assert_eq!(chance, want, "{id} chance at tier {tier}");
            }
        }

        // Each set's core debuts one dungeon above its opener.
        let debut = |id: &str| defs.get(id).unwrap().chest_tier;
        assert_eq!(debut("leather_helmet"), Some(1));
        assert_eq!(debut("leather_armor"), Some(2));
        assert_eq!(debut("chain_mail"), Some(3));
        assert_eq!(debut("breastplate"), Some(4));
        assert_eq!(debut("ring_of_protection"), Some(5));
        assert_eq!(debut("gold_ring"), Some(3));
        assert_eq!(debut("wool_cape"), Some(3));
        // Accessories fill the low tiers' empty neck/ring lanes.
        assert_eq!(debut("silver_necklace"), Some(2));
        // Boss weapons are chest signatures; other weapons and consumables stay out.
        assert_eq!(debut("goblin_sword"), Some(1));
        assert_eq!(debut("iron_sword"), Some(2));
        assert_eq!(debut("steel_longsword"), Some(3));
        assert_eq!(debut("cutthroat_dirk"), Some(4));
        assert_eq!(debut("shadowfang"), Some(5));
        for id in ["small_sword", "healing_potion"] {
            assert_eq!(debut(id), None, "{id} must stay out of chest pools");
        }
    }

    /// The doc's farming target: completing a tier's new set pieces takes
    /// ~5 chest opens on average. Closed form for independent per-open
    /// rolls — E[all K collected] by inclusion–exclusion over geometrics.
    #[test]
    fn chest_chances_hit_five_run_completion() {
        let defs = ItemDefs::load();

        fn expected_opens_to_collect(chances: &[f32]) -> f64 {
            let k = chances.len() as u32;
            let mut expectation = 0.0;
            for mask in 1..(1u32 << k) {
                let mut miss_all = 1.0;
                for (i, &p) in chances.iter().enumerate() {
                    if mask & (1 << i) != 0 {
                        miss_all *= 1.0 - f64::from(p);
                    }
                }
                let sign = if mask.count_ones() % 2 == 1 {
                    1.0
                } else {
                    -1.0
                };
                expectation += sign / (1.0 - miss_all);
            }
            expectation
        }

        // Old Crypt (tier 1): signatures are guaranteed; the remaining set
        // pieces must land in ~5 runs.
        let t1: Vec<f32> = defs
            .chest_roll_table(1)
            .into_iter()
            .filter(|(id, _)| id != "leather_helmet" && id != "goblin_sword")
            .map(|(_, chance)| chance)
            .collect();
        let opens = expected_opens_to_collect(&t1);
        assert!(
            (4.0..=6.0).contains(&opens),
            "old_crypt set completion expects ~5 opens, got {opens:.2}"
        );

        // Tier-2 home pieces roll at the doc's K=4 constant even while the
        // set is still missing assets; carryovers roll at the flat 10%.
        let t2: std::collections::HashMap<String, f32> =
            defs.chest_roll_table(2).into_iter().collect();
        assert_eq!(t2["iron_boots"], 0.37);
        assert_eq!(t2["iron_helmet"], 0.37);
        assert_eq!(t2["leather_gloves"], 0.37);
        assert_eq!(t2["leather_boots"], 0.37);
        assert_eq!(t2["raven_shield"], 0.2);
        assert_eq!(t2["leather_armor"], 0.0, "signature rolls only as itself");
        for id in ["leather_helmet", "leather_pants", "leather_belt"] {
            assert_eq!(t2[id], CHEST_CARRYOVER_CHANCE, "{id} carries over at 10%");
        }

        // Ogre Stronghold (tier 3): signature chain_mail plus four K=4 pieces
        // — the cape rolls alongside the gauntlets and plate legs.
        let t3: std::collections::HashMap<String, f32> =
            defs.chest_roll_table(3).into_iter().collect();
        let t3_set = [
            "iron_gauntlets",
            "plate_greaves",
            "plate_boots",
            "wool_cape",
        ];
        for id in t3_set {
            assert_eq!(t3[id], 0.37, "{id} rolls at the K=4 constant");
        }
        assert_eq!(t3["gold_ring"], 0.1);
        assert_eq!(t3["chain_mail"], 0.0, "signature rolls only as itself");
        let opens = expected_opens_to_collect(&t3_set.map(|id| t3[id]));
        assert!(
            (4.0..=6.0).contains(&opens),
            "ogre_stronghold set completion expects ~5 opens, got {opens:.2}"
        );
    }

    #[test]
    fn catch_table_spans_fish_junk_and_coins() {
        let defs = ItemDefs::load();
        let table = defs.catch_table();
        let ids: Vec<&str> = table.iter().map(|c| c.item_def_id.as_str()).collect();
        for expected in [
            "raw_minnow",
            "golden_sturgeon",
            "old_boot",
            "message_in_a_bottle",
            "sunken_coin_pouch",
        ] {
            assert!(
                ids.contains(&expected),
                "{expected} missing from catch table"
            );
        }
        // Only fish carry rarity tiers above zero.
        for c in table {
            let def = defs.get(&c.item_def_id).unwrap();
            if def.is_fish() {
                assert!(c.rarity >= 1, "{} fish tier", c.item_def_id);
            } else {
                assert_eq!(c.rarity, 0, "{} must be tier 0", c.item_def_id);
            }
        }
    }

    #[test]
    fn learned_fishing_can_roll_every_current_species() {
        let defs = ItemDefs::load();
        let table = defs.catch_table();
        let weights = crate::game_state::fishing::effective_weights(table);
        for id in [
            "raw_minnow",
            "raw_perch",
            "raw_trout",
            "river_salmon",
            "golden_sturgeon",
        ] {
            let index = table.iter().position(|c| c.item_def_id == id).unwrap();
            assert!(weights[index] > 0, "{id} is available immediately");
            assert!(defs.get(&format!("trophy_{id}")).is_some());
        }
    }

    /// Ordinary catches stay within the existing economy band.
    #[test]
    fn expected_catch_value_stays_in_the_coin_pile_economy() {
        fn dice_avg(notation: &str) -> f64 {
            let (n, m) = notation.split_once('d').expect("NdM");
            let n: f64 = n.parse().unwrap();
            let m: f64 = m.parse().unwrap();
            n * (m + 1.0) / 2.0
        }
        let defs = ItemDefs::load();
        let table = defs.catch_table();
        let sell_rate = crate::merchant_defs::merchant_defs()
            .get_by_npc_name("Rica")
            .expect("Rica has a merchant definition")
            .sell_rate_percent as f64
            / 100.0;
        let expected_value = {
            let weights = crate::game_state::fishing::effective_weights(table);
            let total: f64 = weights.iter().map(|w| *w as f64).sum();
            weights
                .iter()
                .zip(table)
                .map(|(weight, c)| {
                    let def = defs.get(&c.item_def_id).unwrap();
                    let value = if def.is_coin_catch() {
                        // Coins arrive at face value.
                        def.dice.as_deref().map_or(0.0, dice_avg)
                    } else {
                        // Items sell at Rica's merchant rate.
                        def.base_price.unwrap_or(0) as f64 * sell_rate
                    };
                    *weight as f64 * value
                })
                .sum::<f64>()
                / total
        };

        assert!(
            (5.0..=25.0).contains(&expected_value),
            "expected sell value {expected_value:.1}c is outside the 5–25c band"
        );
    }

    /// The flotsam price sheet: gag junk is worthless by design, the bottle
    /// pays a token, and the pouch pays through its dice — not a resale price.
    #[test]
    fn junk_pricing_matches_the_gag() {
        let defs = ItemDefs::load();
        assert!(
            defs.get("old_boot").unwrap().base_price.is_none(),
            "a boot is worthless by design"
        );
        assert!(defs.get("clump_of_kelp").unwrap().base_price.is_none());
        assert_eq!(
            defs.get("message_in_a_bottle").unwrap().base_price,
            Some(15)
        );
        let pouch = defs.get("sunken_coin_pouch").unwrap();
        assert!(pouch.is_coin_catch());
        assert_eq!(pouch.dice.as_deref(), Some("3d8"));
        assert!(
            pouch.base_price.is_none(),
            "the pouch pays via its dice, not a merchant sale"
        );
    }

    /// Junk never becomes a trophy, even on a successful trophy roll.
    #[test]
    fn trophies_are_a_fish_concept() {
        let defs = ItemDefs::load();
        let boot = defs.get("old_boot").unwrap();
        assert!(
            !boot.trophy_at(200, true),
            "a nat-20 boot is still just a boot"
        );
        let minnow = defs.get("raw_minnow").unwrap();
        assert!(
            minnow.trophy_at(1, true),
            "a successful trophy roll always makes a fish a trophy"
        );
        let trout = defs.get("raw_trout").unwrap();
        let threshold = trout.trophy_cm.unwrap() as u16;
        assert!(trout.trophy_at(threshold, false));
        assert!(!trout.trophy_at(threshold - 1, false));
    }

    #[test]
    fn fishing_rod_is_a_rod_not_a_weapon() {
        let defs = ItemDefs::load();
        let rod = defs.get("fishing_rod").expect("fishing_rod def");
        assert!(rod.is_fishing_rod());
        assert!(!rod.is_weapon(), "the rod must not deal weapon damage");
    }

    #[test]
    fn weapon_types_cover_the_current_arsenal() {
        let defs = ItemDefs::load();
        let expected = [
            ("iron_sword", WeaponType::Sword),
            ("worn_iron_sword", WeaponType::Sword),
            ("notched_iron_sword", WeaponType::Sword),
            ("steel_longsword", WeaponType::Sword),
            ("great_sword", WeaponType::GreatSword),
            ("goblin_sword", WeaponType::Sword),
            ("small_sword", WeaponType::Sword),
            ("dagger", WeaponType::Dagger),
            ("cutthroat_dirk", WeaponType::Dagger),
            ("shadowfang", WeaponType::Dagger),
            ("morningstar", WeaponType::Mace),
            ("worn_mace", WeaponType::Mace),
            ("greatclub", WeaponType::Club),
            ("spear", WeaponType::Spear),
            ("torch", WeaponType::Torch),
            ("worn_torch", WeaponType::Torch),
        ];

        for (id, weapon_type) in expected {
            assert_eq!(defs.get(id).unwrap().weapon_type, Some(weapon_type), "{id}");
        }
    }

    #[test]
    fn weapon_type_wire_names_are_snake_case() {
        let cases = [
            ("sword", WeaponType::Sword),
            ("great_sword", WeaponType::GreatSword),
            ("dagger", WeaponType::Dagger),
            ("axe", WeaponType::Axe),
            ("staff", WeaponType::Staff),
            ("spear", WeaponType::Spear),
            ("mace", WeaponType::Mace),
            ("club", WeaponType::Club),
            ("bow", WeaponType::Bow),
            ("crossbow", WeaponType::Crossbow),
            ("torch", WeaponType::Torch),
            ("pickaxe", WeaponType::Pickaxe),
        ];

        for (wire, expected) in cases {
            let json = format!("\"{wire}\"");
            assert_eq!(serde_json::from_str::<WeaponType>(&json).unwrap(), expected);
        }
    }

    #[test]
    fn shields_have_an_explicit_armor_type_and_keep_their_guard() {
        let defs = ItemDefs::load();
        for (id, guard) in [("wooden_shield", 1), ("raven_shield", 2)] {
            let def = defs.get(id).unwrap();
            assert_eq!(def.armor_type, Some(ArmorType::Shield), "{id}");
            assert_eq!(def.equip_slot, Some(EquipSlot::OffHand), "{id}");
            assert!(def.is_armor(), "{id}");
            assert!(!def.is_weapon(), "{id}");
            assert_eq!(def.weapon_type, None, "{id}");
            assert_eq!(def.guard, Some(guard), "{id}");
        }
        for id in ["torch", "worn_torch", "iron_helmet", "ring_of_protection"] {
            assert_eq!(defs.get(id).unwrap().armor_type, None, "{id}");
        }
    }
}
