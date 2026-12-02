//! Typed, tolerant response structs. Missing or `null` fields become defaults.
use super::client::{cursor_params, Params};
use super::play::LivePlayback;
use serde::{Deserialize, Deserializer};
use std::collections::BTreeMap;

/// `null` -> Default (serde's `default` only covers missing keys).
pub(crate) fn nn<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// Cursor-paged list (`page.next` holds the params for the next request).
#[derive(Debug, Clone, Deserialize)]
#[serde(default, bound(deserialize = "T: Deserialize<'de>"))]
pub struct Page<T> {
    #[serde(deserialize_with = "nn")]
    pub size: i64,
    pub page: PageCursor,
    #[serde(deserialize_with = "nn")]
    pub data: Vec<T>,
}
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct PageCursor {
    pub next: Option<BTreeMap<String, serde_json::Value>>,
    pub prev: Option<BTreeMap<String, serde_json::Value>>,
}
impl<T> Default for Page<T> {
    fn default() -> Self {
        Page { size: 0, page: PageCursor::default(), data: Vec::new() }
    }
}
impl<T> Default for PagedList<T> {
    fn default() -> Self {
        PagedList { page: 0, size: 0, total_count: 0, total_pages: 0, data: Vec::new() }
    }
}
impl<T> Page<T> {
    pub fn has_next(&self) -> bool {
        self.page.next.is_some()
    }
    /// Params to pass to the same call for the next page (empty when none).
    pub fn next_params(&self) -> Params {
        cursor_params(&self.page.next)
    }
}

/// Page-number paged list (VOD list).
#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase", bound(deserialize = "T: Deserialize<'de>"))]
pub struct PagedList<T> {
    #[serde(deserialize_with = "nn")]
    pub page: i64,
    #[serde(deserialize_with = "nn")]
    pub size: i64,
    #[serde(deserialize_with = "nn")]
    pub total_count: i64,
    #[serde(deserialize_with = "nn")]
    pub total_pages: i64,
    #[serde(deserialize_with = "nn")]
    pub data: Vec<T>,
}
impl<T> PagedList<T> {
    pub fn has_next(&self) -> bool {
        self.page + 1 < self.total_pages
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ChannelInfo {
    #[serde(deserialize_with = "nn")]
    pub channel_id: String,
    #[serde(deserialize_with = "nn")]
    pub channel_name: String,
    pub channel_image_url: Option<String>,
    #[serde(deserialize_with = "nn")]
    pub verified_mark: bool,
    pub verified_mark_type: Option<String>,
    // full channel info only:
    pub channel_type: Option<String>,
    pub channel_description: Option<String>,
    #[serde(deserialize_with = "nn")]
    pub follower_count: i64,
    #[serde(deserialize_with = "nn")]
    pub open_live: bool,
}

/// Live as listed (lives, home, category, search, following).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LiveSummary {
    #[serde(deserialize_with = "nn")]
    pub live_id: i64,
    #[serde(deserialize_with = "nn")]
    pub live_title: String,
    /// Contains `{type}`; use [`LiveSummary::thumbnail`].
    pub live_image_url: Option<String>,
    #[serde(deserialize_with = "nn")]
    pub concurrent_user_count: i64,
    #[serde(deserialize_with = "nn")]
    pub open_date: String,
    #[serde(deserialize_with = "nn")]
    pub adult: bool,
    #[serde(deserialize_with = "nn")]
    pub tags: Vec<String>,
    pub category_type: Option<String>,
    pub live_category: Option<String>,
    pub live_category_value: Option<String>,
    /// Present in search results and some lists only; always present in live-detail.
    pub chat_channel_id: Option<String>,
    pub channel_id: Option<String>,
    pub channel: Option<ChannelInfo>,
    /// Raw playback JSON (only in `home_recommended().top_recommended_lives`).
    pub live_playback_json: Option<String>,
}
impl LiveSummary {
    /// `size` is one of 144, 270, 480, 720, 1080.
    pub fn thumbnail(&self, size: u32) -> Option<String> {
        self.live_image_url.as_ref().map(|u| u.replace("{type}", &size.to_string()))
    }
    /// Channel id from `channel` or the flat `channelId`.
    pub fn channel_id(&self) -> &str {
        match (&self.channel, &self.channel_id) {
            (Some(c), _) if !c.channel_id.is_empty() => &c.channel_id,
            (_, Some(i)) => i,
            _ => "",
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LiveDetail {
    #[serde(deserialize_with = "nn")]
    pub live_id: i64,
    #[serde(deserialize_with = "nn")]
    pub live_title: String,
    /// "OPEN" while live, "CLOSE" otherwise.
    #[serde(deserialize_with = "nn")]
    pub status: String,
    pub live_image_url: Option<String>,
    #[serde(deserialize_with = "nn")]
    pub concurrent_user_count: i64,
    #[serde(deserialize_with = "nn")]
    pub accumulate_count: i64,
    #[serde(deserialize_with = "nn")]
    pub open_date: String,
    pub close_date: Option<String>,
    #[serde(deserialize_with = "nn")]
    pub adult: bool,
    #[serde(deserialize_with = "nn")]
    pub tags: Vec<String>,
    pub chat_channel_id: Option<String>,
    pub category_type: Option<String>,
    pub live_category: Option<String>,
    pub live_category_value: Option<String>,
    #[serde(deserialize_with = "nn")]
    pub chat_active: bool,
    /// ALL | FOLLOWER | MANAGER | SUBSCRIBER
    pub chat_available_group: Option<String>,
    pub chat_available_condition: Option<String>,
    #[serde(deserialize_with = "nn")]
    pub clip_active: bool,
    #[serde(deserialize_with = "nn")]
    pub time_machine_active: bool,
    pub live_playback_json: Option<String>,
    pub channel: Option<ChannelInfo>,
}
impl LiveDetail {
    pub fn is_open(&self) -> bool {
        self.status == "OPEN"
    }
    /// Parse `livePlaybackJson` (master HLS url + variants).
    pub fn playback(&self) -> super::Result<LivePlayback> {
        match &self.live_playback_json {
            Some(j) => LivePlayback::parse(j),
            None => Err(super::Error::Parse("livePlaybackJson missing (offline or restricted)".into())),
        }
    }
}

/// Polling status (cheap). Same key fields as live-detail without playback.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LiveStatus {
    #[serde(deserialize_with = "nn")]
    pub live_title: String,
    #[serde(deserialize_with = "nn")]
    pub status: String,
    #[serde(deserialize_with = "nn")]
    pub concurrent_user_count: i64,
    #[serde(deserialize_with = "nn")]
    pub adult: bool,
    pub chat_channel_id: Option<String>,
    pub live_category_value: Option<String>,
    #[serde(deserialize_with = "nn")]
    pub chat_active: bool,
    pub channel_id: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Streamer {
    #[serde(deserialize_with = "nn")]
    pub open_live: bool,
}

/// Item of followings/live and followings. UNVERIFIED shape (needs login): all optional.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FollowingItem {
    #[serde(deserialize_with = "nn")]
    pub channel_id: String,
    pub channel: Option<ChannelInfo>,
    pub streamer: Option<Streamer>,
    pub live_info: Option<LiveSummary>,
}
impl FollowingItem {
    pub fn is_live(&self) -> bool {
        self.streamer.as_ref().map(|s| s.open_live).unwrap_or(false)
            || self.live_info.as_ref().map(|l| l.live_id != 0).unwrap_or(false)
    }
}
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FollowingList {
    #[serde(deserialize_with = "nn")]
    pub total_count: i64,
    #[serde(deserialize_with = "nn")]
    pub total_pages: i64,
    #[serde(deserialize_with = "nn")]
    pub following_list: Vec<FollowingItem>,
}
impl FollowingList {
    pub fn live_only(&self) -> impl Iterator<Item = &FollowingItem> {
        self.following_list.iter().filter(|f| f.is_live())
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HomeLives {
    #[serde(deserialize_with = "nn")]
    pub streaming_live_list: Vec<LiveSummary>,
    #[serde(deserialize_with = "nn")]
    pub top_recommendation_live_list: Vec<LiveSummary>,
    #[serde(deserialize_with = "nn")]
    pub latest_video_list: Vec<Video>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RecommendedGroup {
    /// e.g. LIVE_PERSONAL_RECOMMENDED, CLIP_PERSONAL_RECOMMENDED, CATEGORY_PERSONAL_RECOMMENDED, LIVE
    #[serde(rename = "type", deserialize_with = "nn")]
    pub kind: String,
    #[serde(deserialize_with = "nn")]
    pub title: String,
    #[serde(deserialize_with = "nn")]
    pub lives: Vec<LiveSummary>,
    #[serde(deserialize_with = "nn")]
    pub clips: Vec<Clip>,
    #[serde(deserialize_with = "nn")]
    pub categories: Vec<Category>,
}
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HomeRecommended {
    #[serde(deserialize_with = "nn")]
    pub top_recommended_lives: Vec<LiveSummary>,
    #[serde(deserialize_with = "nn")]
    pub recommended_contents: Vec<RecommendedGroup>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Category {
    /// GAME | SPORTS | ETC
    #[serde(deserialize_with = "nn")]
    pub category_type: String,
    #[serde(deserialize_with = "nn")]
    pub category_id: String,
    #[serde(deserialize_with = "nn")]
    pub category_value: String,
    pub poster_image_url: Option<String>,
    #[serde(deserialize_with = "nn")]
    pub open_live_count: i64,
    #[serde(deserialize_with = "nn")]
    pub concurrent_user_count: i64,
    #[serde(deserialize_with = "nn")]
    pub new_category: bool,
    #[serde(deserialize_with = "nn")]
    pub tags: Vec<String>,
}

/// VOD (list item and v3 detail; detail adds `in_key`, `vod_status`).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Video {
    #[serde(deserialize_with = "nn")]
    pub video_no: i64,
    /// null in some list rows (restricted); detail has it.
    pub video_id: Option<String>,
    #[serde(deserialize_with = "nn")]
    pub video_title: String,
    /// REPLAY | UPLOAD | ...
    #[serde(deserialize_with = "nn")]
    pub video_type: String,
    #[serde(deserialize_with = "nn")]
    pub publish_date: String,
    pub thumbnail_image_url: Option<String>,
    /// seconds
    #[serde(deserialize_with = "nn")]
    pub duration: i64,
    #[serde(deserialize_with = "nn")]
    pub read_count: i64,
    pub video_category: Option<String>,
    pub video_category_value: Option<String>,
    #[serde(deserialize_with = "nn")]
    pub adult: bool,
    #[serde(deserialize_with = "nn")]
    pub tags: Vec<String>,
    pub channel: Option<ChannelInfo>,
    pub in_key: Option<String>,
    pub vod_status: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Clip {
    #[serde(rename = "clipUID", deserialize_with = "nn")]
    pub clip_uid: String,
    pub video_id: Option<String>,
    #[serde(deserialize_with = "nn")]
    pub clip_title: String,
    pub owner_channel_id: Option<String>,
    pub owner_channel: Option<ChannelInfo>,
    pub thumbnail_image_url: Option<String>,
    pub clip_category: Option<String>,
    /// seconds
    #[serde(deserialize_with = "nn")]
    pub duration: i64,
    #[serde(deserialize_with = "nn")]
    pub adult: bool,
    #[serde(deserialize_with = "nn")]
    pub created_date: String,
    #[serde(deserialize_with = "nn")]
    pub read_count: i64,
    pub vod_status: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ClipPlayInfo {
    #[serde(deserialize_with = "nn")]
    pub content_id: String,
    pub video_id: Option<String>,
    pub in_key: Option<String>,
    #[serde(deserialize_with = "nn")]
    pub content_title: String,
    pub vod_status: Option<String>,
    #[serde(deserialize_with = "nn")]
    pub adult: bool,
    #[serde(deserialize_with = "nn")]
    pub read_count: i64,
    pub owner_channel: Option<ChannelInfo>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct SearchLive {
    pub live: LiveSummary,
    pub channel: Option<ChannelInfo>,
}
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct SearchVideo {
    pub video: Video,
    pub channel: Option<ChannelInfo>,
}
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct SearchChannel {
    pub channel: ChannelInfo,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ChatAccessToken {
    #[serde(deserialize_with = "nn")]
    pub access_token: String,
    pub extra_token: Option<String>,
    #[serde(deserialize_with = "nn")]
    pub real_name_auth: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UserStatus {
    #[serde(deserialize_with = "nn")]
    pub logged_in: bool,
    #[serde(deserialize_with = "nn")]
    pub has_profile: bool,
    pub user_id_hash: Option<String>,
    pub nickname: Option<String>,
    pub profile_image_url: Option<String>,
}
