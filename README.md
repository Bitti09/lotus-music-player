# Lotus Media Player

Local Rust desktop media player for Warframe / Soulframe dynamic music (`Packages.bin` `MusicSequencer` + `MultiTrackMusic` + `H/B/F.Misc` stems), single-track music files, Bink 2 (`.bk2`) videos, and dialogs (`Languages.bin` + NPC portraits), powered by [`lotus-lib`](https://github.com/Bitti09/lotus-lib), `lotus-utils-audio`, and `lotus-utils-texture`.

> **Status:** Early preview — playback is the tested part. Features marked with 🚧 are **WIP**.

## Parser Comparison

| Format / Entity | Status | Implementation | Notes |
| --- | --- | --- | --- |
| `H/B/F.Misc` (`.toc` / `.cache`) | ✅ Available | `lotus-lib` | Content-fingerprinted index cache, auto-cleanup of old index versions |
| `Packages.bin` (`MusicSequencer`, `MultiTrackMusic`, `MixEffect`) | ✅ Available | `lotus-lib` + `src/ee_parse.rs` | Inherits `TransitionArray` (SEQ) and `FaderPresets` / `StartTimes` (MTM) from parent chains |
| `SoundBank` (gain, pitch, envelope, ducking, `play_mode`) | ✅ Available | `lotus-utils-audio` | Data-driven normalization and mix-group ducking |
| Audio stems (`.ogg`, `.opus`, `.wav`) | ✅ Available | `lewton` + runtime `ffmpeg` | Vorbis native via `lewton`; Opus (and Vorbis fallback) decoded in memory via local `ffmpeg` |
| `Languages.bin` (`H.Misc_<code>`) | ✅ Available | `src/languages.rs` (pure Rust) | Live language switcher for all installed language packs |
| NPC Portraits (`H/B/F.Texture`) | ✅ Available | `lotus-utils-texture` + `image_dds` | On-demand decode with capped texture cache |
| Bink 2 video (`.bk2`) | ✅ Available | Dynamic `bink2w64.dll` | Loaded from local game install (`..\Tools\Bink2\bink2w64.dll`), never bundled |
| Texture viewer (sets / channels) | ✅ Available | `src/ui_graphics.rs` (basic) | Basic viewer |
| Deleted TOC entries (`timestamp == 0`) | 🚧 WIP | `lotus-lib` (`RESURRECT=1`) | Browsable `Deleted` folder tree with `DEL` badge |
| Public Export ↔ `Languages.bin` diff | 🚧 WIP | `scripts/check_public_export.py` | Standalone Python check against official DE Public Export |
| 3D Models, Wardrobe, Cloth, AnimFSM, Level, PostProcess, Probes | 🚧 WIP | — | Extended graphics / shader support |

## Features

### Available
- **No re-encoding & no recording:** original `.ogg` / `.opus` / `.wav` / `.bk2` streams are read directly from your local `Cache.Windows` install.
- **Dynamic Music (`Music`):**
  - Phase-locked multi-stem mixer (`cpal`) with per-stem mute/solo/volume and 3-stage peak meters.
  - Compact **Audio Metadata & Headroom** info box (live estimated sum peak, headroom to `0 dBFS`, source codec, `loop_frames`, bank gain range, `MixEffect`, pitch, `LOOP`/`ONE-SHOT`).
  - Displays the `H.Misc.toc` **last-modified date** next to track metadata (note: `.toc` does not store a separate creation date).
  - `Game States` directly from `Packages.bin`, grouped by target `MultiTrackMusic` set.
  - `FaderPresets` (with parent-chain inheritance for `MTM` entities and collapsible unused presets), inherited `TransitionArray` fades/cascades/stingers, `StartTimes` cue points, `RandomizedFaderPreset` pool cycling, `ChanceToPlay` / cooldown simulator, and `MixEffect` snapshot ducking.
  - **`SOLO` badge** highlights `SingleTrack` files not referenced by any `MTM` or `SEQ`.
  - **`Collapse`** button to collapse all library folders at once.
- **Session & Settings UX:**
  - Remembers the **last opened track, state, and preset** across restarts (`.lotus-music-cache/config.json`).
  - Global **`Audio autoplay`** toggle in Settings (off by default).
  - Auto-detects Warframe / Soulframe `Cache.Windows` install paths and supports cancelling active scans.
- **Bink 2 Videos (`Vid`):** direct `.bk2` playback with sorting, audio filter, and linked cinematic subtitles.
- **Dialogs (`Dlg`):** pure-Rust `Languages.bin` parser, live language switcher, grouping by `Sender` / quest context, and NPC portraits.
- **Mix (`Mix`):** auto-matches music tracks with dialog lines (`exact` / `episode` / `theme`), orders transmissions by `NextTransmission` chains, marks `OpenSound` / `CloseSound` SFX badges, and plays stingers + voice lines in sync over the music with ducking.

### 🚧 WIP
- 🚧 **Music Export (`MKA` / `FLAC` 24-bit + `.md` sidecar):** lossless offline renderer with native Matroska chapters, hard-cut or original crossfade transitions, single-state / combined all-states export, YouTube chapters block, and ready-to-run `ffmpeg` command.
- 🚧 **Raw Stem / Suite / `.bk2` Export.**
- 🚧 **Cache Baseline & Update Diff Changelog:** compares `H.Misc.toc` `.wav` snapshots and generates `kasumata.ee`-style Markdown diffs (`[+]`, `[-]`, `[*]`).
- 🚧 **Deleted TOC View:** browsable `Deleted` folder tree for `timestamp == 0` entries.
- 🚧 **Date Grouping in Library:** groups tracks by `H.Misc.toc` last-modified date (`YYYY-MM-DD`, newest first) while keeping the folder tree inside.
- 🚧 **3D Model Viewer, Wardrobe, Cloth Sim, AnimFSM, PostProcess, Environment Probes & Level Viewer.**

## Requirements

- **OS:** Windows (64-bit) — for now (no Linux build yet).
- **Local Warframe / Soulframe install:** `Cache.Windows` folder. Bink 2 video playback dynamically loads `..\Tools\Bink2\bink2w64.dll` from your own install (optional if you only use audio/dialogs).
- **FFmpeg in `PATH`:** required at runtime for in-memory Opus playback decoding (and Vorbis fallback). FFmpeg is **not** linked into or bundled with the binary.
- **Building from source:** Rust toolchain. `lotus-lib` is pulled automatically from GitHub by Cargo.

## Build & Run

```powershell
cargo run --release
```

To build only the executable:

```powershell
cargo build --release
```

The release binary will be written to `target\release\lotus-music-player.exe`.

## Privacy & Bundling

- No game assets, `Packages.bin`, audio stems, textures, or proprietary DLLs (`bink2w64.dll`, `oo2core_win64.dll`) are included.
- Everything is read locally from your own installation.

## Credits

See [CREDITS.md](CREDITS.md) for the full list of libraries, format references, and third-party notices.

## License

Licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

*Unofficial fan tool — not affiliated with, endorsed by, or sponsored by Digital Extremes. Warframe and Soulframe are trademarks of Digital Extremes Ltd.*
