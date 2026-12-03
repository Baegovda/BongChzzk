//! HLS playlists (master + media) and a tiny blocking HTTP helper.

use std::time::Duration;

pub const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Safari/537.36";

#[derive(Clone, Debug, PartialEq)]
pub struct Variant {
    /// "720p", "1080p" ... (from RESOLUTION height, or the URL path).
    pub name: String,
    pub url: String,
    pub bandwidth: u64,
    pub width: u32,
    pub height: u32,
    pub fps: f32,
}

#[derive(Clone, Debug)]
pub struct Segment {
    pub seq: u64,
    pub url: String,
    pub duration: f64,
    pub map_url: Option<String>,
    pub discontinuity: bool,
}

#[derive(Clone, Debug, Default)]
pub struct MediaPlaylist {
    pub target_duration: f64,
    pub media_sequence: u64,
    pub segments: Vec<Segment>,
    pub endlist: bool,
}

#[derive(Debug)]
pub struct HttpError {
    pub status: Option<u16>,
    pub msg: String,
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.status {
            Some(s) => write!(f, "HTTP {s}: {}", self.msg),
            None => write!(f, "{}", self.msg),
        }
    }
}

impl HttpError {
    /// 401/403/404/410 on a tokenized CDN URL almost always means the token expired.
    pub fn looks_expired(&self) -> bool {
        matches!(self.status, Some(401 | 403 | 404 | 410))
    }
}

pub struct Http {
    agent: ureq::Agent,
}

impl Http {
    pub fn new() -> Self {
        let cfg = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_global(Some(Duration::from_secs(15)))
            .http_status_as_error(false)
            .build();
        Http { agent: ureq::Agent::new_with_config(cfg) }
    }

    pub fn get(&self, url: &str) -> Result<Vec<u8>, HttpError> {
        let mut resp = self
            .agent
            .get(url)
            .header("User-Agent", UA)
            .call()
            .map_err(|e| HttpError { status: None, msg: e.to_string() })?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(HttpError { status: Some(status), msg: "bad status".into() });
        }
        resp.body_mut()
            .with_config()
            .limit(64 * 1024 * 1024)
            .read_to_vec()
            .map_err(|e| HttpError { status: None, msg: e.to_string() })
    }

    /// Bytes [start, end) via an HTTP Range request (206 required unless start == 0).
    pub fn get_range(&self, url: &str, start: u64, end: u64) -> Result<Vec<u8>, HttpError> {
        let mut resp = self
            .agent
            .get(url)
            .header("User-Agent", UA)
            .header("Range", &format!("bytes={}-{}", start, end.saturating_sub(1)))
            .call()
            .map_err(|e| HttpError { status: None, msg: e.to_string() })?;
        let status = resp.status().as_u16();
        if status != 206 && !(status == 200 && start == 0) {
            return Err(HttpError { status: Some(status), msg: "range request refused".into() });
        }
        use std::io::Read;
        let want = end - start;
        let mut v = Vec::with_capacity(want as usize);
        resp.body_mut()
            .as_reader()
            .take(want)
            .read_to_end(&mut v)
            .map_err(|e| HttpError { status: None, msg: e.to_string() })?;
        Ok(v)
    }

    pub fn get_text(&self, url: &str) -> Result<String, HttpError> {
        let b = self.get(url)?;
        String::from_utf8(b).map_err(|e| HttpError { status: None, msg: e.to_string() })
    }
}

/// RFC 3986 reference resolution (enough for HLS). The base query is ignored, which matters
/// for Chzzk: its master URL query contains '/' characters.
pub fn join_url(base: &str, rel: &str) -> String {
    let rel = rel.trim();
    // Absolute URL?
    if let Some(colon) = rel.find(':') {
        let scheme = &rel[..colon];
        if !scheme.is_empty()
            && scheme.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.')
            && !rel[..colon].contains('/')
            && rel[colon..].starts_with("://")
        {
            return rel.to_string();
        }
    }
    let base_noq = base.split(['?', '#']).next().unwrap_or(base);
    let (scheme, rest) = match base_noq.find("://") {
        Some(i) => (&base_noq[..i], &base_noq[i + 3..]),
        None => ("https", base_noq),
    };
    if let Some(r) = rel.strip_prefix("//") {
        return format!("{scheme}://{r}");
    }
    let (authority, base_path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if rel.starts_with('?') {
        return format!("{scheme}://{authority}{base_path}{rel}");
    }
    let (rel_path, rel_tail) = match rel.find(['?', '#']) {
        Some(i) => (&rel[..i], &rel[i..]),
        None => (rel, ""),
    };
    let merged = if rel_path.starts_with('/') {
        rel_path.to_string()
    } else {
        let dir = match base_path.rfind('/') {
            Some(i) => &base_path[..=i],
            None => "/",
        };
        format!("{dir}{rel_path}")
    };
    // remove_dot_segments
    let mut out: Vec<&str> = Vec::new();
    let segs: Vec<&str> = merged.split('/').collect();
    for (i, s) in segs.iter().enumerate() {
        let last = i + 1 == segs.len();
        match *s {
            "." => {
                if last {
                    out.push("");
                }
            }
            ".." => {
                if out.len() > 1 {
                    out.pop();
                }
                if last {
                    out.push("");
                }
            }
            _ => out.push(s),
        }
    }
    let mut path = out.join("/");
    if !path.starts_with('/') {
        path.insert(0, '/');
    }
    format!("{scheme}://{authority}{path}{rel_tail}")
}

fn attr<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    // Parse KEY=VALUE,KEY="VALUE" attribute lists.
    let mut rest = line;
    while !rest.is_empty() {
        let eq = rest.find('=')?;
        let k = rest[..eq].trim().trim_start_matches(',');
        let after = &rest[eq + 1..];
        let (v, next) = if let Some(stripped) = after.strip_prefix('"') {
            let end = stripped.find('"').unwrap_or(stripped.len());
            (&stripped[..end], stripped.get(end + 1..).unwrap_or(""))
        } else {
            let end = after.find(',').unwrap_or(after.len());
            (&after[..end], &after[end..])
        };
        if k.eq_ignore_ascii_case(key) {
            return Some(v);
        }
        rest = next.trim_start_matches(',');
    }
    None
}

pub fn parse_master(text: &str, master_url: &str) -> Vec<Variant> {
    let mut out = Vec::new();
    let mut pending: Option<&str> = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some(a) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            pending = Some(a);
        } else if !line.is_empty() && !line.starts_with('#') {
            if let Some(a) = pending.take() {
                // Only H.264 is decodable here; skip HEVC/AV1/VP9 renditions.
                if let Some(c) = attr(a, "CODECS") {
                    let c = c.to_ascii_lowercase();
                    if c.contains("hvc1") || c.contains("hev1") || c.contains("av01") || c.contains("vp09") || c.contains("vp9") {
                        continue;
                    }
                }
                let url = join_url(master_url, line);
                let bandwidth = attr(a, "BANDWIDTH").and_then(|v| v.parse().ok()).unwrap_or(0);
                let (width, height) = attr(a, "RESOLUTION")
                    .and_then(|r| {
                        let (w, h) = r.split_once(['x', 'X'])?;
                        Some((w.parse().ok()?, h.parse().ok()?))
                    })
                    .unwrap_or((0, 0));
                let fps = attr(a, "FRAME-RATE").and_then(|v| v.parse().ok()).unwrap_or(0.0);
                let name = if height > 0 {
                    format!("{height}p")
                } else {
                    // ".../720p/xxx_chunklist.m3u8"
                    line.split('?')
                        .next()
                        .unwrap_or("")
                        .split('/')
                        .rev()
                        .nth(1)
                        .unwrap_or("auto")
                        .to_string()
                };
                out.push(Variant { name, url, bandwidth, width, height, fps });
            }
        }
    }
    // A master playlist that is actually a media playlist: treat it as a single variant.
    if out.is_empty() && text.contains("#EXTINF") {
        out.push(Variant {
            name: "source".into(),
            url: master_url.to_string(),
            bandwidth: 0,
            width: 0,
            height: 0,
            fps: 0.0,
        });
    }
    out.sort_by(|a, b| b.height.cmp(&a.height).then(b.bandwidth.cmp(&a.bandwidth)));
    out
}

pub fn parse_media(text: &str, url: &str) -> MediaPlaylist {
    let mut pl = MediaPlaylist { target_duration: 2.0, ..Default::default() };
    let mut seq: Option<u64> = None;
    let mut dur = 0.0;
    let mut map: Option<String> = None;
    let mut disc = false;
    for line in text.lines() {
        let line = line.trim();
        if let Some(v) = line.strip_prefix("#EXT-X-TARGETDURATION:") {
            pl.target_duration = v.trim().parse().unwrap_or(2.0);
        } else if let Some(v) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            pl.media_sequence = v.trim().parse().unwrap_or(0);
        } else if let Some(v) = line.strip_prefix("#EXTINF:") {
            dur = v.split(',').next().and_then(|d| d.trim().parse().ok()).unwrap_or(0.0);
        } else if let Some(v) = line.strip_prefix("#EXT-X-MAP:") {
            map = attr(v, "URI").map(|u| join_url(url, u));
        } else if line.starts_with("#EXT-X-DISCONTINUITY") && !line.starts_with("#EXT-X-DISCONTINUITY-SEQUENCE") {
            disc = true;
        } else if line.starts_with("#EXT-X-ENDLIST") {
            pl.endlist = true;
        } else if !line.is_empty() && !line.starts_with('#') {
            let s = seq.unwrap_or(pl.media_sequence);
            pl.segments.push(Segment {
                seq: s,
                url: join_url(url, line),
                duration: dur,
                map_url: map.clone(),
                discontinuity: disc,
            });
            seq = Some(s + 1);
            disc = false;
        }
    }
    pl
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_chzzk() {
        let m = "https://h.net/chzzk/a/b/x_playlist.m3u8?hdnts=st=1~acl=*/b/*~hmac=ff";
        assert_eq!(
            join_url(m, "hdntl=exp=1~acl=*%2Fb%2F*~hmac=aa/720p/c.m3u8"),
            "https://h.net/chzzk/a/b/hdntl=exp=1~acl=*%2Fb%2F*~hmac=aa/720p/c.m3u8"
        );
        assert_eq!(join_url("https://h.net/a/b/c.m3u8", "../d.ts?x=1"), "https://h.net/a/d.ts?x=1");
        assert_eq!(join_url("https://h.net/a/b/c.m3u8", "/d.ts"), "https://h.net/d.ts");
        assert_eq!(join_url("https://h.net/a/c.m3u8", "https://o.net/z"), "https://o.net/z");
    }
}
