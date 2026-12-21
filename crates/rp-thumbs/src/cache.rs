//! Disk-backed LRU thumbnail cache with atomic writes and configurable byte budget.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use thiserror::Error;

/// Errors raised by thumbnail caching or decoding.
#[derive(Debug, Error)]
pub enum ThumbError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("image decode error: {0}")]
    Decode(String),

    #[error("codec unavailable: {0}")]
    CodecUnavailable(String),

    #[error("cache lock poisoned")]
    LockPoisoned,
}

/// Bumped whenever on-disk thumbnail encoding/decoding changes (e.g. v2 fixes video stride/rotation).
pub const CACHE_VERSION: &str = "v2";

/// Current disk cache usage snapshot.
#[derive(Debug, Clone, Copy, Default)]
pub struct CacheStats {
    pub files: usize,
    pub total_bytes: u64,
    pub max_bytes: u64,
}

#[derive(Debug)]
struct EntryMeta {
    size: u64,
    last_access: u64,
}

#[derive(Debug)]
struct CacheState {
    root: PathBuf,
    max_bytes: u64,
    total_bytes: u64,
    clock: u64,
    entries: HashMap<String, EntryMeta>,
    upgraded: bool,
}

/// Thread-safe on-disk LRU cache storing thumbnails as `<root>/<2-hex>/<hash>.jpg`.
#[derive(Debug, Clone)]
pub struct ThumbCache {
    state: Arc<Mutex<CacheState>>,
}

impl ThumbCache {
    /// Open or create the thumbnail cache directory and index existing files.
    /// Automatically wipes cached thumbnails when [`CACHE_VERSION`] changes.
    pub fn open(cache_root: &Path, max_bytes: u64) -> Result<Self, ThumbError> {
        let thumbs_dir = cache_root.join("thumbs");
        let version_file = cache_root.join("cache_version.txt");
        let existing_version = fs::read_to_string(&version_file).ok();
        let upgraded = existing_version
            .as_deref()
            .map(str::trim)
            .map(|v| v != CACHE_VERSION)
            .unwrap_or(true);
        if upgraded {
            if thumbs_dir.exists() {
                let _ = fs::remove_dir_all(&thumbs_dir);
            }
            fs::create_dir_all(cache_root)?;
            let _ = fs::write(&version_file, CACHE_VERSION);
        }
        fs::create_dir_all(&thumbs_dir)?;

        let mut entries = HashMap::new();
        let mut total_bytes = 0u64;
        let mut clock = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(1);

        if let Ok(shards) = fs::read_dir(&thumbs_dir) {
            for shard in shards.flatten() {
                if !shard.path().is_dir() {
                    continue;
                }
                let Ok(files) = fs::read_dir(shard.path()) else {
                    continue;
                };
                for file in files.flatten() {
                    let path = file.path();
                    if path.extension().and_then(|s| s.to_str()) != Some("jpg") {
                        continue;
                    }
                    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                        continue;
                    };
                    let Ok(meta) = file.metadata() else {
                        continue;
                    };
                    let size = meta.len();
                    let mtime = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    clock = clock.max(mtime);
                    total_bytes = total_bytes.saturating_add(size);
                    entries.insert(
                        stem.to_string(),
                        EntryMeta {
                            size,
                            last_access: mtime,
                        },
                    );
                }
            }
        }

        let cache = Self {
            state: Arc::new(Mutex::new(CacheState {
                root: thumbs_dir,
                max_bytes,
                total_bytes,
                clock,
                entries,
                upgraded,
            })),
        };
        cache.evict_if_needed()?;
        Ok(cache)
    }

    /// True if this cache directory was cleared because [`CACHE_VERSION`] changed.
    pub fn was_upgraded(&self) -> bool {
        self.state.lock().map(|s| s.upgraded).unwrap_or(false)
    }

    /// Return the path where `key` lives on disk without touching LRU metadata.
    pub fn path_for(&self, key: &str) -> Result<PathBuf, ThumbError> {
        let state = self.state.lock().map_err(|_| ThumbError::LockPoisoned)?;
        Ok(shard_path(&state.root, key))
    }

    /// Read cached JPEG bytes if present and bump the item's LRU timestamp.
    pub fn get(&self, key: &str) -> Result<Option<Vec<u8>>, ThumbError> {
        let path = {
            let mut state = self.state.lock().map_err(|_| ThumbError::LockPoisoned)?;
            if !state.entries.contains_key(key) {
                return Ok(None);
            }
            state.clock = state.clock.saturating_add(1);
            let tick = state.clock;
            if let Some(meta) = state.entries.get_mut(key) {
                meta.last_access = tick;
            }
            shard_path(&state.root, key)
        };

        match fs::read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if let Ok(mut state) = self.state.lock() {
                    if let Some(removed) = state.entries.remove(key) {
                        state.total_bytes = state.total_bytes.saturating_sub(removed.size);
                    }
                }
                Ok(None)
            }
            Err(e) => Err(ThumbError::Io(e)),
        }
    }

    /// Atomically write thumbnail JPEG bytes to disk and evict least-recently-used entries if over budget.
    pub fn put(&self, key: &str, jpeg_bytes: &[u8]) -> Result<(), ThumbError> {
        let root = {
            let state = self.state.lock().map_err(|_| ThumbError::LockPoisoned)?;
            state.root.clone()
        };
        let target = shard_path(&root, key);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = target.with_extension("jpg.tmp");
        fs::write(&tmp, jpeg_bytes)?;
        fs::rename(&tmp, &target)?;

        let new_size = jpeg_bytes.len() as u64;
        let mut state = self.state.lock().map_err(|_| ThumbError::LockPoisoned)?;
        state.clock = state.clock.saturating_add(1);
        let tick = state.clock;
        if let Some(prev) = state.entries.insert(
            key.to_string(),
            EntryMeta {
                size: new_size,
                last_access: tick,
            },
        ) {
            state.total_bytes = state.total_bytes.saturating_sub(prev.size);
        }
        state.total_bytes = state.total_bytes.saturating_add(new_size);
        evict_locked(&mut state);
        Ok(())
    }

    /// Update the maximum byte budget and evict immediately if needed.
    pub fn set_max_bytes(&self, max_bytes: u64) -> Result<(), ThumbError> {
        let mut state = self.state.lock().map_err(|_| ThumbError::LockPoisoned)?;
        state.max_bytes = max_bytes;
        evict_locked(&mut state);
        Ok(())
    }

    /// Run eviction without modifying entries.
    pub fn evict_if_needed(&self) -> Result<(), ThumbError> {
        let mut state = self.state.lock().map_err(|_| ThumbError::LockPoisoned)?;
        evict_locked(&mut state);
        Ok(())
    }

    /// Delete every cached thumbnail on disk.
    pub fn clear(&self) -> Result<(), ThumbError> {
        let mut state = self.state.lock().map_err(|_| ThumbError::LockPoisoned)?;
        if state.root.exists() {
            let _ = fs::remove_dir_all(&state.root);
        }
        fs::create_dir_all(&state.root)?;
        state.entries.clear();
        state.total_bytes = 0;
        Ok(())
    }

    /// Return current file count, total bytes, and configured cap.
    pub fn stats(&self) -> Result<CacheStats, ThumbError> {
        let state = self.state.lock().map_err(|_| ThumbError::LockPoisoned)?;
        Ok(CacheStats {
            files: state.entries.len(),
            total_bytes: state.total_bytes,
            max_bytes: state.max_bytes,
        })
    }
}

fn shard_path(root: &Path, key: &str) -> PathBuf {
    let prefix = if key.len() >= 2 { &key[..2] } else { "00" };
    root.join(prefix).join(format!("{key}.jpg"))
}

fn evict_locked(state: &mut CacheState) {
    if state.total_bytes <= state.max_bytes {
        return;
    }
    let mut ordered: Vec<(String, u64, u64)> = state
        .entries
        .iter()
        .map(|(k, v)| (k.clone(), v.last_access, v.size))
        .collect();
    ordered.sort_by_key(|(_, access, _)| *access);

    for (key, _, size) in ordered {
        if state.total_bytes <= state.max_bytes {
            break;
        }
        let path = shard_path(&state.root, &key);
        let _ = fs::remove_file(path);
        state.entries.remove(&key);
        state.total_bytes = state.total_bytes.saturating_sub(size);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lru_eviction_removes_least_recently_used_first() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = ThumbCache::open(dir.path(), 250).expect("open cache");

        cache.put("aa0001", &[1u8; 100]).expect("put 1");
        cache.put("bb0002", &[2u8; 100]).expect("put 2");
        // Touch aa0001 so bb0002 becomes least recently used.
        assert!(cache.get("aa0001").expect("get 1").is_some());
        cache.put("cc0003", &[3u8; 100]).expect("put 3");

        assert!(cache.get("bb0002").expect("get 2").is_none());
        assert!(cache.get("aa0001").expect("get 1 after").is_some());
        assert!(cache.get("cc0003").expect("get 3").is_some());
        assert!(cache.stats().expect("stats").total_bytes <= 250);
    }

    #[test]
    fn clear_empties_cache() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = ThumbCache::open(dir.path(), 1024).expect("open cache");
        cache.put("dd0004", b"hello").expect("put");
        cache.clear().expect("clear");
        assert_eq!(cache.stats().expect("stats").files, 0);
        assert!(cache.get("dd0004").expect("get").is_none());
    }

    #[test]
    fn version_mismatch_clears_stale_cache() {
        let dir = tempfile::tempdir().expect("tempdir");
        let old = ThumbCache::open(dir.path(), 1024).expect("open 1");
        assert!(old.was_upgraded());
        old.put("ee0005", b"stale").expect("put stale");
        drop(old);

        let same = ThumbCache::open(dir.path(), 1024).expect("open same");
        assert!(!same.was_upgraded());
        assert!(same.get("ee0005").expect("kept").is_some());
        drop(same);

        fs::write(dir.path().join("cache_version.txt"), "v1").expect("downgrade");
        let bumped = ThumbCache::open(dir.path(), 1024).expect("open bumped");
        assert!(bumped.was_upgraded());
        assert_eq!(bumped.stats().expect("stats").files, 0);
    }
}
