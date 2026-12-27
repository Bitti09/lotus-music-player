//! Pure-Rust parser and loader for Warframe's `Languages.bin` (v20 / formatVersion 44)
//! extracted from `H.Misc_<code>.cache` (e.g. `H.Misc_en`, `H.Misc_de`).
//!
//! Format reference credited to:
//! `Renovice/WarframeMetaDataEditor` (`decoder/lang_parse.py`).

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{anyhow, ensure, Context, Result};
use lotus_lib::cache_pair::{CachePair, CachePairReader};
use lotus_lib::package::{PackageCollection, PackageType};
use lotus_lib::packages_bin::PackagesZstdDecoder;

const FLAG_COMPRESSED: u16 = 0x0200;

/// Parsed localization database from a single `H.Misc_<code>` `Languages.bin`.
#[derive(Clone, Debug, Default)]
pub struct LanguagesBin {
    pub lang_code: String,
    pub format_version: u32,
    pub entries: BTreeMap<String, String>,
    pub subtitle_count: usize,
    pub failed_count: usize,
}

impl LanguagesBin {
    /// Parses an uncompressed `Languages.bin` buffer using `lotus-lib`'s pure-Rust
    /// `PackagesZstdDecoder` (magicless Zstandard frames + shared 256 KB dictionary).
    pub fn parse(lang_code: String, data: &[u8]) -> Result<Self> {
        ensure!(data.len() >= 36, "Languages.bin too short ({} bytes)", data.len());

        let format_version = read_u32(data, 20)?;
        let num_languages = read_u32(data, 28)? as usize;
        let mut pos = 32usize;
        for _ in 0..num_languages {
            let code_len = read_u32(data, pos)? as usize;
            pos += 4;
            ensure!(pos + code_len <= data.len(), "Languages.bin truncated language code");
            pos += code_len;
        }

        let dict_len = read_u32(data, pos)? as usize;
        pos += 4;
        ensure!(pos + dict_len <= data.len(), "Languages.bin truncated zstd dict");
        let dict_bytes = &data[pos..pos + dict_len];
        pos += dict_len;

        let mut decoder = PackagesZstdDecoder::new(dict_bytes)
            .context("initializing Zstd decoder for Languages.bin")?;

        let num_paths = read_u32(data, pos)? as usize;
        pos += 4;

        let mut entries = BTreeMap::new();
        let mut subtitle_count = 0usize;
        let mut failed_count = 0usize;

        for _ in 0..num_paths {
            let plen = read_u32(data, pos)? as usize;
            pos += 4;
            ensure!(pos + plen <= data.len(), "Languages.bin truncated section prefix");
            let prefix = std::str::from_utf8(&data[pos..pos + plen])
                .context("invalid UTF-8 in Languages.bin section prefix")?;
            pos += plen;

            let chunk_len = read_u32(data, pos)? as usize;
            pos += 4;
            ensure!(pos + chunk_len <= data.len(), "Languages.bin truncated section chunk");
            let chunk = &data[pos..pos + chunk_len];
            pos += chunk_len;

            let num_labels = read_u32(data, pos)? as usize;
            pos += 4;

            for _ in 0..num_labels {
                let nlen = read_u32(data, pos)? as usize;
                pos += 4;
                ensure!(pos + nlen + 8 <= data.len(), "Languages.bin truncated label entry");
                let name = std::str::from_utf8(&data[pos..pos + nlen])
                    .context("invalid UTF-8 in Languages.bin label name")?;
                pos += nlen;

                let offset = read_u32(data, pos)? as usize;
                let size = read_u16(data, pos + 4)? as usize;
                let flags = read_u16(data, pos + 6)?;
                pos += 8;

                if offset.saturating_add(size) > chunk.len() {
                    failed_count += 1;
                    continue;
                }
                let slice = &chunk[offset..offset + size];
                let full_tag = format!("{prefix}{name}");

                let value = if flags & FLAG_COMPRESSED != 0 {
                    match read_leb128_le(slice) {
                        Some((uncomp_len, j)) => match decoder.decompress(&slice[j..], uncomp_len) {
                            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                            Err(_) => {
                                failed_count += 1;
                                continue;
                            }
                        },
                        None => {
                            failed_count += 1;
                            continue;
                        }
                    }
                } else {
                    let s = slice.strip_suffix(&[0]).unwrap_or(slice);
                    String::from_utf8_lossy(s).into_owned()
                };

                if full_tag.starts_with("/Lotus/Language/Subtitles/")
                    || full_tag.starts_with("/SF/Language/Subtitles/")
                {
                    subtitle_count += 1;
                }
                entries.insert(full_tag, value);
            }
        }

        Ok(Self {
            lang_code,
            format_version,
            entries,
            subtitle_count,
            failed_count,
        })
    }

    /// Looks up a localized string by its full `/Lotus/Language/...` key.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(String::as_str)
    }

    /// Tries to resolve a short `/Lotus/Levels/...` path into a readable localized label
    /// using `/Lotus/Language/Locations/...` or `/Lotus/Language/Missions/...` entries.
    pub fn friendly_level_name(&self, short_level_path: &str) -> String {
        for seg in short_level_path.split('/').rev() {
            let clean = seg.trim_end_matches("Level").trim_end_matches("Tileset");
            if clean.len() < 4 {
                continue;
            }
            for prefix in [
                "/Lotus/Language/Locations/",
                "/Lotus/Language/Missions/",
                "/Lotus/Language/Menu/",
                "/Lotus/Language/Regions/",
                "/SF/Language/Locations/",
                "/SF/Language/Missions/",
                "/SF/Language/Menu/",
                "/SF/Language/Regions/",
            ] {
                if let Some(val) = self.entries.get(&format!("{prefix}{clean}")) {
                    let t = val.trim();
                    if !t.is_empty() && t.len() <= 48 {
                        return format!("{t} ({short_level_path})");
                    }
                }
            }
        }
        short_level_path.to_string()
    }
}

/// Scans `cache_dir` for language packs (`H.Misc_<code>.toc` + `.cache`) that exist on disk.
/// Excludes `xx` (non-text shared locale cache).
pub fn scan_available_languages(cache_dir: &Path) -> Vec<String> {
    let mut codes = Vec::new();
    let Ok(rd) = std::fs::read_dir(cache_dir) else {
        return codes;
    };
    for entry in rd.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if let Some(rest) = name.strip_prefix("H.Misc_") {
            if let Some(code) = rest.strip_suffix(".toc") {
                if !code.is_empty()
                    && !code.eq_ignore_ascii_case("xx")
                    && cache_dir.join(format!("H.Misc_{code}.cache")).is_file()
                {
                    codes.push(code.to_ascii_lowercase());
                }
            }
        }
    }
    codes.sort();
    codes.dedup();
    codes
}

/// Extracts and parses `Languages.bin` from `H.Misc_<lang_code>.{toc,cache}`.
pub fn load_language_pack(cache_dir: &Path, lang_code: &str) -> Result<LanguagesBin> {
    let pkg_name = format!("Misc_{}", lang_code.to_ascii_lowercase());
    let mut col = PackageCollection::<CachePairReader>::new(cache_dir, true)
        .with_context(|| format!("opening Cache.Windows in {}", cache_dir.display()))?;
    let mut pkg = col
        .take(&pkg_name)
        .ok_or_else(|| anyhow!("{pkg_name} package not found in {}", cache_dir.display()))?;
    let h = pkg
        .borrow_mut(PackageType::H)
        .ok_or_else(|| anyhow!("H.{pkg_name} not found"))?;
    h.read_toc()
        .with_context(|| format!("reading H.{pkg_name}.toc"))?;
    let lang_node = h
        .files()
        .iter()
        .find(|f| f.raw_name().eq_ignore_ascii_case("Languages.bin") && !f.is_deleted())
        .cloned()
        .ok_or_else(|| anyhow!("Languages.bin not found in H.{pkg_name}.toc"))?;
    let bytes = h
        .decompress_data(lang_node)
        .with_context(|| format!("decompressing Languages.bin from H.{pkg_name}"))?;
    LanguagesBin::parse(lang_code.to_ascii_lowercase(), &bytes)
}

fn read_u32(buf: &[u8], off: usize) -> Result<u32> {
    let slice = buf
        .get(off..off + 4)
        .ok_or_else(|| anyhow!("unexpected EOF reading u32 at {off}"))?;
    Ok(u32::from_le_bytes(slice.try_into().unwrap()))
}

fn read_u16(buf: &[u8], off: usize) -> Result<u16> {
    let slice = buf
        .get(off..off + 2)
        .ok_or_else(|| anyhow!("unexpected EOF reading u16 at {off}"))?;
    Ok(u16::from_le_bytes(slice.try_into().unwrap()))
}

fn read_leb128_le(buf: &[u8]) -> Option<(usize, usize)> {
    let mut shift = 0u32;
    let mut val = 0usize;
    for (i, &b) in buf.iter().enumerate() {
        val |= ((b & 0x7F) as usize) << shift;
        if b & 0x80 == 0 {
            return Some((val, i + 1));
        }
        shift = shift.checked_add(7)?;
        if shift >= 32 {
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_real_en_and_de_languages() {
        let cache_dir = Path::new(r"d:\warframe\Warframe\Downloaded\Public\Cache.Windows");
        if !cache_dir.is_dir() {
            return;
        }
        let codes = scan_available_languages(cache_dir);
        println!("Available languages: {codes:?}");
        assert!(codes.contains(&"en".to_string()));
        for code in &codes {
            let lang = load_language_pack(cache_dir, code).expect("load_language_pack");
            println!(
                "{code}: v{}, {} entries, {} subtitles, {} failed, sample={:?}",
                lang.format_version,
                lang.entries.len(),
                lang.subtitle_count,
                lang.failed_count,
                lang.get("/Lotus/Language/Weapons/KuvaGrnBowName")
            );
            assert!(lang.entries.len() > 10_000);
            assert!(lang.subtitle_count > 1_000);
            assert_eq!(lang.failed_count, 0);
        }
    }
}
