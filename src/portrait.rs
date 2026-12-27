//! Extracts NPC portrait icons (`.png` paths stored as DDS in `H/B/F.Texture`)
//! and decodes them to RGBA for display in `egui`.

use std::io::Cursor;
use std::path::Path;

use anyhow::{anyhow, Context, Result};
use eframe::egui::ColorImage;
use image_dds::ddsfile::Dds;
use lotus_lib::cache_pair::{CachePair, CachePairReader};
use lotus_lib::package::{Package, PackageCollection, PackageType};
use lotus_utils_texture::Texture;

/// Cached handle to the `H/B/F.Texture` package trio (opened lazily on demand).
pub struct PortraitCache {
    pub(crate) package: Package<CachePairReader>,
}

impl PortraitCache {
    pub fn open(cache_dir: &Path) -> Result<Self> {
        let mut col = PackageCollection::<CachePairReader>::new(cache_dir, true)
            .with_context(|| format!("opening Texture cache in {}", cache_dir.display()))?;
        let mut package = col
            .take("Texture")
            .ok_or_else(|| anyhow!("Texture package trio not found in {}", cache_dir.display()))?;
        for pt in [PackageType::H, PackageType::B, PackageType::F] {
            if let Some(p) = package.borrow_mut(pt) {
                let _ = p.read_toc();
            }
        }
        Ok(Self { package })
    }

    /// Extracts and decodes a portrait texture path (e.g. `/Lotus/Interface/Icons/Npcs/AladVPortrait_d.png`).
    pub fn load_color_image(&self, portrait_path: &str) -> Result<ColorImage> {
        let h = self
            .package
            .borrow(PackageType::H)
            .ok_or_else(|| anyhow!("H.Texture missing"))?;
        let node = h
            .get_file_node(portrait_path)
            .or_else(|| {
                let base = portrait_path.rsplit('/').next().unwrap_or(portrait_path);
                h.files()
                    .iter()
                    .find(|f| !f.is_deleted() && f.raw_name().eq_ignore_ascii_case(base))
                    .cloned()
            })
            .ok_or_else(|| anyhow!("Portrait not found in H.Texture: {portrait_path}"))?;

        let (dds_bytes, _name) = self
            .package
            .decompress_texture(&node)
            .with_context(|| format!("decompressing portrait {portrait_path}"))?;
        let dds = Dds::read(&mut Cursor::new(&dds_bytes))
            .map_err(|e| anyhow!("invalid DDS for {portrait_path}: {e}"))?;
        let rgba = image_dds::image_from_dds(&dds, 0)
            .map_err(|e| anyhow!("DDS decode failed for {portrait_path}: {e}"))?;
        let w = rgba.width() as usize;
        let h = rgba.height() as usize;
        Ok(ColorImage::from_rgba_unmultiplied([w, h], rgba.as_raw()))
    }
}
