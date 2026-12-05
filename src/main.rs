#![allow(dead_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod api;
mod chat;
mod features;
mod login;
mod player;
mod ui;
mod notify;
mod watcher;
mod winfs;
mod icon_px;
mod install;
mod timing;

fn main() -> eframe::Result<()> {
    // `--pos x,y` / `--size w,h`: open where the previous window was (deploy script passes them).
    timing::start();
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--uninstall") {
        install::uninstall();
        return Ok(());
    }
    // Installed-apps entry + Start menu / desktop shortcuts (first run of this exe path)
    std::thread::spawn(install::ensure_registered);
    let autostart = args.iter().any(|a| a == "--autostart");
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
        .with_icon(eframe::egui::IconData { rgba: icon_px::icon_rgba(64), width: 64, height: 64 });
    if let Some((w, h)) = pair("--size") {
        vp = vp.with_inner_size([w.max(760.0), h.max(480.0)]);
    }
    if let Some((x, y)) = pair("--pos") {
        vp = vp.with_position([x, y]);
    }
    if args.iter().any(|a| a == "--maximized") {
        vp = vp.with_maximized(true);
    }
    // DirectX 12 only: skipping the Vulkan/GL adapter search makes startup faster.
    let mut wgpu_options = eframe::egui_wgpu::WgpuConfiguration::default();
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(c) = &mut wgpu_options.wgpu_setup {
        c.instance_descriptor.backends = eframe::wgpu::Backends::DX12;
    }
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: vp,
        wgpu_options,
        ..Default::default()
    };
    eframe::run_native(
        "BongChzzk",
        options,
        Box::new(move |cc| {
            if let Some(rs) = cc.wgpu_render_state.as_ref() {
                player::Player::install_wgpu(rs);
            }
            timing::mark("window + gpu ready");
            winfs::set_main(cc);
            if autostart {
                // started with Windows: stay out of the way (taskbar/tray), open on click
                cc.egui_ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Minimized(true));
            }
            let app = ui::App::new(cc);
            timing::mark("app ready");
            Ok(Box::new(app))
        }),
    )
}
