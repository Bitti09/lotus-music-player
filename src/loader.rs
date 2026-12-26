//! Loads `Packages.bin` + `H/B/F.Misc` via `lotus-lib` and decodes stems
//! in memory **without re-encoding** the original audio streams.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{anyhow, Context, Result};
use lewton::inside_ogg::OggStreamReader;
use lotus_lib::cache_pair::{CachePair, CachePairReader};
use lotus_lib::package::{Package, PackageCollection, PackageType};
use lotus_lib::packages_bin::PackagesBin;
use lotus_utils_audio::{Audio, SoundBank};

use serde::{Deserialize, Serialize};

use crate::ee_parse::{MultiTrackMusic, MusicSequencer, TransitionDef};

const INDEX_CACHE_VERSION: u32 = 2;
const INDEX_CACHE_DIR: &str = ".lotus-music-cache";
const INDEX_CACHE_FILE: &str = "index_v2.json";

#[derive(Clone, Debug, Serialize, Deserialize)]
struct DiskIndexCache {
    version: u32,
    cache_dir: String,
    fingerprint: String,
    entries: Vec<CatalogEntry>,
    sequencers: BTreeMap<String, MusicSequencer>,
    multi_tracks: BTreeMap<String, MultiTrackMusic>,
}

fn fnv1a_update(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
    }
    hash
}

/// Computes a fast deterministic FNV-1a 64-bit fingerprint over `H.Misc.toc` contents
/// plus file sizes and modification times of `H/B/F.Misc.{toc,cache}`.
fn compute_cache_fingerprint(cache_dir: &Path) -> Result<String> {
    let mut hash = 0xCBF2_9CE4_8422_2325u64;
    for name in [
        "H.Misc.toc",
        "H.Misc.cache",
        "B.Misc.toc",
        "B.Misc.cache",
        "F.Misc.toc",
        "F.Misc.cache",
    ] {
        let p = cache_dir.join(name);
        hash = fnv1a_update(hash, name.as_bytes());
        if let Ok(meta) = std::fs::metadata(&p) {
            hash = fnv1a_update(hash, &meta.len().to_le_bytes());
            if let Ok(mtime) = meta.modified() {
                if let Ok(dur) = mtime.duration_since(std::time::UNIX_EPOCH) {
                    hash = fnv1a_update(hash, &dur.as_secs().to_le_bytes());
                }
            }
        }
    }
    // Hash full H.Misc.toc bytes so even same-size/same-mtime edits are caught.
    let h_toc = std::fs::read(cache_dir.join("H.Misc.toc"))
        .with_context(|| format!("reading H.Misc.toc for fingerprint in {}", cache_dir.display()))?;
    hash = fnv1a_update(hash, &h_toc);
    Ok(format!("{hash:016x}"))
}

fn index_cache_path() -> PathBuf {
    PathBuf::from(INDEX_CACHE_DIR).join(INDEX_CACHE_FILE)
}

fn try_load_index_cache(cache_dir: &Path, fingerprint: &str) -> Option<DiskIndexCache> {
    let bytes = std::fs::read(index_cache_path()).ok()?;
    let cached: DiskIndexCache = serde_json::from_slice(&bytes).ok()?;
    if cached.version != INDEX_CACHE_VERSION {
        return None;
    }
    if cached.fingerprint != fingerprint {
        return None;
    }
    if !cached
        .cache_dir
        .eq_ignore_ascii_case(&cache_dir.to_string_lossy())
    {
        return None;
    }
    Some(cached)
}

fn save_index_cache(cache_dir: &Path, fingerprint: &str, catalog: &CacheCatalog) {
    let path = index_cache_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let payload = DiskIndexCache {
        version: INDEX_CACHE_VERSION,
        cache_dir: cache_dir.to_string_lossy().to_string(),
        fingerprint: fingerprint.to_string(),
        entries: catalog.entries.clone(),
        sequencers: catalog.sequencers.clone(),
        multi_tracks: catalog.multi_tracks.clone(),
    };
    if let Ok(json) = serde_json::to_vec(&payload) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

/// Distinguishes sequencers, multi-track mixes, and single-track audio files in the library.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntryKind {
    Sequencer,
    MultiTrack,
    SingleTrack,
}

/// Lightweight entry shown in the track browser.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub path: String,
    pub display_name: String,
    pub parent: String,
    pub kind: EntryKind,
    pub is_sequencer: bool,
    pub multi_track_path: Option<String>,
}

/// Decoded stem ready for synchronized playback + untouched raw original bytes.
#[derive(Clone)]
pub struct LoadedStem {
    pub name: String,
    pub cache_path: String,
    pub raw_filename: String,
    /// Original untouched `.ogg` / `.opus` / `.wav` stream bytes (no re-encoding).
    pub raw_bytes: Vec<u8>,
    pub sample_rate: u32,
    pub channels: u16,
    /// Interleaved `f32` PCM samples normalized to `[-1.0, 1.0]` (for playback only).
    pub samples: Vec<f32>,
    pub base_volume: f32,
    pub bank_gain_db: Option<(f32, f32)>,
}

impl LoadedStem {
    pub fn duration_secs(&self) -> f32 {
        if self.sample_rate == 0 || self.channels == 0 {
            return 0.0;
        }
        self.samples.len() as f32 / (self.sample_rate as f32 * self.channels as f32)
    }

    pub fn format_label(&self) -> &'static str {
        if self.raw_filename.ends_with(".ogg") {
            "Ogg Vorbis"
        } else if self.raw_filename.ends_with(".opus") {
            "Ogg Opus"
        } else if self.raw_filename.ends_with(".xwma") {
            "xWMA"
        } else {
            "WAV/PCM"
        }
    }
}

/// Complete loaded dynamic music package for one track/sequencer.
#[derive(Clone)]
pub struct LoadedTrack {
    pub title: String,
    pub sequencer: Option<MusicSequencer>,
    pub multi_track: MultiTrackMusic,
    pub stems: Vec<LoadedStem>,
    pub sample_rate: u32,
    pub channels: u16,
    pub loop_frames: usize,
}

/// Opened Warframe/Soulframe `Cache.Windows` catalog.
#[derive(Clone)]
pub struct CacheCatalog {
    package: Arc<parking_lot::Mutex<Package<CachePairReader>>>,
    pub entries: Vec<CatalogEntry>,
    pub sequencers: BTreeMap<String, MusicSequencer>,
    pub multi_tracks: BTreeMap<String, MultiTrackMusic>,
    pub cache_status: String,
}

impl CacheCatalog {
    /// Opens `H/B/F.Misc` inside `cache_dir` and loads the music index from disk cache
    /// when the content fingerprint matches; otherwise rebuilds from `Packages.bin`.
    pub fn open_with_progress<F>(cache_dir: &Path, mut on_progress: F) -> Result<Self>
    where
        F: FnMut(f32, String),
    {
        on_progress(0.05, "Computing cache fingerprint (FNV-1a)...".to_string());
        let fingerprint = compute_cache_fingerprint(cache_dir)?;

        on_progress(0.15, "Opening Cache.Windows...".to_string());
        let mut collection = PackageCollection::<CachePairReader>::new(cache_dir, true)
            .with_context(|| format!("opening Cache.Windows in {}", cache_dir.display()))?;
        let mut package = collection
            .take("Misc")
            .ok_or_else(|| anyhow!("Misc package trio not found in {}", cache_dir.display()))?;

        if let Some(h) = package.borrow_mut(PackageType::H) {
            on_progress(0.25, "Reading H.Misc.toc...".to_string());
            h.read_toc()
                .with_context(|| format!("reading H.Misc.toc in {}", cache_dir.display()))?;
        } else {
            return Err(anyhow!("H.Misc not found in {}", cache_dir.display()));
        }
        if let Some(b) = package.borrow_mut(PackageType::B) {
            on_progress(0.40, "Reading B.Misc.toc...".to_string());
            b.read_toc().context("reading B.Misc.toc")?;
        }
        if let Some(f) = package.borrow_mut(PackageType::F) {
            on_progress(0.55, "Reading F.Misc.toc...".to_string());
            f.read_toc().context("reading F.Misc.toc")?;
        }

        // Fast path: reuse verified on-disk index cache if fingerprint matches.
        if let Some(cached) = try_load_index_cache(cache_dir, &fingerprint) {
            on_progress(1.0, format!("Loaded {} tracks (cache hit {fingerprint})", cached.entries.len()));
            return Ok(Self {
                package: Arc::new(parking_lot::Mutex::new(package)),
                entries: cached.entries,
                sequencers: cached.sequencers,
                multi_tracks: cached.multi_tracks,
                cache_status: format!("index cache hit ({})", &fingerprint[..8]),
            });
        }

        on_progress(0.65, "Cache changed/missing — extracting Packages.bin...".to_string());
        let h_ref = package
            .borrow(PackageType::H)
            .ok_or_else(|| anyhow!("H.Misc not loaded"))?;
        let pkg_node = h_ref
            .files()
            .iter()
            .find(|f| f.raw_name().eq_ignore_ascii_case("Packages.bin") && !f.is_deleted())
            .cloned()
            .ok_or_else(|| anyhow!("Active Packages.bin not found in H.Misc.toc"))?;
        let pkg_bytes = h_ref
            .decompress_data(pkg_node)
            .context("decompressing Packages.bin")?;
        on_progress(0.75, "Parsing Packages.bin...".to_string());
        let packages_bin = PackagesBin::parse(&pkg_bytes).context("parsing Packages.bin")?;

        on_progress(0.88, "Indexing dynamic music sequencers...".to_string());

        let mut zstd = packages_bin.zstd_decoder().context("initializing ruzstd decoder")?;
        let mut multi_tracks = BTreeMap::new();
        let mut sequencers = BTreeMap::new();

        // First pass: collect MultiTrackMusic and MusicSequencer entities.
        for (path, entity) in &packages_bin.entities {
            if !entity.has_attributes {
                continue;
            }
            let is_mtm = entity.parent.ends_with("/MultiTrackMusic")
                || path.ends_with("MultiTrackMusic");
            let is_seq = entity.parent.ends_with("MusicSequencer")
                || path.ends_with("MusicSequencer");
            if !is_mtm && !is_seq {
                continue;
            }
            let raw_text = if entity.is_compressed {
                zstd.decompress(&entity.attribute_data, entity.decompressed_len)
                    .ok()
                    .and_then(|b| String::from_utf8(b).ok())
            } else {
                String::from_utf8(entity.attribute_data.clone()).ok()
            };
            let Some(text) = raw_text else {
                continue;
            };
            if is_mtm && text.contains("Tracks={") {
                multi_tracks.insert(path.clone(), MultiTrackMusic::parse(path.clone(), &text));
            } else if is_seq && text.contains("MusicQueries={") {
                sequencers.insert(
                    path.clone(),
                    MusicSequencer::parse(path.clone(), entity.parent.clone(), &text),
                );
            }
        }

        // Second pass: inherit TransitionArray from parent sequencer chain when empty.
        let inherited_transitions: BTreeMap<String, Vec<TransitionDef>> = sequencers
            .iter()
            .filter(|(_, s)| s.transitions.is_empty())
            .filter_map(|(path, s)| {
                let mut cur = s.parent.clone();
                for _ in 0..6 {
                    if let Some(p) = sequencers.get(&cur) {
                        if !p.transitions.is_empty() {
                            return Some((path.clone(), p.transitions.clone()));
                        }
                        cur = p.parent.clone();
                    } else if let Some(ent) = packages_bin.get(&cur) {
                        if ent.has_attributes {
                            let raw = if ent.is_compressed {
                                zstd.decompress(&ent.attribute_data, ent.decompressed_len)
                                    .ok()
                                    .and_then(|b| String::from_utf8(b).ok())
                            } else {
                                String::from_utf8(ent.attribute_data.clone()).ok()
                            };
                            if let Some(text) = raw {
                                let p = MusicSequencer::parse(cur.clone(), ent.parent.clone(), &text);
                                if !p.transitions.is_empty() {
                                    return Some((path.clone(), p.transitions));
                                }
                            }
                        }
                        cur = ent.parent.clone();
                    } else {
                        break;
                    }
                }
                None
            })
            .collect();

        for (path, transitions) in inherited_transitions {
            if let Some(seq) = sequencers.get_mut(&path) {
                seq.transitions = transitions;
            }
        }

        let mut entries = Vec::new();
        for (path, seq) in &sequencers {
            let folder = parent_dir(path);
            let mtm_ref = seq
                .queries
                .iter()
                .map(|q| q.multi_track_music.as_str())
                .find(|m| !m.is_empty())
                .map(|name| {
                    if name.starts_with('/') {
                        name.to_string()
                    } else {
                        format!("{folder}{name}")
                    }
                });
            // Only list sequencers whose MultiTrackMusic we can resolve.
            if let Some(ref mtm_path) = mtm_ref {
                if !multi_tracks.contains_key(mtm_path) {
                    continue;
                }
            } else {
                continue;
            }
            entries.push(CatalogEntry {
                path: path.clone(),
                display_name: short_name(path),
                parent: seq.parent.clone(),
                kind: EntryKind::Sequencer,
                is_sequencer: true,
                multi_track_path: mtm_ref,
            });
        }

        for path in multi_tracks.keys() {
            entries.push(CatalogEntry {
                path: path.clone(),
                display_name: short_name(path),
                parent: packages_bin
                    .parent_of(path)
                    .unwrap_or("/EE/Types/Engine/MultiTrackMusic")
                    .to_string(),
                kind: EntryKind::MultiTrack,
                is_sequencer: false,
                multi_track_path: Some(path.clone()),
            });
        }

        // Index ALL single-track .wav files under /Lotus/Music/ (and any /music/ path)
        // so no music file (e.g. CitrinesLastWish, FnF, Isleweaver, LisetJukebox, Cinematics) is hidden.
        if let Some(h_ref) = package.borrow(PackageType::H) {
            for node in h_ref.files() {
                if node.is_deleted() {
                    continue;
                }
                let raw_name = node.raw_name();
                if !raw_name.to_ascii_lowercase().ends_with(".wav") {
                    continue;
                }
                let path_str = node.path().to_string_lossy().to_string();
                let low = path_str.to_ascii_lowercase();
                if !low.contains("/music/") {
                    continue;
                }
                let stem_name = raw_name
                    .rsplit_once('.')
                    .map(|(s, _)| s)
                    .unwrap_or(&raw_name)
                    .to_string();
                entries.push(CatalogEntry {
                    path: path_str,
                    display_name: stem_name,
                    parent: "Single-track audio (H.Misc)".to_string(),
                    kind: EntryKind::SingleTrack,
                    is_sequencer: false,
                    multi_track_path: None,
                });
            }
        }

        entries.sort_by(|a, b| {
            let rank = |k: EntryKind| match k {
                EntryKind::Sequencer => 0u8,
                EntryKind::MultiTrack => 1u8,
                EntryKind::SingleTrack => 2u8,
            };
            rank(a.kind)
                .cmp(&rank(b.kind))
                .then_with(|| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()))
        });

        let catalog = Self {
            package: Arc::new(parking_lot::Mutex::new(package)),
            entries,
            sequencers,
            multi_tracks,
            cache_status: format!("index rebuilt ({})", &fingerprint[..8]),
        };
        on_progress(0.95, "Saving index cache to disk...".to_string());
        save_index_cache(cache_dir, &fingerprint, &catalog);
        Ok(catalog)
    }

    /// Resolves a `MusicQuery.multi_track_music` reference relative to `seq_path`.
    pub fn resolve_mtm_path(seq_path: &str, mtm_ref: &str) -> String {
        if mtm_ref.starts_with('/') {
            mtm_ref.to_string()
        } else {
            format!("{}{}", parent_dir(seq_path), mtm_ref)
        }
    }

    /// Loads and decodes all stems of `entry` into memory without re-encoding,
    /// using the configurable `stem_cache` (RAM LRU + raw disk cache) when available.
    pub fn load_track_with_progress<F>(
        &self,
        entry: &CatalogEntry,
        stem_cache: Option<&crate::stem_cache::StemCache>,
        on_progress: F,
    ) -> Result<LoadedTrack>
    where
        F: FnMut(f32, String),
    {
        if entry.kind == EntryKind::SingleTrack {
            return self.load_single_track_with_progress(entry, stem_cache, on_progress);
        }
        let sequencer = if entry.is_sequencer {
            self.sequencers.get(&entry.path).cloned()
        } else {
            None
        };
        let mtm_path = entry
            .multi_track_path
            .as_deref()
            .ok_or_else(|| anyhow!("No MultiTrackMusic linked to {}", entry.path))?;
        self.load_multi_track_with_progress(
            mtm_path,
            &entry.display_name,
            sequencer,
            stem_cache,
            on_progress,
        )
    }

    /// Loads a single `.wav` music file directly from `H/B/F.Misc` (with RAM LRU + disk raw cache).
    pub fn load_single_track_with_progress<F>(
        &self,
        entry: &CatalogEntry,
        stem_cache: Option<&crate::stem_cache::StemCache>,
        mut on_progress: F,
    ) -> Result<LoadedTrack>
    where
        F: FnMut(f32, String),
    {
        let cache_key = format!("trk::{}", entry.path);
        if let Some(cache) = stem_cache {
            if let Some(cached) = cache.get_ram(&cache_key) {
                on_progress(1.0, format!("Instant RAM cache hit: {}", entry.display_name));
                return Ok((*cached).clone());
            }
        }

        let package = self.package.lock();
        let h_cache = package
            .borrow(PackageType::H)
            .ok_or_else(|| anyhow!("H.Misc missing"))?;
        let node = h_cache
            .get_file_node(&entry.path)
            .ok_or_else(|| anyhow!("Track not found in H.Misc: {}", entry.path))?;
        let node_path_str = node.path().to_string_lossy().to_string();

        let bank_gain_db = SoundBank::companion_path_for_wav(&node_path_str)
            .and_then(|bp| h_cache.get_file_node(&bp))
            .and_then(|bn| h_cache.decompress_data(bn).ok())
            .and_then(|bytes| SoundBank::try_from_bytes(&bytes).ok())
            .and_then(|bank| bank.bank_defaults.gain.map(|g| (g.min, g.max)));

        let stem_base = entry.display_name.trim_end_matches(".wav");
        let cached_raw = stem_cache.and_then(|sc| {
            for ext in [".opus", ".ogg", ".wav"] {
                let candidate = format!("{stem_base}{ext}");
                if let Some(bytes) = sc.read_raw_disk(&node_path_str, &candidate, 0) {
                    return Some((bytes, candidate));
                }
            }
            None
        });

        let (raw_bytes, raw_filename) = match cached_raw {
            Some(pair) => {
                on_progress(0.35, format!("Disk cache hit (decoding): {}...", entry.display_name));
                pair
            }
            None => {
                on_progress(0.25, format!("Extracting from cache: {}...", entry.display_name));
                let (bytes, filename) = package
                    .decompress_audio(&node)
                    .with_context(|| format!("extracting {}", node.path().display()))?;
                if let Some(sc) = stem_cache {
                    sc.write_raw_disk(&node_path_str, &filename, &bytes);
                }
                (bytes, filename)
            }
        };

        let (samples, sr, ch) = decode_in_memory(&raw_bytes, &raw_filename)
            .with_context(|| format!("decoding {} ({raw_filename})", node.path().display()))?;
        let loop_frames = samples.len() / ch.max(1) as usize;

        let stem = LoadedStem {
            name: entry.display_name.clone(),
            cache_path: node_path_str,
            raw_filename,
            raw_bytes,
            sample_rate: sr,
            channels: ch,
            samples,
            base_volume: 1.0,
            bank_gain_db,
        };
        let multi_track = MultiTrackMusic {
            path: entry.path.clone(),
            tracks: vec![crate::ee_parse::TrackStemDef {
                name: entry.display_name.clone(),
                volume: 1.0,
            }],
            fader_presets: Vec::new(),
            start_time_pick_method: String::new(),
        };
        let track = LoadedTrack {
            title: entry.display_name.clone(),
            sequencer: None,
            multi_track,
            stems: vec![stem],
            sample_rate: sr,
            channels: ch.max(1),
            loop_frames,
        };
        if let Some(cache) = stem_cache {
            cache.put_ram(cache_key, Arc::new(track.clone()));
        }
        on_progress(1.0, format!("Ready: {}", entry.display_name));
        Ok(track)
    }

    /// Loads a specific `MultiTrackMusic` path (used both for direct track selection
    /// and when a `MusicSequencer` state switches to a different `MultiTrackMusic`).
    pub fn load_multi_track_with_progress<F>(
        &self,
        mtm_path: &str,
        fallback_title: &str,
        sequencer: Option<MusicSequencer>,
        stem_cache: Option<&crate::stem_cache::StemCache>,
        mut on_progress: F,
    ) -> Result<LoadedTrack>
    where
        F: FnMut(f32, String),
    {
        let cache_key = format!("mtm::{mtm_path}");
        // Instant RAM LRU cache hit
        if let Some(cache) = stem_cache {
            if let Some(cached) = cache.get_ram(&cache_key) {
                let mut track = (*cached).clone();
                track.sequencer = sequencer;
                track.title = short_name(mtm_path);
                on_progress(1.0, format!("Instant RAM cache hit: {}", track.title));
                return Ok(track);
            }
        }

        let multi_track = self
            .multi_tracks
            .get(mtm_path)
            .cloned()
            .ok_or_else(|| anyhow!("MultiTrackMusic not found: {mtm_path}"))?;

        let package = self.package.lock();
        let h_cache = package
            .borrow(PackageType::H)
            .ok_or_else(|| anyhow!("H.Misc missing"))?;
        let folder = parent_dir(mtm_path);

        let total_stems = multi_track.tracks.len().max(1);
        let mut stems = Vec::with_capacity(multi_track.tracks.len());
        let mut target_rate = 0u32;
        let mut target_channels = 2u16;

        for (idx, stem_def) in multi_track.tracks.iter().enumerate() {
            on_progress(
                idx as f32 / total_stems as f32,
                format!("Loading stem {}/{total_stems}: {}...", idx + 1, stem_def.name),
            );
            let stem_wav_path = if stem_def.name.starts_with('/') {
                format!("{}.wav", stem_def.name.trim_end_matches(".wav"))
            } else {
                format!("{folder}{}.wav", stem_def.name.trim_end_matches(".wav"))
            };

            let node = h_cache
                .get_file_node(&stem_wav_path)
                .or_else(|| {
                    let needle = format!("{}.wav", stem_def.name.trim_end_matches(".wav"));
                    h_cache
                        .files()
                        .iter()
                        .find(|f| f.raw_name().eq_ignore_ascii_case(&needle))
                        .cloned()
                })
                .ok_or_else(|| anyhow!("Stem not found in H.Misc: {stem_wav_path}"))?;

            let node_path_str = node.path().to_string_lossy().to_string();

            // Optional companion SoundBank metadata.
            let bank_gain_db = SoundBank::companion_path_for_wav(&node_path_str)
                .and_then(|bp| h_cache.get_file_node(&bp))
                .and_then(|bn| h_cache.decompress_data(bn).ok())
                .and_then(|bytes| SoundBank::try_from_bytes(&bytes).ok())
                .and_then(|bank| bank.bank_defaults.gain.map(|g| (g.min, g.max)));

            // Try raw disk cache for .opus / .ogg / .wav before extracting from .cache files.
            let stem_base = stem_def.name.trim_end_matches(".wav");
            let cached_raw = stem_cache.and_then(|sc| {
                for ext in [".opus", ".ogg", ".wav"] {
                    let candidate = format!("{stem_base}{ext}");
                    if let Some(bytes) = sc.read_raw_disk(&node_path_str, &candidate, 0) {
                        return Some((bytes, candidate));
                    }
                }
                None
            });

            let (raw_bytes, raw_filename) = match cached_raw {
                Some(pair) => pair,
                None => {
                    let (bytes, filename) = package
                        .decompress_audio(&node)
                        .with_context(|| format!("extracting stem {}", node.path().display()))?;
                    if let Some(sc) = stem_cache {
                        sc.write_raw_disk(&node_path_str, &filename, &bytes);
                    }
                    (bytes, filename)
                }
            };

            let (samples, sr, ch) = decode_in_memory(&raw_bytes, &raw_filename)
                .with_context(|| format!("decoding stem {} ({raw_filename})", node.path().display()))?;

            if target_rate == 0 {
                target_rate = sr;
                target_channels = ch.max(1);
            }

            stems.push(LoadedStem {
                name: stem_def.name.clone(),
                cache_path: node_path_str,
                raw_filename,
                raw_bytes,
                sample_rate: sr,
                channels: ch,
                samples,
                base_volume: stem_def.volume,
                bank_gain_db,
            });
        }
        let title = if mtm_path.is_empty() {
            fallback_title.to_string()
        } else {
            short_name(mtm_path)
        };
        on_progress(1.0, format!("Ready: {title}"));

        if target_rate == 0 {
            target_rate = 44100;
        }

        let loop_frames = stems
            .iter()
            .map(|s| s.samples.len() / s.channels.max(1) as usize)
            .max()
            .unwrap_or(0);

        let track = LoadedTrack {
            title,
            sequencer,
            multi_track,
            stems,
            sample_rate: target_rate,
            channels: target_channels,
            loop_frames,
        };
        if let Some(cache) = stem_cache {
            cache.put_ram(cache_key, Arc::new(track.clone()));
        }
        Ok(track)
    }

    /// Exports untouched original compressed stem bytes (zero re-encoding) into `out_dir`,
    /// preserving each stem's original cache folder structure (e.g. `Lotus/Music/DynamicMusic/...`).
    pub fn export_raw_stems(&self, track: &LoadedTrack, out_dir: &Path) -> Result<usize> {
        let mut written = 0;
        for stem in &track.stems {
            let rel_dir = parent_dir(&stem.cache_path);
            let rel_path = format!("{}{}", rel_dir.trim_start_matches('/'), stem.raw_filename);
            lotus_lib::extract::write_extracted_file(out_dir, &rel_path, || {
                Ok(stem.raw_bytes.clone())
            })?;
            written += 1;
        }
        Ok(written)
    }
}

fn parent_dir(path: &str) -> String {
    match path.rfind('/') {
        Some(idx) => path[..=idx].to_string(),
        None => "/".to_string(),
    }
}

fn short_name(path: &str) -> String {
    let base = path.rsplit('/').next().unwrap_or(path);
    base.strip_suffix("MusicSequencer")
        .or_else(|| base.strip_suffix("MultiTrackMusic"))
        .unwrap_or(base)
        .to_string()
}

/// Decodes original `.ogg`, `.opus`, or `.wav` bytes directly in memory to `f32` PCM.
/// No temporary files and no re-encoding are performed.
fn decode_in_memory(bytes: &[u8], filename: &str) -> Result<(Vec<f32>, u32, u16)> {
    let lower = filename.to_ascii_lowercase();
    if lower.ends_with(".ogg") {
        decode_ogg_vorbis(bytes)
    } else if lower.ends_with(".opus") {
        decode_ogg_opus(bytes)
    } else if lower.ends_with(".wav") {
        decode_wav_pcm(bytes)
    } else {
        Err(anyhow!("Unsupported in-memory audio format: {filename}"))
    }
}

fn decode_ogg_vorbis(bytes: &[u8]) -> Result<(Vec<f32>, u32, u16)> {
    let mut reader = OggStreamReader::new(Cursor::new(bytes))
        .map_err(|e| anyhow!("Ogg Vorbis init failed: {e}"))?;
    let sr = reader.ident_hdr.audio_sample_rate;
    let ch = reader.ident_hdr.audio_channels as u16;
    let mut out = Vec::new();
    while let Some(pkt) = reader
        .read_dec_packet_itl()
        .map_err(|e| anyhow!("Ogg Vorbis decode failed: {e}"))?
    {
        out.extend(pkt.into_iter().map(|s| s as f32 / 32768.0));
    }
    Ok((out, sr, ch))
}

fn decode_ogg_opus(bytes: &[u8]) -> Result<(Vec<f32>, u32, u16)> {
    // Parse channel count and sample rate from the OpusHead packet.
    let packets = extract_ogg_packets(bytes);
    let ch = packets
        .first()
        .and_then(|h| h.get(9).copied())
        .unwrap_or(2) as u16;
    let sr = 48000u32;

    // Decode in memory via ffmpeg (libopus) directly to raw f32le PCM for playback.
    // No temp files and no re-encoding; original `raw_bytes` remain untouched.
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-loglevel",
        "error",
        "-i",
        "pipe:0",
        "-f",
        "f32le",
        "-acodec",
        "pcm_f32le",
        "-ar",
        "48000",
        "-ac",
        &ch.to_string(),
        "pipe:1",
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .context("spawning ffmpeg for in-memory Opus playback decoding (ensure ffmpeg is in PATH)")?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| anyhow!("failed to open ffmpeg stdin"))?;
    let input = bytes.to_vec();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });

    let output = child.wait_with_output().context("waiting for ffmpeg")?;
    let _ = writer.join();
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(anyhow!("ffmpeg Opus decode failed: {}", err.trim()));
    }

    let samples: Vec<f32> = output
        .stdout
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    Ok((samples, sr, ch))
}

fn extract_ogg_packets(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut packets = Vec::new();
    let mut cur = Vec::new();
    let mut pos = 0;

    while pos + 27 <= bytes.len() {
        if &bytes[pos..pos + 4] != b"OggS" {
            break;
        }
        let seg_count = bytes[pos + 26] as usize;
        if pos + 27 + seg_count > bytes.len() {
            break;
        }
        let segs = &bytes[pos + 27..pos + 27 + seg_count];
        let mut data_pos = pos + 27 + seg_count;
        for &seg_len in segs {
            let len = seg_len as usize;
            if data_pos + len > bytes.len() {
                return packets;
            }
            cur.extend_from_slice(&bytes[data_pos..data_pos + len]);
            data_pos += len;
            if seg_len < 255 {
                packets.push(std::mem::take(&mut cur));
            }
        }
        pos = data_pos;
    }
    if !cur.is_empty() {
        packets.push(cur);
    }
    packets
}

fn decode_wav_pcm(bytes: &[u8]) -> Result<(Vec<f32>, u32, u16)> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(anyhow!("Invalid RIFF/WAVE header"));
    }
    let mut pos = 12;
    let mut sr = 44100u32;
    let mut ch = 2u16;
    let mut bits = 16u16;
    let mut data_slice: &[u8] = &[];

    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        pos += 8;
        let end = (pos + size).min(bytes.len());
        if id == b"fmt " && end - pos >= 16 {
            ch = u16::from_le_bytes([bytes[pos + 2], bytes[pos + 3]]);
            sr = u32::from_le_bytes([
                bytes[pos + 4],
                bytes[pos + 5],
                bytes[pos + 6],
                bytes[pos + 7],
            ]);
            bits = u16::from_le_bytes([bytes[pos + 14], bytes[pos + 15]]);
        } else if id == b"data" {
            data_slice = &bytes[pos..end];
        }
        pos = end + (size & 1);
    }

    let samples = match bits {
        16 => data_slice
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
            .collect(),
        8 => data_slice
            .iter()
            .map(|&b| (b as f32 - 128.0) / 128.0)
            .collect(),
        _ => return Err(anyhow!("Unsupported WAV bit depth: {bits}")),
    };
    Ok((samples, sr, ch))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repro_load_cache_and_iceblade() {
        let dir = Path::new(r"d:\warframe\Warframe\Downloaded\Public\Cache.Windows");
        if !dir.exists() {
            return;
        }
        println!("Opening catalog...");
        let catalog = CacheCatalog::open_with_progress(dir, |_, _| {}).expect("open catalog");
        println!("Entries: {}", catalog.entries.len());
        let entry = catalog
            .entries
            .iter()
            .find(|e| e.display_name.eq_ignore_ascii_case("IcebladeOfNarinCmbt") && e.is_sequencer)
            .expect("IcebladeOfNarinCmbt sequencer");
        println!("Loading track: {}", entry.path);
        let track = catalog.load_track_with_progress(entry, None, |_, _| {}).expect("load track");
        println!("Loaded {} stems @ {} Hz", track.stems.len(), track.sample_rate);
    }
}
