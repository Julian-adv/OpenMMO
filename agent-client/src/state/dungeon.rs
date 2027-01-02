use super::*;
use crate::town_places::normalize_place;

impl SharedState {
    /// Ask for the door state of the dungeon we stand in. Doors default shut
    /// locally, so without this we would path around one another player left
    /// open — and, worse, believe a route is sealed when it is not.
    pub fn request_dungeon_doors_here(&mut self) {
        self.world_view.synchronized = false;
        self.pending_commands.push(ClientMessage::ResyncWorld);
    }

    /// Dungeon whose footprint covers our position, if any.
    pub fn dungeon_here(&self) -> Option<Arc<Dungeon>> {
        let p = self.self_player.as_ref()?;
        self.world_cache
            .read()
            .unwrap()
            .dungeon_at(p.position.x, p.position.z)
    }

    /// Record an open we are about to send. A clutter prop is marked opened
    /// right away — the server answers a second open on one with silence, and
    /// an agent that cannot see the silence would retarget it forever. The
    /// mark is undone if the server rejects us.
    pub fn chest_open_sent(
        &mut self,
        entrance_id: &str,
        depth: u8,
        kind: crate::dungeon::ChestKind,
    ) {
        if let crate::dungeon::ChestKind::Prop(prop_id) = kind {
            self.world_cache
                .write()
                .unwrap()
                .add_dungeon_opened_prop(entrance_id, depth, prop_id);
        }
        self.pending_chest_open = Some((entrance_id.to_string(), depth, kind));
    }

    /// Whether we have already emptied this dungeon's treasure chest.
    pub fn treasure_chest_spent(&self, entrance_id: &str) -> bool {
        self.treasure_chests_spent.contains(entrance_id)
    }

    /// Chests standing in the room we occupy, nearest first — the treasure
    /// chest and the clutter chests together. Empty above ground, in a
    /// corridor, and once a chest has been opened.
    pub fn chests_in_sight(&self) -> Vec<crate::dungeon::ChestSighting> {
        let Some((pos, depth)) = self.underground_at() else {
            return Vec::new();
        };
        let world = self.world_cache.read().unwrap();
        let Some(dungeon) = world.dungeon_at(pos.x, pos.z) else {
            return Vec::new();
        };
        let empty = HashSet::new();
        let opened = world
            .opened_dungeon_props(&dungeon.id, depth)
            .unwrap_or(&empty);
        let floor = dungeon.passability_floor(depth);
        dungeon
            .chests_in_room_of(depth, &pos, opened, |c| world.is_walkable(c.x, c.z, floor))
            .into_iter()
            .filter(|chest| match chest.kind {
                crate::dungeon::ChestKind::Treasure => {
                    chest.position.dist_xz_sq(&pos) <= EVENT_DELIVERY_RADIUS.powi(2)
                }
                crate::dungeon::ChestKind::Prop(id) => self
                    .world_view
                    .subjects
                    .contains_key(&format!("prop:{}:{depth}:{id}", dungeon.id)),
            })
            .collect()
    }

    /// The floor's unopened great chest and how far it is, when it is near
    /// but not among `sighted`, so a refused open can say where to walk.
    pub fn great_chest_out_of_sight(
        &self,
        sighted: &[crate::dungeon::ChestSighting],
    ) -> Option<(Position, f32)> {
        if sighted
            .iter()
            .any(|c| c.kind == crate::dungeon::ChestKind::Treasure)
        {
            return None;
        }
        let (pos, depth) = self.underground_at()?;
        let world = self.world_cache.read().unwrap();
        let dungeon = world.dungeon_at(pos.x, pos.z)?;
        let chest = dungeon.treasure_chest_at(depth)?;
        let gap = crate::geom::PlanarDelta::between(&pos, &chest).dist;
        (gap <= EVENT_DELIVERY_RADIUS && !self.treasure_chest_spent(&dungeon.id))
            .then_some((chest, gap))
    }

    /// Where we stand when we are underground in a dungeon, and how deep.
    /// `None` above ground — both in-room sighting queries start here.
    fn underground_at(&self) -> Option<(Position, u8)> {
        let p = self.self_player.as_ref()?;
        (self.self_floor_level < 0).then(|| (p.position, self.self_floor_level.unsigned_abs()))
    }

    /// Which key this floor turns on and whether we carry it, so the LLM
    /// knows what to hunt for before it walks into a locked door.
    fn format_key_state(&self, d: &crate::dungeon::Dungeon, depth: u8) -> String {
        use onlinerpg_shared::dungeon::{key_drop_floors, relevant_key_depth};
        let Some(key_depth) = relevant_key_depth(depth, d.max_depth()) else {
            return String::new();
        };
        let key = d.key_item_id(key_depth);
        let name = crate::item_defs::get(&key).map_or(key.as_str(), |i| i.name.as_str());
        let drops = key_drop_floors(key_depth);
        let have = if self.holds_item(&key) {
            "you carry it".to_string()
        } else {
            format!(
                "you have none — it drops from monsters and clutter on floors {}–{}",
                drops.start(),
                drops.end()
            )
        };
        let door = if key_depth == depth {
            "The stair room's door here".to_string()
        } else {
            format!("Floor {key_depth}'s stair room")
        };
        format!("\n{door} is locked: it takes a {name} and the great chest takes it too; {have}")
    }

    pub(super) fn format_dungeon_state(&self) -> Option<String> {
        let p = self.self_player.as_ref()?;
        if self.self_floor_level < 0 {
            let depth = self.self_floor_level.unsigned_abs();
            let dungeon = self.dungeon_here();
            let name = dungeon
                .as_ref()
                .map(|d| format!("{} ", d.name))
                .unwrap_or_default();
            let mut line = format!(
                "You are underground: {name}floor {depth} (deeper floors hold stronger \
                 monsters; move with \"depth\" to change floors, 0 to leave)"
            );
            if let Some(d) = dungeon.as_ref() {
                line.push_str(&self.format_key_state(d, depth));
            }
            let spent = dungeon
                .as_ref()
                .is_some_and(|d| self.treasure_chest_spent(&d.id));
            for chest in self.chests_in_sight() {
                let (looks, note) = match chest.kind {
                    crate::dungeon::ChestKind::Treasure if spent => (
                        "a great chest standing alone",
                        " — you emptied it; it refills at nightfall",
                    ),
                    crate::dungeon::ChestKind::Treasure => ("a great chest standing alone", ""),
                    crate::dungeon::ChestKind::Prop(_) => ("a small chest among the clutter", ""),
                };
                let dist = crate::geom::PlanarDelta::between(&p.position, &chest.position).dist;
                line.push_str(&format!(
                    "\nChest in this room: {looks} ({dist:.0}m away){note}"
                ));
            }
            line.push_str(&self.format_room_props(p));
            if let Some(d) = dungeon.as_ref() {
                if let Some(goal) = crate::title_defs::dungeon_kill_goal(&d.id) {
                    let kills = self.dungeon_kills.get(&d.id).copied().unwrap_or(0);
                    line.push_str(&format!(
                        "\nYour kills here: {kills} of {goal} for its title"
                    ));
                }
                if let Some(layout) = d.layouts().get(depth as usize - 1) {
                    let me = world_to_cell(&d.entrance, p.position.x, p.position.z);
                    let up_cell = layout.up_shaft.exit_cell();
                    let down_cell = layout.down_shaft.map(|shaft| shaft.entry_cell());
                    let way = |shaft: StairShaft| match shaft {
                        StairShaft { lift: true, .. } => "lift",
                        StairShaft { crystal: true, .. } => "crystal",
                        _ => "stairs",
                    };
                    let up_way = way(layout.up_shaft);
                    let down_way = layout.down_shaft.map_or("stairs", way);
                    let up_tag = format!(" [{up_way} up]");
                    let down_tag = format!(" [{down_way} down]");
                    use std::fmt::Write as _;
                    line.push_str("\nRooms on this floor: ");
                    for (i, room) in layout.rooms.iter().enumerate() {
                        if i > 0 {
                            line.push_str(" · ");
                        }
                        let c = cell_center(&d.entrance, depth, layout.stand_cell(room.center()));
                        let _ = write!(
                            line,
                            "room {} center ({:.1}, {:.1}) {}x{}m",
                            i + 1,
                            c.x,
                            c.z,
                            room.w,
                            room.d
                        );
                        let inside = |(x, z)| room.contains(x, z);
                        for (cell, tag) in [
                            (Some(up_cell), up_tag.as_str()),
                            (down_cell, down_tag.as_str()),
                            (layout.chest, " [great chest]"),
                            (Some(me), " (you are here)"),
                        ] {
                            if cell.is_some_and(inside) {
                                line.push_str(tag);
                            }
                        }
                    }
                    let up = cell_center(&d.entrance, depth, up_cell);
                    let up_name = match up_way {
                        "lift" => "Lift",
                        "crystal" => "Crystal",
                        _ => "Stairs",
                    };
                    let _ = write!(line, "\n{up_name} up at ({:.1}, {:.1})", up.x, up.z);
                    if let Some(cell) = down_cell {
                        let dn = cell_center(&d.entrance, depth, cell);
                        let _ = write!(line, "; {down_way} down at ({:.1}, {:.1})", dn.x, dn.z);
                    }
                    if layout.lifts().next().is_some() {
                        line.push_str(
                            "\nMoving to another floor works the lift's lever and rides it \
                             on its own.",
                        );
                    }
                    if layout.crystals().next().is_some() {
                        line.push_str(
                            "\nMoving to another floor walks to the crystal and touches it, \
                             which teleports you.",
                        );
                    }
                    line.push_str(
                        "\nEverything outside rooms and corridors is solid rock — aim \
                         moves at room centers, stairs, lifts or crystals.",
                    );
                }
            }
            return Some(line);
        }
        self.dungeon_entrances(Some(EVENT_DELIVERY_RADIUS))
    }

    pub(super) fn dungeon_entrances(&self, radius: Option<f32>) -> Option<String> {
        let p = self.self_player.as_ref()?;
        let world = self.world_cache.read().unwrap();
        let mut named: Vec<(f32, String)> = world
            .all_dungeons()
            .iter()
            .filter_map(|d| {
                let dist = crate::geom::PlanarDelta::between(&p.position, &d.entrance).dist;
                if radius.is_some_and(|limit| dist > limit) {
                    return None;
                }
                Some((
                    dist,
                    format!(
                        "Dungeon: {} entrance at ({:.0}, {:.0}), {dist:.0}m away, {} floors deep{}",
                        d.name,
                        d.entrance.x,
                        d.entrance.z,
                        d.max_depth(),
                        d.reward_note()
                    ),
                ))
            })
            .collect();
        if named.is_empty() {
            return None;
        }
        named.sort_by(|a, b| a.0.total_cmp(&b.0));
        Some(
            named
                .into_iter()
                .map(|(_, line)| line)
                .collect::<Vec<_>>()
                .join("\n"),
        )
    }

    /// Registered dungeon matching a name (or its registry id), however the
    /// LLM cased and spaced it.
    pub fn dungeon_named(&self, asked: &str) -> Option<Arc<Dungeon>> {
        let key = normalize_place(asked);
        self.world_cache
            .read()
            .unwrap()
            .all_dungeons()
            .iter()
            .find(|d| normalize_place(&d.name) == key || normalize_place(&d.id) == key)
            .map(Arc::clone)
    }

    /// Whether a dungeon prop has already been smashed.
    pub fn is_prop_broken(&self, id: &str, depth: u8, prop_id: u32) -> bool {
        self.world_cache
            .read()
            .unwrap()
            .dungeon_broken_props(id, depth)
            .contains(&prop_id)
    }

    /// Barrels and crates standing in the room we occupy, nearest first.
    /// Empty above ground, in a corridor, and once a prop has been smashed.
    /// Chest props are left out — they reach the agent as chests instead.
    pub fn breakables_in_sight(&self) -> Vec<crate::dungeon::BreakableSighting> {
        let Some((pos, depth)) = self.underground_at() else {
            return Vec::new();
        };
        let world = self.world_cache.read().unwrap();
        let Some(dungeon) = world.dungeon_at(pos.x, pos.z) else {
            return Vec::new();
        };
        let broken = world.dungeon_broken_props(&dungeon.id, depth);
        let floor = dungeon.passability_floor(depth);
        dungeon
            .breakables_in_room_of(depth, &pos, broken, |c| world.is_walkable(c.x, c.z, floor))
            .into_iter()
            .filter(|prop| {
                self.world_view
                    .subjects
                    .contains_key(&format!("prop:{}:{depth}:{}", dungeon.id, prop.prop_id))
            })
            .collect()
    }

    /// The breakable clutter in the agent's room, for the world state.
    fn format_room_props(&self, p: &Player) -> String {
        use onlinerpg_shared::dungeon::PropKind;
        let props = self.breakables_in_sight();
        if props.is_empty() {
            return String::new();
        }
        let list: Vec<String> = props
            .iter()
            .take(6)
            .map(|b| {
                let kind = match b.kind {
                    PropKind::Crate => "crate",
                    _ => "barrel",
                };
                let dist = crate::geom::PlanarDelta::between(&p.position, &b.position).dist;
                format!("{kind} [prop {}] {dist:.0}m away", b.prop_id)
            })
            .collect();
        format!(
            "\nBreakable props in this room: {} — {{\"type\": \"break_prop\", \"prop_id\": N}} \
             smashes one open.",
            list.join("; ")
        )
    }
}
