# H/B/F.Misc (`.toc` / `.cache`)

Parsed via `lotus-lib` (`TocHeader`, `TocEntry`, 96 bytes per entry).

## Header (`TocHeader`, 8 bytes)
| Field | Type | Parsed | Used | Notes |
| --- | --- | :---: | :---: | --- |
| `magic` | `u32` | ✅ | ✅ | Archive magic (`0x1867C64E`) |
| `version` | `u32` | ✅ | ✅ | Archive format version (`20`) |

## Entry (`TocEntry`, 96 bytes)
| Field | Type | Parsed | Used | Notes |
| --- | --- | :---: | :---: | --- |
| `cache_offset` | `i64` | ✅ | ✅ | Byte offset in `.cache` (`-1` = directory) |
| `timestamp` | `i64` | ✅ | ✅ | Windows FILETIME (`-1` = dir, `0` = deleted/superseded). Displayed as `Modified` date in Player. No separate "first added" timestamp exists. |
| `comp_len` | `i32` | ✅ | ✅ | Compressed length in `.cache` |
| `len` | `i32` | ✅ | ✅ | Logical (decompressed) length |
| `reserved` | `i32` | ✅ | ❌ | Trailing slack/padding bytes in `.cache` for in-place updates |
| `parent_dir_index` | `i32` | ✅ | ✅ | Builds full virtual path tree |
| `name[64]` | `[u8; 64]` | ✅ | ✅ | Null-terminated UTF-8 filename |
