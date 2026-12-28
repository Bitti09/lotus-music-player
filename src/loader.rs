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
use lotus_lib::toc::FileNode;
use lotus_utils_audio::{Audio, SoundBank};

use serde::{Deserialize, Serialize};

use crate::ee_parse::{MixEffectInfo, MultiTrackMusic, MusicSequencer, TransitionDef};
use crate::game::GameKind;

const INDEX_CACHE_VERSION: u32 = 12;
const INDEX_CACHE_DIR: &str = ".lotus-music-cache";

#[derive(Clone, Debug, Serialize, Deserialize)]
struct DiskIndexCache {
    version: u32,
    #[serde(default)]
    game: GameKind,
    cache_dir: String,
    fingerprint: String,
    entries: Vec<CatalogEntry>,
    sequencers: BTreeMap<String, MusicSequencer>,
    multi_tracks: BTreeMap<String, MultiTrackMusic>,
    #[serde(default)]
    mix_effects: BTreeMap<String, MixEffectInfo>,
    #[serde(default)]
    video_refs: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    video_subtitle_keys: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    dialogs: Vec<DialogEntry>,
    #[serde(default)]
    level_refs: BTreeMap<String, Vec<String>>,
}

/// Dialog voice line indexed from `/Lotus/Sounds/Dialog/` in `Packages.bin`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DialogEntry {
    pub path: String,
    pub sound_wav: String,
    pub subtitle_key: String,
    pub speaker: String,
    #[serde(default)]
    pub sender_key: String,
    #[serde(default)]
    pub portrait_path: String,
    #[serde(default)]
    pub start_delay: f32,
    #[serde(default)]
    pub open_sound: String,
    #[serde(default)]
    pub close_sound: String,
    #[serde(default)]
    pub next_transmission: String,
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

fn index_cache_path(game: GameKind) -> PathBuf {
    PathBuf::from(INDEX_CACHE_DIR).join(format!("index_{}_v{INDEX_CACHE_VERSION}.json", game.cache_slug()))
}

fn try_load_index_cache(game: GameKind, cache_dir: &Path, fingerprint: &str) -> Option<DiskIndexCache> {
    let bytes = std::fs::read(index_cache_path(game)).ok()?;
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
    let path = index_cache_path(catalog.game);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let payload = DiskIndexCache {
        version: INDEX_CACHE_VERSION,
        game: catalog.game,
        cache_dir: cache_dir.to_string_lossy().to_string(),
        fingerprint: fingerprint.to_string(),
        entries: catalog.entries.clone(),
        sequencers: catalog.sequencers.clone(),
        multi_tracks: catalog.multi_tracks.clone(),
        mix_effects: catalog.mix_effects.clone(),
        video_refs: catalog.video_refs.clone(),
        video_subtitle_keys: catalog.video_subtitle_keys.clone(),
        dialogs: catalog.dialogs.clone(),
        level_refs: catalog.level_refs.clone(),
    };
    if let Ok(json) = serde_json::to_vec(&payload) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
            // Remove obsolete index_v*.json and leftover .tmp files.
            if let Some(dir) = path.parent() {
                if let Ok(rd) = std::fs::read_dir(dir) {
                    for entry in rd.flatten() {
                        let name = entry.file_name();
                        let name = name.to_string_lossy();
                        let cur_suffix = format!("_v{INDEX_CACHE_VERSION}.json");
                        let is_old_index = name.starts_with("index_")
                            && (name.ends_with(".json") || name.ends_with(".json.tmp"))
                            && !name.ends_with(&cur_suffix);
                        if is_old_index {
                            let _ = std::fs::remove_file(entry.path());
                        }
                    }
                }
            }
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

/// Parsed music/dialog-relevant metadata from an extensionless companion `SoundBank`.
#[derive(Clone, Debug, Default)]
pub struct StemBankMeta {
    /// Combined `bank_defaults.gain` + matching `samples[].gain` range in dB.
    pub gain_db: Option<(f32, f32)>,
    /// `Some(true)` = `LOOPING`, `Some(false)` = `ONE_SHOT`.
    pub play_mode_looping: Option<bool>,
    /// Optional per-sample playback rate multiplier `{min, max}`.
    pub pitch: Option<(f32, f32)>,
    /// Mixing group path (e.g. `/EE/Sounds/Mixer/MusicCombat`).
    pub mixing_group: Option<String>,
    /// Mix priority (e.g. `HIGH`).
    pub mix_priority: Option<String>,
    /// Gain envelope `(attack_secs, decay_secs)` if present.
    pub envelope_secs: Option<(f32, f32)>,
    /// Ducking envelope `(attack_secs, sustain_secs, decay_secs)` if present.
    pub ducking_secs: Option<(f32, f32, f32)>,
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
    pub bank_meta: StemBankMeta,
    /// Last-modified Unix timestamp (seconds) from `H.Misc.toc` (Windows FILETIME).
    pub modified_unix_secs: Option<i64>,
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

impl LoadedTrack {
    /// Returns the newest `H.Misc.toc` modification timestamp across all stems.
    pub fn latest_modified_unix_secs(&self) -> Option<i64> {
        self.stems
            .iter()
            .filter_map(|s| s.modified_unix_secs)
            .max()
    }

    /// Computes normalized linear stem gains from companion `SoundBank.bank_defaults.gain` (dB).
    /// The loudest stem becomes `1.0` (0 dB); quieter stems are attenuated relatively
    /// (e.g. `11.5 dB` vs `12.5 dB` -> `-1.0 dB` = `0.891`), avoiding clipping/over-boost.
    pub fn stem_bank_gains(&self) -> Vec<f32> {
        let dbs: Vec<Option<f32>> = self
            .stems
            .iter()
            .map(|s| s.bank_gain_db.map(|(lo, hi)| (lo + hi) * 0.5))
            .collect();
        let max_db = dbs.iter().flatten().copied().reduce(f32::max);
        match max_db {
            Some(ref_db) => dbs
                .into_iter()
                .map(|opt| match opt {
                    Some(db) => 10.0_f32.powf((db - ref_db).clamp(-24.0, 0.0) / 20.0),
                    None => 1.0,
                })
                .collect(),
            None => vec![1.0; self.stems.len()],
        }
    }
}

/// Opened Warframe/Soulframe `Cache.Windows` catalog.
#[derive(Clone)]
pub struct CacheCatalog {
    package: Arc<parking_lot::Mutex<Package<CachePairReader>>>,
    pub game: GameKind,
    pub entries: Vec<CatalogEntry>,
    pub sequencers: BTreeMap<String, MusicSequencer>,
    pub multi_tracks: BTreeMap<String, MultiTrackMusic>,
    pub mix_effects: BTreeMap<String, MixEffectInfo>,
    /// Lowercase `.bk2` stem name -> referencing cinematic/music entity paths from `Packages.bin`.
    pub video_refs: BTreeMap<String, Vec<String>>,
    /// Lowercase `.bk2` stem name -> `/Lotus/Language/Subtitles/...` keys mentioned alongside it.
    pub video_subtitle_keys: BTreeMap<String, Vec<String>>,
    /// Indexed dialog voice lines from `/Lotus/Sounds/Dialog/` with subtitle keys.
    pub dialogs: Vec<DialogEntry>,
    /// Music entity path -> `/Lotus/Levels/...` entities referencing that music.
    pub level_refs: BTreeMap<String, Vec<String>>,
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

        // Detect Warframe vs. Soulframe from H.Misc file prefixes.
        let game = package
            .borrow(PackageType::H)
            .map(|h| {
                let paths: Vec<String> = h
                    .files()
                    .iter()
                    .filter(|f| !f.is_deleted())
                    .map(|f| f.path().to_string_lossy().into_owned())
                    .collect();
                GameKind::detect_from_paths(paths.iter().map(String::as_str))
            })
            .unwrap_or_else(|| GameKind::detect_from_dir(cache_dir));
        let profile = game.profile();

        // Fast path: reuse verified on-disk index cache if fingerprint matches.
        if let Some(cached) = try_load_index_cache(game, cache_dir, &fingerprint) {
            on_progress(1.0, format!("Loaded {} tracks (cache hit {fingerprint})", cached.entries.len()));
            return Ok(Self {
                package: Arc::new(parking_lot::Mutex::new(package)),
                game,
                entries: cached.entries,
                sequencers: cached.sequencers,
                multi_tracks: cached.multi_tracks,
                mix_effects: cached.mix_effects,
                video_refs: cached.video_refs,
                video_subtitle_keys: cached.video_subtitle_keys,
                dialogs: cached.dialogs,
                level_refs: cached.level_refs,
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

        // Second pass (MTM): inherit FaderPresets / StartTimePickMethod / StartTimes
        // from the parent MultiTrackMusic chain when a child entity only overrides Tracks.
        let mtm_inherited: Vec<(String, Vec<crate::ee_parse::FaderPreset>, String, Vec<f32>)> = multi_tracks
            .iter()
            .filter(|(_, m)| {
                m.fader_presets.is_empty()
                    || m.start_time_pick_method.is_empty()
                    || m.start_times.is_empty()
            })
            .filter_map(|(path, m)| {
                let mut presets = m.fader_presets.clone();
                let mut pick_method = m.start_time_pick_method.clone();
                let mut start_times = m.start_times.clone();
                let mut changed = false;

                let mut cur = packages_bin.parent_of(path).map(str::to_string);
                for _ in 0..8 {
                    let Some(parent_path) = cur else { break };
                    if parent_path.is_empty() || parent_path == "/" {
                        break;
                    }
                    let parsed_parent = if let Some(p) = multi_tracks.get(&parent_path) {
                        Some(p.clone())
                    } else if let Some(ent) = packages_bin.get(&parent_path) {
                        if ent.has_attributes {
                            let raw = if ent.is_compressed {
                                zstd.decompress(&ent.attribute_data, ent.decompressed_len)
                                    .ok()
                                    .and_then(|b| String::from_utf8(b).ok())
                            } else {
                                String::from_utf8(ent.attribute_data.clone()).ok()
                            };
                            raw.map(|text| MultiTrackMusic::parse(parent_path.clone(), &text))
                        } else {
                            None
                        }
                    } else {
                        None
                    };

                    if let Some(p) = parsed_parent {
                        if presets.is_empty() && !p.fader_presets.is_empty() {
                            presets = p.fader_presets;
                            changed = true;
                        }
                        if pick_method.is_empty() && !p.start_time_pick_method.is_empty() {
                            pick_method = p.start_time_pick_method;
                            changed = true;
                        }
                        if start_times.is_empty() && !p.start_times.is_empty() {
                            start_times = p.start_times;
                            changed = true;
                        }
                    }
                    if !presets.is_empty() && !pick_method.is_empty() && !start_times.is_empty() {
                        break;
                    }
                    cur = packages_bin.parent_of(&parent_path).map(str::to_string);
                }

                changed.then_some((path.clone(), presets, pick_method, start_times))
            })
            .collect();

        for (path, presets, pick_method, start_times) in mtm_inherited {
            if let Some(m) = multi_tracks.get_mut(&path) {
                m.fader_presets = presets;
                m.start_time_pick_method = pick_method;
                m.start_times = start_times;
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

        // Collect MixEffect snapshot metadata referenced by MusicSequencer queries
        // (resolving relative names against the sequencer folder) and cross-reference
        // cinematic/music entities that mention .bk2 videos.
        let mut mix_effects: BTreeMap<String, MixEffectInfo> = BTreeMap::new();
        let mut needed_effects: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for seq in sequencers.values() {
            let folder = parent_dir(&seq.path);
            for q in &seq.queries {
                let raw_name = q.mix_effect.trim().trim_matches('"');
                if !raw_name.is_empty() {
                    let resolved = if raw_name.starts_with('/') {
                        raw_name.to_string()
                    } else {
                        format!("{folder}{raw_name}")
                    };
                    needed_effects.insert(resolved);
                    needed_effects.insert(raw_name.to_string());
                }
            }
        }
        for eff_path in needed_effects {
            if let Some(ent) = packages_bin.get(&eff_path) {
                let raw = if ent.has_attributes {
                    if ent.is_compressed {
                        zstd.decompress(&ent.attribute_data, ent.decompressed_len)
                            .ok()
                            .and_then(|b| String::from_utf8(b).ok())
                    } else {
                        String::from_utf8(ent.attribute_data.clone()).ok()
                    }
                } else {
                    None
                };
                let info = match raw {
                    Some(t) => MixEffectInfo::parse(eff_path.clone(), ent.parent.clone(), &t),
                    None => MixEffectInfo {
                        path: eff_path.clone(),
                        parent: ent.parent.clone(),
                        ..Default::default()
                    },
                };
                // Store under both full path and bare short name for fast lookup.
                if let Some(short) = eff_path.rsplit('/').next() {
                    if short != eff_path {
                        mix_effects.entry(short.to_string()).or_insert_with(|| info.clone());
                    }
                }
                mix_effects.insert(eff_path, info);
            }
        }

        // Collect Sender, Portrait, OpenSound, CloseSound from Transmission entities.
        let mut transmission_senders: BTreeMap<String, String> = BTreeMap::new();
        let mut transmission_portraits: BTreeMap<String, String> = BTreeMap::new();
        let mut transmission_open_sounds: BTreeMap<String, String> = BTreeMap::new();
        let mut transmission_close_sounds: BTreeMap<String, String> = BTreeMap::new();
        for (path, ent) in &packages_bin.entities {
            if !ent.has_attributes || !path.starts_with(profile.transmissions_prefix) {
                continue;
            }
            let raw = if ent.is_compressed {
                zstd.decompress(&ent.attribute_data, ent.decompressed_len)
                    .ok()
                    .and_then(|b| String::from_utf8(b).ok())
            } else {
                String::from_utf8(ent.attribute_data.clone()).ok()
            };
            if let Some(text) = raw {
                if let Some(sender) = extract_attr_list(&text, &["Sender"])
                    .into_iter()
                    .find(|s| s.starts_with(profile.language_prefix))
                {
                    transmission_senders.insert(path.clone(), sender);
                }
                if let Some(portrait) = extract_attr_list(&text, &["Portrait"])
                    .into_iter()
                    .find(|s| s.starts_with(profile.root_prefix))
                {
                    transmission_portraits.insert(path.clone(), portrait);
                }
                if let Some(osnd) = extract_attr_list(&text, &["OpenSound"])
                    .into_iter()
                    .find(|s| s.starts_with('/'))
                {
                    transmission_open_sounds.insert(path.clone(), osnd);
                }
                if let Some(csnd) = extract_attr_list(&text, &["CloseSound"])
                    .into_iter()
                    .find(|s| s.starts_with('/'))
                {
                    transmission_close_sounds.insert(path.clone(), csnd);
                }
            }
        }

        let mut video_refs: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut video_subtitle_keys: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut dialogs: Vec<DialogEntry> = Vec::new();
        for (path, ent) in &packages_bin.entities {
            if !ent.has_attributes {
                continue;
            }
            let low_p = path.to_ascii_lowercase();
            let is_cin = low_p.contains("/music/cinematics/") || low_p.contains("/cinematics/");
            let is_dialog = path.starts_with(profile.dialog_prefix);
            if !is_cin && !is_dialog {
                continue;
            }
            let raw = if ent.is_compressed {
                zstd.decompress(&ent.attribute_data, ent.decompressed_len)
                    .ok()
                    .and_then(|b| String::from_utf8(b).ok())
            } else {
                String::from_utf8(ent.attribute_data.clone()).ok()
            };
            let Some(text) = raw else { continue };
            let low_t = text.to_ascii_lowercase();

            // 1) Collect .bk2 video references + any subtitle keys in the same entity.
            if is_cin && low_t.contains(".bk2") {
                let mut found_bk2 = Vec::new();
                for tok in low_t.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.' && c != '/') {
                    if let Some(stem) = tok.strip_suffix(".bk2") {
                        let base = stem.rsplit('/').next().unwrap_or(stem);
                        if !base.is_empty() {
                            found_bk2.push(base.to_string());
                            let list = video_refs.entry(base.to_string()).or_default();
                            if !list.contains(path) && list.len() < 8 {
                                list.push(path.clone());
                            }
                        }
                    }
                }
                if !found_bk2.is_empty() && text.contains(profile.subtitles_prefix) {
                    for tok in text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '/') {
                        if tok.starts_with(profile.subtitles_prefix) {
                            for b in &found_bk2 {
                                let sl = video_subtitle_keys.entry(b.clone()).or_default();
                                if !sl.iter().any(|s| s == tok) && sl.len() < 32 {
                                    sl.push(tok.to_string());
                                }
                            }
                        }
                    }
                }
            }

            // 2) Collect Dialog entries with Sound(s) + Text / RandomText subtitle keys.
            if is_dialog && text.contains(profile.subtitles_prefix) {
                let sounds = extract_attr_list(&text, &["Sound", "RandomSounds"]);
                let texts = extract_attr_list(&text, &["Text", "RandomText"]);
                let speaker = ent
                    .parent
                    .rsplit('/')
                    .next()
                    .unwrap_or("Dialog")
                    .strip_suffix("Transmission")
                    .unwrap_or_else(|| ent.parent.rsplit('/').next().unwrap_or("Dialog"))
                    .to_string();
                let start_delay: f32 = extract_attr_list(&text, &["StartDelay"])
                    .first()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0.0);
                let dlg_folder = parent_dir(path);
                let next_transmission = extract_attr_list(&text, &["NextTransmission"])
                    .first()
                    .map(|v| {
                        let c = v.trim().trim_matches('"');
                        if c.is_empty() {
                            String::new()
                        } else if c.starts_with('/') {
                            c.to_string()
                        } else {
                            format!("{dlg_folder}{c}")
                        }
                    })
                    .unwrap_or_default();
                let has_explicit_open = text.lines().any(|l| l.trim().starts_with("OpenSound="));
                let has_explicit_close = text.lines().any(|l| l.trim().starts_with("CloseSound="));
                let explicit_open = extract_attr_list(&text, &["OpenSound"])
                    .into_iter()
                    .find(|s| s.starts_with('/'))
                    .unwrap_or_default();
                let explicit_close = extract_attr_list(&text, &["CloseSound"])
                    .into_iter()
                    .find(|s| s.starts_with('/'))
                    .unwrap_or_default();

                let (sender_key, portrait_path, inh_open, inh_close) = {
                    let mut cur = ent.parent.as_str();
                    let mut found_s = String::new();
                    let mut found_p = String::new();
                    let mut found_o = String::new();
                    let mut found_c = String::new();
                    for _ in 0..6 {
                        if found_s.is_empty() {
                            if let Some(s) = transmission_senders.get(cur) {
                                found_s = s.clone();
                            }
                        }
                        if found_p.is_empty() {
                            if let Some(p) = transmission_portraits.get(cur) {
                                found_p = p.clone();
                            }
                        }
                        if found_o.is_empty() {
                            if let Some(o) = transmission_open_sounds.get(cur) {
                                found_o = o.clone();
                            }
                        }
                        if found_c.is_empty() {
                            if let Some(c) = transmission_close_sounds.get(cur) {
                                found_c = c.clone();
                            }
                        }
                        if !found_s.is_empty()
                            && !found_p.is_empty()
                            && !found_o.is_empty()
                            && !found_c.is_empty()
                        {
                            break;
                        }
                        if let Some(pe) = packages_bin.get(cur) {
                            cur = pe.parent.as_str();
                        } else {
                            break;
                        }
                    }
                    (found_s, found_p, found_o, found_c)
                };
                // Respect explicit OpenSound="" / CloseSound="" overrides on episode lines.
                let open_sound = if has_explicit_open { explicit_open } else { inh_open };
                let close_sound = if has_explicit_close { explicit_close } else { inh_close };

                let count = sounds.len().min(texts.len());
                if count > 0 {
                    for i in 0..count {
                        let wav = sounds[i].trim().trim_matches('"');
                        let sub = texts[i].trim().trim_matches('"');
                        if !wav.is_empty() && sub.starts_with(profile.subtitles_prefix) {
                            dialogs.push(DialogEntry {
                                path: path.clone(),
                                sound_wav: wav.to_string(),
                                subtitle_key: sub.to_string(),
                                speaker: speaker.clone(),
                                sender_key: sender_key.clone(),
                                portrait_path: portrait_path.clone(),
                                start_delay,
                                open_sound: open_sound.clone(),
                                close_sound: close_sound.clone(),
                                next_transmission: next_transmission.clone(),
                            });
                        }
                    }
                } else if let Some(first_sub) = texts.iter().find(|t| t.starts_with(profile.subtitles_prefix)) {
                    dialogs.push(DialogEntry {
                        path: path.clone(),
                        sound_wav: sounds.first().cloned().unwrap_or_default(),
                        subtitle_key: first_sub.clone(),
                        speaker,
                        sender_key,
                        portrait_path,
                        start_delay,
                        open_sound,
                        close_sound,
                        next_transmission,
                    });
                }
            }
        }
        // Also link any dialog whose path/wav mentions a known .bk2 stem (e.g. inbox videos).
        if !video_refs.is_empty() {
            let video_keys: Vec<String> = video_refs.keys().cloned().collect();
            for d in &dialogs {
                let low_dp = d.path.to_ascii_lowercase();
                for vk in &video_keys {
                    if vk.len() >= 6 && low_dp.contains(vk.as_str()) {
                        let sl = video_subtitle_keys.entry(vk.clone()).or_default();
                        if !sl.iter().any(|s| s == &d.subtitle_key) && sl.len() < 32 {
                            sl.push(d.subtitle_key.clone());
                        }
                    }
                }
            }
        }

        // Map /Lotus/Levels/ entities -> referenced MusicSequencer / MultiTrackMusic paths.
        let mut level_refs: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let music_keys: Vec<(String, String)> = sequencers
            .keys()
            .chain(multi_tracks.keys())
            .map(|p| {
                let base = p.rsplit('/').next().unwrap_or(p).to_ascii_lowercase();
                (p.clone(), base)
            })
            .filter(|(_, b)| b.len() >= 6)
            .collect();

        for (path, ent) in &packages_bin.entities {
            if !ent.has_attributes || !path.starts_with(profile.levels_prefix) {
                continue;
            }
            let raw = if ent.is_compressed {
                zstd.decompress(&ent.attribute_data, ent.decompressed_len)
                    .ok()
                    .and_then(|b| String::from_utf8(b).ok())
            } else {
                String::from_utf8(ent.attribute_data.clone()).ok()
            };
            let Some(text) = raw else { continue };
            let low_t = text.to_ascii_lowercase();
            if !low_t.contains("music") {
                continue;
            }
            let short_lvl = path.trim_start_matches(profile.levels_prefix).to_string();
            for (full_key, base_low) in &music_keys {
                if low_t.contains(base_low.as_str()) {
                    let list = level_refs.entry(full_key.clone()).or_default();
                    if !list.contains(&short_lvl) && list.len() < 12 {
                        list.push(short_lvl.clone());
                    }
                }
            }
        }

        let catalog = Self {
            package: Arc::new(parking_lot::Mutex::new(package)),
            game,
            entries,
            sequencers,
            multi_tracks,
            mix_effects,
            video_refs,
            video_subtitle_keys,
            dialogs,
            level_refs,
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
        let modified_unix_secs = node.timestamp_unix_secs();

        let bank_meta = extract_bank_meta(h_cache, &node_path_str);
        let bank_gain_db = bank_meta.gain_db;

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
            bank_meta,
            modified_unix_secs,
        };
        let multi_track = MultiTrackMusic {
            path: entry.path.clone(),
            tracks: vec![crate::ee_parse::TrackStemDef {
                name: entry.display_name.clone(),
                volume: 1.0,
            }],
            fader_presets: Vec::new(),
            start_time_pick_method: String::new(),
            start_times: Vec::new(),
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
            let modified_unix_secs = node.timestamp_unix_secs();

            // Optional companion SoundBank metadata.
            let bank_meta = extract_bank_meta(h_cache, &node_path_str);
            let bank_gain_db = bank_meta.gain_db;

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
                bank_meta,
                modified_unix_secs,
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

    /// Loads a one-shot transition stinger sound by name/path from `H.Misc` (no re-encoding).
    /// Loads a one-shot transition stinger or `OpenSound`/`CloseSound` SFX by name/path from `H.Misc`
    /// (supports direct `.wav`, extensionless `SoundBank` sample lookup, and prefix variant fallback).
    pub fn load_stinger(&self, sound_ref: &str) -> Option<(Vec<f32>, u32, u16)> {
        if sound_ref.is_empty() {
            return None;
        }
        let package = self.package.lock();
        let h_cache = package.borrow(PackageType::H)?;
        let clean = sound_ref.trim().trim_end_matches(".wav");
        let base_name = clean.rsplit('/').next().unwrap_or(clean);
        let wav_path = format!("{clean}.wav");

        let find_first_sample = |g: &lotus_utils_audio::sound_bank::SoundSampleGroup| -> Option<String> {
            fn walk(grp: &lotus_utils_audio::sound_bank::SoundSampleGroup) -> Option<String> {
                if let Some(s) = grp.samples.iter().find(|s| !s.sample.is_empty()) {
                    return Some(s.sample.clone());
                }
                for child in &grp.groups {
                    if let Some(found) = walk(child) {
                        return Some(found);
                    }
                }
                None
            }
            walk(g)
        };

        let node = h_cache
            .get_file_node(&wav_path)
            .or_else(|| {
                // 1) Resolve extensionless SoundBank entity to its first Samples[] entry.
                let bank_node = h_cache.get_file_node(clean).or_else(|| {
                    h_cache
                        .files()
                        .iter()
                        .find(|f| !f.is_deleted() && f.raw_name().eq_ignore_ascii_case(base_name))
                        .cloned()
                })?;
                let bytes = h_cache.decompress_data(bank_node).ok()?;
                let bank = SoundBank::try_from_bytes(&bytes).ok()?;
                let smp_ref = find_first_sample(&bank.samples_root)?;
                let smp_clean = smp_ref.trim().trim_matches('"');
                let smp_base = smp_clean.rsplit('/').next().unwrap_or(smp_clean);
                h_cache.get_file_node(smp_clean).or_else(|| {
                    h_cache
                        .files()
                        .iter()
                        .find(|f| !f.is_deleted() && f.raw_name().eq_ignore_ascii_case(smp_base))
                        .cloned()
                })
            })
            .or_else(|| {
                let exact = format!("{base_name}.wav");
                h_cache
                    .files()
                    .iter()
                    .find(|f| !f.is_deleted() && f.raw_name().eq_ignore_ascii_case(&exact))
                    .cloned()
            })
            .or_else(|| {
                // 2) Fallback to variant prefix match (e.g. NightWaveRadioStaticStartA/B/C.wav).
                let pref = base_name.to_ascii_lowercase();
                h_cache
                    .files()
                    .iter()
                    .find(|f| {
                        if f.is_deleted() {
                            return false;
                        }
                        let rn = f.raw_name().to_ascii_lowercase();
                        rn.starts_with(&pref) && rn.ends_with(".wav")
                    })
                    .cloned()
            })?;
        let (bytes, filename) = package.decompress_audio(&node).ok()?;
        decode_in_memory(&bytes, &filename).ok()
    }

    /// Exports untouched original compressed stem bytes (zero re-encoding) into `out_dir`,
    /// preserving each stem's original cache folder structure (e.g. `Lotus/Music/DynamicMusic/...`).
    #[cfg(has_export)]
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

fn find_matching_sample<'a>(
    group: &'a lotus_utils_audio::sound_bank::SoundSampleGroup,
    wav_name_lower: &str,
) -> Option<&'a lotus_utils_audio::sound_bank::SoundSample> {
    for s in &group.samples {
        let base = s.sample.rsplit('/').next().unwrap_or(&s.sample).to_ascii_lowercase();
        if base == wav_name_lower {
            return Some(s);
        }
    }
    for g in &group.groups {
        if let Some(found) = find_matching_sample(g, wav_name_lower) {
            return Some(found);
        }
    }
    None
}

fn extract_bank_meta(h_cache: &CachePairReader, wav_path: &str) -> StemBankMeta {
    let Some(bank) = SoundBank::companion_path_for_wav(wav_path)
        .and_then(|bp| h_cache.get_file_node(&bp))
        .and_then(|bn| h_cache.decompress_data(bn).ok())
        .and_then(|bytes| SoundBank::try_from_bytes(&bytes).ok())
    else {
        return StemBankMeta::default();
    };
    let wav_name_low = wav_path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(wav_path)
        .to_ascii_lowercase();
    let sample = find_matching_sample(&bank.samples_root, &wav_name_low)
        .or_else(|| bank.samples_root.samples.first());

    let def_gain = bank.bank_defaults.gain.map(|g| (g.min, g.max));
    let smp_gain = sample.and_then(|s| s.gain.map(|g| (g.min, g.max)));
    let gain_db = match (def_gain, smp_gain) {
        (Some((a, b)), Some((c, d))) => Some((a + c, b + d)),
        (Some(g), None) | (None, Some(g)) => Some(g),
        (None, None) => None,
    };

    let play_mode_looping = sample
        .and_then(|s| s.play_mode.as_ref())
        .map(|m| matches!(m, lotus_utils_audio::sound_bank::PlayMode::Looping));
    let pitch = sample.and_then(|s| s.pitch.map(|p| (p.min, p.max)));
    let envelope_secs = match (bank.bank_defaults.attack_time, bank.bank_defaults.decay_time) {
        (Some(a), Some(d)) => Some((a, d)),
        (Some(a), None) => Some((a, 0.0)),
        (None, Some(d)) => Some((0.0, d)),
        (None, None) => None,
    };

    let ducking_secs = bank.bank_defaults.ducking_envelope.as_ref().map(|d| {
        (
            d.attack_time.unwrap_or(0.05),
            d.sustain_time.unwrap_or(0.25),
            d.decay_time.unwrap_or(0.35),
        )
    });

    StemBankMeta {
        gain_db,
        play_mode_looping,
        pitch,
        mixing_group: bank.bank_defaults.mixing_group,
        mix_priority: bank.bank_defaults.mix_priority,
        envelope_secs,
        ducking_secs,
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

/// Extracts single-value (`Key=Val`) or list-value (`Key={\n  A,\n  B\n}`) attributes.
fn extract_attr_list(text: &str, keys: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_list = false;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if in_list {
            if let Some(before) = line.strip_suffix('}') {
                let item = before.trim().trim_end_matches(',').trim();
                if !item.is_empty() {
                    out.push(item.to_string());
                }
                in_list = false;
            } else {
                let item = line.trim_end_matches(',').trim();
                if !item.is_empty() {
                    out.push(item.to_string());
                }
            }
            continue;
        }
        for &k in keys {
            if let Some(rest) = line.strip_prefix(k).and_then(|s| s.strip_prefix('=')) {
                let val = rest.trim();
                if let Some(after_open) = val.strip_prefix('{') {
                    if let Some(inner) = after_open.strip_suffix('}') {
                        for part in inner.split(',') {
                            let item = part.trim();
                            if !item.is_empty() {
                                out.push(item.to_string());
                            }
                        }
                    } else {
                        let item = after_open.trim().trim_end_matches(',').trim();
                        if !item.is_empty() {
                            out.push(item.to_string());
                        }
                        in_list = true;
                    }
                } else if !val.is_empty() {
                    out.push(val.to_string());
                }
                break;
            }
        }
    }
    out
}

/// Extracts and decodes a single dialog `.wav` line from `H/B/F.Misc_<lang>` (falling back to `Misc_en`).
pub fn load_dialog_track(
    cache_dir: &Path,
    dialog: &DialogEntry,
    preferred_lang: &str,
    stem_cache: Option<&crate::stem_cache::StemCache>,
) -> Result<LoadedTrack> {
    let raw_needle = dialog
        .sound_wav
        .rsplit('/')
        .next()
        .unwrap_or(&dialog.sound_wav)
        .trim();
    if raw_needle.is_empty() {
        return Err(anyhow!("No audio filename linked to {}", dialog.path));
    }
    let needle = if raw_needle.to_ascii_lowercase().ends_with(".wav") {
        raw_needle.to_string()
    } else {
        format!("{raw_needle}.wav")
    };
    let mut pkgs_to_try = Vec::new();
    if !preferred_lang.is_empty() && !preferred_lang.eq_ignore_ascii_case("en") {
        pkgs_to_try.push(format!("Misc_{}", preferred_lang.to_ascii_lowercase()));
    }
    pkgs_to_try.push("Misc_en".to_string());
    pkgs_to_try.push("Misc_xx".to_string());
    pkgs_to_try.push("Misc".to_string());

    let mut last_err = None;
    for pkg_name in pkgs_to_try {
        let res = (|| -> Result<LoadedTrack> {
            let mut col = PackageCollection::<CachePairReader>::new(cache_dir, true)?;
            let mut pkg = col
                .take(&pkg_name)
                .ok_or_else(|| anyhow!("{pkg_name} not found"))?;
            let h_ok = pkg
                .borrow_mut(PackageType::H)
                .map(|p| p.read_toc().is_ok())
                .unwrap_or(false);
            if !h_ok {
                return Err(anyhow!("H.{pkg_name}.toc unreadable"));
            }
            let node = {
                let h = pkg
                    .borrow(PackageType::H)
                    .ok_or_else(|| anyhow!("H.{pkg_name} not found"))?;
                h.files()
                    .iter()
                    .find(|f| !f.is_deleted() && f.raw_name().eq_ignore_ascii_case(&needle))
                    .cloned()
                    .ok_or_else(|| anyhow!("{needle} not found in H.{pkg_name}"))?
            };
            // Only read B/F TOCs once we know H.Misc_<lang> actually contains this dialog wav.
            for pt in [PackageType::B, PackageType::F] {
                if let Some(p) = pkg.borrow_mut(pt) {
                    let _ = p.read_toc();
                }
            }
            let node_path_str = node.path().to_string_lossy().to_string();
            let stem_base = needle.trim_end_matches(".wav");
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
                    let (bytes, filename) = pkg.decompress_audio(&node)?;
                    if let Some(sc) = stem_cache {
                        sc.write_raw_disk(&node_path_str, &filename, &bytes);
                    }
                    (bytes, filename)
                }
            };
            let (samples, sr, ch) = decode_in_memory(&raw_bytes, &raw_filename)?;
            let loop_frames = samples.len() / (ch.max(1) as usize);
            let stem = LoadedStem {
                name: needle.to_string(),
                cache_path: node_path_str,
                raw_filename,
                raw_bytes,
                sample_rate: sr,
                channels: ch,
                samples,
                base_volume: 1.0,
                bank_gain_db: None,
                bank_meta: StemBankMeta::default(),
                modified_unix_secs: node.timestamp_unix_secs(),
            };
            Ok(LoadedTrack {
                title: format!("{} — {}", dialog.speaker, stem_base),
                sequencer: None,
                multi_track: MultiTrackMusic {
                    path: dialog.path.clone(),
                    tracks: Vec::new(),
                    fader_presets: Vec::new(),
                    start_time_pick_method: "SINGLE_SHOT".to_string(),
                    start_times: Vec::new(),
                },
                stems: vec![stem],
                sample_rate: sr,
                channels: ch.max(1),
                loop_frames,
            })
        })();
        match res {
            Ok(track) => return Ok(track),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow!("Failed to load dialog audio: {needle}")))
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
    let lewton_res = (|| -> Result<(Vec<f32>, u32, u16)> {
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
    })();
    if lewton_res.is_ok() {
        return lewton_res;
    }

    // Fallback: decode via ffmpeg in memory (handles Warframe's reconstructed headerless Vorbis .ogg).
    let (sr, ch) = OggStreamReader::new(Cursor::new(bytes))
        .map(|r| (r.ident_hdr.audio_sample_rate, r.ident_hdr.audio_channels as u16))
        .unwrap_or((48000, 2));
    decode_ogg_via_ffmpeg(bytes, sr, ch)
}

fn decode_ogg_via_ffmpeg(bytes: &[u8], sr: u32, ch: u16) -> Result<(Vec<f32>, u32, u16)> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut cmd = Command::new("ffmpeg");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd.args([
        "-loglevel",
        "error",
        "-f",
        "ogg",
        "-i",
        "pipe:0",
        "-f",
        "f32le",
        "-acodec",
        "pcm_f32le",
        "-ar",
        &sr.to_string(),
        "-ac",
        &ch.to_string(),
        "pipe:1",
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .context("spawning ffmpeg to decode Ogg audio")?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| anyhow!("failed to open ffmpeg stdin"))?;
    let owned = bytes.to_vec();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&owned);
    });
    let output = child.wait_with_output().context("waiting for ffmpeg")?;
    let _ = writer.join();
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(anyhow!("ffmpeg Ogg decode failed: {}", err.trim()));
    }
    let samples: Vec<f32> = output
        .stdout
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    if samples.is_empty() {
        return Err(anyhow!("ffmpeg decoded 0 samples from Ogg stream"));
    }
    Ok((samples, sr, ch))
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
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd.args([
        "-loglevel",
        "error",
        "-f",
        "ogg",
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
    fn test_nightwave_open_sound() {
        let cache_dir = Path::new(r"d:\warframe\Warframe\Downloaded\Public\Cache.Windows");
        if !cache_dir.is_dir() {
            return;
        }
        let cat = CacheCatalog::open_with_progress(cache_dir, |_, _| {}).expect("open catalog");
        let sound_ref = "/Lotus/Sounds/UI/NightWave/NightWaveRadioStaticStart";
        let pkg = cat.package.lock();
        let h = pkg.borrow(PackageType::H).unwrap();
        let bank_node = h.get_file_node(sound_ref).expect("bank node");
        let bank_bytes = h.decompress_data(bank_node).expect("decompress bank");
        let bank = SoundBank::try_from_bytes(&bank_bytes).expect("parse bank");
        println!("bank samples: {:?}", bank.samples_root.samples.iter().map(|s| &s.sample).collect::<Vec<_>>());
        let node = h.files().iter().find(|f| f.raw_name().eq_ignore_ascii_case("NightWaveRadioStaticStartA.wav")).cloned().expect("wav node");
        let (audio_bytes, fname) = pkg.decompress_audio(&node).expect("decompress_audio");
        println!("audio: fname={fname}, len={}, magic={:02X?}", audio_bytes.len(), &audio_bytes[..audio_bytes.len().min(12)]);
        let dec = decode_in_memory(&audio_bytes, &fname);
        println!("decode_in_memory: {:?}", dec.as_ref().map(|(s, sr, ch)| (s.len(), *sr, *ch)));
        drop(pkg);
        let st = cat.load_stinger(sound_ref);
        println!("cat.load_stinger({sound_ref}) = {:?}", st.as_ref().map(|(s, sr, ch)| (s.len(), *sr, *ch)));
        assert!(st.is_some(), "cat.load_stinger returned None!");
    }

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

    #[test]
    fn repro_load_soulframe_catalog_and_track() {
        let dir = Path::new(r"D:\soulframe\Soulframe\Downloaded\Public\Cache.Windows");
        if !dir.exists() {
            return;
        }
        let catalog = CacheCatalog::open_with_progress(dir, |_, _| {}).expect("open soulframe catalog");
        assert_eq!(catalog.game, GameKind::Soulframe);
        println!(
            "Soulframe: game={:?}, entries={}, seq={}, mtm={}, dialogs={}, level_refs={}",
            catalog.game,
            catalog.entries.len(),
            catalog.sequencers.len(),
            catalog.multi_tracks.len(),
            catalog.dialogs.len(),
            catalog.level_refs.len()
        );
        assert!(!catalog.entries.is_empty(), "Soulframe entries empty");

        let lang_en = crate::languages::load_language_pack(dir, "en").expect("Soulframe EN Languages.bin");
        println!(
            "Soulframe EN Languages.bin: fmt={}, entries={}, subtitles={}, failed={}",
            lang_en.format_version,
            lang_en.entries.len(),
            lang_en.subtitle_count,
            lang_en.failed_count
        );
        assert!(!lang_en.entries.is_empty(), "Soulframe EN entries empty");

        if let Some(entry) = catalog.entries.iter().find(|e| e.is_sequencer) {
            println!("Loading Soulframe sequencer track: {}", entry.path);
            let track = catalog.load_track_with_progress(entry, None, |_, _| {}).expect("load soulframe track");
            println!(
                "Loaded {} stems @ {} Hz ({} ch)",
                track.stems.len(),
                track.sample_rate,
                track.channels
            );
            assert!(!track.stems.is_empty(), "Soulframe track has 0 stems");
        }
    }
}
