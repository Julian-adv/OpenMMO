//! Connected Blackvein Mine rail tracks: straight runs joined through curved
//! corridor corners so ore carts roll around bends and remain axis-aligned at
//! every resting stop.

use std::f64::consts::FRAC_PI_2;
use std::sync::OnceLock;

use super::gen::cell_is_corridor;
use super::{FloorLayout, PropKind, PropSpec, CART_ROLL_MAX_CELLS};

const RAIL_LENGTH: i32 = 2;
const CANDIDATE_RADII: [f64; 6] = [2.5, 2.0, 1.5, 1.0, 0.75, 0.5];
const MIN_CLEARANCE_SQ: f64 = 0.38 * 0.38;
const MAX_CORNER_GAP: f64 = 4.0;
const BEVEL_HANDLE_RATIO: f64 = 0.38;
const BEVEL_LUT_STEPS: usize = 64;
const EPS: f64 = 1e-5;

/// Joined rail pieces down one lane of a straight corridor stretch: cells
/// `start..end` along the axis at `lane` across it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RailRun {
    pub along_x: bool,
    pub lane: i32,
    pub start: i32,
    pub end: i32,
}

impl RailRun {
    pub fn len(&self) -> i32 {
        self.end - self.start
    }

    pub fn is_empty(&self) -> bool {
        self.len() <= 0
    }

    /// The lane cell `along` cells down the axis.
    pub fn cell(&self, along: i32) -> (i32, i32) {
        if self.along_x {
            (along, self.lane)
        } else {
            (self.lane, along)
        }
    }

    /// Whether the piece at `(x, z)` lies on this run.
    pub(super) fn holds(&self, along_x: bool, (x, z): (i32, i32)) -> bool {
        let (along, across) = if along_x { (x, z) } else { (z, x) };
        along_x == self.along_x && across == self.lane && (self.start..self.end).contains(&along)
    }
}

#[derive(Debug, Clone, Copy)]
struct RailCorner {
    x_run_idx: usize,
    x_end: u8,
    z_run_idx: usize,
    z_end: u8,
    ix: i32,
    iz: i32,
    x_side: i32,
    z_side: i32,
    x_dist: f64,
    radius: f64,
    straight_x: f64,
    arc_len: f64,
    total_len: f64,
    beveled: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct TrackLeg {
    pub run: RailRun,
    /// +1 if walking forward along the track increases coordinates on `run`, else -1.
    pub(super) forward_dir: i32,
}

#[derive(Debug, Clone, Copy)]
struct TrackCorner {
    corner: RailCorner,
    /// True if walking forward along the track goes from the X run to the Z run.
    x_to_z: bool,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct TrackStop {
    pub(super) spec: PropSpec,
    pub(super) leg_idx: usize,
    arc_s: f64,
}

/// A connected chain of straight runs joined by curved corridor corners.
#[derive(Debug, Clone)]
pub struct RailTrack {
    pub legs: Vec<TrackLeg>,
    corners: Vec<TrackCorner>,
    pub(super) stops: Vec<TrackStop>,
}

#[derive(Debug, Clone, Copy)]
pub struct CartTrackRef<'a> {
    pub track: &'a RailTrack,
    pub(super) home_idx: usize,
    /// Maps cart offset (+1 along home run's +X/+Z) to stop-index delta.
    pub(super) sign: i32,
}

impl<'a> CartTrackRef<'a> {
    pub(super) fn stop_index(&self, offset: i32) -> Option<usize> {
        let idx = self.home_idx as i32 + offset * self.sign;
        (idx >= 0 && (idx as usize) < self.track.stops.len()).then_some(idx as usize)
    }

    fn spec_at(&self, offset: i32) -> Option<PropSpec> {
        Some(self.track.stops[self.stop_index(offset)?].spec)
    }
}

struct BevelLut {
    cum_len: [f64; BEVEL_LUT_STEPS + 1],
    unit_len: f64,
}

fn eval_unit_bevel_point(t: f64) -> (f64, f64) {
    let h = BEVEL_HANDLE_RATIO;
    let u = 1.0 - t;
    let u2 = u * u;
    let t2 = t * t;
    (
        u2 * u + 3.0 * u2 * t * (1.0 - h),
        3.0 * u * t2 * (1.0 - h) + t2 * t,
    )
}

fn bevel_lut() -> &'static BevelLut {
    static LUT: OnceLock<BevelLut> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut cum_len = [0.0; BEVEL_LUT_STEPS + 1];
        let (mut px, mut pz) = eval_unit_bevel_point(0.0);
        for i in 1..=BEVEL_LUT_STEPS {
            let (nx, nz) = eval_unit_bevel_point(i as f64 / BEVEL_LUT_STEPS as f64);
            cum_len[i] = cum_len[i - 1] + (nx - px).hypot(nz - pz);
            px = nx;
            pz = nz;
        }
        BevelLut {
            cum_len,
            unit_len: cum_len[BEVEL_LUT_STEPS],
        }
    })
}

fn sample_unit_bevel_point(u_arc: f64) -> (f64, f64) {
    let lut = bevel_lut();
    let target = u_arc.clamp(0.0, lut.unit_len);
    let mut lo = 0;
    let mut hi = BEVEL_LUT_STEPS;
    while lo + 1 < hi {
        let mid = (lo + hi) >> 1;
        if lut.cum_len[mid] <= target {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let seg_len = lut.cum_len[hi] - lut.cum_len[lo];
    let frac = if seg_len > 1e-12 {
        (target - lut.cum_len[lo]) / seg_len
    } else {
        0.0
    };
    eval_unit_bevel_point((lo as f64 + frac) / BEVEL_LUT_STEPS as f64)
}

fn sample_corner_point(corner: &RailCorner, s: f64) -> (f64, f64) {
    let cx0 = corner.ix as f64 + 0.5;
    let cz0 = corner.iz as f64 + 0.5;
    let clamped = s.clamp(0.0, corner.total_len);
    let x_side = corner.x_side as f64;
    let z_side = corner.z_side as f64;

    if clamped <= corner.straight_x {
        return (cx0 + x_side * (corner.x_dist - clamped), cz0);
    }
    let arc_s = clamped - corner.straight_x;
    if arc_s <= corner.arc_len {
        if corner.beveled {
            let (bx, bz) = sample_unit_bevel_point(arc_s / corner.radius);
            return (
                cx0 + x_side * corner.radius * bx,
                cz0 + z_side * corner.radius * bz,
            );
        }
        let a = arc_s / corner.radius;
        return (
            cx0 + x_side * corner.radius * (1.0 - a.sin()),
            cz0 + z_side * corner.radius * (1.0 - a.cos()),
        );
    }
    let z_s = arc_s - corner.arc_len;
    (cx0, cz0 + z_side * (corner.radius + z_s))
}

fn find_occupied_corner_cell(
    tc: &TrackCorner,
    forward: bool,
    occupied: &impl Fn((i32, i32)) -> bool,
) -> Option<(i32, i32)> {
    const SAMPLES: usize = 24;
    let x_to_z = if forward { tc.x_to_z } else { !tc.x_to_z };
    let mut last = None;
    for i in 0..SAMPLES {
        let u = (i as f64 + 0.5) / SAMPLES as f64;
        let s = if x_to_z {
            u * tc.corner.total_len
        } else {
            (1.0 - u) * tc.corner.total_len
        };
        let (x, z) = sample_corner_point(&tc.corner, s);
        let cell = (x.floor() as i32, z.floor() as i32);
        if last == Some(cell) {
            continue;
        }
        last = Some(cell);
        if occupied(cell) {
            return Some(cell);
        }
    }
    None
}

fn point_to_cell_dist_sq(px: f64, pz: f64, cx: i32, cz: i32) -> f64 {
    let cx = cx as f64;
    let cz = cz as f64;
    let dx = (cx - px).max(0.0).max(px - (cx + 1.0));
    let dz = (cz - pz).max(0.0).max(pz - (cz + 1.0));
    dx * dx + dz * dz
}

fn min_rock_distance_sq(corner: &RailCorner, layout: &FloorLayout, floor_sq: f64) -> f64 {
    const SAMPLES: usize = 24;
    let mut min_d2 = f64::INFINITY;
    for i in 0..=SAMPLES {
        let s = (i as f64 / SAMPLES as f64) * corner.total_len;
        let (x, z) = sample_corner_point(corner, s);
        let gx = x.floor() as i32;
        let gz = z.floor() as i32;
        for dz in -1..=1 {
            for dx in -1..=1 {
                let cx = gx + dx;
                let cz = gz + dz;
                if !layout.is_carved(cx, cz) {
                    let d2 = point_to_cell_dist_sq(x, z, cx, cz);
                    if d2 < min_d2 {
                        min_d2 = d2;
                        if min_d2 <= floor_sq {
                            return min_d2;
                        }
                    }
                }
            }
        }
    }
    min_d2
}

/// Every straight run of rail pieces on `layout`.
pub fn rail_runs(layout: &FloorLayout) -> Vec<RailRun> {
    let mut pieces: Vec<(bool, i32, i32)> = layout
        .props
        .iter()
        .filter(|p| p.kind == PropKind::MineRail)
        .map(|p| {
            if p.along_x() {
                (true, p.z, p.x)
            } else {
                (false, p.x, p.z)
            }
        })
        .collect();
    pieces.sort_unstable();
    let mut runs: Vec<RailRun> = Vec::new();
    for (along_x, lane, along) in pieces {
        match runs.last_mut() {
            Some(r) if r.along_x == along_x && r.lane == lane && r.end == along => {
                r.end += RAIL_LENGTH;
            }
            _ => runs.push(RailRun {
                along_x,
                lane,
                start: along,
                end: along + RAIL_LENGTH,
            }),
        }
    }
    runs
}

fn match_run_end(run: &RailRun, axis: i32) -> Option<(i32, f64, u8)> {
    if run.end <= axis + 1 {
        let dist = axis as f64 + 0.5 - run.end as f64;
        (dist <= MAX_CORNER_GAP).then_some((-1, dist, 1))
    } else if run.start >= axis {
        let dist = run.start as f64 - (axis as f64 + 0.5);
        (dist <= MAX_CORNER_GAP).then_some((1, dist, 0))
    } else {
        None
    }
}

fn span_corridor(run: &RailRun, side: i32, target: i32, check: impl Fn(i32) -> bool) -> bool {
    let (from, to) = if side == -1 {
        (run.end, target)
    } else {
        (target, run.start - 1)
    };
    (from..=to).all(check)
}

fn find_rail_corners(layout: &FloorLayout, runs: &[RailRun]) -> Vec<RailCorner> {
    let x_indices: Vec<usize> = runs
        .iter()
        .enumerate()
        .filter_map(|(i, r)| r.along_x.then_some(i))
        .collect();
    let z_indices: Vec<usize> = runs
        .iter()
        .enumerate()
        .filter_map(|(i, r)| (!r.along_x).then_some(i))
        .collect();
    if x_indices.is_empty() || z_indices.is_empty() {
        return Vec::new();
    }

    let is_corridor = |x: i32, z: i32| cell_is_corridor(layout, x, z);
    let mut used_end = vec![false; runs.len() * 2];
    let mut corners = Vec::new();

    for &xi in &x_indices {
        let xr = &runs[xi];
        for &zi in &z_indices {
            let zr = &runs[zi];
            let ix = zr.lane;
            let iz = xr.lane;

            let Some((x_side, x_dist, x_end)) = match_run_end(xr, ix) else {
                continue;
            };
            if used_end[xi * 2 + x_end as usize] {
                continue;
            }
            let Some((z_side, z_dist, z_end)) = match_run_end(zr, iz) else {
                continue;
            };
            if used_end[zi * 2 + z_end as usize] {
                continue;
            }

            let normal_ok = span_corridor(xr, x_side, ix, |x| is_corridor(x, iz))
                && span_corridor(zr, z_side, iz, |z| is_corridor(ix, z));
            let bevel_ok = !normal_ok
                && !is_corridor(ix, iz)
                && is_corridor(ix + x_side, iz + z_side)
                && span_corridor(xr, x_side, ix + x_side, |x| is_corridor(x, iz))
                && span_corridor(zr, z_side, iz + z_side, |z| is_corridor(ix, z));
            if !normal_ok && !bevel_ok {
                continue;
            }

            let max_r = x_dist.min(z_dist);
            let mut chosen: Option<RailCorner> = None;
            let mut best_dist_sq = -1.0;
            for radius in CANDIDATE_RADII {
                if radius > max_r + EPS {
                    continue;
                }
                let straight_x = (x_dist - radius).max(0.0);
                let straight_z = (z_dist - radius).max(0.0);
                let arc_len = if bevel_ok {
                    bevel_lut().unit_len
                } else {
                    FRAC_PI_2
                } * radius;
                let candidate = RailCorner {
                    x_run_idx: xi,
                    x_end,
                    z_run_idx: zi,
                    z_end,
                    ix,
                    iz,
                    x_side,
                    z_side,
                    x_dist,
                    radius,
                    straight_x,
                    arc_len,
                    total_len: straight_x + arc_len + straight_z,
                    beveled: bevel_ok,
                };
                let d2 = min_rock_distance_sq(&candidate, layout, best_dist_sq);
                if d2 >= MIN_CLEARANCE_SQ {
                    chosen = Some(candidate);
                    break;
                }
                if d2 > best_dist_sq {
                    best_dist_sq = d2;
                    chosen = Some(candidate);
                }
            }
            let Some(corner) = chosen else {
                continue;
            };
            used_end[xi * 2 + x_end as usize] = true;
            used_end[zi * 2 + z_end as usize] = true;
            corners.push(corner);
        }
    }

    corners
}

/// Every connected rail track on `layout` (straight runs chained through
/// corridor corners).
pub fn rail_tracks(layout: &FloorLayout) -> Vec<RailTrack> {
    let runs = rail_runs(layout);
    if runs.is_empty() {
        return Vec::new();
    }
    let corners = find_rail_corners(layout, &runs);

    #[derive(Clone, Copy)]
    struct CornerLink {
        corner_idx: usize,
        next_run: usize,
        next_entry: u8,
        x_to_z: bool,
    }

    let mut adj: Vec<[Option<CornerLink>; 2]> = vec![[None, None]; runs.len()];
    for (ci, c) in corners.iter().enumerate() {
        adj[c.x_run_idx][c.x_end as usize] = Some(CornerLink {
            corner_idx: ci,
            next_run: c.z_run_idx,
            next_entry: c.z_end,
            x_to_z: true,
        });
        adj[c.z_run_idx][c.z_end as usize] = Some(CornerLink {
            corner_idx: ci,
            next_run: c.x_run_idx,
            next_entry: c.x_end,
            x_to_z: false,
        });
    }

    let mut visited = vec![false; runs.len()];
    let mut tracks = Vec::new();

    let build_chain = |start_run: usize, entry_end: u8, visited: &mut [bool]| {
        let mut legs = Vec::new();
        let mut track_corners = Vec::new();
        let mut stops = Vec::new();
        let mut cur_run = start_run;
        let mut cur_entry = entry_end;
        let mut arc_cursor = 0.0;

        loop {
            visited[cur_run] = true;
            let run = runs[cur_run];
            let forward_dir = if cur_entry == 0 { 1 } else { -1 };
            let leg_idx = legs.len();
            legs.push(TrackLeg { run, forward_dir });

            let stop_count = (run.len() - 1).max(0);
            for k in 0..stop_count {
                let along = if forward_dir == 1 {
                    run.start + k
                } else {
                    run.end - 2 - k
                };
                let (x, z) = run.cell(along);
                stops.push(TrackStop {
                    spec: PropSpec {
                        x,
                        z,
                        kind: PropKind::MineRailCart,
                        stack: 1,
                        rotation: if run.along_x { 90 } else { 0 },
                    },
                    leg_idx,
                    arc_s: arc_cursor + 1.0 + k as f64,
                });
            }
            arc_cursor += run.len() as f64;

            let exit_end = 1 - cur_entry;
            let Some(link) = adj[cur_run][exit_end as usize] else {
                break;
            };
            if visited[link.next_run] {
                break;
            }
            let corner = corners[link.corner_idx];
            track_corners.push(TrackCorner {
                corner,
                x_to_z: link.x_to_z,
            });
            arc_cursor += corner.total_len;
            cur_run = link.next_run;
            cur_entry = link.next_entry;
        }

        RailTrack {
            legs,
            corners: track_corners,
            stops,
        }
    };

    for start in 0..runs.len() {
        if visited[start] {
            continue;
        }
        let free_end = if adj[start][0].is_none() {
            Some(0)
        } else if adj[start][1].is_none() {
            Some(1)
        } else {
            None
        };
        if let Some(entry_end) = free_end {
            tracks.push(build_chain(start, entry_end, &mut visited));
        }
    }
    for start in 0..runs.len() {
        if !visited[start] {
            tracks.push(build_chain(start, 0, &mut visited));
        }
    }

    tracks
}

/// The run a rail cart sits on, from its unslid spec.
pub fn cart_rail_run(layout: &FloorLayout, cart: &PropSpec) -> Option<RailRun> {
    rail_runs(layout)
        .into_iter()
        .find(|r| r.holds(cart.along_x(), (cart.x, cart.z)))
}

/// Borrows the connected track a rail cart belongs to from precomputed `tracks`.
pub fn cart_track_ref<'a>(tracks: &'a [RailTrack], cart: &PropSpec) -> Option<CartTrackRef<'a>> {
    for track in tracks {
        if let Some(home_idx) = track.stops.iter().position(|s| {
            s.spec.x == cart.x && s.spec.z == cart.z && s.spec.along_x() == cart.along_x()
        }) {
            let leg = &track.legs[track.stops[home_idx].leg_idx];
            return Some(CartTrackRef {
                track,
                home_idx,
                sign: leg.forward_dir,
            });
        }
    }
    None
}

/// What a push does to a rail cart: it rolls `rolled` metres to `to` stops
/// from its spot and, when a body in its path stopped it, `struck` is that
/// body's cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CartPush {
    pub to: i32,
    pub rolled: u32,
    pub struck: Option<(i32, i32)>,
}

/// As [`cart_push_target`], reusing precomputed `tracks`.
#[allow(clippy::too_many_arguments)]
pub fn cart_push_target_with_tracks(
    layout: &FloorLayout,
    tracks: &[RailTrack],
    prop_id: u32,
    offset: i32,
    pusher_side: i32,
    broken: &[u32],
    carts: &[(u32, i32)],
    occupied: impl Fn((i32, i32)) -> bool,
) -> Option<CartPush> {
    let cart = layout.props.get(prop_id as usize)?;
    if cart.kind != PropKind::MineRailCart {
        return None;
    }
    let pos = cart_track_ref(tracks, cart)?;
    let cur_idx = pos.stop_index(offset)?;
    let cur_leg = &pos.track.legs[pos.track.stops[cur_idx].leg_idx];
    let world_dir = -pusher_side.signum();
    if world_dir == 0 {
        return None;
    }
    let track_step = if world_dir == cur_leg.forward_dir {
        1i32
    } else {
        -1i32
    };

    let solid = |cell: (i32, i32)| {
        layout.spawns.iter().any(|s| (s.x, s.z) == cell)
            || layout.props.iter().enumerate().any(|(i, p)| {
                let i = i as u32;
                i != prop_id
                    && p.kind.is_solid()
                    && !broken.contains(&i)
                    && current_spec_with_tracks(tracks, p, i, carts)
                        .cells()
                        .any(|c| c == cell)
            })
    };

    let mut idx = cur_idx as i32;
    let mut rem = CART_ROLL_MAX_CELLS;
    let mut struck = None;
    while rem > 0 {
        let next_idx = idx + track_step;
        if next_idx < 0 || next_idx as usize >= pos.track.stops.len() {
            break;
        }
        let prev_stop = &pos.track.stops[idx as usize];
        let next_stop = &pos.track.stops[next_idx as usize];
        let crossing = prev_stop.leg_idx != next_stop.leg_idx;

        if crossing {
            let tc = &pos.track.corners[prev_stop.leg_idx.min(next_stop.leg_idx)];
            if let Some(cell) = find_occupied_corner_cell(tc, track_step > 0, &occupied) {
                struck = Some(cell);
                break;
            }
        }
        // A body first: monsters often idle on their own spawn cell.
        if let Some(cell) = next_stop.spec.cells().find(|&c| occupied(c)) {
            struck = Some(cell);
            break;
        }
        if next_stop.spec.cells().any(&solid) {
            break;
        }
        let cost = if crossing {
            (next_stop.arc_s - prev_stop.arc_s).abs().round().max(1.0) as i32
        } else {
            1
        };
        idx = next_idx;
        rem -= cost;
    }

    let to = (idx - pos.home_idx as i32) * pos.sign;
    let rolled = (pos.track.stops[idx as usize].arc_s - pos.track.stops[cur_idx].arc_s)
        .abs()
        .round() as u32;
    (to != offset || struck.is_some()).then_some(CartPush { to, rolled, struck })
}

/// A push from `pusher_side` (−1 behind the cart's low end, +1 past its high
/// end) on rail cart `prop_id` now at `offset`: it rolls up to
/// [`CART_ROLL_MAX_CELLS`] away from the pusher along its connected track
/// (carrying through corridor corners onto the next straight run when clear),
/// stopping at the track's end, an unbroken solid prop, a monster spawn (a
/// monster spawning there would be sealed in) or a body `occupied` reports,
/// which it strikes. `None` when it neither moves nor strikes.
pub fn cart_push_target(
    layout: &FloorLayout,
    prop_id: u32,
    offset: i32,
    pusher_side: i32,
    broken: &[u32],
    carts: &[(u32, i32)],
    occupied: impl Fn((i32, i32)) -> bool,
) -> Option<CartPush> {
    let tracks = rail_tracks(layout);
    cart_push_target_with_tracks(
        layout,
        &tracks,
        prop_id,
        offset,
        pusher_side,
        broken,
        carts,
        occupied,
    )
}

fn moved_cart_offset(prop: &PropSpec, prop_id: u32, carts: &[(u32, i32)]) -> Option<i32> {
    if prop.kind != PropKind::MineRailCart {
        return None;
    }
    carts
        .iter()
        .find(|(id, _)| *id == prop_id)
        .map(|&(_, offset)| offset)
        .filter(|&offset| offset != 0)
}

/// As [`current_spec`], reusing precomputed `tracks`.
pub fn current_spec_with_tracks(
    tracks: &[RailTrack],
    prop: &PropSpec,
    prop_id: u32,
    carts: &[(u32, i32)],
) -> PropSpec {
    let Some(offset) = moved_cart_offset(prop, prop_id, carts) else {
        return *prop;
    };
    cart_track_ref(tracks, prop)
        .and_then(|pos| pos.spec_at(offset))
        .unwrap_or_else(|| prop.slid(offset))
}

/// `prop` where it stands now: rail carts moved along their track by `carts`.
pub fn current_spec(
    layout: &FloorLayout,
    prop: &PropSpec,
    prop_id: u32,
    carts: &[(u32, i32)],
) -> PropSpec {
    if moved_cart_offset(prop, prop_id, carts).is_none() {
        return *prop;
    }
    current_spec_with_tracks(&rail_tracks(layout), prop, prop_id, carts)
}
