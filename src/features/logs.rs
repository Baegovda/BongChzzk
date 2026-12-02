//! 통나무 (log power): count, auto-claim, history. Blocking HTTP via `ureq` behind a small `Transport`
//! trait so the logic is unit-tested with a mock. The claim PUT is UNTESTED live (needs a login cookie).
//!
//! Endpoints (A = https://api.chzzk.naver.com):
//! - GET  A/service/v1/channels/{id}/log-power  -> {code,content:{amount,active,claims:[..],...}}  (anon works: amount 0, claims [])
//! - PUT  A/service/v1/channels/{id}/log-power/claims/{claimId}  (route exists: anon -> 401, GET/POST -> 405) = claim. Body empty.
//!   `claims[]` item shape UNVERIFIED: we accept `claimId`|`id` (string or number) and `amount`|`logPower`|`power`.
//! - GET  comm-api.game.naver.com/nng_main/v1/user/getUserStatus -> content.loggedIn
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const MAX_HISTORY: usize = 200;
const API: &str = "https://api.chzzk.naver.com";
const STATUS_URL: &str = "https://comm-api.game.naver.com/nng_main/v1/user/getUserStatus";
/// Same value as BongExtend: do not press again within 15 s, at most 3 tries per reward.
pub const RETRY_MS: u64 = 15_000;
pub const MAX_ATTEMPTS: u32 = 3;
/// Retries within this window merge into one history row.
pub const MERGE_MS: u64 = 90_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ClaimStatus {
    #[default]
    Pending,
    Ok,
    Unknown,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct LogEntry {
    pub at_ms: u64,
    pub channel: String,
    pub name: String,
    pub reward: Option<u64>,
    pub before: Option<u64>,
    pub after: Option<u64>,
    pub gained: Option<u64>,
    pub status: ClaimStatus,
    pub tries: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claim {
    pub id: String,
    pub reward: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct LogPower {
    pub amount: u64,
    pub claims: Vec<Claim>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum LogError {
    NeedLogin,
    Http(u16),
    Net(String),
    Parse,
}

pub trait Transport {
    /// Returns (status, body). `cookie` is the full Cookie header value.
    fn get(&self, url: &str, cookie: &str) -> Result<(u16, String), String>;
    fn put(&self, url: &str, cookie: &str) -> Result<(u16, String), String>;
}

pub struct UreqTransport {
    agent: ureq::Agent,
}
impl Default for UreqTransport {
    fn default() -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(std::time::Duration::from_secs(10)))
            .build()
            .into();
        Self { agent }
    }
}
const UA: &str = "Mozilla/5.0";
impl Transport for UreqTransport {
    fn get(&self, url: &str, cookie: &str) -> Result<(u16, String), String> {
        let mut r = self
            .agent
            .get(url)
            .header("User-Agent", UA)
            .header("Origin", "https://chzzk.naver.com")
            .header("Referer", "https://chzzk.naver.com/")
            .header("Cookie", cookie)
            .call()
            .map_err(|e| e.to_string())?;
        let st = r.status().as_u16();
        Ok((st, r.body_mut().read_to_string().map_err(|e| e.to_string())?))
    }
    fn put(&self, url: &str, cookie: &str) -> Result<(u16, String), String> {
        let mut r = self
            .agent
            .put(url)
            .header("User-Agent", UA)
            .header("Origin", "https://chzzk.naver.com")
            .header("Referer", "https://chzzk.naver.com/")
            .header("Cookie", cookie)
            .send_empty()
            .map_err(|e| e.to_string())?;
        let st = r.status().as_u16();
        Ok((st, r.body_mut().read_to_string().map_err(|e| e.to_string())?))
    }
}

fn num(v: Option<&Value>) -> Option<u64> {
    v.and_then(|v| v.as_u64().or_else(|| v.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64)))
}

/// Parse the log-power response body.
pub fn parse_log_power(body: &str) -> Result<LogPower, LogError> {
    let v: Value = serde_json::from_str(body).map_err(|_| LogError::Parse)?;
    if v.get("code").and_then(|c| c.as_u64()) == Some(401) {
        return Err(LogError::NeedLogin);
    }
    let c = v.get("content").filter(|c| c.is_object()).ok_or(LogError::Parse)?;
    let amount = num(c.get("amount")).ok_or(LogError::Parse)?;
    let claims = c
        .get("claims")
        .and_then(|a| a.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| {
                    let id = x.get("claimId").or_else(|| x.get("id"))?;
                    let id = id.as_str().map(str::to_string).or_else(|| id.as_u64().map(|n| n.to_string()))?;
                    let reward = num(x.get("amount").or_else(|| x.get("logPower")).or_else(|| x.get("power")));
                    Some(Claim { id, reward })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(LogPower { amount, claims })
}

pub fn parse_logged_in(body: &str) -> bool {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v.pointer("/content/loggedIn").and_then(|b| b.as_bool()))
        .unwrap_or(false)
}

/// History store: newest first, capped, retries merged.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    pub entries: Vec<LogEntry>,
}
impl History {
    pub fn from_entries(mut entries: Vec<LogEntry>) -> Self {
        entries.truncate(MAX_HISTORY);
        Self { entries }
    }
    /// Record a claim press; merges into a recent unfinished row of the same channel. Returns row `at_ms` key.
    pub fn record_attempt(&mut self, now: u64, channel: &str, name: &str, reward: Option<u64>, before: Option<u64>) -> u64 {
        if let Some(e) = self.entries.iter_mut().find(|e| e.channel == channel && e.status != ClaimStatus::Ok && now.saturating_sub(e.at_ms) < MERGE_MS) {
            e.tries += 1;
            return e.at_ms;
        }
        self.entries.insert(0, LogEntry { at_ms: now, channel: channel.into(), name: name.into(), reward, before, status: ClaimStatus::Pending, tries: 1, ..Default::default() });
        self.entries.truncate(MAX_HISTORY);
        now
    }
    pub fn update(&mut self, at_ms: u64, f: impl FnOnce(&mut LogEntry)) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.at_ms == at_ms) {
            f(e);
        }
    }
    /// Resolve a pending row from a fresh amount: gained if above `before`.
    pub fn verify(&mut self, at_ms: u64, amount_now: u64, final_check: bool) -> bool {
        let mut done = false;
        self.update(at_ms, |e| match e.before {
            Some(b) if amount_now > b => {
                e.after = Some(amount_now);
                e.gained = Some(amount_now - b);
                e.status = ClaimStatus::Ok;
                done = true;
            }
            None if final_check => {
                e.after = Some(amount_now);
                e.status = ClaimStatus::Ok;
                done = true;
            }
            _ if final_check => e.status = ClaimStatus::Unknown,
            _ => {}
        });
        done
    }
    pub fn total_gained(&self) -> u64 {
        self.entries.iter().filter_map(|e| e.gained).sum()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Tick {
    /// Count refreshed, nothing to claim.
    Idle { amount: u64 },
    /// Claimed `n` rewards (request accepted); `amount` is the count read before claiming.
    Claimed { n: usize, amount: u64 },
    /// Claim waiting for retry window / attempts exhausted.
    Waiting,
    NeedLogin,
    Error,
}

/// Per-channel claim driver. Call `tick` every ~5 s while watching a live channel (and logged in).
pub struct Claimer<T: Transport> {
    pub transport: T,
    pub cookie: String,
    pub history: History,
    attempts: std::collections::HashMap<String, (u32, u64)>, // claim id -> (tries, last_ms)
    pending: Vec<(u64, String)>,                              // (history key, channel) awaiting verification
    pub last_amount: Option<u64>,
}

impl<T: Transport> Claimer<T> {
    pub fn new(transport: T, cookie: String, history: History) -> Self {
        Self { transport, cookie, history, attempts: Default::default(), pending: vec![], last_amount: None }
    }

    pub fn is_logged_in(&self) -> bool {
        self.transport.get(STATUS_URL, &self.cookie).map(|(s, b)| s == 200 && parse_logged_in(&b)).unwrap_or(false)
    }

    pub fn fetch(&self, channel: &str) -> Result<LogPower, LogError> {
        let url = format!("{API}/service/v1/channels/{channel}/log-power");
        let (st, body) = self.transport.get(&url, &self.cookie).map_err(LogError::Net)?;
        if st == 401 || st == 403 {
            return Err(LogError::NeedLogin);
        }
        if st != 200 {
            return Err(LogError::Http(st));
        }
        parse_log_power(&body)
    }

    /// One step: read count, resolve earlier claims, claim anything claimable (respecting retry limits).
    pub fn tick(&mut self, channel: &str, name: &str, now_ms: u64, auto_claim: bool) -> Tick {
        let lp = match self.fetch(channel) {
            Ok(lp) => lp,
            Err(LogError::NeedLogin) => return Tick::NeedLogin,
            Err(_) => return Tick::Error,
        };
        self.last_amount = Some(lp.amount);
        // verify earlier claims on this channel (a later tick sees the new amount)
        let pend = std::mem::take(&mut self.pending);
        for (key, ch) in pend {
            if ch != channel {
                self.pending.push((key, ch));
                continue;
            }
            let age = now_ms.saturating_sub(key);
            let fin = age >= 20_000;
            if !self.history.verify(key, lp.amount, fin) && !fin {
                self.pending.push((key, ch));
            }
        }
        if !auto_claim || lp.claims.is_empty() {
            return Tick::Idle { amount: lp.amount };
        }
        let mut n = 0;
        let mut waiting = false;
        for c in &lp.claims {
            let (tries, last) = self.attempts.get(&c.id).copied().unwrap_or((0, 0));
            if tries >= MAX_ATTEMPTS || (tries > 0 && now_ms.saturating_sub(last) < RETRY_MS) {
                waiting = true;
                continue;
            }
            self.attempts.insert(c.id.clone(), (tries + 1, now_ms));
            let key = self.history.record_attempt(now_ms, channel, name, c.reward, Some(lp.amount));
            let url = format!("{API}/service/v1/channels/{channel}/log-power/claims/{}", c.id);
            match self.transport.put(&url, &self.cookie) {
                Ok((200, _)) => {
                    n += 1;
                    if !self.pending.iter().any(|(k, _)| *k == key) {
                        self.pending.push((key, channel.to_string()));
                    }
                }
                Ok((401, _)) | Ok((403, _)) => return Tick::NeedLogin,
                _ => {
                    self.history.update(key, |e| e.status = ClaimStatus::Failed);
                    waiting = true;
                }
            }
        }
        if n > 0 {
            Tick::Claimed { n, amount: lp.amount }
        } else if waiting {
            Tick::Waiting
        } else {
            Tick::Idle { amount: lp.amount }
        }
    }

    /// Forget retry counters (call when switching channel).
    pub fn reset_channel(&mut self) {
        self.attempts.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;

    struct Mock {
        gets: RefCell<VecDeque<(u16, String)>>,
        put_status: u16,
        puts: RefCell<Vec<String>>,
    }
    impl Transport for Mock {
        fn get(&self, _u: &str, _c: &str) -> Result<(u16, String), String> {
            Ok(self.gets.borrow_mut().pop_front().unwrap_or((500, String::new())))
        }
        fn put(&self, u: &str, _c: &str) -> Result<(u16, String), String> {
            self.puts.borrow_mut().push(u.to_string());
            Ok((self.put_status, "{}".into()))
        }
    }
    fn lp(amount: u64, claims: &str) -> (u16, String) {
        (200, format!(r#"{{"code":200,"content":{{"amount":{amount},"active":true,"claims":{claims}}}}}"#))
    }
    fn mock(gets: Vec<(u16, String)>, put_status: u16) -> Mock {
        Mock { gets: RefCell::new(gets.into()), put_status, puts: RefCell::new(vec![]) }
    }

    #[test]
    fn parse_real_anon_shape() {
        let b = r#"{"code":200,"message":null,"content":{"channelId":"x","active":true,"amount":0,"exposureWeeklyRanking":false,"includingRanking":true,"claims":[]}}"#;
        assert_eq!(parse_log_power(b), Ok(LogPower { amount: 0, claims: vec![] }));
        assert_eq!(parse_log_power(r#"{"code":401}"#), Err(LogError::NeedLogin));
        assert_eq!(parse_log_power("x"), Err(LogError::Parse));
        let c = parse_log_power(r#"{"content":{"amount":12,"claims":[{"claimId":77,"amount":30},{"id":"a"},{"nothing":1}]}}"#).unwrap();
        assert_eq!(c.claims, vec![Claim { id: "77".into(), reward: Some(30) }, Claim { id: "a".into(), reward: None }]);
        assert!(parse_logged_in(r#"{"content":{"loggedIn":true}}"#));
        assert!(!parse_logged_in(r#"{"content":{"loggedIn":false}}"#));
    }

    #[test]
    fn claims_then_verifies_gain() {
        let m = mock(vec![lp(100, r#"[{"claimId":5,"amount":50}]"#), lp(150, "[]")], 200);
        let mut c = Claimer::new(m, "c".into(), History::default());
        assert_eq!(c.tick("ch", "Name", 1000, true), Tick::Claimed { n: 1, amount: 100 });
        assert!(c.transport.puts.borrow()[0].ends_with("/channels/ch/log-power/claims/5"));
        assert_eq!(c.history.entries[0].status, ClaimStatus::Pending);
        assert_eq!(c.tick("ch", "Name", 6000, true), Tick::Idle { amount: 150 });
        let e = &c.history.entries[0];
        assert_eq!((e.status, e.gained, e.after, e.reward), (ClaimStatus::Ok, Some(50), Some(150), Some(50)));
        assert_eq!(c.history.total_gained(), 50);
    }

    #[test]
    fn retry_limits_and_unknown() {
        let claims = r#"[{"claimId":5}]"#;
        let m = mock(vec![lp(100, claims), lp(100, claims), lp(100, claims), lp(100, claims), lp(100, claims), lp(100, claims)], 200);
        let mut c = Claimer::new(m, "c".into(), History::default());
        assert!(matches!(c.tick("ch", "", 0, true), Tick::Claimed { .. }));
        assert_eq!(c.tick("ch", "", 5000, true), Tick::Waiting); // < 15 s
        assert!(matches!(c.tick("ch", "", 16_000, true), Tick::Claimed { .. }));
        assert!(matches!(c.tick("ch", "", 32_000, true), Tick::Claimed { .. }));
        assert_eq!(c.tick("ch", "", 60_000, true), Tick::Waiting); // 3 tries used
        assert_eq!(c.transport.puts.borrow().len(), 3);
        // merged into one row, never gained -> unknown after final check
        assert_eq!(c.history.entries.len(), 1);
        assert_eq!(c.history.entries[0].tries, 3);
        assert_eq!(c.history.entries[0].status, ClaimStatus::Unknown);
    }

    #[test]
    fn auto_claim_off_only_counts() {
        let m = mock(vec![lp(10, r#"[{"claimId":1}]"#)], 200);
        let mut c = Claimer::new(m, "c".into(), History::default());
        assert_eq!(c.tick("ch", "", 0, false), Tick::Idle { amount: 10 });
        assert!(c.transport.puts.borrow().is_empty());
    }

    #[test]
    fn login_and_failure_paths() {
        let mut c = Claimer::new(mock(vec![(401, String::new())], 200), "".into(), History::default());
        assert_eq!(c.tick("ch", "", 0, true), Tick::NeedLogin);
        let mut c = Claimer::new(mock(vec![(500, String::new())], 200), "".into(), History::default());
        assert_eq!(c.tick("ch", "", 0, true), Tick::Error);
        let mut c = Claimer::new(mock(vec![lp(1, r#"[{"claimId":1}]"#)], 500), "x".into(), History::default());
        assert_eq!(c.tick("ch", "", 0, true), Tick::Waiting);
        assert_eq!(c.history.entries[0].status, ClaimStatus::Failed);
        let mut c = Claimer::new(mock(vec![lp(1, r#"[{"claimId":1}]"#)], 401), "x".into(), History::default());
        assert_eq!(c.tick("ch", "", 0, true), Tick::NeedLogin);
    }

    #[test]
    fn history_cap_and_order() {
        let mut h = History::default();
        for i in 0..250u64 {
            h.record_attempt(i * 1_000_000, "c", "", None, None);
        }
        assert_eq!(h.entries.len(), MAX_HISTORY);
        assert_eq!(h.entries[0].at_ms, 249_000_000);
    }

    /// Live, no login needed: count endpoint works anonymously. `cargo test -- --ignored`
    #[test]
    #[ignore]
    fn live_amount_anonymous() {
        let c = Claimer::new(UreqTransport::default(), String::new(), History::default());
        let lp = c.fetch("4de764d9dad3b25602284be6db3ac647").unwrap();
        assert!(lp.claims.is_empty());
        assert!(!c.is_logged_in());
    }
}
