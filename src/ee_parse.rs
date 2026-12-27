//! Minimal parser for Evolution Engine `Key=Value` / `{ ... }` property blocks
//! found in `Packages.bin` (`MultiTrackMusic` and `MusicSequencer` entities).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A generic node in an Evolution Engine property block.
#[derive(Clone, Debug, PartialEq)]
pub enum EeValue {
    /// Scalar text value (string, number, or enum identifier).
    Scalar(String),
    /// Indexed list of values (`{ v0, v1, ... }`).
    List(Vec<EeValue>),
    /// Key-value object (`{ Key=Value ... }`).
    Object(BTreeMap<String, EeValue>),
}

impl EeValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            EeValue::Scalar(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_f32(&self) -> Option<f32> {
        self.as_str()?.trim().parse().ok()
    }

    pub fn as_i32(&self) -> Option<i32> {
        self.as_str()?.trim().parse().ok()
    }

    pub fn as_usize(&self) -> Option<usize> {
        self.as_str()?.trim().parse().ok()
    }

    pub fn as_list(&self) -> Option<&[EeValue]> {
        match self {
            EeValue::List(v) => Some(v.as_slice()),
            _ => None,
        }
    }

    pub fn as_obj(&self) -> Option<&BTreeMap<String, EeValue>> {
        match self {
            EeValue::Object(m) => Some(m),
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&EeValue> {
        self.as_obj()?.get(key)
    }

    pub fn f32_list(&self) -> Vec<f32> {
        self.as_list()
            .map(|items| items.iter().filter_map(EeValue::as_f32).collect())
            .unwrap_or_default()
    }

    pub fn usize_list(&self) -> Vec<usize> {
        self.as_list()
            .map(|items| items.iter().filter_map(EeValue::as_usize).collect())
            .unwrap_or_default()
    }

    pub fn i32_list(&self) -> Vec<i32> {
        self.as_list()
            .map(|items| items.iter().filter_map(EeValue::as_i32).collect())
            .unwrap_or_default()
    }

    pub fn f32_range(&self) -> Option<(f32, f32)> {
        let vals = self.f32_list();
        if vals.len() >= 2 {
            Some((vals[0], vals[1]))
        } else {
            None
        }
    }

    pub fn i32_range(&self) -> Option<(i32, i32)> {
        let vals = self.i32_list();
        if vals.len() >= 2 {
            Some((vals[0], vals[1]))
        } else {
            None
        }
    }
}

/// Parses a top-level Evolution Engine property block into an `EeValue::Object`.
pub fn parse_ee_block(input: &str) -> BTreeMap<String, EeValue> {
    let tokens = tokenize(input);
    let mut pos = 0;
    parse_object_body(&tokens, &mut pos, false)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    LBrace,
    RBrace,
    Eq,
    Comma,
    Atom(String),
}

fn tokenize(input: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        match c {
            '{' => {
                out.push(Tok::LBrace);
                i += 1;
            }
            '}' => {
                out.push(Tok::RBrace);
                i += 1;
            }
            '=' => {
                out.push(Tok::Eq);
                i += 1;
            }
            ',' => {
                out.push(Tok::Comma);
                i += 1;
            }
            '"' => {
                i += 1;
                let mut s = String::new();
                while i < chars.len() && chars[i] != '"' {
                    s.push(chars[i]);
                    i += 1;
                }
                if i < chars.len() {
                    i += 1;
                }
                out.push(Tok::Atom(s));
            }
            _ => {
                let mut s = String::new();
                while i < chars.len() {
                    let ch = chars[i];
                    if ch.is_whitespace() || matches!(ch, '{' | '}' | '=' | ',') {
                        break;
                    }
                    s.push(ch);
                    i += 1;
                }
                out.push(Tok::Atom(s));
            }
        }
    }
    out
}

fn parse_value(tokens: &[Tok], pos: &mut usize) -> EeValue {
    match tokens.get(*pos) {
        Some(Tok::LBrace) => {
            *pos += 1;
            // Peek ahead: empty brace, object (Atom '=' ...), or list.
            match (tokens.get(*pos), tokens.get(*pos + 1)) {
                (Some(Tok::RBrace), _) => {
                    *pos += 1;
                    EeValue::List(Vec::new())
                }
                (Some(Tok::Atom(_)), Some(Tok::Eq)) => {
                    EeValue::Object(parse_object_body(tokens, pos, true))
                }
                _ => EeValue::List(parse_list_body(tokens, pos)),
            }
        }
        Some(Tok::Atom(s)) => {
            *pos += 1;
            EeValue::Scalar(s.clone())
        }
        _ => EeValue::Scalar(String::new()),
    }
}

fn parse_object_body(tokens: &[Tok], pos: &mut usize, stop_at_brace: bool) -> BTreeMap<String, EeValue> {
    let mut map = BTreeMap::new();
    while *pos < tokens.len() {
        match tokens.get(*pos) {
            Some(Tok::RBrace) if stop_at_brace => {
                *pos += 1;
                break;
            }
            Some(Tok::Comma) => {
                *pos += 1;
            }
            Some(Tok::Atom(key)) if matches!(tokens.get(*pos + 1), Some(Tok::Eq)) => {
                let k = key.clone();
                *pos += 2;
                let v = parse_value(tokens, pos);
                map.insert(k, v);
            }
            _ => {
                *pos += 1;
            }
        }
    }
    map
}

fn parse_list_body(tokens: &[Tok], pos: &mut usize) -> Vec<EeValue> {
    let mut items = Vec::new();
    while *pos < tokens.len() {
        match tokens.get(*pos) {
            Some(Tok::RBrace) => {
                *pos += 1;
                break;
            }
            Some(Tok::Comma) => {
                *pos += 1;
            }
            _ => {
                items.push(parse_value(tokens, pos));
            }
        }
    }
    items
}

/// Fade curve types declared in `MultiTrackMusic` and `MusicSequencer`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FadeCurve {
    #[default]
    Linear,
    EaseIn,
    EaseOut,
    Other,
}

impl FadeCurve {
    pub fn parse(s: &str) -> Self {
        match s.trim() {
            "CFT_LINEAR" => Self::Linear,
            "CFT_EASE_IN" => Self::EaseIn,
            "CFT_EASE_OUT" => Self::EaseOut,
            _ => Self::Other,
        }
    }

    pub fn apply(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::EaseIn => t * t,
            Self::EaseOut => 1.0 - (1.0 - t) * (1.0 - t),
            Self::Linear | Self::Other => t,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Linear => "LINEAR",
            Self::EaseIn => "EASE_IN",
            Self::EaseOut => "EASE_OUT",
            Self::Other => "OTHER",
        }
    }
}

/// A single stem reference inside `MultiTrackMusic.Tracks`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TrackStemDef {
    pub name: String,
    pub volume: f32,
}

/// A stem mix preset inside `MultiTrackMusic.FaderPresets`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FaderPreset {
    pub volumes: Vec<f32>,
    pub transition_in_time: f32,
    pub fade_type: FadeCurve,
}

/// Parsed `MultiTrackMusic` entity.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MultiTrackMusic {
    pub path: String,
    pub tracks: Vec<TrackStemDef>,
    pub fader_presets: Vec<FaderPreset>,
    pub start_time_pick_method: String,
    #[serde(default)]
    pub start_times: Vec<f32>,
}

impl MultiTrackMusic {
    pub fn parse(path: String, text: &str) -> Self {
        let root = parse_ee_block(text);
        let tracks = root
            .get("Tracks")
            .and_then(EeValue::as_list)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|it| {
                        let name = it.get("Music")?.as_str()?.to_string();
                        let volume = it.get("Volume").and_then(EeValue::as_f32).unwrap_or(1.0);
                        Some(TrackStemDef { name, volume })
                    })
                    .collect()
            })
            .unwrap_or_default();

        let fader_presets = root
            .get("FaderPresets")
            .and_then(EeValue::as_list)
            .map(|items| {
                items
                    .iter()
                    .map(|it| FaderPreset {
                        volumes: it.get("volumes").map(EeValue::f32_list).unwrap_or_default(),
                        transition_in_time: it
                            .get("transitionInTime")
                            .and_then(EeValue::as_f32)
                            .unwrap_or(4.0),
                        fade_type: it
                            .get("fadeType")
                            .and_then(EeValue::as_str)
                            .map(FadeCurve::parse)
                            .unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default();

        let start_time_pick_method = root
            .get("StartTimePickMethod")
            .and_then(EeValue::as_str)
            .unwrap_or("")
            .to_string();
        let start_times = root
            .get("StartTimes")
            .map(EeValue::f32_list)
            .unwrap_or_default();

        Self {
            path,
            tracks,
            fader_presets,
            start_time_pick_method,
            start_times,
        }
    }
}

/// Default transition timing for a `MusicSequencer`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TransitionDef {
    pub from_state: i32,
    pub to_state: i32,
    #[serde(default)]
    pub transition_sound: String,
    pub cross_fade_in_time: f32,
    pub cross_fade_in_type: FadeCurve,
    pub cross_fade_out_time: f32,
    pub cross_fade_out_type: FadeCurve,
    pub cascade_delay: f32,
    pub track_order: Vec<usize>,
}

impl Default for TransitionDef {
    fn default() -> Self {
        Self {
            from_state: -1,
            to_state: -1,
            transition_sound: String::new(),
            cross_fade_in_time: 4.0,
            cross_fade_in_type: FadeCurve::Linear,
            cross_fade_out_time: 4.0,
            cross_fade_out_type: FadeCurve::Linear,
            cascade_delay: 0.0,
            track_order: Vec::new(),
        }
    }
}

/// A single branch/state inside `MusicSequencer.MusicQueries`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VariableLink {
    pub var: String,
    pub fader_range: (f32, f32),
    pub invert_range: bool,
    pub fader_track: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameConditionInfo {
    pub name: String,
    pub compare: String,
    pub value: f32,
}

impl GameConditionInfo {
    pub fn short_label(&self) -> String {
        let op = match self.compare.as_str() {
            "CT_EQUAL" => "==",
            "CT_NOT_EQUAL" => "!=",
            "CT_GREATER" => ">",
            "CT_GREATER_EQUAL" => ">=",
            "CT_LESS" => "<",
            "CT_LESS_EQUAL" => "<=",
            _ => "=",
        };
        if (self.value.fract()).abs() < 0.001 {
            format!("{}{op}{}", self.name, self.value as i32)
        } else {
            format!("{}{op}{:.1}", self.name, self.value)
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MusicQuery {
    pub index: usize,
    pub preset_name: String,
    pub multi_track_music: String,
    pub mix_effect: String,
    pub fader_presets: Vec<usize>,
    pub alerted_agents: (i32, i32),
    pub nearby_agents: (i32, i32),
    pub nearness_threshold: (i32, i32),
    pub min_reeval_delay: f32,
    pub min_time_post_state_fail: f32,
    pub valid_previous_states: Vec<usize>,
    pub randomize_fader_time: (i32, i32),
    pub randomized_fader_preset: bool,
    #[serde(default)]
    pub valid_time_in_state: (f32, f32),
    #[serde(default)]
    pub intensity: (i32, i32),
    #[serde(default)]
    pub chance_to_play: f32,
    #[serde(default)]
    pub locally_targeting_agents: (i32, i32),
    #[serde(default)]
    pub variable_links: Vec<VariableLink>,
    #[serde(default)]
    pub game_conditions: Vec<GameConditionInfo>,
}

/// Lightweight parsed metadata for a `MixEffect` snapshot entity.
/// Metadata extracted from a `MixEffect` snapshot entity referenced by a `MusicQuery`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MixEffectInfo {
    pub path: String,
    pub parent: String,
    pub summary: String,
    #[serde(default)]
    pub attack_time: f32,
    #[serde(default)]
    pub decay_time: f32,
    /// `(mix_group, gain_adjust_db)` entries from `Duckings={ ... }`.
    #[serde(default)]
    pub duckings: Vec<(String, f32)>,
}

impl MixEffectInfo {
    pub fn parse(path: String, parent: String, text: &str) -> Self {
        let root = parse_ee_block(text);
        let attack_time = root.get("AttackTime").and_then(EeValue::as_f32).unwrap_or(0.5);
        let decay_time = root.get("DecayTime").and_then(EeValue::as_f32).unwrap_or(0.5);
        let duckings: Vec<(String, f32)> = root
            .get("Duckings")
            .and_then(EeValue::as_list)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|it| {
                        let grp = it.get("mixGroup").and_then(EeValue::as_str)?.trim();
                        let db = it.get("gainAdjust").and_then(EeValue::as_f32)?;
                        if grp.is_empty() {
                            None
                        } else {
                            Some((grp.to_string(), db))
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let summary = if duckings.is_empty() {
            text.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && *l != "{" && *l != "}")
                .take(4)
                .collect::<Vec<_>>()
                .join(" | ")
        } else {
            format!(
                "{} duckings (atk {:.1}s / dec {:.1}s)",
                duckings.len(),
                attack_time,
                decay_time
            )
        };
        Self {
            path,
            parent,
            summary,
            attack_time,
            decay_time,
            duckings,
        }
    }
}

/// Parsed `MusicSequencer` entity (with inherited transition rules merged from parents).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MusicSequencer {
    pub path: String,
    pub parent: String,
    #[serde(default)]
    pub subtitle_priority: String,
    pub default_transition: TransitionDef,
    pub transitions: Vec<TransitionDef>,
    pub queries: Vec<MusicQuery>,
    pub distance_to_enemy_limits: (i32, i32),
}

impl MusicSequencer {
    pub fn parse(path: String, parent: String, text: &str) -> Self {
        let root = parse_ee_block(text);
        let default_transition = root
            .get("DefaultTransition")
            .map(parse_transition)
            .unwrap_or_default();
        let transitions = root
            .get("TransitionArray")
            .and_then(EeValue::as_list)
            .map(|items| items.iter().map(parse_transition).collect())
            .unwrap_or_default();
        let queries = root
            .get("MusicQueries")
            .and_then(EeValue::as_list)
            .map(|items| {
                items
                    .iter()
                    .enumerate()
                    .map(|(index, it)| MusicQuery {
                        index,
                        preset_name: it
                            .get("PresetName")
                            .and_then(EeValue::as_str)
                            .unwrap_or("Unnamed")
                            .to_string(),
                        multi_track_music: it
                            .get("MultiTrackMusic")
                            .and_then(EeValue::as_str)
                            .unwrap_or("")
                            .to_string(),
                        mix_effect: it
                            .get("MixEffect")
                            .and_then(EeValue::as_str)
                            .unwrap_or("")
                            .to_string(),
                        fader_presets: it
                            .get("FaderPresets")
                            .map(EeValue::usize_list)
                            .unwrap_or_default(),
                        alerted_agents: it
                            .get("AlertedAgents")
                            .and_then(EeValue::i32_range)
                            .unwrap_or((0, 100)),
                        nearby_agents: it
                            .get("NearbyAgents")
                            .and_then(EeValue::i32_range)
                            .unwrap_or((0, 100)),
                        nearness_threshold: it
                            .get("NearnessThreshold")
                            .and_then(EeValue::i32_range)
                            .unwrap_or((0, 100)),
                        min_reeval_delay: it
                            .get("MinReevalDelay")
                            .and_then(EeValue::as_f32)
                            .unwrap_or(0.0),
                        min_time_post_state_fail: it
                            .get("MinTimePostStateFail")
                            .and_then(EeValue::as_f32)
                            .unwrap_or(0.0),
                        valid_previous_states: it
                            .get("ValidPreviousStates")
                            .map(EeValue::usize_list)
                            .unwrap_or_default(),
                        randomize_fader_time: it
                            .get("RandomizeFaderTime")
                            .and_then(EeValue::i32_range)
                            .unwrap_or((0, 0)),
                        randomized_fader_preset: it
                            .get("RandomizedFaderPreset")
                            .and_then(EeValue::as_i32)
                            .unwrap_or(0)
                            != 0,
                        valid_time_in_state: it
                            .get("ValidTimeInState")
                            .and_then(EeValue::f32_range)
                            .unwrap_or((0.0, 0.0)),
                        intensity: it
                            .get("Intensity")
                            .and_then(EeValue::i32_range)
                            .unwrap_or((0, 100)),
                        chance_to_play: it
                            .get("ChanceToPlay")
                            .and_then(EeValue::as_f32)
                            .unwrap_or(1.0),
                        locally_targeting_agents: it
                            .get("LocallyTargetingAgents")
                            .and_then(EeValue::i32_range)
                            .unwrap_or((0, 100)),
                        variable_links: it
                            .get("VariableLinks")
                            .and_then(EeValue::as_list)
                            .map(|links| {
                                links
                                    .iter()
                                    .filter_map(|vl| {
                                        let var = vl.get("var").and_then(EeValue::as_str)?.to_string();
                                        let fader_track = vl
                                            .get("faderTrack")
                                            .and_then(EeValue::as_i32)?
                                            .max(0) as usize;
                                        let fader_range = vl
                                            .get("faderRange")
                                            .and_then(EeValue::f32_range)
                                            .unwrap_or((0.0, 1.0));
                                        let invert_range = vl
                                            .get("invertRange")
                                            .and_then(EeValue::as_i32)
                                            .unwrap_or(0)
                                            != 0;
                                        Some(VariableLink {
                                            var,
                                            fader_range,
                                            invert_range,
                                            fader_track,
                                        })
                                    })
                                    .collect()
                            })
                            .unwrap_or_default(),
                        game_conditions: it
                            .get("GameConditions")
                            .and_then(EeValue::as_list)
                            .map(|conds| {
                                conds
                                    .iter()
                                    .filter_map(|gc| {
                                        let inner = gc
                                            .get("Condition:SCndNetPersistentVarCompare")
                                            .or_else(|| gc.get("Condition:CndNetPersistentVarCompare"))?;
                                        let name = inner.get("Name").and_then(EeValue::as_str)?.to_string();
                                        let compare = inner
                                            .get("Compare")
                                            .and_then(EeValue::as_str)
                                            .unwrap_or("CT_EQUAL")
                                            .to_string();
                                        let value = inner.get("Value").and_then(EeValue::as_f32).unwrap_or(0.0);
                                        Some(GameConditionInfo {
                                            name,
                                            compare,
                                            value,
                                        })
                                    })
                                    .collect()
                            })
                            .unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let distance_to_enemy_limits = root
            .get("DistanceToEnemyLimits")
            .and_then(EeValue::i32_range)
            .unwrap_or((0, 50));

        let subtitle_priority = root
            .get("SubtitlePriority")
            .and_then(EeValue::as_str)
            .unwrap_or("")
            .to_string();

        Self {
            path,
            parent,
            subtitle_priority,
            default_transition,
            transitions,
            queries,
            distance_to_enemy_limits,
        }
    }

    /// Finds an explicit transition rule matching `from -> to`, or falls back to `default_transition`.
    pub fn transition_for(&self, from_state: usize, to_state: usize) -> &TransitionDef {
        self.transitions
            .iter()
            .find(|t| t.from_state == from_state as i32 && t.to_state == to_state as i32)
            .unwrap_or(&self.default_transition)
    }
}

fn parse_transition(v: &EeValue) -> TransitionDef {
    TransitionDef {
        from_state: v.get("FromState").and_then(EeValue::as_i32).unwrap_or(-1),
        to_state: v.get("ToState").and_then(EeValue::as_i32).unwrap_or(-1),
        transition_sound: v
            .get("TransitionSound")
            .and_then(EeValue::as_str)
            .unwrap_or("")
            .to_string(),
        cross_fade_in_time: v
            .get("CrossFadeInTime")
            .and_then(EeValue::as_f32)
            .unwrap_or(4.0),
        cross_fade_in_type: v
            .get("CrossFadeInType")
            .and_then(EeValue::as_str)
            .map(FadeCurve::parse)
            .unwrap_or_default(),
        cross_fade_out_time: v
            .get("CrossFadeOutTime")
            .and_then(EeValue::as_f32)
            .unwrap_or(4.0),
        cross_fade_out_type: v
            .get("CrossFadeOutType")
            .and_then(EeValue::as_str)
            .map(FadeCurve::parse)
            .unwrap_or_default(),
        cascade_delay: v
            .get("CrossFadeOutCascadeDelay")
            .and_then(EeValue::as_f32)
            .unwrap_or(0.0),
        track_order: v
            .get("CrossFadeOutTrackOrder")
            .map(EeValue::usize_list)
            .unwrap_or_default(),
    }
}
