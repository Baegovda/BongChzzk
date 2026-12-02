//! Minimal fragmented-MP4 (CMAF) demuxer: init segment (moov) + media segments (moof/mdat).

use std::collections::HashMap;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VideoTrack {
    pub id: u32,
    pub timescale: u32,
    pub width: u32,
    pub height: u32,
    pub nal_len: usize,
    /// SPS + PPS as Annex-B (start codes), prepended to every key frame.
    pub param_sets: Vec<u8>,
    pub avcc: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioTrack {
    pub id: u32,
    pub timescale: u32,
    pub channels: u32,
    pub sample_rate: u32,
    /// AudioSpecificConfig from esds.
    pub asc: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Init {
    pub video: Option<VideoTrack>,
    pub audio: Option<AudioTrack>,
    /// track id -> (default duration, default size, default flags)
    pub trex: HashMap<u32, (u32, u32, u32)>,
}

#[derive(Clone, Debug)]
pub struct Sample {
    pub track: u32,
    /// Decode time / presentation time in track timescale units.
    pub dts: i64,
    pub pts: i64,
    pub duration: u32,
    pub key: bool,
    pub data: Vec<u8>,
}

pub(crate) type R<T> = Result<T, String>;

fn be16(b: &[u8], o: usize) -> R<u16> {
    b.get(o..o + 2).map(|s| u16::from_be_bytes([s[0], s[1]])).ok_or_else(|| "short read".to_string())
}
pub(crate) fn be32(b: &[u8], o: usize) -> R<u32> {
    b.get(o..o + 4)
        .map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| "short read".to_string())
}
pub(crate) fn be64(b: &[u8], o: usize) -> R<u64> {
    Ok(((be32(b, o)? as u64) << 32) | be32(b, o + 4)? as u64)
}

/// Iterate boxes in b[start..end]: returns (type, payload_start, box_end, box_start).
pub(crate) fn boxes(b: &[u8], start: usize, end: usize) -> R<Vec<([u8; 4], usize, usize, usize)>> {
    let mut out = Vec::new();
    let mut o = start;
    let end = end.min(b.len());
    while o + 8 <= end {
        let mut size = be32(b, o)? as u64;
        let ty: [u8; 4] = b[o + 4..o + 8].try_into().unwrap();
        let mut hdr = 8;
        if size == 1 {
            size = be64(b, o + 8)?;
            hdr = 16;
        } else if size == 0 {
            size = (end - o) as u64;
        }
        if size < hdr as u64 || o as u64 + size > end as u64 {
            return Err(format!("bad box {:?} size {size}", String::from_utf8_lossy(&ty)));
        }
        out.push((ty, o + hdr, o + size as usize, o));
        o += size as usize;
    }
    Ok(out)
}

pub(crate) fn find(b: &[u8], start: usize, end: usize, ty: &[u8; 4]) -> R<Option<(usize, usize)>> {
    Ok(boxes(b, start, end)?.into_iter().find(|x| &x.0 == ty).map(|x| (x.1, x.2)))
}

pub fn parse_init(b: &[u8]) -> R<Init> {
    let mut init = Init::default();
    let (ms, me) = find(b, 0, b.len(), b"moov")?.ok_or("no moov")?;
    for (ty, ps, pe, _) in boxes(b, ms, me)? {
        match &ty {
            b"trak" => parse_trak(b, ps, pe, &mut init)?,
            b"mvex" => {
                for (t2, s2, _, _) in boxes(b, ps, pe)? {
                    if &t2 == b"trex" {
                        let id = be32(b, s2 + 4)?;
                        init.trex.insert(id, (be32(b, s2 + 12)?, be32(b, s2 + 16)?, be32(b, s2 + 20)?));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(init)
}

fn parse_trak(b: &[u8], s: usize, e: usize, init: &mut Init) -> R<()> {
    let (ts, _) = find(b, s, e, b"tkhd")?.ok_or("no tkhd")?;
    let ver = b[ts];
    let id = be32(b, ts + if ver == 1 { 20 } else { 12 })?;
    let (mds, mde) = find(b, s, e, b"mdia")?.ok_or("no mdia")?;
    let (hs, _) = find(b, mds, mde, b"mdhd")?.ok_or("no mdhd")?;
    let timescale = be32(b, hs + if b[hs] == 1 { 20 } else { 12 })?;
    let (hds, _) = find(b, mds, mde, b"hdlr")?.ok_or("no hdlr")?;
    let handler: [u8; 4] = b[hds + 8..hds + 12].try_into().unwrap();
    let (mis, mie) = find(b, mds, mde, b"minf")?.ok_or("no minf")?;
    let (sts, ste) = find(b, mis, mie, b"stbl")?.ok_or("no stbl")?;
    let (sds, sde) = find(b, sts, ste, b"stsd")?.ok_or("no stsd")?;
    // stsd: fullbox(4) + entry_count(4), then sample entries.
    for (ety, es, ee, _) in boxes(b, sds + 8, sde)? {
        match (&handler, &ety) {
            (b"vide", b"avc1") | (b"vide", b"avc3") => {
                let width = be16(b, es + 24)? as u32;
                let height = be16(b, es + 26)? as u32;
                let (cs, ce) = find(b, es + 78, ee, b"avcC")?.ok_or("no avcC")?;
                let avcc = b[cs..ce].to_vec();
                let (nal_len, param_sets) = parse_avcc(&avcc)?;
                init.video = Some(VideoTrack { id, timescale, width, height, nal_len, param_sets, avcc });
            }
            (b"soun", b"mp4a") => {
                let channels = be16(b, es + 16)? as u32;
                let sample_rate = be32(b, es + 24)? >> 16;
                let asc = match find(b, es + 28, ee, b"esds")? {
                    Some((ds, de)) => parse_esds(&b[ds + 4..de]).unwrap_or_default(),
                    None => Vec::new(),
                };
                init.audio = Some(AudioTrack { id, timescale, channels, sample_rate, asc });
            }
            _ => {}
        }
    }
    Ok(())
}

fn parse_avcc(c: &[u8]) -> R<(usize, Vec<u8>)> {
    if c.len() < 7 {
        return Err("avcC too short".into());
    }
    let nal_len = (c[4] & 3) as usize + 1;
    let mut out = Vec::new();
    let mut o = 5;
    let nsps = (c[o] & 0x1f) as usize;
    o += 1;
    for _ in 0..nsps {
        let l = be16(c, o)? as usize;
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(c.get(o + 2..o + 2 + l).ok_or("avcC sps")?);
        o += 2 + l;
    }
    let npps = *c.get(o).ok_or("avcC pps count")? as usize;
    o += 1;
    for _ in 0..npps {
        let l = be16(c, o)? as usize;
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(c.get(o + 2..o + 2 + l).ok_or("avcC pps")?);
        o += 2 + l;
    }
    Ok((nal_len, out))
}

fn desc_len(b: &[u8], o: &mut usize) -> Option<usize> {
    let mut len = 0usize;
    for _ in 0..4 {
        let c = *b.get(*o)?;
        *o += 1;
        len = (len << 7) | (c & 0x7f) as usize;
        if c & 0x80 == 0 {
            break;
        }
    }
    Some(len)
}

fn parse_esds(b: &[u8]) -> Option<Vec<u8>> {
    let mut o = 0;
    if *b.get(o)? != 3 {
        return None;
    }
    o += 1;
    desc_len(b, &mut o)?;
    o += 2; // ES_ID
    let flags = *b.get(o)?;
    o += 1;
    if flags & 0x80 != 0 {
        o += 2;
    }
    if flags & 0x40 != 0 {
        let l = *b.get(o)? as usize;
        o += 1 + l;
    }
    if flags & 0x20 != 0 {
        o += 2;
    }
    if *b.get(o)? != 4 {
        return None;
    }
    o += 1;
    desc_len(b, &mut o)?;
    o += 13;
    if *b.get(o)? != 5 {
        return None;
    }
    o += 1;
    let l = desc_len(b, &mut o)?;
    b.get(o..o + l).map(|s| s.to_vec())
}

/// Parse every moof/mdat pair of a media segment.
pub fn parse_segment(b: &[u8], init: &Init) -> R<Vec<Sample>> {
    let mut out = Vec::new();
    for (ty, ps, pe, bs) in boxes(b, 0, b.len())? {
        if &ty == b"moof" {
            parse_moof(b, bs, ps, pe, init, &mut out)?;
        }
    }
    Ok(out)
}

fn parse_moof(b: &[u8], moof_start: usize, s: usize, e: usize, init: &Init, out: &mut Vec<Sample>) -> R<()> {
    for (ty, ts, te, _) in boxes(b, s, e)? {
        if &ty != b"traf" {
            continue;
        }
        let mut track = 0u32;
        let mut base = moof_start as u64;
        let (mut def_dur, mut def_size, mut def_flags) = (0u32, 0u32, 0u32);
        let mut base_time: i64 = 0;
        let parts = boxes(b, ts, te)?;
        for (t2, s2, _, _) in &parts {
            match t2 {
                b"tfhd" => {
                    let flags = be32(b, *s2)? & 0xff_ffff;
                    track = be32(b, s2 + 4)?;
                    if let Some(&(d, sz, f)) = init.trex.get(&track) {
                        def_dur = d;
                        def_size = sz;
                        def_flags = f;
                    }
                    let mut o = s2 + 8;
                    if flags & 0x1 != 0 {
                        base = be64(b, o)?;
                        o += 8;
                    }
                    if flags & 0x2 != 0 {
                        o += 4;
                    }
                    if flags & 0x8 != 0 {
                        def_dur = be32(b, o)?;
                        o += 4;
                    }
                    if flags & 0x10 != 0 {
                        def_size = be32(b, o)?;
                        o += 4;
                    }
                    if flags & 0x20 != 0 {
                        def_flags = be32(b, o)?;
                    }
                }
                b"tfdt" => {
                    base_time = if b[*s2] == 1 { be64(b, s2 + 4)? as i64 } else { be32(b, s2 + 4)? as i64 };
                }
                _ => {}
            }
        }
        let is_video = init.video.as_ref().map(|v| v.id) == Some(track);
        let is_audio = init.audio.as_ref().map(|a| a.id) == Some(track);
        let mut t = base_time;
        let mut data_pos = base;
        for (t2, s2, _, _) in &parts {
            if t2 != b"trun" {
                continue;
            }
            let ver = b[*s2];
            let flags = be32(b, *s2)? & 0xff_ffff;
            let count = be32(b, s2 + 4)? as usize;
            let mut o = s2 + 8;
            if flags & 0x1 != 0 {
                data_pos = (base as i64 + be32(b, o)? as i32 as i64) as u64;
                o += 4;
            }
            let mut first_flags = None;
            if flags & 0x4 != 0 {
                first_flags = Some(be32(b, o)?);
                o += 4;
            }
            for i in 0..count {
                let mut dur = def_dur;
                let mut size = def_size;
                let mut sflags = if i == 0 { first_flags.unwrap_or(def_flags) } else { def_flags };
                let mut cto: i64 = 0;
                if flags & 0x100 != 0 {
                    dur = be32(b, o)?;
                    o += 4;
                }
                if flags & 0x200 != 0 {
                    size = be32(b, o)?;
                    o += 4;
                }
                if flags & 0x400 != 0 {
                    sflags = be32(b, o)?;
                    o += 4;
                }
                if flags & 0x800 != 0 {
                    let v = be32(b, o)?;
                    cto = if ver == 0 { v as i64 } else { v as i32 as i64 };
                    o += 4;
                }
                let start = data_pos as usize;
                let end = start + size as usize;
                let data = b.get(start..end).ok_or("sample outside mdat")?;
                data_pos += size as u64;
                let key = sflags & 0x1_0000 == 0;
                if is_video || is_audio {
                    let data = if is_video {
                        let v = init.video.as_ref().unwrap();
                        avcc_to_annexb(data, v.nal_len, if key { Some(&v.param_sets) } else { None })
                    } else {
                        data.to_vec()
                    };
                    out.push(Sample { track, dts: t, pts: t + cto, duration: dur, key, data });
                }
                t += dur as i64;
            }
        }
    }
    Ok(())
}

/// Length-prefixed NAL units -> Annex-B. Prepends SPS/PPS on key frames (unless in-band already).
pub fn avcc_to_annexb(src: &[u8], nal_len: usize, params: Option<&Vec<u8>>) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len() + 64);
    let mut has_sps = false;
    let mut o = 0;
    let mut nals: Vec<&[u8]> = Vec::new();
    while o + nal_len <= src.len() {
        let mut l = 0usize;
        for i in 0..nal_len {
            l = (l << 8) | src[o + i] as usize;
        }
        o += nal_len;
        if l == 0 || o + l > src.len() {
            break;
        }
        let nal = &src[o..o + l];
        if nal[0] & 0x1f == 7 {
            has_sps = true;
        }
        nals.push(nal);
        o += l;
    }
    if let Some(p) = params {
        if !has_sps {
            out.extend_from_slice(p);
        }
    }
    for nal in nals {
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(nal);
    }
    out
}
