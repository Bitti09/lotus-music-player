use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::game::{detect_installed_games, GameKind};
use crate::stem_cache::StemCacheConfig;

const CONFIG_DIR: &str = ".lotus-music-cache";
const CONFIG_FILE: &str = "config.json";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct AppConfig {
    #[serde(default)]
    pub(crate) warframe_cache_dir: String,
    #[serde(default)]
    pub(crate) soulframe_cache_dir: String,
    #[serde(default)]
    pub(crate) active_game: GameKind,
    #[serde(default = "default_true")]
    pub(crate) disk_cache_enabled: bool,
    #[serde(default = "default_disk_dir")]
    pub(crate) disk_cache_dir: String,
    #[serde(default = "default_max_ram")]
    pub(crate) max_ram_tracks: usize,
    #[serde(default = "default_lang")]
    pub(crate) preferred_language: String,
    #[serde(default)]
    pub(crate) audio_autoplay: bool,
    #[serde(default)]
    pub(crate) last_track_path: String,
    #[serde(default)]
    pub(crate) last_state_idx: Option<usize>,
    #[serde(default)]
    pub(crate) last_preset_idx: Option<usize>,
}

fn default_true() -> bool {
    true
}

fn default_disk_dir() -> String {
    StemCacheConfig::default()
        .disk_dir
        .to_string_lossy()
        .to_string()
}

fn default_max_ram() -> usize {
    StemCacheConfig::default().max_ram_tracks
}

fn default_lang() -> String {
    "en".to_string()
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut cfg = Self {
            warframe_cache_dir: String::new(),
            soulframe_cache_dir: String::new(),
            active_game: GameKind::Warframe,
            disk_cache_enabled: default_true(),
            disk_cache_dir: default_disk_dir(),
            max_ram_tracks: default_max_ram(),
            preferred_language: default_lang(),
            audio_autoplay: false,
            last_track_path: String::new(),
            last_state_idx: None,
            last_preset_idx: None,
        };
        cfg.fill_detected_defaults();
        cfg
    }
}

impl AppConfig {
    pub(crate) fn path() -> PathBuf {
        PathBuf::from(CONFIG_DIR).join(CONFIG_FILE)
    }

    pub(crate) fn load() -> Self {
        let mut cfg: Self = std::fs::read(Self::path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        cfg.fill_detected_defaults();
        cfg
    }

    pub(crate) fn save(&self) -> std::io::Result<()> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_vec_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, &path)
    }

    pub(crate) fn fill_detected_defaults(&mut self) {
        for (gk, p) in detect_installed_games() {
            match gk {
                GameKind::Warframe if self.warframe_cache_dir.trim().is_empty() => {
                    self.warframe_cache_dir = p;
                }
                GameKind::Soulframe if self.soulframe_cache_dir.trim().is_empty() => {
                    self.soulframe_cache_dir = p;
                }
                _ => {}
            }
        }
        if self.active_game == GameKind::Warframe
            && self.warframe_cache_dir.trim().is_empty()
            && !self.soulframe_cache_dir.trim().is_empty()
        {
            self.active_game = GameKind::Soulframe;
        }
    }

    pub(crate) fn cache_dir_for(&self, game: GameKind) -> &str {
        match game {
            GameKind::Warframe => &self.warframe_cache_dir,
            GameKind::Soulframe => &self.soulframe_cache_dir,
        }
    }

    pub(crate) fn set_cache_dir_for(&mut self, game: GameKind, dir: String) {
        match game {
            GameKind::Warframe => self.warframe_cache_dir = dir,
            GameKind::Soulframe => self.soulframe_cache_dir = dir,
        }
    }

    pub(crate) fn has_valid_dir(&self, game: GameKind) -> bool {
        let s = self.cache_dir_for(game).trim();
        !s.is_empty() && Path::new(s).is_dir()
    }
}
