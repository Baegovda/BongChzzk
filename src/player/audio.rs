//! Audio output (cpal) + the master clock.
//!
//! PCM chunks carry their timeline pts; the output callback consumes them (linear resampling to
//! the device rate at normal speed, then a WSOLA time-stretcher so a speed change - live catch-up
//! 1.08x or VOD 0.5-2x - keeps the voice pitch) and publishes the media time that is audible right
//! now. Video frames are presented against that clock.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

pub struct Chunk {
    pub pts: f64,
    pub rate: u32,
    pub channels: u32,
    pub data: Vec<f32>,
}

#[derive(Default)]
struct Queue {
    chunks: VecDeque<Chunk>,
    /// Bumped by `clear`; pushes made for an older generation are ignored.
    gen: u64,
    /// Fractional frame position inside the front chunk.
    pos: f64,
    st: Stretch,
}

/// WSOLA time-stretcher state (all in output channels / output rate).
#[derive(Default)]
struct Stretch {
    ch: usize,
    rate: u32,
    /// resampled input at normal speed, interleaved
    inb: Vec<f32>,
    /// media time of inb frame 0
    in_media0: f64,
    /// nominal analysis position (frames into inb) of the next frame
    ipos: f64,
    /// start of the previous analysis frame
    prev: Option<usize>,
    /// overlap from the previous frame (H frames, interleaved)
    tail: Vec<f32>,
    /// ready output, interleaved; `out_media` = media time of its first frame
    outq: VecDeque<f32>,
    out_media: f64,
}

struct Clock {
    /// Media time audible at `at`.
    media: f64,
    at: Instant,
    running: bool,
    started: bool,
}

pub struct AudioShared {
    queue: Mutex<Queue>,
    clock: Mutex<Clock>,
    /// Consumption allowed (false = buffering / not started).
    pub playing: AtomicBool,
    pub underruns: AtomicU64,
    pub frames_consumed: AtomicU64,
    volume: AtomicU32,
    speed: AtomicU32,
    pub device_ok: AtomicBool,
    pub stop: AtomicBool,
    /// User pause: output silence, freeze the clock.
    pub paused: AtomicBool,
}

impl AudioShared {
    pub fn new(volume: f32) -> Arc<AudioShared> {
        Arc::new(AudioShared {
            queue: Mutex::new(Queue::default()),
            clock: Mutex::new(Clock { media: 0.0, at: Instant::now(), running: false, started: false }),
            playing: AtomicBool::new(false),
            underruns: AtomicU64::new(0),
            frames_consumed: AtomicU64::new(0),
            volume: AtomicU32::new(volume.to_bits()),
            speed: AtomicU32::new(1.0f32.to_bits()),
            device_ok: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            paused: AtomicBool::new(false),
        })
    }

    pub fn set_volume(&self, v: f32) {
        self.volume.store(v.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
    }
    pub fn set_speed(&self, s: f32) {
        self.speed.store(s.to_bits(), Ordering::Relaxed);
    }
    pub fn speed(&self) -> f32 {
        f32::from_bits(self.speed.load(Ordering::Relaxed))
    }

    pub fn gen(&self) -> u64 {
        self.queue.lock().unwrap().gen
    }

    pub fn push(&self, c: Chunk, gen: u64) {
        let mut q = self.queue.lock().unwrap();
        if q.gen == gen {
            q.chunks.push_back(c);
        }
    }

    /// Seconds of PCM waiting to be played.
    pub fn queued_secs(&self) -> f64 {
        let q = self.queue.lock().unwrap();
        let mut s = 0.0;
        for (i, c) in q.chunks.iter().enumerate() {
            let frames = c.data.len() as f64 / c.channels.max(1) as f64;
            let done = if i == 0 { q.pos } else { 0.0 };
            s += (frames - done).max(0.0) / c.rate.max(1) as f64;
        }
        s
    }

    /// Timeline end of the queued PCM (None if empty).
    pub fn queued_end(&self) -> Option<f64> {
        let q = self.queue.lock().unwrap();
        q.chunks.back().map(|c| c.pts + c.data.len() as f64 / c.channels.max(1) as f64 / c.rate.max(1) as f64)
    }

    pub fn clear(&self) {
        let mut q = self.queue.lock().unwrap();
        q.chunks.clear();
        q.pos = 0.0;
        q.st = Stretch::default();
        q.gen += 1;
        let mut c = self.clock.lock().unwrap();
        c.running = false;
        c.started = false;
    }

    /// Current media time, or None before playback started.
    pub fn now(&self) -> Option<f64> {
        let c = self.clock.lock().unwrap();
        if !c.started {
            return None;
        }
        if c.running {
            let dt = c.at.elapsed().as_secs_f64().min(0.25);
            Some(c.media + dt * self.speed() as f64)
        } else {
            Some(c.media)
        }
    }

    /// Fill an interleaved output buffer (`out_ch` channels at `out_rate`). `latency` = time
    /// until the first frame written here is audible.
    pub fn fill(&self, out: &mut [f32], out_ch: usize, out_rate: u32, latency: Duration) {
        let vol = f32::from_bits(self.volume.load(Ordering::Relaxed));
        let speed = self.speed() as f64;
        let frames = out.len() / out_ch.max(1);
        out.fill(0.0);
        if !self.playing.load(Ordering::Relaxed) || self.paused.load(Ordering::Relaxed) {
            let mut c = self.clock.lock().unwrap();
            if c.running {
                // Freeze at the media time audible now.
                c.media += c.at.elapsed().as_secs_f64().min(0.25) * speed;
                c.at = Instant::now();
                c.running = false;
            }
            return;
        }
        let mut q = self.queue.lock().unwrap();
        let mut start_media: Option<f64> = None;
        let mut written = 0usize;
        let n = ((out_rate as usize / 50).max(64)) & !1; // 20 ms analysis frame
        let h = n / 2; // 10 ms hop
        let d = (out_rate as usize / 200).max(8); // +-5 ms search
        if q.st.ch != out_ch || q.st.rate != out_rate {
            q.st = Stretch { ch: out_ch, rate: out_rate, tail: vec![0.0; h * out_ch], ..Default::default() };
        }
        while written < frames {
            // 1) hand out ready samples
            if !q.st.outq.is_empty() {
                if start_media.is_none() {
                    start_media = Some(q.st.out_media);
                }
                let avail = q.st.outq.len() / out_ch;
                let take = avail.min(frames - written);
                for k in 0..take * out_ch {
                    out[written * out_ch + k] = q.st.outq.pop_front().unwrap_or(0.0) * vol;
                }
                written += take;
                q.st.out_media += take as f64 * speed / out_rate as f64;
                continue;
            }
            // 2) make one more hop; first make sure enough input is resampled
            let need = q.st.ipos as usize + d + n + 1;
            while q.st.inb.len() / out_ch < need {
                if !pull_chunk(&mut q, out_ch, out_rate) {
                    break;
                }
            }
            let have = q.st.inb.len() / out_ch;
            if have < need {
                break; // ran dry
            }
            let st = &mut q.st;
            let base = st.ipos as usize;
            let mut start = base;
            if (speed - 1.0).abs() > 1e-3 {
                if let Some(p) = st.prev {
                    // pick the offset whose start best continues the previous frame
                    let nat = p + h;
                    let len = h;
                    if nat + len <= have {
                        let lo = base.saturating_sub(d);
                        let hi = (base + d).min(have - n);
                        let mono = |i: usize| -> f32 { (0..out_ch).map(|c| st.inb[i * out_ch + c]).sum() };
                        let mut best = f32::MIN;
                        for cand in lo..=hi {
                            let mut acc = 0.0f32;
                            let mut t = 0;
                            while t < len {
                                acc += mono(nat + t) * mono(cand + t);
                                t += 2;
                            }
                            if acc > best {
                                best = acc;
                                start = cand;
                            }
                        }
                    }
                }
            }
            // overlap-add with a periodic Hann window (sums to 1 at 50% overlap)
            let hop_media = st.in_media0 + start as f64 / out_rate as f64;
            for t in 0..n {
                let w = 0.5 - 0.5 * (std::f32::consts::TAU * t as f32 / n as f32).cos();
                for c in 0..out_ch {
                    let v = st.inb[(start + t) * out_ch + c] * w;
                    if t < h {
                        st.outq.push_back(st.tail[t * out_ch + c] + v);
                    } else {
                        st.tail[(t - h) * out_ch + c] = v;
                    }
                }
            }
            st.out_media = hop_media;
            st.prev = Some(start);
            st.ipos += h as f64 * speed;
            // forget input we no longer need
            let keep_from = start.min((st.ipos as usize).saturating_sub(d));
            if keep_from > out_rate as usize {
                st.inb.drain(..keep_from * out_ch);
                st.ipos -= keep_from as f64;
                st.prev = Some(start - keep_from);
                st.in_media0 += keep_from as f64 / out_rate as f64;
            }
        }
        drop(q);
        self.frames_consumed.fetch_add(written as u64, Ordering::Relaxed);
        let mut clk = self.clock.lock().unwrap();
        if let Some(m) = start_media {
            let target = m - latency.as_secs_f64() * speed;
            let now = Instant::now();
            // Slew small errors so the clock stays smooth (callback timing jitters by ~ms).
            let predicted = clk.media + now.duration_since(clk.at).as_secs_f64() * speed;
            clk.media = if clk.running && (target - predicted).abs() < 0.03 {
                predicted + (target - predicted) * 0.05
            } else {
                target
            };
            clk.at = now;
            clk.running = true;
            clk.started = true;
        }
        if written < frames {
            // Ran dry: stop the clock and wait for the buffer to refill.
            self.underruns.fetch_add(1, Ordering::Relaxed);
            self.playing.store(false, Ordering::Relaxed);
            clk.running = false;
            if let Some(m) = start_media {
                clk.media = m + written as f64 / out_rate as f64 * speed;
            }
        }
    }
}

/// Runs the output stream on its own thread until `shared.stop`. Falls back to a wall-clock
/// "null device" if no output device works, so the clock still advances.
pub fn spawn_output(shared: Arc<AudioShared>) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("player-audio-out".into())
        .spawn(move || {
            match open_stream(shared.clone()) {
                Ok(stream) => {
                    shared.device_ok.store(true, Ordering::Relaxed);
                    while !shared.stop.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    drop(stream);
                }
                Err(err) => {
                    eprintln!("[player] audio output unavailable ({err}); using silent clock");
                    let rate = 48000u32;
                    let mut buf = vec![0f32; 480 * 2];
                    while !shared.stop.load(Ordering::Relaxed) {
                        shared.fill(&mut buf, 2, rate, Duration::ZERO);
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
            }
        })
        .expect("spawn audio thread")
}

fn open_stream(shared: Arc<AudioShared>) -> Result<cpal::Stream, String> {
    let host = cpal::default_host();
    let dev = host.default_output_device().ok_or("no output device")?;
    let cfg = dev.default_output_config().map_err(|e| e.to_string())?;
    let fmt = cfg.sample_format();
    let sc: cpal::StreamConfig = cfg.into();
    let ch = sc.channels as usize;
    let rate = sc.sample_rate;
    let err_fn = |e: cpal::Error| eprintln!("[player] audio stream error: {e}");
    let stream = match fmt {
        cpal::SampleFormat::F32 => {
            let s = shared.clone();
            dev.build_output_stream(
                sc,
                move |data: &mut [f32], info: &cpal::OutputCallbackInfo| {
                    let ts = info.timestamp();
                    let lat = ts.playback.duration_since(ts.callback);
                    s.fill(data, ch, rate, lat);
                },
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::I16 => {
            let s = shared.clone();
            let mut tmp: Vec<f32> = Vec::new();
            dev.build_output_stream(
                sc,
                move |data: &mut [i16], info: &cpal::OutputCallbackInfo| {
                    tmp.resize(data.len(), 0.0);
                    let ts = info.timestamp();
                    let lat = ts.playback.duration_since(ts.callback);
                    s.fill(&mut tmp, ch, rate, lat);
                    for (d, v) in data.iter_mut().zip(tmp.iter()) {
                        *d = (v.clamp(-1.0, 1.0) * 32767.0) as i16;
                    }
                },
                err_fn,
                None,
            )
        }
        other => return Err(format!("unsupported sample format {other:?}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    eprintln!("[player] audio out: {ch} ch @ {rate} Hz {fmt:?}");
    Ok(stream)
}

/// Resample the rest of the front chunk (normal speed) into the stretcher input. false = no chunk.
fn pull_chunk(q: &mut Queue, out_ch: usize, out_rate: u32) -> bool {
    let Some(c) = q.chunks.pop_front() else { return false };
    let ch = c.channels.max(1) as usize;
    let cframes = c.data.len() / ch;
    let step = c.rate as f64 / out_rate as f64;
    let mut pos = q.pos;
    if q.st.inb.is_empty() {
        q.st.in_media0 = c.pts + pos / c.rate.max(1) as f64;
        q.st.ipos = 0.0;
        q.st.prev = None;
    }
    while (pos as usize) < cframes {
        let i = pos as usize;
        let f = (pos - i as f64) as f32;
        let j = (i + 1).min(cframes - 1);
        for oc in 0..out_ch {
            let sc = if ch == 1 { 0 } else { oc.min(ch - 1) };
            let a = c.data[i * ch + sc];
            let b = c.data[j * ch + sc];
            q.st.inb.push(a + (b - a) * f);
        }
        pos += step;
    }
    q.pos = (pos - cframes as f64).max(0.0);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(speed: f32, freq: f32) -> (f32, f32, f32) {
        let a = AudioShared::new(1.0);
        let rate = 48000u32;
        let secs = 8usize;
        let data: Vec<f32> = (0..rate as usize * secs)
            .flat_map(|i| {
                let v = (std::f32::consts::TAU * freq * i as f32 / rate as f32).sin() * 0.5;
                [v, v]
            })
            .collect();
        let g = a.gen();
        for (k, ch) in data.chunks(2048 * 2).enumerate() {
            a.push(Chunk { pts: k as f64 * 2048.0 / rate as f64, rate, channels: 2, data: ch.to_vec() }, g);
        }
        a.playing.store(true, Ordering::Relaxed);
        a.set_speed(speed);
        let mut out = Vec::new();
        let mut buf = vec![0f32; 480 * 2];
        for _ in 0..200 {
            a.fill(&mut buf, 2, rate, Duration::ZERO);
            out.extend(buf.iter().step_by(2).copied());
        }
        // skip the 10 ms fade-in, count zero crossings over 1.5 s
        let s = &out[960..960 + 72000];
        let zc = s.windows(2).filter(|w| (w[0] <= 0.0) != (w[1] <= 0.0)).count();
        let f = zc as f32 / 2.0 / 1.5;
        let jump = s.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        let peak = s.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        (f, jump, peak)
    }

    #[test]
    fn stretch_keeps_pitch() {
        for sp in [1.0f32, 1.08, 0.5, 2.0] {
            let (f, jump, peak) = run(sp, 220.0);
            println!("speed {sp}: freq {f:.1} Hz, max step {jump:.4}, peak {peak:.3}");
            assert!((f - 220.0).abs() < 6.0, "pitch changed at speed {sp}: {f}");
            assert!(jump < 0.06, "click at speed {sp}: {jump}");
        }
    }
}
