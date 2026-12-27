//! Automatic matching between music entries and dialog voice lines using:
//! - Normalized quest/theme folder matching (`theme`)
//! - Episode/role token + alias scoring (`episode`, e.g. `WSS` <-> `WolfSix`, `Boss` <-> `Fight`, `CrimeScene` <-> `Clue`)
//! - Strong name/path overlap (`exact`)

use std::collections::{BTreeMap, BTreeSet};

use crate::loader::CacheCatalog;

/// Confidence tier for an automatic music-to-dialog link.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MatchTier {
    Exact = 0,
    Episode = 1,
    Theme = 2,
}

impl MatchTier {
    pub fn label(self) -> &'static str {
        match self {
            MatchTier::Exact => "exact",
            MatchTier::Episode => "episode",
            MatchTier::Theme => "theme",
        }
    }
}

/// One dialog line matched to a music entry.
#[derive(Clone, Debug)]
pub struct MatchedDialog {
    pub dialog_idx: usize,
    pub tier: MatchTier,
    pub score: u32,
}

/// A music entry together with its best matching dialog lines.
#[derive(Clone, Debug)]
pub struct MusicDialogGroup {
    pub entry_idx: usize,
    pub title: String,
    pub theme: String,
    pub best_tier: MatchTier,
    pub dialogs: Vec<MatchedDialog>,
}

const SKIP_SEGMENTS: &[&str] = &[
    "lotus",
    "music",
    "sounds",
    "dialog",
    "dynamicmusic",
    "cinematics",
    "single",
    "track",
    "backgroundmusic",
    "episodesmusic",
    "episodes",
    "wav",
    "musicsequencer",
    "multitrackmusic",
    "general",
    "barks",
];

fn normalize_segment(seg: &str) -> String {
    let mut s = seg.to_ascii_lowercase();
    for suffix in [".wav", "musicsequencer", "multitrackmusic", "music", "radio", "episodes", "episode"] {
        if let Some(stripped) = s.strip_suffix(suffix) {
            if stripped.len() >= 3 {
                s = stripped.to_string();
            }
        }
    }
    match s.as_str() {
        "nightwaveradio" | "nightwave" => "nightwave".to_string(),
        "wss" | "wolfsix" | "norawolfsaturnsix" => "wolfsix".to_string(),
        "theemissary" | "emissary" | "noraemissaryseasontwo" => "emissary".to_string(),
        "theglassmaker" | "glassmaker" | "seasonthreeglassmaker" | "glass" => "glassmaker".to_string(),
        "crimescene" | "clue" => "clue".to_string(),
        "boss" | "fight" | "nihilfight" => "boss".to_string(),
        "weave" => "weave".to_string(),
        "zealpreloid" | "zealoidprelate" | "zealoidprelateseasontwo" => "zealoidprelate".to_string(),
        _ => s,
    }
}

fn split_camel_tokens(s: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if !c.is_ascii_alphanumeric() {
            if !cur.is_empty() {
                tokens.push(cur.to_ascii_lowercase());
                cur.clear();
            }
            continue;
        }
        let is_split = !cur.is_empty()
            && c.is_ascii_uppercase()
            && (chars.get(i.wrapping_sub(1)).is_some_and(|p| p.is_ascii_lowercase())
                || chars.get(i + 1).is_some_and(|n| n.is_ascii_lowercase()));
        if is_split {
            tokens.push(cur.to_ascii_lowercase());
            cur.clear();
        }
        cur.push(c);
    }
    if !cur.is_empty() {
        tokens.push(cur.to_ascii_lowercase());
    }
    tokens
}

fn normalize_token(t: &str) -> Option<String> {
    let norm = match t {
        "one" | "1" | "i" => return Some("ep1".to_string()),
        "two" | "2" => return Some("ep2".to_string()),
        "three" | "3" => return Some("ep3".to_string()),
        "four" | "4" => return Some("ep4".to_string()),
        "five" | "5" => return Some("ep5".to_string()),
        "wss" | "wolf" | "wolfsix" => "wolfsix",
        "emissary" => "emissary",
        "glass" | "glassmaker" => "glassmaker",
        "crime" | "scene" | "crimescene" | "clue" => "clue",
        "boss" | "fight" => "boss",
        "weave" => "weave",
        "zeal" | "preloid" | "zealoid" | "prelate" => "zealoidprelate",
        "spawn" | "injured" => "boss",
        "nora" | "night" | "music" | "episode" | "episodes" | "the" | "of" | "wav" | "d" | "en"
        | "radio" | "bg" | "intro" | "done" | "part" => return None,
        other if other.len() >= 3 => other,
        _ => return None,
    };
    Some(norm.to_string())
}

fn path_themes(path: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let dir_parts = if parts.len() > 1 { &parts[..parts.len() - 1] } else { &parts[..] };
    for seg in dir_parts {
        let low = seg.to_ascii_lowercase();
        if SKIP_SEGMENTS.contains(&low.as_str()) {
            continue;
        }
        let n = normalize_segment(seg);
        if n.len() >= 3 && !SKIP_SEGMENTS.contains(&n.as_str()) {
            out.insert(n);
        }
    }
    out
}

fn entity_tokens(path: &str) -> BTreeSet<String> {
    let base = path.rsplit('/').next().unwrap_or(path);
    let stem = base.strip_suffix(".wav").unwrap_or(base);
    let mut out = BTreeSet::new();
    for tok in split_camel_tokens(stem) {
        if let Some(n) = normalize_token(&tok) {
            out.insert(n);
        }
    }
    out
}

/// Builds grouped music-to-dialog matches using an inverted theme index (fast even for 27k+ dialogs).
pub fn build_match_groups(catalog: &CacheCatalog) -> Vec<MusicDialogGroup> {
    let dlg_meta: Vec<(BTreeSet<String>, BTreeSet<String>)> = catalog
        .dialogs
        .iter()
        .map(|d| (path_themes(&d.path), entity_tokens(&d.path)))
        .collect();

    // Inverted index: normalized theme -> dialog indices sharing that theme.
    let mut by_theme: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (d_idx, (d_themes, _)) in dlg_meta.iter().enumerate() {
        for th in d_themes {
            by_theme.entry(th.clone()).or_default().push(d_idx);
        }
    }

    let mut groups = Vec::new();
    let mut seen_candidates = BTreeSet::new();
    for (entry_idx, entry) in catalog.entries.iter().enumerate() {
        let m_themes = path_themes(&entry.path);
        if m_themes.is_empty() {
            continue;
        }
        seen_candidates.clear();
        for th in &m_themes {
            if let Some(list) = by_theme.get(th) {
                seen_candidates.extend(list.iter().copied());
            }
        }
        if seen_candidates.is_empty() {
            continue;
        }
        let m_tokens = entity_tokens(&entry.path);
        let m_has_ep = m_tokens.iter().any(|t| t.starts_with("ep"));
        let m_has_role = m_tokens
            .iter()
            .any(|t| matches!(t.as_str(), "clue" | "boss" | "weave"));
        let m_series: BTreeSet<&str> = m_tokens
            .iter()
            .map(String::as_str)
            .filter(|t| matches!(*t, "wolfsix" | "emissary" | "glassmaker" | "zealoidprelate"))
            .collect();

        let mut matched = Vec::new();
        for &d_idx in &seen_candidates {
            let (d_themes, d_tokens) = &dlg_meta[d_idx];
            let shared_themes = m_themes.intersection(d_themes).count();
            let shared_tokens: Vec<&String> = m_tokens.intersection(d_tokens).collect();
            let shared_ep = shared_tokens.iter().any(|t| t.starts_with("ep"));
            let shared_role = shared_tokens
                .iter()
                .any(|t| matches!(t.as_str(), "clue" | "boss" | "weave"));
            let d_series: BTreeSet<&str> = d_tokens
                .iter()
                .map(String::as_str)
                .filter(|t| matches!(*t, "wolfsix" | "emissary" | "glassmaker" | "zealoidprelate"))
                .collect();
            // Never cross-match two different series (e.g. Glassmaker Ep5 Nihil into WSS Ep5).
            if !m_series.is_empty() && !d_series.is_empty() && m_series.is_disjoint(&d_series) {
                continue;
            }
            let shared_series = !m_series.is_empty() && !m_series.is_disjoint(&d_series);

            // Compute score & tier.
            let (score, tier) = if shared_series && (shared_ep || shared_role) {
                (90 + shared_tokens.len() as u32 * 5, MatchTier::Episode)
            } else if shared_themes > 0 && (shared_ep || shared_role) {
                (75 + shared_tokens.len() as u32 * 5, MatchTier::Episode)
            } else if m_has_ep && !shared_ep {
                // Skip generic theme-only noise on episode-specific tracks.
                continue;
            } else if m_has_role && !shared_role {
                continue;
            } else if shared_themes > 0 && shared_tokens.len() >= 2 {
                (65 + shared_tokens.len() as u32 * 5, MatchTier::Exact)
            } else if shared_themes > 0 {
                (25 + shared_themes as u32 * 10, MatchTier::Theme)
            } else {
                continue;
            };

            matched.push(MatchedDialog {
                dialog_idx: d_idx,
                tier,
                score,
            });
        }

        if matched.is_empty() {
            continue;
        }
        // Order matched dialogs so each NextTransmission chain starts at its head
        // and follows exact in-game sequence (e.g. 0220 -> 0230 -> 0240).
        matched.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| catalog.dialogs[a.dialog_idx].path.cmp(&catalog.dialogs[b.dialog_idx].path))
        });
        matched.truncate(40);

        let path_to_pos: BTreeMap<String, usize> = matched
            .iter()
            .enumerate()
            .map(|(pos, m)| (catalog.dialogs[m.dialog_idx].path.to_ascii_lowercase(), pos))
            .collect();
        let mut has_prev = vec![false; matched.len()];
        for m in &matched {
            let nxt = catalog.dialogs[m.dialog_idx]
                .next_transmission
                .to_ascii_lowercase();
            if !nxt.is_empty() {
                if let Some(&pos) = path_to_pos.get(&nxt) {
                    has_prev[pos] = true;
                }
            }
        }
        let mut visited = vec![false; matched.len()];
        let mut ordered = Vec::with_capacity(matched.len());
        // First emit chain heads (lines with no predecessor in this group) and follow their links.
        for start in 0..matched.len() {
            if has_prev[start] || visited[start] {
                continue;
            }
            if catalog.dialogs[matched[start].dialog_idx]
                .next_transmission
                .is_empty()
            {
                continue;
            }
            let mut cur = Some(start);
            while let Some(pos) = cur {
                if visited[pos] {
                    break;
                }
                visited[pos] = true;
                ordered.push(matched[pos].clone());
                let nxt = catalog.dialogs[matched[pos].dialog_idx]
                    .next_transmission
                    .to_ascii_lowercase();
                cur = if nxt.is_empty() {
                    None
                } else {
                    path_to_pos.get(&nxt).copied()
                };
            }
        }
        // Then append remaining standalone/cycle lines in score+path order.
        for (pos, item) in matched.into_iter().enumerate() {
            if !visited[pos] {
                ordered.push(item);
            }
        }
        let matched = ordered;
        let best_tier = matched
            .iter()
            .map(|m| m.tier)
            .min()
            .unwrap_or(MatchTier::Theme);

        // Pick a readable theme bucket label (capitalize first segment).
        let theme = m_themes
            .iter()
            .next()
            .cloned()
            .unwrap_or_else(|| "Other".to_string());

        groups.push(MusicDialogGroup {
            entry_idx,
            title: entry.display_name.clone(),
            theme,
            best_tier,
            dialogs: matched,
        });
    }

    groups.sort_by(|a, b| {
        a.theme
            .cmp(&b.theme)
            .then_with(|| a.best_tier.cmp(&b.best_tier))
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    groups
}
