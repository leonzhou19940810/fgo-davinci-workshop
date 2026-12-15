//! Resource-pack catalog loading and generation-aware read caches.
use crate::commands::resource_storage::ResourceRoot;
use crate::sync_util::MutexExt;
use serde::de::DeserializeOwned;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Once, OnceLock, Weak};
use tauri::Manager;

// Catalog loaders also run on workers without an AppHandle. This immutable
// non-owning reference points to the one Tauri-managed location and generation.
static CATALOG_STATE: OnceLock<Weak<ResourceRoot>> = OnceLock::new();

trait EvictableCatalog: Sync {
    fn evict(&self);
}

static EVICTABLES: OnceLock<Mutex<Vec<&'static dyn EvictableCatalog>>> = OnceLock::new();

pub(crate) fn initialize_catalogs(app: &tauri::AppHandle) {
    let state = app.state::<Arc<ResourceRoot>>();
    let _ = CATALOG_STATE.set(Arc::downgrade(state.inner()));
}

fn resource_snapshot() -> Option<(PathBuf, u64)> {
    Some(CATALOG_STATE.get()?.upgrade()?.snapshot())
}

pub(crate) fn catalog_generation() -> u64 {
    resource_snapshot().map_or(0, |(_, generation)| generation)
}

pub(crate) fn invalidate_catalogs() {
    if let Some(state) = CATALOG_STATE.get().and_then(Weak::upgrade) {
        state.invalidate();
    }
    evict_idle_catalogs();
}

/// Release all cached deserialized JSON catalog tables back to the allocator
/// during idle periods (e.g., sidecar hibernation) or after asset reload.
/// Subsequent accesses transparently reload from disk on demand.
pub(crate) fn evict_idle_catalogs() {
    if let Some(registry) = EVICTABLES.get() {
        let entries: Vec<&'static dyn EvictableCatalog> =
            registry.lock_or_recover().clone();
        for entry in entries {
            entry.evict();
        }
    }
}

pub(super) struct CatalogCache<T> {
    slot: Mutex<Option<(u64, Arc<T>)>>,
    registered: Once,
}

impl<T: Send + Sync + 'static> EvictableCatalog for CatalogCache<T> {
    fn evict(&self) {
        *self.slot.lock_or_recover() = None;
    }
}

impl<T> CatalogCache<T> {
    pub(super) const fn new() -> Self {
        Self {
            slot: Mutex::new(None),
            registered: Once::new(),
        }
    }

    fn get_at(
        &self,
        generation: u64,
        build: impl FnOnce() -> Result<T, String>,
    ) -> Result<Arc<T>, String> {
        let mut cache = self.slot.lock_or_recover();
        if let Some((cached_generation, data)) = cache.as_ref() {
            if *cached_generation == generation {
                return Ok(Arc::clone(data));
            }
        }
        let data = Arc::new(build()?);
        *cache = Some((generation, Arc::clone(&data)));
        Ok(data)
    }
}

impl<T: Send + Sync + 'static> CatalogCache<T> {
    fn ensure_registered(&'static self) {
        self.ensure_registered_with(|| {});
    }

    fn ensure_registered_with(&'static self, before_push: impl FnOnce()) {
        self.registered.call_once(|| {
            before_push();
            EVICTABLES
                .get_or_init(|| Mutex::new(Vec::new()))
                .lock_or_recover()
                .push(self);
        });
    }

    pub(super) fn get_or_init(&'static self, build: impl Fn() -> T) -> Arc<T> {
        self.get_or_try_init(|| Ok(build()))
            .expect("infallible catalog cache")
    }

    pub(super) fn get_or_try_init(
        &'static self,
        build: impl Fn() -> Result<T, String>,
    ) -> Result<Arc<T>, String> {
        self.ensure_registered();
        // Retry if the same snapshot was invalidated during a nested load.
        loop {
            let generation = catalog_generation();
            let data = self.get_at(generation, &build);
            if generation == catalog_generation() {
                return data;
            }
        }
    }
}

pub(super) fn catalog_json<T: DeserializeOwned>(name: &str) -> Result<T, String> {
    let root = catalogs_root()?;
    catalog_json_at(&root, name)
}

fn catalogs_root() -> Result<PathBuf, String> {
    if let Some((root, _)) = resource_snapshot() {
        return Ok(root.join("assets/catalogs"));
    }
    // Offline unit tests read explicit snapshots; production requires installed assets.
    #[cfg(test)]
    {
        Ok(std::env::var_os("MASH_TEST_ASSET_ROOT")
            .or_else(|| std::env::var_os("MASH_BOND_ASSETS"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures"))
            .join("catalogs"))
    }
    #[cfg(not(test))]
    {
        Err("资源目录尚未初始化".to_string())
    }
}

fn catalog_json_at<T: DeserializeOwned>(root: &Path, name: &str) -> Result<T, String> {
    let path = root.join(name);
    let raw = std::fs::read_to_string(&path).map_err(|error| {
        format!(
            "读取汇总资源失败 ({}): {error}，请重新下载资源包",
            path.display()
        )
    })?;
    serde_json::from_str(&raw).map_err(|error| {
        format!(
            "解析汇总资源失败 ({}): {error}，请重新下载资源包",
            path.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogs_require_installed_valid_files_without_a_bundled_fallback() {
        let temp = tempfile::tempdir().unwrap();
        for name in [
            "servants.json",
            "servants_variants.json",
            "servants_variants_cn.json",
            "craft_essences.json",
            "events.json",
            "event_items.json",
        ] {
            let read = || catalog_json_at::<Vec<u32>>(temp.path(), name);
            let error = read().unwrap_err();
            assert!(error.contains(name));
            assert!(error.contains("重新下载资源包"));
            std::fs::write(temp.path().join(name), "[19]").unwrap();
            assert_eq!(read().unwrap(), vec![19]);
            for invalid in ["invalid", "{}"] {
                std::fs::write(temp.path().join(name), invalid).unwrap();
                assert!(read().unwrap_err().contains("解析汇总资源失败"));
            }
        }
    }

    #[test]
    fn cache_refreshes_after_install_and_retries_failed_loads() {
        let cache = CatalogCache::new();
        assert!(cache.get_at(0, || Err("missing file".into())).is_err());
        let old = cache.get_at(0, || Ok(vec![19])).unwrap();
        assert!(Arc::ptr_eq(
            &old,
            &cache.get_at(0, || panic!("cache miss")).unwrap()
        ));
        assert!(cache.get_at(1, || Err("invalid file".into())).is_err());
        let new = cache.get_at(1, || Ok(vec![20])).unwrap();
        assert_eq!(*old, vec![19]);
        assert_eq!(*new, vec![20]);
    }

    #[test]
    fn idle_eviction_releases_cached_arc_and_reloads_cleanly_on_next_access() {
        static TEST_CACHE: CatalogCache<Vec<u32>> = CatalogCache::new();
        let first = TEST_CACHE.get_or_init(|| vec![1, 2, 3]);
        let weak = Arc::downgrade(&first);
        assert!(weak.upgrade().is_some());
        drop(first);
        // Still held inside TEST_CACHE until idle eviction runs.
        assert!(weak.upgrade().is_some());

        evict_idle_catalogs();
        assert!(weak.upgrade().is_none(), "evict_idle_catalogs must release Arc<T>");

        // Subsequent access transparently reloads.
        let reloaded = TEST_CACHE.get_or_init(|| vec![4, 5]);
        assert_eq!(*reloaded, vec![4, 5]);
    }

    #[test]
    fn concurrent_first_access_waits_for_eviction_registration_before_populating_slot() {
        use std::sync::Barrier;
        use std::thread;

        static CONCURRENT_CACHE: CatalogCache<Vec<u32>> = CatalogCache::new();
        let entered_register = Arc::new(Barrier::new(2));
        let release_register = Arc::new(Barrier::new(2));

        let t1_enter = Arc::clone(&entered_register);
        let t1_release = Arc::clone(&release_register);
        let first = thread::spawn(move || {
            CONCURRENT_CACHE.ensure_registered_with(|| {
                t1_enter.wait();
                t1_release.wait();
            });
            CONCURRENT_CACHE.get_or_init(|| vec![10, 20])
        });

        // Wait until thread 1 is inside Once::call_once before the registry push.
        entered_register.wait();
        let second_started = Arc::new(Barrier::new(2));
        let t2_started = Arc::clone(&second_started);
        let second = thread::spawn(move || {
            t2_started.wait();
            CONCURRENT_CACHE.get_or_init(|| vec![30, 40])
        });
        second_started.wait();
        // Give thread 2 a moment to hit `Once::call_once` and confirm it cannot
        // populate the cache ahead of registration.
        thread::sleep(std::time::Duration::from_millis(10));
        assert!(CONCURRENT_CACHE.slot.lock_or_recover().is_none());

        release_register.wait();
        let v1 = first.join().unwrap();
        let v2 = second.join().unwrap();
        assert!(Arc::ptr_eq(&v1, &v2));
        let weak = Arc::downgrade(&v1);
        drop(v1);
        drop(v2);

        evict_idle_catalogs();
        assert!(
            weak.upgrade().is_none(),
            "concurrent first access must never bypass eviction registration"
        );
    }
}
