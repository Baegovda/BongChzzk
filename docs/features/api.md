# api (src/api/) — Chzzk REST client

UNOFFICIAL API, verified live 2026-12-03 (anonymous unless noted). All structs are tolerant (null/missing -> default).
`Client::new(Option<cookie>)` / `Client::with_nid(aut, ses)`; headers: UA Mozilla/5.0, Origin+Referer chzzk.naver.com, Cookie if set.
Errors: `Error::Api{code,message}` (envelope `code` != 200 or HTTP status; `.needs_login()` for 401/403), `Http`, `Parse`.
Cursor paging: `Page<T>.next_params()` -> pass back as `&Params` (empty `Params::new()` = first page); `has_next()`.
Tests: `tests/api_parse.rs` (fixtures in `tests/fixtures`, real trimmed responses) + `#[ignore] live_network` (`cargo test --test api_parse -- --ignored`).
Test file includes the module by `#[path]` (crate is bin-only). Build: `CARGO_TARGET_DIR=D:/BuildTemp/BongChzzk/wt-api`.

Base `A` = https://api.chzzk.naver.com, `C` = https://comm-api.game.naver.com/nng_main. Envelope `{code,message,content}`.

| Method | Endpoint | Params | Login |
|---|---|---|---|
| live_detail | A/service/v3/channels/{id}/live-detail | - | no (adult needs login) |
| live_status | A/polling/v3.1/channels/{id}/live-status | - | no |
| live_playback | live_detail + `LiveDetail::playback()` | parses `content.livePlaybackJson`: `media[HLS].path` = master m3u8 (hdnts token, no login), `LLHLS` path, `encodingTrack[]` = variants (1080p..144p, audioOnly with own path); chatChannelId in detail | no |
| lives | A/service/v1/lives | size, sortType=POPULAR, cursor concurrentUserCount+liveId | no |
| following_lives | A/service/v1/channels/followings/live | - | YES (401 anon, verified). Shape per BongExtend: `followingList[{channelId, streamer.openLive, ...}]`; `liveInfo` field name UNVERIFIED (no cookie available) |
| followings | A/service/v1/channels/followings | page(0-based), size, sortType=FOLLOW | YES (401 anon verified; shape UNVERIFIED) |
| home_lives | A/service/v1/home/lives | - | no (top 50 live + latestVideoList) |
| home_recommended | A/service/v1/home/recommended | - | no (personalised if logged in); `recommendedContents[]` groups with `lives`/`clips`/`categories` |
| categories | A/service/v1/categories/live | size, cursor concurrentUserCount+openLiveCount+categoryId | no |
| category_info | A/service/v1/categories/{type}/{id}/info | type GAME/SPORTS/ETC | no |
| category_lives | A/service/v2/categories/{type}/{id}/lives | size, cursor | no |
| category_clips | A/service/v1/categories/{type}/{id}/clips | size, filterType=ALL, orderType=POPULAR, cursor clipUID+readCount | no |
| channel | A/service/v1/channels/{id} | - | no |
| channel_videos | A/service/v1/channels/{id}/videos | page(0-based), size, sortType=LATEST/POPULAR, pagingType=PAGE | no (adult rows have `videoId` null) |
| recommended_videos | A/service/v1/home/videos | size, cursor publishDateAt+readCount | no |
| video | A/service/v3/videos/{videoNo} | - | no (adult needs login); gives `videoId`+`inKey` |
| vod_playback | https://apis.naver.com/neonplayer/vodplay/v2/playback/{videoId}?key={inKey} (Accept: application/json) | MPD as JSON (~1.5 MB) | no |
| channel_clips | A/service/v1/channels/{id}/clips | size, filterType=ALL, orderType=POPULAR/RECENT, cursor | no |
| clip_detail | A/service/v1/clips/{uid}/detail | - | no |
| clip_play_info / clip_playback | A/service/v1/play-info/clip/{uid} -> videoId+inKey -> vod_playback | - | no |
| search_lives/videos/channels | A/service/v1/search/{lives,videos,channels} | keyword, size, cursor offset | no |
| chat_access_token | C/v1/chats/access-token | channelId=<chatChannelId>, chatType=STREAMING | no for reading (anon token returned); with cookie it is the user's write token |
| user_status | C/v1/user/getUserStatus | - | works anon; `loggedIn` false without cookie |

Seen but unused: `A/service/v2/clips/home` (401 anon = logged-in clip home, shape unknown). `A/service/v1/home/*clips*` do not exist.

## Playback notes (for player agent)
- Live: HLS master -> `#EXT-X-VERSION:7` fMP4 CMAF; variant URIs are relative with an `hdntl=` path prefix (url-join against the master URL).
- VOD/clip: `VodPlayback.progressive[]` = direct muxed H.264+AAC MP4 (HTTP Range works, 206 verified) per quality (e.g. 1080P_1920_8000_192, 720P, 144P); simplest to play. `hls_master`/`hls[]` = MPEG-TS HLS (NOT fMP4). Use `progressive_for(max_height)`.
- Thumbnails: `LiveSummary::thumbnail(144|270|480|720|1080)` replaces `{type}`.
- Adult content (live/VOD) needs a logged-in adult-verified cookie; anonymous gives no `videoId`/`inKey`.
- Not verified (no cookie in this session): following_lives, followings, cookie-based user_status/chat token. Everything else was called live.
