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
mod winfs;

fn main() -> eframe::Result<()> {
    // `--pos x,y` / `--size w,h`: open where the previous window was (deploy script passes them).
    let args: Vec<String> = std::env::args().collect();
    let pair = |name: &str| -> Option<(f32, f32)> {
        let v = args.iter().position(|a| a == name).and_then(|i| args.get(i + 1))?;
        let (a, b) = v.split_once(',')?;
        Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
    };
    let mut vp = eframe::egui::ViewportBuilder::default()
        .with_inner_size([1360.0, 800.0])
        .with_min_inner_size([760.0, 480.0])
        .with_title("BongChzzk")
        .with_decorations(false)
        .with_icon(eframe::egui::IconData { rgba: tray::icon_rgba(64), width: 64, height: 64 });
    if let Some((w, h)) = pair("--size") {
        vp = vp.with_inner_size([w.max(760.0), h.max(480.0)]);
    }
    if let Some((x, y)) = pair("--pos") {
        vp = vp.with_position([x, y]);
    }
    if args.iter().any(|a| a == "--maximized") {
        vp = vp.with_maximized(true);
    }
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: vp,
        ..Default::default()
    };
    eframe::run_native(
        "BongChzzk",
        options,
        Box::new(|cc| {
            if let Some(rs) = cc.wgpu_render_state.as_ref() {
                player::Player::install_wgpu(rs);
            }
            winfs::set_main(cc);
            Ok(Box::new(ui::App::new(cc)))
        }),
    )
}
