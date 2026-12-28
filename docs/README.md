# Format Documentation

Overview of every file format parsed by Lotus Media Player, listing which fields are parsed and how they are actually used.

| File / Format | Source | Doc |
| --- | --- | --- |
| `H/B/F.Misc.{toc,cache}` | `lotus-lib` | [toc_cache.md](toc_cache.md) |
| `Packages.bin` (Music) | `lotus-lib` + `src/ee_parse.rs` | [packages_bin_music.md](packages_bin_music.md) |
| `SoundBank` | `lotus-utils-audio` | [soundbank.md](soundbank.md) |
| `Languages.bin` | `src/languages.rs` | [languages_bin.md](languages_bin.md) |
| Audio stems (`.ogg`/`.opus`/`.wav`) | `src/loader.rs` | [audio_stems.md](audio_stems.md) |
| Bink 2 video (`.bk2`) | `src/video.rs` | [bink2_video.md](bink2_video.md) |
