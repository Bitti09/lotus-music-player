# SoundBank (Companion Metadata)

Extensionless companion entity next to audio `.wav` files in `H.Misc`, parsed via `lotus-utils-audio` (`SoundBank`) into `StemBankMeta` (`src/loader.rs`).

| Field | Parsed | Used | Notes |
| --- | :---: | :---: | --- |
| `gain_db` (`bank_defaults.gain` + sample gain) | ✅ | ✅ | Normalized relative to the loudest stem (`0.0 dB` ref) to avoid over-boosting |
| `play_mode_looping` (`LOOPING` / `ONE_SHOT`) | ✅ | ✅ | Disables looping for `ONE_SHOT` tracks and shown in Metadata/Headroom box |
| `pitch` (`{min, max}`) | ✅ | ✅ | Midpoint applied as `pitch_rate` (clamped `0.5..=2.0`) and shown if `!= 1.00x` |
| `mixing_group` | ✅ | ✅ | Matched against `MixEffect.Duckings` for per-stem snapshot ducking |
| `mix_priority` | ✅ | ❌ | Parsed into `StemBankMeta`, not enforced in mixer |
| `envelope_secs` (`attack`, `decay`) | ✅ | Partial | `attack` applied as fade-in ramp; `decay` parsed only |
| `ducking_secs` (`attack`, `sustain`, `decay`) | ✅ | Partial | `attack` and `decay` control overlay ducking ramp; `sustain` parsed only |
