use crate::game_state::passability_snapshot::GeometryRead;
use onlinerpg_shared::occupancy::{cell_center, cell_of, Cell};
use onlinerpg_shared::pathfinding::{
    ground_tile_edges, smooth_ground_route, PassabilityCache, PathResult, PathTermination,
    PathWaypoint, SearchExtent, DIRS, GROUND_TILE_SIZE as N,
};
use onlinerpg_shared::{WORLD_MAX_X, WORLD_MIN_X};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::sync::Weak;

const MAX_TILES: usize = 2048;
const MAX_ROUTES: usize = 512;
const MAX_CLUSTERS: usize = 128;

type Point = (f32, f32);

fn origin((x, z): Cell) -> Cell {
    (x.div_euclid(N) * N, z.div_euclid(N) * N)
}

fn index((x, z): Cell) -> usize {
    (z.rem_euclid(N) * N + x.rem_euclid(N)) as usize
}

fn distance(a: Cell, b: Cell) -> u32 {
    a.0.abs_diff(b.0) + a.1.abs_diff(b.1)
}

struct Tile {
    edges: [u8; 256],
    labels: [u8; 256],
}

impl Tile {
    fn build(cache: &PassabilityCache, (x, z): Cell) -> Self {
        let edges = ground_tile_edges(cache, x, z);
        let mut tile = Self {
            edges,
            labels: [0; 256],
        };
        if tile.edges == [0; 256] {
            return tile;
        }
        let mut seen = [false; 256];
        let mut stack = Vec::new();
        for i in 0..256 {
            if seen[i] {
                continue;
            }
            seen[i] = true;
            stack.push((x + i as i32 % N, z + i as i32 / N));
            while let Some(c) = stack.pop() {
                tile.labels[index(c)] = i as u8;
                for next in tile.neighbors(c) {
                    if !seen[index(next)] {
                        seen[index(next)] = true;
                        stack.push(next);
                    }
                }
            }
        }
        tile
    }

    fn neighbors(&self, c: Cell) -> impl Iterator<Item = Cell> + '_ {
        let walls = self.edges[index(c)];
        DIRS.into_iter()
            .enumerate()
            .filter_map(move |(d, (dx, dz))| {
                let next = (c.0 + dx, c.1 + dz);
                (walls & (1 << d) == 0 && origin(next) == origin(c)).then_some(next)
            })
    }

    fn connect(&self, goal: Cell, remaining: &mut usize, path: &mut Vec<Cell>) -> Option<()> {
        let start = *path.last()?;
        if start == goal {
            return Some(());
        }
        let mut cost = [u32::MAX; 256];
        let mut parent = [(0, 0); 256];
        cost[index(start)] = 0;
        let h = distance(start, goal);
        let mut open = BinaryHeap::from([Reverse((h, h, start))]);
        while let Some(Reverse((f, h, c))) = open.pop() {
            if cost[index(c)] != f - h {
                continue;
            }
            *remaining = remaining.checked_sub(1)?;
            if c == goal {
                let base = path.len();
                let mut p = goal;
                while p != start {
                    path.push(p);
                    p = parent[index(p)];
                }
                path[base..].reverse();
                return Some(());
            }
            for next in self.neighbors(c) {
                let g = cost[index(c)] + 1;
                if g < cost[index(next)] {
                    cost[index(next)] = g;
                    parent[index(next)] = c;
                    let h = distance(next, goal);
                    open.push(Reverse((g + h, h, next)));
                }
            }
        }
        None
    }
}

#[derive(Clone, Copy, Eq, PartialEq, Hash, Ord, PartialOrd)]
struct Cluster {
    tile: Cell,
    label: u8,
}

struct Route {
    exit: Cell,
    arrival: Cell,
    middle: Vec<PathWaypoint>,
    area: GeometryRead,
    revision: u64,
}

#[derive(Default)]
pub(super) struct GroundRoutes {
    geometry: Weak<PassabilityCache>,
    revision: u64,
    tiles: HashMap<Cell, Tile>,
    routes: HashMap<(Cluster, Cluster), Route>,
}

struct Visit {
    cost: u32,
    entry: Cell,
    via: Option<(Cluster, Cell)>,
    closed: bool,
}

impl Visit {
    fn priority(&self, goal: Cell) -> (u32, u32) {
        let h = distance(self.entry, goal);
        (self.cost + h, h)
    }
}

impl GroundRoutes {
    pub(super) fn synchronize(&mut self, geometry: &Weak<PassabilityCache>) {
        if !Weak::ptr_eq(&self.geometry, geometry) {
            self.geometry = geometry.clone();
            self.revision += 1;
            self.tiles.clear();
        }
    }

    fn tile(&mut self, cache: &PassabilityCache, o: Cell, extent: &mut SearchExtent) -> &Tile {
        extent.cover(o.0 as f32, o.1 as f32, 0);
        extent.cover((o.0 + N - 1) as f32, (o.1 + N - 1) as f32, 0);
        self.tiles.entry(o).or_insert_with(|| Tile::build(cache, o))
    }

    fn cluster(&mut self, cache: &PassabilityCache, c: Cell, extent: &mut SearchExtent) -> Cluster {
        let tile = origin(c);
        Cluster {
            tile,
            label: self.tile(cache, tile, extent).labels[index(c)],
        }
    }

    fn crossings(
        &mut self,
        cache: &PassabilityCache,
        start: Cell,
        goal: Cell,
        (src, dst): (Cluster, Cluster),
        remaining: &mut usize,
        extent: &mut SearchExtent,
    ) -> Option<Vec<(Cell, Cell)>> {
        let mut visits = HashMap::from([(
            src,
            Visit {
                cost: 0,
                entry: start,
                via: None,
                closed: false,
            },
        )]);
        let h = distance(start, goal);
        let mut open = BinaryHeap::from([Reverse((h, h, src))]);
        let mut clusters = MAX_CLUSTERS;
        while let Some(Reverse((_, _, zone))) = open.pop() {
            let visit = visits.get_mut(&zone)?;
            if visit.closed {
                continue;
            }
            clusters = clusters.checked_sub(1)?;
            *remaining = remaining.checked_sub(1)?;
            visit.closed = true;
            if zone == dst {
                let mut steps = vec![];
                let mut c = dst;
                while let Some((prev, exit)) = visits[&c].via {
                    steps.push((exit, visits[&c].entry));
                    c = prev;
                }
                steps.reverse();
                return Some(steps);
            }
            let (cost, entry) = (visit.cost, visit.entry);
            let (x, z) = zone.tile;
            for (d, (dx, dz)) in DIRS.into_iter().enumerate() {
                let neighbor = (x + N * dx, z + N * dz);
                if neighbor.0 < WORLD_MIN_X as i32 || neighbor.0 + N > WORLD_MAX_X as i32 {
                    continue;
                }
                self.tile(cache, neighbor, extent);
                let tile = &self.tiles[&zone.tile];
                let other = &self.tiles[&neighbor];
                for i in 0..N {
                    let exit = match d {
                        0 => (x + N - 1, z + i),
                        1 => (x, z + i),
                        2 => (x + i, z + N - 1),
                        _ => (x + i, z),
                    };
                    if tile.labels[index(exit)] != zone.label
                        || tile.edges[index(exit)] & (1 << d) != 0
                    {
                        continue;
                    }
                    let to = (exit.0 + dx, exit.1 + dz);
                    let next = Cluster {
                        tile: neighbor,
                        label: other.labels[index(to)],
                    };
                    let candidate = Visit {
                        cost: cost + distance(entry, exit) + 1,
                        entry: to,
                        via: Some((zone, exit)),
                        closed: false,
                    };
                    let (f, h) = candidate.priority(goal);
                    if visits
                        .get(&next)
                        .is_some_and(|v| v.closed || v.priority(goal) <= (f, h))
                    {
                        continue;
                    }
                    visits.insert(next, candidate);
                    open.push(Reverse((f, h, next)));
                }
            }
        }
        None
    }

    pub(super) fn find(
        &mut self,
        cache: &PassabilityCache,
        start: Point,
        goal: Point,
        remaining: &mut usize,
        extent: &mut SearchExtent,
    ) -> Option<(PathResult, bool)> {
        if *remaining == 0
            || ![start.0, goal.0]
                .into_iter()
                .all(|x| (WORLD_MIN_X..WORLD_MAX_X).contains(&x))
        {
            return None;
        }
        if self.tiles.len() + 4 * MAX_CLUSTERS + 2 > MAX_TILES {
            self.tiles.clear();
        }
        let (a, b) = (cell_of(start.0, start.1), cell_of(goal.0, goal.1));
        let key = (
            self.cluster(cache, a, extent),
            self.cluster(cache, b, extent),
        );
        if key.0 == key.1 {
            return None;
        }
        let hit = self
            .routes
            .get(&key)
            .is_some_and(|route| route.revision == self.revision || route.area.unchanged_in(cache));
        if !hit {
            self.routes.remove(&key);
            let steps = self.crossings(cache, a, b, key, remaining, extent)?;
            let exit = steps.first()?.0;
            let arrival = steps.last()?.1;
            let middle =
                smooth_ground_route(cache, cell_center(exit), cell_center(arrival), || {
                    let mut cells = vec![exit];
                    for (from, to) in steps {
                        self.tiles[&origin(from)].connect(from, remaining, &mut cells)?;
                        cells.push(to);
                    }
                    Some(cells)
                })?;
            if self.routes.len() >= MAX_ROUTES {
                let evict = *self.routes.keys().next()?;
                self.routes.remove(&evict);
            }
            self.routes.insert(
                key,
                Route {
                    exit,
                    arrival,
                    middle,
                    area: GeometryRead::new(cache, *extent),
                    revision: self.revision,
                },
            );
        }
        let route = self.routes.get_mut(&key)?;
        route.revision = self.revision;
        let mut leg = |from: Point, to: Point| {
            smooth_ground_route(cache, from, to, || {
                let start = cell_of(from.0, from.1);
                let mut cells = vec![start];
                self.tiles[&origin(start)].connect(cell_of(to.0, to.1), remaining, &mut cells)?;
                Some(cells)
            })
        };
        let mut waypoints = leg(start, cell_center(route.exit))?;
        waypoints.extend_from_slice(&route.middle);
        waypoints.extend(leg(cell_center(route.arrival), goal)?);
        Some((
            PathResult {
                waypoints,
                found: true,
                termination: PathTermination::Reached,
            },
            hit,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{CountingPath, FailedPaths, PathDiagnostics};
    use super::*;
    use crate::game_state::passability_snapshot::PassabilityStore;
    use onlinerpg_shared::fence::{sync_passability, Fence, FenceAxis, FenceEdge};
    use onlinerpg_shared::monster_ai::PathProvider;
    use onlinerpg_shared::pathfinding::{
        is_cardinal_move_blocked, is_movement_blocked_for_mover, DEFAULT_MAX_NODES,
    };
    use std::cell::{Cell as Budget, RefCell};
    use std::time::Instant;

    fn wall(store: &PassabilityStore, x: i32, gap: Option<i32>) {
        let fences: Vec<_> = (-60..=60)
            .filter(|z| Some(*z) != gap)
            .map(|z| Fence {
                edge: FenceEdge {
                    x,
                    z,
                    axis: FenceAxis::Z,
                },
                y: 0.,
                owner_id: 1,
            })
            .collect();
        sync_passability(&mut store.write(), "wall", &fences);
    }

    fn query(
        store: &PassabilityStore,
        routes: &RefCell<GroundRoutes>,
        a: Point,
        b: Point,
        blocked: &[Cell],
        tick: usize,
    ) -> (PathResult, PathDiagnostics) {
        let cache = store.read();
        routes.borrow_mut().synchronize(&cache.token());
        let budget = Budget::new(tick);
        let failures = RefCell::new(FailedPaths::default());
        let mut path = CountingPath::new(&cache, &budget, &failures, Instant::now());
        path.ground_routes = Some(routes);
        let result = path.find_path_avoiding(a.0, a.1, 0, b.0, b.1, 0, blocked, DEFAULT_MAX_NODES);
        let stats = path.diagnostics.get();
        assert_eq!(tick - budget.get(), stats.expanded_nodes);
        assert!(stats.expanded_nodes <= DEFAULT_MAX_NODES);
        let mut from = a;
        for w in &result.waypoints {
            assert!(!is_movement_blocked_for_mover(
                &cache, from.0, from.1, w.x, w.z, 0, None
            ));
            from = (w.x, w.z);
        }
        if result.found {
            assert_eq!(from, b);
        }
        (result, stats)
    }

    #[test]
    fn shared_detour_reconnects_endpoints_and_tracks_openings() {
        let store = PassabilityStore::default();
        let routes = RefCell::default();
        wall(&store, 0, None);
        let a = (-1.5, 1.5);
        let b = (1.5, 2.5);
        let (long, first) = query(&store, &routes, a, b, &[], 2000);
        assert!(long.found && long.waypoints.iter().any(|w| w.z.abs() > 60.0));
        assert_eq!(first.ground_route_hits, 0);
        store.write().insert(
            "far".into(),
            super::super::path_budget::furniture_piece(1500, 200, 0),
        );
        let (adapted, next) = query(&store, &routes, (-3.1, 3.8), (2.6, 5.9), &[], 2000);
        assert!(adapted.found);
        assert_eq!(next.ground_route_hits, 1);
        assert_eq!(next.expanded_nodes, 0);
        wall(&store, 0, Some(20));
        let (short, changed) = query(&store, &routes, a, b, &[], 2000);
        assert_eq!(changed.ground_route_hits, 0);
        assert!(short.found && short.waypoints.iter().all(|w| w.z.abs() < 22.0));
        let (avoiding, individual) = query(&store, &routes, a, b, &[(0, 20)], 2000);
        assert_eq!(individual.ground_route_hits, 0);
        assert!(!avoiding.found);
        wall(&store, 0, None);
        let (closed, again) = query(&store, &routes, a, b, &[], 2000);
        assert_eq!(again.ground_route_hits, 0);
        assert!(closed.found && closed.waypoints.iter().any(|w| w.z.abs() > 60.0));
    }

    #[test]
    fn split_tile_and_tick_deferral_do_not_share_failures() {
        let store = PassabilityStore::default();
        let routes = RefCell::default();
        wall(&store, -8, None);
        let a = (-9.5, -1.5);
        let b = (-6.5, -2.5);
        let (_, cut) = query(&store, &routes, a, b, &[], 2);
        assert!(cut.deferred);
        assert_eq!(cut.expanded_nodes, 2);
        assert!(routes.borrow().routes.is_empty());
        let (path, first) = query(&store, &routes, a, b, &[], 2000);
        assert!(path.found);
        assert_eq!(first.ground_route_hits, 0);
        assert_eq!(
            query(&store, &routes, a, b, &[], 2000).1.ground_route_hits,
            1
        );
    }

    #[test]
    fn tile_edges_match_cardinal_moves_across_negative_boundaries() {
        let store = PassabilityStore::default();
        wall(&store, -16, Some(-5));
        store.write().insert(
            "chair".into(),
            super::super::path_budget::furniture_piece(-1, -9, 0),
        );
        store.write().insert(
            "upstairs".into(),
            super::super::path_budget::furniture_piece(-2, -3, 1),
        );
        let cache = store.read();
        let edges = ground_tile_edges(&cache, -16, -16);
        for x in -16..0 {
            for z in -16..0 {
                for (d, (dx, dz)) in DIRS.into_iter().enumerate() {
                    assert_eq!(
                        edges[index((x, z))] & (1 << d) != 0,
                        is_cardinal_move_blocked(&cache, x, z, dx, dz, 0)
                    );
                }
            }
        }
    }
}
