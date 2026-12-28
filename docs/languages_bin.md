# `Languages.bin` (`H.Misc_<code>`)

Pure-Rust parser in `src/languages.rs` using `lotus-lib`'s `PackagesZstdDecoder` (magicless Zstandard frames + shared 256 KB dictionary).

| Field | Parsed | Used | Notes |
| --- | :---: | :---: | --- |
| `format_version` (offset `20`) | ✅ | Display | Shown in language status summary |
| `num_languages` + language codes | ✅ | Skip | Advances parser offset past header |
| `dict_len` + Zstd dictionary bytes | ✅ | ✅ | Initializes `PackagesZstdDecoder` |
| `num_paths` + localization entries | ✅ | ✅ | Populates `entries: BTreeMap<String, String>` |
| `FLAG_COMPRESSED` (`0x0200`) | ✅ | ✅ | Controls Zstd decompression per entry |
| `subtitle_count` | ✅ | Display | Count of `/Subtitles/` entries |
| `failed_count` | ✅ | Display | Count of failed entry decodes |

## Usage in Player
- Live language switcher scans available `H.Misc_<code>.{toc,cache}` files.
- Resolves `Sender` names, dialog subtitles, cinematic subtitles, and friendly level names.
- Note: dialog `Portrait` paths come from `Packages.bin` `Transmission` entities and are decoded from `H/B/F.Texture`.
