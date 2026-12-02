//! Audio output (cpal) + the master clock.
//!
//! PCM chunks carry their timeline pts; the output callback consumes them (linear resampling to
//! the device rate, optional speed-up for latency control) and publishes the media time that is
//! audible right now. Video frames are presented against that clock.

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
        let start_media = q.chunks.front().map(|c| c.pts + q.pos / c.rate.max(1) as f64);
        let mut written = 0usize;
        while written < frames {
            let Some(c) = q.chunks.front() else { break };
            let ch = c.channels.max(1) as usize;
            let cframes = c.data.len() / ch;
            let step = c.rate as f64 * speed / out_rate as f64;
            let mut pos = q.pos;
            while written < frames && (pos as usize) < cframes {
                let i = pos as usize;
                let f = (pos - i as f64) as f32;
                let j = (i + 1).min(cframes - 1);
                for oc in 0..out_ch {
                    let sc = if ch == 1 { 0 } else { oc.min(ch - 1) };
                    let a = c.data[i * ch + sc];
                    let b = c.data[j * ch + sc];
                    out[written * out_ch + oc] = (a + (b - a) * f) * vol;
                }
                written += 1;
                pos += step;
            }
            if (pos as usize) >= cframes {
                let over = pos - cframes as f64;
                q.chunks.pop_front();
                q.pos = over.max(0.0);
            } else {
                q.pos = pos;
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
