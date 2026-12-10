use onlinerpg_shared::pathfinding::PassabilityCache;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex, RwLock, RwLockReadGuard, RwLockWriteGuard, Weak};

/// Fences sit apart from the main cache: players walk through them, so only
/// `with_fences` (monster movement, melee lines) sees them.
#[derive(Default)]
pub(super) struct PassabilityStore {
    base: RwLock<Arc<PassabilityCache>>,
    fences: RwLock<Arc<PassabilityCache>>,
    fenced: Mutex<Option<Fenced>>,
}

struct Fenced {
    base: Weak<PassabilityCache>,
    fences: Weak<PassabilityCache>,
    merged: Arc<PassabilityCache>,
}

pub(super) struct Read<'a>(RwLockReadGuard<'a, Arc<PassabilityCache>>);

pub(super) struct Write<'a>(RwLockWriteGuard<'a, Arc<PassabilityCache>>);

#[cfg(test)]
impl Read<'_> {
    pub(super) fn token(&self) -> Weak<PassabilityCache> {
        Arc::downgrade(&self.0)
    }
}

impl PassabilityStore {
    pub(super) fn read(&self) -> Read<'_> {
        Read(self.base.read().unwrap_or_else(|e| e.into_inner()))
    }

    pub(super) fn write(&self) -> Write<'_> {
        Write(self.base.write().unwrap_or_else(|e| e.into_inner()))
    }

    pub(super) fn write_fences(&self) -> Write<'_> {
        Write(self.fences.write().unwrap_or_else(|e| e.into_inner()))
    }

    /// The main cache plus fences, rebuilt only after either changed.
    pub(super) fn with_fences(&self) -> Arc<PassabilityCache> {
        let base = self.snapshot();
        let fences = Arc::clone(&self.fences.read().unwrap_or_else(|e| e.into_inner()));
        if fences.is_empty() {
            return base;
        }
        let mut fenced = self.fenced.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(current) = fenced.as_ref() {
            if Weak::ptr_eq(&current.base, &Arc::downgrade(&base))
                && Weak::ptr_eq(&current.fences, &Arc::downgrade(&fences))
            {
                return Arc::clone(&current.merged);
            }
        }
        let mut merged = (*base).clone();
        merged.extend(fences.iter().map(|(key, rp)| (key.clone(), rp.clone())));
        let merged = Arc::new(merged);
        *fenced = Some(Fenced {
            base: Arc::downgrade(&base),
            fences: Arc::downgrade(&fences),
            merged: Arc::clone(&merged),
        });
        merged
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
        &self.0
    }
}

impl DerefMut for Write<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        Arc::make_mut(&mut self.0)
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
    fn fences_reach_only_the_merged_view_and_rebuild_on_change() {
        use onlinerpg_shared::fence::{sync_passability, Fence, FenceAxis, FenceEdge};
        let store = PassabilityStore::default();
        assert!(Arc::ptr_eq(&store.snapshot(), &store.with_fences()));
        let edge = FenceEdge {
            x: 0,
            z: 0,
            axis: FenceAxis::X,
        };
        let fences = [Fence {
            edge,
            y: 0.0,
            owner_id: 1,
        }];
        sync_passability(&mut store.write_fences(), &edge.cache_key(), &fences);
        assert!(store.read().is_empty());
        let merged = store.with_fences();
        assert!(merged.contains_key(&edge.cache_key()));
        assert!(Arc::ptr_eq(&merged, &store.with_fences()));
        drop(merged);
        sync_passability(&mut store.write_fences(), &edge.cache_key(), &[]);
        assert!(store.with_fences().is_empty());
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
