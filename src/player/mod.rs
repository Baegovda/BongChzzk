//! HLS fetch + fMP4 demux + Media Foundation decode + audio + wgpu render. Owned by the player agent.
//!
//! Threads per session: fetch (playlist poll + segment download + demux), video decode (H.264
//! MFT, DXVA when `hw_accel`), audio decode (AAC MFT), audio out (cpal, master clock), monitor
//! (fps/buffer stats, latency control). The UI thread picks the frame to show in `paint`.
#![allow(dead_code)]

mod audio;
mod hls;
mod mf;
mod mp4;
mod render;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use eframe::egui;

pub use hls::Variant;
use mf::VideoFrame;

#[derive(Clone, Debug, PartialEq)]
pub enum PlayerState {
    Idle,
    Loading,
    Playing,
    Buffering,
    Error(String),
}

#[derive(Clone, Debug)]
pub struct PlayerStatus {
    pub state: PlayerState,
    pub width: u32,
    pub height: u32,
    /// Frames presented per second (last second).
    pub fps: f32,
    /// Frames decoded per second (last second).
    pub decode_fps: f32,
    /// Seconds of media downloaded but not yet played.
    pub buffered: f32,
    /// True when the H.264 decoder really outputs GPU (DXGI) surfaces.
    pub hw_active: bool,
    /// Available qualities, best first.
    pub variants: Vec<Variant>,
    /// Name of the variant being played ("1080p", ...).
    pub quality: Option<String>,
    pub dropped_frames: u64,
    pub audio_underruns: u64,
    pub needs_refresh: bool,
}

impl Default for PlayerStatus {
    fn default() -> Self {
        PlayerStatus {
            state: PlayerState::Idle,
            width: 0,
            height: 0,
            fps: 0.0,
            decode_fps: 0.0,
            buffered: 0.0,
            hw_active: false,
            variants: Vec::new(),
            quality: None,
            dropped_frames: 0,
            audio_underruns: 0,
            needs_refresh: false,
        }
    }
}

/// How many segments behind the live edge to start (2 s each).
const START_SEGMENTS: u64 = 2;
/// Above this many seconds of buffer, play slightly faster to catch up with live.
const CATCHUP_HIGH: f64 = 6.5;
const CATCHUP_LOW: f64 = 4.0;
/// Above this, drop everything and jump to the live edge.
const SKIP_TO_LIVE: f64 = 15.0;
/// Seconds of buffer needed to (re)start playback.
const START_BUFFER: f64 = 1.0;
const MAX_FRAMES: usize = 8;

fn log_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("BONGCHZZK_PLAYER_LOG").is_some())
}

macro_rules! plog {
    ($($t:tt)*) => { if log_enabled() { eprintln!("[player] {}", format!($($t)*)); } };
}

struct Enc {
    pts: f64,
    dur: f64,
    key: bool,
    data: Vec<u8>,
    init: Arc<mp4::Init>,
}

#[derive(Default)]
struct Counters {
    decoded: AtomicU64,
    presented: AtomicU64,
    paints: AtomicU64,
    dropped: AtomicU64,
}

struct Shared {
    stop: AtomicBool,
    hw: bool,
    quality: Arc<Mutex<Option<String>>>,
    quality_gen: Arc<AtomicU64>,
    vq: Mutex<VecDeque<Enc>>,
    aq: Mutex<VecDeque<Enc>>,
    frames: Mutex<VecDeque<VideoFrame>>,
    audio: Arc<audio::AudioShared>,
    st: Mutex<PlayerStatus>,
    needs_refresh: AtomicBool,
    c: Counters,
    /// Timeline end of everything handed to the decoders.
    input_end: Mutex<Option<f64>>,
    flush_gen: AtomicU64,
    video_failed: AtomicBool,
    audio_failed: AtomicBool,
}

impl Shared {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
    fn set_state(&self, s: PlayerState) {
        let mut st = self.st.lock().unwrap();
        if st.state != s {
            plog!("state -> {s:?}");
            st.state = s;
        }
    }
    fn state(&self) -> PlayerState {
        self.st.lock().unwrap().state.clone()
    }
    fn buffered(&self) -> f64 {
        let end = self.input_end.lock().unwrap().unwrap_or(0.0);
        let now = match self.audio.now() {
            Some(t) => t,
            None => self.aq.lock().unwrap().front().map(|e| e.pts).unwrap_or(end),
        };
        (end - now).max(0.0)
    }
    fn sleep(&self, d: Duration) {
        let until = Instant::now() + d;
        while !self.stopped() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20).min(until.saturating_duration_since(Instant::now())));
        }
    }
    /// Drop all queued media (jump to live / discontinuity recovery).
    fn flush_all(&self) {
        self.vq.lock().unwrap().clear();
        self.aq.lock().unwrap().clear();
        self.frames.lock().unwrap().clear();
        self.audio.playing.store(false, Ordering::Relaxed);
        self.audio.clear();
        self.flush_gen.fetch_add(1, Ordering::SeqCst);
    }
}

struct Session {
    sh: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

pub struct Player {
    id: u64,
    hw: bool,
    volume: AtomicU32,
    quality: Arc<Mutex<Option<String>>>,
    quality_gen: Arc<AtomicU64>,
    session: Mutex<Option<Session>>,
    pending: Arc<Mutex<Option<Arc<VideoFrame>>>>,
    current: Mutex<Option<Arc<VideoFrame>>>,
    cpu_tex: Mutex<Option<(egui::TextureHandle, f64)>>,
}

impl Player {
    pub fn new(hw_accel: bool) -> Player {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Player {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            hw: hw_accel,
            volume: AtomicU32::new(1.0f32.to_bits()),
            quality: Arc::new(Mutex::new(None)),
            quality_gen: Arc::new(AtomicU64::new(0)),
            session: Mutex::new(None),
            pending: Arc::new(Mutex::new(None)),
            current: Mutex::new(None),
            cpu_tex: Mutex::new(None),
        }
    }

    /// Call once at startup with `cc.wgpu_render_state` so video is converted on the GPU.
    /// Without it, `paint` falls back to CPU NV12->RGBA conversion.
    pub fn install_wgpu(render_state: &eframe::egui_wgpu::RenderState) {
        render::install(render_state);
    }

    pub fn play_hls(&self, master_playlist_url: String) {
        self.stop();
        let vol = f32::from_bits(self.volume.load(Ordering::Relaxed));
        let sh = Arc::new(Shared {
            stop: AtomicBool::new(false),
            hw: self.hw,
            quality: self.quality.clone(),
            quality_gen: self.quality_gen.clone(),
            vq: Mutex::new(VecDeque::new()),
            aq: Mutex::new(VecDeque::new()),
            frames: Mutex::new(VecDeque::new()),
            audio: audio::AudioShared::new(vol),
            st: Mutex::new(PlayerStatus { state: PlayerState::Loading, ..Default::default() }),
            needs_refresh: AtomicBool::new(false),
            c: Counters::default(),
            input_end: Mutex::new(None),
            flush_gen: AtomicU64::new(0),
            video_failed: AtomicBool::new(false),
            audio_failed: AtomicBool::new(false),
        });
        let spawn = |name: &str, f: Box<dyn FnOnce() + Send>| {
            std::thread::Builder::new().name(name.into()).spawn(f).expect("spawn player thread")
        };
        let mut threads = Vec::new();
        let s = sh.clone();
        threads.push(spawn("player-fetch", Box::new(move || fetch_loop(s, master_playlist_url))));
        let s = sh.clone();
        threads.push(spawn("player-video", Box::new(move || video_loop(s))));
        let s = sh.clone();
        threads.push(spawn("player-audio", Box::new(move || audio_loop(s))));
        let s = sh.clone();
        threads.push(spawn("player-monitor", Box::new(move || monitor_loop(s))));
        threads.push(audio::spawn_output(sh.audio.clone()));
        *self.session.lock().unwrap() = Some(Session { sh, threads });
    }

    pub fn stop(&self) {
        let old = self.session.lock().unwrap().take();
        if let Some(sess) = old {
            sess.sh.stop.store(true, Ordering::SeqCst);
            sess.sh.audio.stop.store(true, Ordering::SeqCst);
            // Join off the UI thread (an HTTP request may take a moment to time out).
            std::thread::spawn(move || {
                for t in sess.threads {
                    let _ = t.join();
                }
                plog!("session threads exited");
            });
        }
        *self.current.lock().unwrap() = None;
        *self.pending.lock().unwrap() = None;
    }

    pub fn set_volume(&self, v: f32) {
        self.volume.store(v.to_bits(), Ordering::Relaxed);
        if let Some(s) = self.session.lock().unwrap().as_ref() {
            s.sh.audio.set_volume(v);
        }
    }

    /// "720p" etc.; None = best available. Applied at the next segment boundary.
    pub fn set_quality(&self, q: Option<String>) {
        *self.quality.lock().unwrap() = q;
        self.quality_gen.fetch_add(1, Ordering::SeqCst);
    }

    /// True when the stream URL token looks expired: resolve live-detail again and call `play_hls`.
    pub fn needs_refresh(&self) -> bool {
        self.session.lock().unwrap().as_ref().map(|s| s.sh.needs_refresh.load(Ordering::Relaxed)).unwrap_or(false)
    }

    pub fn status(&self) -> PlayerStatus {
        match self.session.lock().unwrap().as_ref() {
            Some(s) => {
                let mut st = s.sh.st.lock().unwrap().clone();
                st.buffered = s.sh.buffered() as f32;
                st.dropped_frames = s.sh.c.dropped.load(Ordering::Relaxed);
                st.audio_underruns = s.sh.audio.underruns.load(Ordering::Relaxed);
                st.needs_refresh = s.sh.needs_refresh.load(Ordering::Relaxed);
                st
            }
            None => PlayerStatus::default(),
        }
    }

    pub fn paint(&self, ui: &mut egui::Ui, rect: egui::Rect) {
        ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
        let sh = self.session.lock().unwrap().as_ref().map(|s| s.sh.clone());
        if let Some(sh) = &sh {
            self.pick_frame(sh);
            ui.ctx().request_repaint();
        }
        let Some(frame) = self.current.lock().unwrap().clone() else { return };
        // Letterbox.
        let aspect = frame.width as f32 / frame.height.max(1) as f32;
        let mut r = rect;
        if rect.width() / rect.height().max(1.0) > aspect {
            let w = rect.height() * aspect;
            r = egui::Rect::from_center_size(rect.center(), egui::vec2(w, rect.height()));
        } else {
            let h = rect.width() / aspect;
            r = egui::Rect::from_center_size(rect.center(), egui::vec2(rect.width(), h));
        }
        if render::INSTALLED.load(Ordering::Relaxed) {
            ui.painter().add(eframe::egui_wgpu::Callback::new_paint_callback(
                r,
                render::VideoCallback { id: self.id, pending: self.pending.clone() },
            ));
        } else {
            let mut tex = self.cpu_tex.lock().unwrap();
            let stale = tex.as_ref().map(|t| t.1 != frame.pts).unwrap_or(true);
            if stale {
                let img = nv12_to_rgba(&frame);
                match tex.as_mut() {
                    Some(t) => {
                        t.0.set(img, egui::TextureOptions::LINEAR);
                        t.1 = frame.pts;
                    }
                    None => {
                        let h = ui.ctx().load_texture(format!("player-{}", self.id), img, egui::TextureOptions::LINEAR);
                        *tex = Some((h, frame.pts));
                    }
                }
            }
            if let Some(t) = tex.as_ref() {
                ui.painter().image(
                    t.0.id(),
                    r,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
            }
        }
    }

    fn pick_frame(&self, sh: &Shared) {
        let clock = sh.audio.now();
        let mut q = sh.frames.lock().unwrap();
        let mut pick = None;
        match clock {
            None => {
                // Not started yet: show the first decoded frame as a still.
                if self.current.lock().unwrap().is_none() {
                    if let Some(f) = q.front() {
                        let f = Arc::new(VideoFrame { pts: f.pts, width: f.width, height: f.height, y: f.y.clone(), uv: f.uv.clone() });
                        *self.pending.lock().unwrap() = Some(f.clone());
                        *self.current.lock().unwrap() = Some(f);
                    }
                }
            }
            Some(now) => {
                sh.c.paints.fetch_add(1, Ordering::Relaxed);
                // At most one new frame per paint while we are within ~1 frame of the clock
                // (absorbs clock/vsync jitter, so 60 fps on a 60 Hz screen shows every frame);
                // skip frames only when really behind.
                let dur = match (q.front(), q.get(1)) {
                    (Some(a), Some(b)) if b.pts > a.pts => (b.pts - a.pts).min(0.05),
                    _ => 1.0 / 60.0,
                };
                if q.front().map(|f| f.pts <= now + dur * 0.5).unwrap_or(false) {
                    pick = q.pop_front();
                    while q.front().map(|f| f.pts <= now - dur).unwrap_or(false) {
                        sh.c.dropped.fetch_add(1, Ordering::Relaxed);
                        pick = q.pop_front();
                    }
                }
            }
        }
        drop(q);
        if let Some(f) = pick {
            let f = Arc::new(f);
            sh.c.presented.fetch_add(1, Ordering::Relaxed);
            *self.pending.lock().unwrap() = Some(f.clone());
            *self.current.lock().unwrap() = Some(f);
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop();
    }
}

fn nv12_to_rgba(f: &VideoFrame) -> egui::ColorImage {
    let (w, h) = (f.width as usize, f.height as usize);
    let mut px = Vec::with_capacity(w * h);
    let bt709 = h >= 720;
    for y in 0..h {
        let yr = &f.y[y * w..(y + 1) * w];
        let uvr = &f.uv[(y / 2) * w..(y / 2 + 1) * w];
        for x in 0..w {
            let yy = (yr[x] as f32 - 16.0) * 1.164384;
            let u = uvr[x & !1] as f32 - 128.0;
            let v = uvr[(x & !1) + 1] as f32 - 128.0;
            let (r, g, b) = if bt709 {
                (yy + 1.792741 * v, yy - 0.213249 * u - 0.532909 * v, yy + 2.112402 * u)
            } else {
                (yy + 1.596027 * v, yy - 0.391762 * u - 0.812968 * v, yy + 2.017232 * u)
            };
            px.push(egui::Color32::from_rgb(r.clamp(0.0, 255.0) as u8, g.clamp(0.0, 255.0) as u8, b.clamp(0.0, 255.0) as u8));
        }
    }
    egui::ColorImage::new([w, h], px)
}

// ------------------------------------------------------------------ fetch

fn choose_variant(vs: &[Variant], q: &Option<String>) -> Option<Variant> {
    if let Some(name) = q {
        let n = name.to_ascii_lowercase();
        if let Some(v) = vs.iter().find(|v| v.name.to_ascii_lowercase() == n) {
            return Some(v.clone());
        }
        // "720" / "720p60" style
        let digits: String = n.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(h) = digits.parse::<u32>() {
            // Closest not above the requested height.
            if let Some(v) = vs.iter().filter(|v| v.height <= h).max_by_key(|v| v.height) {
                return Some(v.clone());
            }
        }
    }
    vs.first().cloned()
}

fn fetch_loop(sh: Arc<Shared>, master_url: String) {
    let http = hls::Http::new();
    let mut fails = 0u32;
    // Master playlist.
    let variants = loop {
        if sh.stopped() {
            return;
        }
        match http.get_text(&master_url) {
            Ok(t) => {
                let v = hls::parse_master(&t, &master_url);
                if v.is_empty() {
                    sh.set_state(PlayerState::Error("master playlist has no variants".into()));
                    return;
                }
                break v;
            }
            Err(e) => {
                fails += 1;
                plog!("master playlist error: {e}");
                if e.looks_expired() && fails >= 2 {
                    sh.needs_refresh.store(true, Ordering::Relaxed);
                    sh.set_state(PlayerState::Error(format!("stream URL expired ({e})")));
                    return;
                }
                if fails >= 6 {
                    sh.set_state(PlayerState::Error(format!("cannot load playlist: {e}")));
                }
                sh.sleep(Duration::from_millis(500 * (1 << fails.min(4))));
            }
        }
    };
    plog!("variants: {:?}", variants.iter().map(|v| v.name.as_str()).collect::<Vec<_>>());
    sh.st.lock().unwrap().variants = variants.clone();

    let mut qgen = sh.quality_gen.load(Ordering::SeqCst);
    let mut variant = choose_variant(&variants, &sh.quality.lock().unwrap()).unwrap();
    sh.st.lock().unwrap().quality = Some(variant.name.clone());
    let mut init: Option<Arc<mp4::Init>> = None;
    let mut init_url: Option<String> = None;
    let mut init_changed = false;
    let mut next_seq: Option<u64> = None;
    let mut offset = 0.0f64;
    fails = 0;

    while !sh.stopped() {
        let g = sh.quality_gen.load(Ordering::SeqCst);
        if g != qgen {
            qgen = g;
            let nv = choose_variant(&variants, &sh.quality.lock().unwrap()).unwrap();
            if nv.url != variant.url {
                plog!("quality {} -> {}", variant.name, nv.name);
                variant = nv;
                init_url = None;
                sh.st.lock().unwrap().quality = Some(variant.name.clone());
            }
        }
        let pl = match http.get_text(&variant.url) {
            Ok(t) => {
                fails = 0;
                if sh.needs_refresh.load(Ordering::Relaxed) {
                    sh.needs_refresh.store(false, Ordering::Relaxed);
                }
                hls::parse_media(&t, &variant.url)
            }
            Err(e) => {
                fails += 1;
                plog!("playlist reload error #{fails}: {e}");
                if e.looks_expired() && fails >= 3 {
                    sh.needs_refresh.store(true, Ordering::Relaxed);
                    sh.set_state(PlayerState::Error(format!("stream URL expired ({e}); resolve again and call play_hls")));
                } else if fails >= 8 {
                    sh.set_state(PlayerState::Error(format!("playlist reload failing: {e}")));
                }
                sh.sleep(Duration::from_millis((250 * (1 << fails.min(4))) as u64));
                continue;
            }
        };
        let Some(last) = pl.segments.last().map(|s| s.seq) else {
            sh.sleep(Duration::from_millis(1000));
            continue;
        };
        let first = pl.segments[0].seq;
        let ns = match next_seq {
            None => first.max(last.saturating_sub(START_SEGMENTS - 1)),
            Some(n) if n < first || n > last + 10 => {
                plog!("sequence jump (next {n}, playlist {first}..{last}); going to live edge");
                first.max(last.saturating_sub(START_SEGMENTS - 1))
            }
            Some(n) => n,
        };
        next_seq = Some(ns);
        if sh.buffered() > SKIP_TO_LIVE {
            plog!("buffer {:.1}s too large; jumping to live", sh.buffered());
            sh.flush_all();
            next_seq = Some(last);
        }
        let mut got = false;
        let mut last_dur = pl.target_duration.min(4.0);
        let start_seq = next_seq.unwrap();
        for seg in pl.segments.iter().filter(|s| s.seq >= start_seq) {
            if sh.stopped() || sh.quality_gen.load(Ordering::SeqCst) != qgen {
                break;
            }
            if seg.map_url != init_url || init.is_none() {
                let Some(mu) = seg.map_url.clone() else {
                    sh.set_state(PlayerState::Error("not an fMP4 stream (no EXT-X-MAP)".into()));
                    return;
                };
                match http.get(&mu).map_err(|e| e.to_string()).and_then(|b| mp4::parse_init(&b)) {
                    Ok(i) => {
                        plog!("init: video {:?} audio {:?}", i.video.as_ref().map(|v| (v.width, v.height)), i.audio.as_ref().map(|a| (a.sample_rate, a.channels)));
                        if let Some(v) = &i.video {
                            let mut st = sh.st.lock().unwrap();
                            st.width = v.width;
                            st.height = v.height;
                        }
                        init_changed = init.as_deref() != Some(&i) && init.is_some();
                        init = Some(Arc::new(i));
                        init_url = Some(mu);
                    }
                    Err(e) => {
                        plog!("init segment error: {e}");
                        break;
                    }
                }
            }
            let data = match http.get(&seg.url) {
                Ok(d) => d,
                Err(e) => {
                    plog!("segment {} error: {e}", seg.seq);
                    if e.looks_expired() {
                        break; // the playlist reload will tell
                    }
                    // Retry once, then skip it.
                    match http.get(&seg.url) {
                        Ok(d) => d,
                        Err(_) => {
                            next_seq = Some(seg.seq + 1);
                            continue;
                        }
                    }
                }
            };
            let ini = init.clone().unwrap();
            match mp4::parse_segment(&data, &ini) {
                Ok(samples) => {
                    push_samples(&sh, &ini, samples, seg.discontinuity || init_changed, &mut offset);
                    init_changed = false;
                }
                Err(e) => plog!("segment {} demux error: {e}", seg.seq),
            }
            next_seq = Some(seg.seq + 1);
            last_dur = seg.duration.max(0.5);
            got = true;
        }
        if pl.endlist && next_seq.unwrap() > last {
            plog!("playlist ended");
            while !sh.stopped() && sh.buffered() > 0.1 {
                sh.sleep(Duration::from_millis(200));
            }
            sh.set_state(PlayerState::Idle);
            return;
        }
        // Reload roughly twice per segment.
        sh.sleep(Duration::from_secs_f64(if got { last_dur * 0.5 } else { (last_dur * 0.25).max(0.3) }));
    }
}

fn push_samples(sh: &Shared, init: &Arc<mp4::Init>, samples: Vec<mp4::Sample>, disc: bool, offset: &mut f64) {
    let ts_of = |track: u32| -> f64 {
        if let Some(v) = &init.video {
            if v.id == track {
                return v.timescale.max(1) as f64;
            }
        }
        init.audio.as_ref().map(|a| a.timescale.max(1) as f64).unwrap_or(1.0)
    };
    let Some(raw_start) = samples.iter().map(|s| s.dts as f64 / ts_of(s.track)).reduce(f64::min) else { return };
    let mut end = sh.input_end.lock().unwrap();
    match *end {
        None => *offset = 1.0 - raw_start,
        Some(e) => {
            let gap = raw_start + *offset - e;
            if disc || gap.abs() > 1.0 {
                plog!("timeline remap (gap {gap:.2}s, disc {disc})");
                *offset = e - raw_start;
            }
        }
    }
    let vid = init.video.as_ref().map(|v| v.id);
    let mut new_end = end.unwrap_or(f64::MIN);
    let (mut vv, mut aa) = (Vec::new(), Vec::new());
    for s in samples {
        let ts = ts_of(s.track);
        let e = Enc { pts: s.pts as f64 / ts + *offset, dur: s.duration as f64 / ts, key: s.key, data: s.data, init: init.clone() };
        new_end = new_end.max(e.pts + e.dur);
        if Some(s.track) == vid {
            vv.push(e);
        } else {
            aa.push(e);
        }
    }
    *end = Some(new_end);
    drop(end);
    sh.vq.lock().unwrap().extend(vv);
    sh.aq.lock().unwrap().extend(aa);
}

// ------------------------------------------------------------------ decode

fn video_loop(sh: Arc<Shared>) {
    let _mf = match mf::MfThread::init() {
        Ok(m) => m,
        Err(e) => {
            sh.video_failed.store(true, Ordering::Relaxed);
            sh.set_state(PlayerState::Error(e));
            return;
        }
    };
    let mut dec: Option<mf::VideoDecoder> = None;
    let mut gen = sh.flush_gen.load(Ordering::SeqCst);
    let mut hw = sh.hw;
    let mut errors = 0;
    while !sh.stopped() {
        let g = sh.flush_gen.load(Ordering::SeqCst);
        if g != gen {
            gen = g;
            if let Some(d) = dec.as_mut() {
                d.flush();
            }
        }
        let Some(s) = sh.vq.lock().unwrap().pop_front() else {
            std::thread::sleep(Duration::from_millis(4));
            continue;
        };
        if dec.is_none() {
            let (w, h) = s.init.video.as_ref().map(|v| (v.width, v.height)).unwrap_or((0, 0));
            match mf::VideoDecoder::new(hw, w, h) {
                Ok(d) => {
                    plog!("video decoder: d3d manager {}", d.d3d);
                    dec = Some(d);
                }
                Err(e) if hw => {
                    plog!("hw decoder failed: {e}; trying software");
                    hw = false;
                    continue;
                }
                Err(e) => {
                    sh.video_failed.store(true, Ordering::Relaxed);
                    sh.set_state(PlayerState::Error(format!("video decoder: {e}")));
                    return;
                }
            }
        }
        let d = dec.as_mut().unwrap();
        let mut tries = 0;
        loop {
            match d.push(&s.data, s.pts, s.dur, s.key) {
                Ok(true) => break,
                Ok(false) if tries < 3 => {
                    tries += 1;
                    drain_video(&sh, d);
                }
                Ok(false) => break,
                Err(e) => {
                    errors += 1;
                    plog!("video push error: {e}");
                    break;
                }
            }
        }
        if let Err(e) = drain_video_r(&sh, d) {
            errors += 1;
            plog!("video decode error: {e}");
        }
        if errors > 50 {
            // Recreate the decoder (e.g. device lost).
            dec = None;
            errors = 0;
        }
    }
}

fn drain_video(sh: &Shared, d: &mut mf::VideoDecoder) {
    if let Err(e) = drain_video_r(sh, d) {
        plog!("video decode error: {e}");
    }
}

fn drain_video_r(sh: &Shared, d: &mut mf::VideoDecoder) -> Result<(), String> {
    while let Some(f) = d.pull()? {
        sh.c.decoded.fetch_add(1, Ordering::Relaxed);
        {
            let mut st = sh.st.lock().unwrap();
            st.hw_active = d.hw_active;
            st.width = f.width;
            st.height = f.height;
        }
        if let Some(now) = sh.audio.now() {
            if f.pts < now - 0.05 {
                sh.c.dropped.fetch_add(1, Ordering::Relaxed);
                continue;
            }
        }
        loop {
            if sh.stopped() {
                return Ok(());
            }
            let mut q = sh.frames.lock().unwrap();
            // Drop late frames if nobody presents them (window hidden).
            if let Some(now) = sh.audio.now() {
                while q.len() > 1 && q.front().map(|x| x.pts < now - 0.1).unwrap_or(false) {
                    q.pop_front();
                    sh.c.dropped.fetch_add(1, Ordering::Relaxed);
                }
            }
            if q.len() < MAX_FRAMES {
                q.push_back(f);
                break;
            }
            drop(q);
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    Ok(())
}

fn audio_loop(sh: Arc<Shared>) {
    let _mf = mf::MfThread::init();
    let mut dec: Option<mf::AudioDecoder> = None;
    let mut gen = sh.flush_gen.load(Ordering::SeqCst);
    let mut pcm = Vec::new();
    while !sh.stopped() {
        let g = sh.flush_gen.load(Ordering::SeqCst);
        if g != gen {
            gen = g;
            if let Some(d) = dec.as_mut() {
                d.flush();
            }
        }
        start_control(&sh);
        if sh.audio.queued_secs() > 0.5 {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        let Some(s) = sh.aq.lock().unwrap().pop_front() else {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        };
        if dec.is_none() && !sh.audio_failed.load(Ordering::Relaxed) {
            let a = s.init.audio.clone().unwrap_or_default();
            match mf::AudioDecoder::new(&a.asc, a.channels, a.sample_rate) {
                Ok(d) => {
                    plog!("audio decoder: {} ch @ {} Hz", d.channels, d.rate);
                    dec = Some(d);
                }
                Err(e) => {
                    eprintln!("[player] AAC decoder failed ({e}); playing silence");
                    sh.audio_failed.store(true, Ordering::Relaxed);
                }
            }
        }
        pcm.clear();
        let ok = match dec.as_mut() {
            Some(d) => match d.decode(&s.data, s.pts, s.dur, &mut pcm) {
                Ok(()) => true,
                Err(e) => {
                    plog!("audio decode error: {e}");
                    false
                }
            },
            None => false,
        };
        if ok {
            for p in pcm.drain(..) {
                sh.audio.push(audio::Chunk { pts: p.pts, rate: p.rate, channels: p.channels, data: p.data });
            }
        } else {
            // Keep the clock running with silence of the same length.
            let rate = 48000u32;
            let n = (s.dur * rate as f64).round() as usize;
            sh.audio.push(audio::Chunk { pts: s.pts, rate, channels: 2, data: vec![0.0; n * 2] });
        }
    }
}

/// Start / resume playback once enough is buffered.
fn start_control(sh: &Shared) {
    if sh.audio.playing.load(Ordering::Relaxed) {
        if sh.state() == PlayerState::Buffering || sh.state() == PlayerState::Loading {
            sh.set_state(PlayerState::Playing);
        }
        return;
    }
    if matches!(sh.state(), PlayerState::Error(_)) && !sh.video_failed.load(Ordering::Relaxed) {
        // A transient error (playlist) recovered if data flows again: fall through.
    }
    let started = sh.audio.now().is_some();
    if started && sh.state() == PlayerState::Playing {
        sh.set_state(PlayerState::Buffering);
    }
    let pcm = sh.audio.queued_secs();
    let ahead = pcm + sh.aq.lock().unwrap().iter().map(|e| e.dur).sum::<f64>();
    let video_ready = sh.video_failed.load(Ordering::Relaxed) || !sh.frames.lock().unwrap().is_empty();
    if pcm >= 0.3 && ahead >= START_BUFFER && video_ready {
        // Align: skip audio that is earlier than the first video frame (start-up only).
        if !started {
            if let Some(vpts) = sh.frames.lock().unwrap().front().map(|f| f.pts) {
                let _ = vpts; // audio leads; video waits for the clock, frames before it are dropped
            }
        }
        sh.audio.playing.store(true, Ordering::Relaxed);
        sh.set_state(PlayerState::Playing);
    }
}

fn monitor_loop(sh: Arc<Shared>) {
    let mut last = Instant::now();
    let (mut ld, mut lp, mut la, mut lpa) = (0u64, 0u64, 0u64, 0u64);
    let mut speed = 1.0f32;
    while !sh.stopped() {
        sh.sleep(Duration::from_millis(1000));
        let dt = last.elapsed().as_secs_f64();
        last = Instant::now();
        let d = sh.c.decoded.load(Ordering::Relaxed);
        let p = sh.c.presented.load(Ordering::Relaxed);
        let a = sh.audio.frames_consumed.load(Ordering::Relaxed);
        let pa = sh.c.paints.load(Ordering::Relaxed);
        let paints = (pa - lpa) as f64 / dt;
        lpa = pa;
        let (dfps, pfps) = ((d - ld) as f64 / dt, (p - lp) as f64 / dt);
        let ar = (a - la) as f64 / dt;
        ld = d;
        lp = p;
        la = a;
        let buf = sh.buffered();
        // Latency control: catch up with the live edge by playing a little faster.
        if buf > CATCHUP_HIGH && speed == 1.0 {
            speed = 1.08;
        } else if buf < CATCHUP_LOW && speed != 1.0 {
            speed = 1.0;
        }
        sh.audio.set_speed(speed);
        let hw;
        {
            let mut st = sh.st.lock().unwrap();
            st.fps = pfps as f32;
            st.decode_fps = dfps as f32;
            hw = st.hw_active;
        }
        plog!(
            "state {:?} | decoded {:.1}/s presented {:.1}/s paints {:.0}/s dropped {} | audio {:.0} frames/s underruns {} | buffer {:.2}s speed {:.2} | hw_active {} | vq {} aq {} frames {}",
            sh.state(),
            dfps,
            pfps,
            paints,
            sh.c.dropped.load(Ordering::Relaxed),
            ar,
            sh.audio.underruns.load(Ordering::Relaxed),
            buf,
            speed,
            hw,
            sh.vq.lock().unwrap().len(),
            sh.aq.lock().unwrap().len(),
            sh.frames.lock().unwrap().len()
        );
    }
}
