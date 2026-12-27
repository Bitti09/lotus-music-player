use std::path::PathBuf;

use eframe::egui::{self, Color32, RichText, Rounding, Sense, Stroke, Vec2};

use crate::app::{LibraryTab, MusicPlayerApp};
use crate::stem_cache::StemCacheConfig;
use crate::theme::*;

impl MusicPlayerApp {
    pub(crate) fn render_top_bar(&mut self, ctx: &egui::Context) {
        // ── Top Header Bar (hidden in video fullscreen) ─────────────────────────
        if !(self.library_tab == LibraryTab::Videos && self.video_fullscreen) {
        egui::TopBottomPanel::top("top_bar")
            .frame(
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(14.0, 10.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("LOTUS").size(15.0).strong().color(ACCENT));
                    ui.label(RichText::new("Media Player").size(15.0).color(TEXT_PRIMARY));
                    ui.add_space(10.0);
                    if self.is_busy() {
                        ui.spinner();
                    }
                    ui.label(RichText::new(&self.status).size(12.0).color(TEXT_MUTED));

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let settings_label = if self.show_settings {
                            "Hide Settings"
                        } else {
                            "Settings"
                        };
                        if ui
                            .selectable_label(self.show_settings, settings_label)
                            .clicked()
                        {
                            self.show_settings = !self.show_settings;
                        }
                        #[cfg(has_export)]
                        if let Some(track) = self.active_track.clone() {
                            if ui
                                .add(egui::Button::new(RichText::new("Export Suite").color(ACCENT).strong()))
                                .on_hover_text("Open Suite Exporter: pick one P# per Game State, mix with ingame fades and chapters")
                                .clicked()
                            {
                                if self.suite_steps.is_empty()
                                    || !self.suite_filename.starts_with(&track.title)
                                {
                                    self.init_suite_steps_for_track(&track, true);
                                }
                                self.show_suite_export = !self.show_suite_export;
                            }
                            if ui
                                .add(egui::Button::new("Export Raw Stems"))
                                .on_hover_text("Saves untouched original .opus/.ogg/.wav bytes keeping folder structure (no re-encode)")
                                .clicked()
                            {
                                if let Some(ref catalog) = self.catalog {
                                    let out_dir = PathBuf::from(&self.export_dir_input);
                                    match catalog.export_raw_stems(&track, &out_dir) {
                                        Ok(n) => {
                                            self.status = format!(
                                                "Exported {n} original raw stems to {}",
                                                out_dir.display()
                                            );
                                        }
                                        Err(err) => {
                                            self.status = format!("Export failed: {err:#}");
                                        }
                                    }
                                }
                            }
                        }
                    });
                });

                if self.show_settings {
                    ui.add_space(8.0);
                    egui::Frame::none()
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(egui::Margin::symmetric(12.0, 10.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Cache.Windows").size(12.0).color(TEXT_MUTED));
                                let path_changed = ui
                                    .add_enabled(
                                        !self.is_busy(),
                                        egui::TextEdit::singleline(&mut self.cache_dir_input)
                                            .desired_width(390.0),
                                    )
                                    .changed();
                                if path_changed {
                                    let p = PathBuf::from(self.cache_dir_input.trim());
                                    self.available_languages = crate::languages::scan_available_languages(&p);
                                    if !self.available_languages.iter().any(|l| l == &self.selected_language) {
                                        self.selected_language = if self.available_languages.iter().any(|l| l == "en") {
                                            "en".to_string()
                                        } else {
                                            self.available_languages.first().cloned().unwrap_or_default()
                                        };
                                    }
                                }
                                if ui
                                    .add_enabled(!self.is_busy(), egui::Button::new(RichText::new("Load Cache").strong()))
                                    .clicked()
                                {
                                    self.load_catalog();
                                }
                                if self.detected_games.len() > 1 {
                                    ui.add_space(6.0);
                                    for (gk, gp) in self.detected_games.clone() {
                                        let active = self.cache_dir_input.eq_ignore_ascii_case(&gp);
                                        if ui
                                            .add_enabled(
                                                !self.is_busy(),
                                                egui::SelectableLabel::new(active, gk.label()),
                                            )
                                            .clicked()
                                        {
                                            self.cache_dir_input = gp.clone();
                                            self.available_languages =
                                                crate::languages::scan_available_languages(&PathBuf::from(&gp));
                                            self.selected_language = if self.available_languages.iter().any(|l| l == "en") {
                                                "en".to_string()
                                            } else {
                                                self.available_languages.first().cloned().unwrap_or_default()
                                            };
                                            self.load_catalog();
                                        }
                                    }
                                }
                                #[cfg(has_export)]
                                {
                                    ui.add_space(12.0);
                                    ui.label(RichText::new("Export dir").size(12.0).color(TEXT_MUTED));
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.export_dir_input)
                                            .desired_width(140.0),
                                    );
                                }
                            });
                            ui.add_space(4.0);
                            let mut changed = false;
                            ui.horizontal(|ui| {
                                changed |= ui
                                    .checkbox(&mut self.stem_cache_disk_enabled, "Raw disk cache")
                                    .changed();
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.stem_cache_dir_input)
                                        .desired_width(210.0),
                                );
                                changed |= ui
                                    .add(
                                        egui::Slider::new(&mut self.stem_cache_max_ram, 0..=16)
                                            .text("RAM tracks"),
                                    )
                                    .changed();
                                if ui.button("Clear Cache").clicked() {
                                    self.stem_cache.clear_all();
                                    self.status = "Stem cache cleared".to_string();
                                }
                                let (ram_c, ram_m, disk_files, disk_bytes) = self.stem_cache.stats();
                                ui.label(
                                    RichText::new(format!(
                                        "RAM {ram_c}/{ram_m} · Disk {disk_files} files ({:.1} MB)",
                                        disk_bytes as f64 / (1024.0 * 1024.0)
                                    ))
                                    .size(11.5)
                                    .color(TEXT_MUTED),
                                );
                            });
                            if changed {
                                self.stem_cache.set_config(StemCacheConfig {
                                    disk_enabled: self.stem_cache_disk_enabled,
                                    disk_dir: PathBuf::from(self.stem_cache_dir_input.trim()),
                                    max_ram_tracks: self.stem_cache_max_ram,
                                });
                            }
                            ui.add_space(4.0);
                            let mut switch_lang: Option<String> = None;
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Language").size(12.0).color(TEXT_MUTED));
                                let current_label = if self.available_languages.is_empty() {
                                    "No language files found".to_string()
                                } else if self.selected_language.is_empty() {
                                    "None".to_string()
                                } else {
                                    format!("{} (H.Misc_{})", self.selected_language.to_uppercase(), self.selected_language)
                                };
                                ui.add_enabled_ui(!self.is_busy() && !self.available_languages.is_empty(), |ui| {
                                    egui::ComboBox::from_id_salt("settings_language")
                                        .selected_text(current_label)
                                        .width(150.0)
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
                                            .size(11.5)
                                            .color(TEXT_MUTED),
                                    );
                                }
                            });
                            if let Some(code) = switch_lang {
                                self.reload_language(code);
                            }
                        });
                }
            });
        }
    }

    pub(crate) fn render_transport_bar(&mut self, ctx: &egui::Context) {
        // ── Bottom Spotify/DAW Transport Bar (Music & Dialog tabs) ──────────────
        if self.library_tab != LibraryTab::Videos {
        egui::TopBottomPanel::bottom("transport")
            .frame(
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(16.0, 12.0)),
            )
            .show(ctx, |ui| {
                let Some(ref audio) = self.audio else {
                    ui.label("Audio output unavailable.");
                    return;
                };
                let (playing, pos, dur, trans_label, _) = audio.snapshot();
                let has_track = self.active_track.is_some();
                let mut step_delta = 0isize;
                let mut seek_preview = self.seek_preview_secs;

                ui.columns(3, |cols| {
                    // Left: Now Playing
                    cols[0].vertical(|ui| {
                        let title = self
                            .active_track
                            .as_ref()
                            .map(|t| t.title.as_str())
                            .unwrap_or("Nothing playing");
                        ui.label(RichText::new(title).size(14.0).strong().color(TEXT_PRIMARY));
                        ui.label(RichText::new(&trans_label).size(11.5).color(ACCENT));
                    });

                    // Center: Vector transport buttons + seek bar
                    cols[1].vertical_centered(|ui| {
                        ui.horizontal(|ui| {
                            let total_w = 28.0 + 42.0 + 28.0 + 28.0 + 36.0;
                            let pad = ((ui.available_width() - total_w) * 0.5).max(0.0);
                            ui.add_space(pad);

                            if icon_button(
                                ui,
                                Vec2::splat(28.0),
                                false,
                                !self.is_busy() && self.catalog.is_some(),
                                "Previous track (P)",
                                draw_prev,
                            )
                            .clicked()
                            {
                                step_delta = -1;
                            }
                            if icon_button(
                                ui,
                                Vec2::splat(36.0),
                                true,
                                has_track,
                                if playing { "Pause (Space)" } else { "Play (Space)" },
                                if playing { draw_pause } else { draw_play },
                            )
                            .clicked()
                                && has_track
                            {
                                audio.state.lock().playing = !playing;
                            }
                            if icon_button(
                                ui,
                                Vec2::splat(28.0),
                                false,
                                has_track,
                                "Stop",
                                draw_stop,
                            )
                            .clicked()
                                && has_track
                            {
                                let mut s = audio.state.lock();
                                s.playing = false;
                                s.frame_pos_f64 = 0.0;
                            }
                            if icon_button(
                                ui,
                                Vec2::splat(28.0),
                                false,
                                !self.is_busy() && self.catalog.is_some(),
                                "Next track (N)",
                                draw_next,
                            )
                            .clicked()
                            {
                                step_delta = 1;
                            }
                            let mut looping = audio.state.lock().looping;
                            if ui.toggle_value(&mut looping, RichText::new("Loop").size(11.0)).changed() {
                                audio.state.lock().looping = looping;
                            }
                        });

                        ui.horizontal(|ui| {
                            let display_pos = seek_preview.unwrap_or(pos);
                            ui.label(RichText::new(fmt_time(display_pos)).monospace().size(11.5).color(TEXT_MUTED));
                            let mut seek = display_pos;
                            let max_dur = dur.max(0.1);
                            let avail = (ui.available_width() - 52.0).max(80.0);
                            ui.spacing_mut().slider_width = avail;
                            let resp = ui.add_enabled(
                                has_track,
                                egui::Slider::new(&mut seek, 0.0..=max_dur).show_value(false),
                            );
                            if resp.dragged() {
                                // Show target timestamp while dragging without glitching audio.
                                seek_preview = Some(seek);
                            } else if resp.drag_stopped() {
                                audio.seek_to(seek as f64);
                                seek_preview = None;
                            } else if resp.changed() {
                                // Single click directly on the bar.
                                audio.seek_to(seek as f64);
                                seek_preview = None;
                            } else if seek_preview.is_some() {
                                seek_preview = None;
                            }
                            ui.label(RichText::new(fmt_time(dur)).monospace().size(11.5).color(TEXT_MUTED));
                        });
                    });

                    // Right: Master volume
                    cols[2].with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut master = audio.state.lock().master_volume;
                        ui.label(
                            RichText::new(format!("{:.0}%", master * 100.0))
                                .monospace()
                                .size(11.5)
                                .color(TEXT_MUTED),
                        );
                        ui.spacing_mut().slider_width = 120.0;
                        if ui
                            .add(egui::Slider::new(&mut master, 0.0..=1.5).show_value(false))
                            .changed()
                        {
                            audio.state.lock().master_volume = master;
                        }
                        ui.label(RichText::new("Master").size(12.0).color(TEXT_MUTED));
                    });
                });

                self.seek_preview_secs = seek_preview;
                if step_delta != 0 {
                    self.step_track(step_delta);
                }
            });
        }
    }

    pub(crate) fn render_center_panel(&mut self, ctx: &egui::Context) {
        // ── Center Full-Width Stem Mixer / Video Player ─────────────────────────
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG_APP)
                    .inner_margin(egui::Margin::symmetric(18.0, 16.0)),
            )
            .show(ctx, |ui| {
                let mut cancel_loading = false;
                if let Some(ref loading) = self.loading {
                    egui::Frame::none()
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0_f32, ACCENT))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(egui::Margin::symmetric(16.0, 14.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(RichText::new(loading.kind).size(14.0).strong());
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui
                                        .button(RichText::new("Cancel").size(11.5).color(RED))
                                        .on_hover_text("Abort the current operation and unlock the UI")
                                        .clicked()
                                    {
                                        cancel_loading = true;
                                    }
                                });
                            });
                            ui.add_space(6.0);
                            ui.add(
                                egui::ProgressBar::new(loading.progress)
                                    .show_percentage()
                                    .text(&loading.message),
                            );
                        });
                    ui.add_space(12.0);
                }
                if cancel_loading {
                    self.worker_rx = None;
                    self.loading = None;
                    self.status = "Cancelled".to_string();
                }

                if self.library_tab == LibraryTab::Videos {
                    if let Some(ref player) = self.video_player {
                        // Upload latest decoded RGBA frame by updating the existing GPU texture in place
                        // (avoids creating/destroying an 8 MB texture every frame, eliminating flicker).
                        let maybe_frame = player.latest_frame.lock().take();
                        if let Some(frame) = maybe_frame {
                            if frame.index != self.video_last_frame_idx || self.video_texture.is_none() {
                                let img = egui::ColorImage::from_rgba_unmultiplied(
                                    [frame.width as usize, frame.height as usize],
                                    &frame.rgba,
                                );
                                if let Some(ref mut tex) = self.video_texture {
                                    tex.set(img, egui::TextureOptions::LINEAR);
                                } else {
                                    self.video_texture = Some(ctx.load_texture(
                                        "bink2_frame",
                                        img,
                                        egui::TextureOptions::LINEAR,
                                    ));
                                }
                                self.video_last_frame_idx = frame.index;
                            }
                        }

                        if let Some(err) = player.error.lock().clone() {
                            ui.label(RichText::new(format!("Video error: {err}")).color(RED));
                        }

                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&player.title).size(22.0).strong());
                            ui.separator();
                            ui.label(
                                RichText::new(format!(
                                    "{}x{} · {:.1} fps · {} frames · {}",
                                    player.info.width,
                                    player.info.height,
                                    player.info.fps,
                                    player.info.frames,
                                    fmt_time(player.info.duration_secs())
                                ))
                                .size(12.0)
                                .color(TEXT_MUTED),
                            );
                            #[cfg(has_export)]
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.add(egui::Button::new("Export Raw .bk2")).clicked() {
                                    let safe_title = player
                                        .title
                                        .rsplit(['/', '\\'])
                                        .next()
                                        .unwrap_or(&player.title);
                                    let out = PathBuf::from(&self.export_dir_input)
                                        .join("videos")
                                        .join(format!("{safe_title}.bk2"));
                                    if let Some(p) = out.parent() {
                                        let _ = std::fs::create_dir_all(p);
                                    }
                                    match std::fs::copy(&player.bk2_path, &out) {
                                        Ok(_) => self.status = format!("Exported {}", out.display()),
                                        Err(e) => self.status = format!("Export failed: {e}"),
                                    }
                                }
                            });
                        });
                        ui.add_space(10.0);

                        // Video surface fitted cleanly to available area.
                        let avail = ui.available_size();
                        let max_h = (avail.y - 60.0).max(160.0);
                        let aspect = player.info.width as f32 / player.info.height.max(1) as f32;
                        let mut draw_w = avail.x;
                        let mut draw_h = draw_w / aspect;
                        if draw_h > max_h {
                            draw_h = max_h;
                            draw_w = draw_h * aspect;
                        }
                        if let Some(ref tex) = self.video_texture {
                            ui.vertical_centered(|ui| {
                                ui.image((tex.id(), Vec2::new(draw_w, draw_h)));
                            });
                        } else {
                            ui.vertical_centered(|ui| {
                                ui.add_space(80.0);
                                ui.spinner();
                                ui.label(RichText::new("Decoding first frame...").color(TEXT_MUTED));
                            });
                        }

                        ui.add_space(10.0);
                        // Video controls
                        let is_playing = player.playing.load(std::sync::atomic::Ordering::Relaxed);
                        let cur_f = player.current_frame.load(std::sync::atomic::Ordering::Relaxed);
                        let mut is_loop = player.looping.load(std::sync::atomic::Ordering::Relaxed);
                        ui.horizontal(|ui| {
                            if icon_button(
                                ui,
                                Vec2::splat(32.0),
                                true,
                                true,
                                if is_playing { "Pause" } else { "Play" },
                                if is_playing { draw_pause } else { draw_play },
                            )
                            .clicked()
                            {
                                player
                                    .playing
                                    .store(!is_playing, std::sync::atomic::Ordering::Relaxed);
                            }
                            if icon_button(ui, Vec2::splat(28.0), false, true, "Stop", draw_stop)
                                .clicked()
                            {
                                player
                                    .playing
                                    .store(false, std::sync::atomic::Ordering::Relaxed);
                                player.request_seek_frame(1);
                            }
                            if ui.checkbox(&mut is_loop, "Loop").changed() {
                                player
                                    .looping
                                    .store(is_loop, std::sync::atomic::Ordering::Relaxed);
                            }
                            let cur_secs = cur_f as f32 / player.info.fps.max(1.0);
                            ui.label(
                                RichText::new(fmt_time(cur_secs))
                                    .monospace()
                                    .size(11.5)
                                    .color(TEXT_MUTED),
                            );
                            let mut seek_f = cur_f as f32;
                            let max_f = player.info.frames.max(1) as f32;
                            let sw = (ui.available_width() - 295.0).max(80.0);
                            ui.spacing_mut().slider_width = sw;
                            let sr = ui.add(
                                egui::Slider::new(&mut seek_f, 1.0..=max_f).show_value(false),
                            );
                            if sr.drag_stopped() || sr.changed() {
                                player.request_seek_frame(seek_f as u32);
                            }
                            ui.label(
                                RichText::new(fmt_time(player.info.duration_secs()))
                                    .monospace()
                                    .size(11.5)
                                    .color(TEXT_MUTED),
                            );
                            ui.separator();
                            let mut vol = player
                                .volume_pct
                                .load(std::sync::atomic::Ordering::Relaxed);
                            ui.label(RichText::new("Vol").size(11.5).color(TEXT_MUTED));
                            ui.spacing_mut().slider_width = 80.0;
                            if ui
                                .add(egui::Slider::new(&mut vol, 0..=100).suffix("%"))
                                .changed()
                            {
                                player
                                    .volume_pct
                                    .store(vol, std::sync::atomic::Ordering::Relaxed);
                            }
                            let fs_label = if self.video_fullscreen { "Exit Full" } else { "Fullscreen" };
                            if ui
                                .button(fs_label)
                                .on_hover_text("Toggle fullscreen (F11 / Esc)")
                                .clicked()
                            {
                                self.video_fullscreen = !self.video_fullscreen;
                                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.video_fullscreen));
                            }
                        });

                        // Linked cinematic/dialog subtitles (DE/EN from Languages.bin)
                        if !self.video_fullscreen {
                            let bk2_key = self
                                .selected_video_idx
                                .and_then(|i| self.videos.get(i))
                                .map(|v| v.display_name.to_ascii_lowercase());
                            if let (Some(key), Some(catalog)) = (bk2_key, self.catalog.as_ref()) {
                                if let Some(sub_keys) = catalog.video_subtitle_keys.get(&key) {
                                    if !sub_keys.is_empty() {
                                        ui.add_space(8.0);
                                        egui::Frame::none()
                                            .fill(BG_CARD)
                                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                            .rounding(Rounding::same(6.0))
                                            .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                                            .show(ui, |ui| {
                                                let lang_label = if self.selected_language.is_empty() {
                                                    "Subtitles".to_string()
                                                } else {
                                                    format!("Subtitles ({})", self.selected_language.to_uppercase())
                                                };
                                                ui.collapsing(
                                                    RichText::new(format!("{lang_label} · {} lines", sub_keys.len()))
                                                        .size(11.5)
                                                        .strong()
                                                        .color(ACCENT),
                                                    |ui| {
                                                        for sk in sub_keys {
                                                            let line = self
                                                                .languages
                                                                .as_ref()
                                                                .and_then(|l| l.get(sk))
                                                                .unwrap_or(sk.as_str());
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(format!("• {line}"))
                                                                        .size(12.0)
                                                                        .color(TEXT_PRIMARY),
                                                                )
                                                                .wrap(),
                                                            );
                                                        }
                                                    },
                                                );
                                            });
                                    }
                                }
                            }
                        }
                    } else if self.loading.is_none() {
                        ui.vertical_centered(|ui| {
                            ui.add_space(120.0);
                            ui.label(
                                RichText::new("BINK 2 VIDEO PLAYER")
                                    .size(22.0)
                                    .strong()
                                    .color(Color32::from_rgb(192, 132, 252)),
                            );
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("Select any .bk2 video in the Videos tab on the left.\nUses your local game Tools\\Bink2\\bink2w64.dll (never bundled).")
                                    .size(13.5)
                                    .color(TEXT_MUTED),
                            );
                        });
                    }
                    return;
                }

                let Some(track) = self.active_track.clone() else {
                    if self.loading.is_none() {
                        ui.vertical_centered(|ui| {
                            ui.add_space(120.0);
                            ui.label(RichText::new("LOTUS MEDIA PLAYER").size(22.0).strong().color(ACCENT));
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("Click 'Load Cache' in the Settings panel above to browse Warframe or Soulframe music and videos.")
                                    .size(14.0)
                                    .color(TEXT_MUTED),
                            );
                        });
                    }
                    return;
                };

                // Hero Track Header
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&track.title).size(24.0).strong().color(TEXT_PRIMARY))
                        .on_hover_text(&track.multi_track.path);
                    if let Some(ref dlg_file) = self.active_dialog_filename {
                        if !track.title.contains(dlg_file.trim_end_matches(".wav")) {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(format!("+ {dlg_file}"))
                                    .monospace()
                                    .size(13.0)
                                    .color(AMBER),
                            );
                        }
                    }
                });
                if let Some((ref speaker, ref sub_text)) = self.active_dialog_subtitle {
                    ui.add_space(6.0);
                    let portrait_tex = self
                        .active_dialog_portrait
                        .as_ref()
                        .and_then(|p| self.portrait_textures.get(p))
                        .and_then(|o| o.as_ref());
                    egui::Frame::none()
                        .fill(ACCENT_BG)
                        .stroke(Stroke::new(1.0_f32, ACCENT))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                        .show(ui, |ui| {
                            let inner_w = ui.available_width();
                            ui.set_width(inner_w);
                            ui.horizontal(|ui| {
                                let text_w = if let Some(tex) = portrait_tex {
                                    ui.add(
                                        egui::Image::new(tex)
                                            .fit_to_exact_size(Vec2::new(56.0, 56.0))
                                            .rounding(Rounding::same(6.0)),
                                    );
                                    ui.add_space(8.0);
                                    (inner_w - 72.0).max(120.0)
                                } else {
                                    inner_w
                                };
                                ui.allocate_ui(Vec2::new(text_w, 0.0), |ui| {
                                    ui.vertical(|ui| {
                                        ui.set_max_width(text_w);
                                        ui.label(RichText::new(speaker).size(11.0).strong().color(ACCENT));
                                        ui.add_space(2.0);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(sub_text)
                                                    .size(15.0)
                                                    .color(TEXT_PRIMARY),
                                            )
                                            .wrap(),
                                        );
                                    });
                                });
                            });
                        });
                    ui.add_space(6.0);
                }
                ui.horizontal(|ui| {
                    let meta = format!(
                        "{} stems  ·  {} Hz  ·  {} ch  ·  {}",
                        track.stems.len(),
                        track.sample_rate,
                        track.channels,
                        fmt_time(track.loop_frames as f32 / track.sample_rate.max(1) as f32),
                    );
                    ui.label(RichText::new(meta).size(12.5).color(TEXT_MUTED));
                    if !track.multi_track.start_time_pick_method.is_empty() {
                        let raw = &track.multi_track.start_time_pick_method;
                        ui.label(
                            RichText::new(format!("·  {}", friendly_start_pick(raw)))
                                .size(11.5)
                                .color(Color32::from_rgb(95, 108, 130)),
                        )
                        .on_hover_text(raw);
                    }
                });

                // Clickable StartTimes cue points (from MultiTrackMusic.StartTimes)
                if !track.multi_track.start_times.is_empty() {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Cue points:").size(11.5).color(TEXT_MUTED));
                        let mut sorted = track.multi_track.start_times.clone();
                        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                        for secs in sorted {
                            if ui
                                .small_button(RichText::new(fmt_time(secs)).monospace().color(ACCENT))
                                .on_hover_text(format!("Jump to {} ({secs:.1}s)", fmt_time(secs)))
                                .clicked()
                            {
                                if let Some(ref audio) = self.audio {
                                    audio.seek_to(secs as f64);
                                }
                            }
                        }
                    });
                }

                ui.add_space(14.0);

                let meters = self
                    .audio
                    .as_ref()
                    .map(|a| a.snapshot().4)
                    .unwrap_or_default();

                let stem_prefix = common_stem_prefix(&track.stems);
                egui::ScrollArea::vertical()
                    .id_salt("mixer_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (si, stem) in track.stems.iter().enumerate() {
                            let meter = meters.get(si).cloned().unwrap_or_default();
                            let accent = STEM_COLORS[si % STEM_COLORS.len()];
                            let is_active = meter.current_gain > 0.02 && !meter.mute;
                            let card_bg = if is_active { BG_CARD } else { BG_CARD_DIM };
                            let short = stem_display_name(stem_prefix, &stem.name);

                            egui::Frame::none()
                                .fill(card_bg)
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if is_active {
                                        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 100)
                                    } else {
                                        BORDER_SUBTLE
                                    },
                                ))
                                .rounding(Rounding::same(8.0))
                                .inner_margin(egui::Margin::symmetric(14.0, 12.0))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        // Colored stem dot
                                        let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                                        let dot_col = if is_active {
                                            accent
                                        } else {
                                            Color32::from_rgb(65, 73, 88)
                                        };
                                        ui.painter().circle_filled(dot_rect.center(), 4.5, dot_col);

                                        ui.allocate_ui_with_layout(
                                            Vec2::new(110.0, 22.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.label(
                                                    RichText::new(short)
                                                        .size(15.0)
                                                        .strong()
                                                        .color(if is_active {
                                                            TEXT_PRIMARY
                                                        } else {
                                                            TEXT_MUTED
                                                        }),
                                                )
                                                .on_hover_text(format!(
                                                    "{}\n{} · {} Hz · {} ch · {} B raw",
                                                    stem.cache_path,
                                                    stem.format_label(),
                                                    stem.sample_rate,
                                                    stem.channels,
                                                    stem.raw_bytes.len()
                                                ));
                                            },
                                        );

                                        if let Some(ref audio) = self.audio {
                                            let mut mute = meter.mute;
                                            let m_btn = egui::Button::new(
                                                RichText::new("M")
                                                    .size(11.5)
                                                    .strong()
                                                    .color(if mute { Color32::WHITE } else { TEXT_MUTED }),
                                            )
                                            .fill(if mute { RED } else { Color32::from_rgb(31, 37, 49) })
                                            .min_size(Vec2::new(28.0, 24.0));
                                            if ui.add(m_btn).on_hover_text("Mute").clicked() {
                                                mute = !mute;
                                                if let Some(st) = audio.state.lock().stem_states.get_mut(si) {
                                                    st.mute = mute;
                                                }
                                            }

                                            let mut solo = meter.solo;
                                            let s_btn = egui::Button::new(
                                                RichText::new("S")
                                                    .size(11.5)
                                                    .strong()
                                                    .color(if solo { Color32::BLACK } else { TEXT_MUTED }),
                                            )
                                            .fill(if solo { AMBER } else { Color32::from_rgb(31, 37, 49) })
                                            .min_size(Vec2::new(28.0, 24.0));
                                            if ui.add(s_btn).on_hover_text("Solo").clicked() {
                                                solo = !solo;
                                                if let Some(st) = audio.state.lock().stem_states.get_mut(si) {
                                                    st.solo = solo;
                                                }
                                            }

                                            let mut gain = meter.manual_gain;
                                            ui.spacing_mut().slider_width = 90.0;
                                            if ui
                                                .add(egui::Slider::new(&mut gain, 0.0..=1.5).show_value(false))
                                                .on_hover_text(format!("Trim: {:.0}%", gain * 100.0))
                                                .changed()
                                            {
                                                if let Some(st) = audio.state.lock().stem_states.get_mut(si) {
                                                    st.manual_gain = gain;
                                                }
                                            }
                                        }

                                        ui.add_space(6.0);
                                        ui.label(
                                            RichText::new(if meter.fading {
                                                format!("{:.0}% > {:.0}%", meter.current_gain * 100.0, meter.target_gain * 100.0)
                                            } else {
                                                format!("{:.0}%", meter.current_gain * 100.0)
                                            })
                                            .monospace()
                                            .size(11.5)
                                            .color(if is_active { accent } else { TEXT_MUTED }),
                                        );

                                        // Full-width live level meter
                                        let meter_w = (ui.available_width() - 4.0).max(80.0);
                                        ui.vertical(|ui| {
                                            draw_meter_bar(ui, meter.current_gain, meter_w, 6.0, if is_active { accent } else { Color32::from_rgb(55, 62, 76) });
                                            ui.add_space(4.0);
                                            let peak_color = if meter.peak > 0.98 {
                                                RED
                                            } else if meter.peak > 0.78 {
                                                AMBER
                                            } else {
                                                GREEN
                                            };
                                            draw_meter_bar(ui, meter.peak, meter_w, 8.0, peak_color);
                                        });
                                    });

                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.add_space(18.0);
                                        let mut meta_extra = String::new();
                                        if let Some((min_db, max_db)) = stem.bank_gain_db {
                                            meta_extra.push_str(&format!("  ·  Bank {min_db:.1}..{max_db:.1} dB"));
                                        }
                                        if let Some(looping) = stem.bank_meta.play_mode_looping {
                                            meta_extra.push_str(if looping { "  ·  LOOP" } else { "  ·  1-SHOT" });
                                        }
                                        if let Some((pmin, pmax)) = stem.bank_meta.pitch {
                                            if (pmin - 1.0).abs() > 0.01 || (pmax - 1.0).abs() > 0.01 {
                                                meta_extra.push_str(&format!("  ·  Pitch {pmin:.2}..{pmax:.2}x"));
                                            }
                                        }
                                        let mut bank_tip = Vec::new();
                                        if let Some(ref mg) = stem.bank_meta.mixing_group {
                                            bank_tip.push(format!("MixingGroup: {mg}"));
                                        }
                                        if let Some(ref pr) = stem.bank_meta.mix_priority {
                                            bank_tip.push(format!("Priority: {pr}"));
                                        }
                                        if let Some((att, dec)) = stem.bank_meta.envelope_secs {
                                            bank_tip.push(format!("Envelope: attack {att:.2}s / decay {dec:.2}s"));
                                        }
                                        let lbl = ui.label(
                                            RichText::new(format!(
                                                "{}  ·  {} Hz  ·  {}  ·  {:.2} MB raw{meta_extra}",
                                                stem.format_label(),
                                                stem.sample_rate,
                                                fmt_time(stem.duration_secs()),
                                                stem.raw_bytes.len() as f64 / (1024.0 * 1024.0),
                                            ))
                                            .size(11.0)
                                            .color(TEXT_MUTED),
                                        );
                                        if !bank_tip.is_empty() {
                                            lbl.on_hover_text(bank_tip.join("\n"));
                                        }
                                    });
                                });
                            ui.add_space(6.0);
                        }
                    });
            });
    }
}
