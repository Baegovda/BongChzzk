# tray / notify / watcher
- `src/tray.rs`: `Tray::start(ctx) -> (Tray, Receiver<TrayEvent{Show,Quit}>)`. tray-icon on own thread with Win32 message pump; left-click=Show, menu 열기/종료. Icon drawn in code. Drop stops thread.
- `src/notify.rs`: `toast(title, body, Option<channel_id>)`, `set_click_sender(Sender<String>)`. WinRT toast, AUMID "BongChzzk" registered in HKCU on first use. Verified: payload lands in wpndatabase.db (Action Center). Click callback (Activated) wired but UNTESTED (unpackaged app; may only fire while process is alive).
- `src/watcher.rs`: `Watcher::start(Arc<Client>, Arc<Mutex<Vec<String>>>, ctx) -> (Watcher, Receiver<LiveStarted>)`, `set_client()`. Per-channel `live_status` sweep every 45s, 1.1s between requests. First observation per channel never emits; once per broadcast. `Source` trait + `Tracker` unit-tested. following_lives not used (shape unverified).
- Demo: `cargo run --example tray_demo -- [channelId..] --seconds N`.
