# Credits

Lotus Media Player builds on the research, libraries, and open-source tools of the Warframe/Evolution Engine community.

## Core Library

- **[lotus-lib](https://github.com/sehnryr/lotus-lib)** by **Youn Mélois** (`sehnryr`) — `MIT License`  
  Base library for reading Warframe/Soulframe `Cache.Windows` archives (`H`/`B`/`F` TOC/cache).  
  Fork used here: [`Bitti09/lotus-lib`](https://github.com/Bitti09/lotus-lib) (adds pure-Rust `oozextract` Oodle decompression, `Packages.bin` parser with `ruzstd`, Vorbis `0x08` packet-table decoding, safe extraction helpers, texture format `31`/`33` support, and Soulframe compatibility).

## Format References & Community Research

- **[Puxtril/LotusLib](https://github.com/Puxtril/LotusLib)** — Evolution Engine archive and format reference.
- **[Puxtril/Warframe-Exporter](https://github.com/Puxtril/Warframe-Exporter)** — Audio and metadata format reference, including the Vorbis (`0x08`) packet-table extraction logic (commit `633db98`).
- **[patodois/wf-unpack](https://github.com/patodois/wf-unpack)** — Safe extraction helper references in `lotus-lib`.
- **[xRopers/wfscan](https://github.com/xRopers/wfscan)** — Texture format `31`/`33` and format survey references in `lotus-lib`.
- **[Renovice/WarframeMetaDataEditor](https://github.com/Renovice/WarframeMetaDataEditor)** — `Languages.bin` v20/44 format reference.
- **[jianse/wfh](https://github.com/jianse/wfh)** — Cross-verification for `Languages.bin` parsing.

## Third-Party Data (via `lotus-lib`)

- **[libvorbis](https://github.com/xiph/vorbis)** (Xiph.org Foundation, Copyright (c) 2002-2020) — BSD-3-Clause License  
  Upstream Vorbis codebook headers (`vorbis_headers.bin`), used via `lotus-lib` (`lotus-utils-audio`) to reconstruct valid Ogg Vorbis streams.

## Key Rust Dependencies

- [`oozextract`](https://crates.io/crates/oozextract) — Pure-Rust Oodle (Kraken/Mermaid/Selkie/Leviathan) decompression.
- [`ruzstd`](https://crates.io/crates/ruzstd) — Pure-Rust Zstd decompression for `Packages.bin`.
- [`eframe`](https://crates.io/crates/eframe) / [`egui`](https://crates.io/crates/egui) — Desktop GUI framework (`wgpu` backend).
- [`cpal`](https://crates.io/crates/cpal) — Cross-platform real-time audio output.
- [`lewton`](https://crates.io/crates/lewton) — Pure-Rust Ogg Vorbis decoder.
- [`image_dds`](https://crates.io/crates/image_dds) — DDS/BC1–BC7 texture decoding for NPC portraits.
- [`libloading`](https://crates.io/crates/libloading) — Runtime dynamic loading of the user's local `bink2w64.dll`.
- [`parking_lot`](https://crates.io/crates/parking_lot), [`serde`](https://crates.io/crates/serde) / [`serde_json`](https://crates.io/crates/serde_json), [`anyhow`](https://crates.io/crates/anyhow).

## External Runtime Tools (Not Bundled / Not Linked)

- **[FFmpeg](https://ffmpeg.org/)** — Invoked externally via `PATH` at runtime for in-memory Opus decoding (and Vorbis fallback). Not linked into the binary.
- **Bink 2 (`bink2w64.dll`)** — Copyright Epic Games / RAD Game Tools. Loaded dynamically from the user's own local game installation; never distributed with this project.

## Game & Intellectual Property

- **Warframe** and **Soulframe** are developed and published by **Digital Extremes Ltd.**  
  This project is an unofficial fan-made local media player and is not affiliated with or endorsed by Digital Extremes. No game assets are included.
