use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::Instant;

use eframe::egui;

use crate::audio::AudioEngine;
use crate::config::AppConfig;
use crate::game::GameKind;
use crate::languages::{scan_available_languages, LanguagesBin};
use crate::loader::{CacheCatalog, LoadedTrack};
use crate::portrait::PortraitCache;
use crate::related::MusicDialogGroup;
use crate::stem_cache::{StemCache, StemCacheConfig};
#[cfg(has_export)]
use crate::suite_export::{ExportFormat, SuiteStep};
use crate::video::{self, VideoEntry, VideoPlayer};

pub(crate) enum WorkerMsg {
    Progress(f32, String),
    CatalogLoaded(Result<(CacheCatalog, Vec<crate::related::MusicDialogGroup>), String>),
    LanguageLoaded(Result<Arc<LanguagesBin>, String>),
    PortraitLoaded {
        path: String,
        image: Option<egui::ColorImage>,
    },
    OverlayLoaded {
        speaker: String,
        subtitle: String,
        result: Result<(Vec<f32>, u32, u16), String>,
    },
    TrackLoaded {
        entry_idx: usize,
        state_override: Option<usize>,
        preset_override: Option<usize>,
        result: Result<LoadedTrack, String>,
    },
    #[cfg(has_export)]
    SuiteExported(Result<PathBuf, String>),
    VideosScanned(Result<Vec<VideoEntry>, String>),
    VideoReady {
        entry_idx: usize,
        result: Result<(String, PathBuf, video::BinkInfo), String>,
    },
}

pub(crate) struct LoadingState {
    pub(crate) kind: &'static str,
    pub(crate) progress: f32,
    pub(crate) message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FadeMode {
    Instant,
    Fast,
    Game,
}

impl FadeMode {
    pub(crate) fn override_secs(self) -> Option<f32> {
        match self {
            Self::Instant => Some(0.05),
            Self::Fast => Some(1.5),
            Self::Game => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AppMode {
    Audio,
    Graphics,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GraphicsTab {
    Textures,
    Models,
    Animations,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TexFilter {
    All,
    Sky,
    Interface,
    Characters,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LibraryTab {
    Music,
    Videos,
    Dialog,
    Mix,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VideoSort {
    Name,
    DurationDesc,
    DurationAsc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VideoAudioFilter {
    All,
    WithAudio,
    Silent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LibraryFilter {
    All,
    Sequencer,
    MultiTrack,
    SingleTrack,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PoolCycleMode {
    Off,
    GameRules,
    ForceSequential,
}

pub(crate) struct MusicPlayerApp {
    pub(crate) cache_dir_input: String,
    pub(crate) config: AppConfig,
    pub(crate) settings_tab: GameKind,
    pub(crate) app_mode: AppMode,
    pub(crate) graphics_tab: GraphicsTab,
    pub(crate) gfx_tex_filter: TexFilter,
    pub(crate) gfx_search: String,
    pub(crate) gfx_status: String,
    pub(crate) gfx_cache: Option<PortraitCache>,
    pub(crate) gfx_texture_paths: Vec<String>,
    pub(crate) gfx_selected_texture: Option<String>,
    pub(crate) gfx_active_texture: Option<(String, [usize; 2], egui::TextureHandle)>,
    #[cfg(has_export)]
    pub(crate) export_dir_input: String,
    pub(crate) show_settings: bool,
    pub(crate) library_tab: LibraryTab,
    pub(crate) search: String,
    pub(crate) library_filter: LibraryFilter,
    pub(crate) library_collapse_all: bool,
    pub(crate) videos: Vec<VideoEntry>,
    pub(crate) selected_dialog_idx: Option<usize>,
    pub(crate) active_dialog_subtitle: Option<(String, String)>,
    pub(crate) active_dialog_filename: Option<String>,
    pub(crate) active_dialog_portrait: Option<String>,
    pub(crate) match_groups: Vec<MusicDialogGroup>,
    pub(crate) selected_mix_entry_idx: Option<usize>,
    pub(crate) overlay_rx: Option<Receiver<WorkerMsg>>,
    pub(crate) pending_overlay: Option<(String, String, Vec<f32>, u32, u16)>,
    pub(crate) overlay_close_sound: Option<String>,
    pub(crate) overlay_next_tx: Option<String>,
    pub(crate) overlay_was_active: bool,
    pub(crate) overlay_delayed: Option<(Instant, String, String, Vec<f32>, u32, u16)>,
    pub(crate) portrait_cache: Option<Arc<parking_lot::Mutex<PortraitCache>>>,
    pub(crate) portrait_textures: std::collections::BTreeMap<String, Option<egui::TextureHandle>>,
    pub(crate) portrait_rx: Option<Receiver<WorkerMsg>>,
    pub(crate) last_egui_ctx: Option<egui::Context>,
    pub(crate) available_languages: Vec<String>,
    pub(crate) selected_language: String,
    pub(crate) languages: Option<Arc<LanguagesBin>>,
    pub(crate) language_status: String,
    pub(crate) video_sort: VideoSort,
    pub(crate) video_audio_filter: VideoAudioFilter,
    pub(crate) selected_video_idx: Option<usize>,
    pub(crate) video_player: Option<VideoPlayer>,
    pub(crate) video_texture: Option<egui::TextureHandle>,
    pub(crate) video_last_frame_idx: u32,
    pub(crate) video_fullscreen: bool,
    pub(crate) status: String,
    pub(crate) catalog: Option<CacheCatalog>,
    pub(crate) used_track_paths: std::collections::HashSet<String>,
    pub(crate) selected_entry_idx: Option<usize>,
    pub(crate) active_track: Option<Arc<LoadedTrack>>,
    pub(crate) active_state_idx: Option<usize>,
    pub(crate) active_preset_idx: Option<usize>,
    pub(crate) fade_mode: FadeMode,
    pub(crate) pool_cycle_mode: PoolCycleMode,
    pub(crate) pool_next_switch_at: Option<Instant>,
    pub(crate) pool_cursor: usize,
    pub(crate) audio: Option<AudioEngine>,
    pub(crate) sim_enabled: bool,
    pub(crate) sim_alerted: i32,
    pub(crate) sim_distance: i32,
    pub(crate) sim_intensity: i32,
    pub(crate) last_sim_eval: Instant,
    pub(crate) sim_cooldown_until: Option<Instant>,
    pub(crate) start_time_bag: Vec<usize>,
    pub(crate) start_time_track_key: String,
    pub(crate) pool_rng_state: u64,
    pub(crate) worker_rx: Option<Receiver<WorkerMsg>>,
    pub(crate) loading: Option<LoadingState>,
    pub(crate) stem_cache: StemCache,
    pub(crate) stem_cache_disk_enabled: bool,
    pub(crate) stem_cache_dir_input: String,
    pub(crate) stem_cache_max_ram: usize,
    // Suite export window state
    #[cfg(has_export)]
    pub(crate) show_suite_export: bool,
    #[cfg(has_export)]
    pub(crate) suite_steps: Vec<SuiteStep>,
    #[cfg(has_export)]
    pub(crate) suite_format: ExportFormat,
    #[cfg(has_export)]
    pub(crate) suite_use_game_fades: bool,
    #[cfg(has_export)]
    pub(crate) suite_custom_fade_secs: f32,
    #[cfg(has_export)]
    pub(crate) suite_filename: String,
    #[cfg(has_export)]
    pub(crate) suite_master_volume: f32,
    #[cfg(has_export)]
    pub(crate) suite_status: String,
    pub(crate) seek_preview_secs: Option<f32>,
}

impl MusicPlayerApp {
    pub(crate) fn new() -> Self {
        let (audio, audio_status) = match AudioEngine::new() {
            Ok(engine) => (Some(engine), "Ready — click Load Cache".to_string()),
            Err(err) => (None, format!("Audio unavailable: {err:#}")),
        };
        let config = AppConfig::load();
        let active_game = config.active_game;
        let default_cache_dir = config.cache_dir_for(active_game).to_string();
        let show_settings = default_cache_dir.trim().is_empty();
        let available_languages = if default_cache_dir.is_empty() {
            Vec::new()
        } else {
            scan_available_languages(std::path::Path::new(&default_cache_dir))
        };
        let selected_language = if available_languages
            .iter()
            .any(|l| l == &config.preferred_language)
        {
            config.preferred_language.clone()
        } else if available_languages.iter().any(|l| l == "en") {
            "en".to_string()
        } else {
            available_languages.first().cloned().unwrap_or_default()
        };
        let default_sc = StemCacheConfig {
            disk_enabled: config.disk_cache_enabled,
            disk_dir: PathBuf::from(&config.disk_cache_dir),
            max_ram_tracks: config.max_ram_tracks,
        };
        Self {
            cache_dir_input: default_cache_dir,
            config,
            settings_tab: active_game,
            app_mode: AppMode::Audio,
            graphics_tab: GraphicsTab::Textures,
            gfx_tex_filter: TexFilter::All,
            gfx_search: String::new(),
            gfx_status: String::new(),
            gfx_cache: None,
            gfx_texture_paths: Vec::new(),
            gfx_selected_texture: None,
            gfx_active_texture: None,
            #[cfg(has_export)]
            export_dir_input: "exports".to_string(),
            show_settings,
            library_tab: LibraryTab::Music,
            search: String::new(),
            library_filter: LibraryFilter::All,
            library_collapse_all: false,
            videos: Vec::new(),
            selected_dialog_idx: None,
            active_dialog_subtitle: None,
            active_dialog_filename: None,
            active_dialog_portrait: None,
            match_groups: Vec::new(),
            selected_mix_entry_idx: None,
            overlay_rx: None,
            pending_overlay: None,
            overlay_close_sound: None,
            overlay_next_tx: None,
            overlay_was_active: false,
            overlay_delayed: None,
            portrait_cache: None,
            portrait_textures: std::collections::BTreeMap::new(),
            portrait_rx: None,
            last_egui_ctx: None,
            available_languages,
            selected_language,
            languages: None,
            language_status: String::new(),
            video_sort: VideoSort::Name,
            video_audio_filter: VideoAudioFilter::All,
            selected_video_idx: None,
            video_player: None,
            video_texture: None,
            video_last_frame_idx: u32::MAX,
            video_fullscreen: false,
            status: audio_status,
            catalog: None,
            used_track_paths: std::collections::HashSet::new(),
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
            sim_intensity: 50,
            last_sim_eval: Instant::now(),
            sim_cooldown_until: None,
            start_time_bag: Vec::new(),
            start_time_track_key: String::new(),
            pool_rng_state: 0x9E37_79B9_7F4A_7C15,
            worker_rx: None,
            loading: None,
            stem_cache_disk_enabled: default_sc.disk_enabled,
            stem_cache_dir_input: default_sc.disk_dir.to_string_lossy().to_string(),
            stem_cache_max_ram: default_sc.max_ram_tracks,
            stem_cache: StemCache::new(default_sc),
            #[cfg(has_export)]
            show_suite_export: false,
            #[cfg(has_export)]
            suite_steps: Vec::new(),
            #[cfg(has_export)]
            suite_format: ExportFormat::MkaFlac,
            #[cfg(has_export)]
            suite_use_game_fades: true,
            #[cfg(has_export)]
            suite_custom_fade_secs: 6.0,
            #[cfg(has_export)]
            suite_filename: "suite".to_string(),
            #[cfg(has_export)]
            suite_master_volume: 0.9,
            #[cfg(has_export)]
            suite_status: String::new(),
            seek_preview_secs: None,
        }
    }
}
