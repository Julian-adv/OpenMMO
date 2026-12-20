use onlinerpg_shared::pathfinding::{PassabilityCache, SearchExtent};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, RwLockReadGuard, RwLockWriteGuard, Weak};
use std::time::{Duration, Instant};

const REPORT_INTERVAL: Duration = Duration::from_secs(60);

/// Margin past the searched cells that edge and mover-radius checks read.
const REGION_PAD: i32 = 2;

/// Hash of the geometry a search over `extent` could have read, so an edit
/// elsewhere (a dungeon door, another estate) leaves the failure valid. Only
/// the overlapping cells are hashed: region and shell grids are large.
pub(super) fn fingerprint(cache: &PassabilityCache, extent: &SearchExtent) -> u64 {
    let (x0, z0) = (extent.min.0 - REGION_PAD, extent.min.1 - REGION_PAD);
    let (x1, z1) = (extent.max.0 + REGION_PAD, extent.max.1 + REGION_PAD);
    cache
        .iter()
        .filter(|(_, rp)| {
            rp.max_x >= x0 as f32
                && rp.min_x <= (x1 + 1) as f32
                && rp.max_z >= z0 as f32
                && rp.min_z <= (z1 + 1) as f32
                && (rp.floors.iter().any(|f| extent.has_floor(f.floor_level))
                    || rp.stairwells.iter().any(|s| {
                        extent.has_floor(s.lower_floor) || extent.has_floor(s.upper_floor)
                    }))
        })
        .map(|(key, rp)| {
            let mut h = DefaultHasher::new();
            key.hash(&mut h);
            (
                rp.yields_to_trapped_mover,
                rp.allows_projectiles,
                rp.is_ground,
            )
                .hash(&mut h);
            for s in &rp.stairwells {
                (s.local_min_x, s.local_min_z, s.local_max_x, s.local_max_z).hash(&mut h);
                (s.lower_floor, s.upper_floor, s.along_z, s.reversed).hash(&mut h);
            }
            let (ox, oz) = (
                rp.house_origin_x.floor() as i32,
                rp.house_origin_z.floor() as i32,
            );
            for f in rp.floors.iter().filter(|f| extent.has_floor(f.floor_level)) {
                let (fx, fz) = (ox + f.origin_x, oz + f.origin_z);
                let (w, d) = (i32::from(f.width), i32::from(f.depth));
                let (ax, az) = (x0.max(fx), z0.max(fz));
                let (bx, bz) = (x1.min(fx + w - 1), z1.min(fz + d - 1));
                if ax > bx || az > bz {
                    continue;
                }
                (f.floor_level, ax, az, bx, bz).hash(&mut h);
                (f.y_base.to_bits(), f.wall_height.to_bits()).hash(&mut h);
                for z in az..=bz {
                    let row = ((z - fz) * w) as usize;
                    f.cells[row + (ax - fx) as usize..=row + (bx - fx) as usize].hash(&mut h);
                }
            }
            h.finish()
        })
        .fold(0, u64::wrapping_add)
}

pub(super) struct GeometryRead {
    extent: SearchExtent,
    fingerprint: u64,
}

impl GeometryRead {
    pub(super) fn new(cache: &PassabilityCache, extent: SearchExtent) -> Self {
        Self {
            extent,
            fingerprint: fingerprint(cache, &extent),
        }
    }

    pub(super) fn unchanged_in(&self, cache: &PassabilityCache) -> bool {
        fingerprint(cache, &self.extent) == self.fingerprint
    }
}

#[derive(Default)]
struct WriteStats {
    writes: AtomicU64,
    moves: AtomicU64,
    clones: AtomicU64,
    clone_micros: AtomicU64,
    slowest_clone_micros: AtomicU64,
    reported: Mutex<Option<Instant>>,
}

impl WriteStats {
    fn report(&self, cache: &PassabilityCache) {
        let mut reported = self.reported.lock().unwrap_or_else(|e| e.into_inner());
        let since = *reported.get_or_insert_with(Instant::now);
        if since.elapsed() < REPORT_INTERVAL {
            return;
        }
        *reported = Some(Instant::now());
        let cells: usize = cache
            .values()
            .flat_map(|entry| &entry.floors)
            .map(|floor| floor.cells.len())
            .sum();
        tracing::info!(
            entries = cache.len(),
            cells,
            seconds = since.elapsed().as_secs(),
            writes = self.writes.swap(0, Ordering::Relaxed),
            moves = self.moves.swap(0, Ordering::Relaxed),
            clones = self.clones.swap(0, Ordering::Relaxed),
            clone_micros = self.clone_micros.swap(0, Ordering::Relaxed),
            slowest_clone_micros = self.slowest_clone_micros.swap(0, Ordering::Relaxed),
            "passability writes"
        );
    }
}

#[derive(Default)]
pub(super) struct PassabilityStore {
    cache: RwLock<Arc<PassabilityCache>>,
    stats: WriteStats,
}

pub(super) struct Read<'a>(RwLockReadGuard<'a, Arc<PassabilityCache>>);

pub(super) struct Write<'a> {
    cache: RwLockWriteGuard<'a, Arc<PassabilityCache>>,
    stats: &'a WriteStats,
    counted: bool,
}

impl Read<'_> {
    pub(super) fn token(&self) -> Weak<PassabilityCache> {
        Arc::downgrade(&self.0)
    }
}

impl PassabilityStore {
    pub(super) fn read(&self) -> Read<'_> {
        Read(self.cache.read().unwrap_or_else(|e| e.into_inner()))
    }

    pub(super) fn write(&self) -> Write<'_> {
        Write {
            cache: self.cache.write().unwrap_or_else(|e| e.into_inner()),
            stats: &self.stats,
            counted: false,
        }
    }

    pub(super) fn snapshot(&self) -> Arc<PassabilityCache> {
        Arc::clone(&self.read().0)
    }

    pub(super) fn is_current(&self, snapshot: &Weak<PassabilityCache>) -> bool {
        Weak::ptr_eq(snapshot, &Arc::downgrade(&self.read().0))
    }
}

impl Deref for Read<'_> {
    type Target = PassabilityCache;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Deref for Write<'_> {
    type Target = PassabilityCache;

    fn deref(&self) -> &Self::Target {
        &self.cache
    }
}

impl DerefMut for Write<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        let stats = self.stats;
        let cloning = Arc::strong_count(&self.cache) > 1;
        let moving = !cloning && Arc::weak_count(&self.cache) > 0;
        let started = Instant::now();
        let cache = Arc::make_mut(&mut self.cache);
        if cloning {
            let micros = started.elapsed().as_micros() as u64;
            stats.clones.fetch_add(1, Ordering::Relaxed);
            stats.clone_micros.fetch_add(micros, Ordering::Relaxed);
            stats
                .slowest_clone_micros
                .fetch_max(micros, Ordering::Relaxed);
        } else if moving {
            stats.moves.fetch_add(1, Ordering::Relaxed);
        }
        if !self.counted {
            self.counted = true;
            stats.writes.fetch_add(1, Ordering::Relaxed);
            stats.report(cache);
        }
        cache
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use onlinerpg_shared::pathfinding::RuntimePassability;

    #[test]
    fn weak_snapshot_tokens_detect_edits_without_retaining_geometry() {
        let store = PassabilityStore::default();
        let snapshot = store.snapshot();
        let token = Arc::downgrade(&snapshot);
        drop(snapshot);
        assert!(store.is_current(&token));
        store.write().clear();
        assert!(!store.is_current(&token));
        assert!(token.upgrade().is_none());
    }

    #[test]
    fn searches_keep_old_geometry_without_blocking_an_edit() {
        let store = PassabilityStore::default();
        let before = store.snapshot();
        assert!(Arc::ptr_eq(&before, &store.snapshot()));
        store.write().insert(
            "test".into(),
            RuntimePassability {
                house_origin_x: 0.0,
                house_origin_z: 0.0,
                min_x: 0.0,
                max_x: 1.0,
                min_z: 0.0,
                max_z: 1.0,
                floors: vec![],
                stairwells: vec![],
                yields_to_trapped_mover: false,
                allows_projectiles: false,
                is_ground: true,
            },
        );
        let after = store.snapshot();
        assert!(before.is_empty());
        assert!(after.contains_key("test"));
        assert!(!Arc::ptr_eq(&before, &after));
        drop(store.write());
        assert!(store.is_current(&Arc::downgrade(&after)));
    }
}
