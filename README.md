# Lotus Media Player

Local Rust desktop media player for Warframe dynamic music (`Packages.bin` `MusicSequencer` + `MultiTrackMusic` + `H/B/F.Misc` stems), single-track music files, Bink 2 (`.bk2`) videos, and dialogs (`Languages.bin` + NPC portraits), powered by [`lotus-lib`](https://github.com/Bitti09/lotus-lib), `lotus-utils-audio`, and `lotus-utils-texture`.

> **Status:** Early preview — still rough around the edges. Playback is the tested part; export features are currently **WIP and disabled in release builds**. Soulframe support is planned next.

## Highlights

- **No re-encoding & no recording:** original `.ogg` / `.opus` / `.wav` / `.bk2` streams are read directly from your local `Cache.Windows` install.
- **No autoplay by default:** audio and video start paused (videos preview frame 1 and update on seek).
- **Dynamic Music (`Music`):**
  - Phase-locked multi-stem mixer (`cpal`) with per-stem mute/solo/volume and 3-stage peak meters.
  - `Game States` directly from `Packages.bin`, grouped by target `MultiTrackMusic` set.
  - `FaderPresets` (with collapsible unused presets), inherited `TransitionArray` fades/cascades/stingers, `StartTimes` cue points, `RandomizedFaderPreset` pool cycling, `ChanceToPlay` / cooldown simulator, `MixEffect` snapshot ducking, and `SoundBank` gain / pitch / envelope / `play_mode`.
- **Bink 2 Videos (`Vid`):**
  - Direct `.bk2` playback via your own local `..\Tools\Bink2\bink2w64.dll` (loaded dynamically at runtime; never bundled).
  - Sortable by name/length/audio filter, with linked cinematic subtitles.
- **Dialogs (`Dlg`):**
  - Pure-Rust `Languages.bin` parser with a live language switcher based on the `H.Misc_<code>.{toc,cache}` files present in your install.
  - Groups ~27k lines by localized `Sender` character name and quest/context folder tree, with on-demand NPC `Portrait` loading from `H/B/F.Texture` (capped texture cache).
- **Mix (`Mix`):**
  - Auto-matches music tracks with dialog lines (`exact` / `episode` / `theme`), orders transmissions by `NextTransmission` chains, marks `OpenSound` / `CloseSound` SFX badges, and plays stingers + voice lines in sync over the music with ducking.
- **Cache UX:** auto-detects common Warframe `Cache.Windows` install paths (no hardcoded personal paths), supports cancelling an active scan, and automatically cleans up older local index cache versions.

## Requirements

- **OS:** Windows (64-bit) — for now (no Linux build yet).
- **Local Warframe install:** `Cache.Windows` folder. Bink 2 video playback dynamically loads `..\Tools\Bink2\bink2w64.dll` from your own install (optional if you only use audio/dialogs).
- **FFmpeg in `PATH`:** required at runtime for in-memory Opus playback decoding (and Vorbis fallback). FFmpeg is **not** linked into or bundled with the binary.
- **Building from source:** Rust toolchain (tested with `1.101.0`). `lotus-lib` is pulled automatically from GitHub by Cargo.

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
- Everything is read locally from your own Warframe installation.

## Credits

See [CREDITS.md](CREDITS.md) for the full list of libraries, format references, and third-party notices.

## License

Licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

*Unofficial fan tool — not affiliated with, endorsed by, or sponsored by Digital Extremes. Warframe and Soulframe are trademarks of Digital Extremes Ltd.*
