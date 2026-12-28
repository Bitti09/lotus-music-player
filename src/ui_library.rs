use std::collections::BTreeMap;

use eframe::egui::{self, Color32, RichText, Rounding, Sense, Stroke, Vec2};

use crate::app::{LibraryFilter, LibraryTab, MusicPlayerApp, VideoAudioFilter, VideoSort};
use crate::loader::{CacheCatalog, EntryKind};
use crate::theme::*;

#[derive(Default)]
pub(crate) struct FolderNode {
    folders: BTreeMap<String, FolderNode>,
    entries: Vec<usize>,
}

impl FolderNode {
    fn insert(&mut self, parts: &[&str], entry_idx: usize) {
        if let Some((first, rest)) = parts.split_first() {
            self.folders
                .entry((*first).to_string())
                .or_default()
                .insert(rest, entry_idx);
        } else {
            self.entries.push(entry_idx);
        }
    }

    fn render(
        &self,
        ui: &mut egui::Ui,
        catalog: &CacheCatalog,
        used_tracks: &std::collections::HashSet<String>,
        selected_idx: Option<usize>,
        busy: bool,
        force_open: bool,
        force_collapse: bool,
        clicked: &mut Option<usize>,
        depth: usize,
    ) {
        for (name, child) in &self.folders {
            let default_open = force_open || depth < 2 || name.eq_ignore_ascii_case("DynamicMusic");
            let mut header = egui::CollapsingHeader::new(RichText::new(name).color(TEXT_PRIMARY))
                .id_salt((depth, name))
                .default_open(default_open);
            if force_collapse {
                header = header.open(Some(false));
            } else if force_open {
                header = header.open(Some(true));
            }
            header.show(ui, |ui| {
                child.render(ui, catalog, used_tracks, selected_idx, busy, force_open, force_collapse, clicked, depth + 1);
            });
        }
        for &idx in &self.entries {
            let entry = &catalog.entries[idx];
            let selected = selected_idx == Some(idx);
            let fill = if selected { ACCENT_BG } else { Color32::TRANSPARENT };
            let norm_path = entry
                .path
                .trim()
                .trim_end_matches(".wav")
                .trim_end_matches(".WAV")
                .to_ascii_lowercase();
            let is_solo = entry.kind == EntryKind::SingleTrack && !used_tracks.contains(&norm_path);
            let (badge, badge_col, badge_bg) = match entry.kind {
                EntryKind::Sequencer => ("SEQ", ACCENT, Color32::from_rgb(18, 46, 66)),
                EntryKind::MultiTrack => ("MTM", GREEN, GREEN_BG),
                EntryKind::SingleTrack if is_solo => {
                    ("SOLO", Color32::from_rgb(216, 180, 254), Color32::from_rgb(59, 32, 89))
                }
                EntryKind::SingleTrack => ("TRK", Color32::from_rgb(176, 140, 74), Color32::from_rgb(42, 34, 20)),
            };
            let solo_note = if is_solo {
                "\nSolo track (not used in any MTM/SEQ)"
            } else if entry.kind == EntryKind::SingleTrack {
                "\nUsed as stem/stinger in MTM/SEQ"
            } else {
                ""
            };
            let text_col = if selected { badge_col } else { TEXT_PRIMARY };

            let level_note = catalog
                .level_refs
                .get(&entry.path)
                .map(|lvls| format!("\nLevels: {}", lvls.join(", ")))
                .unwrap_or_default();
            let resp = egui::Frame::none()
                .fill(fill)
                .rounding(Rounding::same(5.0))
                .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (irec, _) = ui.allocate_exact_size(Vec2::new(34.0, 15.0), Sense::hover());
                        let p = ui.painter();
                        p.rect_filled(irec, Rounding::same(4.0), badge_bg);
                        p.text(
                            irec.center(),
                            egui::Align2::CENTER_CENTER,
                            badge,
                            egui::FontId::proportional(9.0),
                            badge_col,
                        );
                        ui.add(
                            egui::Label::new(RichText::new(&entry.display_name).color(text_col))
                                .truncate(),
                        );
                    });
                })
                .response
                .interact(Sense::click())
                .on_hover_text(format!("{}\nParent: {}{solo_note}{level_note}", entry.path, entry.parent));
            if resp.clicked() && !busy {
                *clicked = Some(idx);
            }
        }
    }
}


impl MusicPlayerApp {
    pub(crate) fn render_library_panel(&mut self, ctx: &egui::Context) {
        // ── Left Folder Tree Browser (hidden in video fullscreen) ───────────────
        if !(self.library_tab == LibraryTab::Videos && self.video_fullscreen) {
        egui::SidePanel::left("browser")
            .resizable(true)
            .default_width(250.0)
            .min_width(190.0)
            .frame(
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(10.0, 12.0)),
            )
            .show(ctx, |ui| {
                if self.app_mode == crate::app::AppMode::Graphics {
                    self.render_graphics_library(ui);
                    return;
                }
                let prev_tab = self.library_tab;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    let mus_n = self.catalog.as_ref().map(|c| c.entries.len()).unwrap_or(0);
                    let vid_n = self.videos.len();
                    let dlg_n = self.catalog.as_ref().map(|c| c.dialogs.len()).unwrap_or(0);
                    let mix_n = self.match_groups.len();
                    if tab_pill(
                        ui,
                        "Music",
                        self.library_tab == LibraryTab::Music,
                        ACCENT,
                        &format!("Music library ({mus_n} items)"),
                        draw_tab_music,
                    ) {
                        self.library_tab = LibraryTab::Music;
                    }
                    if tab_pill(
                        ui,
                        "Vid",
                        self.library_tab == LibraryTab::Videos,
                        Color32::from_rgb(192, 132, 252),
                        &format!("Bink 2 videos ({vid_n})"),
                        draw_tab_video,
                    ) {
                        self.library_tab = LibraryTab::Videos;
                    }
                    if tab_pill(
                        ui,
                        "Dlg",
                        self.library_tab == LibraryTab::Dialog,
                        AMBER,
                        &format!("Dialog voice lines ({dlg_n})"),
                        draw_tab_dialog,
                    ) {
                        self.library_tab = LibraryTab::Dialog;
                    }
                    if tab_pill(
                        ui,
                        "Mix",
                        self.library_tab == LibraryTab::Mix,
                        GREEN,
                        &format!("Auto-matched Music + Dialog ({mix_n} tracks)"),
                        draw_tab_mix,
                    ) {
                        self.library_tab = LibraryTab::Mix;
                    }
                });
                if self.library_tab != prev_tab
                    && !matches!(
                        (prev_tab, self.library_tab),
                        (LibraryTab::Music, LibraryTab::Mix) | (LibraryTab::Mix, LibraryTab::Music)
                    )
                {
                    if let Some(ref audio) = self.audio {
                        let mut s = audio.state.lock();
                        s.playing = false;
                        s.frame_pos_f64 = 0.0;
                        s.stinger = None;
                    }
                    if let Some(ref player) = self.video_player {
                        player
                            .playing
                            .store(false, std::sync::atomic::Ordering::Relaxed);
                        player
                            .seek_frame
                            .store(1, std::sync::atomic::Ordering::Relaxed);
                    }
                    // Clear stale center view when switching between Music/Mix, Vid, and Dlg.
                    self.active_track = None;
                    self.selected_entry_idx = None;
                    self.selected_dialog_idx = None;
                    self.active_dialog_subtitle = None;
                    self.active_dialog_filename = None;
                    self.active_dialog_portrait = None;
                    self.pending_overlay = None;
                    self.overlay_delayed = None;
                    self.overlay_close_sound = None;
                    self.overlay_next_tx = None;
                    self.overlay_was_active = false;
                }
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .desired_width(f32::INFINITY)
                        .hint_text(match self.library_tab {
                            LibraryTab::Videos => "Search videos...",
                            LibraryTab::Dialog => "Search dialog text / speaker...",
                            LibraryTab::Mix => "Search matched music / episodes...",
                            LibraryTab::Music => "Search tracks...",
                        }),
                );

                if self.library_tab == LibraryTab::Videos {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.label(RichText::new("Sort:").size(10.5).color(TEXT_MUTED));
                        ui.selectable_value(&mut self.video_sort, VideoSort::Name, RichText::new("Name").size(10.5));
                        ui.selectable_value(&mut self.video_sort, VideoSort::DurationDesc, RichText::new("Len v").size(10.5));
                        ui.selectable_value(&mut self.video_sort, VideoSort::DurationAsc, RichText::new("Len ^").size(10.5));
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.label(RichText::new("Audio:").size(10.5).color(TEXT_MUTED));
                        ui.selectable_value(&mut self.video_audio_filter, VideoAudioFilter::All, RichText::new("All").size(10.5));
                        ui.selectable_value(&mut self.video_audio_filter, VideoAudioFilter::WithAudio, RichText::new("With").size(10.5).color(GREEN));
                        ui.selectable_value(&mut self.video_audio_filter, VideoAudioFilter::Silent, RichText::new("None").size(10.5).color(TEXT_MUTED));
                    });
                    ui.add_space(4.0);
                    let filter = self.search.to_lowercase();
                    let busy = self.is_busy();

                    let mut indices: Vec<usize> = self
                        .videos
                        .iter()
                        .enumerate()
                        .filter(|(_, v)| {
                            let text_ok = filter.is_empty()
                                || v.display_name.to_lowercase().contains(&filter)
                                || v.path.to_lowercase().contains(&filter);
                            let audio_ok = match self.video_audio_filter {
                                VideoAudioFilter::All => true,
                                VideoAudioFilter::WithAudio => v.audio_tracks.unwrap_or(0) > 0,
                                VideoAudioFilter::Silent => v.audio_tracks == Some(0),
                            };
                            text_ok && audio_ok
                        })
                        .map(|(i, _)| i)
                        .collect();

                    match self.video_sort {
                        VideoSort::Name => indices.sort_by(|&a, &b| {
                            self.videos[a]
                                .display_name
                                .to_lowercase()
                                .cmp(&self.videos[b].display_name.to_lowercase())
                        }),
                        VideoSort::DurationDesc => indices.sort_by(|&a, &b| {
                            let da = self.videos[a].duration_secs.unwrap_or(-1.0);
                            let db = self.videos[b].duration_secs.unwrap_or(-1.0);
                            db.partial_cmp(&da).unwrap_or(std::cmp::Ordering::Equal)
                        }),
                        VideoSort::DurationAsc => indices.sort_by(|&a, &b| {
                            let da = self.videos[a].duration_secs.unwrap_or(f32::MAX);
                            let db = self.videos[b].duration_secs.unwrap_or(f32::MAX);
                            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                        }),
                    }

                    ui.label(
                        RichText::new(format!("{} / {} videos", indices.len(), self.videos.len()))
                            .size(11.0)
                            .color(TEXT_MUTED),
                    );

                    let mut clicked_vid = None;
                    egui::ScrollArea::vertical()
                        .id_salt("videos_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let violet = Color32::from_rgb(192, 132, 252);
                            let violet_bg = Color32::from_rgb(48, 28, 68);
                            for idx in indices {
                                let v = &self.videos[idx];
                                let selected = self.selected_video_idx == Some(idx);
                                let fill = if selected { violet_bg } else { Color32::TRANSPARENT };
                                let dur_str = v
                                    .duration_secs
                                    .map(fmt_time)
                                    .unwrap_or_else(|| "?:??".to_string());
                                let aud_tag = match v.audio_tracks {
                                    Some(n) if n > 0 => "AUD",
                                    Some(0) => "---",
                                    _ => "?",
                                };
                                let vid_refs = self
                                    .catalog
                                    .as_ref()
                                    .and_then(|c| c.video_refs.get(&v.display_name.to_lowercase()))
                                    .map(|r| format!("\nCinematics: {}", r.join(", ")))
                                    .unwrap_or_default();
                                let resp = egui::Frame::none()
                                    .fill(fill)
                                    .rounding(Rounding::same(5.0))
                                    .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            let (irec, _) = ui.allocate_exact_size(Vec2::new(28.0, 15.0), Sense::hover());
                                            ui.painter().rect_filled(irec, Rounding::same(4.0), violet_bg);
                                            ui.painter().text(
                                                irec.center(),
                                                egui::Align2::CENTER_CENTER,
                                                "BK2",
                                                egui::FontId::proportional(9.0),
                                                violet,
                                            );
                                            ui.label(
                                                RichText::new(&v.display_name)
                                                    .color(if selected { violet } else { TEXT_PRIMARY }),
                                            );
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                ui.label(
                                                    RichText::new(dur_str)
                                                        .monospace()
                                                        .size(10.0)
                                                        .color(TEXT_MUTED),
                                                );
                                                ui.label(
                                                    RichText::new(aud_tag)
                                                        .monospace()
                                                        .size(9.0)
                                                        .color(if aud_tag == "AUD" { GREEN } else { Color32::from_rgb(80, 88, 102) }),
                                                );
                                            });
                                        });
                                    })
                                    .response
                                    .interact(Sense::click())
                                    .on_hover_text(format!(
                                        "{}\n{:.1} MB · {} · {} audio track(s){vid_refs}",
                                        v.path,
                                        v.size_bytes as f64 / (1024.0 * 1024.0),
                                        v.duration_secs.map(fmt_time).unwrap_or_else(|| "?".to_string()),
                                        v.audio_tracks.map(|n| n.to_string()).unwrap_or_else(|| "?".to_string())
                                    ));
                                if resp.clicked() && !busy {
                                    clicked_vid = Some(idx);
                                }
                            }
                            if self.videos.is_empty() {
                                ui.label(
                                    RichText::new("Click 'Load Cache' in Settings to list Bink 2 videos.")
                                        .size(12.0)
                                        .color(TEXT_MUTED),
                                );
                            }
                        });
                    if let Some(idx) = clicked_vid {
                        self.select_video(idx);
                    }
                    return;
                }

                if self.library_tab == LibraryTab::Mix {
                    let Some(ref catalog) = self.catalog else {
                        ui.label(
                            RichText::new("Open Settings above and click Load Cache.")
                                .size(12.0)
                                .color(TEXT_MUTED),
                        );
                        return;
                    };
                    let q = self.search.trim().to_ascii_lowercase();
                    let langs = self.languages.as_ref();
                    let mut by_theme: BTreeMap<String, Vec<&crate::related::MusicDialogGroup>> = BTreeMap::new();
                    let mut shown_groups = 0usize;
                    for g in &self.match_groups {
                        if q.is_empty()
                            || g.title.to_ascii_lowercase().contains(&q)
                            || g.theme.to_ascii_lowercase().contains(&q)
                        {
                            by_theme.entry(g.theme.clone()).or_default().push(g);
                            shown_groups += 1;
                        }
                    }
                    ui.label(
                        RichText::new(format!(
                            "{} themes · {} paired tracks",
                            by_theme.len(),
                            shown_groups
                        ))
                        .size(10.5)
                        .color(TEXT_MUTED),
                    );
                    ui.add_space(4.0);
                    let mut load_music: Option<usize> = None;
                    let mut play_overlay: Option<(usize, usize)> = None;
                    let busy = self.is_busy();
                    let searching = !q.is_empty();
                    egui::ScrollArea::vertical()
                        .id_salt("mix_tree")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for (theme, groups) in &by_theme {
                                let hdr = RichText::new(format!("{theme} ({})", groups.len()))
                                    .size(11.5)
                                    .strong()
                                    .color(GREEN);
                                egui::CollapsingHeader::new(hdr)
                                    .id_salt(("mix_theme", theme))
                                    .default_open(searching && by_theme.len() <= 8)
                                    .show(ui, |ui| {
                                        for g in groups {
                                            let tier_color = match g.best_tier {
                                                crate::related::MatchTier::Exact => ACCENT,
                                                crate::related::MatchTier::Episode => GREEN,
                                                crate::related::MatchTier::Theme => AMBER,
                                            };
                                            let is_sel = self.selected_mix_entry_idx == Some(g.entry_idx)
                                                || self.selected_entry_idx == Some(g.entry_idx);
                                            ui.horizontal(|ui| {
                                                if ui
                                                    .add_enabled(
                                                        !busy,
                                                        egui::Button::new(RichText::new("Play").size(9.5).color(ACCENT))
                                                            .min_size(Vec2::new(34.0, 16.0)),
                                                    )
                                                    .on_hover_text("Load & play this music track")
                                                    .clicked()
                                                {
                                                    load_music = Some(g.entry_idx);
                                                }
                                                let lbl = RichText::new(format!(
                                                    "{} ({})",
                                                    g.title,
                                                    g.dialogs.len()
                                                ))
                                                .size(10.5)
                                                .color(if is_sel { ACCENT } else { TEXT_PRIMARY });
                                                egui::CollapsingHeader::new(lbl)
                                                    .id_salt(("mix_grp", g.entry_idx))
                                                    .default_open(false)
                                                    .show(ui, |ui| {
                                                        for md in g.dialogs.iter().take(25) {
                                                            let d = &catalog.dialogs[md.dialog_idx];
                                                            let spk = if !d.sender_key.is_empty() {
                                                                langs
                                                                    .and_then(|l| l.get(&d.sender_key))
                                                                    .filter(|s| !s.trim().is_empty())
                                                                    .unwrap_or(&d.speaker)
                                                            } else {
                                                                &d.speaker
                                                            };
                                                            let text = langs
                                                                .and_then(|l| l.get(&d.subtitle_key))
                                                                .unwrap_or(&d.subtitle_key);
                                                            let resp = egui::Frame::none()
                                                                .fill(BG_CARD)
                                                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                                                .rounding(Rounding::same(4.0))
                                                                .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                                                                .show(ui, |ui| {
                                                                    ui.set_width(ui.available_width());
                                                                    ui.horizontal(|ui| {
                                                                        ui.label(RichText::new(spk).size(9.5).strong().color(AMBER));
                                                                        ui.label(RichText::new(md.tier.label()).size(9.0).color(tier_color));
                                                                        if !d.open_sound.is_empty() {
                                                                            ui.label(
                                                                                RichText::new("SFX")
                                                                                    .size(8.5)
                                                                                    .strong()
                                                                                    .color(Color32::from_rgb(192, 132, 252)),
                                                                            )
                                                                            .on_hover_text(format!("OpenSound: {}", d.open_sound));
                                                                        }
                                                                        if !d.close_sound.is_empty() {
                                                                            ui.label(
                                                                                RichText::new("SFX")
                                                                                    .size(8.5)
                                                                                    .strong()
                                                                                    .color(RED),
                                                                            )
                                                                            .on_hover_text(format!("CloseSound: {}", d.close_sound));
                                                                        }
                                                                        if !d.next_transmission.is_empty() {
                                                                            let (ar, aresp) = ui.allocate_exact_size(Vec2::new(11.0, 10.0), Sense::hover());
                                                                            let p = ui.painter();
                                                                            let cy = ar.center().y;
                                                                            let st = Stroke::new(1.3_f32, ACCENT);
                                                                            p.line_segment([egui::Pos2::new(ar.left() + 1.0, cy), egui::Pos2::new(ar.right() - 1.5, cy)], st);
                                                                            p.line_segment([egui::Pos2::new(ar.right() - 4.2, cy - 2.6), egui::Pos2::new(ar.right() - 1.5, cy)], st);
                                                                            p.line_segment([egui::Pos2::new(ar.right() - 4.2, cy + 2.6), egui::Pos2::new(ar.right() - 1.5, cy)], st);
                                                                            aresp.on_hover_text(format!("Chains to: {}", d.next_transmission));
                                                                        }
                                                                    });
                                                                    ui.add(
                                                                        egui::Label::new(
                                                                            RichText::new(text).size(10.5).color(TEXT_PRIMARY),
                                                                        )
                                                                        .wrap(),
                                                                    );
                                                                })
                                                                .response
                                                                .interact(Sense::click())
                                                                .on_hover_text("Click to play dialog OVER current music (with SoundBank ducking)");
                                                            if resp.clicked() {
                                                                play_overlay = Some((md.dialog_idx, g.entry_idx));
                                                            }
                                                            ui.add_space(2.0);
                                                        }
                                                    });
                                            });
                                        }
                                    });
                            }
                        });
                    if let Some(entry_idx) = load_music {
                        self.selected_mix_entry_idx = Some(entry_idx);
                        self.select_track(entry_idx);
                    }
                    if let Some((d_idx, entry_idx)) = play_overlay {
                        self.play_dialog_overlay(d_idx, Some(entry_idx));
                    }
                    return;
                }

                if self.library_tab == LibraryTab::Dialog {
                    let Some(ref catalog) = self.catalog else {
                        ui.label(
                            RichText::new("Open Settings above and click Load Cache.")
                                .size(12.0)
                                .color(TEXT_MUTED),
                        );
                        return;
                    };
                    let q = self.search.trim().to_ascii_lowercase();
                    let langs = self.languages.as_ref();
                    let mut by_speaker: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
                    let mut total_matches = 0usize;
                    for (idx, d) in catalog.dialogs.iter().enumerate() {
                        let localized = langs
                            .and_then(|l| l.get(&d.subtitle_key))
                            .unwrap_or(&d.subtitle_key);
                        let char_name = if !d.sender_key.is_empty() {
                            langs
                                .and_then(|l| l.get(&d.sender_key))
                                .filter(|s| !s.trim().is_empty())
                                .unwrap_or(&d.speaker)
                        } else {
                            &d.speaker
                        };
                        if q.is_empty()
                            || localized.to_ascii_lowercase().contains(&q)
                            || char_name.to_ascii_lowercase().contains(&q)
                            || d.speaker.to_ascii_lowercase().contains(&q)
                            || d.path.to_ascii_lowercase().contains(&q)
                        {
                            total_matches += 1;
                            by_speaker
                                .entry(char_name.to_string())
                                .or_default()
                                .push((idx, localized.to_string()));
                        }
                    }
                    let lang_tag = if self.selected_language.is_empty() {
                        "—".to_string()
                    } else {
                        self.selected_language.to_uppercase()
                    };
                    ui.label(
                        RichText::new(format!(
                            "{} speakers · {} lines ({lang_tag})",
                            by_speaker.len(),
                            total_matches
                        ))
                        .size(10.5)
                        .color(TEXT_MUTED),
                    );
                    ui.add_space(4.0);
                    let mut clicked_dlg = None;
                    let busy = self.is_busy();
                    let searching = !q.is_empty();
                    egui::ScrollArea::vertical()
                        .id_salt("dialog_tree")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for (speaker, items) in &by_speaker {
                                let has_selected = items
                                    .iter()
                                    .any(|(idx, _)| self.selected_dialog_idx == Some(*idx));
                                let header = RichText::new(format!("{speaker} ({})", items.len()))
                                    .size(11.5)
                                    .strong()
                                    .color(if has_selected { ACCENT } else { AMBER });
                                egui::CollapsingHeader::new(header)
                                    .id_salt(("dlg_spk", speaker))
                                    .default_open(searching && by_speaker.len() <= 20)
                                    .show(ui, |ui| {
                                        // Build a compact recursive folder tree under this speaker
                                        // (groups shared prefixes like Nightwave/ or 1999/BoyBand/).
                                        let mut ctx_root = DlgTreeNode::default();
                                        for (idx, text) in items {
                                            let p = &catalog.dialogs[*idx].path;
                                            let rel = p
                                                .strip_prefix(catalog.game.profile().dialog_prefix)
                                                .unwrap_or(p.as_str());
                                            let parts: Vec<&str> = rel
                                                .rsplit_once('/')
                                                .map(|(dir, _)| dir.split('/').filter(|s| !s.is_empty()).collect())
                                                .unwrap_or_default();
                                            ctx_root.insert(&parts, (*idx, text));
                                        }
                                        let limit = if searching { 250 } else { 200 };
                                        let flatten_single_root = ctx_root.children.len() == 1 && ctx_root.items.is_empty();
                                        ctx_root.render(
                                            ui,
                                            catalog,
                                            speaker,
                                            "root",
                                            self.selected_dialog_idx,
                                            searching,
                                            busy,
                                            limit,
                                            flatten_single_root,
                                            &mut clicked_dlg,
                                        );
                                    });
                            }
                        });
                    if let Some(idx) = clicked_dlg {
                        self.select_dialog(idx);
                    }
                    return;
                }

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.selectable_value(&mut self.library_filter, LibraryFilter::All, RichText::new("All").size(11.0));
                    ui.selectable_value(&mut self.library_filter, LibraryFilter::Sequencer, RichText::new("SEQ").size(11.0).color(ACCENT));
                    ui.selectable_value(&mut self.library_filter, LibraryFilter::MultiTrack, RichText::new("MTM").size(11.0).color(GREEN));
                    ui.selectable_value(&mut self.library_filter, LibraryFilter::SingleTrack, RichText::new("TRK").size(11.0).color(AMBER));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button(RichText::new("Collapse").size(10.5).color(TEXT_MUTED))
                            .on_hover_text("Collapse all folders in the library tree")
                            .clicked()
                        {
                            self.library_collapse_all = true;
                        }
                    });
                });
                if let Some(ref catalog) = self.catalog {
                    let visible = self.visible_indices();
                    ui.label(
                        RichText::new(format!("{} / {} items", visible.len(), catalog.entries.len()))
                            .size(11.0)
                            .color(TEXT_MUTED),
                    );
                }
                ui.add_space(6.0);

                let mut clicked = None;
                let busy = self.is_busy();
                if let Some(ref catalog) = self.catalog {
                    let visible = self.visible_indices();
                    let filter = self.search.to_lowercase();
                    let mut root = FolderNode::default();
                    for idx in visible {
                        let entry = &catalog.entries[idx];
                        let trimmed = entry.path.trim_start_matches('/');
                        let parts: Vec<&str> = trimmed.split('/').collect();
                        let dir_parts = if parts.len() > 1 {
                            &parts[..parts.len() - 1]
                        } else {
                            &[]
                        };
                        root.insert(dir_parts, idx);
                    }
                    let force_open = !filter.is_empty();
                    let force_collapse = self.library_collapse_all;
                    self.library_collapse_all = false;
                    egui::ScrollArea::vertical()
                        .id_salt("browser_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            root.render(
                                ui,
                                catalog,
                                &self.used_track_paths,
                                self.selected_entry_idx,
                                busy,
                                force_open,
                                force_collapse,
                                &mut clicked,
                                0,
                            );
                        });
                } else {
                    ui.label(
                        RichText::new("Open Settings above and click Load Cache.")
                            .size(12.0)
                            .color(TEXT_MUTED),
                    );
                }
                if let Some(idx) = clicked {
                    self.select_track(idx);
                }
            });
        }
    }
}

#[derive(Default)]
struct DlgTreeNode<'a> {
    children: BTreeMap<&'a str, DlgTreeNode<'a>>,
    items: Vec<(usize, &'a String)>,
}

impl<'a> DlgTreeNode<'a> {
    fn insert(&mut self, parts: &[&'a str], item: (usize, &'a String)) {
        if let Some((&first, rest)) = parts.split_first() {
            self.children.entry(first).or_default().insert(rest, item);
        } else {
            self.items.push(item);
        }
    }

    fn count(&self) -> usize {
        self.items.len() + self.children.values().map(Self::count).sum::<usize>()
    }

    fn has_selected(&self, sel: Option<usize>) -> bool {
        let Some(s) = sel else { return false };
        self.items.iter().any(|(i, _)| *i == s)
            || self.children.values().any(|c| c.has_selected(sel))
    }

    #[allow(clippy::too_many_arguments)]
    fn render(
        &self,
        ui: &mut egui::Ui,
        catalog: &CacheCatalog,
        speaker: &str,
        id_prefix: &str,
        selected_idx: Option<usize>,
        searching: bool,
        busy: bool,
        limit: usize,
        skip_header: bool,
        clicked: &mut Option<usize>,
    ) {
        for (name, child) in &self.children {
            // Compress single-child folder chains (e.g. Nightwave -> SeasonThreeGlassmaker).
            let mut label = (*name).to_string();
            let mut node = child;
            while node.items.is_empty() && node.children.len() == 1 {
                let (next_name, next_node) = node.children.iter().next().unwrap();
                label.push('/');
                label.push_str(next_name);
                node = next_node;
            }
            let next_id = format!("{id_prefix}/{label}");
            if skip_header {
                node.render(
                    ui,
                    catalog,
                    speaker,
                    &next_id,
                    selected_idx,
                    searching,
                    busy,
                    limit,
                    false,
                    clicked,
                );
            } else {
                let cnt = node.count();
                let sel = node.has_selected(selected_idx);
                let hdr = RichText::new(format!("{label} ({cnt})"))
                    .size(10.5)
                    .color(if sel { ACCENT } else { Color32::from_rgb(160, 175, 200) });
                egui::CollapsingHeader::new(hdr)
                    .id_salt(("dlg_dir", speaker, &next_id))
                    .default_open(searching && self.children.len() <= 6)
                    .show(ui, |ui| {
                        node.render(
                            ui,
                            catalog,
                            speaker,
                            &next_id,
                            selected_idx,
                            searching,
                            busy,
                            limit,
                            false,
                            clicked,
                        );
                    });
            }
        }
        for (idx, text) in self.items.iter().take(limit) {
            let d = &catalog.dialogs[*idx];
            let selected = selected_idx == Some(*idx);
            let bg = if selected { ACCENT_BG } else { BG_CARD };
            let border = if selected { ACCENT } else { BORDER_SUBTLE };
            let resp = egui::Frame::none()
                .fill(bg)
                .stroke(Stroke::new(1.0_f32, border))
                .rounding(Rounding::same(5.0))
                .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::Label::new(
                            RichText::new(*text)
                                .size(11.0)
                                .color(if selected { ACCENT } else { TEXT_PRIMARY }),
                        )
                        .wrap(),
                    );
                })
                .response
                .interact(Sense::click())
                .on_hover_text(if d.portrait_path.is_empty() {
                    format!("{}\nAudio: {}\nKey: {}", d.path, d.sound_wav, d.subtitle_key)
                } else {
                    format!(
                        "{}\nAudio: {}\nKey: {}\nPortrait: {}",
                        d.path, d.sound_wav, d.subtitle_key, d.portrait_path
                    )
                });
            if resp.clicked() && !busy {
                *clicked = Some(*idx);
            }
            ui.add_space(2.0);
        }
        if self.items.len() > limit {
            ui.label(
                RichText::new(format!(
                    "… +{} more (use search to narrow)",
                    self.items.len() - limit
                ))
                .size(10.0)
                .color(TEXT_MUTED),
            );
        }
    }
}
