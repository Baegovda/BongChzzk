# player (src/player/)
API: `Player::new(hw)`, `install_wgpu(&RenderState)` (call once from `CreationContext`; without it paint falls back to CPU NV12->RGBA), `play_hls(url)`, `stop()`, `set_volume`, `set_quality(Some("720p")|None)`, `status()`, `needs_refresh()`, `paint(ui, rect)`. Test: `cargo run --release --example play -- <channelId> [--sw] [--quality 720p] [--switch 20:720p] [--seconds N] [--url m3u8]`; logs with `BONGCHZZK_PLAYER_LOG=1`.
Threads: fetch (playlist+segments+demux) -> vq/aq -> video MFT / audio MFT -> frames queue / PCM queue -> cpal callback (master clock) ; UI `paint` picks frames by clock.
- URL join: strip the base query first (Chzzk master query has '/'); chunklist URI starts with `hdntl=...` path segment.
- Master may list an HEVC (hvc1) 1080p variant first: parse_master skips hvc1/hev1/av01/vp09 (mp4 demux only knows avc1/avc3; an HEVC init has no video track -> stuck in Loading with audio only).
- Segments are muxed A+V fMP4 with several moof/mdat pairs (+emsg); trun data offsets are relative to moof (default-base-is-moof).
- Timeline: own seconds timeline; remapped to be continuous on EXT-X-DISCONTINUITY, init change (quality switch; raw ts differ ~2 s between variants) or >1 s gap.
- DXVA: D3D11 device + MFCreateDXGIDeviceManager + MFT_MESSAGE_SET_D3D_MANAGER; hw_active = output buffer is IMFDXGIBuffer; readback via IMF2DBuffer::Lock2D (Y plane height = coded height, e.g. 1088).
- egui paint callback needs the framebuffer format -> `install_wgpu` stores it in callback_resources (assumes eframe defaults: msaa 1, no depth).
- 60 fps on 60 Hz: present at most one new frame per paint unless >1 frame late, else clock jitter causes ~10-40 drops/s.
- AAC via MF (CLSID_MSAACDecMFT): MF_MT_USER_DATA = 12-byte HEAACWAVEINFO tail (+0xFE profile) + ASC from esds.
- Latency: start 2 segments behind live (~4 s), 1.08x speed if buffer > 6.5 s, jump to live if > 15 s. Speed changes go through a WSOLA time-stretcher in audio.rs (20 ms Hann frames, 10 ms hop, +-5 ms search) so pitch stays put (the old linear resampler raised voices 8% = "thin voice" bug). Test: `cargo test --bin bongchzzk stretch_keeps_pitch`. Expired token = 401/403/404/410 repeated -> needs_refresh + Error.
## VOD / clips (progressive MP4)
API: `play_mp4(url, start_secs)`, `seek(secs)`, `set_paused`/`is_paused`, `set_speed(0.5..=2.0)` (VOD only; pitch shifts, linear resampler), status `position`/`duration`/`paused`/`speed`, `PlayerState::Ended`. URL: `api::Client::video_playback(no)` / `clip_playback(uid)` -> `progressive_for(1080)`. Test: `play -- --vod <no> | --clip <uid> [--seek S] [--at T:seek=S|pause|resume|speed=X]`.
- moov via Range (front or end of file); sample tables stts/ctts/stsc/stsz/stco/co64/stss + elst media_time. 10 h 1080p60 VOD = 2.2 M video + 1.7 M audio samples: moov load 0.45-3.2 s, tables ~95 MB RAM.
- Download: 2 MB Range requests in file order (min offset of video/audio cursors), stay 20 s (x speed) ahead of the clock.
- Seek: vod thread sets `skip_before` under the seek lock, `flush_all` bumps `flush_gen` FIRST, decoders check gen under the queue locks (stale frames from before a backward seek otherwise stall the queue forever); audio queue has its own gen. Starts at key frame before target, frames/audio before target dropped/trimmed. Latency 0.27-0.83 s (no reuse of already-buffered data).
- Ended: eof + all queues empty. Paused/Ended UI repaints at 10/s instead of every frame.
- Some VODs list `videoId` but vod_playback says no videoId/inKey (members-only/processing) -> api error 403.
