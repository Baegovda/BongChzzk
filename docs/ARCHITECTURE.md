# BongChzzk architecture (AI-facing, English)
Single crate, no async runtime: blocking `ureq` + `tungstenite` in worker threads, results via `std::sync::mpsc`/`Arc<Mutex<..>>`.
UI = egui (eframe, wgpu backend). Fonts: load C:\Windows\Fonts\malgun.ttf for Korean.
Modules (each owned by one agent, do not edit others' files):
- src/api/    REST: live-detail, following, lives, recommendations, categories, VOD, clips, channel info. Types are serde structs. `pub struct Client` (cookie string optional).
- src/chat/   Chat websocket: `ChatClient::connect(chat_channel_id, auth: Option<Auth>) -> mpsc::Receiver<ChatEvent>` + `send(text)`.
- src/player/ `Player`: `new(hw_accel: bool)`, `play_hls(master_playlist_url)`, `stop()`, `set_volume(f32)`, `status()`, `paint(&mut egui::Ui, Rect)`. fMP4 HLS (CMAF, H.264+AAC, 2s segments, init via EXT-X-MAP). GPU decode via Media Foundation (windows-rs), CPU fallback.
- src/ui/     screens, layout (lead).
Build output: D:\BuildTemp\BongChzzk (per-agent: D:\BuildTemp\BongChzzk\wt-<name>). Verified live (2026-12-03): live-detail -> content.livePlaybackJson -> media[0].path (master m3u8, needs no login; resolve chunklists with url join).
