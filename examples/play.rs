//! Player test window.
//!   live:  play -- <channelId> [--sw] [--quality 720p] [--switch 20:720p]
//!   VOD:   play -- --vod <videoNo> [--seek SECS] [--height 1080]
//!   clip:  play -- --clip <clipUID> [--seek SECS]
//!   any:   --url <m3u8|mp4>  --seconds N  --at T:seek=SECS|pause|resume|speed=X (repeatable)
//! Stats are printed every second (BONGCHZZK_PLAYER_LOG is set automatically).
//! Keys: Space pause, Left/Right seek -/+10 s.

#[path = "../src/api/mod.rs"]
#[allow(unused)]
mod api;
#[path = "../src/player/mod.rs"]
#[allow(unused)]
mod player;

use eframe::egui;
use player::{Player, PlayerState};
use std::time::{Duration, Instant};

fn resolve_live(channel: &str) -> Result<String, String> {
    let c = api::Client::new(None);
    let d = c.live_detail(channel).map_err(|e| e.to_string())?;
    let p = d.playback().map_err(|e| format!("not live: {e}"))?;
    Ok(p.master_url.clone())
}

enum Source {
    Live(String),
    Vod(i64),
    Clip(String),
    Url(String),
}

fn resolve_vod(src: &Source, height: i64) -> Result<String, String> {
    let c = api::Client::new(None);
    let vp = match src {
        Source::Vod(n) => c.video_playback(*n).map_err(|e| e.to_string())?.1,
        Source::Clip(u) => c.clip_playback(u).map_err(|e| e.to_string())?.1,
        _ => unreachable!(),
    };
    let p = vp.progressive_for(height).ok_or("no progressive MP4 in playback")?;
    eprintln!("[play] progressive {} {}x{} {:.0} fps", p.quality_id, p.width, p.height, p.fps);
    Ok(p.url.clone())
}

struct App {
    player: Player,
    src: Source,
    started: Instant,
    seconds: Option<u64>,
    last_status: Instant,
    switch: Option<(u64, String)>,
    actions: Vec<(f64, String)>,
    last_print: Instant,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let el = self.started.elapsed();
        if let Some(s) = self.seconds {
            if el > Duration::from_secs(s) {
                eprintln!("[play] time limit reached, closing");
                self.player.stop();
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if let Some((t, q)) = self.switch.clone() {
            if el > Duration::from_secs(t) {
                eprintln!("[play] switching quality to {q}");
                self.player.set_quality(if q == "auto" { None } else { Some(q) });
                self.switch = None;
            }
        }
        while let Some((t, cmd)) = self.actions.first().cloned() {
            if el.as_secs_f64() < t {
                break;
            }
            self.actions.remove(0);
            eprintln!("[play] action at {t}s: {cmd}");
            if let Some(v) = cmd.strip_prefix("seek=") {
                self.player.seek(v.parse().unwrap_or(0.0));
            } else if cmd == "pause" {
                self.player.set_paused(true);
            } else if cmd == "resume" {
                self.player.set_paused(false);
            } else if let Some(v) = cmd.strip_prefix("speed=") {
                self.player.set_speed(v.parse().unwrap_or(1.0));
            }
        }
        if let Source::Live(ch) = &self.src {
            if self.player.needs_refresh() && self.last_status.elapsed() > Duration::from_secs(5) {
                self.last_status = Instant::now();
                eprintln!("[play] token expired; resolving again");
                if let Ok(u) = resolve_live(ch) {
                    self.player.play_hls(u);
                }
            }
        }
        let st = self.player.status();
        if self.last_print.elapsed() > Duration::from_secs(1) {
            self.last_print = Instant::now();
            eprintln!(
                "[play] status {:?} pos {:.2}/{:.1} paused {} speed {:.2}",
                st.state, st.position, st.duration, st.paused, st.speed
            );
        }
        ui.input(|i| {
            if i.key_pressed(egui::Key::Space) {
                self.player.set_paused(!self.player.is_paused());
            }
            if i.key_pressed(egui::Key::ArrowRight) {
                self.player.seek(st.position + 10.0);
            }
            if i.key_pressed(egui::Key::ArrowLeft) {
                self.player.seek(st.position - 10.0);
            }
        });
        egui::Panel::top("bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(format!(
                    "{:?} | {}x{} | {:.0} fps (dec {:.0}) | buf {:.1}s | hw {} | drop {} | {:.1}/{:.1}s",
                    st.state, st.width, st.height, st.fps, st.decode_fps, st.buffered, st.hw_active, st.dropped_frames,
                    st.position, st.duration
                ));
                if matches!(self.src, Source::Live(_)) {
                    if ui.button("Auto").clicked() {
                        self.player.set_quality(None);
                    }
                    for v in &st.variants {
                        let sel = st.quality.as_deref() == Some(v.name.as_str());
                        if ui.selectable_label(sel, &v.name).clicked() {
                            self.player.set_quality(Some(v.name.clone()));
                        }
                    }
                } else {
                    if ui.button(if st.paused { "Play" } else { "Pause" }).clicked() {
                        self.player.set_paused(!st.paused);
                    }
                    for sp in [0.5f32, 1.0, 1.5, 2.0] {
                        if ui.selectable_label((st.speed - sp).abs() < 0.01, format!("{sp}x")).clicked() {
                            self.player.set_speed(sp);
                        }
                    }
                }
                if ui.button("Stop").clicked() {
                    self.player.stop();
                }
            });
            if st.duration > 0.0 {
                let mut p = st.position as f32;
                let r = ui.add(egui::Slider::new(&mut p, 0.0..=st.duration as f32).show_value(false));
                if r.drag_stopped() || (r.changed() && !r.dragged()) {
                    self.player.seek(p as f64);
                }
            }
        });
        egui::CentralPanel::default().show(ui, |ui| {
            let rect = ui.available_rect_before_wrap();
            self.player.paint(ui, rect);
            match &st.state {
                PlayerState::Error(e) => {
                    ui.colored_label(egui::Color32::RED, e);
                }
                PlayerState::Ended => {
                    ui.colored_label(egui::Color32::WHITE, "Ended");
                }
                _ => {}
            }
        });
    }
}

fn main() {
    // SAFETY: single-threaded at this point.
    unsafe { std::env::set_var("BONGCHZZK_PLAYER_LOG", "1") };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opt = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let usage = || -> ! {
        eprintln!("usage: play <channelId> | --vod <videoNo> | --clip <uid> | --url <url>  [--sw] [--quality 720p] [--seek S] [--seconds N] [--at T:cmd]");
        std::process::exit(2)
    };
    let src = if let Some(u) = opt("--url") {
        Source::Url(u)
    } else if let Some(v) = opt("--vod") {
        Source::Vod(v.parse().unwrap_or_else(|_| usage()))
    } else if let Some(c) = opt("--clip") {
        Source::Clip(c)
    } else if let Some(ch) = args.iter().find(|a| !a.starts_with("--") && a.len() == 32) {
        Source::Live(ch.clone())
    } else {
        usage()
    };
    let sw = args.iter().any(|a| a == "--sw");
    let quality = opt("--quality");
    let seconds = opt("--seconds").and_then(|s| s.parse().ok());
    let seek: f64 = opt("--seek").and_then(|s| s.parse().ok()).unwrap_or(0.0);
    let height: i64 = opt("--height").and_then(|s| s.parse().ok()).unwrap_or(1080);
    let switch = opt("--switch").and_then(|s| {
        let (a, b) = s.split_once(':')?;
        Some((a.parse().ok()?, b.to_string()))
    });
    let mut actions: Vec<(f64, String)> = args
        .windows(2)
        .filter(|w| w[0] == "--at")
        .filter_map(|w| {
            let (t, c) = w[1].split_once(':')?;
            Some((t.parse().ok()?, c.to_string()))
        })
        .collect();
    actions.sort_by(|a, b| a.0.total_cmp(&b.0));
    let t_resolve = Instant::now();
    let (url, live) = match &src {
        Source::Live(ch) => (resolve_live(ch), true),
        Source::Url(u) => (Ok(u.clone()), u.contains(".m3u8")),
        other => (resolve_vod(other, height), false),
    };
    let url = url.unwrap_or_else(|e| {
        eprintln!("[play] resolve failed: {e}");
        std::process::exit(1)
    });
    eprintln!("[play] resolved in {:.0} ms: {}...", t_resolve.elapsed().as_secs_f64() * 1000.0, &url[..url.len().min(90)]);
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default().with_inner_size([1280.0, 780.0]).with_title("BongChzzk player test"),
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
            if live {
                player.play_hls(url);
            } else {
                player.play_mp4(url, seek);
            }
            Ok(Box::new(App {
                player,
                src,
                started: Instant::now(),
                seconds,
                last_status: Instant::now(),
                switch,
                actions,
                last_print: Instant::now(),
            }))
        }),
    )
    .expect("eframe");
}
