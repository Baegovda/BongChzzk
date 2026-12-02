//! cargo run --release --example play -- <channelId> [--sw] [--quality 720p] [--seconds N]
//! Resolves the channel's live stream via live-detail and plays it in an eframe window.
//! Stats are printed every second (BONGCHZZK_PLAYER_LOG is set automatically).

#[path = "../src/player/mod.rs"]
#[allow(unused)]
mod player;

use eframe::egui;
use player::{Player, PlayerState};
use std::time::{Duration, Instant};

fn resolve(channel: &str) -> Result<String, String> {
    let url = format!("https://api.chzzk.naver.com/service/v3/channels/{channel}/live-detail");
    let body = ureq::get(&url)
        .header("User-Agent", "Mozilla/5.0")
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let pj = v["content"]["livePlaybackJson"].as_str().ok_or("not live (no livePlaybackJson)")?;
    let p: serde_json::Value = serde_json::from_str(pj).map_err(|e| e.to_string())?;
    p["media"][0]["path"].as_str().map(|s| s.to_string()).ok_or_else(|| "no media path".into())
}

struct App {
    player: Player,
    channel: String,
    started: Instant,
    seconds: Option<u64>,
    last_status: Instant,
    /// --switch SECS:QUALITY (test quality switching without clicking)
    switch: Option<(u64, String)>,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if let Some(s) = self.seconds {
            if self.started.elapsed() > Duration::from_secs(s) {
                eprintln!("[play] time limit reached, closing");
                self.player.stop();
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if let Some((t, q)) = self.switch.clone() {
            if self.started.elapsed() > Duration::from_secs(t) {
                eprintln!("[play] switching quality to {q}");
                self.player.set_quality(if q == "auto" { None } else { Some(q) });
                self.switch = None;
            }
        }
        if self.player.needs_refresh() && self.last_status.elapsed() > Duration::from_secs(5) {
            self.last_status = Instant::now();
            eprintln!("[play] token expired; resolving again");
            if let Ok(u) = resolve(&self.channel) {
                self.player.play_hls(u);
            }
        }
        let st = self.player.status();
        egui::Panel::top("bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(format!(
                    "{:?} | {}x{} | {:.0} fps (dec {:.0}) | buf {:.1}s | hw {} | drop {}",
                    st.state, st.width, st.height, st.fps, st.decode_fps, st.buffered, st.hw_active, st.dropped_frames
                ));
                if ui.button("Auto").clicked() {
                    self.player.set_quality(None);
                }
                for v in &st.variants {
                    let sel = st.quality.as_deref() == Some(v.name.as_str());
                    if ui.selectable_label(sel, &v.name).clicked() {
                        self.player.set_quality(Some(v.name.clone()));
                    }
                }
                if ui.button("Stop").clicked() {
                    self.player.stop();
                }
            });
        });
        egui::CentralPanel::default().show(ui, |ui| {
            let rect = ui.available_rect_before_wrap();
            self.player.paint(ui, rect);
            if let PlayerState::Error(e) = &st.state {
                ui.colored_label(egui::Color32::RED, e);
            }
        });
    }
}

fn main() {
    // SAFETY: single-threaded at this point.
    unsafe { std::env::set_var("BONGCHZZK_PLAYER_LOG", "1") };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let channel = args.iter().find(|a| !a.starts_with("--") && a.len() == 32).cloned().or_else(|| args.iter().any(|a| a == "--url").then(String::new)).unwrap_or_else(|| {
        eprintln!("usage: play <channelId> [--sw] [--quality 720p] [--seconds N] [--switch SECS:720p]");
        std::process::exit(2)
    });
    let sw = args.iter().any(|a| a == "--sw");
    let opt = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let quality = opt("--quality");
    let seconds = opt("--seconds").and_then(|s| s.parse().ok());
    let switch = opt("--switch").and_then(|s| {
        let (a, b) = s.split_once(':')?;
        Some((a.parse().ok()?, b.to_string()))
    });
    let url = match opt("--url").map(Ok).unwrap_or_else(|| resolve(&channel)) {
        Ok(u) => u,
        Err(e) => {
            eprintln!("[play] resolve failed: {e}");
            std::process::exit(1)
        }
    };
    eprintln!("[play] master: {}...", &url[..url.len().min(90)]);
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default().with_inner_size([1280.0, 760.0]).with_title("BongChzzk player test"),
        ..Default::default()
    };
    eframe::run_native(
        "bongchzzk-play",
        options,
        Box::new(move |cc| {
            match cc.wgpu_render_state.as_ref() {
                Some(rs) => {
                    eprintln!("[play] wgpu backend {:?}, format {:?}", rs.adapter.get_info().backend, rs.target_format);
                    Player::install_wgpu(rs);
                }
                None => eprintln!("[play] no wgpu render state; CPU conversion"),
            }
            let player = Player::new(!sw);
            player.set_quality(quality);
            player.play_hls(url);
            Ok(Box::new(App { player, channel, started: Instant::now(), seconds, last_status: Instant::now(), switch }))
        }),
    )
    .expect("eframe");
}
