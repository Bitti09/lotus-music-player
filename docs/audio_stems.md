# Audio Stems (`.wav` / `.ogg` / `.opus` / `.xwma`)

Extracted via `lotus-lib` (`Package::decompress_audio`) in `src/loader.rs` without re-encoding original stream bytes.

| Field / Metadata | Parsed | Used | Notes |
| --- | :---: | :---: | --- |
| `raw_bytes`, `raw_filename` | ✅ | ✅ | Original untouched stream bytes (cached in `.lotus-music-cache/stems` if disk cache enabled) |
| `sample_rate` | ✅ | ✅ | Resampled live to `cpal` output device rate in `src/audio.rs` |
| `channels` | ✅ | ✅ | Interleaved channel count |
| `samples` (`Vec<f32>`) | ✅ | ✅ | In-memory PCM for phase-locked realtime playback only |
| `base_volume` | ✅ | ✅ | From `MultiTrackMusic.Tracks[].volume` (default `1.0`) |
| `bank_gain_db` / `bank_meta` | ✅ | ✅ | See [soundbank.md](soundbank.md) |
| `modified_unix_secs` | ✅ | Display | From `H.Misc.toc` `timestamp` (Windows FILETIME) |

## Decode Backends
| Format | Backend | Notes |
| --- | --- | --- |
| Ogg Vorbis (`.ogg`) | `lewton` (in-memory) | Pure Rust; runtime `ffmpeg` fallback if needed |
| Ogg Opus (`.opus`) | Runtime `ffmpeg` | Decoded to in-memory PCM; `ffmpeg` is not bundled |
| WAV / PCM (`.wav`) | Direct PCM parser | Read directly from decompressed bytes |
| xWMA (`.xwma`) | Detected label only | Labelled via `format_label()` |
