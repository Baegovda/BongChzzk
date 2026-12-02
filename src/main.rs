#![allow(dead_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod api;
mod chat;
mod features;
mod login;
mod player;
mod ui;
mod tray;
mod notify;
mod watcher;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1360.0, 800.0])
            .with_min_inner_size([760.0, 480.0])
            .with_title("BongChzzk"),
        ..Default::default()
    };
    eframe::run_native(
        "BongChzzk",
        options,
        Box::new(|cc| {
            if let Some(rs) = cc.wgpu_render_state.as_ref() {
                player::Player::install_wgpu(rs);
            }
            Ok(Box::new(ui::App::new(cc)))
        }),
    )
}
