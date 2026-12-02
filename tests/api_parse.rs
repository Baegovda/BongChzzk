//! Parses saved real responses (tests/fixtures) with the api module. The module is self-contained,
//! so it is included by path (the crate is a binary, no lib target).
#![allow(dead_code)]
#[path = "../src/api/mod.rs"]
mod api;

use api::*;

fn fx(name: &str) -> String {
    std::fs::read_to_string(format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}
fn env_<T: serde::de::DeserializeOwned>(name: &str) -> T {
    api::parse_envelope(&fx(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn live_detail_and_playback() {
    let d: LiveDetail = env_("live3.json");
    assert!(d.is_open());
    assert!(d.chat_channel_id.as_deref().unwrap().len() >= 4);
    assert!(d.live_id > 0 && d.channel.as_ref().unwrap().channel_id.len() == 32);
    let p = d.playback().unwrap();
    assert!(p.master_url.starts_with("https://") && p.master_url.contains(".m3u8"));
    assert!(p.llhls_url.is_some());
    let v = p.video_variants();
    assert_eq!(v[0].id, "1080p");
    assert_eq!((v[0].width, v[0].height), (1920, 1080));
    assert_eq!(v[0].frame_rate, 60.0);
    assert!(p.variants.iter().any(|v| v.audio_only && v.path.is_some()));
    assert_eq!(p.live_status, "STARTED");
}

#[test]
fn live_status_poll() {
    let s: LiveStatus = env_("status.json");
    assert_eq!(s.status, "OPEN");
    assert!(s.chat_channel_id.is_some());
}

#[test]
fn lives_paging() {
    let p: Page<LiveSummary> = env_("lives.json");
    assert_eq!(p.data.len(), 3);
    assert!(p.has_next());
    let mut next = p.next_params();
    next.sort();
    assert_eq!(next[0].0, "concurrentUserCount");
    assert_eq!(next[1].0, "liveId");
    let l = &p.data[0];
    assert!(l.concurrent_user_count > 0 && !l.live_title.is_empty());
    assert!(l.thumbnail(480).unwrap().contains("image_480.jpg"));
    assert_eq!(l.channel_id().len(), 32);
}

#[test]
fn home() {
    let h: HomeLives = env_("home_lives.json");
    assert_eq!(h.streaming_live_list.len(), 2);
    let r: HomeRecommended = env_("home_rec.json");
    assert!(!r.top_recommended_lives.is_empty());
    assert!(r.top_recommended_lives[0].live_playback_json.is_some());
    assert!(r.recommended_contents.iter().any(|g| !g.lives.is_empty()));
    assert!(r.recommended_contents.iter().any(|g| !g.clips.is_empty() && !g.clips[0].clip_uid.is_empty()));
}

#[test]
fn categories() {
    let c: Page<Category> = env_("cats3.json");
    assert_eq!(c.data.len(), 5);
    assert!(c.data[0].open_live_count > 0 && !c.data[0].category_id.is_empty());
    assert!(c.next_params().iter().any(|(k, v)| k == "categoryId" && v == "League_of_Legends"));
    let i: Category = env_("catinfo.json");
    assert_eq!(i.category_id, "League_of_Legends");
    assert!(!i.tags.is_empty());
}

#[test]
fn channel_videos_clips() {
    let ch: ChannelInfo = env_("channel.json");
    assert_eq!(ch.channel_name, "풍월량");
    assert!(ch.follower_count > 0);
    let v: PagedList<Video> = env_("videos.json");
    assert_eq!(v.data.len(), 3);
    assert!(v.has_next() && v.total_count > 3);
    assert!(v.data[0].video_no > 0 && v.data[0].duration > 0);
    let r: Page<Video> = env_("vodrec.json");
    assert!(r.data[0].video_id.is_some());
    let c: Page<Clip> = env_("clips.json");
    assert_eq!(c.data[0].clip_uid.len(), 10);
    assert!(c.next_params().iter().any(|(k, _)| k == "clipUID"));
    let cc: Page<Clip> = env_("catclips.json");
    assert!(cc.data[0].owner_channel.is_some());
}

#[test]
fn video_detail_and_vod_playback() {
    let v: Video = env_("video3.json");
    assert!(v.in_key.is_some() && v.video_id.is_some());
    assert_eq!(v.vod_status.as_deref(), Some("ABR_HLS"));
    // vodplay.json = trimmed MPD-as-JSON of that video
    let p = api_parse_vod(&fx("vodplay.json"));
    assert_eq!(p.progressive.len(), 3);
    let best = p.best_progressive().unwrap();
    assert_eq!(best.height, 1080);
    assert_eq!(best.quality_id, "1080P_1920_8000_192");
    assert!(best.url.contains(".mp4"));
    assert_eq!(p.progressive_for(720).unwrap().height, 720);
    assert_eq!(p.progressive_for(100).unwrap().height, 144);
    assert!(p.hls_master.as_deref().unwrap().contains(".m3u8"));
    assert_eq!(p.hls.len(), 3);
    assert!(p.hls[0].playlist_url.contains(".m3u8"));
}

fn api_parse_vod(json: &str) -> VodPlayback {
    VodPlayback::parse(json).unwrap()
}

#[test]
fn clip_info() {
    let i: ClipPlayInfo = env_("clipplay.json");
    assert!(i.in_key.is_some() && i.video_id.is_some());
    assert!(i.owner_channel.is_some());
    let d: Clip = env_("clipdetail.json");
    assert_eq!(d.clip_uid, i.content_id);
    assert_eq!(d.duration, 60);
}

#[test]
fn search_and_comm() {
    let l: Page<SearchLive> = env_("search_lives.json");
    assert!(l.data[0].live.chat_channel_id.is_some());
    let v: Page<SearchVideo> = env_("search_videos.json");
    assert!(v.data[0].video.video_no > 0);
    let c: Page<SearchChannel> = env_("search_channels.json");
    assert!(!c.data[0].channel.channel_name.is_empty());
    let t: ChatAccessToken = env_("token.json");
    assert!(!t.access_token.is_empty());
    let u: UserStatus = env_("userstatus.json");
    assert!(!u.logged_in);
}

#[test]
fn error_envelope_and_following_shape() {
    let e = api::parse_envelope::<UserStatus>(r#"{"code":401,"message":"권한이 없습니다."}"#).unwrap_err();
    assert!(e.needs_login());
    // followings shape is UNVERIFIED (needs login); tolerant parse of the documented BongExtend shape
    let f: FollowingList = api::parse_envelope(
        r#"{"code":200,"content":{"totalCount":2,"followingList":[
        {"channelId":"a","streamer":{"openLive":true},"channel":{"channelId":"a","channelName":"A"},"liveInfo":{"liveId":5,"liveTitle":"t"}},
        {"channelId":"b","streamer":{"openLive":false}}]}}"#,
    )
    .unwrap();
    assert_eq!(f.live_only().count(), 1);
    assert_eq!(f.following_list[0].live_info.as_ref().unwrap().live_id, 5);
}

/// Live network test: `cargo test -- --ignored`
#[test]
#[ignore]
fn live_network() {
    let c = Client::default();
    let lives = c.lives(5, &Params::new()).unwrap();
    assert!(!lives.data.is_empty());
    let page2 = c.lives(5, &lives.next_params()).unwrap();
    assert_ne!(page2.data[0].live_id, lives.data[0].live_id);
    let ch = lives.data[0].channel_id().to_string();
    let (d, p) = c.live_playback(&ch).unwrap();
    assert!(p.master_url.contains(".m3u8"));
    let tok = c.chat_access_token(d.chat_channel_id.as_deref().unwrap()).unwrap();
    assert!(!tok.access_token.is_empty());
    assert!(!c.user_status().unwrap().logged_in);
    assert!(!c.home_lives().unwrap().streaming_live_list.is_empty());
    assert!(!c.home_recommended().unwrap().recommended_contents.is_empty());
    let cats = c.categories(3, &Params::new()).unwrap();
    let cat = &cats.data[0];
    assert!(!c.category_lives(&cat.category_type, &cat.category_id, 3, &Params::new()).unwrap().data.is_empty());
    assert!(c.channel(&ch).unwrap().follower_count > 0);
    let vids = c.channel_videos(&ch, 0, 5, "LATEST").unwrap();
    assert!(!vids.data.is_empty());
    // adult VODs hide videoId when anonymous; use the recommended list (non-adult) for playback
    let rec = c.recommended_videos(5, &Params::new()).unwrap();
    let vn = rec.data.iter().find(|v| v.video_id.is_some() && !v.adult).unwrap().video_no;
    let (_, vp) = c.video_playback(vn).unwrap();
    assert!(vp.best_progressive().is_some());
    let clips = c.channel_clips(&ch, 3, "POPULAR", &Params::new()).unwrap();
    let (_, cp) = c.clip_playback(&clips.data[0].clip_uid).unwrap();
    assert!(cp.best_progressive().is_some());
    assert!(!c.search_lives("게임", 2, &Params::new()).unwrap().data.is_empty());
    // login-only endpoints must report needs_login anonymously
    assert!(c.following_lives().unwrap_err().needs_login());
}
