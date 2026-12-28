use std::path::PathBuf;

use eframe::egui::{self, RichText, Rounding, Stroke, Vec2};

use crate::app::MusicPlayerApp;
use crate::game::{detect_installed_games, GameKind};
use crate::stem_cache::StemCacheConfig;
use crate::theme::*;

impl MusicPlayerApp {
    pub(crate) fn render_settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }

        let mut open = self.show_settings;
        let mut do_close = false;
        let mut do_load: Option<GameKind> = None;
        let mut do_save = false;
        let mut switch_lang: Option<String> = None;

        egui::Window::new("Settings")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(540.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                // Game tabs: Warframe | Soulframe
                ui.horizontal(|ui| {
                    for gk in [GameKind::Warframe, GameKind::Soulframe] {
                        let active = self.settings_tab == gk;
                        let ok = self.config.has_valid_dir(gk);
                        let label = if ok {
                            format!("{} ●", gk.label())
                        } else {
                            gk.label().to_string()
                        };
                        if ui
                            .selectable_label(active, RichText::new(label).strong())
                            .clicked()
                        {
                            self.settings_tab = gk;
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(".lotus-music-cache/config.json")
                                .size(10.5)
                                .color(TEXT_MUTED),
                        );
                    });
                });
                ui.separator();
                ui.add_space(4.0);

                // Per-game Cache.Windows configuration
                let tab = self.settings_tab;
                egui::Frame::none()
                    .fill(BG_CARD)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .rounding(Rounding::same(6.0))
                    .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("{} Cache.Windows", tab.label()))
                                .size(12.0)
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                        ui.add_space(4.0);
                        let is_busy = self.is_busy();
                        let dir_ref = match tab {
                            GameKind::Warframe => &mut self.config.warframe_cache_dir,
                            GameKind::Soulframe => &mut self.config.soulframe_cache_dir,
                        };
                        let changed = ui
                            .add_enabled(
                                !is_busy,
                                egui::TextEdit::singleline(dir_ref)
                                    .hint_text("Path to Cache.Windows...")
                                    .desired_width(ui.available_width()),
                            )
                            .changed();
                        if changed && self.config.active_game == tab {
                            let updated = dir_ref.clone();
                            self.cache_dir_input = updated.clone();
                            self.refresh_languages_for_dir(&updated);
                        }
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(
                                    !self.is_busy(),
                                    egui::Button::new(RichText::new("Load Cache").strong().color(ACCENT)),
                                )
                                .clicked()
                            {
                                do_load = Some(tab);
                            }
                            if ui
                                .add_enabled(!self.is_busy(), egui::Button::new("Auto-detect"))
                                .clicked()
                            {
                                if let Some((_, p)) =
                                    detect_installed_games().into_iter().find(|(g, _)| *g == tab)
                                {
                                    self.config.set_cache_dir_for(tab, p.clone());
                                    if self.config.active_game == tab {
                                        self.cache_dir_input = p;
                                        self.refresh_languages_for_dir(&self.cache_dir_input.clone());
                                    }
                                    self.status = format!("Detected {} cache directory", tab.label());
                                } else {
                                    self.status = format!("No standard {} install found", tab.label());
                                }
                            }
                            let dir_ok = self.config.has_valid_dir(tab);
                            ui.label(
                                RichText::new(if dir_ok { "Folder found" } else { "Not found" })
                                    .size(11.0)
                                    .color(if dir_ok { GREEN } else { TEXT_MUTED }),
                            );
                        });
                    });

                ui.add_space(8.0);

                // Shared Language + Stem Cache settings
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Language").size(12.0).color(TEXT_MUTED));
                    let current_label = if self.available_languages.is_empty() {
                        "No language files found".to_string()
                    } else if self.selected_language.is_empty() {
                        "None".to_string()
                    } else {
                        format!(
                            "{} (H.Misc_{})",
                            self.selected_language.to_uppercase(),
                            self.selected_language
                        )
                    };
                    ui.add_enabled_ui(!self.is_busy() && !self.available_languages.is_empty(), |ui| {
                        egui::ComboBox::from_id_salt("settings_language_dlg")
                            .selected_text(current_label)
                            .width(160.0)
                            .show_ui(ui, |ui| {
                                for code in &self.available_languages {
                                    let label = format!("{} (H.Misc_{code})", code.to_uppercase());
                                    if ui
                                        .selectable_label(&self.selected_language == code, label)
                                        .clicked()
                                        && &self.selected_language != code
                                    {
                                        switch_lang = Some(code.clone());
                                    }
                                }
                            });
                    });
                    if !self.language_status.is_empty() {
                        ui.label(
                            RichText::new(&self.language_status)
                                .size(11.0)
                                .color(TEXT_MUTED),
                        );
                    }
                });

                ui.add_space(6.0);
                let mut cache_changed = false;
                ui.horizontal(|ui| {
                    cache_changed |= ui
                        .checkbox(&mut self.stem_cache_disk_enabled, "Raw disk cache")
                        .changed();
                    ui.add(
                        egui::TextEdit::singleline(&mut self.stem_cache_dir_input)
                            .desired_width(210.0),
                    );
                    if ui.button("Clear Cache").clicked() {
                        self.stem_cache.clear_all();
                        self.status = "Stem cache cleared".to_string();
                    }
                });
                ui.horizontal(|ui| {
                    cache_changed |= ui
                        .add(
                            egui::Slider::new(&mut self.stem_cache_max_ram, 0..=16)
                                .text("RAM tracks"),
                        )
                        .changed();
                    let (ram_c, ram_m, disk_files, disk_bytes) = self.stem_cache.stats();
                    ui.label(
                        RichText::new(format!(
                            "RAM {ram_c}/{ram_m} · Disk {disk_files} files ({:.1} MB)",
                            disk_bytes as f64 / (1024.0 * 1024.0)
                        ))
                        .size(11.0)
                        .color(TEXT_MUTED),
                    );
                });
                if cache_changed {
                    self.stem_cache.set_config(StemCacheConfig {
                        disk_enabled: self.stem_cache_disk_enabled,
                        disk_dir: PathBuf::from(self.stem_cache_dir_input.trim()),
                        max_ram_tracks: self.stem_cache_max_ram,
                    });
                }

                ui.add_space(6.0);
                if ui
                    .checkbox(
                        &mut self.config.audio_autoplay,
                        "Audio autoplay (start playback automatically when a track loads)",
                    )
                    .on_hover_text("Global setting: automatically starts playing music tracks after loading, including restored last track")
                    .changed()
                {
                    let _ = self.config.save();
                }

                #[cfg(has_export)]
                {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Export dir").size(12.0).color(TEXT_MUTED));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.export_dir_input)
                                .desired_width(220.0),
                        );
                    });
                }

                ui.add_space(10.0);
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Save Config").strong())
                                .min_size(Vec2::new(100.0, 24.0)),
                        )
                        .clicked()
                    {
                        do_save = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Close").clicked() {
                            do_close = true;
                        }
                    });
                });
            });

        self.show_settings = open && !do_close;

        if let Some(code) = switch_lang {
            self.config.preferred_language = code.clone();
            self.reload_language(code);
            let _ = self.config.save();
        }
        if let Some(game) = do_load {
            let dir = self.config.cache_dir_for(game).trim().to_string();
            self.config.active_game = game;
            self.cache_dir_input = dir.clone();
            self.refresh_languages_for_dir(&dir);
            self.save_config();
            // Reset graphics texture index when switching game cache.
            self.gfx_texture_paths.clear();
            self.gfx_selected_texture = None;
            self.gfx_active_texture = None;
            self.gfx_cache = None;
            self.load_catalog();
        } else if do_save {
            self.save_config();
        }
    }

    pub(crate) fn refresh_languages_for_dir(&mut self, dir: &str) {
        let p = PathBuf::from(dir.trim());
        self.available_languages = crate::languages::scan_available_languages(&p);
        if !self.available_languages.iter().any(|l| l == &self.selected_language) {
            self.selected_language = if self
                .available_languages
                .iter()
                .any(|l| l == &self.config.preferred_language)
            {
                self.config.preferred_language.clone()
            } else if self.available_languages.iter().any(|l| l == "en") {
                "en".to_string()
            } else {
                self.available_languages.first().cloned().unwrap_or_default()
            };
        }
    }

    pub(crate) fn save_config(&mut self) {
        self.config.disk_cache_enabled = self.stem_cache_disk_enabled;
        self.config.disk_cache_dir = self.stem_cache_dir_input.clone();
        self.config.max_ram_tracks = self.stem_cache_max_ram;
        if !self.selected_language.is_empty() {
            self.config.preferred_language = self.selected_language.clone();
        }
        match self.config.save() {
            Ok(()) => self.status = "Saved config to .lotus-music-cache/config.json".to_string(),
            Err(e) => self.status = format!("Failed to save config: {e}"),
        }
    }
}
