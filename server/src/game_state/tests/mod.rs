use super::*;
use crate::housing::HousingIO;
use crate::item_defs::ItemDefs;
use crate::metrics::{GoldSink, GoldSource};
use crate::types::{
    AttackRejectReason, CharacterClass, ClientKind, Gender, MonsterLifecycle, MonsterState,
    PlayerId, Position, ServerMessage,
};
use crate::world_config::world_config;
use onlinerpg_shared::inventory::{EquipSlot, GroundItem, ItemInstance, PlayerInventory};
use onlinerpg_shared::messages::{BagLineItem, DealKind};
use onlinerpg_terrain::land::{plot_addr, LandGrade, REGION_PLOTS};
use tokio::sync::broadcast::error::TryRecvError;
use tokio::sync::mpsc::error::TryRecvError as MpscTryRecvError;

mod ability_request_tests;
mod ability_tests;
mod admin_follow_tests;
mod ambient_spawn_tests;
mod auto_attack_tests;
mod bed_rest_tests;
mod bookmark_tests;
mod buff_food_tests;
mod cape_dye_tests;
mod cape_texture_tests;
mod character_deletion_tests;
mod chat_tests;
mod combat_audit_tests;
mod combat_logout_tests;
mod combat_tests;
mod dance_tests;
mod dungeon_tests;
mod enchant_tests;
mod estate_defense_tests;
mod estate_storage_tests;
mod family_tests;
mod fence_tests;
mod field_raid_tests;
mod fishing_tests;
mod friend_tests;
mod house_building_tests;
mod hunger_tests;
mod inn_recovery_tests;
mod instrument_tests;
mod inventory_tests;
mod invisibility_tests;
mod land_tests;
mod landscaping_tests;
mod maid_tests;
mod mail_tests;
mod mana_tests;
mod meal_tests;
mod mercenary_tests;
mod metrics_tests;
mod monster_ai_tests;
mod monster_lifecycle_tests;
mod mount_tests;
mod movement_tests;
mod notice_board_tests;
mod object_door_tests;
mod party_tests;
mod pawnshop_tests;
mod persistence_tests;
mod pet_tests;
mod petrify_tests;
mod pickup_tests;
mod player_interaction_tests;
mod player_tests;
mod player_trade_tests;
mod respawn_shelter_tests;
mod road_patrol_tests;
mod salon_tests;
mod seasonal_tests;
mod skills_tests;
mod spawn_scale_tests;
mod spawn_soak_tests;
mod stall_tests;
mod teleport_departure_tests;
mod teleport_scroll_tests;
mod tip_hat_tests;
mod title_tests;
mod trading_tests;
mod watch_shift_tests;
mod weather_tests;
mod wet_tests;
mod world_ready_tests;

async fn assert_gold_production(game: &GameState, source: GoldSource, quantity: u64, gold: i64) {
    let pending = game.pending_gold_sources.read().await;
    let totals = pending
        .values()
        .filter(|record| record.source == source)
        .fold((0, 0), |(quantity, gold), record| {
            (quantity + record.quantity, gold + record.gold)
        });
    assert_eq!(totals, (quantity, gold), "{source:?}");
}

async fn assert_gold_consumption(game: &GameState, sink: GoldSink, quantity: u64, gold: i64) {
    let pending = game.pending_gold_sinks.read().await;
    let totals = pending
        .values()
        .filter(|record| record.sink == sink)
        .fold((0, 0), |(quantity, gold), record| {
            (quantity + record.quantity, gold + record.gold)
        });
    assert_eq!(totals, (quantity, gold), "{sink:?}");
}

/// A player's earned titles and the one shown.
async fn titles_of(game_state: &GameState, name: &str) -> (Vec<String>, Option<String>) {
    let titles = game_state
        .player_titles
        .read()
        .await
        .get(&pid(name))
        .cloned()
        .unwrap_or_default();
    let shown = game_state.players.read().await[&pid(name)].title.clone();
    (titles, shown)
}

/// Stable numeric id derived from a fixture's name, so tests keep naming
/// players ("owner", "buyer") instead of carrying opaque integers. Only needs
/// to be consistent within one process; a collision between two names in the
/// same test would surface as an immediate failure, never as a silent pass.
pub(crate) fn pid(name: &str) -> PlayerId {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    name.hash(&mut hasher);
    // Mask to 32 bits and avoid 0, which is the "no player" sentinel.
    PlayerId::from((hasher.finish() & 0xFFFF_FFFF).max(1))
}

/// The next direct message must be the rejection ack for `expected_id`.
fn expect_attack_rejected(
    rx: &mut DirectRx,
    expected_id: &str,
    expected_reason: AttackRejectReason,
) {
    match rx.try_recv() {
        Ok(ServerMessage::PlayerAttackRejected { monster_id, reason }) => {
            assert_eq!(monster_id, expected_id);
            assert_eq!(reason, expected_reason);
        }
        other => panic!("Expected a {expected_reason} rejection ack, got {other:?}"),
    }
}

pub(crate) fn make_player(id: &str, x: f32, z: f32) -> Player {
    Player {
        appearance: Default::default(),
        id: pid(id),
        name: id.to_string(),
        position: Position { x, y: 0.0, z },
        rotation: 0.0,
        level: 1,
        health: 10,
        max_health: 10,
        class: CharacterClass::Knight,
        gender: Gender::default(),
        is_official_npc: false,
        radiance_on: false,
        raging: false,
        wet: false,
        petrified: false,
        title: None,
        family: None,
        rank: None,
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
    }
}

fn attrs_with_cha(cha: u8) -> CharacterAttributes {
    CharacterAttributes {
        r#str: 10,
        dex: 10,
        con: 10,
        int: 10,
        wis: 10,
        cha,
        guard: 0,
    }
}

/// How many `item_def_id` the player's bag holds.
async fn bag_count(game_state: &GameState, player_id: &PlayerId, item_def_id: &str) -> u32 {
    game_state
        .inventories
        .read()
        .await
        .get(player_id)
        .map(|inv| {
            inv.bag
                .iter()
                .filter(|i| i.item_def_id == item_def_id)
                .map(|i| i.quantity)
                .sum()
        })
        .unwrap_or(0)
}

fn bag_item(instance_id: u64, item_def_id: &str, quantity: u32) -> ItemInstance {
    ItemInstance {
        locked: false,
        lent: false,
        instance_id,
        item_def_id: item_def_id.to_string(),
        quantity,
        enchant: 0,
        cape_color: None,
        cape_texture: None,
    }
}

async fn hand_instrument(game_state: &GameState, player: &str) {
    game_state.inventories.write().await.insert(
        pid(player),
        PlayerInventory {
            bag: vec![bag_item(1, "worn_mandolin", 1)],
            ..Default::default()
        },
    );
}

/// Player on dry land (positive x) with hunger tracked at `satiation`.
async fn add_hungry_player(
    game_state: &GameState,
    name: &str,
    satiation: u32,
) -> (PlayerId, DirectRx) {
    let id = pid(name);
    game_state.add_player(make_player(name, 100.0, 50.0)).await;
    game_state
        .register_player_character(&id, 0, attrs_with_cha(10), 0, Some(satiation))
        .await;
    let rx = game_state.register_direct_channel(&id).await;
    (id, rx)
}

const EMPTY_WEATHER_JSON: &[u8] = br#"{"version":1,"seed":42,"sectors":[]}"#;

fn empty_weather(bias: f32) -> crate::game_state::weather::WeatherState {
    crate::game_state::weather::WeatherState::new(
        serde_json::from_slice(EMPTY_WEATHER_JSON).unwrap(),
        bias,
        EMPTY_WEATHER_JSON.to_vec(),
    )
}

fn pos3(x: f32, y: f32, z: f32) -> Position {
    Position { x, y, z }
}

/// Also grades region (0, 0) Homestead throughout.
async fn estate_owner(
    game: &GameState,
    auth: &crate::auth::AuthService,
    account: &str,
    name: &str,
    position: Position,
    bag: Vec<ItemInstance>,
) -> i64 {
    let character = create_test_character(auth, account, name);
    let mut player = make_player(name, position.x, position.z);
    player.position.y = position.y;
    player.level = onlinerpg_shared::land::LAND_CLAIM_MIN_LEVEL;
    game.add_player(player).await;
    game.register_player_character(
        &pid(name),
        onlinerpg_shared::xp::xp_for_level(onlinerpg_shared::land::LAND_CLAIM_MIN_LEVEL),
        attrs_with_cha(12),
        0,
        None,
    )
    .await;
    game.inventories.write().await.insert(
        pid(name),
        PlayerInventory {
            bag,
            ..Default::default()
        },
    );
    game.terrain_io
        .write_land_grades(0, 0, &vec![LandGrade::Homestead as u8; REGION_PLOTS])
        .await
        .unwrap();
    character.id
}

/// Claims the plot under (x, z) with the deed at bag instance 1.
async fn claim_plot_at(
    game: &GameState,
    auth: &crate::auth::AuthService,
    name: &str,
    x: f32,
    z: f32,
) {
    let plot = super::land::plot_key(plot_addr(x, z));
    game.claim_land(&pid(name), 1, plot, auth).await;
}

async fn give(game_state: &GameState, player_id: &PlayerId, item: ItemInstance) {
    game_state
        .inventories
        .write()
        .await
        .get_mut(player_id)
        .unwrap()
        .bag
        .push(item);
}

async fn add_db_player(
    game_state: &GameState,
    auth: &crate::auth::AuthService,
    account: &str,
    name: &str,
    x: f32,
    z: f32,
    gold: i64,
) -> crate::auth::CharacterRecord {
    let record = create_test_character(auth, account, name);
    game_state.add_player(make_player(name, x, z)).await;
    game_state
        .register_player_character(&pid(name), 0, attrs_with_cha(12), gold, None)
        .await;
    game_state
        .inventories
        .write()
        .await
        .insert(pid(name), PlayerInventory::default());
    record
}

const CAPE_ID: u64 = 1;

async fn setup_cape_wearer(
    game_state: &GameState,
    name: &str,
    caped: bool,
    instance_id: u64,
    item_def_id: &str,
    quantity: u32,
) -> DirectRx {
    game_state.add_player(make_player(name, 0.0, 0.0)).await;
    let rx = game_state.register_direct_channel(&pid(name)).await;

    let mut inv = PlayerInventory::default();
    if caped {
        inv.equipped
            .insert(EquipSlot::Back, bag_item(CAPE_ID, "wool_cape", 1));
    }
    if quantity > 0 {
        inv.bag.push(bag_item(instance_id, item_def_id, quantity));
    }
    game_state.inventories.write().await.insert(pid(name), inv);
    rx
}

async fn worn_cape(game_state: &GameState, name: &str) -> ItemInstance {
    game_state
        .get_player_inventory(&pid(name))
        .await
        .unwrap()
        .equipped
        .remove(&EquipSlot::Back)
        .unwrap()
}

fn pos(x: f32) -> Position {
    Position { x, y: 0.0, z: 0.0 }
}

#[derive(Clone, Copy)]
pub(in crate::game_state) struct TestMove {
    pub(in crate::game_state) position: Position,
    pub(in crate::game_state) sprinting: bool,
}

fn move_cmd(position: Position, sprinting: bool) -> TestMove {
    TestMove {
        position,
        sprinting,
    }
}

/// A stone bridge spanning x across `z`, its abutments at `y`.
fn stone_bridge(x: f32, y: f32, z: f32) -> onlinerpg_shared::furniture::FurniturePlacement {
    onlinerpg_shared::furniture::FurniturePlacement {
        id: 0,
        type_id: "stone_bridge".into(),
        x,
        y,
        z,
        rotation_deg: 90.0,
        floor_level: 0,
        open_doors: 0,
    }
}

fn table_placement(x: f32, z: f32) -> onlinerpg_shared::furniture::FurniturePlacement {
    onlinerpg_shared::furniture::FurniturePlacement {
        id: 0,
        type_id: "table".to_string(),
        x,
        y: 0.0,
        z,
        rotation_deg: 0.0,
        floor_level: 0,
        open_doors: 0,
    }
}

async fn player_xz(game_state: &GameState, player_id: &PlayerId) -> (f32, f32) {
    let player = &game_state.get_all_players().await[player_id];
    (player.position.x, player.position.z)
}

/// Decodes direct payloads back into `ServerMessage`, mirroring the
/// receiver API so tests assert on exactly what a client would decode.
pub(crate) struct DirectRx(
    tokio::sync::mpsc::UnboundedReceiver<Bytes>,
    std::collections::VecDeque<ServerMessage>,
);

impl DirectRx {
    pub(crate) fn try_recv(&mut self) -> Result<ServerMessage, MpscTryRecvError> {
        loop {
            if let Some(message) = self.1.pop_front() {
                return Ok(message);
            }
            let bytes = self.0.try_recv()?;
            let message =
                onlinerpg_shared::deserialize_server_msg(&bytes).expect("direct payload decodes");
            if let ServerMessage::WorldUpdate { events, .. } = message {
                self.1
                    .extend(events.into_iter().flat_map(|event| event.messages));
            } else {
                return Ok(message);
            }
        }
    }

    pub(crate) async fn recv(&mut self) -> Option<ServerMessage> {
        loop {
            if let Some(message) = self.1.pop_front() {
                return Some(message);
            }
            let bytes = self.0.recv().await?;
            let message =
                onlinerpg_shared::deserialize_server_msg(&bytes).expect("direct payload decodes");
            if let ServerMessage::WorldUpdate { events, .. } = message {
                self.1
                    .extend(events.into_iter().flat_map(|event| event.messages));
            } else {
                return Some(message);
            }
        }
    }
}

/// Test-side name for the connection channel, wrapped in the decoder.
pub(crate) trait RegisterDirectChannel {
    async fn register_direct_channel(&self, player_id: &PlayerId) -> DirectRx;
}

impl RegisterDirectChannel for GameState {
    async fn register_direct_channel(&self, player_id: &PlayerId) -> DirectRx {
        seed_subjects(self).await;
        let mut rx = DirectRx(
            self.register_connection_channel(player_id).await,
            Default::default(),
        );
        drain(&mut rx);
        rx
    }
}

async fn seed_subjects(game: &GameState) {
    {
        let monsters = game.monsters.read().await;
        let items = game.ground_items.read().await;
        let mut interest = game.interest.lock().unwrap();
        for monster in monsters.values() {
            if !interest.has_subject(&format!("monster:{}", monster.id)) {
                interest.publish_state(&ServerMessage::MonsterSpawned {
                    monster: monster.clone(),
                });
            }
        }
        for item in items.values() {
            if !interest.has_subject(&format!("item:{}", item.item.instance_id)) {
                interest.publish_state(&ServerMessage::GroundItemSpawned {
                    item: item.item.clone(),
                });
            }
        }
    }
}

async fn join_snapshot(game: &GameState, player: Player) -> Vec<ServerMessage> {
    let mut rx = DirectRx(
        game.register_connection_channel(&player.id).await,
        Default::default(),
    );
    game.add_player(player).await;
    drain(&mut rx)
}

fn is_door_state(message: &ServerMessage, id: &DoorId, open: bool) -> bool {
    matches!(message, ServerMessage::DoorState { door, is_open }
        if *door == id.to_string() && *is_open == Some(open))
}

pub(crate) fn drain(rx: &mut DirectRx) -> Vec<ServerMessage> {
    let mut msgs = Vec::new();
    while let Ok(msg) = rx.try_recv() {
        msgs.push(msg);
    }
    msgs
}

async fn ready(game: &GameState, id: PlayerId) {
    game.last_player_attacks.write().await.insert(
        id,
        GameState::now_ms() - *super::combat::PLAYER_ATTACK_INTERVAL_MS,
    );
    game.wake_player_attack(&id).await;
}

/// Walk a player to (x, z) through the real move path — queued waypoint plus
/// movement tick — so distance-coupled ambient spawning sees the displacement.
/// Long walks are split into legs the move guard accepts.
async fn walk_player_to(game_state: &GameState, player_id: &PlayerId, x: f32, z: f32) {
    // Comfortably inside the move guard, so no leg is refused.
    const LEG: f32 = onlinerpg_shared::MAX_MOVE_TARGET_DISTANCE * 0.8;
    loop {
        let from = game_state.players.read().await[player_id].position;
        let dx = onlinerpg_shared::shortest_world_delta_x(from.x, x);
        let dz = z - from.z;
        let remaining = (dx * dx + dz * dz).sqrt();
        if remaining < 0.8 {
            return;
        }
        let t = (LEG / remaining).min(1.0);
        let target = Position {
            x: onlinerpg_shared::wrap_world_x(from.x + dx * t),
            y: from.y,
            z: from.z + dz * t,
        };
        game_state
            .request_test_move(
                player_id,
                TestMove {
                    position: target,
                    sprinting: false,
                },
                false,
            )
            .await;
        game_state.advance_test_movement(60.0).await;
        let after = game_state.players.read().await[player_id].position;
        assert!(
            after.dist_xz_sq(&from) > 0.000001,
            "walk stalled from {from:?} toward {target:?}"
        );
    }
}

/// Pace `legs` × 10m back and forth from (x, z). Pacing rather than striding
/// off: a monster left outside the AOI is released and despawned, so the tail
/// of a straight run says nothing about what it drew.
async fn pace_player(game_state: &GameState, player_id: &PlayerId, x: f32, z: f32, legs: usize) {
    for leg in 0..legs {
        let to = if leg.is_multiple_of(2) { z + 10.0 } else { z };
        walk_player_to(game_state, player_id, x, to).await;
    }
}

/// Living monsters within the player's view.
async fn nearby_monster_count(game_state: &GameState, player_id: &PlayerId) -> usize {
    let player = game_state.players.read().await[player_id].clone();
    game_state
        .monsters
        .read()
        .await
        .alive_near(&player.position, player.floor_level)
}

fn first_dungeon(game_state: &GameState) -> crate::dungeon_defs::DungeonEntranceDef {
    game_state
        .dungeon_defs
        .all()
        .next()
        .expect("a dungeon def")
        .clone()
}

pub(super) fn make_monster(id: &str, position: Position, floor_level: i8) -> crate::types::Monster {
    crate::types::Monster {
        id: id.to_string(),
        monster_type: "test_monster".to_string(),
        position,
        rotation: 0.0,
        state: MonsterState::Idle,

        health: 10,
        max_health: 10,
        floor_level,
        level_override: None,
        aggressive: false,
        dormant: false,
        scale: None,
        lifecycle: MonsterLifecycle::Ambient,
        last_attack_at: 0,
        siege: None,
    }
}

fn uniform_heightmap(meters: f32) -> Vec<u8> {
    let encoded = ((meters + 500.0) / 0.05) as u16;
    let verts = onlinerpg_terrain::defaults::VERTS_PER_SIDE;
    encoded.to_le_bytes().repeat(verts * verts)
}

/// Terrain for tests: negative-x tiles are 5 m under water, the rest 5 m
/// above. Lets fishing tests cast into real "water" without tile files.
struct SplitWorldTiles;

#[async_trait::async_trait]
impl onlinerpg_terrain::height::HeightTiles for SplitWorldTiles {
    async fn read_heightmap(&self, tx: i32, _tz: i32) -> std::io::Result<Vec<u8>> {
        Ok(uniform_heightmap(if tx < 0 { -5.0 } else { 5.0 }))
    }
}

/// No baked water field anywhere: every tile samples as flat sea level. With
/// `SplitWorldTiles` this makes negative-x the ocean (bed −5, surface 0 →
/// deep water) and positive-x dry land (bed +5, surface 0 → no water),
/// matching the original ocean/land fishing tests.
struct SeaOnlyWater;

#[async_trait::async_trait]
impl onlinerpg_terrain::water::WaterTiles for SeaOnlyWater {
    async fn read_water_field(&self, _tx: i32, _tz: i32) -> std::io::Result<Option<Vec<u8>>> {
        Ok(None)
    }
}

/// Land everywhere at 5m: a walk in any direction stays on dry flat ground,
/// so ambient spawn placement is never refused by the terrain.
struct FlatLand;

#[async_trait::async_trait]
impl onlinerpg_terrain::height::HeightTiles for FlatLand {
    async fn read_heightmap(&self, _tx: i32, _tz: i32) -> std::io::Result<Vec<u8>> {
        Ok(uniform_heightmap(5.0))
    }
}

/// A flat, dry, grassy world — the fixture for ambient spawn tests.
pub(super) fn make_flat_world_game_state(test_name: &str) -> GameState {
    make_game_state_with(test_name, FlatLand, SeaOnlyWater)
}

/// Splat for tests: every cell is the vegetation base, so a spawn is never
/// rejected for the ground it lands on.
struct GrassSplat;

#[async_trait::async_trait]
impl onlinerpg_terrain::splat::SplatTiles for GrassSplat {
    async fn read_splat(&self, _tx: i32, _tz: i32) -> std::io::Result<Vec<u8>> {
        Ok(vec![0u8; onlinerpg_terrain::defaults::SPLATMAP_SIZE])
    }
}

pub(crate) fn make_game_state_with(
    test_name: &str,
    height: impl onlinerpg_terrain::height::HeightTiles + 'static,
    water: impl onlinerpg_terrain::water::WaterTiles + 'static,
) -> GameState {
    make_game_state_with_zones(test_name, height, water, vec![])
}

fn make_game_state_with_zones(
    test_name: &str,
    height: impl onlinerpg_terrain::height::HeightTiles + 'static,
    water: impl onlinerpg_terrain::water::WaterTiles + 'static,
    no_spawn_zones: Vec<onlinerpg_shared::NoSpawnZone>,
) -> GameState {
    let housing_dir = std::env::temp_dir().join(format!(
        "onlinerpg_{test_name}_housing_{}",
        uuid::Uuid::new_v4()
    ));
    let housing_io = Arc::new(HousingIO::new(housing_dir));
    let item_defs = crate::item_defs::item_defs().clone();
    let world_drop_defs = crate::world_drop_defs::world_drop_defs().clone();
    let monster_defs = crate::monster_defs::monster_defs().clone();
    let dungeon_defs = crate::dungeon_defs::dungeon_defs().clone();
    let game = GameState::new(
        monster_defs,
        item_defs,
        world_drop_defs,
        GameState::default_start_datetime(),
        housing_io,
        Arc::new(onlinerpg_terrain::io::TerrainIO::new(
            std::env::temp_dir().join(format!(
                "onlinerpg_{test_name}_terrain_{}",
                uuid::Uuid::new_v4()
            )),
        )),
        no_spawn_zones,
        dungeon_defs,
        Arc::new(onlinerpg_terrain::height::HeightSampler::new(height)),
        Arc::new(onlinerpg_terrain::water::WaterSampler::new(water)),
        Arc::new(onlinerpg_terrain::splat::SplatSampler::new(GrassSplat)),
        Arc::new(
            crate::cape_texture::CapeTextureStore::new(std::env::temp_dir().join(format!(
                "onlinerpg_{test_name}_capes_{}",
                uuid::Uuid::new_v4()
            )))
            .expect("cape texture store"),
        ),
    );
    // Fixtures hand out small item ids by hand; new ones start clear of them.
    *game.next_item_instance_id.try_write().unwrap() = 1_000_000;
    game
}

pub(crate) fn make_test_game_state(test_name: &str) -> GameState {
    make_game_state_with(test_name, SplitWorldTiles, SeaOnlyWater)
}

pub(crate) async fn put_in_combat(game: &GameState, id: &PlayerId) {
    game.players
        .write()
        .await
        .get_mut(id)
        .unwrap()
        .last_combat_at = GameState::now_ms();
}

/// Temp-file AuthService for tests whose paths touch the auth DB.
pub(crate) fn make_test_auth(test_name: &str) -> crate::auth::AuthService {
    make_test_auth_with_path(test_name).0
}

/// Variant exposing the DB path for tests that open a second connection.
pub(crate) fn make_test_auth_with_path(
    test_name: &str,
) -> (crate::auth::AuthService, std::path::PathBuf) {
    let db_path = std::env::temp_dir().join(format!(
        "onlinerpg_{test_name}_auth_{}.db",
        uuid::Uuid::new_v4()
    ));
    (
        crate::auth::AuthService::new(db_path.clone()).unwrap(),
        db_path,
    )
}

fn create_test_character(
    auth: &crate::auth::AuthService,
    account: &str,
    name: &str,
) -> crate::auth::CharacterRecord {
    auth.create_character_with_id(
        pid(name).character_id(),
        account,
        name,
        &attrs_with_cha(12),
        16,
        CharacterClass::Knight,
        Gender::Male,
    )
    .unwrap()
}
