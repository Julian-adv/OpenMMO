mod dungeon_tests;
mod estate_storage_tests;
mod events_tests;
mod inventory_tests;
mod mail_tests;
mod movement_tests;
mod music_tests;
mod notice_board_tests;
mod social_tests;
mod stall_tests;
mod teleport_tests;
mod world_tests;

use super::*;
use onlinerpg_shared::housing::{RoomData, RoomType};

pub(crate) struct NoTiles;

#[async_trait::async_trait]
impl onlinerpg_terrain::height::HeightTiles for NoTiles {
    async fn read_heightmap(&self, _tx: i32, _tz: i32) -> std::io::Result<Vec<u8>> {
        Err(std::io::Error::other("no terrain in tests"))
    }
}

#[async_trait::async_trait]
impl onlinerpg_terrain::water::WaterTiles for NoTiles {
    async fn read_water_field(&self, _tx: i32, _tz: i32) -> std::io::Result<Option<Vec<u8>>> {
        Ok(None)
    }
}

#[async_trait::async_trait]
impl crate::splat::SplatTiles for NoTiles {
    async fn read_splat(&self, _tx: i32, _tz: i32) -> std::io::Result<Vec<u8>> {
        Err(std::io::Error::other("no terrain in tests"))
    }
}

pub(crate) fn synchronize_view(state: &mut SharedState) {
    state.world_view.synchronized = true;
    state.world_view.position = state.self_player.as_ref().map(|player| player.position);
    state.world_view.floor_level = state.self_floor_level;
}

pub(crate) fn test_state() -> (SharedState, mpsc::Receiver<ClientMessage>) {
    let (tx, rx) = mpsc::channel(8);
    let state = SharedState::new(
        Vec::new(),
        tx,
        Arc::new(HeightSampler::new(NoTiles)),
        Arc::new(onlinerpg_terrain::water::WaterSampler::new(NoTiles)),
        Arc::new(crate::splat::SplatSampler::new(NoTiles)),
        Arc::new(std::sync::RwLock::new(WorldCache::new())),
        None,
    );
    (state, rx)
}

pub(crate) fn progress_at(
    request_id: u32,
    x: f32,
    z: f32,
    status: onlinerpg_shared::messages::MoveStatus,
) -> ServerMessage {
    ServerMessage::PlayerMoveProgress {
        request_id,
        server_time_ms: 1,
        position: p(x, 1.3, z),
        rotation: 0.0,
        floor_level: 0,
        next_waypoint: 1,
        speed: 0.0,
        status,
    }
}

pub(crate) fn p(x: f32, y: f32, z: f32) -> Position {
    Position { x, y, z }
}

pub(crate) fn monster(id: &str) -> Monster {
    Monster {
        id: id.to_string(),
        monster_type: "slime".to_string(),
        position: p(0.0, 0.0, 0.0),
        rotation: 0.0,
        state: MonsterState::Idle,

        health: 10,
        max_health: 10,
        floor_level: 0,
        level_override: None,
        aggressive: false,
        dormant: false,
        scale: None,
        lifecycle: Default::default(),
        last_attack_at: 0,
        siege: None,
    }
}

pub(crate) fn bag_item(id: u64, def: &str, qty: u32) -> onlinerpg_shared::inventory::ItemInstance {
    onlinerpg_shared::inventory::ItemInstance {
        instance_id: id,
        item_def_id: def.to_string(),
        quantity: qty,
        enchant: 0,
        cape_color: None,
        cape_texture: None,
        locked: false,
        lent: false,
    }
}

pub(crate) fn ground_item(id: u64, def: &str, x: f32, z: f32, floor: i8) -> GroundItem {
    GroundItem {
        instance_id: id,
        item_def_id: def.to_string(),
        position: p(x, 0.0, z),
        floor_level: floor,
        quantity: 1,
        enchant: 0,
        dropped_by: None,
        claimed_by: None,
        cape_color: None,
        cape_texture: None,
    }
}

/// A `ground_item` a player put down, as a tip test sees it.
fn dropped_item(id: u64, def: &str, x: f32, z: f32, by: PlayerId) -> GroundItem {
    GroundItem {
        dropped_by: Some(by),
        ..ground_item(id, def, x, z, 0)
    }
}

/// Us at (0.5, 0.5) carrying `scroll` as instance 100.
pub(crate) fn teleport_state(scroll: &str) -> (SharedState, mpsc::Receiver<ClientMessage>) {
    let (mut s, rx) = test_state();
    s.self_player = Some(test_player(0.5, 0.5));
    s.self_player_id = Some(1.into());
    s.self_bag.push(bag_item(100, scroll, 1));
    (s, rx)
}

pub(crate) fn test_player(x: f32, z: f32) -> Player {
    Player {
        id: PlayerId::from(1),
        name: "Me".to_string(),
        position: p(x, 0.0, z),
        rotation: 0.0,
        level: 1,
        health: 10,
        max_health: 10,
        class: onlinerpg_shared::CharacterClass::Rogue,
        gender: Default::default(),
        appearance: Default::default(),
        is_official_npc: false,
        radiance_on: false,
        raging: false,
        floor_level: 0,
        object_type: None,
        gear: Default::default(),
        object_id: None,
        last_combat_at: 0,
        drank_at: 0,
        client_kind: Default::default(),
        mount: None,
        pet: None,
        ready_at: 0,
        invulnerable: false,
        invisible: false,
        max_health_bonus: 0,
        max_health_per_level: 0,
        temp_health: 0,
        wet: false,
        petrified: false,
        title: None,
        family: None,
        rank: None,
    }
}

pub(crate) fn dungeon_state() -> (
    SharedState,
    Arc<crate::dungeon::Dungeon>,
    mpsc::Receiver<ClientMessage>,
) {
    dungeon_state_at(-1450.0, 4720.0)
}

/// Like `dungeon_state`, in the dungeon whose chest room holds clutter.
fn cluttered_dungeon_state() -> (
    SharedState,
    Arc<crate::dungeon::Dungeon>,
    mpsc::Receiver<ClientMessage>,
) {
    let d = crate::dungeon::tests::cluttered_chest_room_dungeon();
    dungeon_state_at(d.entrance.x, d.entrance.z)
}

fn dungeon_state_at(
    x: f32,
    z: f32,
) -> (
    SharedState,
    Arc<crate::dungeon::Dungeon>,
    mpsc::Receiver<ClientMessage>,
) {
    let mut cache = WorldCache::new();
    cache.register_dungeons();
    let world = Arc::new(std::sync::RwLock::new(cache));
    let dungeon = world.read().unwrap().dungeon_at(x, z).unwrap();
    let (tx, rx) = mpsc::channel(64);
    let mut state = SharedState::new(
        Vec::new(),
        tx,
        Arc::new(HeightSampler::new(NoTiles)),
        Arc::new(onlinerpg_terrain::water::WaterSampler::new(NoTiles)),
        Arc::new(crate::splat::SplatSampler::new(NoTiles)),
        world,
        None,
    );
    let player = Player {
        position: dungeon.entrance,
        ..test_player(0.0, 0.0)
    };
    state.self_player_id = Some(player.id);
    state.self_player = Some(player);
    for entrance in onlinerpg_shared::dungeon::entrances() {
        for layout in onlinerpg_shared::dungeon::generate_dungeon_for(&entrance.id) {
            for index in 0..layout.props.len() {
                state
                    .world_view
                    .subjects
                    .insert(format!("prop:{}:{}:{index}", entrance.id, layout.depth), 1);
            }
        }
    }
    (state, dungeon, rx)
}

/// Pull every "(x, z)" pair out of a state line.
fn coordinates_in(line: &str) -> Vec<(f32, f32)> {
    line.split('(')
        .skip(1)
        .filter_map(|rest| rest.split_once(')'))
        .filter_map(|(inner, _)| inner.split_once(','))
        .filter_map(|(x, z)| Some((x.trim().parse().ok()?, z.trim().parse().ok()?)))
        .collect()
}

/// Put the agent on `depth`, standing on `cell`.
pub(crate) fn stand_at(
    s: &mut SharedState,
    dungeon: &crate::dungeon::Dungeon,
    depth: u8,
    cell: (i32, i32),
) -> Position {
    let stand = onlinerpg_shared::dungeon::cell_center(&dungeon.entrance, depth, cell);
    s.self_floor_level = -(depth as i8);
    s.self_player = Some(Player {
        position: stand,
        floor_level: -(depth as i8),
        ..test_player(stand.x, stand.z)
    });
    stand
}

/// Standing where the chest room is, on the deepest floor.
fn in_the_chest_room(s: &mut SharedState, dungeon: &crate::dungeon::Dungeon) -> u8 {
    let depth = dungeon.max_depth();
    let layout = dungeon.layouts().last().unwrap();
    let cell = layout.chest.unwrap();
    let room = layout.room_at(cell.0, cell.1).unwrap();
    stand_at(s, dungeon, depth, layout.stand_cell(room.center()));
    depth
}

pub(crate) fn room(local_x: i32, floor_level: u8, room_type: RoomType) -> RoomData {
    RoomData {
        room_type,
        roof_type: Default::default(),
        roof_ridge_dir: Default::default(),
        stair_reversed: false,
        local_x,
        local_z: 0,
        size_x: 4,
        size_z: 4,
        floor_level,
        floor_texture: 0,
        roof_texture: 0,
        wall_height: 3.0,
        wall_north: Vec::new(),
        wall_south: Vec::new(),
        wall_east: Vec::new(),
        wall_west: Vec::new(),
    }
}

pub(crate) fn house(id: &str, origin: Position, rooms: Vec<RoomData>) -> HouseData {
    HouseData {
        id: id.to_string(),
        owner_id: "test".to_string(),
        source_scroll_id: None,
        style: 0,
        origin,
        rooms,
        passability: Vec::new(),
    }
}

pub(crate) fn add_house_to_view(s: &SharedState, h: HouseData) {
    use onlinerpg_shared::interest::{InterestChange, WorldEvent};
    let id = h.id.clone();
    s.world_cache.write().unwrap().apply_house_event(
        s.self_player_id.unwrap(),
        "test",
        &WorldEvent {
            subject: format!("house:{id}"),
            revision: 1,
            change: InterestChange::Enter,
            messages: vec![ServerMessage::HouseUpdated { house: h }],
        },
    );
}

pub(crate) fn sealed_box(id: &str, x: f32, z: f32, door: Option<WallDirection>) -> HouseData {
    use onlinerpg_shared::housing::{PassabilityGrid, RoomType, WallConfig, WallVariant};
    let wall = |dir| WallConfig {
        variant: if door == Some(dir) {
            WallVariant::WithDoor
        } else {
            WallVariant::Solid
        },
        texture: 0,
        is_open: false,
    };
    let r = RoomData {
        size_x: 1,
        size_z: 1,
        wall_north: vec![wall(WallDirection::North)],
        wall_south: vec![wall(WallDirection::South)],
        wall_east: vec![wall(WallDirection::East)],
        wall_west: vec![wall(WallDirection::West)],
        ..room(0, 0, RoomType::default())
    };
    let mut h = house(id, p(x, 0.0, z), vec![r]);
    h.passability = vec![PassabilityGrid {
        floor_level: 0,
        origin_x: 0,
        origin_z: 0,
        width: 1,
        depth: 1,
        cells: vec![1 | 2 | 4 | 8],
    }];
    h
}
