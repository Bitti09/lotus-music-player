use std::time::Instant;

use eframe::egui::{self, Color32, RichText, Rounding, Sense, Stroke, Vec2};

use crate::app::{FadeMode, LibraryTab, MusicPlayerApp, PoolCycleMode};
use crate::theme::*;

impl MusicPlayerApp {
    pub(crate) fn render_states_panel(&mut self, ctx: &egui::Context) {
        // ── Right Mix & States Panel (Audio mode: music & mix tabs) ─────────────
        if self.app_mode == crate::app::AppMode::Audio
            && matches!(self.library_tab, LibraryTab::Music | LibraryTab::Mix)
        {
        egui::SidePanel::right("states")
            .resizable(true)
            .default_width(360.0)
            .min_width(300.0)
            .frame(
                egui::Frame::none()
                    .fill(BG_PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(12.0, 12.0)),
            )
            .show(ctx, |ui| {
                ui.label(RichText::new("MIX & STATES").size(11.0).strong().color(TEXT_MUTED));
                ui.add_space(6.0);

                let Some(track) = self.active_track.clone() else {
                    ui.label(RichText::new("No track loaded.").color(TEXT_MUTED));
                    return;
                };

                egui::ScrollArea::vertical()
                    .id_salt("states_panel_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // Active summary card
                        let active_branch_name = self
                            .active_state_idx
                            .and_then(|si| track.sequencer.as_ref()?.queries.get(si))
                            .map(|q| q.preset_name.as_str())
                            .unwrap_or("Manual preset");
                        let active_preset_str = self
                            .active_preset_idx
                            .map(|p| format!("P{p}"))
                            .unwrap_or_else(|| "—".to_string());
                        let stem_prefix = common_stem_prefix(&track.stems);
                        let on_stems: Vec<&str> = self
                            .active_preset_idx
                            .and_then(|pi| track.multi_track.fader_presets.get(pi))
                            .map(|preset| {
                                track
                                    .stems
                                    .iter()
                                    .enumerate()
                                    .filter(|(i, _)| {
                                        preset.volumes.get(*i).copied().unwrap_or(0.0) > 0.01
                                    })
                                    .map(|(_, s)| stem_display_name(stem_prefix, &s.name))
                                    .collect()
                            })
                            .unwrap_or_default();

                        egui::Frame::none()
                            .fill(BG_CARD)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(12.0, 10.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(active_branch_name).size(15.0).strong());
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(&active_preset_str)
                                                    .size(12.0)
                                                    .strong()
                                                    .color(ACCENT),
                                            );
                                        },
                                    );
                                });
                                ui.label(
                                    RichText::new(if on_stems.is_empty() {
                                        "No stems active".to_string()
                                    } else {
                                        format!("Playing: {}", on_stems.join(" · "))
                                    })
                                    .size(11.5)
                                    .color(TEXT_MUTED),
                                );
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 3.0);
                                    ui.spacing_mut().button_padding = Vec2::new(6.0, 2.0);
                                    ui.label(RichText::new("Fade:").size(11.0).color(TEXT_MUTED));
                                    ui.selectable_value(&mut self.fade_mode, FadeMode::Instant, RichText::new("Instant").size(11.0));
                                    ui.selectable_value(&mut self.fade_mode, FadeMode::Fast, RichText::new("1.5s").size(11.0));
                                    ui.selectable_value(&mut self.fade_mode, FadeMode::Game, RichText::new("Game").size(11.0));

                                    ui.add_space(4.0);
                                    ui.label(RichText::new("·").size(11.0).color(BORDER_SUBTLE));
                                    ui.add_space(4.0);

                                    ui.label(RichText::new("Pool:").size(11.0).color(TEXT_MUTED));
                                    let mut mode_changed = false;
                                    mode_changed |= ui
                                        .selectable_value(&mut self.pool_cycle_mode, PoolCycleMode::Off, RichText::new("Off").size(11.0))
                                        .changed();
                                    mode_changed |= ui
                                        .selectable_value(&mut self.pool_cycle_mode, PoolCycleMode::GameRules, RichText::new("Game").size(11.0))
                                        .on_hover_text("Cycles only when RandomizedFaderPreset=1, using RandomizeFaderTime")
                                        .changed();
                                    mode_changed |= ui
                                        .selectable_value(&mut self.pool_cycle_mode, PoolCycleMode::ForceSequential, RichText::new("Force").size(11.0))
                                        .on_hover_text("Cycles through the active state's preset pool even if RandomizedFaderPreset=0")
                                        .changed();
                                    if mode_changed {
                                        self.schedule_next_pool_switch();
                                    }
                                });
                                if let Some(due) = self.pool_next_switch_at {
                                    let left = due.saturating_duration_since(Instant::now()).as_secs();
                                    ui.label(
                                        RichText::new(format!("Next pool preset in {left}s"))
                                            .size(11.0)
                                            .color(ACCENT),
                                    );
                                }
                            });

                        ui.add_space(12.0);

                        if let Some(ref seq) = track.sequencer {
                            ui.label(
                                RichText::new("GAME STATES  (from Packages.bin · click to restart at 0:00)")
                                    .size(10.5)
                                    .strong()
                                    .color(TEXT_MUTED),
                            );
                            ui.add_space(4.0);

                            let mut next_state: Option<(usize, Option<usize>)> = None;

                            // Group states by their target MultiTrackMusic set (in first-seen order).
                            let mut mtm_groups: Vec<(String, Vec<&crate::ee_parse::MusicQuery>)> = Vec::new();
                            for q in &seq.queries {
                                let resolved = crate::loader::CacheCatalog::resolve_mtm_path(&seq.path, &q.multi_track_music);
                                if let Some((_, list)) = mtm_groups.iter_mut().find(|(k, _)| k == &resolved) {
                                    list.push(q);
                                } else {
                                    mtm_groups.push((resolved, vec![q]));
                                }
                            }
                            let multi_set = mtm_groups.len() > 1;

                            for (mtm_path, group_queries) in mtm_groups {
                                let is_loaded_set = mtm_path == track.multi_track.path;
                                let set_short = mtm_path
                                    .rsplit('/')
                                    .next()
                                    .unwrap_or(&mtm_path)
                                    .strip_suffix("MultiTrackMusic")
                                    .unwrap_or_else(|| mtm_path.rsplit('/').next().unwrap_or(&mtm_path));

                                let render_group = |ui: &mut egui::Ui, next_state: &mut Option<(usize, Option<usize>)>| {
                                    if multi_set {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(set_short)
                                                    .size(11.0)
                                                    .strong()
                                                    .color(if is_loaded_set { ACCENT } else { AMBER }),
                                            );
                                            ui.label(
                                                RichText::new(if is_loaded_set {
                                                    "· loaded"
                                                } else {
                                                    "· switches track"
                                                })
                                                .size(10.0)
                                                .color(TEXT_MUTED),
                                            );
                                        });
                                        ui.add_space(2.0);
                                    }
                                    for q in group_queries {
                                let is_active = self.active_state_idx == Some(q.index);
                                let bg = if is_active { ACCENT_BG } else { BG_CARD };
                                let border = if is_active { ACCENT } else { BORDER_SUBTLE };
                                let mix_effect_detail = if q.mix_effect.is_empty() {
                                    "—".to_string()
                                } else if let Some(info) = self
                                    .catalog
                                    .as_ref()
                                    .and_then(|c| c.mix_effects.get(&q.mix_effect))
                                {
                                    if info.summary.is_empty() {
                                        q.mix_effect.clone()
                                    } else {
                                        format!("{}\n  ({})", q.mix_effect, info.summary)
                                    }
                                } else {
                                    q.mix_effect.clone()
                                };
                                let tooltip = format!(
                                    "State {}: {}\nPresets: {:?}\nRandomizedFaderPreset: {} ({}..={}s)\nValidTimeInState: {:.0}..={:.0}s\nIntensity: {}..={} | ChanceToPlay: {:.0}%\nAlertedAgents: {}..={} | Targeting: {}..={}\nNearbyAgents: {}..={}\nMixEffect: {}\nMinReevalDelay: {:.1}s | MinTimePostStateFail: {:.1}s",
                                    q.index,
                                    q.preset_name,
                                    q.fader_presets,
                                    q.randomized_fader_preset,
                                    q.randomize_fader_time.0,
                                    q.randomize_fader_time.1,
                                    q.valid_time_in_state.0,
                                    q.valid_time_in_state.1,
                                    q.intensity.0,
                                    q.intensity.1,
                                    q.chance_to_play * 100.0,
                                    q.alerted_agents.0,
                                    q.alerted_agents.1,
                                    q.locally_targeting_agents.0,
                                    q.locally_targeting_agents.1,
                                    q.nearby_agents.0,
                                    q.nearby_agents.1,
                                    mix_effect_detail,
                                    q.min_reeval_delay,
                                    q.min_time_post_state_fail,
                                );

                                let mut badge = if q.alerted_agents.0 > 0 {
                                    format!(">={}", q.alerted_agents.0)
                                } else if q.locally_targeting_agents.0 > 0 {
                                    format!("tgt>={}", q.locally_targeting_agents.0)
                                } else {
                                    ">=0".to_string()
                                };
                                for gc in &q.game_conditions {
                                    badge.push_str(&format!(" · {}", gc.short_label()));
                                }
                                for vl in &q.variable_links {
                                    if vl.var.eq_ignore_ascii_case("RTV_DISTANCE_TO_ENEMY") {
                                        badge.push_str(&format!(" · d→T{}", vl.fader_track));
                                    }
                                }

                                let mut chip_clicked = None;
                                let frame_resp = egui::Frame::none()
                                    .fill(bg)
                                    .stroke(Stroke::new(1.0_f32, border))
                                    .rounding(Rounding::same(6.0))
                                    .inner_margin(egui::Margin::symmetric(10.0, 5.5))
                                    .show(ui, |ui| {
                                        let avail_w = ui.available_width();
                                        ui.set_width(avail_w);

                                        let body_font = egui::TextStyle::Body.resolve(ui.style());
                                        let badge_font = egui::FontId::proportional(11.0);
                                        let chip_font = egui::FontId::monospace(10.5);
                                        let (name_w, badge_w, chips_w) = ui.fonts(|f| {
                                            let nw = f
                                                .layout_no_wrap(q.preset_name.clone(), body_font.clone(), TEXT_PRIMARY)
                                                .size()
                                                .x;
                                            let bw = f
                                                .layout_no_wrap(badge.clone(), badge_font.clone(), TEXT_MUTED)
                                                .size()
                                                .x;
                                            let mut cw = 0.0_f32;
                                            for (i, p_idx) in q.fader_presets.iter().enumerate() {
                                                let tw = f
                                                    .layout_no_wrap(format!("P{p_idx}"), chip_font.clone(), TEXT_PRIMARY)
                                                    .size()
                                                    .x;
                                                let btn_w = (tw + 12.0).max(28.0);
                                                cw += btn_w;
                                                if i > 0 {
                                                    cw += 4.0;
                                                }
                                            }
                                            (nw, bw, cw)
                                        });
                                        let fits_one_line = q.fader_presets.is_empty()
                                            || (name_w + 12.0 + chips_w + 10.0 + badge_w <= avail_w);

                                        let make_chip = |p_idx: usize| {
                                            let chip_active = is_active && self.active_preset_idx == Some(p_idx);
                                            egui::Button::new(
                                                RichText::new(format!("P{p_idx}"))
                                                    .monospace()
                                                    .size(10.5)
                                                    .strong()
                                                    .color(if chip_active {
                                                        Color32::from_rgb(10, 14, 20)
                                                    } else {
                                                        TEXT_PRIMARY
                                                    }),
                                            )
                                            .fill(if chip_active {
                                                ACCENT
                                            } else {
                                                Color32::from_rgb(31, 37, 49)
                                            })
                                            .min_size(Vec2::new(28.0, 18.0))
                                        };

                                        if fits_one_line {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(&q.preset_name)
                                                        .strong()
                                                        .color(if is_active { ACCENT } else { TEXT_PRIMARY }),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        ui.spacing_mut().item_spacing.x = 4.0;
                                                        ui.label(
                                                            RichText::new(&badge)
                                                                .size(11.0)
                                                                .color(TEXT_MUTED),
                                                        );
                                                        ui.add_space(6.0);
                                                        for &p_idx in q.fader_presets.iter().rev() {
                                                            if ui.add(make_chip(p_idx)).clicked() {
                                                                chip_clicked = Some(p_idx);
                                                            }
                                                        }
                                                    },
                                                );
                                            });
                                        } else {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(&q.preset_name)
                                                        .strong()
                                                        .color(if is_active { ACCENT } else { TEXT_PRIMARY }),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        ui.label(
                                                            RichText::new(&badge)
                                                                .size(11.0)
                                                                .color(TEXT_MUTED),
                                                        );
                                                    },
                                                );
                                            });
                                            ui.add_space(3.0);
                                            ui.horizontal_wrapped(|ui| {
                                                ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                                                for &p_idx in &q.fader_presets {
                                                    if ui.add(make_chip(p_idx)).clicked() {
                                                        chip_clicked = Some(p_idx);
                                                    }
                                                }
                                            });
                                        }
                                    })
                                    .response
                                    .interact(Sense::click())
                                    .on_hover_text(tooltip);

                                if let Some(p_idx) = chip_clicked {
                                    *next_state = Some((q.index, Some(p_idx)));
                                } else if frame_resp.clicked() {
                                    *next_state = Some((q.index, None));
                                }
                                    }
                                };

                                if multi_set {
                                    let grp_border = if is_loaded_set {
                                        Color32::from_rgb(38, 92, 122)
                                    } else {
                                        BORDER_SUBTLE
                                    };
                                    egui::Frame::none()
                                        .fill(Color32::from_rgb(16, 20, 27))
                                        .stroke(Stroke::new(1.0_f32, grp_border))
                                        .rounding(Rounding::same(8.0))
                                        .inner_margin(egui::Margin::symmetric(7.0, 6.0))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            render_group(ui, &mut next_state);
                                        });
                                    ui.add_space(6.0);
                                } else {
                                    render_group(ui, &mut next_state);
                                }
                            }
                            if let Some((si, p_override)) = next_state {
                                self.sim_enabled = false;
                                self.switch_state(si, p_override, true);
                            }

                            ui.add_space(12.0);
                        }

                        // Vector Preset Matrix (real checkmarks & X pills)
                        ui.label(
                            RichText::new("STEM MIX PRESETS  (click restarts at 0:00)")
                                .size(10.5)
                                .strong()
                                .color(TEXT_MUTED),
                        );
                        ui.add_space(4.0);

                        let short_cols: Vec<String> = track
                            .stems
                            .iter()
                            .enumerate()
                            .map(|(i, s)| stem_col_abbr(stem_display_name(stem_prefix, &s.name), i))
                            .collect();

                        let state_pool: Option<&[usize]> = self
                            .active_state_idx
                            .and_then(|si| track.sequencer.as_ref()?.queries.get(si))
                            .map(|q| q.fader_presets.as_slice());

                        let all_used_presets: Option<std::collections::BTreeSet<usize>> = track
                            .sequencer
                            .as_ref()
                            .map(|seq| {
                                let mut set = std::collections::BTreeSet::new();
                                for q in &seq.queries {
                                    for &p in &q.fader_presets {
                                        set.insert(p);
                                    }
                                }
                                set
                            });

                        let used_indices: Vec<usize> = (0..track.multi_track.fader_presets.len())
                            .filter(|pi| all_used_presets.as_ref().is_none_or(|s| s.contains(pi)))
                            .collect();
                        let unused_indices: Vec<usize> = (0..track.multi_track.fader_presets.len())
                            .filter(|pi| all_used_presets.as_ref().is_some_and(|s| !s.contains(pi)))
                            .collect();

                        let mut next_preset = None;
                        let render_preset_table =
                            |ui: &mut egui::Ui,
                             id_salt: &str,
                             indices: &[usize],
                             restrict_pool: Option<&[usize]>,
                             active_preset_idx: Option<usize>,
                             next_preset: &mut Option<usize>| {
                                egui::Frame::none()
                                    .fill(BG_CARD)
                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                    .rounding(Rounding::same(8.0))
                                    .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                                    .show(ui, |ui| {
                                        egui::ScrollArea::horizontal()
                                            .id_salt(id_salt)
                                            .show(ui, |ui| {
                                                egui::Grid::new(format!("{id_salt}_grid"))
                                                    .spacing([8.0, 6.0])
                                                    .show(ui, |ui| {
                                                        ui.label(RichText::new("").size(11.0));
                                                        for (ci, col) in short_cols.iter().enumerate() {
                                                            ui.label(
                                                                RichText::new(col)
                                                                    .size(11.0)
                                                                    .strong()
                                                                    .color(STEM_COLORS[ci % STEM_COLORS.len()]),
                                                            );
                                                        }
                                                        ui.label(
                                                            RichText::new("Fade")
                                                                .size(11.0)
                                                                .color(TEXT_MUTED),
                                                        );
                                                        ui.end_row();

                                                        for &pi in indices {
                                                            let preset = &track.multi_track.fader_presets[pi];
                                                            let allowed = restrict_pool
                                                                .is_none_or(|pool| pool.contains(&pi));
                                                            let active = active_preset_idx == Some(pi);
                                                            let fade_tip = if allowed {
                                                                format!(
                                                                    "Original game fade: {:.0}s {}",
                                                                    preset.transition_in_time,
                                                                    preset.fade_type.label()
                                                                )
                                                            } else {
                                                                "Not used by the selected Game State".to_string()
                                                            };
                                                            let label_color = if !allowed {
                                                                Color32::from_rgb(72, 80, 94)
                                                            } else if active {
                                                                ACCENT
                                                            } else {
                                                                TEXT_PRIMARY
                                                            };
                                                            if ui
                                                                .add_enabled(
                                                                    allowed,
                                                                    egui::SelectableLabel::new(
                                                                        active,
                                                                        RichText::new(format!("P{pi}"))
                                                                            .monospace()
                                                                            .strong()
                                                                            .color(label_color),
                                                                    ),
                                                                )
                                                                .on_hover_text(&fade_tip)
                                                                .clicked()
                                                            {
                                                                *next_preset = Some(pi);
                                                            }
                                                            for i in 0..track.stems.len() {
                                                                let on = preset
                                                                    .volumes
                                                                    .get(i)
                                                                    .copied()
                                                                    .unwrap_or(0.0)
                                                                    > 0.01;
                                                                if status_cell_pill(ui, on, active, allowed)
                                                                    .on_hover_text(&fade_tip)
                                                                    .clicked()
                                                                {
                                                                    *next_preset = Some(pi);
                                                                }
                                                            }
                                                            ui.label(
                                                                RichText::new(format!(
                                                                    "{:.0}s",
                                                                    preset.transition_in_time
                                                                ))
                                                                .monospace()
                                                                .size(11.0)
                                                                .color(if allowed {
                                                                    TEXT_MUTED
                                                                } else {
                                                                    Color32::from_rgb(60, 66, 78)
                                                                }),
                                                            )
                                                            .on_hover_text(&fade_tip);
                                                            ui.end_row();
                                                        }
                                                    });
                                            });
                                    });
                            };

                        render_preset_table(
                            ui,
                            "preset_matrix_hscroll",
                            &used_indices,
                            state_pool,
                            self.active_preset_idx,
                            &mut next_preset,
                        );

                        if !unused_indices.is_empty() {
                            ui.add_space(10.0);
                            ui.collapsing(
                                RichText::new(format!(
                                    "UNUSED PRESETS ({})  (not referenced by any Game State)",
                                    unused_indices.len()
                                ))
                                .size(10.5)
                                .strong()
                                .color(AMBER),
                                |ui| {
                                    render_preset_table(
                                        ui,
                                        "unused_preset_matrix_hscroll",
                                        &unused_indices,
                                        None,
                                        self.active_preset_idx,
                                        &mut next_preset,
                                    );
                                },
                            );
                        }
                        if let Some(pi) = next_preset {
                            self.switch_preset(pi);
                        }

                        if let Some(ref seq) = track.sequencer {
                            ui.add_space(10.0);
                            let game_name = self
                                .catalog
                                .as_ref()
                                .map(|c| c.game.label())
                                .unwrap_or("Game");
                            ui.collapsing(format!("Auto-Simulator ({game_name} rules)"), |ui| {
                                ui.checkbox(&mut self.sim_enabled, "Enable auto-switching");
                                ui.add(
                                    egui::Slider::new(&mut self.sim_alerted, 0..=100)
                                        .text("AlertedAgents"),
                                );
                                let dist_min = seq.distance_to_enemy_limits.0;
                                let dist_max = seq.distance_to_enemy_limits.1.max(dist_min + 1);
                                ui.add(
                                    egui::Slider::new(&mut self.sim_distance, dist_min..=dist_max)
                                        .text("Distance (m)"),
                                );
                                ui.add(
                                    egui::Slider::new(&mut self.sim_intensity, 0..=100)
                                        .text("Intensity"),
                                );
                            });
                            ui.collapsing("Sequencer details", |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("Path: {}", seq.path))
                                            .size(11.0)
                                            .color(TEXT_MUTED),
                                    )
                                    .wrap(),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("Parent: {}", seq.parent))
                                            .size(11.0)
                                            .color(TEXT_MUTED),
                                    )
                                    .wrap(),
                                );
                                if !seq.subtitle_priority.is_empty() {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!("SubtitlePriority: {}", seq.subtitle_priority))
                                                .size(11.0)
                                                .color(TEXT_MUTED),
                                        )
                                        .wrap(),
                                    );
                                }
                                if let Some(lvls) = self
                                    .catalog
                                    .as_ref()
                                    .and_then(|c| c.level_refs.get(&seq.path))
                                {
                                    ui.add_space(4.0);
                                    ui.label(RichText::new("Used in Levels:").size(11.0).strong());
                                    for lvl in lvls {
                                        let label = self
                                            .languages
                                            .as_ref()
                                            .map(|l| l.friendly_level_name(lvl))
                                            .unwrap_or_else(|| lvl.clone());
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(format!("• {label}"))
                                                    .size(10.5)
                                                    .color(ACCENT),
                                            )
                                            .wrap(),
                                        );
                                    }
                                }
                            });
                        }
                    });
            });
        }
    }
}
