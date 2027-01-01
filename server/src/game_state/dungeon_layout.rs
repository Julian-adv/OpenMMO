//! Nightly maze redraw for `nightlyLayout` dungeons (doc/DUNGEON.md).

use onlinerpg_shared::dungeon::{
    dungeon_cache_key, generate_dungeon_for, generate_dungeon_variant, layout_is_traversable,
    FloorLayout,
};
use onlinerpg_shared::fnv::{fnv1a64, FNV_OFFSET};
use onlinerpg_shared::pathfinding::{dungeon_passability_with_doorways, RuntimePassability};
use onlinerpg_shared::{PlayerId, Position, ServerMessage};
use tracing::{info, warn};

use super::GameState;
use crate::dungeon_defs::DungeonEntranceDef;

const VARIANT_ATTEMPTS: u8 = 16;

pub(super) struct NightMaze {
    def: &'static DungeonEntranceDef,
    old_variant: u32,
    old_layouts: Vec<FloorLayout>,
    variant: u32,
    layouts: Vec<FloorLayout>,
    passability: RuntimePassability,
}

/// First variant of the night whose maze keeps the dungeon's floor count and
/// is walkable to the chest. A function of the epoch, so a restart mid-night
/// redraws the same maze.
pub(super) fn night_variant(def: &DungeonEntranceDef, epoch: i64) -> (u32, Vec<FloorLayout>) {
    let fixed = generate_dungeon_for(&def.id);
    for attempt in 0..VARIANT_ATTEMPTS {
        let hash = fnv1a64(fnv1a64(FNV_OFFSET, epoch.to_le_bytes()), [attempt]);
        let variant = (hash as u32).max(1);
        let layouts = generate_dungeon_variant(&def.id, variant);
        if layouts.len() == fixed.len() && layout_is_traversable(&def.position(), &layouts) {
            return (variant, layouts);
        }
        warn!(
            "Dungeon '{}' variant {variant} (night {epoch}, attempt {attempt}) rejected: {} of {} floors or no way down",
            def.id,
            layouts.len(),
            fixed.len()
        );
    }
    warn!(
        "Dungeon '{}' found no usable maze for night {epoch}; keeping the fixed layout",
        def.id
    );
    (0, fixed)
}

impl GameState {
    pub(super) fn dungeon_variant(&self, entrance_id: &str) -> u32 {
        self.dungeon_variants
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(entrance_id)
            .copied()
            .unwrap_or(0)
    }

    fn set_dungeon_variant(&self, entrance_id: &str, variant: u32) {
        let mut variants = self
            .dungeon_variants
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if variant == 0 {
            variants.remove(entrance_id);
        } else {
            variants.insert(entrance_id.to_string(), variant);
        }
    }

    pub(crate) fn dungeon_layout_variants_message(&self) -> ServerMessage {
        let mut variants: Vec<(String, u32)> = self
            .dungeon_variants
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(id, variant)| (id.clone(), *variant))
            .collect();
        variants.sort();
        ServerMessage::DungeonLayoutVariants { variants }
    }

    /// Startup, before `init_passability`: pick tonight's maze.
    pub(crate) fn init_dungeon_variants(&self) {
        let epoch = Self::night_epoch(self.current_total_game_seconds());
        for def in self.dungeon_defs.all().filter(|def| def.nightly_layout) {
            let (variant, _) = night_variant(def, epoch);
            self.set_dungeon_variant(&def.id, variant);
            info!(
                "Dungeon '{}' maze variant {variant} (night {epoch})",
                def.id
            );
        }
    }

    /// During the sunset warning: build the night's mazes, their passability
    /// and the mazes they replace, so the swap takes no time.
    pub(super) async fn prepare_night_mazes(&self, epoch: i64) -> Vec<NightMaze> {
        let mut mazes = Vec::new();
        for def in self.dungeon_defs.all().filter(|def| def.nightly_layout) {
            let old_variant = self.dungeon_variant(&def.id);
            let Ok(built) = tokio::task::spawn_blocking(move || {
                let (variant, layouts) = night_variant(def, epoch);
                (variant != old_variant).then(|| NightMaze {
                    def,
                    old_variant,
                    old_layouts: generate_dungeon_variant(&def.id, old_variant),
                    variant,
                    passability: dungeon_passability_with_doorways(&def.position(), &layouts),
                    layouts,
                })
            })
            .await
            else {
                warn!("Dungeon '{}' maze generation panicked", def.id);
                continue;
            };
            mazes.extend(built);
        }
        mazes
    }

    /// Take every occupant out and swap in the prepared mazes under one
    /// runtime lock, so whoever walks in next lands in tonight's maze.
    /// Returns the occupants with their entrance; the caller moves them.
    pub(super) async fn evict_and_swap_dungeons(
        &self,
        epoch: i64,
        mazes: Vec<NightMaze>,
    ) -> Vec<(PlayerId, Position)> {
        let mut occupants = Vec::new();
        let mut monsters = Vec::new();
        let mut swapped = Vec::new();
        {
            let mut dungeons = self.dungeons.write().await;
            for (id, rt) in dungeons.iter_mut() {
                let (players, alive) = rt.evict_all();
                if let Some(def) = self.dungeon_defs.get(id) {
                    occupants.extend(players.into_iter().map(|p| (p, def.position())));
                }
                monsters.extend(alive);
            }
            for maze in mazes {
                let def = maze.def;
                {
                    let mut interest = self.interest_lock();
                    interest.remove_dungeon_floors(&def.id, &maze.old_layouts);
                    interest.seed_dungeon(&def.id, &def.position(), &maze.layouts);
                }
                self.passability_write()
                    .insert(dungeon_cache_key(&def.id), maze.passability);
                if let Some(rt) = dungeons.get_mut(&def.id) {
                    rt.redraw(maze.layouts);
                }
                // Under the runtime lock so `ensure_dungeon_runtime` cannot
                // install the old maze after the swap.
                self.set_dungeon_variant(&def.id, maze.variant);
                swapped.push((def, maze.old_variant, maze.variant));
            }
        }
        self.despawn_dungeon_monsters(monsters).await;
        if swapped.is_empty() {
            return occupants;
        }
        let defs: Vec<_> = swapped.iter().map(|(def, ..)| *def).collect();
        let cleared = self.clear_dungeon_ground_items(&defs).await;
        for ((def, old_variant, variant), cleared) in swapped.into_iter().zip(cleared) {
            info!(
                "Dungeon '{}' redrawn for night {epoch}: variant {old_variant} -> {variant}, {cleared} ground item(s) cleared",
                def.id
            );
        }
        self.broadcast(self.dungeon_layout_variants_message());
        occupants
    }

    /// Loot left underground would sit inside the new mazes' rock. Returns
    /// how many items each dungeon lost.
    async fn clear_dungeon_ground_items(&self, defs: &[&DungeonEntranceDef]) -> Vec<usize> {
        let mut cleared = vec![0; defs.len()];
        let mut removed = Vec::new();
        self.ground_items.write().await.retain_objects(|id, item| {
            let buried = (item.floor_level < 0)
                .then(|| {
                    defs.iter()
                        .position(|def| def.footprint_contains(item.position.x, item.position.z))
                })
                .flatten();
            if let Some(index) = buried {
                cleared[index] += 1;
                removed.push((*id, item.position, item.floor_level));
            }
            buried.is_none()
        });
        for (id, position, floor_level) in &removed {
            self.publish_nearby(
                position,
                *floor_level,
                ServerMessage::GroundItemRemoved {
                    instance_id: *id,
                    picked_up_by: None,
                    pet_name: None,
                },
                None,
            )
            .await;
        }
        cleared
    }
}
