//! Playback resolvers: live (`livePlaybackJson`) and VOD/clip (neonplayer MPD-as-JSON).
use super::{Error, Result};
use serde::Deserialize;
use std::collections::BTreeMap;

use super::types::nn;

// ---------- live ----------
#[derive(Debug, Clone, Default)]
pub struct LiveVariant {
    /// "1080p", "720p", ... ("audioOnly" for audio-only)
    pub id: String,
    pub width: i64,
    pub height: i64,
    pub video_bitrate: i64,
    pub audio_bitrate: i64,
    pub frame_rate: f32,
    pub video_codec: String,
    pub audio_only: bool,
    /// Direct media playlist for audio-only; None for video (resolve via master).
    pub path: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct LivePlayback {
    /// Master HLS m3u8 (no login needed). Chunklists resolve relative to it.
    pub master_url: String,
    /// Low-latency HLS master, if offered.
    pub llhls_url: Option<String>,
    pub variants: Vec<LiveVariant>,
    pub live_id: String,
    pub video_id: String,
    /// STARTED | ...
    pub live_status: String,
    pub p2p: bool,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawLive {
    meta: RawMeta,
    live: RawLiveInfo,
    media: Vec<RawMedia>,
}
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawMeta {
    #[serde(deserialize_with = "nn")]
    video_id: String,
    #[serde(deserialize_with = "nn")]
    live_id: String,
    #[serde(deserialize_with = "nn")]
    p2p: bool,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct RawLiveInfo {
    #[serde(deserialize_with = "nn")]
    status: String,
}
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawMedia {
    #[serde(deserialize_with = "nn")]
    media_id: String,
    path: Option<String>,
    #[serde(deserialize_with = "nn")]
    encoding_track: Vec<RawTrack>,
}
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawTrack {
    #[serde(deserialize_with = "nn")]
    encoding_track_id: String,
    path: Option<String>,
    #[serde(deserialize_with = "nn")]
    video_width: i64,
    #[serde(deserialize_with = "nn")]
    video_height: i64,
    #[serde(deserialize_with = "nn")]
    video_bit_rate: i64,
    #[serde(deserialize_with = "nn")]
    audio_bit_rate: i64,
    video_frame_rate: Option<String>,
    #[serde(deserialize_with = "nn")]
    video_codec: String,
    #[serde(deserialize_with = "nn")]
    audio_only: bool,
}

impl LivePlayback {
    pub fn parse(json: &str) -> Result<LivePlayback> {
        let raw: RawLive = serde_json::from_str(json).map_err(|e| Error::Parse(format!("livePlaybackJson: {e}")))?;
        let hls = raw.media.iter().find(|m| m.media_id == "HLS" && m.path.is_some());
        let master_url = hls
            .and_then(|m| m.path.clone())
            .or_else(|| raw.media.iter().find_map(|m| m.path.clone()))
            .ok_or_else(|| Error::Parse("no media path in livePlaybackJson".into()))?;
        let llhls_url = raw.media.iter().find(|m| m.media_id == "LLHLS").and_then(|m| m.path.clone());
        let variants = hls
            .map(|m| {
                m.encoding_track
                    .iter()
                    .map(|t| LiveVariant {
                        id: t.encoding_track_id.clone(),
                        width: t.video_width,
                        height: t.video_height,
                        video_bitrate: t.video_bit_rate,
                        audio_bitrate: t.audio_bit_rate,
                        frame_rate: t.video_frame_rate.as_deref().and_then(|f| f.parse().ok()).unwrap_or(0.0),
                        video_codec: t.video_codec.clone(),
                        audio_only: t.audio_only,
                        path: t.path.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(LivePlayback {
            master_url,
            llhls_url,
            variants,
            live_id: raw.meta.live_id,
            video_id: raw.meta.video_id,
            live_status: raw.live.status,
            p2p: raw.meta.p2p,
        })
    }
    /// Video variants sorted best first.
    pub fn video_variants(&self) -> Vec<&LiveVariant> {
        let mut v: Vec<_> = self.variants.iter().filter(|v| !v.audio_only).collect();
        v.sort_by_key(|v| std::cmp::Reverse(v.height));
        v
    }
}

// ---------- VOD / clip ----------
/// Progressive MP4 rendition (video+AAC audio muxed, HTTP range supported by CDN).
#[derive(Debug, Clone, Default)]
pub struct VodProgressive {
    pub quality_id: String,
    pub width: i64,
    pub height: i64,
    pub bandwidth: i64,
    pub fps: f32,
    pub url: String,
}
/// HLS (MPEG-TS) rendition.
#[derive(Debug, Clone, Default)]
pub struct VodHls {
    pub quality_id: String,
    pub width: i64,
    pub height: i64,
    pub bandwidth: i64,
    pub fps: f32,
    /// Media playlist (m3u8) for this rendition.
    pub playlist_url: String,
}
#[derive(Debug, Clone, Default)]
pub struct VodPlayback {
    /// HLS master playlist (TS segments), if offered.
    pub hls_master: Option<String>,
    pub hls: Vec<VodHls>,
    pub progressive: Vec<VodProgressive>,
}
impl VodPlayback {
    /// Parse the neonplayer `vodplay/v2/playback` JSON body.
    pub fn parse(json: &str) -> Result<VodPlayback> {
        parse_vod_playback(json)
    }
    /// Best progressive MP4 (highest resolution).
    pub fn best_progressive(&self) -> Option<&VodProgressive> {
        self.progressive.iter().max_by_key(|p| (p.height, p.bandwidth))
    }
    /// Progressive MP4 with the largest height <= `max_height` (falls back to the lowest).
    pub fn progressive_for(&self, max_height: i64) -> Option<&VodProgressive> {
        self.progressive
            .iter()
            .filter(|p| p.height <= max_height)
            .max_by_key(|p| p.height)
            .or_else(|| self.progressive.iter().min_by_key(|p| p.height))
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Mpd {
    period: Vec<MpdPeriod>,
}
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct MpdPeriod {
    adaptation_set: Vec<MpdSet>,
}
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct MpdSet {
    mime_type: Option<String>,
    other_attributes: BTreeMap<String, String>,
    representation: Vec<MpdRep>,
}
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct MpdRep {
    #[serde(deserialize_with = "nn")]
    id: String,
    #[serde(deserialize_with = "nn")]
    bandwidth: i64,
    width: Option<i64>,
    height: Option<i64>,
    frame_rate: Option<String>,
    other_attributes: BTreeMap<String, String>,
    #[serde(rename = "baseURL")]
    base_url: Vec<MpdUrl>,
    any: Vec<MpdLabel>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct MpdUrl {
    value: Option<String>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct MpdLabel {
    kind: Option<String>,
    value: Option<String>,
}

pub(crate) fn parse_vod_playback(json: &str) -> Result<VodPlayback> {
    let mpd: Mpd = serde_json::from_str(json).map_err(|e| Error::Parse(format!("vod playback: {e}")))?;
    let mut out = VodPlayback::default();
    for set in mpd.period.iter().flat_map(|p| &p.adaptation_set) {
        let mime = set.mime_type.as_deref().unwrap_or("");
        if mime == "video/mp2t" && out.hls_master.is_none() {
            out.hls_master = set.other_attributes.get("m3u").cloned();
        }
        for r in &set.representation {
            let quality_id = r
                .any
                .iter()
                .find(|l| l.kind.as_deref() == Some("qualityId"))
                .and_then(|l| l.value.clone())
                .unwrap_or_else(|| r.id.clone());
            let (width, height) = (r.width.unwrap_or(0), r.height.unwrap_or(0));
            let fps = r.frame_rate.as_deref().and_then(|f| f.parse().ok()).unwrap_or(0.0);
            match mime {
                "video/mp4" => {
                    if let Some(url) = r.base_url.first().and_then(|u| u.value.clone()) {
                        out.progressive.push(VodProgressive { quality_id, width, height, bandwidth: r.bandwidth, fps, url });
                    }
                }
                "video/mp2t" => {
                    if let Some(u) = r.other_attributes.get("m3u") {
                        out.hls.push(VodHls { quality_id, width, height, bandwidth: r.bandwidth, fps, playlist_url: u.clone() });
                    }
                }
                _ => {}
            }
        }
    }
    if out.progressive.is_empty() && out.hls_master.is_none() {
        return Err(Error::Parse("no playable renditions".into()));
    }
    Ok(out)
}
