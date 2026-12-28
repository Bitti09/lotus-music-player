# Bink 2 Video (`.bk2`)

Discovered in `H/B/F.VideoTexture` and played via the user's own local `..\Tools\Bink2\bink2w64.dll` (loaded dynamically at runtime in `src/video.rs`; never bundled).

## `BinkInfo` (Header, `KB2*`)
| Field | Offset | Type | Parsed | Used | Notes |
| --- | :---: | --- | :---: | :---: | --- |
| Signature (`b"KB2"`) | `0` | `[u8; 3]` | ✅ | ✅ | Validates Bink 2 header |
| `frames` | `8` | `u32` | ✅ | ✅ | Frame count & duration calculation |
| `width` | `20` | `u32` | ✅ | ✅ | Video texture dimensions |
| `height` | `24` | `u32` | ✅ | ✅ | Video texture dimensions |
| `fps_num` / `fps_den` | `28` / `32` | `u32` | ✅ | ✅ | Computed `fps` clamped to `1.0..=240.0` |
| `audio_tracks` | `40` | `u32` | ✅ | ✅ | Audio filter & metadata display |

## `VideoEntry` (Catalog)
| Field | Parsed | Used | Notes |
| --- | :---: | :---: | --- |
| `path`, `display_name` | ✅ | ✅ | Video list & sorting |
| `size_bytes` | ✅ | ✅ | Cache validity check before re-extracting |
| `source_cache` | ✅ | ✅ | `H` / `B` / `F` VideoTexture source |
| `duration_secs` | ✅ | ✅ | Sorting by duration |
| `audio_tracks` | ✅ | ✅ | Filter (`All` / `With Audio` / `Silent`) |
