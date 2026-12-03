# Chat (src/chat/mod.rs)
API: `ChatClient::connect(chatChannelId, Option<ChatAuth{nid_aut,nid_ses}>)`, `events() -> Receiver<ChatEvent>` (take once), `send(text)` (login only), `close()` (joins thread). One worker thread, auto reconnect (backoff 1..30 s), 20 s client ping, 60 s silence = reconnect.
Demo: `cargo run --example chat_cli -- <chatChannelId> [secs]` (env `NID_AUT`/`NID_SES` = login; `BONGCHAT_RAW=1` dumps raw frames to stderr).

## Protocol (UNOFFICIAL, verified live 2026-12-03 unless marked)
- chatChannelId: `GET api.chzzk.naver.com/service/v3/channels/<channelId>/live-detail` -> `content.chatChannelId`.
- Token: `GET comm-api.game.naver.com/nng_main/v1/chats/access-token?channelId=<chatChannelId>&chatType=STREAMING` -> `content.accessToken` (works without cookies; send `Cookie: NID_AUT=..; NID_SES=..` when logged in).
- WS: `wss://kr-ss{1..10}.chat.naver.com/chat` (any host works; we use sum(chatId bytes)%10+1). No subprotocol/headers needed.
- Frames are JSON text `{ver,cmd,svcid:"game",cid,sid,tid,bdy}`.
- cmd 100 connect: bdy `{uid:null|userIdHash, devType:2001, accTkn, auth:"READ"|"SEND", libVer, osVer, devName, locale, timezone}`. Reply 10100 `bdy.sid`, `retCode 0`.
- cmd 5101 `{recentMessageCount:50}` -> 15101 `bdy.messageList[]` (backlog).
- cmd 0 ping <-> 10000 pong (either side). Server ping seen rarely; our 20 s ping is answered by 10000.
- cmd 93101 chat: `bdy[]` records. cmd 93102 donation: same record shape, `msgTypeCode:10`.
- Record: `uid`, `profile` (JSON STRING: nickname, userRoleCode, badge, verifiedMark, activityBadges[].imageUrl, streamingProperty.subscription.badge.imageUrl, streamingProperty.nicknameColor.colorCode, viewerBadges), `msg`, `msgTypeCode` (1 chat, 10 donation; 11 subscription = guess, untested), `msgTime` (ms), `extras` (JSON STRING: `emojis` {name:url}, donation: `payAmount`, `donationType` CHAT|VIDEO|MISSION, `isAnonymous`).
- Emoji tokens in text: `{:name:}` -> `extras.emojis[name]`.
- `nicknameColor.colorCode` is a palette code like `CC000` (default) / `CC008`, NOT hex; the web client maps codes to colors (table not captured). Exposed as `nickname_color`.
- Anonymous donation: `uid:"anonymous"`, `profile:null` -> nickname "익명의 후원자".
- cmd 94008 blind: `bdy {blindType (e.g. CBOTBLIND), userId, message|null, messageTime}` -> `ChatEvent::Blind`.
- cmd 94010 pin/notice: parser is a GUESS (not seen live) -> `Pin`. Unknown cmds surface as `Raw`.
- cmd 3101 send (UNTESTED, no cookies): `bdy {msg, msgTypeCode:1, msgTime, extras: JSON string {chatType:"STREAMING", emojis:"", osType:"PC", streamingChannelId}}`, needs `auth:"SEND"` connect with `uid` from `GET comm-api.game.naver.com/nng_main/v1/user/getUserStatus` (`content.userIdHash`; endpoint untested). Ack 13101, `retCode != 0` -> `ChatEvent::Error`.
- To send an emoji, extras.emojis must map name->url (not implemented).
- Send: extras carry extraToken (from access-token) and emojis:{} like the web client. Own messages not echoed by the server within 2.5 s after a good ack are shown locally; send errors (13101 retCode, no ack in 8 s, no uid) show as red lines in chat.
