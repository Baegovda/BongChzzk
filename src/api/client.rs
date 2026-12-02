use super::types::*;
use super::play::{self, LivePlayback, VodPlayback};
use super::Result;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::time::Duration;

pub const API_BASE: &str = "https://api.chzzk.naver.com";
pub const COMM_BASE: &str = "https://comm-api.game.naver.com/nng_main";
const VOD_PLAY_BASE: &str = "https://apis.naver.com/neonplayer/vodplay/v2/playback";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36 Mozilla/5.0";

/// Query parameters for the next page (taken from `Page::next`), or for the first page (empty).
pub type Params = Vec<(String, String)>;

#[derive(Debug)]
pub enum Error {
    /// Network / transport failure.
    Http(String),
    /// Server answered `code` (HTTP status or envelope code), e.g. 401 = login required.
    Api { code: i64, message: String },
    /// JSON did not parse / expected field missing.
    Parse(String),
}
impl Error {
    pub fn needs_login(&self) -> bool {
        matches!(self, Error::Api { code: 401 | 403, .. })
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Http(s) => write!(f, "network error: {s}"),
            Error::Api { code, message } => write!(f, "api error {code}: {message}"),
            Error::Parse(s) => write!(f, "parse error: {s}"),
        }
    }
}
impl std::error::Error for Error {}

#[derive(Deserialize)]
struct Envelope<T> {
    #[serde(default)]
    code: i64,
    #[serde(default)]
    message: Option<String>,
    content: Option<T>,
}

/// Parse a `{code,message,content}` envelope body. Public for tests.
pub fn parse_envelope<T: DeserializeOwned>(body: &str) -> Result<T> {
    let env: Envelope<T> = serde_json::from_str(body).map_err(|e| Error::Parse(e.to_string()))?;
    if env.code != 200 {
        return Err(Error::Api { code: env.code, message: env.message.unwrap_or_default() });
    }
    env.content.ok_or_else(|| Error::Parse("empty content".into()))
}

#[derive(Clone)]
pub struct Client {
    agent: ureq::Agent,
    cookie: Option<String>,
}

impl Default for Client {
    fn default() -> Self {
        Self::new(None)
    }
}

fn q(v: &[(String, String)]) -> impl Iterator<Item = (&str, &str)> {
    v.iter().map(|(k, s)| (k.as_str(), s.as_str()))
}

/// Build a query: fixed pairs, then cursor params (which override same-named keys).
fn mk(pairs: Vec<(&str, String)>, next: &Params) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    for (k, v) in next {
        out.retain(|(e, _)| e != k);
        out.push((k.clone(), v.clone()));
    }
    out
}
const NONE: &Params = &Vec::new();

impl Client {
    /// `cookie` = raw Cookie header value, e.g. `NID_AUT=...; NID_SES=...` (None = anonymous).
    pub fn new(cookie: Option<String>) -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(20)))
            .user_agent(UA)
            .build()
            .into();
        Client { agent, cookie: cookie.filter(|c| !c.trim().is_empty()) }
    }
    pub fn with_nid(nid_aut: &str, nid_ses: &str) -> Self {
        Self::new(Some(format!("NID_AUT={nid_aut}; NID_SES={nid_ses}")))
    }
    pub fn set_cookie(&mut self, cookie: Option<String>) {
        self.cookie = cookie.filter(|c| !c.trim().is_empty());
    }
    pub fn is_logged_in_configured(&self) -> bool {
        self.cookie.is_some()
    }

    fn get_text(&self, url: &str, query: &[(String, String)], accept: &str) -> Result<(u16, String)> {
        let mut req = self
            .agent
            .get(url)
            .header("Accept", accept)
            .header("Origin", "https://chzzk.naver.com")
            .header("Referer", "https://chzzk.naver.com/");
        if let Some(c) = &self.cookie {
            req = req.header("Cookie", c.as_str());
        }
        let mut resp = req.query_pairs(q(query)).call().map_err(|e| Error::Http(e.to_string()))?;
        let status = resp.status().as_u16();
        let body = resp
            .body_mut()
            .with_config()
            .limit(64 * 1024 * 1024)
            .read_to_string()
            .map_err(|e| Error::Http(e.to_string()))?;
        Ok((status, body))
    }

    /// GET a `{code,content}` endpoint and return typed `content`.
    pub fn get<T: DeserializeOwned>(&self, base: &str, path: &str, query: &[(String, String)]) -> Result<T> {
        let (status, body) = self.get_text(&format!("{base}{path}"), query, "application/json")?;
        match parse_envelope(&body) {
            Err(Error::Parse(_)) if status >= 400 => {
                Err(Error::Api { code: status as i64, message: body.chars().take(120).collect() })
            }
            r => r,
        }
    }
    fn api<T: DeserializeOwned>(&self, path: &str, query: &[(String, String)]) -> Result<T> {
        self.get(API_BASE, path, query)
    }

    // ---------- lives ----------
    pub fn live_detail(&self, channel_id: &str) -> Result<LiveDetail> {
        self.api(&format!("/service/v3/channels/{channel_id}/live-detail"), &[])
    }
    /// Light polling endpoint (title/viewers/status/chat state) — use for "is live" checks.
    pub fn live_status(&self, channel_id: &str) -> Result<LiveStatus> {
        self.api(&format!("/polling/v3.1/channels/{channel_id}/live-status"), &[])
    }
    /// Live detail + parsed playback (master url, variants) in one call.
    pub fn live_playback(&self, channel_id: &str) -> Result<(LiveDetail, LivePlayback)> {
        let d = self.live_detail(channel_id)?;
        let p = d.playback()?;
        Ok((d, p))
    }
    /// Popular lives. First page: `Params::new()`. Next: `page.next_params()`.
    pub fn lives(&self, size: u32, next: &Params) -> Result<Page<LiveSummary>> {
        let qs = mk(vec![("size", size.to_string()), ("sortType", "POPULAR".into())], next);
        self.api("/service/v1/lives", &qs)
    }
    /// Logged-in. Following channels with live info (`followingList`).
    pub fn following_lives(&self) -> Result<FollowingList> {
        self.api("/service/v1/channels/followings/live", &[])
    }
    /// Logged-in. All followed channels, page-number paging (page from 0).
    pub fn followings(&self, page: u32, size: u32) -> Result<FollowingList> {
        self.api(
            "/service/v1/channels/followings",
            &mk(vec![("page", page.to_string()), ("size", size.to_string()), ("sortType", "FOLLOW".into())], NONE),
        )
    }
    /// Home: top 50 lives by viewers (+ latest videos).
    pub fn home_lives(&self) -> Result<HomeLives> {
        self.api("/service/v1/home/lives", &[])
    }
    /// Home: recommended groups (personalised if logged in).
    pub fn home_recommended(&self) -> Result<HomeRecommended> {
        self.api("/service/v1/home/recommended", &[])
    }

    // ---------- categories ----------
    pub fn categories(&self, size: u32, next: &Params) -> Result<Page<Category>> {
        let qs = mk(vec![("size", size.to_string())], next);
        self.api("/service/v1/categories/live", &qs)
    }
    pub fn category_info(&self, category_type: &str, category_id: &str) -> Result<Category> {
        self.api(&format!("/service/v1/categories/{category_type}/{category_id}/info"), &[])
    }
    pub fn category_lives(&self, category_type: &str, category_id: &str, size: u32, next: &Params) -> Result<Page<LiveSummary>> {
        let qs = mk(vec![("size", size.to_string())], next);
        self.api(&format!("/service/v2/categories/{category_type}/{category_id}/lives"), &qs)
    }
    pub fn category_clips(&self, category_type: &str, category_id: &str, size: u32, next: &Params) -> Result<Page<Clip>> {
        let qs = mk(vec![("size", size.to_string()), ("filterType", "ALL".into()), ("orderType", "POPULAR".into())], next);
        self.api(&format!("/service/v1/categories/{category_type}/{category_id}/clips"), &qs)
    }

    // ---------- channel / VOD / clips ----------
    pub fn channel(&self, channel_id: &str) -> Result<ChannelInfo> {
        self.api(&format!("/service/v1/channels/{channel_id}"), &[])
    }
    /// Channel VODs, page-number paging (page from 0). `sort`: LATEST | POPULAR.
    pub fn channel_videos(&self, channel_id: &str, page: u32, size: u32, sort: &str) -> Result<PagedList<Video>> {
        self.api(
            &format!("/service/v1/channels/{channel_id}/videos"),
            &mk(vec![("sortType", sort.into()), ("pagingType", "PAGE".into()), ("page", page.to_string()), ("size", size.to_string())], NONE),
        )
    }
    /// Recommended VODs (cursor paging).
    pub fn recommended_videos(&self, size: u32, next: &Params) -> Result<Page<Video>> {
        let qs = mk(vec![("size", size.to_string())], next);
        self.api("/service/v1/home/videos", &qs)
    }
    /// VOD detail incl. `in_key` + `video_id` needed for playback.
    pub fn video(&self, video_no: i64) -> Result<Video> {
        self.api(&format!("/service/v3/videos/{video_no}"), &[])
    }
    /// Resolve VOD playback (MP4 renditions + HLS) from a `Video` (needs video_id + in_key).
    pub fn vod_playback(&self, video_id: &str, in_key: &str) -> Result<VodPlayback> {
        let (status, body) = self.get_text(&format!("{VOD_PLAY_BASE}/{video_id}"), &mk(vec![("key", in_key.to_string())], NONE), "application/json")?;
        if status != 200 {
            return Err(Error::Api { code: status as i64, message: body.chars().take(120).collect() });
        }
        play::parse_vod_playback(&body)
    }
    /// Convenience: video(video_no) then vod_playback.
    pub fn video_playback(&self, video_no: i64) -> Result<(Video, VodPlayback)> {
        let v = self.video(video_no)?;
        let (id, key) = match (&v.video_id, &v.in_key) {
            (Some(i), Some(k)) => (i.clone(), k.clone()),
            _ => return Err(Error::Api { code: 403, message: "video has no videoId/inKey (login/age restriction?)".into() }),
        };
        let p = self.vod_playback(&id, &key)?;
        Ok((v, p))
    }
    /// Channel clips (cursor paging). `order`: POPULAR | RECENT.
    pub fn channel_clips(&self, channel_id: &str, size: u32, order: &str, next: &Params) -> Result<Page<Clip>> {
        let qs = mk(vec![("size", size.to_string()), ("filterType", "ALL".into()), ("orderType", order.into())], next);
        self.api(&format!("/service/v1/channels/{channel_id}/clips"), &qs)
    }
    pub fn clip_detail(&self, clip_uid: &str) -> Result<Clip> {
        self.api(&format!("/service/v1/clips/{clip_uid}/detail"), &[])
    }
    /// Clip play info (video_id + in_key + owner channel).
    pub fn clip_play_info(&self, clip_uid: &str) -> Result<ClipPlayInfo> {
        self.api(&format!("/service/v1/play-info/clip/{clip_uid}"), &[])
    }
    pub fn clip_playback(&self, clip_uid: &str) -> Result<(ClipPlayInfo, VodPlayback)> {
        let i = self.clip_play_info(clip_uid)?;
        let (id, key) = match (&i.video_id, &i.in_key) {
            (Some(i), Some(k)) => (i.clone(), k.clone()),
            _ => return Err(Error::Api { code: 403, message: "clip has no videoId/inKey".into() }),
        };
        let p = self.vod_playback(&id, &key)?;
        Ok((i, p))
    }

    // ---------- search ----------
    pub fn search_lives(&self, keyword: &str, size: u32, next: &Params) -> Result<Page<SearchLive>> {
        let qs = mk(vec![("keyword", keyword.to_string()), ("size", size.to_string())], next);
        self.api("/service/v1/search/lives", &qs)
    }
    pub fn search_videos(&self, keyword: &str, size: u32, next: &Params) -> Result<Page<SearchVideo>> {
        let qs = mk(vec![("keyword", keyword.to_string()), ("size", size.to_string())], next);
        self.api("/service/v1/search/videos", &qs)
    }
    pub fn search_channels(&self, keyword: &str, size: u32, next: &Params) -> Result<Page<SearchChannel>> {
        let qs = mk(vec![("keyword", keyword.to_string()), ("size", size.to_string())], next);
        self.api("/service/v1/search/channels", &qs)
    }

    // ---------- comm-api (nng_main) ----------
    /// Chat websocket access token for `chat_channel_id` (live-detail.chatChannelId). Anonymous works for reading.
    pub fn chat_access_token(&self, chat_channel_id: &str) -> Result<ChatAccessToken> {
        self.get(COMM_BASE, "/v1/chats/access-token", &mk(vec![("channelId", chat_channel_id.to_string()), ("chatType", "STREAMING".into())], NONE))
    }
    /// Logged-in user status (`logged_in` false when cookie missing/expired).
    pub fn user_status(&self) -> Result<UserStatus> {
        self.get(COMM_BASE, "/v1/user/getUserStatus", &[])
    }
}

/// Flatten a `next` cursor object into `Params`.
pub(super) fn cursor_params(next: &Option<BTreeMap<String, serde_json::Value>>) -> Params {
    next.as_ref()
        .map(|m| {
            m.iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, v)| (k.clone(), v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())))
                .collect()
        })
        .unwrap_or_default()
}
