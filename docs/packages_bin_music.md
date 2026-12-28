# Packages.bin — Music Entities

Parsed via `lotus-lib` (`PackagesBin`) and `src/ee_parse.rs`.

## `MusicSequencer`
| Field | Parsed | Used | Notes |
| --- | :---: | :---: | --- |
| `path`, `parent` | ✅ | ✅ | Hierarchy & parent-chain inheritance |
| `SubtitlePriority` | ✅ | Display | Shown in Sequencer details |
| `DefaultTransition` | ✅ | ✅ | Fallback transition timing/curve |
| `TransitionArray` | ✅ | ✅ | Inherits from parent sequencer chain if empty |
| `MusicQueries` | ✅ | ✅ | Drives Game States, preset pools, simulator |
| `DistanceToEnemyLimits` | ✅ | ✅ | Slider bounds in Auto-Simulator |

## `MusicQuery` (inside `MusicQueries`)
| Field | Parsed | Used | Notes |
| --- | :---: | :---: | --- |
| `PresetName`, `MultiTrackMusic` | ✅ | ✅ | State label & target MTM set |
| `FaderPresets` | ✅ | ✅ | Allowed `P#` pool for the state |
| `MixEffect` | ✅ | ✅ | Snapshot ducking + tooltip/info box |
| `AlertedAgents`, `NearbyAgents`, `LocallyTargetingAgents`, `Intensity` | ✅ | ✅ | Auto-Simulator rules & tooltips |
| `ChanceToPlay`, `ValidTimeInState`, `MinReevalDelay`, `MinTimePostStateFail` | ✅ | ✅ | Auto-Simulator timing & probability |
| `RandomizedFaderPreset`, `RandomizeFaderTime` | ✅ | ✅ | Pool cycling (`Game` rule mode) |
| `ValidPreviousStates` | ✅ | Partial | Parsed, not strictly enforced on manual clicks |
| `VariableLinks` | ✅ | ✅ | Modulates stem fader gain (e.g. `RTV_DISTANCE_TO_ENEMY`) |
| `GameConditions` | ✅ | Display | Shown as badge & tooltip |

## `MultiTrackMusic`
| Field | Parsed | Used | Notes |
| --- | :---: | :---: | --- |
| `Tracks` (`name`, `volume`) | ✅ | ✅ | Stem list & `base_volume` |
| `FaderPresets` (`volumes`, `transitionInTime`, `fadeType`) | ✅ | ✅ | Inherited from parent `MultiTrackMusic` chain when empty |
| `StartTimePickMethod`, `StartTimes` | ✅ | ✅ | Cue buttons & shuffle start; inherited from parent when empty |

## `MixEffect`
| Field | Parsed | Used | Notes |
| --- | :---: | :---: | --- |
| `AttackTime`, `DecayTime` | ✅ | ✅ | Per-stem ducking ramp timing |
| `Duckings` (`mixGroup`, `gainAdjust`) | ✅ | ✅ | dB gain adjust matched against `SoundBank.mixing_group` |
