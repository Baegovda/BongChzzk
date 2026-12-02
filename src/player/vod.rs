//! Progressive MP4 (VOD / clips): moov sample tables + HTTP Range download ahead of the playhead.

use std::sync::Arc;

use super::hls::Http;
use super::mp4::{self, be32, be64, boxes, find, R};

#[derive(Clone, Copy, Debug)]
pub struct S {
    pub off: u64,
    pub size: u32,
    pub cto: i32,
    pub dts: i64,
}

#[derive(Default)]
pub struct Track {
    pub ts: f64,
    pub samples: Vec<S>,
    /// Sync sample indices (0-based, ascending). Empty = every sample is a key frame.
    pub keys: Vec<u32>,
    /// elst media_time (track units), subtracted from pts.
    pub edit: i64,
}

impl Track {
    pub fn pts(&self, i: usize) -> f64 {
        let s = &self.samples[i];
        (s.dts + s.cto as i64 - self.edit) as f64 / self.ts
    }
    pub fn dur(&self, i: usize) -> f64 {
        match self.samples.get(i + 1) {
            Some(n) => (n.dts - self.samples[i].dts) as f64 / self.ts,
            None => 1.0 / 30.0,
        }
    }
    pub fn is_key(&self, i: usize) -> bool {
        self.keys.is_empty() || self.keys.binary_search(&(i as u32)).is_ok()
    }
    /// Index of the last key frame at or before `t` seconds.
    pub fn key_before(&self, t: f64) -> usize {
        if self.keys.is_empty() {
            let n = self.samples.partition_point(|s| ((s.dts - self.edit) as f64 / self.ts) <= t);
            return n.saturating_sub(1);
        }
        let n = self.keys.partition_point(|&k| self.pts(k as usize) <= t + 1e-6);
        self.keys[n.saturating_sub(1)] as usize
    }
    /// First sample whose start is at or after `t` (minus one, to cover `t`).
    pub fn first_at(&self, t: f64) -> usize {
        let n = self.samples.partition_point(|s| ((s.dts - self.edit) as f64 / self.ts) < t);
        n.saturating_sub(1)
    }
}

pub struct Movie {
    pub init: Arc<mp4::Init>,
    pub video: Option<Track>,
    pub audio: Option<Track>,
    pub duration: f64,
}

/// Find and parse the moov box (front or back of the file).
pub fn load(http: &Http, url: &str) -> Result<Movie, String> {
    let head = http.get_range(url, 0, 256 * 1024).map_err(|e| e.to_string())?;
    let mut off = 0u64;
    let mut buf = head;
    let mut buf_start = 0u64;
    for _ in 0..64 {
        let rel = (off - buf_start) as usize;
        if rel + 16 > buf.len() {
            buf = http.get_range(url, off, off + 16).map_err(|e| e.to_string())?;
            buf_start = off;
            if buf.len() < 8 {
                break;
            }
            continue;
        }
        let mut size = be32(&buf, rel)? as u64;
        let ty: [u8; 4] = buf[rel + 4..rel + 8].try_into().unwrap();
        if size == 1 {
            size = be64(&buf, rel + 8)?;
        }
        if size < 8 {
            return Err("bad top-level box".into());
        }
        if &ty == b"moov" {
            let moov = if rel as u64 + size <= buf.len() as u64 {
                buf[rel..rel + size as usize].to_vec()
            } else {
                http.get_range(url, off, off + size).map_err(|e| e.to_string())?
            };
            return parse_movie(&moov);
        }
        off += size;
    }
    Err("moov not found".into())
}

fn parse_movie(moov: &[u8]) -> R<Movie> {
    let mut init = mp4::parse_init(moov)?;
    let (ms, me) = find(moov, 0, moov.len(), b"moov")?.ok_or("no moov")?;
    let mut duration = 0.0;
    let mut video = None;
    let mut audio = None;
    for (ty, ps, pe, _) in boxes(moov, ms, me)? {
        if &ty == b"mvhd" {
            let v = moov[ps];
            let (ts, d) = if v == 1 {
                (be32(moov, ps + 20)?, be64(moov, ps + 24)?)
            } else {
                (be32(moov, ps + 12)?, be32(moov, ps + 16)? as u64)
            };
            duration = d as f64 / ts.max(1) as f64;
        }
        if &ty != b"trak" {
            continue;
        }
        let (ts_, _) = find(moov, ps, pe, b"tkhd")?.ok_or("no tkhd")?;
        let id = be32(moov, ts_ + if moov[ts_] == 1 { 20 } else { 12 })?;
        let is_v = init.video.as_ref().map(|v| v.id) == Some(id);
        let is_a = init.audio.as_ref().map(|a| a.id) == Some(id);
        if !is_v && !is_a {
            continue;
        }
        let t = parse_track(moov, ps, pe)?;
        if is_v {
            video = Some(t);
        } else {
            audio = Some(t);
        }
    }
    if duration <= 0.0 {
        if let Some(v) = &video {
            duration = v.samples.last().map(|s| s.dts as f64 / v.ts).unwrap_or(0.0);
        }
    }
    // Progressive files have no trex; the fragment defaults are unused.
    init.trex.clear();
    Ok(Movie { init: Arc::new(init), video, audio, duration })
}

fn parse_track(b: &[u8], s: usize, e: usize) -> R<Track> {
    let mut t = Track::default();
    if let Some((es, ee)) = find(b, s, e, b"edts")? {
        if let Some((ls, _)) = find(b, es, ee, b"elst")? {
            let v = b[ls];
            let n = be32(b, ls + 4)?;
            let mut o = ls + 8;
            for _ in 0..n {
                let mt = if v == 1 { be64(b, o + 8)? as i64 } else { be32(b, o + 4)? as i32 as i64 };
                o += if v == 1 { 20 } else { 12 };
                if mt >= 0 {
                    t.edit = mt;
                    break;
                }
            }
        }
    }
    let (mds, mde) = find(b, s, e, b"mdia")?.ok_or("no mdia")?;
    let (hs, _) = find(b, mds, mde, b"mdhd")?.ok_or("no mdhd")?;
    t.ts = be32(b, hs + if b[hs] == 1 { 20 } else { 12 })?.max(1) as f64;
    let (mis, mie) = find(b, mds, mde, b"minf")?.ok_or("no minf")?;
    let (ss, se) = find(b, mis, mie, b"stbl")?.ok_or("no stbl")?;
    let mut sizes: Vec<u32> = Vec::new();
    let mut stts: Vec<(u32, u32)> = Vec::new();
    let mut ctts: Vec<(u32, i32)> = Vec::new();
    let mut stsc: Vec<(u32, u32)> = Vec::new();
    let mut chunks: Vec<u64> = Vec::new();
    for (ty, ps, _, _) in boxes(b, ss, se)? {
        match &ty {
            b"stsz" => {
                let fixed = be32(b, ps + 4)?;
                let n = be32(b, ps + 8)? as usize;
                sizes = if fixed != 0 {
                    vec![fixed; n]
                } else {
                    (0..n).map(|i| be32(b, ps + 12 + 4 * i)).collect::<R<_>>()?
                };
            }
            b"stts" => {
                let n = be32(b, ps + 4)? as usize;
                for i in 0..n {
                    stts.push((be32(b, ps + 8 + 8 * i)?, be32(b, ps + 12 + 8 * i)?));
                }
            }
            b"ctts" => {
                let v = b[ps];
                let n = be32(b, ps + 4)? as usize;
                for i in 0..n {
                    let c = be32(b, ps + 8 + 8 * i)?;
                    let o = be32(b, ps + 12 + 8 * i)?;
                    ctts.push((c, if v == 0 { o as i32 } else { o as i32 }));
                }
            }
            b"stsc" => {
                let n = be32(b, ps + 4)? as usize;
                for i in 0..n {
                    stsc.push((be32(b, ps + 8 + 12 * i)?, be32(b, ps + 12 + 12 * i)?));
                }
            }
            b"stco" => {
                let n = be32(b, ps + 4)? as usize;
                chunks = (0..n).map(|i| be32(b, ps + 8 + 4 * i).map(|v| v as u64)).collect::<R<_>>()?;
            }
            b"co64" => {
                let n = be32(b, ps + 4)? as usize;
                chunks = (0..n).map(|i| be64(b, ps + 8 + 8 * i)).collect::<R<_>>()?;
            }
            b"stss" => {
                let n = be32(b, ps + 4)? as usize;
                t.keys = (0..n).map(|i| be32(b, ps + 8 + 4 * i).map(|k| k.saturating_sub(1))).collect::<R<_>>()?;
            }
            _ => {}
        }
    }
    let n = sizes.len();
    t.samples = Vec::with_capacity(n);
    let mut dts = 0i64;
    let mut it = stts.iter().flat_map(|&(c, d)| std::iter::repeat_n(d, c as usize));
    let mut ct = ctts.iter().flat_map(|&(c, o)| std::iter::repeat_n(o, c as usize));
    for &size in &sizes {
        t.samples.push(S { off: 0, size, cto: ct.next().unwrap_or(0), dts });
        dts += it.next().unwrap_or(0) as i64;
    }
    // Chunk offsets -> sample offsets.
    let mut si = 0usize;
    for (ei, &(first, spc)) in stsc.iter().enumerate() {
        let last = stsc.get(ei + 1).map(|x| x.0 - 1).unwrap_or(chunks.len() as u32);
        for c in first..=last {
            let Some(&co) = chunks.get(c as usize - 1) else { break };
            let mut off = co;
            for _ in 0..spc {
                if si >= n {
                    break;
                }
                t.samples[si].off = off;
                off += t.samples[si].size as u64;
                si += 1;
            }
        }
    }
    t.samples.truncate(si);
    Ok(t)
}
