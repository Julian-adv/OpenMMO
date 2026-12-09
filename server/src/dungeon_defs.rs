//! Server view of the shared dungeon entrance registry
//! (`onlinerpg_shared::dungeon`, embedded from data-src/dungeons.csv). The
//! registry itself is shared because it is a contract: `entrance_at` is what
//! `validated_dungeon_floor` accepts a claimed dungeon floor by, so the agent
//! and the browser must answer it identically or the server resets their floor
//! mid-descent.
//!
//! What stays here is the one genuinely server-side part: validating
//! `chestDrops` and `chestRolls` against the item table.

use std::sync::OnceLock;
use tracing::info;

pub use onlinerpg_shared::dungeon::DungeonEntranceDef;
use onlinerpg_shared::dungeon::{
    entrance, entrance_at, entrances, generate_dungeon_for, locked_depths, spawn_table_for,
};
use onlinerpg_shared::Position;

#[derive(Debug, Clone)]
pub struct DungeonDefs;

pub fn dungeon_defs() -> &'static DungeonDefs {
    static DEFS: OnceLock<DungeonDefs> = OnceLock::new();
    DEFS.get_or_init(|| {
        DungeonDefs::load(
            crate::item_defs::item_defs(),
            crate::monster_defs::monster_defs(),
        )
    })
}

impl DungeonDefs {
    /// Validate against the item and monster tables: every `chestDrops` and
    /// `chestRolls` entry must name a real item and `boss` a real monster; a typo'd entry panics
    /// at startup rather than silently handing out a broken item or spawning
    /// nothing (mirrors the world-drop table).
    pub fn load(
        item_defs: &crate::item_defs::ItemDefs,
        monster_defs: &crate::monster_defs::MonsterDefs,
    ) -> Self {
        info!("Loaded {} dungeon entrances", entrances().len());
        for def in entrances() {
            info!(
                "  {} \"{}\" at ({:.1}, {:.1}, {:.1})",
                def.id, def.name, def.x, def.y, def.z
            );
            for chest_drop in &def.chest_drops {
                let item = item_defs.get(chest_drop).unwrap_or_else(|| {
                    panic!(
                        "dungeon '{}' chestDrops entry '{}' has no matching item definition",
                        def.id, chest_drop
                    )
                });
                assert_eq!(
                    item.chest_tier,
                    Some(def.chest_tier),
                    "dungeon '{}' signature '{}' must carry the dungeon's chestTier",
                    def.id,
                    chest_drop
                );
            }
            for (roll, _) in &def.chest_rolls {
                let item = item_defs.get(roll).unwrap_or_else(|| {
                    panic!(
                        "dungeon '{}' chestRolls entry '{}' has no matching item definition",
                        def.id, roll
                    )
                });
                assert!(
                    item.chest_tier == Some(def.chest_tier) && item.chest_chance.is_none(),
                    "dungeon '{}' roll '{}' needs the dungeon's chestTier and a blank chestChance",
                    def.id,
                    roll
                );
            }
            assert!(
                monster_defs.get(&def.boss).is_some(),
                "dungeon '{}' boss '{}' has no matching monster definition",
                def.id,
                def.boss
            );
            // Generated depth: a dead-end floor can cut a dungeon short.
            let total = generate_dungeon_for(&def.id).len() as u8;
            for depth in 1..=total {
                let table = spawn_table_for(&def.spawn_group, depth);
                // An empty final floor leaves the boss alone.
                assert!(
                    depth == total || !table.is_empty(),
                    "dungeon '{}' has no spawn group '{}' entries at depth {depth}",
                    def.id,
                    def.spawn_group
                );
                for spawn in table {
                    assert!(
                        monster_defs.get(&spawn.monster_type).is_some(),
                        "dungeon '{}' spawns unknown monster '{}'",
                        def.id,
                        spawn.monster_type
                    );
                }
            }
            for depth in locked_depths(total) {
                assert!(
                    item_defs.get(&def.key_item_id(depth)).is_some(),
                    "dungeon '{}' locks floor {depth} but has no key item '{}'",
                    def.id,
                    def.key_item_id(depth)
                );
            }
        }

        // An opted-in item at or below the deepest built dungeon must drop
        // somewhere — as a signature, a dungeon roll or via a positive roll
        // chance. Items tiered above every built dungeon are legitimately
        // parked for a future dungeon (doc/ITEM_TIERS.md).
        let max_tier = entrances().iter().map(|d| d.chest_tier).max().unwrap_or(0);
        let chest_items: std::collections::HashSet<&str> = entrances()
            .iter()
            .flat_map(|d| {
                d.chest_drops
                    .iter()
                    .chain(d.chest_rolls.iter().map(|(id, _)| id))
                    .map(String::as_str)
            })
            .collect();
        for item in item_defs.all() {
            let Some(tier) = item.chest_tier else {
                continue;
            };
            assert!(
                tier > max_tier
                    || chest_items.contains(item.id.as_str())
                    || item.chest_chance.is_some_and(|c| c > 0.0),
                "item '{}' (chestTier {tier}) is no signature, dungeon roll or chestChance — it can never drop",
                item.id
            );
        }
        Self
    }

    pub fn get(&self, id: &str) -> Option<&'static DungeonEntranceDef> {
        entrance(id)
    }

    pub fn all(&self) -> impl Iterator<Item = &'static DungeonEntranceDef> {
        entrances().iter()
    }

    /// Entrance whose grid footprint contains the given XZ position.
    pub fn entrance_at(&self, x: f32, z: f32) -> Option<&'static DungeonEntranceDef> {
        entrance_at(x, z)
    }
}

/// Floors per depth band, for respawn pacing and the population metric.
pub const DEPTH_BAND_FLOORS: u8 = 5;

/// First floor of the band holding `depth` (1, 6, 11, ...).
pub fn depth_band_start(depth: u8) -> u8 {
    depth.saturating_sub(1) / DEPTH_BAND_FLOORS * DEPTH_BAND_FLOORS + 1
}

/// The dungeon a position on `floor_level` lies in; `None` above ground.
pub fn dungeon_at(position: &Position, floor_level: i8) -> Option<&'static DungeonEntranceDef> {
    (floor_level < 0)
        .then(|| entrance_at(position.x, position.z))
        .flatten()
}

/// Where a position is, for log lines: the dungeon and depth underground, the
/// house floor above ground level, or the open surface.
pub fn place_label(position: &Position, floor_level: i8) -> String {
    if floor_level < 0 {
        return match dungeon_at(position, floor_level) {
            Some(entrance) => format!("dungeon '{}' depth {}", entrance.id, -floor_level),
            None => format!("dungeon floor {floor_level}"),
        };
    }
    if floor_level > 0 {
        return format!("floor {floor_level}");
    }
    "surface".to_string()
}
