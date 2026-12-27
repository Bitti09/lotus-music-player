use std::path::Path;

use serde::{Deserialize, Serialize};

/// Supported Evolution Engine games sharing the `Cache.Windows` archive layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GameKind {
    #[default]
    Warframe,
    Soulframe,
}

impl GameKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Warframe => "Warframe",
            Self::Soulframe => "Soulframe",
        }
    }

    pub fn cache_slug(self) -> &'static str {
        match self {
            Self::Warframe => "warframe",
            Self::Soulframe => "soulframe",
        }
    }

    pub fn profile(self) -> &'static GameProfile {
        match self {
            Self::Warframe => &WARFRAME_PROFILE,
            Self::Soulframe => &SOULFRAME_PROFILE,
        }
    }

    /// Detects the game from `H.Misc` file paths.
    /// Soulframe still contains a few thousand leftover `/Lotus/` files, so we compare counts.
    pub fn detect_from_paths<'a>(paths: impl IntoIterator<Item = &'a str>) -> Self {
        let mut sf_count = 0usize;
        let mut lotus_count = 0usize;
        for p in paths {
            if p.starts_with("/SF/") {
                sf_count += 1;
            } else if p.starts_with("/Lotus/") {
                lotus_count += 1;
            }
        }
        if sf_count > 0 && sf_count >= lotus_count {
            Self::Soulframe
        } else {
            Self::Warframe
        }
    }

    /// Fast heuristic based on the install path before opening `H.Misc.toc`.
    pub fn detect_from_dir(cache_dir: &Path) -> Self {
        let s = cache_dir.to_string_lossy().to_ascii_lowercase();
        if s.contains("soulframe") {
            Self::Soulframe
        } else {
            Self::Warframe
        }
    }
}

/// Game-specific internal cache path prefixes.
#[derive(Debug)]
pub struct GameProfile {
    pub root_prefix: &'static str,
    pub dialog_prefix: &'static str,
    pub transmissions_prefix: &'static str,
    pub language_prefix: &'static str,
    pub subtitles_prefix: &'static str,
    pub levels_prefix: &'static str,
}

pub const WARFRAME_PROFILE: GameProfile = GameProfile {
    root_prefix: "/Lotus/",
    dialog_prefix: "/Lotus/Sounds/Dialog/",
    transmissions_prefix: "/Lotus/Types/Game/Transmissions/",
    language_prefix: "/Lotus/Language/",
    subtitles_prefix: "/Lotus/Language/Subtitles/",
    levels_prefix: "/Lotus/Levels/",
};

pub const SOULFRAME_PROFILE: GameProfile = GameProfile {
    root_prefix: "/SF/",
    dialog_prefix: "/SF/Sounds/Dialog/",
    transmissions_prefix: "/SF/Types/Game/Transmissions/",
    language_prefix: "/SF/Language/",
    subtitles_prefix: "/SF/Language/Subtitles/",
    levels_prefix: "/SF/Levels/",
};

/// Scans common install locations for Warframe and Soulframe `Cache.Windows` directories.
pub fn detect_installed_games() -> Vec<(GameKind, String)> {
    let mut found = Vec::new();
    let local_app_data = std::env::var("LOCALAPPDATA").ok();

    let mut wf_candidates = vec![
        r"C:\Program Files (x86)\Steam\steamapps\common\Warframe\Cache.Windows".to_string(),
        r"C:\Program Files\Steam\steamapps\common\Warframe\Cache.Windows".to_string(),
        r"D:\SteamLibrary\steamapps\common\Warframe\Cache.Windows".to_string(),
        r"E:\SteamLibrary\steamapps\common\Warframe\Cache.Windows".to_string(),
        r"D:\Warframe\Downloaded\Public\Cache.Windows".to_string(),
        r"C:\Warframe\Downloaded\Public\Cache.Windows".to_string(),
    ];
    if let Some(ref lad) = local_app_data {
        wf_candidates.push(format!(r"{lad}\Warframe\Downloaded\Public\Cache.Windows"));
    }
    if let Some(p) = wf_candidates.into_iter().find(|p| Path::new(p).is_dir()) {
        found.push((GameKind::Warframe, p));
    }

    let mut sf_candidates = vec![
        r"D:\Soulframe\Downloaded\Public\Cache.Windows".to_string(),
        r"C:\Soulframe\Downloaded\Public\Cache.Windows".to_string(),
    ];
    if let Some(ref lad) = local_app_data {
        sf_candidates.push(format!(r"{lad}\Soulframe\Downloaded\Public\Cache.Windows"));
    }
    if let Some(p) = sf_candidates.into_iter().find(|p| Path::new(p).is_dir()) {
        found.push((GameKind::Soulframe, p));
    }

    found
}
