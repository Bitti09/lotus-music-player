use eframe::egui::{self, Color32, Pos2, Rect, Rounding, Sense, Stroke, Vec2};

// Palette
pub(crate) const BG_APP: Color32 = Color32::from_rgb(13, 16, 22);
pub(crate) const BG_PANEL: Color32 = Color32::from_rgb(18, 22, 30);
pub(crate) const BG_CARD: Color32 = Color32::from_rgb(24, 29, 39);
pub(crate) const BG_CARD_DIM: Color32 = Color32::from_rgb(19, 23, 30);
pub(crate) const BORDER_SUBTLE: Color32 = Color32::from_rgb(38, 45, 58);
pub(crate) const TEXT_PRIMARY: Color32 = Color32::from_rgb(235, 240, 248);
pub(crate) const TEXT_MUTED: Color32 = Color32::from_rgb(135, 147, 166);
pub(crate) const ACCENT: Color32 = Color32::from_rgb(56, 189, 248);
pub(crate) const ACCENT_BG: Color32 = Color32::from_rgb(22, 54, 74);
pub(crate) const GREEN: Color32 = Color32::from_rgb(52, 211, 153);
pub(crate) const GREEN_BG: Color32 = Color32::from_rgb(18, 52, 42);
pub(crate) const RED: Color32 = Color32::from_rgb(248, 113, 113);
pub(crate) const RED_BG: Color32 = Color32::from_rgb(56, 24, 29);
pub(crate) const AMBER: Color32 = Color32::from_rgb(251, 191, 36);

pub(crate) const STEM_COLORS: [Color32; 8] = [
    Color32::from_rgb(56, 189, 248),  // cyan
    Color32::from_rgb(167, 139, 250), // violet
    Color32::from_rgb(52, 211, 153),  // emerald
    Color32::from_rgb(251, 191, 36),  // amber
    Color32::from_rgb(244, 114, 182), // pink
    Color32::from_rgb(96, 165, 250),  // blue
    Color32::from_rgb(251, 146, 60),  // orange
    Color32::from_rgb(45, 212, 191),  // teal
];

pub(crate) fn apply_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG_PANEL;
    visuals.panel_fill = BG_APP;
    visuals.faint_bg_color = BG_CARD_DIM;
    visuals.extreme_bg_color = Color32::from_rgb(10, 12, 16);
    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(31, 37, 49);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(42, 50, 66);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.active.bg_fill = ACCENT_BG;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.selection.bg_fill = ACCENT_BG;
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.widgets.inactive.rounding = Rounding::same(6.0);
    visuals.widgets.hovered.rounding = Rounding::same(6.0);
    visuals.widgets.active.rounding = Rounding::same(6.0);
    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    ctx.set_style(style);
}


pub(crate) fn fmt_time(secs: f32) -> String {
    let total = secs.max(0.0) as u32;
    format!("{}:{:02}", total / 60, total % 60)
}

/// Formats a Unix epoch timestamp (seconds) as `YYYY-MM-DD HH:MM UTC`.
pub(crate) fn fmt_unix_utc(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let hour = sod / 3600;
    let minute = (sod % 3600) / 60;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02} {hour:02}:{minute:02} UTC")
}

pub(crate) fn common_stem_prefix<'a>(stems: &'a [crate::loader::LoadedStem]) -> &'a str {
    let Some(first) = stems.first().map(|s| s.name.as_str()) else {
        return "";
    };
    if stems.len() == 1 {
        return "";
    }
    let mut prefix_len = first.len();
    for s in &stems[1..] {
        prefix_len = first
            .chars()
            .zip(s.name.chars())
            .take(prefix_len)
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum();
    }
    // Avoid stripping inside a stem name word if it doesn't shorten meaningfully.
    if prefix_len < 4 {
        ""
    } else {
        &first[..prefix_len]
    }
}

pub(crate) fn stem_display_name<'a>(prefix: &str, stem_name: &'a str) -> &'a str {
    let stripped = if !prefix.is_empty() {
        stem_name.strip_prefix(prefix).unwrap_or(stem_name)
    } else {
        stem_name
    }
    .trim_start_matches(['_', '-']);
    if stripped.is_empty() {
        stem_name
    } else {
        stripped
    }
}

pub(crate) fn stem_col_abbr(short: &str, fallback_idx: usize) -> String {
    let chars: Vec<char> = short.chars().collect();
    if chars.is_empty() {
        format!("S{fallback_idx}")
    } else if chars.len() <= 3 {
        short.to_string()
    } else {
        let last = *chars.last().unwrap();
        if last.is_ascii_digit() || (short.starts_with("Perc") && chars.len() == 5) {
            let prefix: String = chars[..2].iter().collect();
            format!("{prefix}{last}")
        } else {
            chars[..3].iter().collect()
        }
    }
}

pub(crate) fn friendly_start_pick(raw: &str) -> &str {
    match raw.trim() {
        "STPM_NO_REPEAT_UNTIL_LOOP" => "Shuffle start (no repeat per loop)",
        "STPM_RANDOM" => "Random start",
        "STPM_IN_ORDER" => "Sequential start",
        "STPM_BEGINNING" => "Start at beginning",
        other => other,
    }
}

// ── Vector icon widgets (zero missing Unicode glyphs) ─────────────────────────

pub(crate) fn icon_button(
    ui: &mut egui::Ui,
    size: Vec2,
    filled: bool,
    enabled: bool,
    tooltip: &str,
    draw_icon: impl FnOnce(&egui::Painter, Rect, Color32),
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let bg = if !enabled {
        Color32::from_rgb(24, 28, 36)
    } else if filled {
        if resp.hovered() {
            Color32::from_rgb(90, 205, 255)
        } else {
            ACCENT
        }
    } else if resp.hovered() {
        Color32::from_rgb(42, 50, 66)
    } else {
        Color32::from_rgb(30, 36, 48)
    };
    let fg = if !enabled {
        Color32::from_rgb(75, 84, 100)
    } else if filled {
        Color32::from_rgb(10, 14, 20)
    } else {
        TEXT_PRIMARY
    };

    let rounding = Rounding::same(size.y * 0.5);
    ui.painter().rect_filled(rect, rounding, bg);
    draw_icon(ui.painter(), rect, fg);
    resp.on_hover_text(tooltip)
}

pub(crate) fn draw_play(p: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let r = rect.height() * 0.23;
    p.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(c.x - r * 0.65, c.y - r),
            Pos2::new(c.x - r * 0.65, c.y + r),
            Pos2::new(c.x + r * 1.05, c.y),
        ],
        color,
        Stroke::NONE,
    ));
}

pub(crate) fn draw_pause(p: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let h = rect.height() * 0.42;
    let w = rect.width() * 0.13;
    let gap = w * 0.7;
    let r = Rounding::same(1.0);
    p.rect_filled(
        Rect::from_center_size(Pos2::new(c.x - gap - w * 0.5, c.y), Vec2::new(w, h)),
        r,
        color,
    );
    p.rect_filled(
        Rect::from_center_size(Pos2::new(c.x + gap + w * 0.5, c.y), Vec2::new(w, h)),
        r,
        color,
    );
}

pub(crate) fn draw_stop(p: &egui::Painter, rect: Rect, color: Color32) {
    let side = rect.height() * 0.34;
    p.rect_filled(
        Rect::from_center_size(rect.center(), Vec2::splat(side)),
        Rounding::same(2.0),
        color,
    );
}

pub(crate) fn draw_prev(p: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let r = rect.height() * 0.22;
    let bar = Rect::from_center_size(Pos2::new(c.x - r * 0.85, c.y), Vec2::new(2.5, r * 2.0));
    p.rect_filled(bar, Rounding::same(1.0), color);
    p.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(c.x + r * 0.9, c.y - r),
            Pos2::new(c.x + r * 0.9, c.y + r),
            Pos2::new(c.x - r * 0.55, c.y),
        ],
        color,
        Stroke::NONE,
    ));
}

pub(crate) fn draw_next(p: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let r = rect.height() * 0.22;
    let bar = Rect::from_center_size(Pos2::new(c.x + r * 0.85, c.y), Vec2::new(2.5, r * 2.0));
    p.rect_filled(bar, Rounding::same(1.0), color);
    p.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(c.x - r * 0.9, c.y - r),
            Pos2::new(c.x - r * 0.9, c.y + r),
            Pos2::new(c.x + r * 0.55, c.y),
        ],
        color,
        Stroke::NONE,
    ));
}

pub(crate) fn status_cell_pill(ui: &mut egui::Ui, on: bool, active_row: bool, enabled: bool) -> egui::Response {
    let size = Vec2::new(26.0, 20.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let (bg, fg, border) = if !enabled {
        let dim_fg = Color32::from_rgb(65, 72, 86);
        (
            Color32::from_rgb(20, 23, 29),
            dim_fg,
            Stroke::new(0.5_f32, Color32::from_rgb(38, 43, 52)),
        )
    } else if on {
        let bg = if active_row {
            Color32::from_rgb(24, 78, 60)
        } else {
            GREEN_BG
        };
        let fg = GREEN;
        let b = if active_row {
            Stroke::new(1.0_f32, fg)
        } else {
            Stroke::new(0.5_f32, Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), 80))
        };
        (bg, fg, b)
    } else {
        let bg = if active_row {
            Color32::from_rgb(76, 32, 38)
        } else {
            RED_BG
        };
        let fg = RED;
        let b = if active_row {
            Stroke::new(1.0_f32, fg)
        } else {
            Stroke::new(0.5_f32, Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), 80))
        };
        (bg, fg, b)
    };
    let p = ui.painter();
    p.rect_filled(rect, Rounding::same(5.0), bg);
    p.rect_stroke(rect, Rounding::same(5.0), border);

    let c = rect.center();
    let stroke = Stroke::new(2.0_f32, fg);
    if on {
        // Crisp checkmark
        p.line_segment([Pos2::new(c.x - 5.0, c.y + 0.5), Pos2::new(c.x - 1.5, c.y + 4.0)], stroke);
        p.line_segment([Pos2::new(c.x - 1.5, c.y + 4.0), Pos2::new(c.x + 5.5, c.y - 3.5)], stroke);
    } else {
        // Crisp X
        p.line_segment([Pos2::new(c.x - 4.0, c.y - 4.0), Pos2::new(c.x + 4.0, c.y + 4.0)], stroke);
        p.line_segment([Pos2::new(c.x + 4.0, c.y - 4.0), Pos2::new(c.x - 4.0, c.y + 4.0)], stroke);
    }
    resp
}

pub(crate) fn tab_pill(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    accent: Color32,
    tooltip: &str,
    draw_icon: fn(&egui::Painter, Rect, Color32),
) -> bool {
    let font = egui::FontId::proportional(10.5);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font.clone(), TEXT_PRIMARY);
    let icon_w = 12.0_f32;
    let pad_x = 7.0_f32;
    let gap = 4.0_f32;
    let total_w = pad_x * 2.0 + icon_w + gap + galley.size().x;
    let h = 21.0_f32;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(total_w, h), Sense::click());
    let bg = if active {
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 42)
    } else if resp.hovered() {
        Color32::from_rgb(38, 45, 58)
    } else {
        Color32::from_rgb(24, 29, 39)
    };
    let border = if active {
        accent
    } else if resp.hovered() {
        Color32::from_rgb(65, 76, 96)
    } else {
        BORDER_SUBTLE
    };
    let fg = if active { accent } else { TEXT_PRIMARY };
    let p = ui.painter();
    p.rect_filled(rect, Rounding::same(h * 0.5), bg);
    p.rect_stroke(rect, Rounding::same(h * 0.5), Stroke::new(1.0_f32, border));
    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + pad_x + icon_w * 0.5, rect.center().y),
        Vec2::splat(icon_w),
    );
    draw_icon(p, icon_rect, fg);
    let text_pos = Pos2::new(icon_rect.right() + gap, rect.center().y - galley.size().y * 0.5);
    p.galley(text_pos, galley, fg);
    resp.on_hover_text(tooltip).clicked()
}

pub(crate) fn draw_tab_music(p: &egui::Painter, r: Rect, c: Color32) {
    let w = 2.0_f32;
    let base = r.bottom() - 1.5;
    p.rect_filled(Rect::from_min_max(Pos2::new(r.left() + 1.0, base - 5.0), Pos2::new(r.left() + 1.0 + w, base)), Rounding::same(1.0), c);
    p.rect_filled(Rect::from_min_max(Pos2::new(r.center().x - w * 0.5, base - 9.0), Pos2::new(r.center().x + w * 0.5, base)), Rounding::same(1.0), c);
    p.rect_filled(Rect::from_min_max(Pos2::new(r.right() - 1.0 - w, base - 6.5), Pos2::new(r.right() - 1.0, base)), Rounding::same(1.0), c);
}

pub(crate) fn draw_tab_video(p: &egui::Painter, r: Rect, c: Color32) {
    let box_r = r.shrink2(Vec2::new(0.5, 1.5));
    p.rect_stroke(box_r, Rounding::same(2.0), Stroke::new(1.2_f32, c));
    let cx = box_r.center().x;
    let cy = box_r.center().y;
    p.add(egui::Shape::convex_polygon(
        vec![Pos2::new(cx - 1.8, cy - 2.6), Pos2::new(cx - 1.8, cy + 2.6), Pos2::new(cx + 2.6, cy)],
        c,
        Stroke::NONE,
    ));
}

pub(crate) fn draw_tab_dialog(p: &egui::Painter, r: Rect, c: Color32) {
    let bub = Rect::from_min_max(Pos2::new(r.left() + 1.0, r.top() + 1.5), Pos2::new(r.right() - 1.0, r.bottom() - 3.5));
    p.rect_stroke(bub, Rounding::same(2.5), Stroke::new(1.2_f32, c));
    p.line_segment([Pos2::new(bub.left() + 2.5, bub.bottom()), Pos2::new(bub.left() + 1.5, r.bottom() - 1.0)], Stroke::new(1.2_f32, c));
    p.line_segment([Pos2::new(bub.left() + 4.8, bub.bottom()), Pos2::new(bub.left() + 1.5, r.bottom() - 1.0)], Stroke::new(1.2_f32, c));
}

pub(crate) fn draw_tab_mix(p: &egui::Painter, r: Rect, c: Color32) {
    let cy = r.center().y;
    p.circle_stroke(Pos2::new(r.center().x - 2.4, cy), 3.3, Stroke::new(1.2_f32, c));
    p.circle_stroke(Pos2::new(r.center().x + 2.4, cy), 3.3, Stroke::new(1.2_f32, c));
}

pub(crate) fn draw_meter_bar(ui: &mut egui::Ui, value: f32, width: f32, height: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let p = ui.painter();
    let r = Rounding::same(height * 0.5);
    p.rect_filled(rect, r, Color32::from_rgb(15, 18, 24));
    let frac = value.clamp(0.0, 1.0);
    if frac > 0.005 {
        let fill = Rect::from_min_size(rect.min, Vec2::new((rect.width() * frac).max(height), height));
        p.rect_filled(fill, r, color);
    }
}
