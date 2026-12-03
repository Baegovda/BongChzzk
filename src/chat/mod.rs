//! Chzzk chat websocket client (blocking tungstenite + ureq, worker threads, no async).
//! Protocol is unofficial; see docs/features/chat.md.
#![allow(dead_code)]

use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Safari/537.36";
const TOKEN_URL: &str = "https://comm-api.game.naver.com/nng_main/v1/chats/access-token";

pub const CMD_PING: i64 = 0;
pub const CMD_PONG: i64 = 10000;
pub const CMD_CONNECT: i64 = 100;
pub const CMD_CONNECT_ACK: i64 = 10100;
pub const CMD_SEND: i64 = 3101;
pub const CMD_SEND_ACK: i64 = 13101;
pub const CMD_RECENT: i64 = 5101;
pub const CMD_RECENT_ACK: i64 = 15101;
pub const CMD_CHAT: i64 = 93101;
pub const CMD_DONATION: i64 = 93102;
pub const CMD_NOTICE_BLIND: i64 = 94008;
pub const CMD_PIN: i64 = 94010;

/// Login cookies (NID_AUT / NID_SES).
#[derive(Clone, Debug)]
pub struct ChatAuth {
    pub nid_aut: String,
    pub nid_ses: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sender_ {
    pub user_id: String,
    pub nickname: String,
    /// "#RRGGBB" style color from streamingProperty.nicknameColor / title, if any.
    pub nickname_color: Option<String>,
    /// Badge image urls (verified-mark excluded): profile badge, subscription badge, activityBadges.
    pub badges: Vec<String>,
    /// streaming_chat_manager, streamer, common_user, ...
    pub role: String,
    pub verified: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DonationType {
    Chat,
    Video,
    Mission,
    Other(String),
}

#[derive(Clone, Debug)]
pub enum ChatEvent {
    Connected,
    Disconnected(String),
    Error(String),
    Message {
        sender: Sender_,
        text: String,
        /// `{name}` -> image url (from extras.emojis). Text contains `{:name:}` tokens.
        emojis: HashMap<String, String>,
        /// epoch millis
        time: i64,
        /// true for backlog (cmd 15101) messages replayed on connect
        recent: bool,
    },
    Donation {
        sender: Sender_,
        amount: i64,
        text: String,
        kind: DonationType,
        emojis: HashMap<String, String>,
        time: i64,
        anonymous: bool,
        recent: bool,
    },
    Subscription {
        nickname: String,
        months: i64,
        tier: String,
        text: String,
        time: i64,
    },
    /// Streamer/manager pinned (or unpinned when `text` is None) a message.
    Pin { text: Option<String>, nickname: String },
    /// Message blinded/deleted by moderation (user id of author).
    Blind { user_id: String, text: String },
    /// Server notice (system message).
    Notice(String),
    /// Unrecognised command; raw JSON for debugging.
    Raw { cmd: i64, json: String },
}

enum Out {
    Send(String),
}

pub struct ChatClient {
    rx: Mutex<Option<Receiver<ChatEvent>>>,
    out: Sender<Out>,
    stop: Arc<AtomicBool>,
    logged_in: bool,
    handle: Mutex<Option<JoinHandle<()>>>,
}

impl ChatClient {
    /// Spawns the worker thread. Reconnects with backoff until `close()`.
    pub fn connect(chat_channel_id: String, auth: Option<ChatAuth>) -> ChatClient {
        let (tx, rx) = mpsc::channel();
        let (otx, orx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let logged_in = auth.is_some();
        let st = stop.clone();
        let handle = thread::Builder::new()
            .name("chzzk-chat".into())
            .spawn(move || run(chat_channel_id, auth, tx, orx, st))
            .expect("spawn chat thread");
        ChatClient { rx: Mutex::new(Some(rx)), out: otx, stop, logged_in, handle: Mutex::new(Some(handle)) }
    }

    /// Takes the event receiver (can be called once; later calls return a closed channel).
    pub fn events(&self) -> Receiver<ChatEvent> {
        self.rx.lock().unwrap().take().unwrap_or_else(|| mpsc::channel().1)
    }

    /// Send a chat message. Requires login (auth cookies). UNTESTED live (no cookies available).
    pub fn send(&self, text: &str) -> Result<(), String> {
        if !self.logged_in {
            return Err("로그인이 안 된 상태로 채팅에 연결됐어요. 방송을 다시 열어 주세요".into());
        }
        self.out.send(Out::Send(text.to_string())).map_err(|_| "채팅 연결이 닫혔어요".to_string())
    }

    pub fn close(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.lock().unwrap().take() {
            let _ = h.join();
        }
    }
}

impl Drop for ChatClient {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

type Ws = WebSocket<MaybeTlsStream<TcpStream>>;

fn cookie(auth: &Option<ChatAuth>) -> Option<String> {
    auth.as_ref().map(|a| format!("NID_AUT={}; NID_SES={}", a.nid_aut, a.nid_ses))
}

/// (accessToken, extraToken, our uid hash, our nickname)
fn fetch_token(cid: &str, auth: &Option<ChatAuth>) -> Result<(String, String, Option<String>, String), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .into();
    let mut req = agent
        .get(TOKEN_URL)
        .query("channelId", cid)
        .query("chatType", "STREAMING")
        .header("User-Agent", UA);
    if let Some(c) = cookie(auth) {
        req = req.header("Cookie", c);
    }
    let v: Value = req.call().map_err(|e| format!("token request: {e}"))?.body_mut().read_json().map_err(|e| format!("token json: {e}"))?;
    let tok = v["content"]["accessToken"].as_str().ok_or("no accessToken (login needed?)")?.to_string();
    let extra = v["content"]["extraToken"].as_str().unwrap_or("").to_string();
    // Not logged in: uid is null. Logged in: uid = userIdHash from user status.
    let (uid, nick) = if auth.is_some() { fetch_uid(&agent, auth).unwrap_or((None, String::new())) } else { (None, String::new()) };
    Ok((tok, extra, uid, nick))
}

fn fetch_uid(agent: &ureq::Agent, auth: &Option<ChatAuth>) -> Option<(Option<String>, String)> {
    let mut req = agent
        .get("https://comm-api.game.naver.com/nng_main/v1/user/getUserStatus")
        .header("User-Agent", UA);
    if let Some(c) = cookie(auth) {
        req = req.header("Cookie", c);
    }
    let v: Value = req.call().ok()?.body_mut().read_json().ok()?;
    Some((v["content"]["userIdHash"].as_str().map(String::from), v["content"]["nickname"].as_str().unwrap_or("").to_string()))
}

fn set_timeout(ws: &mut Ws, d: Duration) {
    match ws.get_mut() {
        MaybeTlsStream::Plain(s) => {
            let _ = s.set_read_timeout(Some(d));
        }
        MaybeTlsStream::Rustls(s) => {
            let _ = s.get_mut().set_read_timeout(Some(d));
        }
        _ => {}
    }
}

fn server_url(cid: &str) -> String {
    // The web client picks kr-ss{1..10} by sum of chat id char codes.
    let n: u32 = cid.bytes().map(|b| b as u32).sum::<u32>() % 10 + 1;
    format!("wss://kr-ss{n}.chat.naver.com/chat")
}

fn run(cid: String, auth: Option<ChatAuth>, tx: Sender<ChatEvent>, orx: Receiver<Out>, stop: Arc<AtomicBool>) {
    let mut backoff = 1u64;
    let tid = AtomicU64::new(1);
    while !stop.load(Ordering::SeqCst) {
        let started = Instant::now();
        match session(&cid, &auth, &tx, &orx, &stop, &tid) {
            Ok(()) => {}
            Err(e) => {
                if tx.send(ChatEvent::Disconnected(e)).is_err() {
                    return;
                }
            }
        }
        if stop.load(Ordering::SeqCst) {
            break;
        }
        if started.elapsed() > Duration::from_secs(30) {
            backoff = 1;
        }
        // interruptible sleep
        let until = Instant::now() + Duration::from_secs(backoff);
        while Instant::now() < until && !stop.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(100));
        }
        backoff = (backoff * 2).min(30);
    }
    let _ = tx.send(ChatEvent::Disconnected("closed".into()));
}

fn next_tid(t: &AtomicU64) -> u64 {
    t.fetch_add(1, Ordering::SeqCst)
}

fn session(
    cid: &str,
    auth: &Option<ChatAuth>,
    tx: &Sender<ChatEvent>,
    orx: &Receiver<Out>,
    stop: &Arc<AtomicBool>,
    tid: &AtomicU64,
) -> Result<(), String> {
    let (token, extra_token, uid, my_nick) = fetch_token(cid, auth)?;
    if auth.is_some() && uid.is_none() {
        let _ = tx.send(ChatEvent::Error("로그인 정보를 확인하지 못했어요. 채팅이 안 보내질 수 있어요.".into()));
    }
    let (mut ws, _) = tungstenite::connect(server_url(cid).as_str()).map_err(|e| format!("ws connect: {e}"))?;
    set_timeout(&mut ws, Duration::from_millis(100));
    let connect = json!({
        "ver": "3", "cmd": CMD_CONNECT, "svcid": "game", "cid": cid, "tid": next_tid(tid),
        "bdy": {
            "uid": uid, "devType": 2001, "accTkn": token,
            "auth": if auth.is_some() { "SEND" } else { "READ" },
            "libVer": "4.9.3", "osVer": "Windows/10", "devName": "Google Chrome/130.0.0.0",
            "locale": "ko", "timezone": "Asia/Seoul",
        }
    });
    ws.send(Message::text(connect.to_string())).map_err(|e| e.to_string())?;

    let mut sid: Option<String> = None;
    // messages we sent: (text, sent at, acked). Shown locally if the server never echoes them back.
    let mut pending: Vec<(String, Instant, bool)> = Vec::new();
    // our messages already shown locally: suppress the server's echo of them for a while
    let mut shown: Vec<(String, Instant)> = Vec::new();
    let mut last_rx = Instant::now();
    let mut last_ping = Instant::now();
    loop {
        if stop.load(Ordering::SeqCst) {
            let _ = ws.close(None);
            let _ = ws.flush();
            return Ok(());
        }
        // outgoing chat
        while let Ok(Out::Send(text)) = orx.try_recv() {
            if let Some(sid) = &sid {
                let msg = json!({
                    "ver": "3", "cmd": CMD_SEND, "svcid": "game", "cid": cid, "sid": sid, "tid": next_tid(tid),
                    "retry": false,
                    "bdy": {
                        "msg": text, "msgTypeCode": 1, "msgTime": now_ms(),
                        "extras": json!({"chatType":"STREAMING","emojis":{},"osType":"PC","extraToken":extra_token,"streamingChannelId":cid}).to_string(),
                    }
                });
                ws.send(Message::text(msg.to_string())).map_err(|e| e.to_string())?;
                pending.push((text, Instant::now(), false));
            } else {
                let _ = tx.send(ChatEvent::Error("아직 채팅에 연결되지 않아서 못 보냈어요".into()));
            }
        }
        // our own messages: show them as soon as the server acks them (its later echo is skipped)
        let mut i = 0;
        while i < pending.len() {
            let (ref text, at, acked) = pending[i];
            if acked {
                shown.push((text.clone(), Instant::now()));
                let sender = Sender_ { user_id: uid.clone().unwrap_or_default(), nickname: if my_nick.is_empty() { "나".into() } else { my_nick.clone() }, ..Default::default() };
                let _ = tx.send(ChatEvent::Message { sender, text: text.clone(), emojis: HashMap::new(), time: now_ms(), recent: false });
                pending.remove(i);
            } else if !acked && at.elapsed() > Duration::from_secs(8) {
                let _ = tx.send(ChatEvent::Error(format!("채팅이 전달됐는지 확인하지 못했어요: {text}")));
                pending.remove(i);
            } else {
                i += 1;
            }
        }
        // client keepalive: server also pings; we ping every 20s to detect dead sockets
        if last_ping.elapsed() > Duration::from_secs(20) {
            ws.send(Message::text(json!({"ver":"3","cmd":CMD_PING}).to_string())).map_err(|e| e.to_string())?;
            last_ping = Instant::now();
        }
        if last_rx.elapsed() > Duration::from_secs(60) {
            return Err("timeout (no data for 60s)".into());
        }
        match ws.read() {
            Ok(Message::Text(t)) => {
                last_rx = Instant::now();
                let v: Value = match serde_json::from_str(t.as_str()) {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                let cmd = v["cmd"].as_i64().unwrap_or(-1);
                if std::env::var_os("BONGCHAT_RAW").is_some() {
                    eprintln!("RAW {}", t);
                }
                match cmd {
                    CMD_PING => {
                        ws.send(Message::text(json!({"ver":"3","cmd":CMD_PONG}).to_string())).map_err(|e| e.to_string())?;
                    }
                    CMD_PONG => {}
                    CMD_CONNECT_ACK => {
                        if v["retCode"].as_i64().unwrap_or(0) != 0 {
                            return Err(format!("connect refused: {}", v["retMsg"]));
                        }
                        sid = v["bdy"]["sid"].as_str().map(String::from);
                        let _ = tx.send(ChatEvent::Connected);
                        let req = json!({"ver":"3","cmd":CMD_RECENT,"svcid":"game","cid":cid,"sid":sid,
                            "tid": next_tid(tid),"bdy":{"recentMessageCount":50}});
                        ws.send(Message::text(req.to_string())).map_err(|e| e.to_string())?;
                    }
                    CMD_RECENT_ACK => {
                        for m in v["bdy"]["messageList"].as_array().into_iter().flatten() {
                            if let Some(e) = parse_chat(m, true) {
                                if tx.send(e).is_err() {
                                    return Ok(());
                                }
                            }
                        }
                    }
                    CMD_CHAT | CMD_DONATION => {
                        for m in v["bdy"].as_array().into_iter().flatten() {
                            if uid.is_some() && m["uid"].as_str() == uid.as_deref() {
                                let t = m["msg"].as_str().or_else(|| m["content"].as_str()).unwrap_or("");
                                shown.retain(|(_, at)| at.elapsed() < Duration::from_secs(15));
                                if let Some(p) = shown.iter().position(|(st, _)| st == t) {
                                    shown.remove(p);
                                    continue; // already on screen
                                }
                                if let Some(p) = pending.iter().position(|(pt, _, _)| pt == t) {
                                    pending.remove(p);
                                }
                            }
                            if let Some(e) = parse_chat(m, false) {
                                if tx.send(e).is_err() {
                                    return Ok(());
                                }
                            }
                        }
                    }
                    CMD_SEND_ACK => {
                        if v["retCode"].as_i64().unwrap_or(0) != 0 {
                            if !pending.is_empty() {
                                pending.remove(0);
                            }
                            let _ = tx.send(ChatEvent::Error(format!("채팅을 못 보냈어요: {} ({})", v["retMsg"].as_str().unwrap_or(""), v["retCode"])));
                        } else if let Some(p) = pending.iter_mut().find(|p| !p.2) {
                            p.2 = true;
                        }
                    }
                    _ => {
                        let e = parse_other(cmd, &v).unwrap_or(ChatEvent::Raw { cmd, json: t.to_string() });
                        if tx.send(e).is_err() {
                            return Ok(());
                        }
                    }
                }
            }
            Ok(Message::Ping(p)) => {
                last_rx = Instant::now();
                let _ = ws.send(Message::Pong(p));
            }
            Ok(Message::Close(_)) => return Err("server closed".into()),
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Fields like `profile` and `extras` are JSON encoded as strings.
fn jstr(v: &Value) -> Value {
    match v {
        Value::String(s) => serde_json::from_str(s).unwrap_or(Value::Null),
        o @ Value::Object(_) => o.clone(),
        _ => Value::Null,
    }
}

fn parse_sender(m: &Value, profile: &Value) -> Sender_ {
    let mut badges = Vec::new();
    let mut push = |u: &Value| {
        if let Some(s) = u.as_str() {
            if !s.is_empty() && !badges.iter().any(|b| b == s) {
                badges.push(s.to_string());
            }
        }
    };
    push(&profile["badge"]["imageUrl"]);
    push(&profile["streamingProperty"]["subscription"]["badge"]["imageUrl"]);
    for b in profile["activityBadges"].as_array().into_iter().flatten() {
        push(&b["imageUrl"]);
    }
    let color = profile["streamingProperty"]["nicknameColor"]["colorCode"]
        .as_str()
        .or_else(|| profile["title"]["color"].as_str())
        .map(String::from);
    Sender_ {
        user_id: m["uid"].as_str().unwrap_or("").to_string(),
        nickname: profile["nickname"].as_str().unwrap_or("").to_string(),
        nickname_color: color,
        badges,
        role: profile["userRoleCode"].as_str().unwrap_or("").to_string(),
        verified: profile["verifiedMark"].as_bool().unwrap_or(false),
    }
}

fn parse_emojis(extras: &Value) -> HashMap<String, String> {
    let mut out = HashMap::new();
    if let Some(o) = extras["emojis"].as_object() {
        for (k, v) in o {
            if let Some(u) = v.as_str() {
                out.insert(k.clone(), u.to_string());
            }
        }
    }
    out
}

/// Parse one chat-ish record (msgTypeCode: 1 chat, 10 donation, 11 subscription, ...).
pub(crate) fn parse_chat(m: &Value, recent: bool) -> Option<ChatEvent> {
    let profile = jstr(&m["profile"]);
    let extras = jstr(&m["extras"]);
    let type_code = m["msgTypeCode"].as_i64().or_else(|| m["messageTypeCode"].as_i64()).unwrap_or(1);
    let text = m["msg"].as_str().or_else(|| m["content"].as_str()).unwrap_or("").to_string();
    let time = m["msgTime"].as_i64().or_else(|| m["messageTime"].as_i64()).unwrap_or(0);
    let emojis = parse_emojis(&extras);
    match type_code {
        10 => {
            let kind = match extras["donationType"].as_str().unwrap_or("CHAT") {
                "CHAT" => DonationType::Chat,
                "VIDEO" => DonationType::Video,
                "MISSION" => DonationType::Mission,
                o => DonationType::Other(o.to_string()),
            };
            let anonymous = extras["isAnonymous"].as_bool().unwrap_or(profile.is_null());
            let mut sender = parse_sender(m, &profile);
            if sender.nickname.is_empty() {
                sender.nickname = extras["nickname"].as_str().unwrap_or("").to_string();
            }
            if anonymous {
                sender.nickname = "익명의 후원자".into();
            }
            Some(ChatEvent::Donation {
                sender,
                amount: extras["payAmount"].as_i64().unwrap_or(0),
                text,
                kind,
                emojis,
                time,
                anonymous,
                recent,
            })
        }
        11 => {
            // subscription: extras { month, tierName, nickname, ... }
            Some(ChatEvent::Subscription {
                nickname: extras["nickname"].as_str().or_else(|| profile["nickname"].as_str()).unwrap_or("").to_string(),
                months: extras["month"].as_i64().unwrap_or(0),
                tier: extras["tierName"].as_str().unwrap_or("").to_string(),
                text,
                time,
            })
        }
        1 => Some(ChatEvent::Message { sender: parse_sender(m, &profile), text, emojis, time, recent }),
        // 30 = system message and other kinds
        _ => {
            if text.is_empty() {
                None
            } else {
                Some(ChatEvent::Notice(text))
            }
        }
    }
}

fn parse_other(cmd: i64, v: &Value) -> Option<ChatEvent> {
    match cmd {
        CMD_NOTICE_BLIND => {
            let b = &v["bdy"];
            Some(ChatEvent::Blind {
                user_id: b["userId"].as_str().or_else(|| b["uid"].as_str()).unwrap_or("").to_string(),
                text: b["message"].as_str().or_else(|| b["msg"].as_str()).unwrap_or("").to_string(),
            })
        }
        CMD_PIN => {
            let b = &v["bdy"];
            let notice = jstr(&b["notice"]);
            let n = if notice.is_null() { b } else { &notice };
            let text = n["message"].as_str().or_else(|| n["msg"].as_str()).map(String::from);
            let profile = jstr(&n["extras"]);
            Some(ChatEvent::Pin {
                text,
                nickname: profile["nickname"].as_str().unwrap_or("").to_string(),
            })
        }
        _ => None,
    }
}
