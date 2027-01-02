//! Dungeon entrance registry, embedded at compile time from
//! `data-src/dungeons.csv`. The entrance id seeds the deterministic layout
//! generator, and the footprint test below is what the server's
//! `validated_dungeon_floor` accepts or rejects a claimed dungeon floor by —
//! so it is a wire contract, not just a lookup. Every Rust side (server,
//! agent-client) reads it from here; the browser embeds the generated
//! `data/dungeons.json` at vite build instead.
//!
//! We read the SOURCE csv rather than that generated JSON for the same reason
//! `SPAWN_TABLES` does: the JSON is produced by a build script whose ordering
//! relative to this crate isn't guaranteed (and this crate has none of its
//! own). Rows keep csv order, which is stable and identical on both sides.

use std::sync::LazyLock;

use super::{dungeon_cache_key, dungeon_origin, dungeon_seed, gen, StairShaft, GRID};
use crate::housing::WallDirection;
use crate::world::Position;

/// Dungeons whose `chestTier` is blank admit only this tier. Items opt in
/// per-item: a blank item `chestTier` means no chest drops at all.
const DEFAULT_DUNGEON_CHEST_TIER: u8 = 1;

/// One dungeon entrance: where it stands, how deep it goes, what its final
/// chest holds. `floors`, `boss`, `entrance_dir` and `layout_style` feed the hashed layout —
/// changing them desyncs deployed clients like any generation change.
#[derive(Debug, Clone)]
pub struct DungeonEntranceDef {
    pub id: String,
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// Item definition ids the final-floor treasure chest always yields.
    /// Validated against the item table by the server on load.
    pub chest_drops: Vec<String>,
    /// Fixed floor count from the csv; `None` = seed-derived 5..=20.
    pub floors: Option<u8>,
    /// Final-floor chest guardian; blank = [`super::BOSS_MONSTER_TYPE`].
    /// Validated against the monster table by the server on load.
    pub boss: String,
    /// Random chest-loot ceiling: the pool only admits items whose
    /// `chestTier` (items.csv) is at or below this.
    pub chest_tier: u8,
    /// Side the entrance door opens toward (n/s/e/w); blank = seed-derived.
    pub entrance_dir: Option<WallDirection>,
    /// Item id stem of this dungeon's floor keys: `{key_prefix}_{depth}`
    /// (doc/DUNGEON_REWARD.md). Validated by the server on load.
    pub key_prefix: String,
    pub spawn_group: String,
    /// `(item id, chance)` rolls only this dungeon's chest makes. Their items
    /// keep a blank `chestChance` so other dungeons of the tier skip them.
    pub chest_rolls: Vec<(String, f32)>,
    /// Floor plan generator; blank = [`LayoutStyle::Rooms`].
    pub layout_style: LayoutStyle,
    /// Redraw the maze at every sunset reset (doc/DUNGEON.md).
    pub nightly_layout: bool,
    /// Keeps statues of those turned to stone on its floors.
    pub keeps_statues: bool,
    /// Floors added to the depth that levels this dungeon's monsters, so its
    /// first floor starts where another dungeon's deep floors end.
    pub depth_offset: u8,
    /// Where depth stops raising monster levels.
    pub level_cap: u8,
    /// This dungeon's own to-hit curve in place of the shared per-floor one.
    pub place_bonus: Option<PlaceBonus>,
    /// Floor under the shared per-floor to-hit where it lends anything.
    pub min_place_bonus: i32,
    /// Kill XP in percent of the shared formula.
    pub xp_percent: u32,
    /// Nothing here drops loot: no chest, guardian, breakables or ore either.
    pub no_loot: bool,
    /// Seconds until a killed monster is back; `None` = the shared rule that
    /// shortens with the crowd.
    pub respawn_secs: Option<u8>,
    pub entrance_shaft: StairShaft,
    pub cache_key: String,
}

/// `base` to-hit on every floor plus one more per `floors_per_point` floors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaceBonus {
    pub base: i32,
    pub floors_per_point: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LayoutStyle {
    /// Rooms joined in a chain by short corridors.
    #[default]
    Rooms,
    /// Long corridors between small chambers; every locked floor but the
    /// last forks into three work rooms, one holding the way down.
    Mine,
    /// Wide pillared chambers set wall to wall; the final floor's boss
    /// stands in a hall of pillars.
    Temple,
    /// Six wide rooms packed with monsters; floors join through crystals.
    Crystal,
}

impl DungeonEntranceDef {
    /// A monster's level on one of this dungeon's floors.
    pub fn monster_level(&self, def_level: u8, depth: u8) -> u8 {
        super::monster_level_at(
            def_level,
            depth.saturating_add(self.depth_offset),
            self.level_cap,
        )
    }

    /// The to-hit this dungeon lends its monsters on a floor: its own curve
    /// where it sets one, else the shared depth rule's `shared`, raised to its
    /// minimum wherever that rule lends anything.
    pub fn place_attack_bonus(&self, depth: u8, shared: i32) -> i32 {
        match self.place_bonus {
            Some(bonus) => bonus.base + i32::from(depth / bonus.floors_per_point),
            None if shared > 0 => shared.max(self.min_place_bonus),
            None => shared,
        }
    }

    pub fn position(&self) -> Position {
        Position {
            x: self.x,
            y: self.y,
            z: self.z,
        }
    }

    /// Whether (x, z) lies inside this dungeon's grid footprint.
    pub fn footprint_contains(&self, x: f32, z: f32) -> bool {
        footprint_contains(self.x, self.z, x, z)
    }

    /// Item id of the key that works this dungeon's locked floor `depth`.
    pub fn key_item_id(&self, depth: u8) -> String {
        format!("{}_{depth}", self.key_prefix)
    }
}

/// Whether (x, z) lies inside the [`GRID`] footprint of a dungeon entered at
/// (`entrance_x`, `entrance_z`). Single definition on purpose: the server
/// decides whether a client is underground by this test, so a client that
/// answers it differently gets its floor silently reset mid-descent.
pub fn footprint_contains(entrance_x: f32, entrance_z: f32, x: f32, z: f32) -> bool {
    let (ox, oz) = dungeon_origin(entrance_x, entrance_z);
    x >= ox && x < ox + GRID as f32 && z >= oz && z < oz + GRID as f32
}

static ENTRANCES: LazyLock<Vec<DungeonEntranceDef>> =
    LazyLock::new(|| parse_entrances(include_str!("../../../data-src/dungeons.csv")));

fn parse_entrances(csv: &str) -> Vec<DungeonEntranceDef> {
    let mut lines = csv.lines();
    let Some(header) = lines.next() else {
        return Vec::new();
    };
    let cols: Vec<&str> = header.split(',').map(str::trim).collect();
    let col = |name: &str| {
        cols.iter()
            .position(|c| *c == name)
            .unwrap_or_else(|| panic!("dungeons.csv missing `{name}` column"))
    };
    lines
        .filter_map(|line| {
            if line.trim().is_empty() {
                return None;
            }
            let fields: Vec<&str> = line.split(',').collect();
            let field = |name: &str| fields.get(col(name)).map(|s| s.trim()).unwrap_or("");
            // Columns only the deepest dungeons fill; older tables omit them.
            let optional = |name: &str| {
                cols.iter()
                    .position(|c| *c == name)
                    .and_then(|index| fields.get(index))
                    .map_or("", |s| s.trim())
            };
            let id = field("id");
            if id.is_empty() {
                return None;
            }
            let coord = |name: &str| {
                field(name)
                    .parse::<f32>()
                    .unwrap_or_else(|_| panic!("dungeon '{id}' has a non-numeric {name}"))
            };
            // Blank = default; anything else must parse (a typo'd row should
            // fail the build, not silently fall back).
            let opt_u8 = |name: &str| {
                let v = optional(name);
                (!v.is_empty()).then(|| {
                    v.parse::<u8>()
                        .unwrap_or_else(|_| panic!("dungeon '{id}' has a non-numeric {name}"))
                })
            };
            let chest_drops: Vec<String> = field("chestDrops")
                .split(';')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            let entrance_dir = match field("entranceDir") {
                "" => None,
                "n" => Some(WallDirection::North),
                "s" => Some(WallDirection::South),
                "e" => Some(WallDirection::East),
                "w" => Some(WallDirection::West),
                d => panic!("dungeon '{id}' has an invalid entranceDir '{d}'"),
            };
            Some(DungeonEntranceDef {
                id: id.to_string(),
                name: field("name").to_string(),
                x: coord("x"),
                y: coord("y"),
                z: coord("z"),
                chest_drops: chest_drops.clone(),
                floors: opt_u8("floors"),
                boss: match field("boss") {
                    "" => super::BOSS_MONSTER_TYPE.to_string(),
                    b => b.to_string(),
                },
                chest_tier: opt_u8("chestTier").unwrap_or(DEFAULT_DUNGEON_CHEST_TIER),
                entrance_dir,
                entrance_shaft: gen::entrance_shaft(dungeon_seed(id), entrance_dir),
                cache_key: dungeon_cache_key(id),
                key_prefix: field("keyPrefix").to_string(),
                spawn_group: field("spawnGroup").to_string(),
                chest_rolls: field("chestRolls")
                    .split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|roll| {
                        roll.split_once(':')
                            .and_then(|(item, chance)| {
                                Some((item.trim().to_string(), chance.trim().parse().ok()?))
                            })
                            .filter(|(item, chance): &(String, f32)| {
                                *chance > 0.0 && *chance <= 1.0 && !chest_drops.contains(item)
                            })
                            .unwrap_or_else(|| {
                                panic!("dungeon '{id}' has an invalid chestRolls entry '{roll}' (needs item:chance in (0, 1], not a signature)")
                            })
                    })
                    .collect(),
                layout_style: match field("layoutStyle") {
                    "" => LayoutStyle::Rooms,
                    "mine" => LayoutStyle::Mine,
                    "temple" => LayoutStyle::Temple,
                    "crystal" => LayoutStyle::Crystal,
                    l => panic!("dungeon '{id}' has an invalid layoutStyle '{l}'"),
                },
                nightly_layout: match field("nightlyLayout") {
                    "" | "false" => false,
                    "true" => true,
                    n => panic!("dungeon '{id}' has an invalid nightlyLayout '{n}'"),
                },
                keeps_statues: match optional("statues") {
                    "" | "false" => false,
                    "true" => true,
                    s => panic!("dungeon '{id}' has an invalid statues '{s}'"),
                },
                min_place_bonus: opt_u8("minPlaceBonus").map_or(0, i32::from),
                depth_offset: opt_u8("depthOffset").unwrap_or(0),
                xp_percent: match optional("xpPercent") {
                    "" => 100,
                    v => v
                        .parse()
                        .ok()
                        .filter(|percent| *percent > 0)
                        .unwrap_or_else(|| panic!("dungeon '{id}' has an invalid xpPercent '{v}'")),
                },
                no_loot: match optional("noLoot") {
                    "" | "false" => false,
                    "true" => true,
                    v => panic!("dungeon '{id}' has an invalid noLoot '{v}'"),
                },
                respawn_secs: opt_u8("respawnSecs"),
                level_cap: opt_u8("levelCap").unwrap_or(super::DEPTH_LEVEL_CAP),
                place_bonus: match optional("placeBonus") {
                    "" => None,
                    bonus => Some(
                        bonus
                            .split_once(':')
                            .and_then(|(base, floors)| {
                                Some(PlaceBonus {
                                    base: base.parse().ok()?,
                                    floors_per_point: floors.parse().ok().filter(|n| *n > 0)?,
                                })
                            })
                            .unwrap_or_else(|| {
                                panic!("dungeon '{id}' has an invalid placeBonus '{bonus}' (needs base:floorsPerPoint)")
                            }),
                    ),
                },
            })
        })
        .collect()
}

/// Every registry entrance, in csv row order.
pub fn entrances() -> &'static [DungeonEntranceDef] {
    &ENTRANCES
}

pub fn entrance(id: &str) -> Option<&'static DungeonEntranceDef> {
    ENTRANCES.iter().find(|d| d.id == id)
}

/// Entrance whose grid footprint contains the given XZ position.
pub fn entrance_at(x: f32, z: f32) -> Option<&'static DungeonEntranceDef> {
    ENTRANCES.iter().find(|d| d.footprint_contains(x, z))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_drops_lists_and_optional_floor_override() {
        let csv =
            "id,name,x,y,z,chestDrops,floors,boss,chestTier,entranceDir,keyPrefix,spawnGroup,chestRolls,layoutStyle,nightlyLayout\n\
                   a,A Place,-1450,0.7,4720,shield;armor,5,orc_boss,2,s,a_key,skeleton,ring:0.2; amulet:0.1,mine,true\n\
                   b,B Place,10,0,20,,,,,,,,,,\n";
        let defs = parse_entrances(csv);
        assert_eq!(defs.len(), 2);
        assert_eq!(defs[0].chest_drops, ["shield", "armor"]);
        assert_eq!(defs[0].floors, Some(5));
        assert_eq!(defs[0].boss, "orc_boss");
        assert_eq!(defs[0].chest_tier, 2);
        assert_eq!(defs[0].entrance_dir, Some(WallDirection::South));
        assert_eq!(defs[0].key_item_id(5), "a_key_5");
        assert_eq!(defs[0].spawn_group, "skeleton");
        assert!(defs[1].spawn_group.is_empty());
        assert!(defs[0].nightly_layout && !defs[1].nightly_layout);
        assert_eq!(
            defs[0].chest_rolls,
            [("ring".to_string(), 0.2), ("amulet".to_string(), 0.1)]
        );
        assert!(defs[1].chest_drops.is_empty());
        assert!(defs[1].chest_rolls.is_empty());
        assert_eq!(defs[1].floors, None, "blank floors = seed-derived depth");
        assert_eq!(defs[1].boss, super::super::BOSS_MONSTER_TYPE);
        assert_eq!(defs[1].chest_tier, 1, "blank chestTier = tier 1");
        assert_eq!(defs[1].entrance_dir, None, "blank = seed-derived");
        assert_eq!(defs[0].layout_style, LayoutStyle::Mine);
        assert_eq!(defs[1].layout_style, LayoutStyle::Rooms);
    }

    /// Half-open on both axes, and the embedded csv parses at all. The server
    /// admits a client underground by exactly this test, so its edges are part
    /// of the wire contract.
    #[test]
    fn a_deep_dungeon_levels_from_an_offset_depth_and_lends_its_own_to_hit() {
        let csv = "id,name,x,y,z,chestDrops,floors,boss,chestTier,entranceDir,keyPrefix,spawnGroup,chestRolls,layoutStyle,nightlyLayout,depthOffset,levelCap,placeBonus,minPlaceBonus\n\
                   deep,Deep,0,0,0,,25,,,,,,,,,20,45,34:4,\n\
                   plain,Plain,100,0,0,,25,,,,,,,,,,,,35\n";
        let defs = parse_entrances(csv);
        let (deep, plain) = (&defs[0], &defs[1]);
        assert_eq!(
            [1, 10, 24].map(|depth| deep.monster_level(20, depth)),
            [28, 33, 40]
        );
        assert_eq!(deep.monster_level(45, 25), 45);
        assert_eq!(
            [1, 5, 15, 24].map(|depth| deep.place_attack_bonus(depth, 99)),
            [34, 35, 37, 40]
        );
        assert_eq!(
            [1, 10, 24].map(|depth| plain.monster_level(20, depth)),
            [20, 23, 25]
        );
        assert_eq!(
            [0, 15, 60].map(|shared| plain.place_attack_bonus(10, shared)),
            [0, 35, 60]
        );
    }

    #[test]
    fn footprint_is_half_open_around_the_entrance() {
        let def = entrances().first().expect("a registry entrance");
        assert!(def.footprint_contains(def.x, def.z));
        assert!(entrance_at(def.x, def.z).is_some());
        let (ox, oz) = dungeon_origin(def.x, def.z);
        assert!(def.footprint_contains(ox, oz));
        assert!(!def.footprint_contains(ox - 0.01, oz));
        assert!(!def.footprint_contains(ox, oz + GRID as f32));
    }
}
