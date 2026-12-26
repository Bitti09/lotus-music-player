# Lotus Media Player

Local Rust desktop media player for Warframe/Soulframe dynamic music (`Packages.bin` `MusicSequencer` + `MultiTrackMusic` + `H/B/F.Misc` stems), single-track music files, and Bink 2 (`.bk2`) videos, powered by `lotus-lib` and `lotus-utils-audio`.

## Highlights

- **No re-encoding:** original `.ogg` / `.opus` / `.wav` stream bytes are extracted losslessly and kept untouched for raw export. Playback decodes directly in memory (`lewton` for Ogg Vorbis, `opus-decoder` for Ogg Opus, direct PCM for WAV).
- **Phase-locked multi-stem mixer (`cpal`):** a single shared sample cursor drives all stems in sync with smooth `CFT_LINEAR` / `CFT_EASE_IN` fades and inherited `CrossFadeOutCascadeDelay` / `CrossFadeOutTrackOrder` transitions.
- **Branch / State control & simulator:** click any `MusicQueries` branch or `FaderPreset`, or enable the Warframe simulator sliders (`AlertedAgents`, `Distance`).

## Run

```powershell
cargo run --release
```

Requires `oo2core_win64.lib` in `D:/usr/local/lib` (configured in `.cargo/config.toml`).
