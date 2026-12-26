#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod ee_parse;
mod loader;
mod stem_cache;
mod suite_export;
mod video;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread;
use std::time::Instant;

use eframe::egui::{self, Color32, Rounding, Pos2, Rect, RichText, Sense, Stroke, Vec2};

use crate::audio::AudioEngine;
use crate::loader::{CacheCatalog, EntryKind, LoadedTrack};
use crate::stem_cache::{StemCache, StemCacheConfig};
use crate::suite_export::{ExportFormat, SuiteExportJob, SuiteStep};
use crate::video::{VideoEntry, VideoPlayer};

const DEFAULT_CACHE_DIR: &str = r"d:\warframe\Warframe\Downloaded\Public\Cache.Windows";

// Palette
const BG_APP: Color32 = Color32::from_rgb(13, 16, 22);
const BG_PANEL: Color32 = Color32::from_rgb(18, 22, 30);
const BG_CARD: Color32 = Color32::from_rgb(24, 29, 39);
const BG_CARD_DIM: Color32 = Color32::from_rgb(19, 23, 30);
const BORDER_SUBTLE: Color32 = Color32::from_rgb(38, 45, 58);
const TEXT_PRIMARY: Color32 = Color32::from_rgb(235, 240, 248);
const TEXT_MUTED: Color32 = Color32::from_rgb(135, 147, 166);
const ACCENT: Color32 = Color32::from_rgb(56, 189, 248);
const ACCENT_BG: Color32 = Color32::from_rgb(22, 54, 74);
const GREEN: Color32 = Color32::from_rgb(52, 211, 153);
const GREEN_BG: Color32 = Color32::from_rgb(18, 52, 42);
const RED: Color32 = Color32::from_rgb(248, 113, 113);
const RED_BG: Color32 = Color32::from_rgb(56, 24, 29);
const AMBER: Color32 = Color32::from_rgb(251, 191, 36);

const STEM_COLORS: [Color32; 8] = [
    Color32::from_rgb(56, 189, 248),  // cyan
    Color32::from_rgb(167, 139, 250), // violet
    Color32::from_rgb(52, 211, 153),  // emerald
    Color32::from_rgb(251, 191, 36),  // amber
    Color32::from_rgb(244, 114, 182), // pink
    Color32::from_rgb(96, 165, 250),  // blue
    Color32::from_rgb(251, 146, 60),  // orange
    Color32::from_rgb(45, 212, 191),  // teal
];

fn apply_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG_PANEL;
    visuals.panel_fill = BG_APP;
    visuals.faint_bg_color = BG_CARD_DIM;
    visuals.extreme_bg_color = Color32::from_rgb(10, 12, 16);
    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(31, 37, 49);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(42, 50, 66);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.active.bg_fill = ACCENT_BG;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.selection.bg_fill = ACCENT_BG;
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.widgets.inactive.rounding = Rounding::same(6.0);
    visuals.widgets.hovered.rounding = Rounding::same(6.0);
    visuals.widgets.active.rounding = Rounding::same(6.0);
    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    ctx.set_style(style);
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_title("Lotus Media Player")
            .with_inner_size([1360.0, 820.0])
            .with_min_inner_size([960.0, 620.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Lotus Media Player",
        options,
        Box::new(|cc| {
            apply_theme(&cc.egui_ctx);
            Ok(Box::new(MusicPlayerApp::new()))
        }),
    )
}

enum WorkerMsg {
    Progress(f32, String),
    CatalogLoaded(Result<CacheCatalog, String>),
    TrackLoaded {
        entry_idx: usize,
        state_override: Option<usize>,
        preset_override: Option<usize>,
        result: Result<LoadedTrack, String>,
    },
    SuiteExported(Result<PathBuf, String>),
    VideosScanned(Result<Vec<VideoEntry>, String>),
    VideoReady {
        entry_idx: usize,
        result: Result<(String, PathBuf, video::BinkInfo), String>,
    },
}

struct LoadingState {
    kind: &'static str,
    progress: f32,
    message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FadeMode {
    Instant,
    Fast,
    Game,
}

impl FadeMode {
    fn override_secs(self) -> Option<f32> {
        match self {
            Self::Instant => Some(0.05),
            Self::Fast => Some(1.5),
            Self::Game => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LibraryTab {
    Music,
    Videos,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VideoSort {
    Name,
    DurationDesc,
    DurationAsc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VideoAudioFilter {
    All,
    WithAudio,
    Silent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LibraryFilter {
    All,
    Sequencer,
    MultiTrack,
    SingleTrack,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PoolCycleMode {
    Off,
    GameRules,
    ForceSequential,
}

struct MusicPlayerApp {
    cache_dir_input: String,
    export_dir_input: String,
    show_settings: bool,
    library_tab: LibraryTab,
    search: String,
    library_filter: LibraryFilter,
    videos: Vec<VideoEntry>,
    video_sort: VideoSort,
    video_audio_filter: VideoAudioFilter,
    selected_video_idx: Option<usize>,
    video_player: Option<VideoPlayer>,
    video_texture: Option<egui::TextureHandle>,
    video_last_frame_idx: u32,
    video_fullscreen: bool,
    status: String,
    catalog: Option<CacheCatalog>,
    selected_entry_idx: Option<usize>,
    active_track: Option<Arc<LoadedTrack>>,
    active_state_idx: Option<usize>,
    active_preset_idx: Option<usize>,
    fade_mode: FadeMode,
    pool_cycle_mode: PoolCycleMode,
    pool_next_switch_at: Option<Instant>,
    pool_cursor: usize,
    audio: Option<AudioEngine>,
    sim_enabled: bool,
    sim_alerted: i32,
    sim_distance: i32,
    last_sim_eval: Instant,
    worker_rx: Option<Receiver<WorkerMsg>>,
    loading: Option<LoadingState>,
    stem_cache: StemCache,
    stem_cache_disk_enabled: bool,
    stem_cache_dir_input: String,
    stem_cache_max_ram: usize,
    // Suite export window state
    show_suite_export: bool,
    suite_steps: Vec<SuiteStep>,
    suite_format: ExportFormat,
    suite_use_game_fades: bool,
    suite_custom_fade_secs: f32,
    suite_filename: String,
    suite_master_volume: f32,
    suite_status: String,
    seek_preview_secs: Option<f32>,
}

impl MusicPlayerApp {
    fn new() -> Self {
        let (audio, audio_status) = match AudioEngine::new() {
            Ok(engine) => (Some(engine), "Ready — click Load Cache".to_string()),
            Err(err) => (None, format!("Audio unavailable: {err:#}")),
        };
        let default_sc = StemCacheConfig::default();
        Self {
            cache_dir_input: DEFAULT_CACHE_DIR.to_string(),
            export_dir_input: "exports".to_string(),
            show_settings: true,
            library_tab: LibraryTab::Music,
            search: String::new(),
            library_filter: LibraryFilter::All,
            videos: Vec::new(),
            video_sort: VideoSort::Name,
            video_audio_filter: VideoAudioFilter::All,
            selected_video_idx: None,
            video_player: None,
            video_texture: None,
            video_last_frame_idx: u32::MAX,
            video_fullscreen: false,
            status: audio_status,
            catalog: None,
            selected_entry_idx: None,
            active_track: None,
            active_state_idx: None,
            active_preset_idx: None,
            fade_mode: FadeMode::Fast,
            pool_cycle_mode: PoolCycleMode::GameRules,
            pool_next_switch_at: None,
            pool_cursor: 0,
            audio,
            sim_enabled: false,
            sim_alerted: 0,
            sim_distance: 25,
            last_sim_eval: Instant::now(),
            worker_rx: None,
            loading: None,
            stem_cache_disk_enabled: default_sc.disk_enabled,
            stem_cache_dir_input: default_sc.disk_dir.to_string_lossy().to_string(),
            stem_cache_max_ram: default_sc.max_ram_tracks,
            stem_cache: StemCache::new(default_sc),
            show_suite_export: false,
            suite_steps: Vec::new(),
            suite_format: ExportFormat::MkaFlac,
            suite_use_game_fades: true,
            suite_custom_fade_secs: 6.0,
            suite_filename: "suite".to_string(),
            suite_master_volume: 0.9,
            suite_status: String::new(),
            seek_preview_secs: None,
        }
    }

    fn init_suite_steps_for_track(&mut self, track: &LoadedTrack, reverse_buildup: bool) {
        let full_dur = (track.loop_frames as f32 / track.sample_rate.max(1) as f32).max(1.0);
        let mut steps = Vec::new();
        if let Some(ref seq) = track.sequencer {
            for q in &seq.queries {
                let first_p = q.fader_presets.first().copied().unwrap_or(0);
                steps.push(SuiteStep {
                    enabled: true,
                    state_idx: q.index,
                    state_name: q.preset_name.clone(),
                    preset_idx: first_p,
                    duration_secs: full_dur,
                });
            }
            if reverse_buildup {
                steps.reverse();
            }
        } else {
            for (pi, _) in track.multi_track.fader_presets.iter().enumerate() {
                steps.push(SuiteStep {
                    enabled: true,
                    state_idx: pi,
                    state_name: format!("Preset {pi}"),
                    preset_idx: pi,
                    duration_secs: full_dur,
                });
            }
        }
        self.suite_steps = steps;
        self.suite_filename = format!("{}_suite", track.title);
    }

    fn start_suite_export(&mut self) {
        if self.is_busy() {
            return;
        }
        let Some(track) = self.active_track.clone() else {
            return;
        };
        let ext = self.suite_format.extension();
        let clean_name = self.suite_filename.trim();
        let base_name = if clean_name.is_empty() {
            format!("{}_suite", track.title)
        } else {
            clean_name.to_string()
        };
        let out_path = PathBuf::from(&self.export_dir_input).join(format!("{base_name}.{ext}"));
        let job = SuiteExportJob {
            out_path: out_path.clone(),
            format: self.suite_format,
            steps: self.suite_steps.clone(),
            use_game_fades: self.suite_use_game_fades,
            custom_fade_secs: self.suite_custom_fade_secs,
            master_volume: self.suite_master_volume,
        };
        let (tx, rx) = mpsc::channel();
        self.worker_rx = Some(rx);
        self.loading = Some(LoadingState {
            kind: "Exporting Suite",
            progress: 0.02,
            message: format!("Starting export to {}...", out_path.display()),
        });
        self.suite_status = "Exporting...".to_string();

        thread::spawn(move || {
            let res = suite_export::render_suite(&track, &job, |p, msg| {
                let _ = tx.send(WorkerMsg::Progress(p, msg));
            })
            .map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerMsg::SuiteExported(res));
        });
    }

    fn is_busy(&self) -> bool {
        self.loading.is_some()
    }

    fn load_catalog(&mut self) {
        if self.is_busy() {
            return;
        }
        let path = PathBuf::from(self.cache_dir_input.trim());
        let (tx, rx) = mpsc::channel();
        self.worker_rx = Some(rx);
        self.loading = Some(LoadingState {
            kind: "Loading Cache",
            progress: 0.02,
            message: "Starting cache scan...".to_string(),
        });
        self.status = "Loading cache...".to_string();

        thread::spawn(move || {
            let vids = video::scan_videos(&path).map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerMsg::VideosScanned(vids));
            let res = CacheCatalog::open_with_progress(&path, |p, msg| {
                let _ = tx.send(WorkerMsg::Progress(p, msg));
            })
            .map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerMsg::CatalogLoaded(res));
        });
    }

    fn select_video(&mut self, idx: usize) {
        if self.is_busy() {
            return;
        }
        let Some(entry) = self.videos.get(idx).cloned() else {
            return;
        };
        let cache_dir = PathBuf::from(self.cache_dir_input.trim());
        let sc = self.stem_cache.clone();
        let title = entry.display_name.clone();

        // Pause audio when switching to video player.
        if let Some(ref audio) = self.audio {
            audio.state.lock().playing = false;
        }

        let (tx, rx) = mpsc::channel();
        self.worker_rx = Some(rx);
        self.loading = Some(LoadingState {
            kind: "Loading Video",
            progress: 0.15,
            message: format!("Extracting '{title}.bk2'..."),
        });
        self.status = format!("Loading video '{title}'...");

        thread::spawn(move || {
            let res = (|| -> anyhow::Result<(String, PathBuf, video::BinkInfo)> {
                let file_name = format!("{}.bk2", entry.display_name);
                let cfg = sc.config();
                let disk_dir = cfg.disk_dir.join("videos");
                let _ = std::fs::create_dir_all(&disk_dir);
                let bk2_path = disk_dir.join(&file_name);

                let bytes = if cfg.disk_enabled && bk2_path.is_file() {
                    let existing = std::fs::read(&bk2_path)?;
                    if existing.len() as u64 == entry.size_bytes {
                        existing
                    } else {
                        let b = video::extract_video_bytes(&cache_dir, &entry)?;
                        let _ = std::fs::write(&bk2_path, &b);
                        b
                    }
                } else {
                    let b = video::extract_video_bytes(&cache_dir, &entry)?;
                    let _ = std::fs::write(&bk2_path, &b);
                    b
                };

                let info = video::BinkInfo::parse_header(&bytes)
                    .ok_or_else(|| anyhow::anyhow!("Invalid Bink 2 header in {file_name}"))?;
                Ok((entry.display_name.clone(), bk2_path, info))
            })()
            .map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerMsg::VideoReady {
                entry_idx: idx,
                result: res,
            });
        });
    }

    fn select_track(&mut self, idx: usize) {
        if self.is_busy() {
            return;
        }
        let Some(ref catalog) = self.catalog else {
            return;
        };
        let Some(entry) = catalog.entries.get(idx).cloned() else {
            return;
        };
        let catalog_bg = catalog.clone();
        let cache_bg = self.stem_cache.clone();
        let title = entry.display_name.clone();

        let (tx, rx) = mpsc::channel();
        self.worker_rx = Some(rx);
        self.loading = Some(LoadingState {
            kind: "Loading Track",
            progress: 0.02,
            message: format!("Loading '{title}'..."),
        });
        self.status = format!("Loading '{title}'...");

        thread::spawn(move || {
            let res = catalog_bg
                .load_track_with_progress(&entry, Some(&cache_bg), |p, msg| {
                    let _ = tx.send(WorkerMsg::Progress(p, msg));
                })
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerMsg::TrackLoaded {
                entry_idx: idx,
                state_override: None,
                preset_override: None,
                result: res,
            });
        });
    }

    fn poll_worker(&mut self) {
        let mut done = false;
        let mut loaded_track_msg = None;

        if let Some(ref rx) = self.worker_rx {
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    WorkerMsg::Progress(p, text) => {
                        if let Some(ref mut l) = self.loading {
                            l.progress = p.clamp(0.0, 1.0);
                            l.message = text.clone();
                        }
                        self.status = text;
                    }
                    WorkerMsg::CatalogLoaded(res) => {
                        done = true;
                        match res {
                            Ok(catalog) => {
                                let count = catalog.entries.len();
                                let cache_info = catalog.cache_status.clone();
                                self.catalog = Some(catalog);
                                self.show_settings = false;
                                self.status = format!("{count} items ({cache_info}) — pick a track on the left");
                            }
                            Err(err) => {
                                self.status = format!("Error: {err}");
                            }
                        }
                    }
                    WorkerMsg::TrackLoaded {
                        entry_idx,
                        state_override,
                        preset_override,
                        result,
                    } => {
                        done = true;
                        loaded_track_msg = Some((entry_idx, state_override, preset_override, result));
                    }
                    WorkerMsg::VideosScanned(res) => {
                        if let Ok(vids) = res {
                            self.videos = vids;
                        }
                    }
                    WorkerMsg::VideoReady { entry_idx, result } => {
                        done = true;
                        match result {
                            Ok((title, bk2_path, info)) => {
                                let cache_dir = PathBuf::from(self.cache_dir_input.trim());
                                match video::find_bink_dll(&cache_dir) {
                                    Some(dll) => match VideoPlayer::start(title.clone(), bk2_path, dll, info) {
                                        Ok(player) => {
                                            self.selected_video_idx = Some(entry_idx);
                                            self.video_texture = None;
                                            self.video_last_frame_idx = u32::MAX;
                                            self.status = format!(
                                                "Video: {title} ({}x{} @ {:.1} fps)",
                                                info.width, info.height, info.fps
                                            );
                                            self.video_player = Some(player);
                                        }
                                        Err(err) => {
                                            self.status = format!("Video start failed: {err:#}");
                                        }
                                    },
                                    None => {
                                        self.status = format!(
                                            "bink2w64.dll not found at ..\\Tools\\Bink2\\bink2w64.dll (saved {})",
                                            bk2_path.display()
                                        );
                                    }
                                }
                            }
                            Err(err) => {
                                self.status = format!("Video load failed: {err}");
                            }
                        }
                    }
                    WorkerMsg::SuiteExported(res) => {
                        done = true;
                        match res {
                            Ok(path) => {
                                let msg = format!("Suite exported: {}", path.display());
                                self.status = msg.clone();
                                self.suite_status = msg;
                            }
                            Err(err) => {
                                let msg = format!("Suite export failed: {err}");
                                self.status = msg.clone();
                                self.suite_status = msg;
                            }
                        }
                    }
                }
            }
        }

        if done {
            self.worker_rx = None;
            self.loading = None;
        }

        if let Some((idx, state_override, preset_override, res)) = loaded_track_msg {
            match res {
                Ok(track) => {
                    let initial_state = state_override.or_else(|| {
                        track.sequencer.as_ref().and_then(|s| {
                            s.queries
                                .iter()
                                .position(|q| q.preset_name.eq_ignore_ascii_case("GeneralAmbient"))
                                .or_else(|| (!s.queries.is_empty()).then_some(0))
                        })
                    });
                    let initial_preset = preset_override
                        .or_else(|| {
                            initial_state.and_then(|si| {
                                track
                                    .sequencer
                                    .as_ref()?
                                    .queries
                                    .get(si)?
                                    .fader_presets
                                    .first()
                                    .copied()
                            })
                        })
                        .or_else(|| (!track.multi_track.fader_presets.is_empty()).then_some(0));

                    let track = Arc::new(track);
                    if let Some(ref audio) = self.audio {
                        audio.load_track(Arc::clone(&track), initial_preset);
                    }
                    self.status = format!(
                        "{} · {} stems · {} Hz · Lossless",
                        track.title,
                        track.stems.len(),
                        track.sample_rate
                    );
                    self.selected_entry_idx = Some(idx);
                    self.active_state_idx = initial_state;
                    self.active_preset_idx = initial_preset;
                    self.active_track = Some(track);
                    self.pool_cursor = 0;
                    self.schedule_next_pool_switch();
                }
                Err(err) => {
                    self.status = format!("Load failed: {err}");
                }
            }
        }
    }

    fn visible_indices(&self) -> Vec<usize> {
        let Some(ref catalog) = self.catalog else {
            return Vec::new();
        };
        let filter = self.search.to_lowercase();
        let kind_filter = self.library_filter;
        catalog
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                let kind_ok = match kind_filter {
                    LibraryFilter::All => true,
                    LibraryFilter::Sequencer => e.kind == EntryKind::Sequencer,
                    LibraryFilter::MultiTrack => e.kind == EntryKind::MultiTrack,
                    LibraryFilter::SingleTrack => e.kind == EntryKind::SingleTrack,
                };
                let text_ok = filter.is_empty()
                    || e.display_name.to_lowercase().contains(&filter)
                    || e.path.to_lowercase().contains(&filter);
                kind_ok && text_ok
            })
            .map(|(i, _)| i)
            .collect()
    }

    fn step_track(&mut self, delta: isize) {
        if self.is_busy() {
            return;
        }
        let visible = self.visible_indices();
        if visible.is_empty() {
            return;
        }
        let next_pos = match self
            .selected_entry_idx
            .and_then(|sel| visible.iter().position(|&i| i == sel))
        {
            Some(pos) => (pos as isize + delta).rem_euclid(visible.len() as isize) as usize,
            None => 0,
        };
        self.select_track(visible[next_pos]);
    }

    fn switch_state(&mut self, state_idx: usize, preset_override: Option<usize>, restart_instant: bool) {
        let Some(track) = self.active_track.clone() else {
            return;
        };
        let Some(seq) = track.sequencer.as_ref() else {
            return;
        };
        let Some(query) = seq.queries.get(state_idx) else {
            return;
        };
        let Some(preset_idx) = preset_override.or_else(|| query.fader_presets.first().copied()) else {
            return;
        };

        // If this state references a different MultiTrackMusic (e.g. RailjackOneCmbt <-> RailjackOneAmb),
        // load that track in the background (or instantly from RAM cache) while keeping the sequencer!
        if !query.multi_track_music.is_empty() {
            let target_mtm = CacheCatalog::resolve_mtm_path(&seq.path, &query.multi_track_music);
            if !target_mtm.eq_ignore_ascii_case(&track.multi_track.path) {
                if self.is_busy() {
                    return;
                }
                if let Some(ref catalog) = self.catalog {
                    let catalog_bg = catalog.clone();
                    let cache_bg = self.stem_cache.clone();
                    let seq_owned = seq.clone();
                    let entry_idx = self.selected_entry_idx.unwrap_or(0);
                    let title = query.preset_name.clone();
                    let (tx, rx) = mpsc::channel();
                    self.worker_rx = Some(rx);
                    self.loading = Some(LoadingState {
                        kind: "Switching MultiTrackMusic",
                        progress: 0.05,
                        message: format!("Loading '{title}' stems..."),
                    });
                    self.status = format!("Switching to {target_mtm}...");
                    thread::spawn(move || {
                        let res = catalog_bg
                            .load_multi_track_with_progress(
                                &target_mtm,
                                &title,
                                Some(seq_owned),
                                Some(&cache_bg),
                                |p, msg| {
                                    let _ = tx.send(WorkerMsg::Progress(p, msg));
                                },
                            )
                            .map_err(|e| format!("{e:#}"));
                        let _ = tx.send(WorkerMsg::TrackLoaded {
                            entry_idx,
                            state_override: Some(state_idx),
                            preset_override: Some(preset_idx),
                            result: res,
                        });
                    });
                }
                return;
            }
        }

        let Some(preset) = track.multi_track.fader_presets.get(preset_idx) else {
            return;
        };

        self.pool_cursor = query
            .fader_presets
            .iter()
            .position(|&p| p == preset_idx)
            .unwrap_or(0);

        if restart_instant {
            let label = format!("{} · P{preset_idx}", query.preset_name);
            if let Some(ref audio) = self.audio {
                audio.restart_with_preset(preset, label);
            }
            self.active_state_idx = Some(state_idx);
            self.active_preset_idx = Some(preset_idx);
            self.schedule_next_pool_switch();
            return;
        }

        let transition = if self.fade_mode == FadeMode::Game {
            self.active_state_idx
                .map(|from| seq.transition_for(from, state_idx))
        } else {
            None
        };
        let mut preset_owned = preset.clone();
        if let Some(secs) = self.fade_mode.override_secs() {
            preset_owned.transition_in_time = secs;
        }
        let label = format!("{} · P{preset_idx}", query.preset_name);
        if let Some(ref audio) = self.audio {
            audio.apply_preset(&preset_owned, transition, label);
        }
        self.active_state_idx = Some(state_idx);
        self.active_preset_idx = Some(preset_idx);
        self.schedule_next_pool_switch();
    }

    fn schedule_next_pool_switch(&mut self) {
        let Some(track) = self.active_track.as_ref() else {
            self.pool_next_switch_at = None;
            return;
        };
        let Some(si) = self.active_state_idx else {
            self.pool_next_switch_at = None;
            return;
        };
        let Some(q) = track.sequencer.as_ref().and_then(|s| s.queries.get(si)) else {
            self.pool_next_switch_at = None;
            return;
        };
        if q.fader_presets.len() <= 1 {
            self.pool_next_switch_at = None;
            return;
        }
        let should_cycle = match self.pool_cycle_mode {
            PoolCycleMode::Off => false,
            PoolCycleMode::GameRules => q.randomized_fader_preset,
            PoolCycleMode::ForceSequential => true,
        };
        if !should_cycle {
            self.pool_next_switch_at = None;
            return;
        }
        let min_s = q.randomize_fader_time.0.max(0) as u64;
        let max_s = q.randomize_fader_time.1.max(min_s as i32) as u64;
        let wait_secs = if max_s == 0 {
            15
        } else if min_s == max_s {
            min_s
        } else {
            // Simple deterministic jitter using current subsec nanos (no extra rand dep).
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos() as u64)
                .unwrap_or(0);
            min_s + (nanos % (max_s - min_s + 1))
        };
        self.pool_next_switch_at = Some(Instant::now() + std::time::Duration::from_secs(wait_secs));
    }

    fn tick_pool_cycle(&mut self) {
        let Some(due) = self.pool_next_switch_at else {
            return;
        };
        if Instant::now() < due {
            return;
        }
        let Some(track) = self.active_track.clone() else {
            return;
        };
        let Some(si) = self.active_state_idx else {
            return;
        };
        let Some(q) = track.sequencer.as_ref().and_then(|s| s.queries.get(si)) else {
            return;
        };
        if q.fader_presets.len() <= 1 {
            self.pool_next_switch_at = None;
            return;
        }
        let next_pos = match self.pool_cycle_mode {
            PoolCycleMode::GameRules => {
                // Pick a different preset from the pool using subsec nanos.
                let nanos = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.subsec_nanos() as usize)
                    .unwrap_or(1);
                let offset = 1 + (nanos % (q.fader_presets.len() - 1));
                (self.pool_cursor + offset) % q.fader_presets.len()
            }
            PoolCycleMode::ForceSequential => (self.pool_cursor + 1) % q.fader_presets.len(),
            PoolCycleMode::Off => return,
        };
        self.pool_cursor = next_pos;
        let next_preset_idx = q.fader_presets[next_pos];
        if let Some(preset) = track.multi_track.fader_presets.get(next_preset_idx) {
            let mut preset_owned = preset.clone();
            if let Some(secs) = self.fade_mode.override_secs() {
                preset_owned.transition_in_time = secs;
            }
            let label = format!("{} · P{next_preset_idx} (pool)", q.preset_name);
            if let Some(ref audio) = self.audio {
                audio.apply_preset(&preset_owned, None, label);
            }
            self.active_preset_idx = Some(next_preset_idx);
        }
        self.schedule_next_pool_switch();
    }

    fn switch_preset(&mut self, preset_idx: usize) {
        let Some(track) = self.active_track.clone() else {
            return;
        };
        let Some(preset) = track.multi_track.fader_presets.get(preset_idx) else {
            return;
        };
        let label = format!("Preset P{preset_idx}");
        if let Some(ref audio) = self.audio {
            audio.restart_with_preset(preset, label);
        }
        self.active_preset_idx = Some(preset_idx);
    }

    fn tick_simulator(&mut self) {
        if !self.sim_enabled || self.last_sim_eval.elapsed().as_secs_f32() < 0.35 {
            return;
        }
        self.last_sim_eval = Instant::now();
        let Some(track) = self.active_track.clone() else {
            return;
        };
        let Some(seq) = track.sequencer.as_ref() else {
            return;
        };

        let cur = self.active_state_idx;
        let matched = seq.queries.iter().position(|q| {
            let alerted_ok =
                self.sim_alerted >= q.alerted_agents.0 && self.sim_alerted <= q.alerted_agents.1;
            let dist_ok = self.sim_distance >= q.nearness_threshold.0
                && self.sim_distance <= q.nearness_threshold.1;
            let prev_ok = q.valid_previous_states.is_empty()
                || cur.is_some_and(|c| q.valid_previous_states.contains(&c));
            alerted_ok && dist_ok && prev_ok
        });

        if let Some(next_idx) = matched {
            if Some(next_idx) != self.active_state_idx {
                self.switch_state(next_idx, None, false);
            }
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        let mut toggle_play = false;
        let mut seek_delta = 0.0f64;
        let mut step_delta = 0isize;

        ctx.input(|i| {
            if i.key_pressed(egui::Key::Space) {
                toggle_play = true;
            }
            if i.key_pressed(egui::Key::ArrowLeft) {
                seek_delta = -5.0;
            }
            if i.key_pressed(egui::Key::ArrowRight) {
                seek_delta = 5.0;
            }
            if i.key_pressed(egui::Key::N) {
                step_delta = 1;
            }
            if i.key_pressed(egui::Key::P) {
                step_delta = -1;
            }
        });

        if let Some(ref audio) = self.audio {
            if toggle_play {
                let mut s = audio.state.lock();
                s.playing = !s.playing;
            }
            if seek_delta != 0.0 {
                let mut s = audio.state.lock();
                if let Some(ref tr) = s.track {
                    s.frame_pos_f64 = (s.frame_pos_f64 + seek_delta * tr.sample_rate as f64)
                        .clamp(0.0, tr.loop_frames as f64);
                    s.seek_ramp = 0.0;
                }
            }
        }
        if step_delta != 0 {
            self.step_track(step_delta);
        }
    }
}

fn fmt_time(secs: f32) -> String {
    let total = secs.max(0.0) as u32;
    format!("{}:{:02}", total / 60, total % 60)
}

fn common_stem_prefix<'a>(stems: &'a [crate::loader::LoadedStem]) -> &'a str {
    let Some(first) = stems.first().map(|s| s.name.as_str()) else {
        return "";
    };
    if stems.len() == 1 {
        return "";
    }
    let mut prefix_len = first.len();
    for s in &stems[1..] {
        prefix_len = first
            .chars()
            .zip(s.name.chars())
            .take(prefix_len)
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum();
    }
    // Avoid stripping inside a stem name word if it doesn't shorten meaningfully.
    if prefix_len < 4 {
        ""
    } else {
        &first[..prefix_len]
    }
}

fn stem_display_name<'a>(prefix: &str, stem_name: &'a str) -> &'a str {
    let stripped = if !prefix.is_empty() {
        stem_name.strip_prefix(prefix).unwrap_or(stem_name)
    } else {
        stem_name
    }
    .trim_start_matches(['_', '-']);
    if stripped.is_empty() {
        stem_name
    } else {
        stripped
    }
}

fn stem_col_abbr(short: &str, fallback_idx: usize) -> String {
    let chars: Vec<char> = short.chars().collect();
    if chars.is_empty() {
        format!("S{fallback_idx}")
    } else if chars.len() <= 3 {
        short.to_string()
    } else {
        let last = *chars.last().unwrap();
        if last.is_ascii_digit() || (short.starts_with("Perc") && chars.len() == 5) {
            let prefix: String = chars[..2].iter().collect();
            format!("{prefix}{last}")
        } else {
            chars[..3].iter().collect()
        }
    }
}

fn friendly_start_pick(raw: &str) -> &str {
    match raw.trim() {
        "STPM_NO_REPEAT_UNTIL_LOOP" => "Shuffle start (no repeat per loop)",
        "STPM_RANDOM" => "Random start",
        "STPM_IN_ORDER" => "Sequential start",
        "STPM_BEGINNING" => "Start at beginning",
        other => other,
    }
}

// ── Vector icon widgets (zero missing Unicode glyphs) ─────────────────────────

fn icon_button(
    ui: &mut egui::Ui,
    size: Vec2,
    filled: bool,
    enabled: bool,
    tooltip: &str,
    draw_icon: impl FnOnce(&egui::Painter, Rect, Color32),
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let bg = if !enabled {
        Color32::from_rgb(24, 28, 36)
    } else if filled {
        if resp.hovered() {
            Color32::from_rgb(90, 205, 255)
        } else {
            ACCENT
        }
    } else if resp.hovered() {
        Color32::from_rgb(42, 50, 66)
    } else {
        Color32::from_rgb(30, 36, 48)
    };
    let fg = if !enabled {
        Color32::from_rgb(75, 84, 100)
    } else if filled {
        Color32::from_rgb(10, 14, 20)
    } else {
        TEXT_PRIMARY
    };

    let rounding = Rounding::same(size.y * 0.5);
    ui.painter().rect_filled(rect, rounding, bg);
    draw_icon(ui.painter(), rect, fg);
    resp.on_hover_text(tooltip)
}

fn draw_play(p: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let r = rect.height() * 0.23;
    p.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(c.x - r * 0.65, c.y - r),
            Pos2::new(c.x - r * 0.65, c.y + r),
            Pos2::new(c.x + r * 1.05, c.y),
        ],
        color,
        Stroke::NONE,
    ));
}

fn draw_pause(p: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let h = rect.height() * 0.42;
    let w = rect.width() * 0.13;
    let gap = w * 0.7;
    let r = Rounding::same(1.0);
    p.rect_filled(
        Rect::from_center_size(Pos2::new(c.x - gap - w * 0.5, c.y), Vec2::new(w, h)),
        r,
        color,
    );
    p.rect_filled(
        Rect::from_center_size(Pos2::new(c.x + gap + w * 0.5, c.y), Vec2::new(w, h)),
        r,
        color,
    );
}

fn draw_stop(p: &egui::Painter, rect: Rect, color: Color32) {
    let side = rect.height() * 0.34;
    p.rect_filled(
        Rect::from_center_size(rect.center(), Vec2::splat(side)),
        Rounding::same(2.0),
        color,
    );
}

fn draw_prev(p: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let r = rect.height() * 0.22;
    let bar = Rect::from_center_size(Pos2::new(c.x - r * 0.85, c.y), Vec2::new(2.5, r * 2.0));
    p.rect_filled(bar, Rounding::same(1.0), color);
    p.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(c.x + r * 0.9, c.y - r),
            Pos2::new(c.x + r * 0.9, c.y + r),
            Pos2::new(c.x - r * 0.55, c.y),
        ],
        color,
        Stroke::NONE,
    ));
}

fn draw_next(p: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let r = rect.height() * 0.22;
    let bar = Rect::from_center_size(Pos2::new(c.x + r * 0.85, c.y), Vec2::new(2.5, r * 2.0));
    p.rect_filled(bar, Rounding::same(1.0), color);
    p.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(c.x - r * 0.9, c.y - r),
            Pos2::new(c.x - r * 0.9, c.y + r),
            Pos2::new(c.x + r * 0.55, c.y),
        ],
        color,
        Stroke::NONE,
    ));
}

fn status_cell_pill(ui: &mut egui::Ui, on: bool, active_row: bool, enabled: bool) -> egui::Response {
    let size = Vec2::new(26.0, 20.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let (bg, fg, border) = if !enabled {
        let dim_fg = Color32::from_rgb(65, 72, 86);
        (
            Color32::from_rgb(20, 23, 29),
            dim_fg,
            Stroke::new(0.5_f32, Color32::from_rgb(38, 43, 52)),
        )
    } else if on {
        let bg = if active_row {
            Color32::from_rgb(24, 78, 60)
        } else {
            GREEN_BG
        };
        let fg = GREEN;
        let b = if active_row {
            Stroke::new(1.0_f32, fg)
        } else {
            Stroke::new(0.5_f32, Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), 80))
        };
        (bg, fg, b)
    } else {
        let bg = if active_row {
            Color32::from_rgb(76, 32, 38)
        } else {
            RED_BG
        };
        let fg = RED;
        let b = if active_row {
            Stroke::new(1.0_f32, fg)
        } else {
            Stroke::new(0.5_f32, Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), 80))
        };
        (bg, fg, b)
    };
    let p = ui.painter();
    p.rect_filled(rect, Rounding::same(5.0), bg);
    p.rect_stroke(rect, Rounding::same(5.0), border);

    let c = rect.center();
    let stroke = Stroke::new(2.0_f32, fg);
    if on {
        // Crisp checkmark
        p.line_segment([Pos2::new(c.x - 5.0, c.y + 0.5), Pos2::new(c.x - 1.5, c.y + 4.0)], stroke);
        p.line_segment([Pos2::new(c.x - 1.5, c.y + 4.0), Pos2::new(c.x + 5.5, c.y - 3.5)], stroke);
    } else {
        // Crisp X
        p.line_segment([Pos2::new(c.x - 4.0, c.y - 4.0), Pos2::new(c.x + 4.0, c.y + 4.0)], stroke);
        p.line_segment([Pos2::new(c.x + 4.0, c.y - 4.0), Pos2::new(c.x - 4.0, c.y + 4.0)], stroke);
    }
    resp
}

fn draw_meter_bar(ui: &mut egui::Ui, value: f32, width: f32, height: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let p = ui.painter();
    let r = Rounding::same(height * 0.5);
    p.rect_filled(rect, r, Color32::from_rgb(15, 18, 24));
    let frac = value.clamp(0.0, 1.0);
    if frac > 0.005 {
        let fill = Rect::from_min_size(rect.min, Vec2::new((rect.width() * frac).max(height), height));
        p.rect_filled(fill, r, color);
    }
}

// ── Folder tree browser ────────────────────────────────────────────────────────

#[derive(Default)]
struct FolderNode {
    folders: BTreeMap<String, FolderNode>,
    entries: Vec<usize>,
}

impl FolderNode {
    fn insert(&mut self, parts: &[&str], entry_idx: usize) {
        if let Some((first, rest)) = parts.split_first() {
            self.folders
                .entry((*first).to_string())
                .or_default()
                .insert(rest, entry_idx);
        } else {
            self.entries.push(entry_idx);
        }
    }

    fn render(
        &self,
        ui: &mut egui::Ui,
        catalog: &CacheCatalog,
        selected_idx: Option<usize>,
        busy: bool,
        force_open: bool,
        clicked: &mut Option<usize>,
        depth: usize,
    ) {
        for (name, child) in &self.folders {
            let default_open = force_open || depth < 2 || name.eq_ignore_ascii_case("DynamicMusic");
            let mut header = egui::CollapsingHeader::new(RichText::new(name).color(TEXT_PRIMARY))
                .id_salt((depth, name))
                .default_open(default_open);
            if force_open {
                header = header.open(Some(true));
            }
            header.show(ui, |ui| {
                child.render(ui, catalog, selected_idx, busy, force_open, clicked, depth + 1);
            });
        }
        for &idx in &self.entries {
            let entry = &catalog.entries[idx];
            let selected = selected_idx == Some(idx);
            let fill = if selected { ACCENT_BG } else { Color32::TRANSPARENT };
            let (badge, badge_col, badge_bg) = match entry.kind {
                EntryKind::Sequencer => ("SEQ", ACCENT, Color32::from_rgb(18, 46, 66)),
                EntryKind::MultiTrack => ("MTM", GREEN, GREEN_BG),
                EntryKind::SingleTrack => ("TRK", AMBER, Color32::from_rgb(56, 44, 18)),
            };
            let text_col = if selected { badge_col } else { TEXT_PRIMARY };

            let resp = egui::Frame::none()
                .fill(fill)
                .rounding(Rounding::same(5.0))
                .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (irec, _) = ui.allocate_exact_size(Vec2::new(28.0, 15.0), Sense::hover());
                        let p = ui.painter();
                        p.rect_filled(irec, Rounding::same(4.0), badge_bg);
                        p.text(
                            irec.center(),
                            egui::Align2::CENTER_CENTER,
                            badge,
                            egui::FontId::proportional(9.0),
                            badge_col,
                        );
                        ui.label(RichText::new(&entry.display_name).color(text_col));
                    });
                })
                .response
                .interact(Sense::click())
                .on_hover_text(format!("{}\nParent: {}", entry.path, entry.parent));
            if resp.clicked() && !busy {
                *clicked = Some(idx);
            }
        }
    }
}

impl eframe::App for MusicPlayerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_worker();
        self.tick_simulator();
        self.tick_pool_cycle();
        self.handle_shortcuts(ctx);

        let mut toggle_fs = false;
        ctx.input(|i| {
            if i.key_pressed(egui::Key::F11) {
                toggle_fs = true;
            }
            if i.key_pressed(egui::Key::Escape) && self.video_fullscreen {
                toggle_fs = true;
            }
        });
        if toggle_fs && self.library_tab == LibraryTab::Videos {
            self.video_fullscreen = !self.video_fullscreen;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.video_fullscreen));
        }

        let video_active = self.library_tab == LibraryTab::Videos && self.video_player.is_some();
        ctx.request_repaint_after(std::time::Duration::from_millis(if self.is_busy() || video_active {
            16
        } else {
            33
        }));

        // ── Top Header Bar (hidden in video fullscreen) ─────────────────────────
        if !(self.library_tab == LibraryTab::Videos && self.video_fullscreen) {
        egui::TopBottomPanel::top("top_bar")
            .frame(
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(14.0, 10.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("LOTUS").size(15.0).strong().color(ACCENT));
                    ui.label(RichText::new("Media Player").size(15.0).color(TEXT_PRIMARY));
                    ui.add_space(10.0);
                    if self.is_busy() {
                        ui.spinner();
                    }
                    ui.label(RichText::new(&self.status).size(12.0).color(TEXT_MUTED));

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let settings_label = if self.show_settings {
                            "Hide Settings"
                        } else {
                            "Settings"
                        };
                        if ui
                            .selectable_label(self.show_settings, settings_label)
                            .clicked()
                        {
                            self.show_settings = !self.show_settings;
                        }
                        if let Some(track) = self.active_track.clone() {
                            if ui
                                .button(RichText::new("Export Suite").color(ACCENT).strong())
                                .on_hover_text("Open Suite Exporter: pick one P# per Game State, mix with ingame fades and chapters")
                                .clicked()
                            {
                                if self.suite_steps.is_empty()
                                    || !self.suite_filename.starts_with(&track.title)
                                {
                                    self.init_suite_steps_for_track(&track, true);
                                }
                                self.show_suite_export = !self.show_suite_export;
                            }
                            if ui
                                .button("Export Raw Stems")
                                .on_hover_text("Saves untouched original .opus/.ogg/.wav bytes keeping folder structure (no re-encode)")
                                .clicked()
                            {
                                if let Some(ref catalog) = self.catalog {
                                    let out_dir = PathBuf::from(&self.export_dir_input);
                                    match catalog.export_raw_stems(&track, &out_dir) {
                                        Ok(n) => {
                                            self.status = format!(
                                                "Exported {n} original raw stems to {}",
                                                out_dir.display()
                                            );
                                        }
                                        Err(err) => {
                                            self.status = format!("Export failed: {err:#}");
                                        }
                                    }
                                }
                            }
                        }
                    });
                });

                if self.show_settings {
                    ui.add_space(8.0);
                    egui::Frame::none()
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(egui::Margin::symmetric(12.0, 10.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Cache.Windows").size(12.0).color(TEXT_MUTED));
                                ui.add_enabled(
                                    !self.is_busy(),
                                    egui::TextEdit::singleline(&mut self.cache_dir_input)
                                        .desired_width(390.0),
                                );
                                if ui
                                    .add_enabled(!self.is_busy(), egui::Button::new(RichText::new("Load Cache").strong()))
                                    .clicked()
                                {
                                    self.load_catalog();
                                }
                                ui.add_space(12.0);
                                ui.label(RichText::new("Export dir").size(12.0).color(TEXT_MUTED));
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.export_dir_input)
                                        .desired_width(140.0),
                                );
                            });
                            ui.add_space(4.0);
                            let mut changed = false;
                            ui.horizontal(|ui| {
                                changed |= ui
                                    .checkbox(&mut self.stem_cache_disk_enabled, "Raw disk cache")
                                    .changed();
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.stem_cache_dir_input)
                                        .desired_width(210.0),
                                );
                                changed |= ui
                                    .add(
                                        egui::Slider::new(&mut self.stem_cache_max_ram, 0..=16)
                                            .text("RAM tracks"),
                                    )
                                    .changed();
                                if ui.button("Clear Cache").clicked() {
                                    self.stem_cache.clear_all();
                                    self.status = "Stem cache cleared".to_string();
                                }
                                let (ram_c, ram_m, disk_files, disk_bytes) = self.stem_cache.stats();
                                ui.label(
                                    RichText::new(format!(
                                        "RAM {ram_c}/{ram_m} · Disk {disk_files} files ({:.1} MB)",
                                        disk_bytes as f64 / (1024.0 * 1024.0)
                                    ))
                                    .size(11.5)
                                    .color(TEXT_MUTED),
                                );
                            });
                            if changed {
                                self.stem_cache.set_config(StemCacheConfig {
                                    disk_enabled: self.stem_cache_disk_enabled,
                                    disk_dir: PathBuf::from(self.stem_cache_dir_input.trim()),
                                    max_ram_tracks: self.stem_cache_max_ram,
                                });
                            }
                        });
                }
            });
        }

        // ── Bottom Spotify/DAW Transport Bar (Music tab only — no duplicate controls on Video!) ──
        if self.library_tab == LibraryTab::Music {
        egui::TopBottomPanel::bottom("transport")
            .frame(
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(16.0, 12.0)),
            )
            .show(ctx, |ui| {
                let Some(ref audio) = self.audio else {
                    ui.label("Audio output unavailable.");
                    return;
                };
                let (playing, pos, dur, trans_label, _) = audio.snapshot();
                let has_track = self.active_track.is_some();
                let mut step_delta = 0isize;
                let mut seek_preview = self.seek_preview_secs;

                ui.columns(3, |cols| {
                    // Left: Now Playing
                    cols[0].vertical(|ui| {
                        let title = self
                            .active_track
                            .as_ref()
                            .map(|t| t.title.as_str())
                            .unwrap_or("Nothing playing");
                        ui.label(RichText::new(title).size(14.0).strong().color(TEXT_PRIMARY));
                        ui.label(RichText::new(&trans_label).size(11.5).color(ACCENT));
                    });

                    // Center: Vector transport buttons + seek bar
                    cols[1].vertical_centered(|ui| {
                        ui.horizontal(|ui| {
                            let total_w = 28.0 + 42.0 + 28.0 + 28.0 + 36.0;
                            let pad = ((ui.available_width() - total_w) * 0.5).max(0.0);
                            ui.add_space(pad);

                            if icon_button(
                                ui,
                                Vec2::splat(28.0),
                                false,
                                !self.is_busy() && self.catalog.is_some(),
                                "Previous track (P)",
                                draw_prev,
                            )
                            .clicked()
                            {
                                step_delta = -1;
                            }
                            if icon_button(
                                ui,
                                Vec2::splat(36.0),
                                true,
                                has_track,
                                if playing { "Pause (Space)" } else { "Play (Space)" },
                                if playing { draw_pause } else { draw_play },
                            )
                            .clicked()
                                && has_track
                            {
                                audio.state.lock().playing = !playing;
                            }
                            if icon_button(
                                ui,
                                Vec2::splat(28.0),
                                false,
                                has_track,
                                "Stop",
                                draw_stop,
                            )
                            .clicked()
                                && has_track
                            {
                                let mut s = audio.state.lock();
                                s.playing = false;
                                s.frame_pos_f64 = 0.0;
                            }
                            if icon_button(
                                ui,
                                Vec2::splat(28.0),
                                false,
                                !self.is_busy() && self.catalog.is_some(),
                                "Next track (N)",
                                draw_next,
                            )
                            .clicked()
                            {
                                step_delta = 1;
                            }
                            let mut looping = audio.state.lock().looping;
                            if ui.toggle_value(&mut looping, RichText::new("Loop").size(11.0)).changed() {
                                audio.state.lock().looping = looping;
                            }
                        });

                        ui.horizontal(|ui| {
                            let display_pos = seek_preview.unwrap_or(pos);
                            ui.label(RichText::new(fmt_time(display_pos)).monospace().size(11.5).color(TEXT_MUTED));
                            let mut seek = display_pos;
                            let max_dur = dur.max(0.1);
                            let avail = (ui.available_width() - 52.0).max(80.0);
                            ui.spacing_mut().slider_width = avail;
                            let resp = ui.add_enabled(
                                has_track,
                                egui::Slider::new(&mut seek, 0.0..=max_dur).show_value(false),
                            );
                            if resp.dragged() {
                                // Show target timestamp while dragging without glitching audio.
                                seek_preview = Some(seek);
                            } else if resp.drag_stopped() {
                                audio.seek_to(seek as f64);
                                seek_preview = None;
                            } else if resp.changed() {
                                // Single click directly on the bar.
                                audio.seek_to(seek as f64);
                                seek_preview = None;
                            } else if seek_preview.is_some() {
                                seek_preview = None;
                            }
                            ui.label(RichText::new(fmt_time(dur)).monospace().size(11.5).color(TEXT_MUTED));
                        });
                    });

                    // Right: Master volume
                    cols[2].with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut master = audio.state.lock().master_volume;
                        ui.label(
                            RichText::new(format!("{:.0}%", master * 100.0))
                                .monospace()
                                .size(11.5)
                                .color(TEXT_MUTED),
                        );
                        ui.spacing_mut().slider_width = 120.0;
                        if ui
                            .add(egui::Slider::new(&mut master, 0.0..=1.5).show_value(false))
                            .changed()
                        {
                            audio.state.lock().master_volume = master;
                        }
                        ui.label(RichText::new("Master").size(12.0).color(TEXT_MUTED));
                    });
                });

                self.seek_preview_secs = seek_preview;
                if step_delta != 0 {
                    self.step_track(step_delta);
                }
            });
        }

        // ── Left Folder Tree Browser (hidden in video fullscreen) ───────────────
        if !(self.library_tab == LibraryTab::Videos && self.video_fullscreen) {
        egui::SidePanel::left("browser")
            .resizable(true)
            .default_width(250.0)
            .min_width(190.0)
            .frame(
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(10.0, 12.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("LIBRARY").size(11.0).strong().color(TEXT_MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let vid_label = format!("Videos ({})", self.videos.len());
                        ui.selectable_value(&mut self.library_tab, LibraryTab::Videos, RichText::new(vid_label).size(11.0));
                        ui.selectable_value(&mut self.library_tab, LibraryTab::Music, RichText::new("Music").size(11.0));
                    });
                });
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .desired_width(f32::INFINITY)
                        .hint_text(if self.library_tab == LibraryTab::Videos {
                            "Search videos..."
                        } else {
                            "Search tracks..."
                        }),
                );

                if self.library_tab == LibraryTab::Videos {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.label(RichText::new("Sort:").size(10.5).color(TEXT_MUTED));
                        ui.selectable_value(&mut self.video_sort, VideoSort::Name, RichText::new("Name").size(10.5));
                        ui.selectable_value(&mut self.video_sort, VideoSort::DurationDesc, RichText::new("Len v").size(10.5));
                        ui.selectable_value(&mut self.video_sort, VideoSort::DurationAsc, RichText::new("Len ^").size(10.5));
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.label(RichText::new("Audio:").size(10.5).color(TEXT_MUTED));
                        ui.selectable_value(&mut self.video_audio_filter, VideoAudioFilter::All, RichText::new("All").size(10.5));
                        ui.selectable_value(&mut self.video_audio_filter, VideoAudioFilter::WithAudio, RichText::new("With").size(10.5).color(GREEN));
                        ui.selectable_value(&mut self.video_audio_filter, VideoAudioFilter::Silent, RichText::new("None").size(10.5).color(TEXT_MUTED));
                    });
                    ui.add_space(4.0);
                    let filter = self.search.to_lowercase();
                    let busy = self.is_busy();

                    let mut indices: Vec<usize> = self
                        .videos
                        .iter()
                        .enumerate()
                        .filter(|(_, v)| {
                            let text_ok = filter.is_empty()
                                || v.display_name.to_lowercase().contains(&filter)
                                || v.path.to_lowercase().contains(&filter);
                            let audio_ok = match self.video_audio_filter {
                                VideoAudioFilter::All => true,
                                VideoAudioFilter::WithAudio => v.audio_tracks.unwrap_or(0) > 0,
                                VideoAudioFilter::Silent => v.audio_tracks == Some(0),
                            };
                            text_ok && audio_ok
                        })
                        .map(|(i, _)| i)
                        .collect();

                    match self.video_sort {
                        VideoSort::Name => indices.sort_by(|&a, &b| {
                            self.videos[a]
                                .display_name
                                .to_lowercase()
                                .cmp(&self.videos[b].display_name.to_lowercase())
                        }),
                        VideoSort::DurationDesc => indices.sort_by(|&a, &b| {
                            let da = self.videos[a].duration_secs.unwrap_or(-1.0);
                            let db = self.videos[b].duration_secs.unwrap_or(-1.0);
                            db.partial_cmp(&da).unwrap_or(std::cmp::Ordering::Equal)
                        }),
                        VideoSort::DurationAsc => indices.sort_by(|&a, &b| {
                            let da = self.videos[a].duration_secs.unwrap_or(f32::MAX);
                            let db = self.videos[b].duration_secs.unwrap_or(f32::MAX);
                            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                        }),
                    }

                    ui.label(
                        RichText::new(format!("{} / {} videos", indices.len(), self.videos.len()))
                            .size(11.0)
                            .color(TEXT_MUTED),
                    );

                    let mut clicked_vid = None;
                    egui::ScrollArea::vertical()
                        .id_salt("videos_scroll")
                        .show(ui, |ui| {
                            let violet = Color32::from_rgb(192, 132, 252);
                            let violet_bg = Color32::from_rgb(48, 28, 68);
                            for idx in indices {
                                let v = &self.videos[idx];
                                let selected = self.selected_video_idx == Some(idx);
                                let fill = if selected { violet_bg } else { Color32::TRANSPARENT };
                                let dur_str = v
                                    .duration_secs
                                    .map(fmt_time)
                                    .unwrap_or_else(|| "?:??".to_string());
                                let aud_tag = match v.audio_tracks {
                                    Some(n) if n > 0 => "AUD",
                                    Some(0) => "---",
                                    _ => "?",
                                };
                                let resp = egui::Frame::none()
                                    .fill(fill)
                                    .rounding(Rounding::same(5.0))
                                    .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            let (irec, _) = ui.allocate_exact_size(Vec2::new(28.0, 15.0), Sense::hover());
                                            ui.painter().rect_filled(irec, Rounding::same(4.0), violet_bg);
                                            ui.painter().text(
                                                irec.center(),
                                                egui::Align2::CENTER_CENTER,
                                                "BK2",
                                                egui::FontId::proportional(9.0),
                                                violet,
                                            );
                                            ui.label(
                                                RichText::new(&v.display_name)
                                                    .color(if selected { violet } else { TEXT_PRIMARY }),
                                            );
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                ui.label(
                                                    RichText::new(dur_str)
                                                        .monospace()
                                                        .size(10.0)
                                                        .color(TEXT_MUTED),
                                                );
                                                ui.label(
                                                    RichText::new(aud_tag)
                                                        .monospace()
                                                        .size(9.0)
                                                        .color(if aud_tag == "AUD" { GREEN } else { Color32::from_rgb(80, 88, 102) }),
                                                );
                                            });
                                        });
                                    })
                                    .response
                                    .interact(Sense::click())
                                    .on_hover_text(format!(
                                        "{}\n{:.1} MB · {} · {} audio track(s)",
                                        v.path,
                                        v.size_bytes as f64 / (1024.0 * 1024.0),
                                        v.duration_secs.map(fmt_time).unwrap_or_else(|| "?".to_string()),
                                        v.audio_tracks.map(|n| n.to_string()).unwrap_or_else(|| "?".to_string())
                                    ));
                                if resp.clicked() && !busy {
                                    clicked_vid = Some(idx);
                                }
                            }
                            if self.videos.is_empty() {
                                ui.label(
                                    RichText::new("Click 'Load Cache' in Settings to list Bink 2 videos.")
                                        .size(12.0)
                                        .color(TEXT_MUTED),
                                );
                            }
                        });
                    if let Some(idx) = clicked_vid {
                        self.select_video(idx);
                    }
                    return;
                }

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.selectable_value(&mut self.library_filter, LibraryFilter::All, RichText::new("All").size(11.0));
                    ui.selectable_value(&mut self.library_filter, LibraryFilter::Sequencer, RichText::new("SEQ").size(11.0).color(ACCENT));
                    ui.selectable_value(&mut self.library_filter, LibraryFilter::MultiTrack, RichText::new("MTM").size(11.0).color(GREEN));
                    ui.selectable_value(&mut self.library_filter, LibraryFilter::SingleTrack, RichText::new("TRK").size(11.0).color(AMBER));
                });
                if let Some(ref catalog) = self.catalog {
                    let visible = self.visible_indices();
                    ui.label(
                        RichText::new(format!("{} / {} items", visible.len(), catalog.entries.len()))
                            .size(11.0)
                            .color(TEXT_MUTED),
                    );
                }
                ui.add_space(6.0);

                let mut clicked = None;
                let busy = self.is_busy();
                if let Some(ref catalog) = self.catalog {
                    let visible = self.visible_indices();
                    let filter = self.search.to_lowercase();
                    let mut root = FolderNode::default();
                    for idx in visible {
                        let entry = &catalog.entries[idx];
                        let trimmed = entry.path.trim_start_matches('/');
                        let parts: Vec<&str> = trimmed.split('/').collect();
                        let dir_parts = if parts.len() > 1 {
                            &parts[..parts.len() - 1]
                        } else {
                            &[]
                        };
                        root.insert(dir_parts, idx);
                    }
                    let force_open = !filter.is_empty();
                    egui::ScrollArea::vertical()
                        .id_salt("browser_scroll")
                        .show(ui, |ui| {
                            root.render(
                                ui,
                                catalog,
                                self.selected_entry_idx,
                                busy,
                                force_open,
                                &mut clicked,
                                0,
                            );
                        });
                } else {
                    ui.label(
                        RichText::new("Open Settings above and click Load Cache.")
                            .size(12.0)
                            .color(TEXT_MUTED),
                    );
                }
                if let Some(idx) = clicked {
                    self.select_track(idx);
                }
            });
        }

        // ── Right Mix & States Panel (music tab only) ───────────────────────────
        if self.library_tab == LibraryTab::Music {
        egui::SidePanel::right("states")
            .resizable(true)
            .default_width(360.0)
            .min_width(300.0)
            .frame(
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(12.0, 12.0)),
            )
            .show(ctx, |ui| {
                ui.label(RichText::new("MIX & STATES").size(11.0).strong().color(TEXT_MUTED));
                ui.add_space(6.0);

                let Some(track) = self.active_track.clone() else {
                    ui.label(RichText::new("No track loaded.").color(TEXT_MUTED));
                    return;
                };

                egui::ScrollArea::vertical()
                    .id_salt("states_panel_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // Active summary card
                        let active_branch_name = self
                            .active_state_idx
                            .and_then(|si| track.sequencer.as_ref()?.queries.get(si))
                            .map(|q| q.preset_name.as_str())
                            .unwrap_or("Manual preset");
                        let active_preset_str = self
                            .active_preset_idx
                            .map(|p| format!("P{p}"))
                            .unwrap_or_else(|| "—".to_string());
                        let stem_prefix = common_stem_prefix(&track.stems);
                        let on_stems: Vec<&str> = self
                            .active_preset_idx
                            .and_then(|pi| track.multi_track.fader_presets.get(pi))
                            .map(|preset| {
                                track
                                    .stems
                                    .iter()
                                    .enumerate()
                                    .filter(|(i, _)| {
                                        preset.volumes.get(*i).copied().unwrap_or(0.0) > 0.01
                                    })
                                    .map(|(_, s)| stem_display_name(stem_prefix, &s.name))
                                    .collect()
                            })
                            .unwrap_or_default();

                        egui::Frame::none()
                            .fill(BG_CARD)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(12.0, 10.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(active_branch_name).size(15.0).strong());
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(&active_preset_str)
                                                    .size(12.0)
                                                    .strong()
                                                    .color(ACCENT),
                                            );
                                        },
                                    );
                                });
                                ui.label(
                                    RichText::new(if on_stems.is_empty() {
                                        "No stems active".to_string()
                                    } else {
                                        format!("Playing: {}", on_stems.join(" · "))
                                    })
                                    .size(11.5)
                                    .color(TEXT_MUTED),
                                );
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Sim fade:").size(11.5).color(TEXT_MUTED));
                                    ui.selectable_value(&mut self.fade_mode, FadeMode::Instant, "Instant");
                                    ui.selectable_value(&mut self.fade_mode, FadeMode::Fast, "Fast 1.5s");
                                    ui.selectable_value(&mut self.fade_mode, FadeMode::Game, "Game");
                                });
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Pool cycle:").size(11.5).color(TEXT_MUTED));
                                    let mut mode_changed = false;
                                    mode_changed |= ui
                                        .selectable_value(&mut self.pool_cycle_mode, PoolCycleMode::Off, "Off")
                                        .changed();
                                    mode_changed |= ui
                                        .selectable_value(&mut self.pool_cycle_mode, PoolCycleMode::GameRules, "Game")
                                        .on_hover_text("Cycles only when RandomizedFaderPreset=1, using RandomizeFaderTime")
                                        .changed();
                                    mode_changed |= ui
                                        .selectable_value(&mut self.pool_cycle_mode, PoolCycleMode::ForceSequential, "Force")
                                        .on_hover_text("Cycles through the active state's preset pool even if RandomizedFaderPreset=0")
                                        .changed();
                                    if mode_changed {
                                        self.schedule_next_pool_switch();
                                    }
                                });
                                if let Some(due) = self.pool_next_switch_at {
                                    let left = due.saturating_duration_since(Instant::now()).as_secs();
                                    ui.label(
                                        RichText::new(format!("Next pool preset in {left}s"))
                                            .size(11.0)
                                            .color(ACCENT),
                                    );
                                }
                            });

                        ui.add_space(12.0);

                        if let Some(ref seq) = track.sequencer {
                            ui.label(
                                RichText::new("GAME STATES  (click state or P# chip to restart at 0:00)")
                                    .size(10.5)
                                    .strong()
                                    .color(TEXT_MUTED),
                            );
                            ui.add_space(4.0);

                            let mut next_state: Option<(usize, Option<usize>)> = None;
                            for q in &seq.queries {
                                let is_active = self.active_state_idx == Some(q.index);
                                let bg = if is_active { ACCENT_BG } else { BG_CARD };
                                let border = if is_active { ACCENT } else { BORDER_SUBTLE };
                                let tooltip = format!(
                                    "State {}: {}\nPresets: {:?}\nRandomizedFaderPreset: {} ({}..={}s)\nAlertedAgents: {}..={}\nNearbyAgents: {}..={}\nMixEffect: {}\nMinReevalDelay: {:.1}s | MinTimePostStateFail: {:.1}s",
                                    q.index,
                                    q.preset_name,
                                    q.fader_presets,
                                    q.randomized_fader_preset,
                                    q.randomize_fader_time.0,
                                    q.randomize_fader_time.1,
                                    q.alerted_agents.0,
                                    q.alerted_agents.1,
                                    q.nearby_agents.0,
                                    q.nearby_agents.1,
                                    if q.mix_effect.is_empty() { "—" } else { &q.mix_effect },
                                    q.min_reeval_delay,
                                    q.min_time_post_state_fail,
                                );

                                let mut chip_clicked = None;
                                let frame_resp = egui::Frame::none()
                                    .fill(bg)
                                    .stroke(Stroke::new(1.0_f32, border))
                                    .rounding(Rounding::same(6.0))
                                    .inner_margin(egui::Margin::symmetric(10.0, 7.0))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(&q.preset_name)
                                                    .strong()
                                                    .color(if is_active { ACCENT } else { TEXT_PRIMARY }),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(format!(">={}", q.alerted_agents.0))
                                                            .size(11.0)
                                                            .color(TEXT_MUTED),
                                                    );
                                                },
                                            );
                                        });
                                        ui.add_space(3.0);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                                            for &p_idx in &q.fader_presets {
                                                let chip_active = is_active && self.active_preset_idx == Some(p_idx);
                                                let chip = egui::Button::new(
                                                    RichText::new(format!("P{p_idx}"))
                                                        .monospace()
                                                        .size(10.5)
                                                        .strong()
                                                        .color(if chip_active {
                                                            Color32::from_rgb(10, 14, 20)
                                                        } else {
                                                            TEXT_PRIMARY
                                                        }),
                                                )
                                                .fill(if chip_active {
                                                    ACCENT
                                                } else {
                                                    Color32::from_rgb(31, 37, 49)
                                                })
                                                .min_size(Vec2::new(28.0, 18.0));
                                                if ui.add(chip).clicked() {
                                                    chip_clicked = Some(p_idx);
                                                }
                                            }
                                        });
                                    })
                                    .response
                                    .interact(Sense::click())
                                    .on_hover_text(tooltip);

                                if let Some(p_idx) = chip_clicked {
                                    next_state = Some((q.index, Some(p_idx)));
                                } else if frame_resp.clicked() {
                                    next_state = Some((q.index, None));
                                }
                            }
                            if let Some((si, p_override)) = next_state {
                                self.sim_enabled = false;
                                self.switch_state(si, p_override, true);
                            }

                            ui.add_space(12.0);
                        }

                        // Vector Preset Matrix (real checkmarks & X pills)
                        ui.label(
                            RichText::new("STEM MIX PRESETS  (click restarts at 0:00)")
                                .size(10.5)
                                .strong()
                                .color(TEXT_MUTED),
                        );
                        ui.add_space(4.0);

                        let short_cols: Vec<String> = track
                            .stems
                            .iter()
                            .enumerate()
                            .map(|(i, s)| stem_col_abbr(stem_display_name(stem_prefix, &s.name), i))
                            .collect();

                        let state_pool: Option<&[usize]> = self
                            .active_state_idx
                            .and_then(|si| track.sequencer.as_ref()?.queries.get(si))
                            .map(|q| q.fader_presets.as_slice());

                        let mut next_preset = None;
                        egui::Frame::none()
                            .fill(BG_CARD)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                            .show(ui, |ui| {
                                egui::ScrollArea::horizontal()
                                    .id_salt("preset_matrix_hscroll")
                                    .show(ui, |ui| {
                                        egui::Grid::new("preset_matrix")
                                            .spacing([8.0, 6.0])
                                            .show(ui, |ui| {
                                                ui.label(RichText::new("").size(11.0));
                                                for (ci, col) in short_cols.iter().enumerate() {
                                                    ui.label(
                                                        RichText::new(col)
                                                            .size(11.0)
                                                            .strong()
                                                            .color(STEM_COLORS[ci % STEM_COLORS.len()]),
                                                    );
                                                }
                                                ui.label(
                                                    RichText::new("Fade")
                                                        .size(11.0)
                                                        .color(TEXT_MUTED),
                                                );
                                                ui.end_row();

                                                for (pi, preset) in
                                                    track.multi_track.fader_presets.iter().enumerate()
                                                {
                                                    let allowed = state_pool
                                                        .is_none_or(|pool| pool.contains(&pi));
                                                    let active = self.active_preset_idx == Some(pi);
                                                    let fade_tip = if allowed {
                                                        format!(
                                                            "Original game fade: {:.0}s {}",
                                                            preset.transition_in_time,
                                                            preset.fade_type.label()
                                                        )
                                                    } else {
                                                        "Not used by the selected Game State".to_string()
                                                    };
                                                    let label_color = if !allowed {
                                                        Color32::from_rgb(72, 80, 94)
                                                    } else if active {
                                                        ACCENT
                                                    } else {
                                                        TEXT_PRIMARY
                                                    };
                                                    if ui
                                                        .add_enabled(
                                                            allowed,
                                                            egui::SelectableLabel::new(
                                                                active,
                                                                RichText::new(format!("P{pi}"))
                                                                    .monospace()
                                                                    .strong()
                                                                    .color(label_color),
                                                            ),
                                                        )
                                                        .on_hover_text(&fade_tip)
                                                        .clicked()
                                                    {
                                                        next_preset = Some(pi);
                                                    }
                                                    for i in 0..track.stems.len() {
                                                        let on = preset
                                                            .volumes
                                                            .get(i)
                                                            .copied()
                                                            .unwrap_or(0.0)
                                                            > 0.01;
                                                        if status_cell_pill(ui, on, active, allowed)
                                                            .on_hover_text(&fade_tip)
                                                            .clicked()
                                                        {
                                                            next_preset = Some(pi);
                                                        }
                                                    }
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{:.0}s",
                                                            preset.transition_in_time
                                                        ))
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(if allowed {
                                                            TEXT_MUTED
                                                        } else {
                                                            Color32::from_rgb(60, 66, 78)
                                                        }),
                                                    )
                                                    .on_hover_text(&fade_tip);
                                                    ui.end_row();
                                                }
                                            });
                                    });
                            });
                        if let Some(pi) = next_preset {
                            self.switch_preset(pi);
                        }

                        if let Some(ref seq) = track.sequencer {
                            ui.add_space(10.0);
                            ui.collapsing("Auto-Simulator (Warframe rules)", |ui| {
                                ui.checkbox(&mut self.sim_enabled, "Enable auto-switching");
                                ui.add(
                                    egui::Slider::new(&mut self.sim_alerted, 0..=100)
                                        .text("AlertedAgents"),
                                );
                                let dist_min = seq.distance_to_enemy_limits.0;
                                let dist_max = seq.distance_to_enemy_limits.1.max(dist_min + 1);
                                ui.add(
                                    egui::Slider::new(&mut self.sim_distance, dist_min..=dist_max)
                                        .text("Distance (m)"),
                                );
                            });
                            ui.collapsing("Sequencer details", |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("Path: {}", seq.path))
                                            .size(11.0)
                                            .color(TEXT_MUTED),
                                    )
                                    .wrap(),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("Parent: {}", seq.parent))
                                            .size(11.0)
                                            .color(TEXT_MUTED),
                                    )
                                    .wrap(),
                                );
                            });
                        }
                    });
            });
        }

        // ── Center Full-Width Stem Mixer / Video Player ─────────────────────────
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG_APP)
                    .inner_margin(egui::Margin::symmetric(18.0, 16.0)),
            )
            .show(ctx, |ui| {
                if let Some(ref loading) = self.loading {
                    egui::Frame::none()
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0_f32, ACCENT))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(egui::Margin::symmetric(16.0, 14.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(RichText::new(loading.kind).size(14.0).strong());
                            });
                            ui.add_space(6.0);
                            ui.add(
                                egui::ProgressBar::new(loading.progress)
                                    .animate(true)
                                    .show_percentage()
                                    .text(&loading.message),
                            );
                        });
                    ui.add_space(12.0);
                }

                if self.library_tab == LibraryTab::Videos {
                    if let Some(ref player) = self.video_player {
                        // Upload latest decoded RGBA frame by updating the existing GPU texture in place
                        // (avoids creating/destroying an 8 MB texture every frame, eliminating flicker).
                        let maybe_frame = player.latest_frame.lock().take();
                        if let Some(frame) = maybe_frame {
                            if frame.index != self.video_last_frame_idx || self.video_texture.is_none() {
                                let img = egui::ColorImage::from_rgba_unmultiplied(
                                    [frame.width as usize, frame.height as usize],
                                    &frame.rgba,
                                );
                                if let Some(ref mut tex) = self.video_texture {
                                    tex.set(img, egui::TextureOptions::LINEAR);
                                } else {
                                    self.video_texture = Some(ctx.load_texture(
                                        "bink2_frame",
                                        img,
                                        egui::TextureOptions::LINEAR,
                                    ));
                                }
                                self.video_last_frame_idx = frame.index;
                            }
                        }

                        if let Some(err) = player.error.lock().clone() {
                            ui.label(RichText::new(format!("Video error: {err}")).color(RED));
                        }

                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&player.title).size(22.0).strong());
                            ui.separator();
                            ui.label(
                                RichText::new(format!(
                                    "{}x{} · {:.1} fps · {} frames · {}",
                                    player.info.width,
                                    player.info.height,
                                    player.info.fps,
                                    player.info.frames,
                                    fmt_time(player.info.duration_secs())
                                ))
                                .size(12.0)
                                .color(TEXT_MUTED),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.button("Export Raw .bk2").clicked() {
                                    let out = PathBuf::from(&self.export_dir_input)
                                        .join("videos")
                                        .join(format!("{}.bk2", player.title));
                                    if let Some(p) = out.parent() {
                                        let _ = std::fs::create_dir_all(p);
                                    }
                                    match std::fs::copy(&player.bk2_path, &out) {
                                        Ok(_) => self.status = format!("Exported {}", out.display()),
                                        Err(e) => self.status = format!("Export failed: {e}"),
                                    }
                                }
                            });
                        });
                        ui.add_space(10.0);

                        // Video surface fitted cleanly to available area.
                        let avail = ui.available_size();
                        let max_h = (avail.y - 60.0).max(160.0);
                        let aspect = player.info.width as f32 / player.info.height.max(1) as f32;
                        let mut draw_w = avail.x;
                        let mut draw_h = draw_w / aspect;
                        if draw_h > max_h {
                            draw_h = max_h;
                            draw_w = draw_h * aspect;
                        }
                        if let Some(ref tex) = self.video_texture {
                            ui.vertical_centered(|ui| {
                                ui.image((tex.id(), Vec2::new(draw_w, draw_h)));
                            });
                        } else {
                            ui.vertical_centered(|ui| {
                                ui.add_space(80.0);
                                ui.spinner();
                                ui.label(RichText::new("Decoding first frame...").color(TEXT_MUTED));
                            });
                        }

                        ui.add_space(10.0);
                        // Video controls
                        let is_playing = player.playing.load(std::sync::atomic::Ordering::Relaxed);
                        let cur_f = player.current_frame.load(std::sync::atomic::Ordering::Relaxed);
                        let mut is_loop = player.looping.load(std::sync::atomic::Ordering::Relaxed);
                        ui.horizontal(|ui| {
                            if icon_button(
                                ui,
                                Vec2::splat(32.0),
                                true,
                                true,
                                if is_playing { "Pause" } else { "Play" },
                                if is_playing { draw_pause } else { draw_play },
                            )
                            .clicked()
                            {
                                player
                                    .playing
                                    .store(!is_playing, std::sync::atomic::Ordering::Relaxed);
                            }
                            if icon_button(ui, Vec2::splat(28.0), false, true, "Stop", draw_stop)
                                .clicked()
                            {
                                player
                                    .playing
                                    .store(false, std::sync::atomic::Ordering::Relaxed);
                                player.request_seek_frame(1);
                            }
                            if ui.checkbox(&mut is_loop, "Loop").changed() {
                                player
                                    .looping
                                    .store(is_loop, std::sync::atomic::Ordering::Relaxed);
                            }
                            let cur_secs = cur_f as f32 / player.info.fps.max(1.0);
                            ui.label(
                                RichText::new(fmt_time(cur_secs))
                                    .monospace()
                                    .size(11.5)
                                    .color(TEXT_MUTED),
                            );
                            let mut seek_f = cur_f as f32;
                            let max_f = player.info.frames.max(1) as f32;
                            let sw = (ui.available_width() - 295.0).max(80.0);
                            ui.spacing_mut().slider_width = sw;
                            let sr = ui.add(
                                egui::Slider::new(&mut seek_f, 1.0..=max_f).show_value(false),
                            );
                            if sr.drag_stopped() || sr.changed() {
                                player.request_seek_frame(seek_f as u32);
                            }
                            ui.label(
                                RichText::new(fmt_time(player.info.duration_secs()))
                                    .monospace()
                                    .size(11.5)
                                    .color(TEXT_MUTED),
                            );
                            ui.separator();
                            let mut vol = player
                                .volume_pct
                                .load(std::sync::atomic::Ordering::Relaxed);
                            ui.label(RichText::new("Vol").size(11.5).color(TEXT_MUTED));
                            ui.spacing_mut().slider_width = 80.0;
                            if ui
                                .add(egui::Slider::new(&mut vol, 0..=100).suffix("%"))
                                .changed()
                            {
                                player
                                    .volume_pct
                                    .store(vol, std::sync::atomic::Ordering::Relaxed);
                            }
                            let fs_label = if self.video_fullscreen { "Exit Full" } else { "Fullscreen" };
                            if ui
                                .button(fs_label)
                                .on_hover_text("Toggle fullscreen (F11 / Esc)")
                                .clicked()
                            {
                                self.video_fullscreen = !self.video_fullscreen;
                                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.video_fullscreen));
                            }
                        });
                    } else if self.loading.is_none() {
                        ui.vertical_centered(|ui| {
                            ui.add_space(120.0);
                            ui.label(
                                RichText::new("BINK 2 VIDEO PLAYER")
                                    .size(22.0)
                                    .strong()
                                    .color(Color32::from_rgb(192, 132, 252)),
                            );
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("Select any .bk2 video in the Videos tab on the left.\nUses your local Warframe Tools\\Bink2\\bink2w64.dll (never bundled).")
                                    .size(13.5)
                                    .color(TEXT_MUTED),
                            );
                        });
                    }
                    return;
                }

                let Some(track) = self.active_track.clone() else {
                    if self.loading.is_none() {
                        ui.vertical_centered(|ui| {
                            ui.add_space(120.0);
                            ui.label(RichText::new("LOTUS MEDIA PLAYER").size(22.0).strong().color(ACCENT));
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("Click 'Load Cache' in the Settings panel above to browse Warframe's music and videos.")
                                    .size(14.0)
                                    .color(TEXT_MUTED),
                            );
                        });
                    }
                    return;
                };

                // Hero Track Header
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&track.title).size(24.0).strong().color(TEXT_PRIMARY))
                        .on_hover_text(&track.multi_track.path);
                });
                ui.horizontal(|ui| {
                    let meta = format!(
                        "{} stems  ·  {} Hz  ·  {} ch  ·  {}",
                        track.stems.len(),
                        track.sample_rate,
                        track.channels,
                        fmt_time(track.loop_frames as f32 / track.sample_rate.max(1) as f32),
                    );
                    ui.label(RichText::new(meta).size(12.5).color(TEXT_MUTED));
                    if !track.multi_track.start_time_pick_method.is_empty() {
                        let raw = &track.multi_track.start_time_pick_method;
                        ui.label(
                            RichText::new(format!("·  {}", friendly_start_pick(raw)))
                                .size(11.5)
                                .color(Color32::from_rgb(95, 108, 130)),
                        )
                        .on_hover_text(raw);
                    }
                });

                ui.add_space(14.0);

                let meters = self
                    .audio
                    .as_ref()
                    .map(|a| a.snapshot().4)
                    .unwrap_or_default();

                let stem_prefix = common_stem_prefix(&track.stems);
                egui::ScrollArea::vertical()
                    .id_salt("mixer_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (si, stem) in track.stems.iter().enumerate() {
                            let meter = meters.get(si).cloned().unwrap_or_default();
                            let accent = STEM_COLORS[si % STEM_COLORS.len()];
                            let is_active = meter.current_gain > 0.02 && !meter.mute;
                            let card_bg = if is_active { BG_CARD } else { BG_CARD_DIM };
                            let short = stem_display_name(stem_prefix, &stem.name);

                            egui::Frame::none()
                                .fill(card_bg)
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if is_active {
                                        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 100)
                                    } else {
                                        BORDER_SUBTLE
                                    },
                                ))
                                .rounding(Rounding::same(8.0))
                                .inner_margin(egui::Margin::symmetric(14.0, 12.0))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        // Colored stem dot
                                        let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                                        let dot_col = if is_active {
                                            accent
                                        } else {
                                            Color32::from_rgb(65, 73, 88)
                                        };
                                        ui.painter().circle_filled(dot_rect.center(), 4.5, dot_col);

                                        ui.allocate_ui_with_layout(
                                            Vec2::new(110.0, 22.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.label(
                                                    RichText::new(short)
                                                        .size(15.0)
                                                        .strong()
                                                        .color(if is_active {
                                                            TEXT_PRIMARY
                                                        } else {
                                                            TEXT_MUTED
                                                        }),
                                                )
                                                .on_hover_text(format!(
                                                    "{}\n{} · {} Hz · {} ch · {} B raw",
                                                    stem.cache_path,
                                                    stem.format_label(),
                                                    stem.sample_rate,
                                                    stem.channels,
                                                    stem.raw_bytes.len()
                                                ));
                                            },
                                        );

                                        if let Some(ref audio) = self.audio {
                                            let mut mute = meter.mute;
                                            let m_btn = egui::Button::new(
                                                RichText::new("M")
                                                    .size(11.5)
                                                    .strong()
                                                    .color(if mute { Color32::WHITE } else { TEXT_MUTED }),
                                            )
                                            .fill(if mute { RED } else { Color32::from_rgb(31, 37, 49) })
                                            .min_size(Vec2::new(28.0, 24.0));
                                            if ui.add(m_btn).on_hover_text("Mute").clicked() {
                                                mute = !mute;
                                                if let Some(st) = audio.state.lock().stem_states.get_mut(si) {
                                                    st.mute = mute;
                                                }
                                            }

                                            let mut solo = meter.solo;
                                            let s_btn = egui::Button::new(
                                                RichText::new("S")
                                                    .size(11.5)
                                                    .strong()
                                                    .color(if solo { Color32::BLACK } else { TEXT_MUTED }),
                                            )
                                            .fill(if solo { AMBER } else { Color32::from_rgb(31, 37, 49) })
                                            .min_size(Vec2::new(28.0, 24.0));
                                            if ui.add(s_btn).on_hover_text("Solo").clicked() {
                                                solo = !solo;
                                                if let Some(st) = audio.state.lock().stem_states.get_mut(si) {
                                                    st.solo = solo;
                                                }
                                            }

                                            let mut gain = meter.manual_gain;
                                            ui.spacing_mut().slider_width = 90.0;
                                            if ui
                                                .add(egui::Slider::new(&mut gain, 0.0..=1.5).show_value(false))
                                                .on_hover_text(format!("Trim: {:.0}%", gain * 100.0))
                                                .changed()
                                            {
                                                if let Some(st) = audio.state.lock().stem_states.get_mut(si) {
                                                    st.manual_gain = gain;
                                                }
                                            }
                                        }

                                        ui.add_space(6.0);
                                        ui.label(
                                            RichText::new(if meter.fading {
                                                format!("{:.0}% > {:.0}%", meter.current_gain * 100.0, meter.target_gain * 100.0)
                                            } else {
                                                format!("{:.0}%", meter.current_gain * 100.0)
                                            })
                                            .monospace()
                                            .size(11.5)
                                            .color(if is_active { accent } else { TEXT_MUTED }),
                                        );

                                        // Full-width live level meter
                                        let meter_w = (ui.available_width() - 4.0).max(80.0);
                                        ui.vertical(|ui| {
                                            draw_meter_bar(ui, meter.current_gain, meter_w, 6.0, if is_active { accent } else { Color32::from_rgb(55, 62, 76) });
                                            ui.add_space(4.0);
                                            draw_meter_bar(ui, meter.peak, meter_w, 8.0, if meter.peak > 0.85 { RED } else { GREEN });
                                        });
                                    });

                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.add_space(18.0);
                                        let bank_str = match stem.bank_gain_db {
                                            Some((min_db, max_db)) => {
                                                format!("  ·  Bank {min_db:.1}..{max_db:.1} dB")
                                            }
                                            None => String::new(),
                                        };
                                        ui.label(
                                            RichText::new(format!(
                                                "{}  ·  {} Hz  ·  {}  ·  {:.2} MB raw{bank_str}",
                                                stem.format_label(),
                                                stem.sample_rate,
                                                fmt_time(stem.duration_secs()),
                                                stem.raw_bytes.len() as f64 / (1024.0 * 1024.0),
                                            ))
                                            .size(11.0)
                                            .color(TEXT_MUTED),
                                        );
                                    });
                                });
                            ui.add_space(6.0);
                        }
                    });
            });

        // ── Extra Window: Export Dynamic Suite (per-state P# + fades + chapters) ──
        if self.show_suite_export {
            let mut open = self.show_suite_export;
            let active_track = self.active_track.clone();
            let busy = self.is_busy();
            let mut do_export = false;
            let mut do_reset_order: Option<bool> = None;

            egui::Window::new("Export Dynamic Suite")
                .open(&mut open)
                .default_size([620.0, 520.0])
                .min_size([460.0, 300.0])
                .resizable(true)
                .vscroll(false)
                .show(ctx, |ui| {
                    let Some(track) = active_track else {
                        ui.label(RichText::new("Load a track first.").color(TEXT_MUTED));
                        return;
                    };

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Track:").color(TEXT_MUTED));
                        ui.strong(&track.title);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Build-Up Order").on_hover_text("Ambient -> Combat").clicked() {
                                do_reset_order = Some(true);
                            }
                            if ui.button("Original Order").on_hover_text("Order from Packages.bin").clicked() {
                                do_reset_order = Some(false);
                            }
                        });
                    });
                    ui.separator();

                    let total_secs: f32 = self
                        .suite_steps
                        .iter()
                        .filter(|s| s.enabled)
                        .map(|s| s.duration_secs)
                        .sum();
                    ui.label(
                        RichText::new(format!(
                            "Pick one Preset (P#) per Game State  ·  Total length: {}",
                            fmt_time(total_secs)
                        ))
                        .size(12.0)
                        .color(TEXT_MUTED),
                    );
                    ui.add_space(4.0);

                    let mut swap_req: Option<(usize, usize)> = None;
                    let list_h = (ui.available_height() - 135.0).max(120.0);
                    egui::ScrollArea::vertical()
                        .id_salt("suite_steps_scroll")
                        .auto_shrink([false, false])
                        .max_height(list_h)
                        .show(ui, |ui| {
                            let step_count = self.suite_steps.len();
                            for i in 0..step_count {
                                let state_idx = self.suite_steps[i].state_idx;
                                let allowed_presets: Vec<usize> = track
                                    .sequencer
                                    .as_ref()
                                    .and_then(|s| s.queries.get(state_idx))
                                    .map(|q| q.fader_presets.clone())
                                    .unwrap_or_else(|| (0..track.multi_track.fader_presets.len()).collect());

                                egui::Frame::none()
                                    .fill(BG_CARD)
                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                    .rounding(Rounding::same(6.0))
                                    .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.checkbox(&mut self.suite_steps[i].enabled, "");
                                            if ui.add_enabled(i > 0, egui::Button::new("^").small()).clicked() {
                                                swap_req = Some((i, i - 1));
                                            }
                                            if ui.add_enabled(i + 1 < step_count, egui::Button::new("v").small()).clicked() {
                                                swap_req = Some((i, i + 1));
                                            }
                                            ui.allocate_ui_with_layout(
                                                Vec2::new(175.0, 20.0),
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(&self.suite_steps[i].state_name)
                                                            .strong()
                                                            .color(if self.suite_steps[i].enabled {
                                                                TEXT_PRIMARY
                                                            } else {
                                                                TEXT_MUTED
                                                            }),
                                                    );
                                                },
                                            );

                                            egui::ComboBox::from_id_salt(("suite_p", i))
                                                .width(68.0)
                                                .selected_text(format!("P{}", self.suite_steps[i].preset_idx))
                                                .show_ui(ui, |ui| {
                                                    for &p in &allowed_presets {
                                                        ui.selectable_value(
                                                            &mut self.suite_steps[i].preset_idx,
                                                            p,
                                                            format!("P{p}"),
                                                        );
                                                    }
                                                });

                                            let max_dur = (track.loop_frames as f32 / track.sample_rate.max(1) as f32)
                                                .max(600.0);
                                            ui.spacing_mut().slider_width = 90.0;
                                            ui.add(
                                                egui::Slider::new(
                                                    &mut self.suite_steps[i].duration_secs,
                                                    10.0..=max_dur,
                                                )
                                                .suffix("s")
                                                .fixed_decimals(0),
                                            );
                                        });
                                    });
                                ui.add_space(2.0);
                            }
                        });

                    if let Some((a, b)) = swap_req {
                        self.suite_steps.swap(a, b);
                    }

                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Format:").color(TEXT_MUTED));
                        egui::ComboBox::from_id_salt("suite_format_combo")
                            .width(260.0)
                            .selected_text(self.suite_format.label())
                            .show_ui(ui, |ui| {
                                for fmt in ExportFormat::ALL {
                                    ui.selectable_value(&mut self.suite_format, fmt, fmt.label());
                                }
                            });
                        let chap_note = if self.suite_format.supports_embedded_chapters() {
                            "Embedded chapters"
                        } else {
                            ".cue sheet"
                        };
                        ui.label(RichText::new(chap_note).size(11.5).color(GREEN));
                    });

                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.suite_use_game_fades, "Use ingame fades & cascades");
                        if !self.suite_use_game_fades {
                            ui.spacing_mut().slider_width = 100.0;
                            ui.add(
                                egui::Slider::new(&mut self.suite_custom_fade_secs, 0.0..=30.0)
                                    .text("Fade (s)"),
                            );
                        }
                    });

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("File:").color(TEXT_MUTED));
                        ui.add(egui::TextEdit::singleline(&mut self.suite_filename).desired_width(220.0));
                        ui.label(RichText::new(format!(".{}", self.suite_format.extension())).monospace().color(TEXT_MUTED));
                        ui.spacing_mut().slider_width = 90.0;
                        ui.add(
                            egui::Slider::new(&mut self.suite_master_volume, 0.1..=1.5)
                                .text("Vol"),
                        );
                    });

                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                !busy,
                                egui::Button::new(
                                    RichText::new("  Export Suite  ")
                                        .strong()
                                        .color(Color32::from_rgb(10, 14, 20)),
                                )
                                .fill(ACCENT),
                            )
                            .clicked()
                        {
                            do_export = true;
                        }
                        if busy {
                            ui.spinner();
                        }
                        if !self.suite_status.is_empty() {
                            ui.label(RichText::new(&self.suite_status).size(11.5).color(TEXT_MUTED));
                        }
                    });
                });

            if let Some(reverse) = do_reset_order {
                if let Some(track) = self.active_track.clone() {
                    self.init_suite_steps_for_track(&track, reverse);
                }
            }
            if do_export {
                self.start_suite_export();
            }
            self.show_suite_export = open;
        }
    }
}
