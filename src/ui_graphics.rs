use std::path::PathBuf;

use eframe::egui::{self, Color32, RichText, Rounding, Stroke, Vec2};
use lotus_lib::package::PackageType;

use crate::app::{GraphicsTab, MusicPlayerApp, TexFilter};
use crate::portrait::PortraitCache;
use crate::theme::*;

impl MusicPlayerApp {
    pub(crate) fn ensure_gfx_textures_indexed(&mut self) {
        if !self.gfx_texture_paths.is_empty() || self.cache_dir_input.trim().is_empty() {
            return;
        }
        let dir = PathBuf::from(self.cache_dir_input.trim());
        match PortraitCache::open(&dir) {
            Ok(pc) => {
                let mut paths = pc.list_texture_paths();
                paths.sort_unstable();
                self.gfx_status = format!("{} textures indexed", paths.len());
                self.gfx_texture_paths = paths;
                self.gfx_cache = Some(pc);
            }
            Err(err) => {
                self.gfx_status = format!("Texture cache unavailable: {err}");
            }
        }
    }

    pub(crate) fn render_graphics_library(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            if ui
                .selectable_label(self.graphics_tab == GraphicsTab::Textures, "Tex")
                .on_hover_text("Browse H/B/F.Texture (icons, skyboxes, maps)")
                .clicked()
            {
                self.graphics_tab = GraphicsTab::Textures;
            }
            if ui
                .selectable_label(self.graphics_tab == GraphicsTab::Models, "Model")
                .on_hover_text("3D models (planned)")
                .clicked()
            {
                self.graphics_tab = GraphicsTab::Models;
            }
            if ui
                .selectable_label(self.graphics_tab == GraphicsTab::Animations, "Anim")
                .on_hover_text("Animations (planned)")
                .clicked()
            {
                self.graphics_tab = GraphicsTab::Animations;
            }
        });
        ui.add_space(6.0);

        match self.graphics_tab {
            GraphicsTab::Textures => {
                self.ensure_gfx_textures_indexed();
                ui.add(
                    egui::TextEdit::singleline(&mut self.gfx_search)
                        .hint_text("Search textures...")
                        .desired_width(ui.available_width()),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    for (f, label) in [
                        (TexFilter::All, "All"),
                        (TexFilter::Sky, "Sky"),
                        (TexFilter::Interface, "UI"),
                        (TexFilter::Characters, "Char"),
                    ] {
                        if ui.selectable_label(self.gfx_tex_filter == f, label).clicked() {
                            self.gfx_tex_filter = f;
                        }
                    }
                });
                ui.add_space(4.0);

                let needle = self.gfx_search.to_ascii_lowercase();
                let filter = self.gfx_tex_filter;
                let matches: Vec<usize> = self
                    .gfx_texture_paths
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| {
                        let low = p.to_ascii_lowercase();
                        let cat_ok = match filter {
                            TexFilter::All => true,
                            TexFilter::Sky => low.contains("sky"),
                            TexFilter::Interface => low.contains("/interface/"),
                            TexFilter::Characters => low.contains("/characters/"),
                        };
                        cat_ok && (needle.is_empty() || low.contains(&needle))
                    })
                    .map(|(i, _)| i)
                    .take(400)
                    .collect();

                ui.label(
                    RichText::new(format!(
                        "{} shown · {}",
                        matches.len(),
                        self.gfx_status
                    ))
                    .size(11.0)
                    .color(TEXT_MUTED),
                );
                ui.add_space(4.0);

                let mut clicked_path: Option<String> = None;
                egui::ScrollArea::vertical()
                    .id_salt("gfx_tex_scroll")
                    .show(ui, |ui| {
                        for idx in matches {
                            let path = &self.gfx_texture_paths[idx];
                            let short = path.rsplit('/').next().unwrap_or(path);
                            let selected = self.gfx_selected_texture.as_deref() == Some(path.as_str());
                            let resp = ui
                                .selectable_label(selected, RichText::new(short).size(12.0))
                                .on_hover_text(path);
                            if resp.clicked() {
                                clicked_path = Some(path.clone());
                            }
                        }
                    });

                if let Some(path) = clicked_path {
                    self.gfx_selected_texture = Some(path.clone());
                    if let Some(ref pc) = self.gfx_cache {
                        match pc.load_color_image(&path) {
                            Ok(img) => {
                                let size = img.size;
                                let tex = ui.ctx().load_texture(
                                    format!("gfx_tex::{path}"),
                                    img,
                                    egui::TextureOptions::LINEAR,
                                );
                                self.gfx_active_texture = Some((path.clone(), size, tex));
                                self.gfx_status = format!("{} × {} px", size[0], size[1]);
                            }
                            Err(err) => {
                                self.gfx_active_texture = None;
                                self.gfx_status = format!("Decode failed: {err}");
                            }
                        }
                    }
                }
            }
            GraphicsTab::Models => {
                ui.label(
                    RichText::new("Model browser (type 102 / 281) — planned.\nWill render static & skinned meshes via wgpu.")
                        .size(12.0)
                        .color(TEXT_MUTED),
                );
            }
            GraphicsTab::Animations => {
                ui.label(
                    RichText::new("Animation browser (type 132 / .animfsm) — planned.")
                        .size(12.0)
                        .color(TEXT_MUTED),
                );
            }
        }
    }

    pub(crate) fn render_graphics_center(&mut self, ui: &mut egui::Ui) {
        match self.graphics_tab {
            GraphicsTab::Textures => {
                if let Some((ref path, size, ref tex)) = self.gfx_active_texture {
                    let title = path.rsplit('/').next().unwrap_or(path.as_str());
                    ui.label(RichText::new(title).size(18.0).strong().color(TEXT_PRIMARY));
                    ui.label(
                        RichText::new(format!("{path}  ·  {} × {} px", size[0], size[1]))
                            .size(11.5)
                            .color(TEXT_MUTED),
                    );
                    ui.add_space(10.0);
                    egui::Frame::none()
                        .fill(Color32::from_rgb(14, 17, 24))
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(egui::Margin::same(12.0))
                        .show(ui, |ui| {
                            let avail = ui.available_size();
                            let w = size[0].max(1) as f32;
                            let h = size[1].max(1) as f32;
                            let scale = (avail.x / w).min((avail.y - 20.0) / h).min(4.0).max(0.05);
                            ui.image(egui::load::SizedTexture::new(tex.id(), Vec2::new(w * scale, h * scale)));
                        });
                } else {
                    ui.centered_and_justified(|ui| {
                        ui.label(
                            RichText::new("Select a texture from the list on the left to preview it.")
                                .size(13.0)
                                .color(TEXT_MUTED),
                        );
                    });
                }
            }
            GraphicsTab::Models => {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        RichText::new("3D Model Viewer (wgpu orbit camera, static & skinned meshes) — coming next.")
                            .size(13.0)
                            .color(TEXT_MUTED),
                    );
                });
            }
            GraphicsTab::Animations => {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        RichText::new("Animation Viewer (skeletal clips & locomotion state machines) — coming next.")
                            .size(13.0)
                            .color(TEXT_MUTED),
                    );
                });
            }
        }
    }
}

impl PortraitCache {
    /// Lists non-deleted file paths in `H.Texture`.
    pub fn list_texture_paths(&self) -> Vec<String> {
        let Some(h) = self.package.borrow(PackageType::H) else {
            return Vec::new();
        };
        h.files()
            .iter()
            .filter(|f| !f.is_deleted())
            .map(|f| f.path().to_string_lossy().into_owned())
            .collect()
    }
}
