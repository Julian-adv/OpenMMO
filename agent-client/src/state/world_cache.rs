use super::*;
use onlinerpg_shared::door::DoorId;
use onlinerpg_shared::dungeon::{FloorLifts, LiftState};
use onlinerpg_shared::estate_storage::EstateChest;

#[derive(Debug, Clone)]
pub struct MailboxSpot {
    pub mailbox: onlinerpg_shared::mail::MailboxRef,
    pub position: Position,
    pub floor_level: i8,
}

mod estate_storage;

/// Versioned world bodies and collision shared by independent NPC views.
pub struct WorldCache {
    pub collision_revision: u64,
    passability_cache: PassabilityCache,
    houses: HashMap<String, HouseData>,
    dungeons: Vec<Arc<Dungeon>>,
    /// Runtime collision overlays per dungeon and depth.
    dungeon_doors: HashMap<(String, u8), HashSet<u32>>,
    dungeon_broken_props: HashMap<(String, u8), Vec<u32>>,
    /// Pushed rail carts: prop id → cells along the rail.
    dungeon_cart_offsets: HashMap<(String, u8), HashMap<u32, i32>>,
    /// Lifts off their upper floor, keyed by it.
    dungeon_lifts: HashMap<(String, u8), LiftState>,
    /// Opened chests stay solid but are no longer offered for looting.
    dungeon_opened_props: HashMap<(String, u8), HashSet<u32>>,
    house_views: HashMap<PlayerId, HashSet<String>>,
    house_revisions: HashMap<String, u64>,
    house_deleted: HashSet<String>,
    world_epoch: String,
    retired_epochs: HashSet<String>,
    dungeon_views: HashMap<PlayerId, HashSet<String>>,
    dungeon_revisions: HashMap<String, u64>,
    dungeon_cached: HashSet<String>,
    fetched_furniture_regions: HashSet<(i32, i32)>,
    pub(super) landmarks: Vec<landmarks::Landmark>,
    /// Static placements used to resolve furniture interactions.
    furniture_placements: HashMap<(i32, i32), Vec<FurniturePlacement>>,
    /// Open `swingDoor` objects by (region x, region z, placement id).
    object_doors: HashSet<(i32, i32, u32, u8)>,
    fence_views: HashMap<
        PlayerId,
        HashMap<onlinerpg_shared::fence::FenceEdge, onlinerpg_shared::fence::Fence>,
    >,
    fence_revisions: HashMap<String, u64>,
    fence_deleted: HashSet<String>,
    fence_bodies: HashMap<String, onlinerpg_shared::fence::Fence>,
    estate_chest_views: HashMap<PlayerId, HashSet<i64>>,
    estate_chests: HashMap<i64, EstateChest>,
    estate_chest_revisions: HashMap<i64, u64>,
    estate_chest_deleted: HashSet<i64>,
}

impl Default for WorldCache {
    fn default() -> Self {
        Self::new()
    }
}

impl WorldCache {
    pub fn world_epoch(&self) -> &str {
        &self.world_epoch
    }

    pub fn is_current_epoch(&self, epoch: &str) -> bool {
        self.world_epoch == epoch
    }
    pub fn ensure_world_epoch(&mut self, epoch: &str) -> bool {
        if self.retired_epochs.contains(epoch) {
            return false;
        }
        if self.world_epoch == epoch {
            return true;
        }
        if !self.world_epoch.is_empty() {
            self.retired_epochs.insert(self.world_epoch.clone());
        }
        let ids: Vec<_> = self.houses.keys().cloned().collect();
        for id in ids {
            self.remove_house(&id);
        }
        self.house_views.clear();
        self.house_revisions.clear();
        self.house_deleted.clear();
        self.dungeon_views.clear();
        self.dungeon_revisions.clear();
        self.dungeon_cached.clear();
        self.dungeon_doors.clear();
        self.dungeon_broken_props.clear();
        self.dungeon_cart_offsets.clear();
        self.dungeon_lifts.clear();
        self.dungeon_opened_props.clear();
        for dungeon in &self.dungeons {
            self.passability_cache
                .insert(dungeon_cache_key(&dungeon.id), dungeon.passability());
        }
        for region in self.furniture_placements.keys() {
            furniture::remove_passability(
                &mut self.passability_cache,
                &furniture::region_cache_key(region.0, region.1),
            );
        }
        self.landmarks.clear();
        self.furniture_placements.clear();
        self.fetched_furniture_regions.clear();
        self.object_doors.clear();
        self.fence_revisions.clear();
        self.fence_deleted.clear();
        self.fence_bodies.clear();
        let viewers: Vec<_> = self.fence_views.keys().copied().collect();
        for viewer in viewers {
            self.remove_fence_view(viewer);
        }
        self.clear_estate_chests();
        self.world_epoch = epoch.to_owned();
        true
    }

    pub fn houses_for(&self, viewer: PlayerId) -> impl Iterator<Item = &HouseData> {
        self.house_views
            .get(&viewer)
            .into_iter()
            .flatten()
            .filter_map(|id| self.houses.get(id))
    }

    pub fn view_complete(
        &self,
        viewer: PlayerId,
        view: &onlinerpg_shared::interest::WorldView,
    ) -> bool {
        view.subjects.keys().all(|subject| {
            if let Some(id) = subject.strip_prefix("house:") {
                self.houses.contains_key(id)
                    && self
                        .house_views
                        .get(&viewer)
                        .is_some_and(|ids| ids.contains(id))
            } else if let Some(id) = subject.strip_prefix("chest:") {
                id.parse().is_ok_and(|id| {
                    self.estate_chests.contains_key(&id)
                        && self
                            .estate_chest_views
                            .get(&viewer)
                            .is_some_and(|ids| ids.contains(&id))
                })
            } else if subject.starts_with("dungeon:") || subject.starts_with("prop:") {
                self.dungeon_cached.contains(subject)
                    && self
                        .dungeon_views
                        .get(&viewer)
                        .is_some_and(|ids| ids.contains(subject))
            } else {
                true
            }
        })
    }

    pub fn apply_dungeon_event(
        &mut self,
        viewer: PlayerId,
        event: &onlinerpg_shared::interest::WorldEvent,
    ) -> bool {
        use onlinerpg_shared::interest::InterestChange;
        let id = &event.subject;
        let view = self.dungeon_views.entry(viewer).or_default();
        if matches!(event.change, InterestChange::Leave | InterestChange::Delete) {
            view.remove(id);
            if self.dungeon_views.values().any(|view| view.contains(id)) {
                return false;
            }
            self.dungeon_cached.remove(id);
        } else {
            view.insert(id.clone());
            if self
                .dungeon_revisions
                .get(id)
                .is_some_and(|revision| *revision > event.revision)
            {
                return false;
            }
            self.dungeon_revisions.insert(id.clone(), event.revision);
            self.dungeon_cached.insert(id.clone());
        }
        true
    }

    pub fn remove_dungeon_view(&mut self, viewer: PlayerId) {
        let ids = self.dungeon_views.remove(&viewer).unwrap_or_default();
        for id in ids {
            if self.dungeon_views.values().any(|view| view.contains(&id)) {
                continue;
            }
            self.dungeon_cached.remove(&id);
            if id.starts_with("dungeon:") {
                self.set_door(&id, None);
                continue;
            }
            let parts: Vec<_> = id.rsplitn(4, ':').collect();
            let [index, depth, entrance, "prop"] = parts[..] else {
                continue;
            };
            if let (Ok(index), Ok(depth)) = (index.parse(), depth.parse()) {
                self.set_dungeon_prop(entrance, depth, index, false, false);
            }
        }
    }
    pub fn set_dungeon_prop(
        &mut self,
        id: &str,
        depth: u8,
        prop_id: u32,
        broken: bool,
        opened: bool,
    ) {
        let key = (id.to_owned(), depth);
        let props = self.dungeon_broken_props.entry(key).or_default();
        let was_broken = props.contains(&prop_id);
        if broken && !was_broken {
            props.push(prop_id);
        }
        if !broken {
            props.retain(|id| *id != prop_id);
        }
        if opened {
            self.add_dungeon_opened_prop(id, depth, prop_id);
        } else {
            self.remove_dungeon_opened_prop(id, depth, prop_id);
        }
        if was_broken != broken {
            self.rebuild_dungeon_floor(id, depth);
        }
    }

    pub fn set_dungeon_cart(&mut self, id: &str, depth: u8, prop_id: u32, offset: i32) {
        let carts = self
            .dungeon_cart_offsets
            .entry((id.to_owned(), depth))
            .or_default();
        let was = carts.get(&prop_id).copied().unwrap_or(0);
        if offset == 0 {
            carts.remove(&prop_id);
        } else {
            carts.insert(prop_id, offset);
        }
        if was != offset {
            self.rebuild_dungeon_floor(id, depth);
        }
    }

    pub fn set_dungeon_lift(&mut self, id: &str, depth: u8, state: LiftState) {
        let was = self
            .dungeon_lifts
            .insert((id.to_owned(), depth), state)
            .unwrap_or_default();
        for floor in was.changed_floors(state, depth) {
            self.rebuild_dungeon_floor(id, floor);
        }
    }

    pub fn dungeon_lift(&self, id: &str, depth: u8) -> LiftState {
        self.dungeon_lifts
            .get(&(id.to_owned(), depth))
            .copied()
            .unwrap_or_default()
    }

    pub fn new() -> Self {
        Self {
            collision_revision: 0,
            passability_cache: PassabilityCache::new(),
            houses: HashMap::new(),
            dungeons: Vec::new(),
            dungeon_doors: HashMap::new(),
            dungeon_broken_props: HashMap::new(),
            dungeon_cart_offsets: HashMap::new(),
            dungeon_lifts: HashMap::new(),
            dungeon_opened_props: HashMap::new(),
            house_views: HashMap::new(),
            house_revisions: HashMap::new(),
            house_deleted: HashSet::new(),
            world_epoch: String::new(),
            retired_epochs: HashSet::new(),
            dungeon_views: HashMap::new(),
            dungeon_revisions: HashMap::new(),
            dungeon_cached: HashSet::new(),
            fetched_furniture_regions: HashSet::new(),
            landmarks: Vec::new(),
            furniture_placements: HashMap::new(),
            object_doors: HashSet::new(),
            fence_views: HashMap::new(),
            fence_revisions: HashMap::new(),
            fence_deleted: HashSet::new(),
            fence_bodies: HashMap::new(),
            estate_chest_views: HashMap::new(),
            estate_chests: HashMap::new(),
            estate_chest_revisions: HashMap::new(),
            estate_chest_deleted: HashSet::new(),
        }
    }

    /// Generate every registry dungeon and register its passability — stair
    /// shafts included, so the shared A* walks from the surface down to the
    /// deepest floor with no extra machinery. Run once at startup, mirroring
    /// the server's own `init_passability`; the entries also give surface
    /// paths the entrance walls the server already collides against.
    pub fn register_dungeons(&mut self) {
        for dungeon in crate::dungeon::build_all() {
            onlinerpg_shared::dungeon::register_passability(
                &mut self.passability_cache,
                &dungeon.id,
                dungeon.passability(),
            );
            self.dungeons.push(Arc::new(dungeon));
        }
    }

    /// Adopt the server's maze variants (unlisted = 0). A changed dungeon
    /// loses its overlays; the surface door keeps its state.
    pub fn set_dungeon_variants(&mut self, variants: &[(String, u32)]) {
        for slot in &mut self.dungeons {
            let variant = variants
                .iter()
                .find(|(id, _)| *id == slot.id)
                .map_or(0, |(_, variant)| *variant);
            if slot.variant == variant {
                continue;
            }
            let dungeon = slot.redrawn(variant);
            let id = dungeon.id.clone();
            self.passability_cache
                .insert(dungeon_cache_key(&id), dungeon.passability());
            *slot = Arc::new(dungeon);
            self.dungeon_doors
                .retain(|(d, depth), _| *d != id || *depth == 0);
            self.dungeon_broken_props.retain(|(d, _), _| *d != id);
            self.dungeon_cart_offsets.retain(|(d, _), _| *d != id);
            self.dungeon_lifts.retain(|(d, _), _| *d != id);
            self.dungeon_opened_props.retain(|(d, _), _| *d != id);
            self.collision_revision = self.collision_revision.wrapping_add(1);
        }
    }

    /// Dungeon whose footprint covers (x, z), by the shared registry's
    /// footprint test — the same one the server admits us underground by.
    pub fn dungeon_at(&self, x: f32, z: f32) -> Option<Arc<Dungeon>> {
        let def = onlinerpg_shared::dungeon::entrance_at(x, z)?;
        self.dungeon_by_id(&def.id)
    }

    /// Dungeon with the closest entrance.
    pub fn nearest_dungeon(&self, x: f32, z: f32) -> Option<Arc<Dungeon>> {
        self.dungeons
            .iter()
            .min_by(|a, b| {
                let da = crate::geom::PlanarDelta::xz(x, z, a.entrance.x, a.entrance.z).dist;
                let db = crate::geom::PlanarDelta::xz(x, z, b.entrance.x, b.entrance.z).dist;
                da.total_cmp(&db)
            })
            .map(Arc::clone)
    }

    pub fn dungeon_by_id(&self, id: &str) -> Option<Arc<Dungeon>> {
        self.dungeons.iter().find(|d| d.id == id).map(Arc::clone)
    }

    /// Every registered dungeon: the watch panel draws their entrances, and
    /// name resolution and the world-state listing read it.
    pub fn all_dungeons(&self) -> &[Arc<Dungeon>] {
        &self.dungeons
    }

    pub fn open_dungeon_doors(&self, id: &str, depth: u8) -> HashSet<u32> {
        self.dungeon_doors
            .get(&(id.to_string(), depth))
            .cloned()
            .unwrap_or_default()
    }

    pub fn set_dungeon_door(&mut self, id: &str, depth: u8, door_id: u32, is_open: bool) {
        let set = self
            .dungeon_doors
            .entry((id.to_string(), depth))
            .or_default();
        // Re-broadcasts are common; rebuilding a floor's 6400 cells under the
        // shared write lock for a state we already hold is not worth it.
        let changed = if is_open {
            set.insert(door_id)
        } else {
            set.remove(&door_id)
        };
        if changed {
            self.rebuild_dungeon_floor(id, depth);
        }
    }

    pub fn set_dungeon_broken_props(&mut self, id: &str, depth: u8, broken: Vec<u32>) {
        let key = (id.to_string(), depth);
        if self.dungeon_broken_props.get(&key) == Some(&broken) {
            return;
        }
        self.dungeon_broken_props.insert(key, broken);
        self.rebuild_dungeon_floor(id, depth);
    }

    pub fn add_dungeon_broken_prop(&mut self, id: &str, depth: u8, prop_id: u32) {
        let broken = self
            .dungeon_broken_props
            .entry((id.to_string(), depth))
            .or_default();
        if broken.contains(&prop_id) {
            return;
        }
        broken.push(prop_id);
        self.rebuild_dungeon_floor(id, depth);
    }

    pub fn set_dungeon_opened_props(&mut self, id: &str, depth: u8, opened: Vec<u32>) {
        self.dungeon_opened_props
            .insert((id.to_string(), depth), opened.into_iter().collect());
    }

    pub fn add_dungeon_opened_prop(&mut self, id: &str, depth: u8, prop_id: u32) {
        self.dungeon_opened_props
            .entry((id.to_string(), depth))
            .or_default()
            .insert(prop_id);
    }

    pub fn remove_dungeon_opened_prop(&mut self, id: &str, depth: u8, prop_id: u32) {
        if let Some(opened) = self.dungeon_opened_props.get_mut(&(id.to_string(), depth)) {
            opened.remove(&prop_id);
        }
    }

    pub fn opened_dungeon_props(&self, id: &str, depth: u8) -> Option<&HashSet<u32>> {
        self.dungeon_opened_props.get(&(id.to_string(), depth))
    }

    /// Broken prop ids for one dungeon floor — `break_prop` checks this before
    /// walking out to a barrel someone already smashed.
    pub fn dungeon_broken_props(&self, id: &str, depth: u8) -> &[u32] {
        self.dungeon_broken_props
            .get(&(id.to_string(), depth))
            .map_or(&[], Vec::as_slice)
    }

    /// Whether a mover can stand in the cell holding `(x, z)` on `floor`. What
    /// the in-room sighting queries use to decide where a prop can be opened
    /// from.
    pub fn is_walkable(&self, x: f32, z: f32, floor: u8) -> bool {
        !pathfinding::is_cell_sealed(self.passability_cache(), x, z, floor, None)
    }

    fn compute_dungeon_floor_cells(&self, id: &str, depth: u8) -> Option<Vec<u8>> {
        let dungeon = self.dungeon_by_id(id)?;
        let key = (id.to_string(), depth);
        let empty_doors = HashSet::new();
        let open = self.dungeon_doors.get(&key).unwrap_or(&empty_doors);
        let broken = self
            .dungeon_broken_props
            .get(&key)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let carts: Vec<(u32, i32)> = self
            .dungeon_cart_offsets
            .get(&key)
            .map(|m| m.iter().map(|(&id, &o)| (id, o)).collect())
            .unwrap_or_default();
        onlinerpg_shared::pathfinding::dungeon_floor_cells(
            dungeon.layouts(),
            depth,
            broken,
            Some(open),
            &carts,
            FloorLifts::at(depth, |d| self.dungeon_lift(id, d)),
        )
    }

    fn swap_dungeon_floor_cells(&mut self, id: &str, depth: u8, cells: Vec<u8>) -> Option<Vec<u8>> {
        let floor_level = onlinerpg_shared::dungeon::passability_floor_for_depth(depth);
        let rp = self.passability_cache.get_mut(&dungeon_cache_key(id))?;
        let floor = rp
            .floors
            .iter_mut()
            .find(|f| f.floor_level == floor_level)?;
        Some(std::mem::replace(&mut floor.cells, cells))
    }

    fn rebuild_dungeon_floor(&mut self, id: &str, depth: u8) {
        self.collision_revision = self.collision_revision.wrapping_add(1);
        if let Some(cells) = self.compute_dungeon_floor_cells(id, depth) {
            set_floor_cells(&mut self.passability_cache, id, depth, cells);
        }
    }

    pub fn passability_cache(&self) -> &PassabilityCache {
        &self.passability_cache
    }

    pub fn update_fences(
        &mut self,
        viewer: PlayerId,
        added: &[onlinerpg_shared::fence::Fence],
        removed: &[onlinerpg_shared::fence::FenceEdge],
    ) {
        let view = self.fence_views.entry(viewer).or_default();
        let mut changed = false;
        for edge in removed {
            changed |= view.remove(edge).is_some();
        }
        for fence in added {
            if view.get(&fence.edge) != Some(fence) {
                view.insert(fence.edge, fence.clone());
                changed = true;
            }
        }
        if !changed {
            return;
        }
        self.collision_revision = self.collision_revision.wrapping_add(1);
        let fences: Vec<_> = view.values().cloned().collect();
        onlinerpg_shared::fence::sync_passability(
            &mut self.passability_cache,
            &format!("fence-view:{viewer}"),
            &fences,
        );
    }

    pub fn remove_fence_view(&mut self, viewer: PlayerId) {
        self.fence_views.remove(&viewer);
        self.passability_cache
            .remove(&format!("fence-view:{viewer}"));
    }

    pub fn apply_fence_event(
        &mut self,
        viewer: PlayerId,
        event: &onlinerpg_shared::interest::WorldEvent,
    ) {
        use onlinerpg_shared::interest::InterestChange;
        let known = self
            .fence_revisions
            .get(&event.subject)
            .copied()
            .unwrap_or(0);
        for message in &event.messages {
            let ServerMessage::FenceVisibility { added, removed } = message else {
                continue;
            };
            if event.change == InterestChange::Leave {
                self.update_fences(viewer, &[], removed);
                continue;
            }
            if known > event.revision
                || (known == event.revision && self.fence_deleted.contains(&event.subject))
            {
                if matches!(event.change, InterestChange::Enter | InterestChange::Update) {
                    if let Some(fence) = self.fence_bodies.get(&event.subject).cloned() {
                        self.update_fences(viewer, &[fence], &[]);
                    }
                }
                continue;
            }
            self.fence_revisions
                .insert(event.subject.clone(), event.revision);
            if event.change == InterestChange::Delete {
                self.fence_bodies.remove(&event.subject);
                self.fence_deleted.insert(event.subject.clone());
                let viewers: Vec<_> = self.fence_views.keys().copied().collect();
                for id in viewers {
                    self.update_fences(id, &[], removed);
                }
            } else {
                self.fence_deleted.remove(&event.subject);
                for fence in added {
                    self.fence_bodies
                        .insert(event.subject.clone(), fence.clone());
                    let viewers: Vec<_> = self
                        .fence_views
                        .iter()
                        .filter_map(|(id, view)| view.contains_key(&fence.edge).then_some(*id))
                        .collect();
                    for id in viewers {
                        self.update_fences(id, std::slice::from_ref(fence), &[]);
                    }
                }
                self.update_fences(viewer, added, &[]);
            }
        }
    }

    #[cfg(test)]
    pub fn houses(&self) -> &HashMap<String, HouseData> {
        &self.houses
    }

    pub fn is_indoors(&self, x: f32, z: f32, floor: u8) -> bool {
        self.house_at(x, z, floor as i8).is_some()
    }

    pub fn house_at(&self, x: f32, z: f32, floor: i8) -> Option<&str> {
        let floor = u8::try_from(floor).ok()?;
        self.houses
            .values()
            .find(|h| h.room_at(x, z, floor).is_some())
            .map(|h| h.id.as_str())
    }

    pub fn add_house(&mut self, house: HouseData) {
        self.collision_revision = self.collision_revision.wrapping_add(1);
        let rp = pathfinding::build_runtime_passability(&house);
        self.passability_cache.insert(house.id.clone(), rp);
        pathfinding::apply_door_overlays(&mut self.passability_cache, &house);
        self.houses.insert(house.id.clone(), house);
    }

    pub fn remove_house(&mut self, house_id: &str) {
        self.collision_revision = self.collision_revision.wrapping_add(1);
        self.houses.remove(house_id);
        self.passability_cache.remove(house_id);
    }

    pub fn remove_house_view(&mut self, viewer: PlayerId) {
        let ids = self.house_views.remove(&viewer).unwrap_or_default();
        for id in ids {
            if !self.house_views.values().any(|view| view.contains(&id)) {
                self.remove_house(&id);
            }
        }
    }

    pub fn apply_house_event(
        &mut self,
        viewer: PlayerId,
        epoch: &str,
        event: &onlinerpg_shared::interest::WorldEvent,
    ) {
        use onlinerpg_shared::interest::InterestChange;
        let Some(id) = event.subject.strip_prefix("house:") else {
            return;
        };
        if !self.ensure_world_epoch(epoch) {
            return;
        }
        match event.change {
            InterestChange::Leave => {
                if let Some(view) = self.house_views.get_mut(&viewer) {
                    view.remove(id);
                }
                if !self.house_views.values().any(|view| view.contains(id)) {
                    self.remove_house(id);
                }
            }
            InterestChange::Delete => {
                if self
                    .house_revisions
                    .get(id)
                    .is_some_and(|rev| *rev > event.revision)
                {
                    return;
                }
                self.house_revisions.insert(id.to_owned(), event.revision);
                self.house_deleted.insert(id.to_owned());
                for view in self.house_views.values_mut() {
                    view.remove(id);
                }
                self.remove_house(id);
            }
            InterestChange::Enter | InterestChange::Update => {
                if self.house_deleted.contains(id)
                    && self
                        .house_revisions
                        .get(id)
                        .is_some_and(|rev| *rev >= event.revision)
                {
                    return;
                }
                self.house_views
                    .entry(viewer)
                    .or_default()
                    .insert(id.to_owned());
                if self
                    .house_revisions
                    .get(id)
                    .is_some_and(|rev| *rev >= event.revision)
                    && self.houses.contains_key(id)
                {
                    return;
                }
                if self
                    .house_revisions
                    .get(id)
                    .is_some_and(|rev| *rev > event.revision)
                {
                    return;
                }
                self.house_revisions.insert(id.to_owned(), event.revision);
                self.house_deleted.remove(id);
                for message in &event.messages {
                    match message {
                        ServerMessage::HouseUpdated { house }
                        | ServerMessage::HouseSpawned { house } => self.add_house(house.clone()),
                        ServerMessage::DoorState { door, is_open } => self.set_door(door, *is_open),
                        _ => {}
                    }
                }
            }
        }
    }

    pub fn unfetched_furniture_regions(&self, wanted: &mut HashSet<(i32, i32)>) {
        wanted.retain(|r| !self.fetched_furniture_regions.contains(r));
    }

    pub fn mark_furniture_fetched(&mut self, region: (i32, i32)) {
        self.fetched_furniture_regions.insert(region);
    }

    /// `ObjectRegionsChanged`: these regions are fetched again.
    pub fn forget_furniture_regions(&mut self, regions: &[(i32, i32)]) {
        self.landmarks.retain(|l| !regions.contains(&l.region));
        for region in regions {
            self.fetched_furniture_regions.remove(region);
        }
    }

    /// Register (or replace) a region's solid furniture in the passability cache
    /// so the bot paths around it, mirroring the browser's
    /// `passability_set_furniture` (same `furniture:rx,rz` key + shared
    /// `furniture` resolution). Empty/non-solid regions clear the entry.
    pub fn sync_furniture(&mut self, rx: i32, rz: i32, mut placements: Vec<FurniturePlacement>) {
        let region = (rx, rz);
        self.landmarks.retain(|l| l.region != region);
        for p in &mut placements {
            if let Some(landmark) = landmarks::Landmark::new(region, p) {
                self.landmarks.push(landmark);
            }
            p.open_doors = self
                .object_doors
                .iter()
                .filter(|&&(x, z, id, _)| (x, z, id) == (rx, rz, p.id))
                .fold(0, |mask, &(.., door)| {
                    mask | 1u8.checked_shl(door.into()).unwrap_or(0)
                });
        }
        let key = furniture::region_cache_key(rx, rz);
        furniture::sync_passability(&mut self.passability_cache, &key, &placements);
        self.furniture_placements.insert(region, placements);
    }

    pub fn is_door_open(&self, door: &DoorId) -> bool {
        match door {
            DoorId::House {
                house_id,
                room_index,
                wall_dir,
                segment_index,
            } => self
                .houses
                .get(house_id)
                .and_then(|h| h.rooms.get(*room_index as usize))
                .and_then(|r| r.wall(*wall_dir).get(*segment_index as usize))
                .is_some_and(|w| w.is_open),
            DoorId::Dungeon {
                entrance_id,
                depth,
                door_id,
            } => self
                .dungeon_doors
                .iter()
                .find(|((id, d), _)| id == entrance_id && d == depth)
                .is_some_and(|(_, set)| set.contains(door_id)),
            DoorId::Object {
                rx,
                rz,
                object_id,
                door,
            } => self.object_doors.contains(&(*rx, *rz, *object_id, *door)),
        }
    }

    /// Apply a `DoorState`; a door that left view counts as shut.
    pub fn set_door(&mut self, door: &str, is_open: Option<bool>) {
        let is_open = is_open.unwrap_or(false);
        match DoorId::parse(door) {
            Some(DoorId::House {
                house_id,
                room_index,
                wall_dir,
                segment_index,
            }) => {
                self.set_house_door(
                    &house_id,
                    room_index,
                    wall_dir,
                    segment_index as usize,
                    is_open,
                );
            }
            Some(DoorId::Dungeon {
                entrance_id,
                depth,
                door_id,
            }) => self.set_dungeon_door(&entrance_id, depth, door_id, is_open),
            Some(DoorId::Object {
                rx,
                rz,
                object_id,
                door,
            }) => self.set_object_door((rx, rz, object_id, door), is_open),
            None => {}
        }
    }

    /// Run `f` on the passability a shut door would leave if it stood open.
    pub fn with_door_open<R>(
        &mut self,
        door: &DoorId,
        f: impl FnOnce(&pathfinding::PassabilityCache) -> R,
    ) -> R {
        self.with_doors_open(&[door], f)
    }

    /// Run `f` with every listed shut door temporarily open, restoring prior
    /// passability and revision on return or unwind.
    pub fn with_doors_open<R>(
        &mut self,
        doors: &[&DoorId],
        f: impl FnOnce(&pathfinding::PassabilityCache) -> R,
    ) -> R {
        struct RestoreGuard<'a> {
            world: &'a mut WorldCache,
            saved_rev: u64,
            opened_house: Vec<(String, u32, WallDirection, usize)>,
            opened_dungeon: Vec<(String, u8, u32)>,
            saved_dungeon_cells: Vec<(String, u8, Vec<u8>)>,
            opened_object: Vec<(i32, i32, u32, u8)>,
            dirty_furniture_regions: HashSet<(i32, i32)>,
        }

        impl Drop for RestoreGuard<'_> {
            fn drop(&mut self) {
                for (house_id, room_index, wall_dir, seg) in self.opened_house.drain(..) {
                    self.world
                        .set_house_door(&house_id, room_index, wall_dir, seg, false);
                }
                for (id, depth, door_id) in self.opened_dungeon.drain(..) {
                    if let Some(set) = self.world.dungeon_doors.get_mut(&(id, depth)) {
                        set.remove(&door_id);
                    }
                }
                for (id, depth, cells) in self.saved_dungeon_cells.drain(..) {
                    set_floor_cells(&mut self.world.passability_cache, &id, depth, cells);
                }
                for key in self.opened_object.drain(..) {
                    self.world.object_doors.remove(&key);
                }
                for (rx, rz) in self.dirty_furniture_regions.drain() {
                    self.world.rebuild_furniture_region(rx, rz);
                }
                self.world.collision_revision = self.saved_rev;
            }
        }

        let saved_rev = self.collision_revision;
        let mut guard = RestoreGuard {
            world: self,
            saved_rev,
            opened_house: Vec::new(),
            opened_dungeon: Vec::new(),
            saved_dungeon_cells: Vec::new(),
            opened_object: Vec::new(),
            dirty_furniture_regions: HashSet::new(),
        };
        let mut dirty_dungeon_floors = HashSet::new();

        for door in doors {
            match door {
                DoorId::House {
                    house_id,
                    room_index,
                    wall_dir,
                    segment_index,
                } => {
                    let seg = *segment_index as usize;
                    if guard
                        .world
                        .set_house_door(house_id, *room_index, *wall_dir, seg, true)
                    {
                        guard
                            .opened_house
                            .push((house_id.clone(), *room_index, *wall_dir, seg));
                    }
                }
                DoorId::Dungeon {
                    entrance_id,
                    depth,
                    door_id,
                } => {
                    let key = (entrance_id.clone(), *depth);
                    if guard
                        .world
                        .dungeon_doors
                        .entry(key.clone())
                        .or_default()
                        .insert(*door_id)
                    {
                        guard
                            .opened_dungeon
                            .push((entrance_id.clone(), *depth, *door_id));
                        dirty_dungeon_floors.insert(key);
                    }
                }
                DoorId::Object {
                    rx,
                    rz,
                    object_id,
                    door,
                } => {
                    let key = (*rx, *rz, *object_id, *door);
                    if guard.world.object_doors.insert(key) {
                        guard.opened_object.push(key);
                        guard.dirty_furniture_regions.insert((*rx, *rz));
                    }
                }
            }
        }

        for (id, depth) in dirty_dungeon_floors {
            if let Some(cells) = guard.world.compute_dungeon_floor_cells(&id, depth) {
                if let Some(prev) = guard.world.swap_dungeon_floor_cells(&id, depth, cells) {
                    guard.saved_dungeon_cells.push((id, depth, prev));
                }
            }
        }
        for &(rx, rz) in &guard.dirty_furniture_regions {
            guard.world.rebuild_furniture_region(rx, rz);
        }

        f(&guard.world.passability_cache)
    }

    fn rebuild_furniture_region(&mut self, rx: i32, rz: i32) -> bool {
        let Some(placements) = self.furniture_placements.remove(&(rx, rz)) else {
            return false;
        };
        self.sync_furniture(rx, rz, placements);
        true
    }

    fn set_object_door(&mut self, key @ (rx, rz, ..): (i32, i32, u32, u8), is_open: bool) {
        let changed = if is_open {
            self.object_doors.insert(key)
        } else {
            self.object_doors.remove(&key)
        };
        if changed && self.rebuild_furniture_region(rx, rz) {
            self.collision_revision = self.collision_revision.wrapping_add(1);
        }
    }

    /// Shut object doors on `floor` with their doorway segments.
    pub fn closed_object_doors(&self, floor: u8) -> Vec<(DoorId, [f32; 4])> {
        self.furniture_placements
            .iter()
            .flat_map(|(&(rx, rz), group)| group.iter().map(move |p| (rx, rz, p)))
            .filter(|(_, _, p)| p.floor_level == floor)
            .flat_map(|(rx, rz, p)| {
                onlinerpg_shared::shelter::doorways(p)
                    .into_iter()
                    .filter(|(door, _)| p.open_doors >> door & 1 == 0)
                    .map(move |(door, segment)| (DoorId::object(rx, rz, p.id, door), segment))
            })
            .collect()
    }

    /// The `type_id` placement with editor id `object_id` nearest `(x, z)`,
    /// within `max_dist`. Ids are unique only within their region file, so
    /// the type and distance bound are what disambiguate.
    pub fn furniture_placement_near(
        &self,
        type_id: &str,
        object_id: u32,
        x: f32,
        z: f32,
        max_dist: f32,
    ) -> Option<&FurniturePlacement> {
        let max_d2 = max_dist * max_dist;
        let d2 = |p: &FurniturePlacement| (p.x - x).powi(2) + (p.z - z).powi(2);
        self.furniture_placements
            .values()
            .flatten()
            .filter(|p| p.id == object_id && p.type_id == type_id && d2(p) <= max_d2)
            .min_by(|a, b| d2(a).total_cmp(&d2(b)))
    }

    /// Chairs within `radius` of `(x, z)` on `floor`, in the same building (or outdoors with it).
    pub fn chairs_near(
        &self,
        x: f32,
        z: f32,
        floor: u8,
        radius: f32,
    ) -> impl Iterator<Item = &FurniturePlacement> {
        let building = self.house_at(x, z, floor as i8);
        self.furniture_placements
            .values()
            .flatten()
            .filter(move |c| {
                c.floor_level == floor
                    && c.type_id == super::SIT_OBJECT_TYPE
                    && (c.x - x).powi(2) + (c.z - z).powi(2) <= radius * radius
            })
            .filter(move |c| self.house_at(c.x, c.z, floor as i8) == building)
    }

    /// Chairs at a table within `radius` of `(x, z)`, in the same building.
    pub fn dining_chairs_near(
        &self,
        x: f32,
        z: f32,
        floor: u8,
        radius: f32,
    ) -> Vec<FurniturePlacement> {
        use onlinerpg_shared::meal::{CHAIR_TABLE_RADIUS_M, TABLE};
        self.chairs_near(x, z, floor, radius)
            .filter(|c| {
                self.furniture_placements.values().flatten().any(|t| {
                    t.floor_level == floor
                        && t.type_id == TABLE
                        && (t.x - c.x).powi(2) + (t.z - c.z).powi(2) <= CHAIR_TABLE_RADIUS_M.powi(2)
                })
            })
            .cloned()
            .collect()
    }

    fn placements_within<'a>(
        &'a self,
        from: &'a Position,
        max_dist: f32,
        is_type: impl Fn(&str) -> bool + 'a,
    ) -> impl Iterator<Item = (f32, &'a FurniturePlacement)> + 'a {
        self.furniture_placements
            .values()
            .flatten()
            .filter(move |p| is_type(&p.type_id))
            .filter_map(move |p| {
                let at = Position {
                    x: p.x,
                    y: p.y,
                    z: p.z,
                };
                let dist = from.dist_xz_sq(&at).sqrt();
                (dist <= max_dist).then_some((dist, p))
            })
    }

    fn boards_within<'a>(
        &'a self,
        from: &'a Position,
        max_dist: f32,
    ) -> impl Iterator<Item = (f32, &'a FurniturePlacement)> + 'a {
        self.placements_within(
            from,
            max_dist,
            onlinerpg_shared::notice_board::is_notice_board,
        )
    }

    /// Notice boards within `max_dist` of `from` with their distance, nearest first.
    pub fn notice_boards_near(
        &self,
        from: &Position,
        max_dist: f32,
    ) -> Vec<(f32, FurniturePlacement)> {
        let mut boards: Vec<_> = self
            .boards_within(from, max_dist)
            .map(|(dist, p)| (dist, p.clone()))
            .collect();
        boards.sort_by(|a, b| a.0.total_cmp(&b.0));
        boards
    }

    /// Notice board `board_id` nearest `from`, within `max_dist`.
    pub fn notice_board(
        &self,
        board_id: u32,
        from: &Position,
        max_dist: f32,
    ) -> Option<FurniturePlacement> {
        self.boards_within(from, max_dist)
            .filter(|(_, p)| p.id == board_id)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, p)| p.clone())
    }

    /// The nearest watch gear rack within `max_dist`: its object id, place and floor.
    pub fn watch_rack_near(&self, from: &Position, max_dist: f32) -> Option<(u32, Position, i8)> {
        self.placements_within(from, max_dist, |type_id| {
            type_id == onlinerpg_shared::schedule::WATCH_GEAR_RACK
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, p)| {
            let at = Position {
                x: p.x,
                y: p.y,
                z: p.z,
            };
            (p.id, at, p.floor_level as i8)
        })
    }

    /// Village and estate mailboxes within `max_dist` of `from`, nearest first.
    pub fn mailboxes_near(&self, from: &Position, max_dist: f32) -> Vec<(f32, MailboxSpot)> {
        use onlinerpg_shared::mail::{is_mailbox, is_mailbox_furniture, MailboxRef};
        let village = self
            .furniture_placements
            .values()
            .flatten()
            .filter(|p| is_mailbox(&p.type_id))
            .map(|p| MailboxSpot {
                mailbox: MailboxRef::Village { object_id: p.id },
                position: Position {
                    x: p.x,
                    y: p.y,
                    z: p.z,
                },
                floor_level: p.floor_level as i8,
            });
        let estate = self
            .estate_chests
            .values()
            .filter(|c| is_mailbox_furniture(&c.item_def_id))
            .map(|c| MailboxSpot {
                mailbox: MailboxRef::Estate { furniture_id: c.id },
                position: c.position,
                floor_level: c.floor_level,
            });
        let mut near: Vec<_> = village
            .chain(estate)
            .filter_map(|m| {
                let dist = from.dist_xz_sq(&m.position).sqrt();
                (dist <= max_dist).then_some((dist, m))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near
    }

    fn set_house_door(
        &mut self,
        house_id: &str,
        room_index: u32,
        wall_dir: WallDirection,
        segment_index: usize,
        is_open: bool,
    ) -> bool {
        let Some(house) = self.houses.get_mut(house_id) else {
            return false;
        };
        let Some(room) = house.rooms.get_mut(room_index as usize) else {
            return false;
        };
        let Some(wall) = room.wall_mut(wall_dir).get_mut(segment_index) else {
            return false;
        };
        if !wall.variant.is_door() {
            return false;
        }
        let changed = wall.is_open != is_open;
        if changed {
            self.collision_revision = self.collision_revision.wrapping_add(1);
        }
        wall.is_open = is_open;
        pathfinding::update_door_edge(
            &mut self.passability_cache,
            house_id,
            room,
            wall_dir,
            segment_index,
            is_open,
        );
        changed
    }
}

#[cfg(test)]
mod interest_tests {
    use super::*;
    use onlinerpg_shared::housing::PassabilityGrid;
    use onlinerpg_shared::interest::{InterestChange, WorldEvent};

    fn house(x: f32) -> HouseData {
        HouseData {
            id: "a".into(),
            owner_id: "owner".into(),
            source_scroll_id: None,
            style: 0,
            origin: Position { x, y: 0.0, z: 0.0 },
            rooms: vec![],
            passability: vec![PassabilityGrid {
                floor_level: 0,
                origin_x: 0,
                origin_z: 0,
                width: 1,
                depth: 1,
                cells: vec![15],
            }],
        }
    }

    fn event(revision: u64, change: InterestChange, x: f32) -> WorldEvent {
        WorldEvent {
            subject: "house:a".into(),
            revision,
            change,
            messages: vec![ServerMessage::HouseUpdated { house: house(x) }],
        }
    }

    #[test]
    fn duplicate_fence_events_preserve_routes_and_shared_collision() {
        use onlinerpg_shared::fence::{Fence, FenceAxis, FenceEdge};
        let mut cache = WorldCache::new();
        let (a, b) = (PlayerId::from(1), PlayerId::from(2));
        let mut fence = Fence {
            edge: FenceEdge {
                x: 2,
                z: 1,
                axis: FenceAxis::Z,
            },
            y: 0.0,
            owner_id: 1,
        };
        let mut event = WorldEvent {
            subject: "fence:2,1:Z".into(),
            revision: 1,
            change: InterestChange::Enter,
            messages: vec![ServerMessage::FenceVisibility {
                added: vec![fence.clone()],
                removed: vec![],
            }],
        };
        for viewer in [a, b] {
            cache.apply_fence_event(viewer, &event);
        }
        let revision = cache.collision_revision;
        for viewer in [a, b] {
            cache.apply_fence_event(viewer, &event);
        }
        assert_eq!(cache.collision_revision, revision);

        fence.y = 1.0;
        event.revision = 2;
        event.change = InterestChange::Update;
        event.messages = vec![ServerMessage::FenceVisibility {
            added: vec![fence.clone()],
            removed: vec![],
        }];
        cache.apply_fence_event(a, &event);
        assert!(cache.collision_revision > revision);
        let revision = cache.collision_revision;
        cache.apply_fence_event(b, &event);
        assert_eq!(cache.collision_revision, revision);
        for viewer in [a, b] {
            assert_eq!(cache.fence_views[&viewer][&fence.edge], fence);
        }

        event.change = InterestChange::Leave;
        event.messages = vec![ServerMessage::FenceVisibility {
            added: vec![],
            removed: vec![fence.edge],
        }];
        cache.apply_fence_event(a, &event);
        let revision = cache.collision_revision;
        cache.apply_fence_event(a, &event);
        assert_eq!(cache.collision_revision, revision);
        assert!(!cache
            .passability_cache
            .contains_key(&format!("fence-view:{a}")));
        assert!(cache
            .passability_cache
            .contains_key(&format!("fence-view:{b}")));

        event.revision = 3;
        event.change = InterestChange::Delete;
        cache.apply_fence_event(b, &event);
        assert!(cache.collision_revision > revision);
        assert!(!cache
            .passability_cache
            .contains_key(&format!("fence-view:{b}")));
        let revision = cache.collision_revision;
        cache.apply_fence_event(b, &event);
        assert_eq!(cache.collision_revision, revision);
    }

    #[test]
    fn independent_views_merge_revisions_and_keep_other_view_collision() {
        let mut cache = WorldCache::new();
        let (a, b) = (PlayerId::from(1), PlayerId::from(2));
        cache.apply_house_event(a, "epoch", &event(1, InterestChange::Enter, 0.0));
        cache.apply_house_event(b, "epoch", &event(2, InterestChange::Enter, 10.0));
        cache.apply_house_event(a, "epoch", &event(1, InterestChange::Update, 0.0));
        assert_eq!(cache.houses_for(a).next().unwrap().origin.x, 10.0);
        cache.apply_house_event(a, "epoch", &event(1, InterestChange::Leave, 0.0));
        assert_eq!(cache.houses_for(a).count(), 0);
        assert_eq!(cache.houses_for(b).count(), 1);
        assert!(cache.passability_cache.contains_key("a"));
        cache.remove_house_view(b);
        assert!(cache.houses.is_empty());
        assert!(!cache.passability_cache.contains_key("a"));
    }

    #[test]
    fn stale_enter_after_last_view_leaves_requires_a_fresh_snapshot() {
        let mut cache = WorldCache::new();
        let viewer = PlayerId::from(1);
        cache.apply_house_event(viewer, "epoch", &event(5, InterestChange::Enter, 10.0));
        cache.remove_house_view(viewer);
        cache.apply_house_event(viewer, "epoch", &event(4, InterestChange::Enter, 0.0));
        let mut view = onlinerpg_shared::interest::WorldView::default();
        view.subjects.insert("house:a".into(), 4);
        assert!(!cache.view_complete(viewer, &view));
        cache.apply_house_event(viewer, "epoch", &event(5, InterestChange::Enter, 10.0));
        assert!(cache.view_complete(viewer, &view));

        let mut door = WorldEvent {
            subject: "dungeon:old_crypt:1:7".into(),
            revision: 8,
            change: InterestChange::Enter,
            messages: vec![],
        };
        assert!(cache.apply_dungeon_event(viewer, &door));
        cache.remove_dungeon_view(viewer);
        door.revision = 7;
        assert!(!cache.apply_dungeon_event(viewer, &door));
        view.subjects.insert(door.subject.clone(), 7);
        assert!(!cache.view_complete(viewer, &view));
        door.revision = 8;
        assert!(cache.apply_dungeon_event(viewer, &door));
        assert!(cache.view_complete(viewer, &view));
    }

    #[test]
    fn tombstones_and_retired_epochs_prevent_late_resurrection() {
        let mut cache = WorldCache::new();
        let viewer = PlayerId::from(1);
        cache.apply_house_event(viewer, "old", &event(3, InterestChange::Enter, 0.0));
        cache.apply_house_event(viewer, "old", &event(4, InterestChange::Delete, 0.0));
        for revision in [3, 4] {
            cache.apply_house_event(viewer, "old", &event(revision, InterestChange::Enter, 0.0));
        }
        assert!(cache.houses.is_empty());
        cache.apply_house_event(viewer, "new", &event(1, InterestChange::Enter, 10.0));
        cache.apply_house_event(viewer, "old", &event(100, InterestChange::Delete, 0.0));
        assert_eq!(cache.houses_for(viewer).next().unwrap().origin.x, 10.0);
    }

    #[test]
    fn dungeon_leave_does_not_clear_another_connections_door() {
        let mut cache = WorldCache::new();
        let (a, b) = (PlayerId::from(1), PlayerId::from(2));
        let mut event = WorldEvent {
            subject: "dungeon:old_crypt:1:7".into(),
            revision: 5,
            change: InterestChange::Enter,
            messages: vec![],
        };
        assert!(cache.apply_dungeon_event(a, &event));
        assert!(cache.apply_dungeon_event(b, &event));
        cache.set_dungeon_door("old_crypt", 1, 7, true);
        event.change = InterestChange::Leave;
        assert!(!cache.apply_dungeon_event(a, &event));
        assert!(cache.open_dungeon_doors("old_crypt", 1).contains(&7));
        cache.remove_dungeon_view(b);
        assert!(!cache.open_dungeon_doors("old_crypt", 1).contains(&7));
    }

    #[test]
    fn a_named_variant_redraws_the_dungeon_and_an_empty_list_restores_it() {
        use onlinerpg_shared::dungeon::{
            generate_dungeon_for, generate_dungeon_variant, layout_hash,
        };
        let mut cache = WorldCache::new();
        cache.register_dungeons();
        let cells = |cache: &WorldCache| {
            cache
                .passability_cache()
                .get(&dungeon_cache_key("old_crypt"))
                .unwrap()
                .floors
                .iter()
                .map(|f| f.cells.clone())
                .collect::<Vec<_>>()
        };
        let fixed_cells = cells(&cache);
        cache.set_dungeon_door("old_crypt", 0, 0, true);
        cache.set_dungeon_door("old_crypt", 1, 7, true);
        cache.add_dungeon_broken_prop("old_crypt", 1, 0);
        let revision = cache.collision_revision;

        cache.set_dungeon_variants(&[("old_crypt".to_string(), 7)]);
        let crypt = cache.dungeon_by_id("old_crypt").unwrap();
        assert_eq!(
            layout_hash(crypt.layouts()),
            layout_hash(&generate_dungeon_variant("old_crypt", 7))
        );
        assert_eq!(
            cells(&cache),
            crypt
                .passability()
                .floors
                .iter()
                .map(|f| f.cells.clone())
                .collect::<Vec<_>>()
        );
        assert_ne!(cells(&cache), fixed_cells);
        assert_ne!(cache.collision_revision, revision);
        assert!(cache.open_dungeon_doors("old_crypt", 0).contains(&0));
        assert!(cache.open_dungeon_doors("old_crypt", 1).is_empty());
        assert!(cache.dungeon_broken_props("old_crypt", 1).is_empty());
        let orc = cache.dungeon_by_id("orc_warrens").unwrap();
        assert_eq!(
            layout_hash(orc.layouts()),
            layout_hash(&generate_dungeon_for("orc_warrens"))
        );

        cache.set_dungeon_variants(&[]);
        assert_eq!(
            layout_hash(cache.dungeon_by_id("old_crypt").unwrap().layouts()),
            layout_hash(&generate_dungeon_for("old_crypt"))
        );
        assert_eq!(cells(&cache), fixed_cells);
    }

    #[test]
    fn a_new_world_epoch_shuts_object_doors() {
        let hall = FurniturePlacement {
            id: 121,
            type_id: "union_hall".into(),
            x: 100.0,
            y: 0.0,
            z: 100.0,
            rotation_deg: 0.0,
            floor_level: 0,
            open_doors: 0,
        };
        let mut cache = WorldCache::new();
        assert!(cache.ensure_world_epoch("first"));
        cache.sync_furniture(0, 0, vec![hall.clone()]);
        cache.set_door("object:0:0:121:0", Some(true));
        cache.set_door("object:0:0:121:1", Some(true));
        assert!(cache.closed_object_doors(0).is_empty());
        cache.set_door("object:0:0:121:0", Some(false));
        assert_eq!(cache.closed_object_doors(0).len(), 1);

        assert!(cache.ensure_world_epoch("second"));
        cache.sync_furniture(0, 0, vec![hall]);
        assert_eq!(cache.closed_object_doors(0).len(), 2);
    }

    #[test]
    fn a_new_world_epoch_asks_for_furniture_again() {
        let mut cache = WorldCache::new();
        cache.mark_furniture_fetched((0, 0));

        assert!(cache.ensure_world_epoch("first"));

        let mut wanted = HashSet::from([(0, 0)]);
        cache.unfetched_furniture_regions(&mut wanted);
        assert_eq!(wanted, HashSet::from([(0, 0)]));
    }
}
