//! Nightly maze redraw for `nightlyLayout` dungeons (doc/DUNGEON.md).

use onlinerpg_shared::dungeon::{
    dungeon_cache_key, generate_dungeon_for, generate_dungeon_variant, layout_is_traversable,
    FloorLayout,
};
use onlinerpg_shared::fnv::{fnv1a64, FNV_OFFSET};
use onlinerpg_shared::pathfinding::{dungeon_passability_with_doorways, RuntimePassability};
use onlinerpg_shared::ServerMessage;
use tracing::{info, warn};

use super::GameState;
use crate::dungeon_defs::DungeonEntranceDef;

const VARIANT_ATTEMPTS: u8 = 16;

pub(super) struct NightMaze {
    def: &'static DungeonEntranceDef,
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

    /// During the sunset warning: build the night's mazes and their
    /// passability so the swap after the eviction takes no time.
    pub(super) async fn prepare_night_mazes(&self, epoch: i64) -> Vec<NightMaze> {
        let mut mazes = Vec::new();
        for def in self.dungeon_defs.all().filter(|def| def.nightly_layout) {
            let current = self.dungeon_variant(&def.id);
            let Ok(built) = tokio::task::spawn_blocking(move || {
                let (variant, layouts) = night_variant(def, epoch);
                (variant != current).then(|| {
                    let passability = dungeon_passability_with_doorways(&def.position(), &layouts);
                    NightMaze {
                        def,
                        variant,
                        layouts,
                        passability,
                    }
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

    /// Swap every prepared maze under one runtime lock, so nobody can step
    /// into an old maze between the eviction and the swap. Returns false and
    /// keeps the mazes while one of their dungeons is occupied; on the `last`
    /// pass an occupied dungeon keeps its old maze tonight.
    pub(super) async fn swap_night_mazes(
        &self,
        epoch: i64,
        mazes: &mut Vec<NightMaze>,
        last: bool,
    ) -> bool {
        let mut unseeded = Vec::new();
        let mut swapped = Vec::new();
        {
            let mut dungeons = self.dungeons.write().await;
            let occupied =
                |maze: &NightMaze| dungeons.get(&maze.def.id).is_some_and(|rt| rt.occupied());
            if !last && mazes.iter().any(occupied) {
                return false;
            }
            for maze in mazes.drain(..) {
                let NightMaze {
                    def,
                    variant,
                    layouts,
                    passability,
                } = maze;
                let old_variant = self.dungeon_variant(&def.id);
                match dungeons.get_mut(&def.id) {
                    Some(rt) if rt.occupied() => {
                        warn!(
                            "Dungeon '{}' still occupied after the reset; keeping variant {old_variant}",
                            def.id
                        );
                        continue;
                    }
                    Some(rt) => {
                        let old_layouts = rt.redraw(layouts);
                        let mut interest = self.interest_lock();
                        interest.remove_dungeon_floors(&def.id, &old_layouts);
                        interest.seed_dungeon(&def.id, &def.position(), &rt.layouts);
                    }
                    None => unseeded.push((def, old_variant, layouts)),
                }
                // Under the runtime lock so `ensure_dungeon_runtime` cannot
                // install the old maze after the swap.
                self.set_dungeon_variant(&def.id, variant);
                swapped.push((def, old_variant, variant, passability));
            }
        }
        for (def, old_variant, layouts) in unseeded {
            let old_layouts = generate_dungeon_variant(&def.id, old_variant);
            let mut interest = self.interest_lock();
            interest.remove_dungeon_floors(&def.id, &old_layouts);
            interest.seed_dungeon(&def.id, &def.position(), &layouts);
        }
        let redrawn = !swapped.is_empty();
        for (def, old_variant, variant, passability) in swapped {
            self.passability_write()
                .insert(dungeon_cache_key(&def.id), passability);
            let cleared = self.clear_dungeon_ground_items(def).await;
            info!(
                "Dungeon '{}' redrawn for night {epoch}: variant {old_variant} -> {variant}, {cleared} ground item(s) cleared",
                def.id
            );
        }
        if redrawn {
            self.broadcast(self.dungeon_layout_variants_message());
        }
        true
    }

    /// Loot left underground would sit inside the new maze's rock.
    async fn clear_dungeon_ground_items(&self, def: &DungeonEntranceDef) -> usize {
        let mut removed = Vec::new();
        self.ground_items.write().await.retain(|id, sgi| {
            let item = &sgi.item;
            let buried =
                item.floor_level < 0 && def.footprint_contains(item.position.x, item.position.z);
            if buried {
                removed.push((*id, item.position, item.floor_level));
            }
            !buried
        });
        for (id, position, floor_level) in &removed {
            self.publish_nearby(
                position,
                *floor_level,
                ServerMessage::GroundItemRemoved {
                    instance_id: *id,
                    picked_up_by: None,
                },
                None,
            )
            .await;
        }
        removed.len()
    }
}
