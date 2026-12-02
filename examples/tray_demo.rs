//! cargo run --example tray_demo -- [channelId ...] [--seconds N]
//! Shows tray icon + a test toast, prints watcher/tray/click events. Window-less.
#[path = "../src/api/mod.rs"]
#[allow(unused)]
mod api;
#[path = "../src/notify.rs"]
#[allow(unused)]
mod notify;
#[path = "../src/tray.rs"]
#[allow(unused)]
mod tray;
#[path = "../src/watcher.rs"]
#[allow(unused)]
mod watcher;

use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

fn main() {
    let mut secs = 20u64;
    let mut ids = vec![];
    let mut a = std::env::args().skip(1);
    while let Some(x) = a.next() {
        if x == "--seconds" {
            secs = a.next().and_then(|s| s.parse().ok()).unwrap_or(20);
        } else {
            ids.push(x);
        }
    }
    let ctx = eframe::egui::Context::default();
    let (_tray, trx) = tray::Tray::start(ctx.clone());
    let (ctx_tx, crx) = mpsc::channel();
    notify::set_click_sender(ctx_tx);
    notify::toast("BongChzzk 테스트", "알림이 보이면 성공이에요", Some("demo-channel".into()));
    let client = Arc::new(api::Client::new(None));
    let interest = Arc::new(Mutex::new(ids));
    let (_w, wrx) = watcher::Watcher::start(client, interest, ctx);
    println!("running {secs}s: tray + toast + watcher");
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        while let Ok(e) = trx.try_recv() {
            println!("tray event: {e:?}");
            if e == tray::TrayEvent::Quit {
                return;
            }
        }
        while let Ok(e) = wrx.try_recv() {
            println!("live started: {e:?}");
            notify::toast(&format!("{} 방송 시작", e.name), &e.title, Some(e.channel_id));
        }
        while let Ok(c) = crx.try_recv() {
            println!("toast clicked: {c}");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    println!("done");
}
