//! WASM bindings for protocol serialization and pathfinding.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use serde::Serialize;
use wasm_bindgen::prelude::*;

use crate::dungeon::LiftState;
use crate::furniture;
use crate::housing;
use crate::messages::{deserialize_server_msg, serialize_client_msg, ClientMessage};
use crate::pathfinding::{self, PassabilityCache};
use crate::world::Position;

fn to_js<T: Serialize>(value: &T) -> Result<JsValue, JsError> {
    let serializer = serde_wasm_bindgen::Serializer::new().serialize_maps_as_objects(true);
    value
        .serialize(&serializer)
        .map_err(|e| JsError::new(&format!("JS conversion failed: {e}")))
}

#[wasm_bindgen]
pub fn serialize_client_message(val: JsValue) -> Result<Vec<u8>, JsError> {
    let msg: ClientMessage = serde_wasm_bindgen::from_value(val)
        .map_err(|e| JsError::new(&format!("Invalid client message: {e}")))?;
    serialize_client_msg(&msg).map_err(|e| JsError::new(&format!("Serialization failed: {e}")))
}

#[wasm_bindgen]
pub fn deserialize_server_message(bytes: &[u8]) -> Result<JsValue, JsError> {
    let msg = deserialize_server_msg(bytes)
        .map_err(|e| JsError::new(&format!("Deserialization failed: {e}")))?;
    to_js(&msg)
}

/// Wire protocol version the bundled wasm was built against; the web client
/// puts it in its `ClientInfo` so a stale cached bundle is refused with a
/// "reload" notice instead of failing later on some other message.
#[wasm_bindgen]
pub fn protocol_version() -> u32 {
    crate::PROTOCOL_VERSION
}

/// Copper the hairdresser charges to turn one appearance into another.
#[wasm_bindgen]
pub fn salon_price(from: JsValue, to: JsValue) -> Result<u32, JsError> {
    let parse = |value| {
        serde_wasm_bindgen::from_value::<crate::character::CharacterAppearance>(value)
            .map_err(|e| JsError::new(&format!("Invalid appearance: {e}")))
    };
    Ok(crate::salon::price(&parse(from)?, &parse(to)?) as u32)
}

#[wasm_bindgen]
pub fn ability_mana_cost(ability: JsValue) -> Result<u32, JsError> {
    let ability: crate::ability::AbilityId = serde_wasm_bindgen::from_value(ability)
        .map_err(|e| JsError::new(&format!("Invalid ability: {e}")))?;
    Ok(ability.mana_cost())
}

#[wasm_bindgen]
pub fn character_max_mana(class: JsValue, wis: u8, level: u32) -> Result<u32, JsError> {
    let class: crate::CharacterClass = serde_wasm_bindgen::from_value(class)
        .map_err(|e| JsError::new(&format!("Invalid character class: {e}")))?;
    Ok(crate::mana::max_mana(&class, wis, level))
}

/// Close code the server ends a desynced session with. Cached client-side like
/// the refusal code: `onclose` can fire before wasm is loaded.
#[wasm_bindgen]
pub fn close_code_client_desync() -> u16 {
    crate::CLOSE_CODE_CLIENT_DESYNC
}

/// `client_version` with this build's layout fingerprint appended, so a cached
/// bundle whose dungeon generator predates the server's is refused at the
/// handshake instead of drawing a maze the server does not have.
#[wasm_bindgen]
pub fn stamp_layout_version(client_version: &str) -> String {
    crate::stamp_layout_version(client_version)
}

/// Close code the server refuses a stale build with. Exported so the web
/// client compares against the same number the server sends; callers must
/// cache it while wasm is loaded, since `onclose` also fires before that.
#[wasm_bindgen]
pub fn close_code_protocol_mismatch() -> u16 {
    crate::CLOSE_CODE_PROTOCOL_MISMATCH
}

/// XP threshold for a given level, as an f64 for JS interop.
/// Saturates at Number.MAX_SAFE_INTEGER for levels beyond safe integer range.
#[wasm_bindgen]
pub fn xp_for_level(level: u32) -> f64 {
    const MAX_SAFE: u64 = (1u64 << 53) - 1;
    let xp = crate::xp::xp_for_level(level);
    xp.min(MAX_SAFE) as f64
}

/// How long a cast is airborne (`CAST_MS`), so the client can line the splash
/// up with the bobber landing instead of the swing that threw it.
#[wasm_bindgen]
pub fn fishing_cast_ms() -> u32 {
    crate::fishing::CAST_MS
}

#[derive(Serialize)]
struct PrimalRoarStats {
    radius_m: f32,
    stun_ms: u32,
    shield_ms: u32,
    cooldown_ms: u32,
}

#[wasm_bindgen]
pub fn primal_roar_stats() -> Result<JsValue, JsError> {
    use crate::ability::*;
    to_js(&PrimalRoarStats {
        radius_m: PRIMAL_ROAR_RADIUS,
        stun_ms: PRIMAL_ROAR_STAGGER_MS as u32,
        shield_ms: PRIMAL_ROAR_DURATION_MS as u32,
        cooldown_ms: PRIMAL_ROAR_COOLDOWN_MS as u32,
    })
}

#[derive(Serialize)]
struct ValhallaChargeStats {
    min_range_m: f32,
    max_range_m: f32,
    slow_percent: u32,
    slow_ms: u32,
    short_slow_ms: u32,
    cooldown_ms: u32,
}

#[wasm_bindgen]
pub fn valhalla_charge_stats() -> Result<JsValue, JsError> {
    use crate::ability::*;
    to_js(&ValhallaChargeStats {
        min_range_m: VALHALLA_CHARGE_MIN_RANGE,
        max_range_m: VALHALLA_CHARGE_MAX_RANGE,
        slow_percent: ((1.0 - VALHALLA_CHARGE_SLOW_MULT) * 100.0).round() as u32,
        slow_ms: VALHALLA_CHARGE_SLOW_MS as u32,
        short_slow_ms: VALHALLA_CHARGE_SHORT_SLOW_MS as u32,
        cooldown_ms: VALHALLA_CHARGE_COOLDOWN_MS as u32,
    })
}

#[derive(Serialize)]
struct HealingPrayerStats {
    range_m: f32,
    cooldown_ms: u32,
    dice: &'static str,
}

#[wasm_bindgen]
pub fn healing_prayer_stats() -> Result<JsValue, JsError> {
    use crate::ability::*;
    to_js(&HealingPrayerStats {
        range_m: HEALING_PRAYER_RANGE,
        cooldown_ms: HEALING_PRAYER_COOLDOWN_MS as u32,
        dice: HEALING_PRAYER_DICE,
    })
}

#[derive(Serialize)]
struct BattleHymnStats {
    radius_m: f32,
    cast_ms: u32,
    duration_ms: u32,
    tunes: u8,
}

#[wasm_bindgen]
pub fn battle_hymn_stats() -> Result<JsValue, JsError> {
    use crate::ability::*;
    to_js(&BattleHymnStats {
        radius_m: BATTLE_HYMN_RADIUS,
        cast_ms: BATTLE_HYMN_CAST_MS as u32,
        duration_ms: BATTLE_HYMN_DURATION_MS as u32,
        tunes: BATTLE_HYMN_TUNES,
    })
}

#[wasm_bindgen]
pub fn fishing_is_stern_cast(dx: f32, dz: f32, boat_rotation: f32) -> bool {
    crate::fishing::is_stern_cast(dx, dz, boat_rotation)
}

/// Minimum running tension that tires a trophy fish.
#[wasm_bindgen]
pub fn fishing_trophy_min_tension() -> f32 {
    crate::fishing::TROPHY_MIN_TENSION
}

/// Mount tuning by wire kind (`shared/src/mount.rs`). The client predicts
/// movement with these, so it reads the server's table rather than keeping
/// a copy that can drift. An unknown kind answers as "on foot".
#[wasm_bindgen]
pub fn mount_speed_mult(kind: &str) -> f32 {
    crate::mount::MountKind::from_wire(kind).map_or(1.0, |k| k.speed_mult())
}

#[wasm_bindgen]
pub fn mount_turn_radius(kind: &str) -> f32 {
    crate::mount::MountKind::from_wire(kind).map_or(0.0, |k| k.turn_radius())
}

#[wasm_bindgen]
pub fn mount_floats(kind: &str) -> bool {
    crate::mount::MountKind::from_wire(kind).is_some_and(|k| k.floats())
}

/// Live instrument batch window, so the client flushes on the server's clock.
#[wasm_bindgen]
pub fn instrument_batch_ms() -> u32 {
    u32::from(crate::messages::INSTRUMENT_BATCH_MS)
}

/// Notes per batch the server accepts; the client flushes early at this size.
#[wasm_bindgen]
pub fn instrument_max_events_per_batch() -> u32 {
    crate::messages::INSTRUMENT_MAX_EVENTS_PER_BATCH as u32
}

/// Cast-vs-walk depth threshold (`MIN_FISHABLE_DEPTH_M`), so the client's
/// click test uses the server's exact water test.
#[wasm_bindgen]
pub fn min_fishable_depth_m() -> f32 {
    crate::fishing::MIN_FISHABLE_DEPTH_M
}

/// Cast range (`MAX_CAST_DISTANCE_METERS`), so the client can walk toward
/// out-of-range water instead of sending a cast the server will reject.
#[wasm_bindgen]
pub fn max_cast_distance_m() -> f32 {
    crate::fishing::MAX_CAST_DISTANCE_METERS
}

#[wasm_bindgen]
pub fn join_dance_range_m() -> f32 {
    crate::messages::JOIN_DANCE_RANGE_M
}

#[wasm_bindgen]
pub fn join_dance_max_rise_m() -> f32 {
    crate::messages::JOIN_DANCE_MAX_RISE_M
}

// --- Passability cache (WASM global state) ---

thread_local! {
    static PASSABILITY_CACHE: RefCell<PassabilityCache> = RefCell::new(HashMap::new());
}

fn with_cache<R>(f: impl FnOnce(&PassabilityCache) -> R) -> R {
    PASSABILITY_CACHE.with(|c| f(&c.borrow()))
}

fn with_cache_mut<R>(f: impl FnOnce(&mut PassabilityCache) -> R) -> R {
    PASSABILITY_CACHE.with(|c| f(&mut c.borrow_mut()))
}

#[wasm_bindgen]
pub fn passability_add_house(val: JsValue) -> Result<(), JsError> {
    let house: housing::HouseData = serde_wasm_bindgen::from_value(val)
        .map_err(|e| JsError::new(&format!("Invalid HouseData: {e}")))?;
    let rp = pathfinding::build_runtime_passability(&house);
    with_cache_mut(|c| {
        c.insert(house.id.clone(), rp);
        pathfinding::apply_door_overlays(c, &house);
    });
    Ok(())
}

#[wasm_bindgen]
pub fn passability_remove_house(house_id: &str) {
    with_cache_mut(|c| c.remove(house_id));
}

/// One sealed furniture piece, returned to the client for debug visualisation.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FurnitureDebugPieceJs {
    cells: Vec<(i32, i32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    edges: Option<Vec<u8>>,
    y_base: f32,
    floor_level: u8,
}

/// Region object placements (the client's `ObjectPlacement[]`) → the shared
/// `FurniturePlacement`, which deserialises the wire shape directly.
fn to_placements(val: JsValue) -> Result<Vec<furniture::FurniturePlacement>, JsError> {
    serde_wasm_bindgen::from_value(val)
        .map_err(|e| JsError::new(&format!("Invalid furniture placements: {e}")))
}

/// Register (or replace) a region's solid furniture under `key` in the same
/// passability cache houses and dungeons use. Takes the raw region object
/// placements; solidity and footprint cells are resolved by `furniture` (shared
/// with the agent-client and server). Movement collision and click-to-move A*
/// then both treat the sealed cells as impassable — a character can neither walk
/// through the furniture nor path through it. A region with no solid furniture
/// removes the entry. Returns the sealed pieces (cells + floor Y) for the debug
/// overlay.
#[wasm_bindgen]
pub fn passability_set_furniture(key: &str, val: JsValue) -> Result<JsValue, JsError> {
    let placements = to_placements(val)?;
    let pieces = furniture::furniture_pieces(&placements);
    let mut debug: Vec<FurnitureDebugPieceJs> = pieces
        .iter()
        .map(|p| FurnitureDebugPieceJs {
            cells: p.cells.clone(),
            edges: None,
            y_base: p.y_base,
            floor_level: p.floor_level,
        })
        .collect();
    let perimeter = crate::shelter::build_passability(&placements);
    for floor in perimeter.iter().flat_map(|p| &p.floors) {
        let mut cells = Vec::new();
        let mut edges = Vec::new();
        for (i, &edge) in floor.cells.iter().enumerate() {
            if edge == 0 {
                continue;
            }
            cells.push((
                floor.origin_x + (i % floor.width as usize) as i32,
                floor.origin_z + (i / floor.width as usize) as i32,
            ));
            edges.push(edge);
        }
        debug.push(FurnitureDebugPieceJs {
            cells,
            edges: Some(edges),
            y_base: floor.y_base,
            floor_level: floor.floor_level,
        });
    }
    let solid = pathfinding::build_furniture_passability(&pieces);
    let ground = crate::shelter::build_ground(&placements);
    with_cache_mut(|cache| {
        furniture::store_passability(cache, key, solid, perimeter, ground);
    });
    to_js(&debug)
}

thread_local! {
    /// Living monster bodies: footprint, centre x/z and fixed facing.
    static MONSTER_BODIES: RefCell<HashMap<String, (crate::monster_body::BodyFootprint, f32, f32, f32)>> =
        RefCell::new(HashMap::new());
}

/// Seal a monster's body cells, as the server does at spawn; false when the
/// footprint is malformed or covers nothing.
#[wasm_bindgen]
pub fn passability_set_monster_body(
    monster_id: &str,
    footprint: &str,
    x: f32,
    y: f32,
    z: f32,
    rotation: f32,
) -> bool {
    let Some(body) = crate::monster_body::BodyFootprint::parse(footprint) else {
        return false;
    };
    let Some(entry) = body.passability(x, y, z, rotation) else {
        return false;
    };
    with_cache_mut(|c| {
        c.insert(crate::monster_body::cache_key(monster_id), entry);
    });
    MONSTER_BODIES.with(|b| {
        b.borrow_mut()
            .insert(monster_id.to_string(), (body, x, z, rotation))
    });
    true
}

/// Lift a monster's body cells; false when it had none.
#[wasm_bindgen]
pub fn passability_remove_monster_body(monster_id: &str) -> bool {
    let had = MONSTER_BODIES.with(|b| b.borrow_mut().remove(monster_id).is_some());
    if had {
        with_cache_mut(|c| {
            c.remove(&crate::monster_body::cache_key(monster_id));
        });
    }
    had
}

/// `[x, z]` just outside the body nearest `(px, pz)`, where the server
/// measures reach; `None` for a monster without a body.
#[wasm_bindgen]
pub fn monster_body_engage_point(monster_id: &str, px: f32, pz: f32) -> Option<Vec<f32>> {
    MONSTER_BODIES.with(|b| {
        b.borrow().get(monster_id).map(|(body, x, z, rotation)| {
            let (ex, ez) = body.engage_point(*x, *z, *rotation, px, pz);
            vec![ex, ez]
        })
    })
}

#[wasm_bindgen]
pub fn deer_turn(dx: f32, dz: f32, yaw: f32, running: bool) -> Option<Vec<f32>> {
    crate::monster_ai::deer::DeerTurn::plan(dx, dz, yaw, running)
        .map(|turn| vec![turn.radius, turn.exit])
}

#[wasm_bindgen]
pub fn monster_radial_point(x: f32, z: f32, radius: f32, px: f32, pz: f32) -> Vec<f32> {
    let at = Position { x, y: 0.0, z };
    let toward = Position {
        x: px,
        y: 0.0,
        z: pz,
    };
    let p = crate::monster_body::radial_point(at, radius, &toward);
    vec![p.x, p.z]
}

#[wasm_bindgen]
pub fn passability_remove_furniture(key: &str) {
    with_cache_mut(|cache| furniture::remove_passability(cache, key));
}

/// Whether an object type is solid furniture (blocks movement). The editor uses
/// this to snap solid furniture to 90° yaw so its footprint lands on whole cells.
#[wasm_bindgen]
pub fn furniture_is_solid(type_id: &str) -> bool {
    furniture::is_solid(type_id)
}

#[wasm_bindgen]
pub fn passability_set_fences(val: JsValue) -> Result<(), JsError> {
    let fences: Vec<crate::fence::Fence> = serde_wasm_bindgen::from_value(val)
        .map_err(|e| JsError::new(&format!("Invalid fences: {e}")))?;
    with_cache_mut(|cache| crate::fence::sync_passability(cache, "player-fences", &fences));
    Ok(())
}

#[wasm_bindgen]
pub fn passability_update_door(
    house_id: &str,
    room_val: JsValue,
    wall_dir_val: JsValue,
    segment_index: u32,
    is_open: bool,
) -> Result<(), JsError> {
    let room: housing::RoomData = serde_wasm_bindgen::from_value(room_val)
        .map_err(|e| JsError::new(&format!("Invalid RoomData: {e}")))?;
    let wall_dir: housing::WallDirection = serde_wasm_bindgen::from_value(wall_dir_val)
        .map_err(|e| JsError::new(&format!("Invalid WallDirection: {e}")))?;
    with_cache_mut(|c| {
        pathfinding::update_door_edge(
            c,
            house_id,
            &room,
            wall_dir,
            segment_index as usize,
            is_open,
        );
    });
    Ok(())
}

#[wasm_bindgen]
pub fn passability_find_path(
    start_x: f32,
    start_z: f32,
    start_floor: u8,
    goal_x: f32,
    goal_z: f32,
    goal_floor: u8,
) -> Result<JsValue, JsError> {
    let result = with_cache(|c| {
        pathfinding::find_and_smooth_path(
            start_x,
            start_z,
            start_floor,
            goal_x,
            goal_z,
            goal_floor,
            c,
            pathfinding::DEFAULT_MAX_NODES,
        )
    });
    to_js(&PathResultJs {
        waypoints: result
            .waypoints
            .iter()
            .map(|w| WaypointJs {
                x: w.x,
                z: w.z,
                floor: w.floor,
            })
            .collect(),
        found: result.found,
    })
}

/// The browser's only movement check, so it uses the mover variant: a player
/// furniture has sealed in can step back out. Pathfinding and smoothing run
/// entirely Rust-side and never come through here.
#[wasm_bindgen]
pub fn passability_is_movement_blocked(
    from_x: f32,
    from_z: f32,
    to_x: f32,
    to_z: f32,
    floor_level: u8,
    y: f32,
) -> bool {
    with_cache(|c| {
        pathfinding::is_movement_blocked_for_mover(
            c,
            from_x,
            from_z,
            to_x,
            to_z,
            floor_level,
            Some(y),
        )
    })
}

/// Match the server's attack collision for the equipped weapon.
#[wasm_bindgen]
pub fn passability_attack_line_blocked(
    from_x: f32,
    from_z: f32,
    to_x: f32,
    to_z: f32,
    floor_level: u8,
    ranged: bool,
) -> bool {
    let blocked = if ranged {
        pathfinding::ranged_attack_line_blocked
    } else {
        pathfinding::attack_line_blocked
    };
    with_cache(|c| blocked(c, from_x, from_z, to_x, to_z, floor_level))
}

#[wasm_bindgen]
pub fn passability_is_circle_blocked(x: f32, z: f32, r: f32, floor_level: u8, y: f32) -> bool {
    with_cache(|c| pathfinding::is_circle_blocked_on_floor(c, x, z, r, floor_level, Some(y)))
}

#[wasm_bindgen]
pub fn passability_is_cardinal_move_blocked(
    cell_x: i32,
    cell_z: i32,
    dx: i32,
    dz: i32,
    floor_level: u8,
) -> bool {
    with_cache(|c| pathfinding::is_cardinal_move_blocked(c, cell_x, cell_z, dx, dz, floor_level))
}

#[wasm_bindgen]
pub fn passability_get_floor_at(x: f32, z: f32, y: f32) -> u8 {
    with_cache(|c| pathfinding::get_floor_at_position(c, x, z, y))
}

/// Floor an A* endpoint at (x, z, y) must be keyed to — the same as
/// `passability_get_floor_at` off the stairs, the stairwell's lower floor on an
/// intermediate step. See `pathfinding::start_floor_at`.
#[wasm_bindgen]
pub fn passability_start_floor_at(x: f32, z: f32, y: f32) -> u8 {
    with_cache(|c| pathfinding::start_floor_at(c, x, z, y))
}

/// Floor a move to (x, z) aims for. See `pathfinding::goal_floor_at`.
#[wasm_bindgen]
pub fn passability_goal_floor_at(
    x: f32,
    z: f32,
    ground_y: f32,
    click_y: Option<f32>,
    mover_floor: u8,
) -> u8 {
    with_cache(|c| pathfinding::goal_floor_at(c, x, z, ground_y, click_y, mover_floor))
}

#[wasm_bindgen]
pub fn passability_get_floor_y_base(x: f32, z: f32, floor_level: u8) -> f32 {
    with_cache(|c| pathfinding::get_floor_y_base(c, x, z, floor_level).unwrap_or(f32::NAN))
}

// --- Weather (doc/WEATHER_SYSTEM.md) ---

thread_local! {
    static WEATHER_SECTORS: RefCell<Vec<crate::weather::Sector>> = const { RefCell::new(Vec::new()) };
}

/// Parses `weather-sectors.json` once; the per-frame exports below run
/// against the cached list.
#[wasm_bindgen]
pub fn weather_set_sectors(json: &str) -> Result<(), JsError> {
    let parsed: crate::weather::WeatherSectors = serde_json::from_str(json)
        .map_err(|e| JsError::new(&format!("Invalid weather sectors: {e}")))?;
    if parsed.version != crate::weather::WEATHER_SECTORS_VERSION {
        return Err(JsError::new(&format!(
            "weather sectors version {} (expected {})",
            parsed.version,
            crate::weather::WEATHER_SECTORS_VERSION
        )));
    }
    WEATHER_SECTORS.with(|s| *s.borrow_mut() = parsed.sectors);
    Ok(())
}

/// Game minutes at the start of a calendar day — computed here rather than in
/// TS so the client's `t` cannot drift a day from the server's.
#[wasm_bindgen]
pub fn weather_day_start_minutes(year: u32, month: u8, day: u8) -> f64 {
    crate::weather::game_minutes(&crate::world::GameDateTime {
        year,
        month,
        day,
        hour: 0,
        minute: 0,
    })
}

/// `[rain, snow]` at a point; their sum is the total precipitation. Seeds
/// ride the wire as JS numbers, so they are taken as `f64` here.
#[wasm_bindgen]
pub fn weather_precip_at(seed: f64, bias: f64, t_min: f64, x: f32, z: f32) -> Vec<f32> {
    WEATHER_SECTORS.with(|s| {
        let cells = crate::weather::cells_at(&s.borrow(), seed as u64, bias, t_min);
        let p = crate::weather::precip_at(&cells, x, z);
        vec![p.rain, p.snow]
    })
}

/// Rain and snow together, for the radar and tools.
#[wasm_bindgen]
pub fn weather_rain_at(seed: f64, bias: f64, t_min: f64, x: f32, z: f32) -> f32 {
    WEATHER_SECTORS.with(|s| {
        let cells = crate::weather::cells_at(&s.borrow(), seed as u64, bias, t_min);
        crate::weather::rain_at(&cells, x, z)
    })
}

/// 0..1 snow lying on the ground.
#[wasm_bindgen]
pub fn weather_snow_cover_at(seed: f64, bias: f64, t_min: f64, x: f32, z: f32) -> f32 {
    WEATHER_SECTORS
        .with(|s| crate::weather::snow_cover_at(&s.borrow(), seed as u64, bias, x, z, t_min))
}

#[wasm_bindgen]
pub fn weather_cloud_factor(rain: f32) -> f32 {
    crate::weather::cloud_factor(rain)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WeatherCellJs {
    sector: usize,
    zone: u8,
    x: f32,
    z: f32,
    radius_m: f32,
    vx: f32,
    vz: f32,
    env: f32,
    progress: f32,
    /// Game minutes until the cell dies.
    remain_min: f32,
    stage: &'static str,
    snow: bool,
}

/// Every live cell at `t_min`, for the debug radar overlay. The per-frame
/// sampling path uses `weather_rain_at`; this one allocates, so keep it off
/// the render loop.
#[wasm_bindgen]
pub fn weather_cells_at(seed: f64, bias: f64, t_min: f64) -> Result<JsValue, JsError> {
    let cells: Vec<WeatherCellJs> = WEATHER_SECTORS.with(|s| {
        let sectors = s.borrow();
        crate::weather::cells_at(&sectors, seed as u64, bias, t_min)
            .into_iter()
            .map(|c| WeatherCellJs {
                sector: c.sector,
                zone: sectors.get(c.sector).map_or(0, |s| s.zone),
                x: c.x,
                z: c.z,
                radius_m: c.radius_m,
                vx: c.vx,
                vz: c.vz,
                env: c.env,
                progress: c.progress,
                remain_min: c.remain_min,
                stage: match c.stage() {
                    crate::weather::CellStage::Forming => "forming",
                    crate::weather::CellStage::Raining => "raining",
                    crate::weather::CellStage::Clearing => "clearing",
                },
                snow: c.snow,
            })
            .collect()
    });
    to_js(&cells)
}

// --- Dungeon (procedural, seed-deterministic) ---

#[wasm_bindgen]
pub fn dungeon_floor_level_for_passability(floor: u8) -> i8 {
    crate::dungeon::floor_level_for_passability(floor)
}

thread_local! {
    static DUNGEON_LAYOUTS: RefCell<HashMap<String, Rc<Vec<crate::dungeon::FloorLayout>>>> =
        RefCell::new(HashMap::new());
}

thread_local! {
    static DUNGEON_VARIANTS: RefCell<HashMap<String, u32>> = RefCell::new(HashMap::new());
}

/// Adopt the server's `DungeonLayoutVariants` (parallel arrays; unlisted =
/// variant 0). Returns the ids whose maze changed; the caller re-adds their
/// passability.
#[wasm_bindgen]
pub fn dungeon_set_layout_variants(ids: Vec<String>, variants: Vec<u32>) -> Vec<String> {
    let next: HashMap<String, u32> = ids
        .into_iter()
        .zip(variants)
        .filter(|(_, variant)| *variant != 0)
        .collect();
    let changed: Vec<String> = DUNGEON_VARIANTS.with(|c| {
        let mut current = c.borrow_mut();
        let changed = current
            .iter()
            .filter(|(id, variant)| next.get(*id) != Some(*variant))
            .map(|(id, _)| id)
            .chain(next.keys().filter(|id| !current.contains_key(*id)))
            .cloned()
            .collect();
        *current = next;
        changed
    });
    DUNGEON_LAYOUTS.with(|c| {
        let mut layouts = c.borrow_mut();
        for id in &changed {
            layouts.remove(id);
        }
    });
    changed
}

/// Layouts are deterministic per entrance id and variant, so generate once
/// and memoize; entries drop only when a variant changes.
///
/// The hit path allocates nothing: the height queries below run per entity per
/// frame, and `entry()` would key every one of them with a fresh `String`.
fn dungeon_layouts(entrance_id: &str) -> Rc<Vec<crate::dungeon::FloorLayout>> {
    DUNGEON_LAYOUTS.with(|c| {
        if let Some(layouts) = c.borrow().get(entrance_id) {
            return layouts.clone();
        }
        let variant = DUNGEON_VARIANTS.with(|v| v.borrow().get(entrance_id).copied().unwrap_or(0));
        let layouts = Rc::new(crate::dungeon::generate_dungeon_variant(
            entrance_id,
            variant,
        ));
        c.borrow_mut()
            .insert(entrance_id.to_string(), layouts.clone());
        layouts
    })
}

/// Full layout of every floor of a dungeon, generated from the entrance id
/// and its current variant. Identical to what the server generates natively.
#[wasm_bindgen]
pub fn dungeon_layout(entrance_id: &str) -> Result<JsValue, JsError> {
    to_js(&*dungeon_layouts(entrance_id))
}

/// Fingerprint of a dungeon's generated layout (`dungeon::layout_hash_hex`),
/// for checking the wasm build against the native one.
#[wasm_bindgen]
pub fn dungeon_layout_hash(entrance_id: &str) -> String {
    crate::dungeon::layout_hash_hex(&dungeon_layouts(entrance_id))
}

/// Interior-door specs for one floor: wall side, opening span, wall line and
/// door id (see `dungeon::doors`).
#[wasm_bindgen]
pub fn dungeon_interior_doors(entrance_id: &str, depth: u8) -> Result<JsValue, JsError> {
    let doors = if depth == 0 {
        Vec::new()
    } else {
        dungeon_layouts(entrance_id)
            .get((depth - 1) as usize)
            .map(crate::dungeon::interior_doors)
            .unwrap_or_default()
    };
    to_js(&doors)
}

#[wasm_bindgen]
pub fn land_claim_min_level() -> u32 {
    crate::land::LAND_CLAIM_MIN_LEVEL
}

/// Copper the blesser charges per teleport scroll.
#[wasm_bindgen]
pub fn blessing_price() -> u32 {
    crate::bookmark::BLESSING_PRICE as u32
}

#[wasm_bindgen]
pub fn max_bookmarks() -> usize {
    crate::bookmark::MAX_BOOKMARKS
}

#[wasm_bindgen]
pub fn max_bookmark_name_chars() -> usize {
    crate::bookmark::MAX_NAME_CHARS
}

#[wasm_bindgen]
pub fn announcement_max_chars() -> usize {
    crate::messages::ANNOUNCEMENT_MAX_CHARS
}

#[wasm_bindgen]
pub fn world_constants() -> Result<JsValue, JsError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct WorldConstants {
        event_delivery_radius: f32,
    }
    to_js(&WorldConstants {
        event_delivery_radius: crate::EVENT_DELIVERY_RADIUS,
    })
}

/// Shared dungeon constants.
#[wasm_bindgen]
pub fn dungeon_constants() -> Result<JsValue, JsError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct DungeonConstants {
        grid: i32,
        floor_height: f32,
        wall_height: f32,
        floor_index_base: u8,
        shaft_w: i32,
        shaft_len: i32,
        landing_cells: f32,
        max_depth: u8,
        path_max_nodes: u32,
        cart_roll_speed: f32,
        lift_travel_ms: u32,
    }
    to_js(&DungeonConstants {
        grid: crate::dungeon::GRID,
        floor_height: crate::dungeon::DUNGEON_FLOOR_HEIGHT,
        wall_height: crate::dungeon::DUNGEON_WALL_HEIGHT,
        floor_index_base: crate::dungeon::DUNGEON_FLOOR_INDEX_BASE,
        shaft_w: crate::dungeon::SHAFT_W,
        shaft_len: crate::dungeon::SHAFT_LEN,
        landing_cells: crate::dungeon::LANDING_CELLS,
        max_depth: crate::dungeon::MAX_FLOORS,
        path_max_nodes: crate::dungeon::DUNGEON_PATH_MAX_NODES as u32,
        cart_roll_speed: crate::dungeon::CART_ROLL_SPEED,
        lift_travel_ms: crate::dungeon::LIFT_TRAVEL_MS,
    })
}

/// Generate the dungeon's passability (all floors + stair shafts,
/// including the surface entrance stairwell) and register it in the same
/// cache houses use. Movement collision, click-to-move A* and monster AI
/// pathing then work in the dungeon unchanged.
#[wasm_bindgen]
pub fn dungeon_add_passability(
    entrance_id: &str,
    entrance_x: f32,
    entrance_y: f32,
    entrance_z: f32,
) {
    let rp = pathfinding::dungeon_passability_with_doorways(
        &Position {
            x: entrance_x,
            y: entrance_y,
            z: entrance_z,
        },
        &dungeon_layouts(entrance_id),
    );
    with_cache_mut(|c| {
        crate::dungeon::register_passability(c, entrance_id, rp);
    });
}

#[wasm_bindgen]
pub fn dungeon_remove_passability(entrance_id: &str) {
    with_cache_mut(|c| crate::dungeon::unregister_passability(c, entrance_id));
}

/// Run one of the shared stair-shaft geometry queries for a registry dungeon,
/// mapping "no answer" onto `NaN` for JS. The entrance comes from the shared
/// registry rather than the caller: `data/dungeons.json`, which the browser
/// embeds, is generated from the same `data-src/dungeons.csv` the registry
/// reads, so there is no second placement to keep in step.
fn dungeon_geometry(
    entrance_id: &str,
    query: impl FnOnce(&Position, &[crate::dungeon::FloorLayout]) -> Option<f32>,
) -> f32 {
    let Some(def) = crate::dungeon::entrance(entrance_id) else {
        return f32::NAN;
    };
    query(&def.position(), &dungeon_layouts(entrance_id)).unwrap_or(f32::NAN)
}

/// Built floor height on house storey `floor` at (x, z), houses and floored
/// objects alike, or `NaN` on open terrain. `hint` breaks ties.
#[wasm_bindgen]
pub fn passability_storey_ground_y(floor: u8, x: f32, z: f32, hint: f32) -> f32 {
    with_cache(|cache| pathfinding::storey_ground_y(cache, floor, x, z, hint)).unwrap_or(f32::NAN)
}

/// Ground height on dungeon floor `depth` at (x, z), stair ramps included, or
/// `NaN` when the dungeon has no such floor. The single Y model every client
/// shares — see `dungeon::stairs`.
#[wasm_bindgen]
pub fn dungeon_floor_height_at(entrance_id: &str, depth: u8, x: f32, z: f32) -> f32 {
    dungeon_geometry(entrance_id, |entrance, layouts| {
        crate::dungeon::floor_height_at(entrance, layouts, depth, x, z)
    })
}

/// Surface entrance ramp height at (x, z), or `NaN` off the entrance shaft —
/// out there the terrain sampler owns Y.
#[wasm_bindgen]
pub fn dungeon_entrance_ramp_height_at(entrance_id: &str, x: f32, z: f32) -> f32 {
    dungeon_geometry(entrance_id, |entrance, layouts| {
        crate::dungeon::entrance_ramp_height_at(entrance, layouts, x, z)
    })
}

/// Run position along one of floor `depth`'s shafts, in `[0, shaft_len)` from
/// the entry (shallow) end; `NaN` off the footprint. `down` picks the shaft
/// descending to `depth + 1` instead of the one arriving at `depth`.
#[wasm_bindgen]
pub fn dungeon_shaft_run_pos(entrance_id: &str, depth: u8, down: bool, x: f32, z: f32) -> f32 {
    dungeon_geometry(entrance_id, |entrance, layouts| {
        let layout = layouts.get(depth.checked_sub(1)? as usize)?;
        let shaft = if down {
            layout.down_shaft.as_ref()?
        } else {
            &layout.up_shaft
        };
        crate::dungeon::shaft_run_pos(entrance, shaft, x, z)
    })
}

/// Rebuild one dungeon floor's passability with its current dynamic state:
/// `broken` props (indices into that floor's `props`) destroyed, opening their
/// cells, and every interior door not in `open_door_ids` sealed (the closed
/// segments are derived from the layout, same as the server). Both the
/// broken-prop set and the open-door set route the full current state through
/// here (on-entry snapshots and live toggles alike), so the two never clobber
/// each other. Pushed rail carts come as parallel `cart_ids`/`cart_offsets`;
/// `lift_above`/`lift_below` name the floor's `LiftState`s.
#[wasm_bindgen]
#[allow(clippy::too_many_arguments)]
pub fn dungeon_rebuild_floor(
    entrance_id: &str,
    depth: u8,
    broken: &[u32],
    open_door_ids: &[u32],
    cart_ids: &[u32],
    cart_offsets: &[i32],
    lift_above: JsValue,
    lift_below: JsValue,
) -> Result<(), JsError> {
    let lift = |value| {
        serde_wasm_bindgen::from_value::<LiftState>(value)
            .map_err(|e| JsError::new(&format!("Invalid lift state: {e}")))
    };
    let lifts = crate::dungeon::FloorLifts {
        above: lift(lift_above)?,
        below: lift(lift_below)?,
    };
    let open: HashSet<u32> = open_door_ids.iter().copied().collect();
    let carts: Vec<(u32, i32)> = cart_ids
        .iter()
        .copied()
        .zip(cart_offsets.iter().copied())
        .collect();
    let cells = pathfinding::dungeon_floor_cells(
        &dungeon_layouts(entrance_id),
        depth,
        broken,
        Some(&open),
        &carts,
        lifts,
    );
    if let Some(cells) = cells {
        with_cache_mut(|c| crate::dungeon::set_floor_cells(c, entrance_id, depth, cells));
    }
    Ok(())
}

/// Debug: dump one floor's per-cell edge bitmask (N=1, E=2, S=4, W=8) plus
/// its world min-corner origin and Y, so the client can draw a passability
/// wireframe. Returns null when the dungeon isn't registered or the floor
/// level isn't present.
#[wasm_bindgen]
pub fn dungeon_passability_floor_cells(
    entrance_id: &str,
    floor_level: u8,
) -> Result<JsValue, JsError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct FloorCellsJs {
        origin_x: f32,
        origin_z: f32,
        width: u8,
        depth: u8,
        y_base: f32,
        cells: Vec<u8>,
    }
    with_cache(|c| {
        let key = crate::dungeon::dungeon_cache_key(entrance_id);
        let Some(rp) = c.get(&key) else {
            return Ok(JsValue::NULL);
        };
        let Some(f) = rp.floors.iter().find(|f| f.floor_level == floor_level) else {
            return Ok(JsValue::NULL);
        };
        to_js(&FloorCellsJs {
            origin_x: rp.house_origin_x + f.origin_x as f32,
            origin_z: rp.house_origin_z + f.origin_z as f32,
            width: f.width,
            depth: f.depth,
            y_base: f.y_base,
            cells: f.cells.clone(),
        })
    })
}

/// `passability_find_path` with an explicit node budget — dungeon floors
/// are mazes and cross-floor routes can exhaust the housing default.
#[wasm_bindgen]
pub fn passability_find_path_budget(
    start_x: f32,
    start_z: f32,
    start_floor: u8,
    goal_x: f32,
    goal_z: f32,
    goal_floor: u8,
    max_nodes: u32,
) -> Result<JsValue, JsError> {
    let result = with_cache(|c| {
        pathfinding::find_and_smooth_path(
            start_x,
            start_z,
            start_floor,
            goal_x,
            goal_z,
            goal_floor,
            c,
            max_nodes as usize,
        )
    });
    to_js(&PathResultJs {
        waypoints: result
            .waypoints
            .iter()
            .map(|w| WaypointJs {
                x: w.x,
                z: w.z,
                floor: w.floor,
            })
            .collect(),
        found: result.found,
    })
}

#[wasm_bindgen]
pub fn passability_debug_info() -> Result<JsValue, JsError> {
    with_cache(|c| {
        let entries: Vec<String> = c.iter().map(|(id, rp)| {
            let total_cells: usize = rp.floors.iter().map(|f| f.cells.len()).sum();
            let non_zero: usize = rp.floors.iter()
                .flat_map(|f| f.cells.iter())
                .filter(|&&b| b != 0)
                .count();
            format!(
                "{}: origin=({:.1},{:.1}) aabb=({:.1},{:.1})→({:.1},{:.1}) floors={} stairwells={} cells={} non_zero={}",
                id, rp.house_origin_x, rp.house_origin_z,
                rp.min_x, rp.min_z, rp.max_x, rp.max_z,
                rp.floors.len(), rp.stairwells.len(),
                total_cells, non_zero
            )
        }).collect();
        to_js(&entries)
    })
}

// Serializable types for WASM return values
#[derive(Serialize)]
struct WaypointJs {
    x: f32,
    z: f32,
    floor: u8,
}

#[derive(Serialize)]
struct PathResultJs {
    waypoints: Vec<WaypointJs>,
    found: bool,
}
