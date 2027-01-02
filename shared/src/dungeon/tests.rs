//! Generator invariants over many seeds, plus a golden hash. The golden
//! test makes any algorithm drift an explicit, reviewed event: client and
//! server regenerate layouts independently from the same seed, so a
//! silent change desyncs deployed builds.

use super::*;
use crate::pathfinding::{find_and_smooth_path, PassabilityCache};

/// The two cells straddling a wall line, with the edge bit a shut door sets
/// on each: `(high_cell, low_cell, high_bit, low_bit)`.
type DoorCellPair = ((i32, i32), (i32, i32), u8, u8);

fn test_entrance() -> Position {
    Position {
        x: 100.0,
        y: 10.0,
        z: 200.0,
    }
}

#[test]
fn depth_in_range() {
    for seed in 0..500u64 {
        let d = dungeon_depth(seed);
        assert!(
            (MIN_DRAWN_FLOORS..=MAX_DRAWN_FLOORS).contains(&d),
            "seed {seed}: depth {d}"
        );
    }
}

#[test]
fn determinism_two_runs_identical() {
    for seed in [0u64, 1, 42, 0xdead_beef, u64::MAX] {
        let a = generate_dungeon(seed);
        let b = generate_dungeon(seed);
        assert_eq!(layout_hash(&a), layout_hash(&b), "seed {seed}");
        assert_eq!(format!("{a:?}"), format!("{b:?}"), "seed {seed}");
    }
}

/// Golden hash: if this fails you changed the generation algorithm (or
/// the RNG/dependency versions feeding it). That desyncs every deployed
/// client against the server — bump deliberately and deploy both sides
/// together.
#[test]
fn golden_layout_hash() {
    let floors = generate_dungeon_for("old_crypt");
    let h = layout_hash(&floors);
    assert_eq!(
        h, GOLDEN_OLD_CRYPT_HASH,
        "dungeon generation drifted: got {h:#x}"
    );
}

/// The registry's per-dungeon `boss`, `floors` and `entranceDir` columns
/// drive generation: orc_warrens is 10 floors deep, its chest is guarded by
/// orc_boss and its entrance door opens south (+z), ogre_stronghold reaches
/// 15 under ogre_boss, while old_crypt keeps goblin_boss.
#[test]
fn per_dungeon_boss_floors_and_entrance_dir() {
    fn final_boss(floors: &[FloorLayout]) -> &SpawnSpec {
        let last = floors.last().unwrap();
        assert!(last.chest.is_some());
        let mut bosses = last.spawns.iter().filter(|s| s.is_boss);
        let boss = bosses.next().expect("final floor has a boss");
        assert!(bosses.next().is_none(), "exactly one boss");
        boss
    }

    let floors = generate_dungeon_for("orc_warrens");
    assert_eq!(floors.len(), 10);
    let up = floors[0].up_shaft;
    assert!(
        up.along_z && up.reversed,
        "entranceDir=s: entry landing at the +z end, door facing south"
    );
    assert_eq!(final_boss(&floors).monster_type, "orc_boss");

    let floors = generate_dungeon_for("ogre_stronghold");
    assert_eq!(floors.len(), 15, "a deep dungeon must not dead-end early");
    assert_eq!(final_boss(&floors).monster_type, "ogre_boss");

    assert_eq!(
        final_boss(&generate_dungeon_for("old_crypt")).monster_type,
        BOSS_MONSTER_TYPE
    );
}

#[test]
fn skeleton_crypt_has_twenty_floors_and_its_own_monsters() {
    let floors = generate_dungeon_for("skeleton_crypt");
    assert_eq!(floors.len(), 20);
    assert!(!floors[0].up_shaft.along_z && !floors[0].up_shaft.reversed);
    assert_eq!(
        locked_depths(floors.len() as u8).collect::<Vec<_>>(),
        [5, 10, 15, 20]
    );
    assert_eq!(
        floors.iter().filter(|floor| floor.chest.is_some()).count(),
        1
    );
    let bosses = bosses_with_allowed_spawns(&floors, |depth| match depth {
        1..=5 => &["skeleton_weak", "skeleton"],
        6..=10 => &["skeleton", "skeleton_warrior"],
        11..=15 => &["skeleton", "skeleton_warrior"],
        _ => &["skeleton_warrior"],
    });
    assert_eq!(bosses, [(20, "skeleton_knight")]);
    assert_eq!(
        layout_hash(&floors),
        layout_hash(&generate_dungeon_for("skeleton_crypt"))
    );
    for id in ["old_crypt", "orc_warrens", "ogre_stronghold"] {
        assert!(generate_dungeon_for(id)
            .iter()
            .flat_map(|floor| &floor.spawns)
            .all(|spawn| !spawn.monster_type.starts_with("skeleton")));
    }
}

#[test]
fn sundered_bastion_has_twenty_five_floors_and_its_own_monsters() {
    let floors = generate_dungeon_for("sundered_bastion");
    assert_eq!(floors.len(), 25);
    assert!(floors[0].up_shaft.along_z && floors[0].up_shaft.reversed);
    assert_eq!(
        locked_depths(floors.len() as u8).collect::<Vec<_>>(),
        [5, 10, 15, 20, 25]
    );
    let bosses = bosses_with_allowed_spawns(&floors, |depth| match depth {
        1..=5 => &["stone_golem", "lizardfolk"],
        6..=10 => &["lizardfolk", "cyclop", "skeleton"],
        11..=20 => &["cyclop", "skeleton", "skeleton_warrior"],
        _ => &["stone_golem", "cyclop", "skeleton_warrior"],
    });
    assert_eq!(bosses, [(25, "barkan")]);
}

/// Every floor's regular spawns, checked against the allowed types for its
/// depth, plus the bosses found on the way down.
fn bosses_with_allowed_spawns(
    floors: &[FloorLayout],
    allowed: impl Fn(u8) -> &'static [&'static str],
) -> Vec<(u8, &str)> {
    let mut bosses = Vec::new();
    for floor in floors {
        let mut regular = 0;
        for spawn in &floor.spawns {
            assert!(spawn.aggressive);
            if spawn.is_boss {
                bosses.push((floor.depth, spawn.monster_type.as_str()));
                continue;
            }
            regular += 1;
            assert!(
                allowed(floor.depth).contains(&spawn.monster_type.as_str()),
                "{} on floor {}",
                spawn.monster_type,
                floor.depth
            );
        }
        assert!(regular > 0, "empty floor {}", floor.depth);
    }
    bosses
}

#[test]
fn thieves_den_has_twenty_floors_and_its_own_monsters() {
    let floors = generate_dungeon_for("thieves_den");
    assert_eq!(floors.len(), 20);
    assert!(!floors[0].up_shaft.along_z && !floors[0].up_shaft.reversed);
    assert_eq!(
        locked_depths(floors.len() as u8).collect::<Vec<_>>(),
        [5, 10, 15, 20]
    );
    let bosses = bosses_with_allowed_spawns(&floors, |depth| match depth {
        1..=5 => &["kobold_cutpurse"],
        6..=10 => &["hobgoblin_thug", "gnoll_stalker"],
        11..=15 => &["hobgoblin_thug", "gnoll_stalker", "bugbear_enforcer"],
        _ => &["bugbear_enforcer"],
    });
    assert_eq!(bosses, [(20, "thief_king")]);
    assert_eq!(layout_hash(&floors), GOLDEN_THIEVES_DEN_HASH);
}

#[test]
fn shadow_guild_has_twenty_five_floors_and_its_own_monsters() {
    let floors = generate_dungeon_for("shadow_guild");
    assert_eq!(floors.len(), 25);
    assert!(floors[0].up_shaft.along_z && floors[0].up_shaft.reversed);
    assert_eq!(
        locked_depths(floors.len() as u8).collect::<Vec<_>>(),
        [5, 10, 15, 20, 25]
    );
    let bosses = bosses_with_allowed_spawns(&floors, |depth| match depth {
        1..=5 => &["orc_bruiser", "lizardfolk_assassin"],
        6..=10 => &[
            "lizardfolk_assassin",
            "ogre_smuggler",
            "hobgoblin_thug",
            "gnoll_stalker",
        ],
        11..=20 => &[
            "ogre_smuggler",
            "hobgoblin_thug",
            "gnoll_stalker",
            "bugbear_enforcer",
        ],
        _ => &["orc_bruiser", "ogre_smuggler", "bugbear_enforcer"],
    });
    assert_eq!(bosses, [(25, "shadow_master")]);
    assert_eq!(layout_hash(&floors), GOLDEN_SHADOW_GUILD_HASH);
}

#[test]
fn blackvein_mine_has_twenty_five_floors_and_its_own_monsters() {
    let floors = generate_dungeon_for("blackvein_mine");
    assert_eq!(floors.len(), 25);
    assert!(!floors[0].up_shaft.along_z && !floors[0].up_shaft.reversed);
    assert_eq!(
        locked_depths(floors.len() as u8).collect::<Vec<_>>(),
        [5, 10, 15, 20, 25]
    );
    let (last, rest) = floors.split_last().unwrap();
    let bosses = bosses_with_allowed_spawns(rest, |depth| match depth {
        1..=5 => &["mine_remnant"],
        6..=10 => &["mine_crystal"],
        11..=15 => &["mine_twisted"],
        16..=20 => &["mine_veinfused"],
        _ => &["mine_predator"],
    });
    assert!(bosses.is_empty());
    let alone: Vec<_> = last
        .spawns
        .iter()
        .map(|s| (s.is_boss, s.monster_type.as_str()))
        .collect();
    assert_eq!(alone, [(true, "mine_foreman")]);
    let carts: usize = floors
        .iter()
        .flat_map(|f| &f.props)
        .filter(|p| p.kind == PropKind::MineRailCart)
        .count();
    assert!(carts > 0, "no rail carts");
    assert_eq!(layout_hash(&floors), GOLDEN_BLACKVEIN_MINE_HASH);
}

#[test]
fn hall_of_echoes_keeps_six_packed_rooms_on_three_floors_every_night() {
    let def = entrance("echo_hall").unwrap();
    assert!(def.no_loot);
    assert_eq!(def.xp_percent, 250);
    assert_eq!(def.respawn_secs, Some(15));
    for night in 0..200 {
        let floors = generate_dungeon_variant(&def.id, night);
        let at = format!("night {night}");
        assert_eq!(floors.len(), 3, "{at}");
        assert_eq!(locked_depths(floors.len() as u8).count(), 0);
        assert!(floors[0].up_shaft.is_stairs(), "{at}");
        for (floor, next) in floors.iter().zip(&floors[1..]) {
            assert_eq!(floor.down_shaft, Some(next.up_shaft), "{at}");
            assert!(next.up_shaft.crystal, "{at}");
        }
        for floor in &floors {
            assert!(floor.chest.is_none(), "{at}");
            assert_eq!(floor.rooms.len(), 6, "{at}");
            assert_eq!(super::doors::wall_openings(floor).len(), 10, "{at}");
            assert!(interior_doors(floor).is_empty(), "{at}");
            let kind = ["echo_orc", "echo_ogre", "echo_golem"][usize::from(floor.depth) - 1];
            assert!(floor
                .spawns
                .iter()
                .all(|s| !s.is_boss && !s.aggressive && s.monster_type == kind));
            for (i, room) in floor.rooms.iter().enumerate() {
                assert!(room.w >= 18 && room.d >= 18, "{at}");
                let mobs = floor.spawns.iter().filter(|s| room.contains(s.x, s.z));
                let expected = if i == 0 { 0 } else { super::gen::MOBS_PER_ROOM };
                assert_eq!(mobs.count(), expected, "{at} room {i}");
            }
            assert!(floor.props.len() >= 12, "{at}: {}", floor.props.len());
            assert!(floor.props.iter().all(|p| p.kind == PropKind::CaveCrystal));
        }
        assert!(layout_is_traversable(&def.position(), &floors), "{at}");
    }
}

#[test]
fn a_crystal_is_sealed_on_both_floors_with_open_floor_in_front() {
    let def = entrance("echo_hall").unwrap();
    for night in 0..50 {
        for floor in generate_dungeon_variant(&def.id, night) {
            let cells = floor_passability_cells(&floor);
            let at = |(x, z): (i32, i32)| cells[(x + z * GRID) as usize];
            for (crystal, _) in floor.crystals() {
                let r = crystal.rect();
                for z in r.z..r.z + r.d {
                    for x in r.x..r.x + r.w {
                        assert_eq!(at((x, z)), EDGE_ALL);
                    }
                }
                assert_eq!(at(crystal.crystal_landing_cell()), 0);
                assert_eq!(crystal.entry_cell(), crystal.exit_cell());
            }
        }
    }
}

// Updated for chest flank and front clearance.
const GOLDEN_OLD_CRYPT_HASH: u64 = 0x216b_8cee_51ff_2b67;
const GOLDEN_THIEVES_DEN_HASH: u64 = 0x1d9e_c735_df9d_e607;
const GOLDEN_SHADOW_GUILD_HASH: u64 = 0x2e1f_1554_a751_5c10;
const GOLDEN_BLACKVEIN_MINE_HASH: u64 = 0xd9ed_6b08_9577_3c66;

/// The client's wasm build checks the same fixture (`dungeonLayouts.test.ts`),
/// so any draw that differs between wasm32 and native fails one side.
/// Regenerate with `UPDATE_LAYOUT_FIXTURE=1 cargo test -p onlinerpg-shared layouts_match`.
#[test]
fn layouts_match_the_shared_fixture() {
    const PATH: &str = "src/dungeon/layout_hashes.fixture.json";
    let actual: serde_json::Value = entrances()
        .iter()
        .map(|e| {
            (
                e.id.clone(),
                layout_hash_hex(&generate_dungeon_for(&e.id)).into(),
            )
        })
        .collect::<serde_json::Map<_, _>>()
        .into();
    if std::env::var_os("UPDATE_LAYOUT_FIXTURE").is_some() {
        let text = serde_json::to_string_pretty(&actual).unwrap() + "\n";
        std::fs::write(format!("{}/{PATH}", env!("CARGO_MANIFEST_DIR")), text).unwrap();
    }
    let expected: serde_json::Value =
        serde_json::from_str(include_str!("layout_hashes.fixture.json")).unwrap();
    assert_eq!(actual, expected, "{PATH} is stale; see this test's doc");
}

/// Mine floors never fall back to the single wrap room: plain floors are a
/// corridor of chambers, and every locked floor but the last forks into three
/// work rooms with the way down in exactly one.
#[test]
fn mine_floors_keep_their_shape_over_many_seeds() {
    for seed in 0..200u64 {
        let floors = super::gen::generate_dungeon_with(
            seed,
            seed,
            Some(25),
            BOSS_MONSTER_TYPE,
            None,
            "",
            super::LayoutStyle::Mine,
        );
        assert_eq!(floors.len(), 25, "seed {seed}");
        for (f, next) in floors.iter().zip(floors.iter().skip(1)) {
            assert_eq!(next.up_shaft, f.down_shaft.unwrap(), "seed {seed}");
        }
        for f in &floors {
            let at = format!("seed {seed} depth {}", f.depth);
            assert_eq!(f.up_shaft.lift, f.depth > 1, "{at}");
            assert!(f.down_shaft.is_none_or(|s| s.lift), "{at}");
            for (lift, _) in f.lifts() {
                for (x, z) in lift.lift_ends().chain(lift.lift_lever_cell()) {
                    assert!(f.is_carved(x, z) && !f.in_shaft(x, z), "{at}: lift side");
                    assert!(!f.has_solid_prop(x, z), "{at}: prop at the lift");
                }
            }
            for (i, a) in f.rooms.iter().enumerate() {
                for b in &f.rooms[i + 1..] {
                    assert!(
                        !a.expanded(super::gen::mine::ROOM_GAP).intersects(b),
                        "{at}: rooms touch"
                    );
                }
            }
            let n = f.rooms.len();
            let fork = is_locked_depth(f.depth) && f.depth < 25;
            if fork {
                assert_eq!(n, 5, "{at}");
                let down = f.down_shaft.unwrap();
                let holders = f.rooms[2..]
                    .iter()
                    .filter(|r| r.contains(down.x, down.z))
                    .count();
                assert_eq!(holders, 1, "{at}");
            } else {
                assert!((4..=5).contains(&n), "{at}");
            }
            // Corridors never meet outside rooms: one piece per corridor.
            let links = if fork { 4 } else { n - 1 };
            assert_eq!(corridor_pieces(f), links, "{at}: corridors meet");
            // A corridor through a room would open extra mouths in it.
            let openings = super::doors::wall_openings(f);
            for room in 0..n {
                let corridors = match (fork, room) {
                    (true, 1) => 4,
                    (false, r) if r > 0 && r < n - 1 => 2,
                    _ => 1,
                };
                let mouths = openings.iter().filter(|o| o.room == room).count();
                assert!(mouths <= corridors, "{at}: room {room} has {mouths} mouths");
            }
            // Support posts stand in corridors with rock behind, in facing
            // pairs, and none below floor 20.
            let posts: Vec<_> = f
                .props
                .iter()
                .filter(|p| p.kind == PropKind::MineTimberPost)
                .collect();
            assert_eq!(posts.len() % 2, 0, "{at}");
            if f.depth > 20 {
                assert!(posts.is_empty(), "{at}");
            }
            // Rail pieces lie only in corridors, on floors 6–15.
            for r in f.props.iter().filter(|p| p.kind == PropKind::MineRail) {
                assert!(
                    super::gen::mine::RAIL_DEPTHS.contains(&f.depth),
                    "{at}: rail"
                );
                for (x, z) in r.cells() {
                    assert!(
                        super::gen::cell_is_corridor(f, x, z),
                        "{at}: rail off the corridor"
                    );
                }
            }
            // Each long enough run carries one cart on its rail, and the
            // lane beside it stays open.
            let runs = rail_runs(f);
            let carts: Vec<_> = f
                .props
                .iter()
                .filter(|p| p.kind == PropKind::MineRailCart)
                .collect();
            let long = runs
                .iter()
                .filter(|r| r.len() >= super::gen::mine::CART_RUN_MIN)
                .count();
            assert!(carts.len() <= long, "{at}: carts");
            for c in carts {
                for (x, z) in c.cells() {
                    assert!(
                        !f.spawns.iter().any(|s| (s.x, s.z) == (x, z)),
                        "{at}: monster spawns inside a cart"
                    );
                }
                let run = cart_rail_run(f, c).unwrap_or_else(|| panic!("{at}: cart off its rail"));
                let (sx, sz) = if run.along_x { (0, 1) } else { (1, 0) };
                for (x, z) in c.cells() {
                    let open = [-1, 1].into_iter().any(|k| {
                        let cell = (x + k * sx, z + k * sz);
                        super::gen::cell_is_corridor(f, cell.0, cell.1)
                            && !f
                                .props
                                .iter()
                                .any(|p| p.kind.is_solid() && p.cells().any(|q| q == cell))
                    });
                    assert!(open, "{at}: cart blocks both lanes");
                }
            }
            // Fork floors theme their work rooms: a tool store, an ore yard
            // and a rest area without mine fixtures. Elsewhere each fixture
            // keeps to its depth bands, all its cells within one room.
            let fixture = |p: &&PropSpec| {
                p.kind.is_solid()
                    && !matches!(
                        p.kind,
                        PropKind::Barrel
                            | PropKind::Crate
                            | PropKind::Chest
                            | PropKind::MineRailCart
                    )
            };
            let in_room = |p: &PropSpec, rooms: &[Room]| {
                rooms
                    .iter()
                    .any(|r| p.cells().all(|(x, z)| r.contains(x, z)))
            };
            if fork {
                let mut themes: Vec<_> = f.rooms[2..]
                    .iter()
                    .map(|r| {
                        let kinds: Vec<_> = f
                            .props
                            .iter()
                            .filter(fixture)
                            .filter(|p| r.contains(p.x, p.z))
                            .map(|p| p.kind)
                            .collect();
                        if kinds.contains(&PropKind::MineToolRack) {
                            "tools"
                        } else if kinds.contains(&PropKind::MineOreHeap) {
                            "ore"
                        } else {
                            assert!(kinds.is_empty(), "{at}: rest area {kinds:?}");
                            "rest"
                        }
                    })
                    .collect();
                themes.sort();
                assert_eq!(themes, ["ore", "rest", "tools"], "{at}");
            }
            for p in f.props.iter().filter(fixture) {
                assert!(in_room(p, &f.rooms), "{at}: {:?} off a room", p.kind);
                let banded = super::gen::mine::FIXTURES
                    .iter()
                    .any(|x| x.kind == p.kind && x.depths.contains(&f.depth));
                assert!(
                    banded || (fork && in_room(p, &f.rooms[2..])),
                    "{at}: {:?} out of its depths",
                    p.kind
                );
            }
            // Tool racks back onto a north or east wall with both cells.
            for r in f.props.iter().filter(|p| p.kind == PropKind::MineToolRack) {
                let back = match r.rotation {
                    0 => (0, -1),
                    270 => (1, 0),
                    y => panic!("{at}: rack yaw {y}"),
                };
                for (x, z) in r.cells() {
                    assert!(
                        !f.is_carved(x + back.0, z + back.1),
                        "{at}: rack off the wall"
                    );
                }
            }
            for p in posts {
                let (bx, bz) = match p.rotation {
                    0 => (p.x, p.z - 1),
                    180 => (p.x, p.z + 1),
                    90 => (p.x - 1, p.z),
                    270 => (p.x + 1, p.z),
                    r => panic!("{at}: post yaw {r}"),
                };
                assert!(super::gen::cell_is_corridor(f, p.x, p.z), "{at}");
                assert!(!f.is_carved(bx, bz), "{at}: post off the wall");
            }
        }
        let last = floors.last().unwrap();
        let (cx, cz) = last.chest.unwrap();
        assert!(last.rooms.last().unwrap().contains(cx, cz), "seed {seed}");
    }
}

/// Connected pieces of carved cells away from every room; corridors may
/// meet only within `ISOLATION` cells of a room.
fn corridor_pieces(f: &FloorLayout) -> usize {
    let near = |x, z| {
        f.rooms
            .iter()
            .any(|r| r.expanded(super::gen::mine::ISOLATION).contains(x, z))
    };
    let open = |x: i32, z: i32| f.is_carved(x, z) && !near(x, z);
    let mut seen = vec![false; (GRID * GRID) as usize];
    let mut pieces = 0;
    for start in 0..GRID * GRID {
        if seen[start as usize] || !open(start % GRID, start / GRID) {
            continue;
        }
        pieces += 1;
        let mut stack = vec![(start % GRID, start / GRID)];
        seen[start as usize] = true;
        while let Some((x, z)) = stack.pop() {
            for (nx, nz) in DIRS.map(|(dx, dz)| (x + dx, z + dz)) {
                if (0..GRID).contains(&nx) && (0..GRID).contains(&nz) && open(nx, nz) {
                    let i = (nx + nz * GRID) as usize;
                    if !seen[i] {
                        seen[i] = true;
                        stack.push((nx, nz));
                    }
                }
            }
        }
    }
    pieces
}

#[test]
fn structure_invariants_many_seeds() {
    for seed in 0..200u64 {
        let floors = generate_dungeon(seed);
        let total = floors.len() as u8;
        assert!((1..=MAX_DRAWN_FLOORS).contains(&total), "seed {seed}");

        for (i, f) in floors.iter().enumerate() {
            let depth = i as u8 + 1;
            assert_eq!(f.depth, depth, "seed {seed}");
            assert!(
                (1..=5).contains(&f.rooms.len()),
                "seed {seed} depth {depth}: {} rooms",
                f.rooms.len()
            );

            // Rooms in bounds, non-overlapping (fallback floors have 1 room).
            for r in &f.rooms {
                assert!(r.x >= 1 && r.z >= 1 && r.x + r.w < GRID && r.z + r.d < GRID);
            }

            // Shaft alignment: this floor's down shaft is the next floor's up shaft.
            if let Some(down) = f.down_shaft {
                assert!(
                    depth < total,
                    "seed {seed}: down shaft on final floor {depth}"
                );
                assert_eq!(
                    floors[i + 1].up_shaft,
                    down,
                    "seed {seed} depth {depth}: shaft misaligned"
                );
            } else {
                assert_eq!(depth, total, "seed {seed}: dead end at {depth}/{total}");
                assert!(f.chest.is_some(), "seed {seed}: final floor missing chest");
                assert!(
                    f.spawns.iter().any(|s| s.is_boss),
                    "seed {seed}: final floor missing boss"
                );
            }

            // Shaft footprints carved on this floor.
            let mut shaft_cells = shaft_footprint(&f.up_shaft);
            if let Some(ref d) = f.down_shaft {
                shaft_cells.extend(shaft_footprint(d));
            }
            for (x, z) in &shaft_cells {
                assert!(
                    f.is_carved(*x, *z),
                    "seed {seed} depth {depth}: shaft cell uncarved"
                );
            }

            // Spawns on carved, non-shaft cells.
            for s in &f.spawns {
                assert!(
                    f.is_carved(s.x, s.z),
                    "seed {seed} depth {depth}: spawn off-grid"
                );
                if !s.is_boss {
                    assert!(
                        !f.up_shaft.contains(s.x, s.z)
                            && !f
                                .down_shaft
                                .as_ref()
                                .is_some_and(|sh| sh.contains(s.x, s.z)),
                        "seed {seed} depth {depth}: spawn in shaft"
                    );
                }
            }
            assert!(!f.spawns.is_empty(), "seed {seed} depth {depth}: no spawns");
        }

        // First floor's up shaft entry lands on the grid center (entrance).
        let entry = floors[0].up_shaft.entry_cell();
        let half = GRID / 2;
        assert!(
            (entry.0 - half).abs() <= 1 && (entry.1 - half).abs() <= 1,
            "seed {seed}: entrance entry cell {entry:?}"
        );
    }
}

/// Locked floors (every 5th) keep their stair room behind exactly one door
/// that only the key works; no other floor has a locked door, and no floor
/// spawns monsters in a room with stairs. A fallback floor is one room, so
/// it has no exit to lock and is skipped.
#[test]
fn locked_floors_have_one_keyed_exit_and_stair_rooms_stay_quiet() {
    for seed in 0..200u64 {
        for f in generate_dungeon(seed) {
            for s in f.spawns.iter().filter(|s| !s.is_boss) {
                assert!(
                    !gen::cell_in_stair_room(&f, s.x, s.z),
                    "seed {seed} depth {}: spawn in a stair room",
                    f.depth
                );
            }
            let locked = locked_door_ids(&f);
            if !is_locked_depth(f.depth) || f.rooms.len() == 1 {
                assert!(locked.is_empty(), "seed {seed} depth {}", f.depth);
                continue;
            }
            assert_eq!(locked.len(), 1, "seed {seed} depth {}", f.depth);
            let doors = interior_doors(&f);
            let door = doors
                .iter()
                .find(|d| d.door_id == locked[0])
                .expect("the locked exit is always doored");
            assert!(door.locked && door.room == 0);
            assert_eq!(
                doors.iter().filter(|d| d.room == 0).count(),
                1,
                "seed {seed} depth {}: the stair room has a second exit",
                f.depth
            );
        }
    }
}

#[test]
fn key_depths_follow_the_locked_floors() {
    assert_eq!(locked_depths(15).collect::<Vec<_>>(), [5, 10, 15]);
    assert_eq!(locked_depths(7).collect::<Vec<_>>(), [5]);
    assert_eq!(locked_depths(4).count(), 0);
    assert_eq!(key_depth_for(1, 5), Some(5));
    assert_eq!(key_depth_for(4, 5), Some(5));
    assert_eq!(key_depth_for(5, 10), None, "a locked floor drops no key");
    assert_eq!(key_depth_for(6, 10), Some(10));
    assert_eq!(key_depth_for(11, 12), None, "nothing locked below");
    assert_eq!(relevant_key_depth(5, 10), Some(5));
    assert_eq!(relevant_key_depth(6, 10), Some(10));
    assert_eq!(key_drop_floors(10), 6..=9);
}

fn shaft_footprint(s: &StairShaft) -> Vec<(i32, i32)> {
    let r = s.rect();
    let mut cells = Vec::new();
    for z in r.z..r.z + r.d {
        for x in r.x..r.x + r.w {
            cells.push((x, z));
        }
    }
    cells
}

/// The runtime twin of `shaft_opens_to_room_only_at_its_landing`: the rule has
/// to survive the stairwell consult, which lets a move through when *either*
/// connected floor allows it. A shaft's far landing is open on the other
/// floor's grid by design, so an unconditional consult turned those cells into
/// a side door out of the room and onto a one-storey drop.
#[test]
fn a_room_cell_never_opens_onto_a_shaft_cell_of_another_floor() {
    let entrance = test_entrance();
    for seed in 0..40u64 {
        let floors = generate_dungeon(seed);
        let mut cache = PassabilityCache::new();
        cache.insert(
            dungeon_cache_key("t"),
            passability_with_doors_open(&entrance, &floors),
        );

        for layout in &floors {
            let floor = passability_floor_for_depth(layout.depth);
            let y = floor_world_y(entrance.y, layout.depth);
            let blocked = |a: (i32, i32), b: (i32, i32)| {
                let from = cell_center(&entrance, layout.depth, a);
                let to = cell_center(&entrance, layout.depth, b);
                crate::pathfinding::is_movement_blocked(
                    &cache,
                    from.x,
                    from.z,
                    to.x,
                    to.z,
                    floor,
                    Some(y),
                )
            };

            let mut shafts = vec![(&layout.up_shaft, SHAFT_LEN - 1)];
            if let Some(ref d) = layout.down_shaft {
                shafts.push((d, 0));
            }

            for (shaft, own_step) in shafts {
                // The landing row this floor stands on, SHAFT_W wide.
                let own: Vec<_> = (0..SHAFT_W).map(|w| shaft.step_cell(own_step, w)).collect();
                let footprint = shaft_footprint(shaft);
                let mut reachable = false;

                for &(x, z) in &footprint {
                    for (dx, dz) in DIRS {
                        let (nx, nz) = (x + dx, z + dz);
                        if !layout.is_carved(nx, nz) || shaft.contains(nx, nz) {
                            continue;
                        }
                        if own.contains(&(x, z)) {
                            reachable |= !blocked((nx, nz), (x, z)) && !blocked((x, z), (nx, nz));
                            continue;
                        }
                        assert!(
                            blocked((nx, nz), (x, z)),
                            "seed {seed} depth {}: room ({nx},{nz}) opens onto \
                             shaft cell ({x},{z}) that belongs to another floor",
                            layout.depth
                        );
                    }
                }

                assert!(
                    reachable,
                    "seed {seed} depth {}: shaft {shaft:?} landing sealed off from its own floor",
                    layout.depth
                );
            }
        }
    }
}

/// Verify the descent from the surface to the chest with real passability.
#[test]
fn full_descent_path_through_passability() {
    let cases = (0..40u64)
        .map(|seed| {
            (
                format!("seed {seed}"),
                test_entrance(),
                generate_dungeon(seed),
            )
        })
        .chain(entrances().iter().map(|def| {
            (
                def.id.clone(),
                def.position(),
                generate_dungeon_for(&def.id),
            )
        }));
    for (case, entrance, floors) in cases {
        let rp = passability_with_doors_open(&entrance, &floors);
        let mut cache = PassabilityCache::new();
        cache.insert(dungeon_cache_key("t"), rp);

        // Surface → depth 1 up-shaft exit.
        let surface = cell_center(&entrance, 0, floors[0].up_shaft.entry_cell());
        let arrival = cell_center(&entrance, 1, floors[0].up_shaft.exit_cell());
        let res = find_and_smooth_path(
            surface.x,
            surface.z,
            0,
            arrival.x,
            arrival.z,
            passability_floor_for_depth(1),
            &cache,
            DUNGEON_PATH_MAX_NODES,
        );
        assert!(res.found, "{case}: surface → depth 1 path not found");

        for f in &floors {
            let from = cell_center(&entrance, f.depth, f.up_shaft.exit_cell());
            let floor = passability_floor_for_depth(f.depth);
            let goal_cell = match f.down_shaft {
                Some(ref d) => d.entry_cell(),
                None => f
                    .chest
                    .map_or_else(|| f.rooms.last().unwrap().center(), |c| f.stand_cell(c)),
            };
            let goal = cell_center(&entrance, f.depth, goal_cell);
            let res = find_and_smooth_path(
                from.x,
                from.z,
                floor,
                goal.x,
                goal.z,
                floor,
                &cache,
                DUNGEON_PATH_MAX_NODES,
            );
            assert!(
                res.found,
                "{case} depth {}: arrival → {} unreachable",
                f.depth,
                if f.down_shaft.is_some() {
                    "down stairs"
                } else {
                    "chest"
                }
            );
        }
    }
}

/// Uncarved rock is impassable in every direction: a mover put there by a
/// floor change at a shaft's margin cannot roam it.
#[test]
fn rock_is_sealed_on_every_side() {
    for seed in 0..20u64 {
        for layout in &generate_dungeon(seed) {
            let cells = floor_passability_cells(layout);
            for z in 0..GRID {
                for x in 0..GRID {
                    if !layout.is_carved(x, z) {
                        assert_eq!(cells[(x + z * GRID) as usize], super::EDGE_ALL);
                    }
                }
            }
        }
    }
}

/// Each stair shaft must be a dead-end on its floor: the only shaft cells that
/// open onto a room cell are this floor's own landing. Otherwise same-floor A*
/// treats the footprint (which sits inside a room) as a cut-through and marches
/// a monster across it onto steps that render at the adjacent floor's height.
/// The steps must *also* stay open along the run, or a descending player —
/// collision-checked against this floor once their Y drops into its range —
/// gets stuck mid-stairs. This guards both failure modes.
#[test]
fn shaft_opens_to_room_only_at_its_landing() {
    use super::{EDGE_E, EDGE_N, EDGE_S, EDGE_W};
    const EDGES: [(i32, i32, u8, u8); 4] = [
        (0, -1, EDGE_N, EDGE_S),
        (0, 1, EDGE_S, EDGE_N),
        (1, 0, EDGE_E, EDGE_W),
        (-1, 0, EDGE_W, EDGE_E),
    ];

    for seed in 0..60u64 {
        let floors = generate_dungeon(seed);
        for layout in &floors {
            let cells = floor_passability_cells(layout);
            let blocked = |x: i32, z: i32, leave: u8, nx: i32, nz: i32, enter: u8| {
                cells[(x + z * GRID) as usize] & leave != 0
                    || cells[(nx + nz * GRID) as usize] & enter != 0
            };

            // Footprint of every shaft on this floor and the live landing rows
            // (SHAFT_W wide) it legitimately stands on.
            let mut shaft = std::collections::HashSet::new();
            let mut landings = std::collections::HashSet::new();
            for (x, z) in shaft_footprint(&layout.up_shaft) {
                shaft.insert((x, z));
            }
            for w in 0..SHAFT_W {
                landings.insert(layout.up_shaft.step_cell(SHAFT_LEN - 1, w));
            }
            if let Some(ref d) = layout.down_shaft {
                for (x, z) in shaft_footprint(d) {
                    shaft.insert((x, z));
                }
                for w in 0..SHAFT_W {
                    landings.insert(d.step_cell(0, w));
                }
            }

            // A shaft cell may open onto a carved room cell only if it is a live
            // landing — that single opening is the one way onto the stairs.
            for &(x, z) in &shaft {
                for (dx, dz, leave, enter) in EDGES {
                    let (nx, nz) = (x + dx, z + dz);
                    if !(0..GRID).contains(&nx) || !(0..GRID).contains(&nz) {
                        continue;
                    }
                    if !layout.carved[(nx + nz * GRID) as usize] || shaft.contains(&(nx, nz)) {
                        continue; // wall or another shaft cell — not a room opening
                    }
                    if !blocked(x, z, leave, nx, nz, enter) {
                        assert!(
                            landings.contains(&(x, z)),
                            "seed {seed} depth {}: non-landing shaft cell ({x},{z}) \
                             opens into room cell ({nx},{nz})",
                            layout.depth
                        );
                    }
                }
            }

            // Steps must stay walkable along the run, or descent breaks: the
            // up-shaft exit landing must connect to the step just above it.
            let exit = layout.up_shaft.exit_cell();
            let step = layout.up_shaft.step_cell(SHAFT_LEN - 2, 0);
            let delta = (step.0 - exit.0, step.1 - exit.1);
            let &(_, _, leave, enter) = EDGES
                .iter()
                .find(|&&(dx, dz, _, _)| (dx, dz) == delta)
                .expect("adjacent steps differ by one cell");
            assert!(
                !blocked(exit.0, exit.1, leave, step.0, step.1, enter),
                "seed {seed} depth {}: up-shaft exit landing sealed off from its steps",
                layout.depth
            );
        }
    }
}

/// A blow must not cross a stair shaft's side wall either. Shaft cells belong
/// to both adjacent floors, so the query's stairwell consult ("block only when
/// every connected floor refuses") is what has to hold here — a plain wall test
/// would not prove it.
#[test]
fn attacks_refuse_to_cross_a_shaft_side_wall() {
    use crate::pathfinding::attack_line_blocked;
    let entrance = test_entrance();
    for seed in 0..20u64 {
        let floors = generate_dungeon(seed);
        let mut cache = PassabilityCache::new();
        cache.insert(
            "dungeon".to_string(),
            dungeon_passability(&entrance, &floors),
        );

        for layout in &floors {
            let shaft = &layout.up_shaft;
            // Midway along the run: never a landing, so both flanks are walled.
            let step = shaft.step_cell(SHAFT_LEN / 2, 0);
            let (dx, dz) = if shaft.along_z { (-1, 0) } else { (0, -1) };
            let beside = (step.0 + dx, step.1 + dz);
            if !(0..GRID).contains(&beside.0) || !(0..GRID).contains(&beside.1) {
                continue;
            }
            let inside = cell_center(&entrance, layout.depth, step);
            let outside = cell_center(&entrance, layout.depth, beside);
            let floor = passability_floor_for_depth(layout.depth);
            assert!(
                attack_line_blocked(&cache, inside.x, inside.z, outside.x, outside.z, floor),
                "seed {seed} depth {}: a blow crossed the shaft side wall at {step:?}",
                layout.depth
            );
            // The same reach along the run stays open, so the assert above is
            // the wall talking and not the shaft as a whole.
            let along = shaft.step_cell(SHAFT_LEN / 2 + 1, 0);
            let along_pos = cell_center(&entrance, layout.depth, along);
            assert!(
                !attack_line_blocked(&cache, inside.x, inside.z, along_pos.x, along_pos.z, floor),
                "seed {seed} depth {}: the shaft run itself must stay clear",
                layout.depth
            );
        }
    }
}

/// Every interior door must sit on a genuine corridor mouth (room cell on one
/// side, corridor cell on the other), be sealed while shut — both in the
/// per-floor rebuild and in the default `dungeon_passability` grids (doors
/// start shut) — and reopen cleanly. Guards the Rust port of the client's
/// original door scan and the default-shut wiring. Door toggles resolve by
/// `(depth, door_id)`, so no interior door may take the entrance's id.
#[test]
fn interior_doors_seal_corridor_mouths_until_opened() {
    use super::{EDGE_E, EDGE_N, EDGE_S, EDGE_W};
    let mut total = 0usize;
    // The door-mouth invariant is not seed-sensitive; a few seeds keep the
    // suite fast while still covering every wall orientation.
    for seed in 0..10u64 {
        let floors = generate_dungeon(seed);
        // Client registration + server boot grids — doors default shut.
        let rp = dungeon_passability(&test_entrance(), &floors);
        for layout in &floors {
            let doors = interior_doors(layout);
            total += doors.len();
            let base = floor_passability_cells(layout);
            let sealed = floor_passability_cells_full(
                layout,
                &[],
                &closed_door_segs(layout, None),
                &[],
                FloorLifts::default(),
            );
            let all_open: std::collections::HashSet<u32> =
                doors.iter().map(|d| d.door_id).collect();
            let reopened = floor_passability_cells_full(
                layout,
                &[],
                &closed_door_segs(layout, Some(&all_open)),
                &[],
                FloorLifts::default(),
            );
            assert_eq!(reopened, base, "seed {seed} depth {}", layout.depth);

            let at = |cells: &[u8], x: i32, z: i32| cells[(x + z * GRID) as usize];
            let room_at = |x: i32, z: i32| layout.rooms.iter().any(|r| r.contains(x, z));
            let corridor_at = |x: i32, z: i32| {
                layout.is_carved(x, z)
                    && !room_at(x, z)
                    && !layout.up_shaft.contains(x, z)
                    && !layout.down_shaft.is_some_and(|s| s.contains(x, z))
            };
            for d in &doors {
                assert_ne!(
                    d.door_id, ENTRANCE_DOOR_ID,
                    "seed {seed} depth {}",
                    layout.depth
                );
                let [ax, az, bx, bz] = d.seg();
                // Cell pairs straddling the wall line, and the edge bits a
                // shut door must set on each (mirrors `is_*_blocked`'s OR).
                let pairs: Vec<DoorCellPair> = if az == bz {
                    (ax..bx)
                        .map(|x| ((x, az), (x, az - 1), EDGE_N, EDGE_S))
                        .collect()
                } else {
                    (az..bz)
                        .map(|z| ((ax, z), (ax - 1, z), EDGE_W, EDGE_E))
                        .collect()
                };
                for (hi, lo, hi_bit, lo_bit) in pairs {
                    assert!(
                        (room_at(hi.0, hi.1) && corridor_at(lo.0, lo.1))
                            || (room_at(lo.0, lo.1) && corridor_at(hi.0, hi.1)),
                        "seed {seed} depth {} door {:x}: ({},{})↔({},{}) is not a room↔corridor mouth",
                        layout.depth, d.door_id, hi.0, hi.1, lo.0, lo.1
                    );
                    let crossing_blocked = |cells: &[u8]| {
                        at(cells, hi.0, hi.1) & hi_bit != 0 || at(cells, lo.0, lo.1) & lo_bit != 0
                    };
                    assert!(
                        !crossing_blocked(&base),
                        "seed {seed} depth {} door {:x}: mouth blocked in base grid",
                        layout.depth,
                        d.door_id
                    );
                    assert!(
                        crossing_blocked(&sealed),
                        "seed {seed} depth {} door {:x}: shut door not sealed",
                        layout.depth,
                        d.door_id
                    );
                }
            }

            let fl = passability_floor_for_depth(layout.depth);
            let grid = rp.floors.iter().find(|f| f.floor_level == fl).unwrap();
            assert_eq!(grid.cells, sealed, "seed {seed} depth {}", layout.depth);
        }
    }
    assert!(total > 0, "no interior doors across any test seed");
}

/// A corridor running alongside a room wall would tear the wall open along
/// its length.
#[test]
fn corridors_never_hug_a_room_wall() {
    let registry = entrances().iter().flat_map(|e| generate_dungeon_for(&e.id));
    let seeds = (0..100u64).flat_map(generate_dungeon);
    for layout in registry.chain(seeds) {
        for o in doors::wall_openings(&layout) {
            assert!(
                o.len <= gen::CORRIDOR_MOUTH_MAX,
                "depth {} wall {} opening at {} is {} cells wide",
                layout.depth,
                o.wall,
                o.lat0,
                o.len
            );
        }
    }
}

#[test]
fn passability_floor_mapping() {
    assert_eq!(passability_floor_for_depth(1), DUNGEON_FLOOR_INDEX_BASE);
    assert_eq!(
        passability_floor_for_depth(MAX_FLOORS),
        DUNGEON_FLOOR_INDEX_BASE + MAX_FLOORS - 1
    );
    assert_eq!(floor_world_y(10.0, 1), 6.0);
    assert_eq!(floor_world_y(10.0, 20), -70.0);
}

/// Wire `floor_level` and passability floor index agree above ground and
/// diverge below it — housing must never land on a dungeon index.
#[test]
fn wire_floor_level_maps_onto_passability_index() {
    use crate::dungeon::passability_floor_for_level;
    use crate::housing::MAX_FLOOR_LEVEL;

    for level in 0..=MAX_FLOOR_LEVEL {
        assert_eq!(passability_floor_for_level(level as i8), level);
    }
    assert_eq!(passability_floor_for_level(-1), DUNGEON_FLOOR_INDEX_BASE);
    assert_eq!(
        passability_floor_for_level(-(MAX_FLOORS as i8)),
        DUNGEON_FLOOR_INDEX_BASE + MAX_FLOORS - 1
    );
    assert!(passability_floor_for_level(-1) > MAX_FLOOR_LEVEL);
}

#[test]
fn monster_level_scaling() {
    assert_eq!(monster_level_for_depth(1, 1), 1);
    assert_eq!(monster_level_for_depth(2, 4), 2);
    assert_eq!(monster_level_for_depth(2, 6), 3);
    assert_eq!(monster_level_for_depth(4, 20), 12);
    assert_eq!(monster_level_for_depth(19, 20), 25); // cap
    assert_eq!(monster_level_for_depth(16, 15), 21);
    assert_eq!(monster_level_for_depth(20, 25), 25);
    assert_eq!(monster_level_for_depth(25, 20), 25);
    assert_eq!(monster_level_for_depth(25, 5), 25);
    for depth in 1..=MAX_DRAWN_FLOORS {
        assert!(!spawn_table_for("", depth).is_empty());
    }
}

#[test]
fn walkable_drop_keeps_a_carved_scatter_point() {
    // A scatter point that already lands on floor must be returned as-is
    // (only the Y is normalized to the floor surface).
    let entrance = test_entrance();
    let floors = generate_dungeon_for("old_crypt");
    let layout = &floors[0];
    let room = layout.rooms[0];
    let death = cell_center(&entrance, layout.depth, room.center());
    let preferred = Position {
        x: death.x + 0.3,
        y: death.y,
        z: death.z - 0.2,
    };
    let drop = layout.walkable_drop_position(&entrance, &death, &preferred);
    assert_eq!(drop.x, preferred.x);
    assert_eq!(drop.z, preferred.z);
    assert_eq!(drop.y, floor_world_y(entrance.y, layout.depth));
}

#[test]
fn walkable_drop_never_lands_in_a_wall() {
    // For every carved cell that borders a wall, a drop scattered into that
    // wall must be relocated back onto carved floor across many seeds.
    let entrance = test_entrance();
    let mut checked = 0u32;
    for seed in 0..30u64 {
        let floors = generate_dungeon(seed);
        for layout in &floors {
            for z in 0..GRID {
                for x in 0..GRID {
                    if !layout.is_carved(x, z) {
                        continue;
                    }
                    // Find an uncarved (wall) neighbor to scatter toward.
                    let wall = [(1, 0), (-1, 0), (0, 1), (0, -1)]
                        .into_iter()
                        .map(|(dx, dz)| (x + dx, z + dz))
                        .find(|&(nx, nz)| !layout.is_carved(nx, nz));
                    let Some((wx, wz)) = wall else { continue };

                    let death = cell_center(&entrance, layout.depth, (x, z));
                    // Push the preferred point a full cell into the wall.
                    let preferred = cell_center(&entrance, layout.depth, (wx, wz));
                    let drop = layout.walkable_drop_position(&entrance, &death, &preferred);

                    let (dcx, dcz) = world_to_cell(&entrance, drop.x, drop.z);
                    assert!(
                        layout.is_carved(dcx, dcz) && !layout.in_shaft(dcx, dcz),
                        "seed {seed} depth {} cell ({x},{z}) -> wall ({wx},{wz}) \
                         dropped into invalid cell ({dcx},{dcz})",
                        layout.depth,
                    );
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 0, "test never exercised a wall-bordering cell");
}

#[test]
fn walkable_drop_never_lands_on_a_stair_shaft() {
    let entrance = test_entrance();
    let dungeon_sets = [
        generate_dungeon_for("old_crypt"),
        gen::generate_dungeon_with(7, 7, None, BOSS_MONSTER_TYPE, None, "", LayoutStyle::Mine),
        gen::generate_dungeon_with(
            11,
            11,
            None,
            BOSS_MONSTER_TYPE,
            None,
            "",
            LayoutStyle::Temple,
        ),
    ];

    let mut side_wall_checks = 0u32;
    let mut mouth_checks = 0u32;
    let mut mid_shaft_checks = 0u32;

    for floors in &dungeon_sets {
        for layout in floors {
            let cells = floor_passability_cells_full(
                layout,
                &[],
                &closed_door_segs(layout, None),
                &[],
                FloorLifts::default(),
            );
            let shafts: Vec<(StairShaft, i32)> = std::iter::once((layout.up_shaft, SHAFT_LEN - 1))
                .chain(layout.down_shaft.map(|d| (d, 0)))
                .collect();

            for &(shaft, own_i) in &shafts {
                // Mid-shaft origin must snap to flat floor outside the shaft.
                let mid = shaft.step_cell(SHAFT_LEN / 2, 0);
                let origin = cell_center(&entrance, layout.depth, mid);
                let preferred = cell_center(
                    &entrance,
                    layout.depth,
                    shaft.step_cell(SHAFT_LEN / 2 + 1, 0),
                );
                let drop = layout.walkable_drop_position_with_cells(
                    &entrance,
                    &origin,
                    &preferred,
                    Some(&cells),
                );
                let (dx, dz) = world_to_cell(&entrance, drop.x, drop.z);
                assert!(
                    layout.is_carved(dx, dz) && !layout.in_shaft(dx, dz),
                    "mid-shaft drop at depth {} landed on ({dx},{dz})",
                    layout.depth
                );
                mid_shaft_checks += 1;

                // Scattering across a shaft side wall or into the shaft mouth must stay off-shaft.
                for i in 0..SHAFT_LEN {
                    for w in 0..SHAFT_W {
                        let (sx, sz) = shaft.step_cell(i, w);
                        let into_shaft = cell_center(&entrance, layout.depth, (sx, sz));
                        for (ox_d, oz_d) in DIRS {
                            let (ax, az) = (sx + ox_d, sz + oz_d);
                            if !layout.is_carved(ax, az) || layout.in_shaft(ax, az) {
                                continue;
                            }
                            let from = cell_center(&entrance, layout.depth, (ax, az));
                            let drop = layout.walkable_drop_position_with_cells(
                                &entrance,
                                &from,
                                &into_shaft,
                                Some(&cells),
                            );
                            let (rx, rz) = world_to_cell(&entrance, drop.x, drop.z);
                            assert!(
                                layout.is_carved(rx, rz) && !layout.in_shaft(rx, rz),
                                "depth {} ({ax},{az}) -> shaft ({sx},{sz}) landed in ({rx},{rz})",
                                layout.depth
                            );
                            if i == own_i {
                                mouth_checks += 1;
                            } else {
                                side_wall_checks += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(side_wall_checks > 0 && mouth_checks > 0 && mid_shaft_checks > 0);
}

#[test]
fn walkable_drop_does_not_cross_thin_wall_or_closed_door() {
    let entrance = test_entrance();

    // Temple thin room wall (0-cell wall with no doorway).
    let temple = gen::generate_dungeon_with(
        11,
        11,
        None,
        BOSS_MONSTER_TYPE,
        None,
        "",
        LayoutStyle::Temple,
    );
    let mut thin_wall_checked = 0u32;
    for layout in &temple {
        let cells = floor_passability_cells(layout);
        for z in 1..GRID - 1 {
            for x in 1..GRID - 1 {
                let Some(ra) = layout.rooms.iter().position(|r| r.contains(x, z)) else {
                    continue;
                };
                if layout.in_shaft(x, z) || (cells[(x + z * GRID) as usize] & EDGE_ALL) == EDGE_ALL
                {
                    continue;
                }
                for (dx, dz) in [(1, 0), (0, 1)] {
                    let (nx, nz) = (x + dx, z + dz);
                    let Some(rb) = layout.rooms.iter().position(|r| r.contains(nx, nz)) else {
                        continue;
                    };
                    if ra == rb || layout.in_shaft(nx, nz) {
                        continue;
                    }
                    let bit = if dx == 1 { EDGE_E } else { EDGE_S };
                    if (cells[(x + z * GRID) as usize] & bit) == 0 {
                        continue;
                    }
                    let from = cell_center(&entrance, layout.depth, (x, z));
                    let across = cell_center(&entrance, layout.depth, (nx, nz));
                    let drop = layout.walkable_drop_position(&entrance, &from, &across);
                    let (rx, rz) = world_to_cell(&entrance, drop.x, drop.z);
                    assert_eq!(
                        layout.rooms.iter().position(|r| r.contains(rx, rz)),
                        Some(ra),
                        "drop crossed thin room wall from ({x},{z}) to ({rx},{rz})"
                    );
                    thin_wall_checked += 1;
                }
            }
        }
    }
    assert!(thin_wall_checked > 0, "expected temple thin room walls");

    // Closed interior door blocks scatter; opening it allows scatter through.
    let crypt = generate_dungeon_for("old_crypt");
    let mut door_checked = 0u32;
    for layout in &crypt {
        let closed_segs = closed_door_segs(layout, None);
        if closed_segs.is_empty() {
            continue;
        }
        let closed_cells =
            floor_passability_cells_full(layout, &[], &closed_segs, &[], FloorLifts::default());
        let open_cells = floor_passability_cells(layout);
        for q in closed_segs.as_chunks::<4>().0 {
            let (ax, az, _, bz) = (q[0], q[1], q[2], q[3]);
            let (c1, c2) = if az == bz {
                ((ax, az), (ax, az - 1))
            } else {
                ((ax - 1, az), (ax, az))
            };
            if layout.in_shaft(c1.0, c1.1)
                || layout.in_shaft(c2.0, c2.1)
                || (closed_cells[(c1.0 + c1.1 * GRID) as usize] & EDGE_ALL) == EDGE_ALL
                || (closed_cells[(c2.0 + c2.1 * GRID) as usize] & EDGE_ALL) == EDGE_ALL
            {
                continue;
            }
            let from = cell_center(&entrance, layout.depth, c1);
            let across = cell_center(&entrance, layout.depth, c2);
            let closed_drop = layout.walkable_drop_position_with_cells(
                &entrance,
                &from,
                &across,
                Some(&closed_cells),
            );
            assert_ne!(
                world_to_cell(&entrance, closed_drop.x, closed_drop.z),
                c2,
                "drop crossed closed door from {c1:?} to {c2:?}"
            );
            let open_drop = layout.walkable_drop_position_with_cells(
                &entrance,
                &from,
                &across,
                Some(&open_cells),
            );
            assert_eq!(
                world_to_cell(&entrance, open_drop.x, open_drop.z),
                c2,
                "drop should cross open doorway from {c1:?} to {c2:?}"
            );
            door_checked += 1;
        }
    }
    assert!(door_checked > 0, "expected interior doors in old_crypt");
}

#[test]
fn surface_drop_avoids_entrance_shaft() {
    let entrance = test_entrance();
    let floors = generate_dungeon_for("old_crypt");
    let first = &floors[0];
    let shaft = first.up_shaft;

    let outside = cell_center(&entrance, 0, shaft.step_cell(-1, 0));
    let on_stairs = cell_center(&entrance, 0, shaft.step_cell(3, 0));
    let clamped = shaft.surface_drop_position(&entrance, &outside, &on_stairs);
    assert_eq!(clamped, outside);

    let from_stairs = cell_center(&entrance, 0, shaft.step_cell(1, 0));
    let pushed = shaft.surface_drop_position(&entrance, &from_stairs, &on_stairs);
    let (px, pz) = world_to_cell(&entrance, pushed.x, pushed.z);
    assert!(
        !shaft.contains(px, pz),
        "surface drop stayed in shaft ({px},{pz})"
    );
}

/// Decorative props honour every placement rule across many seeds: on carved
/// room floor, never in a shaft / on the chest / on a spawn, always against a
/// wall, never standing in a corridor mouth or a stair landing, one per cell,
/// and with sane stack/rotation values.
#[test]
fn props_are_well_placed() {
    let solid_at = |layout: &FloorLayout, x: i32, z: i32| {
        layout
            .props
            .iter()
            .any(|p| (p.x, p.z) == (x, z) && p.kind.is_solid())
    };
    let in_room = |layout: &FloorLayout, x: i32, z: i32| {
        layout
            .rooms
            .iter()
            .any(|r| x >= r.x && x < r.x + r.w && z >= r.z && z < r.z + r.d)
    };
    let in_shaft = |layout: &FloorLayout, x: i32, z: i32| {
        layout.up_shaft.contains(x, z)
            || layout.down_shaft.as_ref().is_some_and(|s| s.contains(x, z))
    };

    let mut total = 0u32;
    for seed in 0..200u64 {
        let floors = generate_dungeon(seed);
        for layout in &floors {
            // Landing cells whose approach must stay clear.
            let mut landings: Vec<(i32, i32)> = Vec::new();
            for w in 0..SHAFT_W {
                landings.push(layout.up_shaft.step_cell(SHAFT_LEN - 1, w));
            }
            if let Some(ref d) = layout.down_shaft {
                for w in 0..SHAFT_W {
                    landings.push(d.step_cell(0, w));
                }
            }

            for (i, p) in layout.props.iter().enumerate() {
                total += 1;
                assert!(
                    layout.is_carved(p.x, p.z),
                    "seed {seed}: prop off-grid at ({},{})",
                    p.x,
                    p.z
                );
                assert!(!in_shaft(layout, p.x, p.z), "seed {seed}: prop in shaft");
                assert!(
                    in_room(layout, p.x, p.z),
                    "seed {seed}: prop outside any room"
                );
                assert_ne!(layout.chest, Some((p.x, p.z)), "seed {seed}: prop on chest");
                assert!(
                    !layout.spawns.iter().any(|s| s.x == p.x && s.z == p.z),
                    "seed {seed}: prop on a monster spawn"
                );

                // Against ≥1 wall, and not blocking a corridor mouth or landing.
                let walls = [(1, 0), (-1, 0), (0, 1), (0, -1)]
                    .iter()
                    .filter(|&&(dx, dz)| !layout.is_carved(p.x + dx, p.z + dz))
                    .count();
                assert!(
                    walls >= 1,
                    "seed {seed}: prop ({},{}) floating mid-room",
                    p.x,
                    p.z
                );
                for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let (nx, nz) = (p.x + dx, p.z + dz);
                    let corridor = layout.is_carved(nx, nz)
                        && !in_room(layout, nx, nz)
                        && !in_shaft(layout, nx, nz);
                    assert!(!corridor, "seed {seed}: prop blocks a corridor mouth");
                    assert!(
                        !landings.contains(&(nx, nz)),
                        "seed {seed}: prop blocks a stair landing"
                    );
                }

                assert!(
                    p.stack == 1 || p.stack == 2,
                    "seed {seed}: bad stack {}",
                    p.stack
                );
                if matches!(p.kind, PropKind::Chest) {
                    assert_eq!(p.stack, 1, "seed {seed}: chest must not stack");
                    let back = gen::chest_back_delta(layout, p.x, p.z);
                    assert_eq!(
                        p.rotation,
                        gen::wall_yaw(back),
                        "seed {seed}: chest rotation is not its back-wall yaw"
                    );
                    // Loot spilled from the opening must not roll down stairs.
                    assert!(
                        !gen::cell_in_any_shaft(layout, p.x - back.0, p.z - back.1),
                        "seed {seed}: chest ({},{}) opens into a shaft",
                        p.x,
                        p.z
                    );
                    for (fx, fz) in gen::chest_clearance_cells(p.x, p.z, back) {
                        assert!(
                            !solid_at(layout, fx, fz),
                            "seed {seed}: solid prop in chest ({},{}) clearance ({fx},{fz})",
                            p.x,
                            p.z
                        );
                    }
                }
                assert!(p.rotation < 360, "seed {seed}: rotation out of range");

                // One prop per cell.
                for q in &layout.props[i + 1..] {
                    assert!(
                        !(q.x == p.x && q.z == p.z),
                        "seed {seed}: two props share cell ({},{})",
                        p.x,
                        p.z
                    );
                }
            }

            if let Some((cx, cz)) = layout.chest {
                for (fx, fz) in gen::chest_clearance_cells(cx, cz, (0, -1)) {
                    assert!(
                        !solid_at(layout, fx, fz),
                        "seed {seed}: solid prop in treasure chest clearance ({fx},{fz})"
                    );
                }
            }
        }
    }
    assert!(total > 0, "no props were ever placed");
}

#[test]
fn old_crypt_chest_near_reported_position_has_no_box_in_front() {
    let entrance = entrance("old_crypt").unwrap().position();
    let (x, z) = world_to_cell(&entrance, -1425.9, 4685.9);
    let floors = generate_dungeon_for("old_crypt");
    let layout = &floors[0];
    let chest = layout
        .props
        .iter()
        .find(|p| p.kind == PropKind::Chest && (p.x, p.z) == (x + 1, z - 1))
        .expect("reported chest remains on the north wall");
    assert!(!layout
        .props
        .iter()
        .any(|p| { p.kind.is_solid() && (p.x - chest.x).abs() <= 1 && p.z == chest.z + 1 }));
}

/// With props sealed into the passability grid, every room center stays
/// reachable from the arrival (up-shaft exit) landing via the real A*. Props
/// are rolled *after* the generation-time connectivity gate, so this is the
/// check that solidifying them never walls a room off. (Chest and down-shaft
/// entry reachability is covered by `full_descent_path_through_passability`,
/// which likewise pathes through the props-sealed grid.)
#[test]
fn props_keep_rooms_reachable() {
    let entrance = test_entrance();
    let mut total_props = 0u32;
    for seed in 0..60u64 {
        let floors = generate_dungeon(seed);
        let rp = passability_with_doors_open(&entrance, &floors);
        let mut cache = PassabilityCache::new();
        cache.insert(dungeon_cache_key("t"), rp);
        for f in &floors {
            total_props += f.props.len() as u32;
            let floor = passability_floor_for_depth(f.depth);
            let from = cell_center(&entrance, f.depth, f.up_shaft.exit_cell());
            for room in &f.rooms {
                let goal = cell_center(&entrance, f.depth, f.stand_cell(room.center()));
                let res = find_and_smooth_path(
                    from.x,
                    from.z,
                    floor,
                    goal.x,
                    goal.z,
                    floor,
                    &cache,
                    DUNGEON_PATH_MAX_NODES,
                );
                assert!(
                    res.found,
                    "seed {seed} depth {}: room center {:?} unreachable with props sealed",
                    f.depth,
                    room.center()
                );
            }
        }
    }
    assert!(total_props > 0, "test never exercised a sealed prop");
}

/// The chest cell is sealed on every edge, like a clutter prop.
#[test]
fn chest_cell_is_sealed() {
    for seed in 0..40u64 {
        let floors = generate_dungeon(seed);
        let last = floors.last().unwrap();
        let (cx, cz) = last.chest.expect("final floor has a chest");
        let cells = floor_passability_cells(last);
        assert_eq!(
            cells[(cx + cz * GRID) as usize] & EDGE_ALL,
            EDGE_ALL,
            "seed {seed}: chest cell not sealed"
        );
    }
}

#[test]
fn seed_is_stable_fnv() {
    // FNV-1a 64 reference values; the seed must never change across
    // refactors (it is baked into every deployed entrance).
    assert_eq!(dungeon_seed(""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(dungeon_seed("a"), 0xaf63_dc4c_8601_ec8c);
}

#[test]
fn stair_landings_allow_side_and_diagonal_entry_in_every_direction() {
    use crate::pathfinding::is_movement_blocked_for_mover;

    let entrance = test_entrance();
    let mut floors = generate_dungeon(0);
    floors.truncate(2);
    for layout in &mut floors {
        layout.carved.fill(true);
        layout.props.clear();
        layout.chest = None;
    }
    for along_z in [false, true] {
        for reversed in [false, true] {
            let shaft = StairShaft {
                x: 20,
                z: 20,
                along_z,
                reversed,
                lift: false,
                crystal: false,
            };
            floors[0].up_shaft = StairShaft {
                x: 10,
                z: 10,
                ..shaft
            };
            floors[0].down_shaft = Some(shaft);
            floors[1].up_shaft = shaft;
            floors[1].down_shaft = None;
            let mut cache = PassabilityCache::new();
            cache.insert(
                dungeon_cache_key("t"),
                passability_with_doors_open(&entrance, &floors),
            );

            for (depth, own_step) in [(1, 0), (2, SHAFT_LEN - 1)] {
                let floor = passability_floor_for_depth(depth);
                for i in 0..SHAFT_LEN {
                    for (w, outside_w) in [(0, -1), (SHAFT_W - 1, SHAFT_W)] {
                        let inside = cell_center(&entrance, depth, shaft.step_cell(i, w));
                        let outside = cell_center(&entrance, depth, shaft.step_cell(i, outside_w));
                        let blocked = |from: &Position, to: &Position| {
                            is_movement_blocked_for_mover(
                                &cache,
                                from.x,
                                from.z,
                                to.x,
                                to.z,
                                floor,
                                Some(inside.y),
                            )
                        };
                        assert_eq!(
                            blocked(&outside, &inside),
                            i != own_step,
                            "shaft {shaft:?} depth {depth} step {i} side {w} entry"
                        );
                        if i != own_step {
                            continue;
                        }
                        assert!(!blocked(&inside, &outside), "landing side exit");
                        let mut diagonal = outside;
                        let offset = if (own_step == 0) == reversed {
                            0.4
                        } else {
                            -0.4
                        };
                        if along_z {
                            diagonal.z += offset;
                        } else {
                            diagonal.x += offset;
                        }
                        assert!(!blocked(&diagonal, &inside), "landing diagonal entry");
                        assert!(!blocked(&inside, &diagonal), "landing diagonal exit");
                    }
                }
            }
        }
    }
}

/// Surface landings open sideways; the ramp stays sealed.
#[test]
fn surface_entrance_is_walkable_but_not_leaky() {
    use crate::pathfinding::{get_floor_at_position, is_movement_blocked_for_mover};

    let entrance = test_entrance();
    for seed in 0..60u64 {
        let floors = generate_dungeon(seed);
        let mut cache = PassabilityCache::new();
        cache.insert(
            dungeon_cache_key("t"),
            dungeon_passability(&entrance, &floors),
        );
        let shaft = &floors[0].up_shaft;
        let f1 = passability_floor_for_depth(1);
        let at = |cell: (i32, i32)| {
            let c = cell_center(&entrance, 0, cell);
            (c.x, c.z)
        };
        let clear = |from: (f32, f32), to: (f32, f32), floor| {
            !is_movement_blocked_for_mover(
                &cache,
                from.0,
                from.1,
                to.0,
                to.1,
                floor,
                Some(entrance.y),
            )
        };

        // In through the mouth, keyed to the surface and to floor 1 (the server
        // derives the floor from Y, which lags a step behind).
        let outside = at(shaft.step_cell(-1, 0));
        let mouth = at(shaft.entry_cell());
        for floor in [0, f1] {
            assert!(
                clear(outside, mouth, floor),
                "seed {seed}: entrance mouth sealed on floor {floor}"
            );
        }

        // Only the two flat landings allow side exits.
        for i in 0..SHAFT_LEN {
            for (w, out) in [(0, -1), (SHAFT_W - 1, SHAFT_W)] {
                let leaks = clear(at(shaft.step_cell(i, w)), at(shaft.step_cell(i, out)), f1);
                assert_eq!(
                    leaks,
                    i == 0 || i == SHAFT_LEN - 1,
                    "seed {seed}: run {i} lateral leak={leaks}"
                );
                if i == 0 {
                    assert!(
                        clear(at(shaft.step_cell(i, out)), at(shaft.step_cell(i, w)), 0),
                        "seed {seed}: surface landing side entry blocked"
                    );
                }
            }
        }

        // On the surface over an interior shaft: keyed to floor 0, and the
        // walls a storey below must not block.
        if let Some(down) = floors[0].down_shaft {
            for i in 0..SHAFT_LEN {
                let on = at(down.step_cell(i, 0));
                let off = at(down.step_cell(i, -1));
                assert_eq!(
                    get_floor_at_position(&cache, on.0, on.1, entrance.y),
                    0,
                    "seed {seed}: surface over the down-shaft keys underground"
                );
                assert!(
                    clear(on, off, 0),
                    "seed {seed}: run {i} walled on the surface"
                );
            }
        }
    }
}

#[test]
fn ogre_entrance_path_keeps_landing_before_mid_stair_goal() {
    use crate::pathfinding::{find_path, is_movement_blocked, PathWaypoint};

    let def = entrance("ogre_stronghold").unwrap();
    let floors = generate_dungeon_for(&def.id);
    let cache = PassabilityCache::from([(
        dungeon_cache_key(&def.id),
        dungeon_passability(&def.position(), &floors),
    )]);
    let landing = cell_center(&def.position(), 0, floors[0].up_shaft.entry_cell());
    for (sx, sz) in [(-1787.8306, 5072.3657), (-1787.5, 5072.5)] {
        for step in 1..SHAFT_LEN - 1 {
            let goal = cell_center(&def.position(), 0, floors[0].up_shaft.step_cell(step, 0));
            for search in [find_path, find_and_smooth_path] {
                let result = search(sx, sz, 0, goal.x, goal.z, 0, &cache, DUNGEON_PATH_MAX_NODES);
                assert!(result.found);
                assert!(
                    result.waypoints.contains(&PathWaypoint {
                        x: landing.x,
                        z: landing.z,
                        floor: 0,
                    }),
                    "missing entrance landing: {:?}",
                    result.waypoints
                );
                assert_eq!(
                    result.waypoints.last(),
                    Some(&PathWaypoint {
                        x: goal.x,
                        z: goal.z,
                        floor: 0,
                    })
                );
                let (mut x, mut z) = (sx, sz);
                for wp in result.waypoints {
                    for sample in 1..=20 {
                        let t = sample as f32 / 20.0;
                        let (nx, nz) = (x + (wp.x - x) * t, z + (wp.z - z) * t);
                        assert!(
                            !is_movement_blocked(&cache, x, z, nx, nz, 0, None),
                            "blocked step ({x},{z}) -> ({nx},{nz})"
                        );
                    }
                    (x, z) = (wp.x, wp.z);
                }
            }
        }
    }
}

/// Mid-shaft, the A* endpoint floor must be the shaft's *shallower* connected
/// floor even though the mover is nearer the deeper one: the stairwell model
/// keys intermediate steps there, and a search under the other key can only
/// reach them through the far landing — it walks the whole flight backwards
/// first. Landings and ordinary floor cells keep their own floor.
///
/// One rule, one implementation: the browser, the agent-client and the server
/// all resolve their start (and stair-click) floor through this.
#[test]
fn start_floor_mid_shaft_is_the_shallower_connected_floor() {
    use crate::pathfinding::start_floor_at;

    let entrance = test_entrance();
    let floors = generate_dungeon_for("old_crypt");
    let rp = passability_with_doors_open(&entrance, &floors);
    let mut cache = PassabilityCache::new();
    cache.insert(dungeon_cache_key("t"), rp);

    let shaft = floors[0].up_shaft;
    let depth_1 = passability_floor_for_depth(1);

    // The last step before the bottom landing: its Y is all but floor 1's, yet
    // A* only reaches it under the surface key.
    let step = cell_center(&entrance, 1, shaft.step_cell(SHAFT_LEN - 2, 0));
    let near_bottom = floor_world_y(entrance.y, 1) + 0.1;
    assert_eq!(start_floor_at(&cache, step.x, step.z, near_bottom), 0);

    let landing = cell_center(&entrance, 1, shaft.exit_cell());
    assert_eq!(
        start_floor_at(&cache, landing.x, landing.z, landing.y),
        depth_1
    );

    // Off the shaft, the ordinary closest-y-base lookup stands.
    let (rx, rz) = (0..GRID)
        .flat_map(|z| (0..GRID).map(move |x| (x, z)))
        .find(|&(x, z)| floors[0].is_carved(x, z) && !shaft.contains(x, z))
        .expect("a carved cell off the entrance shaft");
    let room = cell_center(&entrance, 1, (rx, rz));
    assert_eq!(start_floor_at(&cache, room.x, room.z, room.y), depth_1);
}

/// Floors are generated independently, so a deep floor's shaft can sit under a
/// shallow floor's room in XZ. A mover standing on that room floor is storeys
/// away from the shaft and must keep the floor it stands on — keying it into
/// the foreign shaft made its movement collide against the wrong depth's grid
/// (invisible walls along the shaft's side seals, walks through real walls).
#[test]
fn start_floor_ignores_other_depths_shafts_below() {
    use crate::pathfinding::start_floor_at;

    let entrance = test_entrance();
    let mut saw_overlap = false;
    for seed in 0..20u64 {
        let floors = generate_dungeon(seed);
        let mut cache = PassabilityCache::new();
        cache.insert(
            dungeon_cache_key("t"),
            dungeon_passability(&entrance, &floors),
        );

        for f in &floors {
            let shafts = floors
                .iter()
                .filter_map(|o| o.down_shaft.map(|s| (o.depth, s)))
                // Adjacent depths legitimately stand at the shaft's Y span ends.
                .filter(|&(d, _)| d.abs_diff(f.depth) > 1);
            for (shaft_depth, shaft) in shafts {
                for (x, z) in shaft_footprint(&shaft) {
                    if !f.is_carved(x, z)
                        || f.up_shaft.contains(x, z)
                        || f.down_shaft.is_some_and(|s| s.contains(x, z))
                    {
                        continue;
                    }
                    saw_overlap = true;
                    let p = cell_center(&entrance, f.depth, (x, z));
                    assert_eq!(
                        start_floor_at(&cache, p.x, p.z, p.y),
                        passability_floor_for_depth(f.depth),
                        "seed {seed}: depth {} cell ({x},{z}) captured by depth {}'s shaft",
                        f.depth,
                        shaft_depth,
                    );
                }
            }
        }
    }
    assert!(saw_overlap, "no cross-depth shaft overlap in any test seed");
}

/// A monster idling on its own spawn cell in a cart's path is struck, not
/// treated as the empty spawn the cart otherwise stops at.
#[test]
fn a_rail_cart_strikes_a_monster_on_its_spawn() {
    let floors = generate_dungeon_for("blackvein_mine");
    let (f, id, cart, spawn) = floors
        .iter()
        .find_map(|f| {
            f.props.iter().enumerate().find_map(|(i, c)| {
                let run = cart_rail_run(f, c).filter(|_| c.kind == PropKind::MineRailCart)?;
                let along = if c.along_x() { c.x } else { c.z };
                (along + 2..run.end).find_map(|a| {
                    let cell = run.cell(a);
                    f.spawns
                        .iter()
                        .any(|s| (s.x, s.z) == cell)
                        .then_some((f, i as u32, c, cell))
                })
            })
        })
        .expect("a spawn ahead of some cart");
    let pushed =
        cart_push_target(f, id, 0, -1, &[], &[], |c| c == spawn).expect("the push does something");
    assert_eq!(pushed.struck, Some(spawn), "{cart:?}");
}

#[test]
fn rail_cart_rolls_around_corners_and_back() {
    let floors = generate_dungeon_for("blackvein_mine");
    let mut crossed_any = false;
    for f in &floors {
        let tracks = rail_tracks(f);
        for (i, c) in f.props.iter().enumerate() {
            if c.kind != PropKind::MineRailCart {
                continue;
            }
            let Some(pos) = cart_track_ref(&tracks, c) else {
                continue;
            };
            if pos.track.legs.len() < 2 {
                continue;
            }
            let prop_id = i as u32;
            let home_leg = pos.track.stops[pos.home_idx].leg_idx;
            // Try pushing in both directions until the cart crosses into another leg.
            for first_pusher_side in [-1, 1] {
                let mut offset = 0;
                let mut moved_other_leg = false;
                for _ in 0..8 {
                    let cur = current_spec(f, c, prop_id, &[(prop_id, offset)]);
                    let cur_idx = pos.stop_index(offset).unwrap();
                    let cur_leg = pos.track.stops[cur_idx].leg_idx;
                    if cur_leg != home_leg {
                        assert_ne!(cur.along_x(), c.along_x(), "orientation turns at corner");
                        // Passability seals the cart's new cells and frees its original cells.
                        let cells = floor_passability_cells_full(
                            f,
                            &[],
                            &[],
                            &[(prop_id, offset)],
                            FloorLifts::default(),
                        );
                        for (x, z) in cur.cells() {
                            assert_eq!(cells[(x + z * GRID) as usize] & EDGE_ALL, EDGE_ALL);
                        }
                        for (x, z) in c.cells() {
                            assert_ne!(cells[(x + z * GRID) as usize] & EDGE_ALL, EDGE_ALL);
                        }
                        // Push back toward home_leg from the far end of the cart.
                        let dir_back = if cur_idx > pos.home_idx { -1 } else { 1 };
                        let back_world_dir = dir_back * pos.track.legs[cur_leg].forward_dir;
                        let back_push = cart_push_target(
                            f,
                            prop_id,
                            offset,
                            -back_world_dir,
                            &[],
                            &[(prop_id, offset)],
                            |_| false,
                        )
                        .expect("cart rolls back toward its corner");
                        assert_ne!(back_push.to, offset);
                        moved_other_leg = true;
                        break;
                    }
                    let Some(push) = cart_push_target(
                        f,
                        prop_id,
                        offset,
                        first_pusher_side,
                        &[],
                        &[(prop_id, offset)],
                        |_| false,
                    ) else {
                        break;
                    };
                    if push.to == offset {
                        break;
                    }
                    offset = push.to;
                }
                if moved_other_leg {
                    crossed_any = true;
                    break;
                }
            }
        }
    }
    assert!(
        crossed_any,
        "at least one Blackvein Mine cart rolls around a corner"
    );
}

#[test]
fn variants_redraw_the_floors_behind_the_same_entrance() {
    let mut usable = 0;
    for def in entrances() {
        let fixed = generate_dungeon_for(&def.id);
        assert_eq!(
            layout_hash(&fixed),
            layout_hash(&generate_dungeon_variant(&def.id, 0)),
            "{}: variant 0 is the fixed layout",
            def.id
        );
        assert!(
            layout_is_traversable(&def.position(), &fixed),
            "{}: fixed layout",
            def.id
        );
        for variant in 1..=12u32 {
            let floors = generate_dungeon_variant(&def.id, variant);
            assert_eq!(
                format!("{:?}", floors[0].up_shaft),
                format!("{:?}", fixed[0].up_shaft),
                "{} variant {variant}: entrance shaft moved",
                def.id
            );
            assert_ne!(
                layout_hash(&floors),
                layout_hash(&fixed),
                "{} variant {variant}",
                def.id
            );
            assert_eq!(
                layout_hash(&floors),
                layout_hash(&generate_dungeon_variant(&def.id, variant)),
                "{} variant {variant}: not deterministic",
                def.id
            );
            if floors.len() == fixed.len() && layout_is_traversable(&def.position(), &floors) {
                usable += 1;
            }
        }
    }
    assert!(
        usable >= entrances().len() * 10,
        "only {usable} usable variants"
    );
}

const GARDEN_FLOORS: u8 = 30;

fn temple(seed: u64) -> Vec<FloorLayout> {
    super::gen::generate_dungeon_with(
        seed,
        seed,
        Some(GARDEN_FLOORS),
        "medusa",
        None,
        "garden",
        super::LayoutStyle::Temple,
    )
}

/// A temple floor is three to six wide chambers. Chambers of a suite stand
/// edge to edge with one wall between, open only at the two-cell doorway from
/// each to the next; some floors hold two or three suites, with one long
/// passage from each to the next.
#[test]
fn temple_floors_are_suites_of_chambers_joined_by_doorways() {
    let mut floors = [0; 3];
    for seed in 0..100u64 {
        for layout in temple(seed) {
            let at = format!("seed {seed} depth {}", layout.depth);
            let rooms = &layout.rooms;
            assert!((3..=6).contains(&rooms.len()), "{at}");
            assert!(rooms.iter().all(|r| r.w >= 15 && r.d >= 15), "{at}");
            let cells = (0..GRID).flat_map(|x| (0..GRID).map(move |z| (x, z)));
            let passage = cells
                .clone()
                .filter(|&(x, z)| super::gen::cell_is_corridor(&layout, x, z))
                .count();
            let suites = rooms.len() - layout.doorways.len();
            assert!((1..=3).contains(&suites), "{at}");
            floors[suites - 1] += 1;
            // Passages may run together, so the floor shows one's worth at least.
            let least = if suites > 1 { 2 * 10 } else { 0 };
            assert!(passage >= least, "{at}: {passage} cells of passage");
            if suites == 1 {
                assert_eq!(passage, 0, "{at}");
            }
            let room_of = |x, z| rooms.iter().position(|r| r.contains(x, z));
            let grid = floor_passability_cells(&layout);
            let open = |x: i32, z: i32, bit| grid[(x + z * GRID) as usize] & bit == 0;
            let between = |a: Option<usize>, b: Option<usize>| a.is_some() && b.is_some() && a != b;
            let ways = cells
                .filter(|&(x, z)| {
                    (between(room_of(x, z), room_of(x + 1, z)) && open(x, z, EDGE_E))
                        || (between(room_of(x, z), room_of(x, z + 1)) && open(x, z, EDGE_S))
                })
                .count();
            assert_eq!(ways, layout.doorways.len() * 2, "{at}");
            // Two passages out of one chamber may share a mouth.
            let mouths = super::doors::wall_openings(&layout).len() - layout.doorways.len();
            assert!(
                (2 * (suites - 1)).saturating_sub(1) <= mouths && mouths <= 2 * (suites - 1),
                "{at}: {mouths} passage mouths"
            );
        }
    }
    // Roughly half the floors are one suite, a quarter each two and three.
    assert!(
        floors[0] >= 1000 && floors[1] >= 400 && floors[2] >= 400,
        "floors by suites: {floors:?}"
    );
}

/// The Garden's last floor always fits its hall: twelve 2×2 pillars of rock
/// ring an open middle where the chest and the boss stand.
#[test]
fn the_hall_stands_twelve_pillars_around_the_boss_over_many_seeds() {
    for seed in 0..300u64 {
        let floors = temple(seed);
        assert_eq!(floors.len(), GARDEN_FLOORS as usize, "seed {seed}");
        let last = floors.last().unwrap();
        let hall = last.rooms.last().unwrap();
        let size = super::gen::HALL_SIZE;
        assert_eq!((hall.w, hall.d), (size, size), "seed {seed}");
        let rock = (hall.x..hall.x + hall.w)
            .flat_map(|x| (hall.z..hall.z + hall.d).map(move |z| (x, z)))
            .filter(|&(x, z)| !last.is_carved(x, z))
            .count();
        assert_eq!(rock, 12 * 4, "seed {seed}");
        let (cx, cz) = last.chest.unwrap();
        let boss = last.spawns.iter().find(|s| s.is_boss).unwrap();
        assert!(last.spawns.iter().all(|s| s.is_boss), "seed {seed}");
        for (x, z) in [(cx, cz), (boss.x, boss.z)] {
            for (px, pz) in super::gen::hall_pillars(hall) {
                assert!(
                    (x - px).max(px + 1 - x) >= 3 || (z - pz).max(pz + 1 - z) >= 3,
                    "seed {seed}: a pillar crowds ({x}, {z})"
                );
            }
        }
        // Rock two cells from the walls leaves a way round every pillar.
        for (px, pz) in super::gen::hall_pillars(hall) {
            assert!(
                px - hall.x >= 2 && hall.x + hall.w - (px + 2) >= 2,
                "seed {seed}"
            );
            assert!(
                pz - hall.z >= 2 && hall.z + hall.d - (pz + 2) >= 2,
                "seed {seed}"
            );
        }
        let props = &last.props;
        assert!(
            props.iter().all(|p| last.is_carved(p.x, p.z)),
            "seed {seed}: a prop sits in a pillar"
        );
    }
}

#[test]
fn every_garden_floor_has_room_for_its_statues() {
    for seed in 0..40u64 {
        let floors = super::gen::generate_dungeon_with(
            seed,
            seed,
            Some(GARDEN_FLOORS),
            "medusa",
            None,
            "garden",
            super::LayoutStyle::Temple,
        );
        for layout in &floors {
            let cells = statue_cells(layout);
            let want = if usize::from(layout.depth) == floors.len() {
                12
            } else {
                4
            };
            assert_eq!(cells.len(), want, "seed {seed} depth {}", layout.depth);
            assert_eq!(statue_capacity(layout), want);
            let distinct: std::collections::HashSet<_> = cells.iter().collect();
            assert_eq!(distinct.len(), want, "seed {seed} depth {}", layout.depth);
            for &(x, z) in &cells {
                assert!(layout.is_carved(x, z));
                assert!(layout.props.iter().all(|p| !p.cells().any(|c| c == (x, z))));
            }
            assert_eq!(cells, statue_cells(layout));
        }
    }
}

#[test]
fn a_route_out_that_cannot_reach_the_goal_never_ends_deeper() {
    let def = entrance("old_crypt").unwrap();
    let floors = generate_dungeon_for(&def.id);
    let cache = PassabilityCache::from([(
        dungeon_cache_key(&def.id),
        dungeon_passability(&def.position(), &floors),
    )]);
    let two = passability_floor_for_depth(2);
    for start in &floors[1].rooms {
        let from = cell_center(&def.position(), 2, start.center());
        // A surface goal straight above each floor 3 room.
        for below in &floors[2].rooms {
            let goal = cell_center(&def.position(), 0, below.center());
            let result = find_and_smooth_path(
                from.x,
                from.z,
                two,
                goal.x,
                goal.z,
                0,
                &cache,
                DUNGEON_PATH_MAX_NODES,
            );
            assert!(
                result.found || result.waypoints.iter().all(|w| w.floor <= two),
                "partial route from {from:?} went below floor 2: {:?}",
                result.waypoints
            );
        }
    }
}

#[test]
fn a_lift_opens_only_where_its_car_stands() {
    let entrance = test_entrance();
    let floors = generate_dungeon_for("blackvein_mine");
    let lift = floors[0].down_shaft.unwrap();
    let mut cache = PassabilityCache::new();
    crate::dungeon::register_passability(&mut cache, "t", dungeon_passability(&entrance, &floors));
    let states = [
        (LiftState::Upper, [true, false]),
        (LiftState::BoardingUpper, [true, false]),
        (LiftState::DescendingUpper, [false, false]),
        (LiftState::DescendingLower, [false, false]),
        (LiftState::Lower, [false, true]),
        (LiftState::BoardingLower, [false, true]),
        (LiftState::AscendingLower, [false, false]),
        (LiftState::AscendingUpper, [false, false]),
    ];
    for (state, open) in states {
        for depth in [1, 2] {
            let lifts = FloorLifts::at(depth, |d| if d == 1 { state } else { LiftState::Upper });
            let cells = floor_cells(&floors, depth, &[], None, &[], lifts).unwrap();
            set_floor_cells(&mut cache, "t", depth, cells);
            let floor = passability_floor_for_depth(depth);
            let blocked = |from: (i32, i32), to: (i32, i32)| {
                let (a, b) = (
                    cell_center(&entrance, depth, from),
                    cell_center(&entrance, depth, to),
                );
                crate::pathfinding::is_movement_blocked(
                    &cache,
                    a.x,
                    a.z,
                    b.x,
                    b.z,
                    floor,
                    Some(a.y),
                )
            };
            let (car, front) = (lift.lift_boarding_cell(), lift.lift_landing_cell());
            let open = open[depth as usize - 1];
            assert_eq!(!blocked(front, car), open, "{state:?} depth {depth}");
            assert_eq!(!blocked(car, front), open, "{state:?} depth {depth}");
            let (far_front, far_car) = if lift.along_z {
                ((lift.x, lift.z - 1), (lift.x, lift.z))
            } else {
                (
                    (lift.x + LIFT_SIZE, lift.z),
                    (lift.x + LIFT_SIZE - 1, lift.z),
                )
            };
            assert_eq!(
                !blocked(far_front, far_car),
                open,
                "{state:?} depth {depth}"
            );
            assert_eq!(
                !blocked(far_car, far_front),
                open,
                "{state:?} depth {depth}"
            );
            assert!(blocked(lift.lift_lever_cell().unwrap(), car));
            let inner = (car.0 + 1, car.1);
            let aboard = state.gate(depth == 1) != LiftGate::Absent;
            assert_eq!(!blocked(car, inner), aboard, "{state:?} depth {depth}");
        }
    }
}

#[test]
fn a_lift_ride_ends_on_the_other_floor() {
    for (from, to) in [
        (LiftState::Upper, LiftState::Lower),
        (LiftState::Lower, LiftState::Upper),
    ] {
        let mut state = from.pulled().unwrap();
        for _ in 0..3 {
            assert_eq!(state.pulled(), None);
            state = state.advanced().unwrap();
        }
        assert_eq!(state, to);
        assert_eq!(state.advanced(), None);
    }
}
