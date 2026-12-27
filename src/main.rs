#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio;
mod config;
mod ee_parse;
mod game;
mod languages;
mod loader;
mod playback;
mod portrait;
mod related;
mod stem_cache;
#[cfg(has_export)]
mod suite_export;
mod theme;
mod ui_center;
#[cfg(has_export)]
mod ui_export;
mod ui_graphics;
mod ui_library;
mod ui_settings;
mod ui_states;
mod video;

use eframe::egui;

use crate::app::{LibraryTab, MusicPlayerApp};
use crate::theme::apply_theme;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_title("Lotus Media Player")
            .with_inner_size([1360.0, 820.0])
            .with_min_inner_size([960.0, 620.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Lotus Media Player",
        options,
        Box::new(|cc| {
            apply_theme(&cc.egui_ctx);
            Ok(Box::new(MusicPlayerApp::new()))
        }),
    )
}

impl eframe::App for MusicPlayerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.last_egui_ctx = Some(ctx.clone());
        self.poll_worker();
        self.tick_simulator();
        self.tick_pool_cycle();
        self.handle_shortcuts(ctx);

        let mut toggle_fs = false;
        ctx.input(|i| {
            if i.key_pressed(egui::Key::F11) {
                toggle_fs = true;
            }
            if i.key_pressed(egui::Key::Escape) && self.video_fullscreen {
                toggle_fs = true;
            }
        });
        if toggle_fs && self.library_tab == LibraryTab::Videos {
            self.video_fullscreen = !self.video_fullscreen;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.video_fullscreen));
        }

        let video_active = self.library_tab == LibraryTab::Videos && self.video_player.is_some();
        ctx.request_repaint_after(std::time::Duration::from_millis(if self.is_busy() || video_active {
            16
        } else {
            33
        }));

        self.render_top_bar(ctx);
        self.render_transport_bar(ctx);
        self.render_library_panel(ctx);
        self.render_states_panel(ctx);
        self.render_center_panel(ctx);
        self.render_settings_window(ctx);
        #[cfg(has_export)]
        self.render_suite_export_window(ctx);
    }
}
