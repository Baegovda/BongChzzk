# player (src/player/)
API: `Player::new(hw)`, `install_wgpu(&RenderState)` (call once from `CreationContext`; without it paint falls back to CPU NV12->RGBA), `play_hls(url)`, `stop()`, `set_volume`, `set_quality(Some("720p")|None)`, `status()`, `needs_refresh()`, `paint(ui, rect)`. Test: `cargo run --release --example play -- <channelId> [--sw] [--quality 720p] [--switch 20:720p] [--seconds N] [--url m3u8]`; logs with `BONGCHZZK_PLAYER_LOG=1`.
Threads: fetch (playlist+segments+demux) -> vq/aq -> video MFT / audio MFT -> frames queue / PCM queue -> cpal callback (master clock) ; UI `paint` picks frames by clock.
- URL join: strip the base query first (Chzzk master query has '/'); chunklist URI starts with `hdntl=...` path segment.
- Segments are muxed A+V fMP4 with several moof/mdat pairs (+emsg); trun data offsets are relative to moof (default-base-is-moof).
- Timeline: own seconds timeline; remapped to be continuous on EXT-X-DISCONTINUITY, init change (quality switch; raw ts differ ~2 s between variants) or >1 s gap.
- DXVA: D3D11 device + MFCreateDXGIDeviceManager + MFT_MESSAGE_SET_D3D_MANAGER; hw_active = output buffer is IMFDXGIBuffer; readback via IMF2DBuffer::Lock2D (Y plane height = coded height, e.g. 1088).
- egui paint callback needs the framebuffer format -> `install_wgpu` stores it in callback_resources (assumes eframe defaults: msaa 1, no depth).
- 60 fps on 60 Hz: present at most one new frame per paint unless >1 frame late, else clock jitter causes ~10-40 drops/s.
- AAC via MF (CLSID_MSAACDecMFT): MF_MT_USER_DATA = 12-byte HEAACWAVEINFO tail (+0xFE profile) + ASC from esds.
- Latency: start 2 segments behind live (~4 s), 1.08x speed if buffer > 6.5 s, jump to live if > 15 s. Expired token = 401/403/404/410 repeated -> needs_refresh + Error.
