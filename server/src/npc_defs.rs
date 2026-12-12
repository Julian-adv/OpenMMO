use crate::item_defs::item_defs;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::OnceLock;
use tracing::info;

/// Registry identity, deployment behavior, and optional resident trading rules.
#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct NpcDefinition {
    pub id: String,
    #[serde(default)]
    pub class: String,
    #[serde(rename = "npcName")]
    pub npc_name: String,
    #[serde(rename = "spawnAtSchedule", default)]
    pub spawn_at_schedule: bool,
    #[serde(rename = "respawnAtSpawn", default)]
    pub respawn_at_spawn: bool,
    #[serde(rename = "minLevel", default)]
    pub min_level: u32,
    #[serde(rename = "minMaxHp", default)]
    pub min_max_hp: u32,
    #[serde(rename = "minGuard", default)]
    pub min_guard: u8,
    #[serde(rename = "unarmedDamageRoll", default)]
    pub unarmed_damage_roll: Option<String>,
    #[serde(rename = "walkSpeed", default)]
    pub walk_speed: Option<f32>,
    /// Item def ids this NPC wants to buy from players. Empty = the NPC
    /// does not trade as a resident.
    #[serde(default, deserialize_with = "crate::semicolon_list::deserialize")]
    pub wishlist: Vec<String>,
    /// Percentage of base price paid for wishlist items. Above 100 by
    /// design: buying from a merchant and delivering here is intended
    /// content, capped by the NPC's wallet.
    #[serde(rename = "wishlistRatePercent", default)]
    pub wishlist_rate_percent: u32,
    /// Gold credited per game day (smallest unit) — the controlled faucet
    /// funding this NPC's wallet.
    #[serde(rename = "salaryPerDay", default)]
    pub salary_per_day: i64,
    /// Salary stops accumulating past this wallet balance.
    #[serde(rename = "walletCap", default)]
    pub wallet_cap: i64,
    /// Personal belongings, hidden from walk-in stock: only a player the
    /// NPC personally offered a deal on the item may buy it. Refilled into
    /// the NPC's bag on join.
    #[serde(default, deserialize_with = "crate::semicolon_list::deserialize")]
    pub keepsakes: Vec<String>,
    /// Working gear granted at creation and topped up on join, equipped
    /// into free slots. Never sellable, unlike keepsakes.
    #[serde(default, deserialize_with = "crate::semicolon_list::deserialize")]
    pub loadout: Vec<String>,
    /// While this seasonal event runs, `seasonal_loadout` is worn instead of
    /// `loadout`.
    #[serde(rename = "seasonalEvent", default)]
    pub seasonal_event: Option<String>,
    #[serde(
        rename = "seasonalLoadout",
        default,
        deserialize_with = "crate::semicolon_list::deserialize"
    )]
    pub seasonal_loadout: Vec<String>,
    /// Built-in crest printed on the cape in the loadout.
    #[serde(rename = "capeCrest", default)]
    pub cape_crest: Option<String>,
    /// Shown after the name; the client translates `rank.<id>`.
    #[serde(default)]
    pub rank: Option<String>,
    /// Hair style, hair colour and face worn in place of the class default.
    #[serde(default)]
    pub hair: Option<onlinerpg_shared::HairStyle>,
    #[serde(rename = "hairColor", default)]
    pub hair_color: Option<onlinerpg_shared::AppearanceColor>,
    #[serde(default)]
    pub face: Option<onlinerpg_shared::FaceStyle>,
    /// Set on the character at boot: a registry NPC is created with the agent client's default.
    #[serde(default)]
    pub gender: Option<onlinerpg_shared::Gender>,
    /// `maid` for an official maid for hire, `manager` for the office's
    /// manager (doc/MAID_HIRE.md).
    #[serde(rename = "maidOffice", default)]
    pub maid_office: Option<String>,
    #[serde(rename = "mercenaryRate")]
    pub mercenary_rate: Option<i64>,
}

impl NpcDefinition {
    /// Whether this NPC trades as a resident (has a wishlist or keepsakes).
    pub fn trades(&self) -> bool {
        !self.wishlist.is_empty() || !self.keepsakes.is_empty()
    }

    pub fn wants(&self, item_def_id: &str) -> bool {
        self.wishlist.iter().any(|id| id == item_def_id)
    }

    pub fn keeps(&self, item_def_id: &str) -> bool {
        self.keepsakes.iter().any(|id| id == item_def_id)
    }

    pub fn appearance(
        &self,
        appearance: onlinerpg_shared::CharacterAppearance,
    ) -> onlinerpg_shared::CharacterAppearance {
        onlinerpg_shared::CharacterAppearance {
            face: self.face.unwrap_or(appearance.face),
            hair: self.hair.unwrap_or(appearance.hair),
            hair_color: self.hair_color.unwrap_or(appearance.hair_color),
            ..appearance
        }
    }

    pub fn in_loadout(&self, item_def_id: &str) -> bool {
        self.issued().any(|id| id == item_def_id)
    }

    /// Every piece issued to this NPC, worn or kept for its season.
    pub fn issued(&self) -> impl Iterator<Item = &String> {
        self.loadout.iter().chain(&self.seasonal_loadout)
    }

    /// The pieces worn while `runs` says whether an event is on.
    pub fn worn_loadout(&self, runs: impl Fn(&str) -> bool) -> &[String] {
        match &self.seasonal_event {
            Some(event) if runs(event) => &self.seasonal_loadout,
            _ => &self.loadout,
        }
    }

    /// Items this resident never sells: wishlist purchases are kept, and
    /// issued loadout gear is not merchandise. (A keepsake is the softer
    /// case — sellable, but only through a deal the NPC offered.)
    pub fn refuses_to_sell(&self, item_def_id: &str) -> bool {
        self.wants(item_def_id) || self.in_loadout(item_def_id)
    }
}

/// NPC registry keyed by NPC name (NPCs are agent-controlled players, so
/// the stable identity is the character name).
pub struct NpcDefs {
    by_npc_name: HashMap<String, NpcDefinition>,
    npc_name_by_id: HashMap<String, String>,
}

impl NpcDefs {
    fn load() -> Self {
        let data = include_str!("../../data/npcs.json");
        let by_id: HashMap<String, NpcDefinition> =
            serde_json::from_str(data).expect("Failed to parse npcs.json");

        for def in by_id.values() {
            assert!(
                match def.mercenary_rate {
                    Some(rate) => rate > 0 && def.maid_office.as_deref() == Some("mercenary"),
                    None => def.maid_office.as_deref() != Some("mercenary"),
                },
                "NPC {} has an invalid mercenary rate",
                def.npc_name
            );
            assert!(
                def.walk_speed
                    .is_none_or(|speed| speed.is_finite() && speed > 0.0),
                "NPC {} has an invalid walk speed",
                def.npc_name
            );
            // A name must resolve to exactly one trading model: an NPC is
            // either a merchant (catalog shop) or a resident trader.
            assert!(
                !def.trades()
                    || crate::merchant_defs::merchant_defs()
                        .get_by_npc_name(&def.npc_name)
                        .is_none(),
                "NPC {} is defined both as a merchant and a resident trader",
                def.npc_name
            );
            // Wishlist items are never resold; a keepsake is offer-only
            // sellable — the two sets must not overlap.
            assert!(
                !def.wishlist.iter().any(|id| def.keeps(id)),
                "NPC {} lists an item as both wishlist and keepsake",
                def.npc_name
            );
            // Loadout gear is never sellable; a keepsake is — contradictory.
            assert!(
                !def.loadout.iter().any(|id| def.keeps(id)),
                "NPC {} lists an item as both loadout and keepsake",
                def.npc_name
            );
            for id in def.issued() {
                assert!(
                    item_defs().get(id).is_some(),
                    "NPC {} loadout item {id} is not in items.csv",
                    def.npc_name
                );
            }
            assert!(
                def.seasonal_event.as_deref().is_none_or(|event| {
                    onlinerpg_shared::seasonal::seasonal_event_def(event).is_some()
                        && !def.seasonal_loadout.is_empty()
                }),
                "NPC {} has an unknown seasonal event or no seasonal loadout",
                def.npc_name
            );
        }

        info!("Loaded {} NPC definition(s)", by_id.len());
        let npc_name_by_id = by_id
            .iter()
            .map(|(id, def)| (id.clone(), def.npc_name.clone()))
            .collect();
        let by_npc_name = by_id
            .into_values()
            .map(|def| (def.npc_name.clone(), def))
            .collect();

        Self {
            by_npc_name,
            npc_name_by_id,
        }
    }

    /// The NPC's resident-trader definition, if it trades.
    pub fn get_trader_by_npc_name(&self, npc_name: &str) -> Option<&NpcDefinition> {
        self.by_npc_name.get(npc_name).filter(|def| def.trades())
    }

    pub fn get_by_npc_name(&self, npc_name: &str) -> Option<&NpcDefinition> {
        self.by_npc_name.get(npc_name)
    }

    pub fn mercenary_rate(&self, name: &str) -> Option<i64> {
        self.get_by_npc_name(name)?.mercenary_rate
    }

    /// Every registry NPC by character name.
    pub fn npcs(&self) -> impl Iterator<Item = (&str, &NpcDefinition)> {
        self.by_npc_name
            .iter()
            .map(|(name, def)| (name.as_str(), def))
    }

    /// Every registry NPC's character name.
    pub fn npc_names(&self) -> impl Iterator<Item = &str> {
        self.by_npc_name.keys().map(String::as_str)
    }

    /// Character name for a registry id (the schedule directory name).
    pub fn npc_name_by_id(&self, id: &str) -> Option<&str> {
        self.npc_name_by_id.get(id).map(String::as_str)
    }
}

pub fn npc_defs() -> &'static NpcDefs {
    static DEFS: OnceLock<NpcDefs> = OnceLock::new();
    DEFS.get_or_init(NpcDefs::load)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_live_registry_loads_and_validates() {
        npc_defs();
    }

    #[test]
    fn the_inn_maids_wear_santa_clothes_in_the_winter_season() {
        let miriel = npc_defs().get_by_npc_name("Miriel").expect("Miriel");
        let wears =
            |runs: bool, id: &str| miriel.worn_loadout(|_| runs).iter().any(|worn| worn == id);
        assert!(wears(true, "santa_top") && !wears(true, "maid_top"));
        assert!(wears(false, "maid_top") && !wears(false, "santa_top"));
        assert!(miriel.in_loadout("santa_top") && miriel.in_loadout("maid_top"));
    }
}
