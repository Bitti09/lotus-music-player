//! Configurable raw disk cache + bounded in-memory LRU cache for loaded tracks.
//!
//! Only untouched original stream bytes (`.ogg` / `.opus` / `.wav`) are stored on disk
//! (no re-encoding). Decoded `f32` playback buffers stay strictly in memory up to
//! `max_ram_tracks`.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;

use crate::loader::LoadedTrack;

/// User-configurable stem cache settings.
#[derive(Clone, Debug)]
pub struct StemCacheConfig {
    /// Enable saving/loading untouched original stem bytes on disk.
    pub disk_enabled: bool,
    /// Directory where cached raw stem files are stored.
    pub disk_dir: PathBuf,
    /// Maximum number of decoded tracks kept in RAM for instant switching (`0` disables RAM cache).
    pub max_ram_tracks: usize,
}

impl Default for StemCacheConfig {
    fn default() -> Self {
        Self {
            disk_enabled: true,
            disk_dir: PathBuf::from(".lotus-music-cache").join("stems"),
            max_ram_tracks: 4,
        }
    }
}

/// Thread-safe handle combining an in-memory LRU track cache and optional raw disk cache.
#[derive(Clone)]
pub struct StemCache {
    inner: Arc<Mutex<StemCacheInner>>,
}

struct StemCacheInner {
    config: StemCacheConfig,
    ram_lru: VecDeque<(String, Arc<LoadedTrack>)>,
}

fn hash_key(s: &str) -> u64 {
    let mut h = 0xCBF2_9CE4_8422_2325u64;
    for &b in s.as_bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}

impl StemCache {
    pub fn new(config: StemCacheConfig) -> Self {
        Self {
            inner: Arc::new(Mutex::new(StemCacheInner {
                config,
                ram_lru: VecDeque::new(),
            })),
        }
    }

    pub fn config(&self) -> StemCacheConfig {
        self.inner.lock().config.clone()
    }

    pub fn set_config(&self, config: StemCacheConfig) {
        let mut inner = self.inner.lock();
        let max_ram = config.max_ram_tracks;
        inner.config = config;
        while inner.ram_lru.len() > max_ram {
            inner.ram_lru.pop_front();
        }
    }

    /// Looks up a previously decoded track in RAM, promoting it to most-recently-used.
    pub fn get_ram(&self, track_key: &str) -> Option<Arc<LoadedTrack>> {
        let mut inner = self.inner.lock();
        let pos = inner.ram_lru.iter().position(|(k, _)| k == track_key)?;
        let item = inner.ram_lru.remove(pos)?;
        let track = Arc::clone(&item.1);
        inner.ram_lru.push_back(item);
        Some(track)
    }

    /// Inserts a decoded track into the bounded RAM LRU cache.
    pub fn put_ram(&self, track_key: String, track: Arc<LoadedTrack>) {
        let mut inner = self.inner.lock();
        if inner.config.max_ram_tracks == 0 {
            inner.ram_lru.clear();
            return;
        }
        if let Some(pos) = inner.ram_lru.iter().position(|(k, _)| k == &track_key) {
            inner.ram_lru.remove(pos);
        }
        while inner.ram_lru.len() >= inner.config.max_ram_tracks {
            inner.ram_lru.pop_front();
        }
        inner.ram_lru.push_back((track_key, track));
    }

    fn disk_path_for(dir: &Path, stem_cache_path: &str, raw_filename: &str) -> PathBuf {
        let h = hash_key(stem_cache_path);
        let safe_name = raw_filename
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(raw_filename);
        dir.join(format!("{h:016x}_{safe_name}"))
    }

    /// Tries to read untouched raw stem bytes from disk cache (matching `expected_len` if known).
    pub fn read_raw_disk(&self, stem_cache_path: &str, raw_filename: &str, expected_len: usize) -> Option<Vec<u8>> {
        let cfg = self.config();
        if !cfg.disk_enabled {
            return None;
        }
        let path = Self::disk_path_for(&cfg.disk_dir, stem_cache_path, raw_filename);
        let bytes = std::fs::read(&path).ok()?;
        if expected_len > 0 && bytes.len() != expected_len {
            return None;
        }
        Some(bytes)
    }

    /// Saves untouched raw stem bytes to disk cache atomically.
    pub fn write_raw_disk(&self, stem_cache_path: &str, raw_filename: &str, bytes: &[u8]) {
        let cfg = self.config();
        if !cfg.disk_enabled {
            return;
        }
        if std::fs::create_dir_all(&cfg.disk_dir).is_err() {
            return;
        }
        let path = Self::disk_path_for(&cfg.disk_dir, stem_cache_path, raw_filename);
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, bytes).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }

    /// Returns `(ram_track_count, ram_max, disk_file_count, disk_bytes)`.
    pub fn stats(&self) -> (usize, usize, usize, u64) {
        let inner = self.inner.lock();
        let ram_count = inner.ram_lru.len();
        let ram_max = inner.config.max_ram_tracks;
        let disk_dir = inner.config.disk_dir.clone();
        drop(inner);

        let (mut files, mut bytes) = (0usize, 0u64);
        if let Ok(rd) = std::fs::read_dir(&disk_dir) {
            for entry in rd.flatten() {
                if let Ok(meta) = entry.metadata() {
                    if meta.is_file() {
                        files += 1;
                        bytes += meta.len();
                    }
                }
            }
        }
        (ram_count, ram_max, files, bytes)
    }

    /// Clears both the RAM track cache and the raw disk stem cache directory.
    pub fn clear_all(&self) {
        let disk_dir = {
            let mut inner = self.inner.lock();
            inner.ram_lru.clear();
            inner.config.disk_dir.clone()
        };
        let _ = std::fs::remove_dir_all(&disk_dir);
    }
}
