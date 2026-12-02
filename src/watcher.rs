//! Background live-status watcher: detects offline->live transitions of interest channels.
use crate::api;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveStarted {
    pub channel_id: String,
    pub name: String,
    pub title: String,
}

/// Source of live state (real = api::Client, tests = fake).
pub trait Source: Send + Sync {
    /// Some(title) if live now, None if offline. Err = unknown (state kept).
    fn live_title(&self, channel_id: &str) -> Result<Option<String>, String>;
    fn channel_name(&self, channel_id: &str) -> String;
}

impl Source for api::Client {
    fn live_title(&self, id: &str) -> Result<Option<String>, String> {
        let s = self.live_status(id).map_err(|e| e.to_string())?;
        Ok(if s.status == "OPEN" { Some(s.live_title) } else { None })
    }
    fn channel_name(&self, id: &str) -> String {
        self.channel(id).map(|c| c.channel_name).ok().filter(|n| !n.is_empty()).unwrap_or_else(|| id.to_string())
    }
}

/// Transition logic. A channel's first observation never emits.
#[derive(Default)]
pub struct Tracker {
    last: HashMap<String, bool>,
}

impl Tracker {
    /// Feed one observation; returns true when a new broadcast just started.
    pub fn observe(&mut self, id: &str, live: bool) -> bool {
        let prev = self.last.insert(id.to_string(), live);
        matches!(prev, Some(false)) && live
    }
    pub fn retain(&mut self, ids: &[String]) {
        self.last.retain(|k, _| ids.contains(k));
    }
}

/// One sweep over `ids`; `pause` between requests.
pub fn sweep(src: &dyn Source, tracker: &mut Tracker, ids: &[String], pause: Duration, mut emit: impl FnMut(LiveStarted)) {
    tracker.retain(ids);
    for (i, id) in ids.iter().enumerate() {
        if i > 0 {
            std::thread::sleep(pause);
        }
        match src.live_title(id) {
            Ok(t) => {
                if tracker.observe(id, t.is_some()) {
                    emit(LiveStarted { channel_id: id.clone(), name: src.channel_name(id), title: t.unwrap_or_default() });
                }
            }
            Err(e) => eprintln!("[watcher] {id}: {e}"),
        }
    }
}

pub struct Watcher {
    client: Arc<Mutex<Arc<api::Client>>>,
    stop: Arc<std::sync::atomic::AtomicBool>,
}

impl Watcher {
    pub fn start(client: Arc<api::Client>, interest: Arc<Mutex<Vec<String>>>, ctx: eframe::egui::Context) -> (Watcher, Receiver<LiveStarted>) {
        let (tx, rx) = channel();
        let w = Self::start_with(Arc::new(Mutex::new(client)), interest, ctx, Duration::from_secs(45), Duration::from_millis(1100), tx);
        (w, rx)
    }

    fn start_with(
        client: Arc<Mutex<Arc<api::Client>>>,
        interest: Arc<Mutex<Vec<String>>>,
        ctx: eframe::egui::Context,
        period: Duration,
        pause: Duration,
        tx: Sender<LiveStarted>,
    ) -> Watcher {
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (c2, s2) = (client.clone(), stop.clone());
        std::thread::Builder::new()
            .name("watcher".into())
            .spawn(move || {
                let mut tracker = Tracker::default();
                while !s2.load(std::sync::atomic::Ordering::Relaxed) {
                    let ids = interest.lock().unwrap().clone();
                    let cl = c2.lock().unwrap().clone();
                    sweep(&*cl, &mut tracker, &ids, pause, |ev| {
                        let _ = tx.send(ev);
                        ctx.request_repaint();
                    });
                    // sleep in small steps so stop is responsive
                    let mut left = period;
                    while left > Duration::ZERO && !s2.load(std::sync::atomic::Ordering::Relaxed) {
                        let step = left.min(Duration::from_millis(500));
                        std::thread::sleep(step);
                        left -= step;
                    }
                }
            })
            .expect("spawn watcher");
        Watcher { client, stop }
    }

    /// Swap the client (e.g. after login/logout); takes effect on the next request.
    pub fn set_client(&self, client: Arc<api::Client>) {
        *self.client.lock().unwrap() = client;
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Fake(Mutex<HashMap<String, Result<Option<String>, String>>>);
    impl Source for Fake {
        fn live_title(&self, id: &str) -> Result<Option<String>, String> {
            self.0.lock().unwrap().get(id).cloned().unwrap_or(Ok(None))
        }
        fn channel_name(&self, id: &str) -> String {
            format!("name-{id}")
        }
    }
    fn run(f: &Fake, t: &mut Tracker, ids: &[&str]) -> Vec<LiveStarted> {
        let ids: Vec<String> = ids.iter().map(|s| s.to_string()).collect();
        let mut out = vec![];
        sweep(f, t, &ids, Duration::ZERO, |e| out.push(e));
        out
    }
    fn set(f: &Fake, id: &str, v: Result<Option<String>, String>) {
        f.0.lock().unwrap().insert(id.into(), v);
    }

    #[test]
    fn transitions() {
        let f = Fake::default();
        let mut t = Tracker::default();
        set(&f, "a", Ok(Some("t1".into())));
        assert!(run(&f, &mut t, &["a", "b"]).is_empty(), "first poll never emits");
        assert!(run(&f, &mut t, &["a", "b"]).is_empty(), "still live: no emit");
        set(&f, "b", Ok(Some("hello".into())));
        let ev = run(&f, &mut t, &["a", "b"]);
        assert_eq!(ev, vec![LiveStarted { channel_id: "b".into(), name: "name-b".into(), title: "hello".into() }]);
        assert!(run(&f, &mut t, &["a", "b"]).is_empty(), "once per broadcast");
        set(&f, "b", Ok(None));
        run(&f, &mut t, &["a", "b"]);
        set(&f, "b", Ok(Some("again".into())));
        assert_eq!(run(&f, &mut t, &["a", "b"]).len(), 1, "new broadcast emits again");
    }

    #[test]
    fn errors_keep_state_and_new_ids_do_not_emit() {
        let f = Fake::default();
        let mut t = Tracker::default();
        run(&f, &mut t, &["a"]);
        set(&f, "a", Err("net".into()));
        assert!(run(&f, &mut t, &["a"]).is_empty());
        set(&f, "a", Ok(Some("x".into())));
        assert_eq!(run(&f, &mut t, &["a"]).len(), 1, "offline -> error -> live still emits");
        set(&f, "c", Ok(Some("live".into())));
        assert!(run(&f, &mut t, &["a", "c"]).is_empty(), "newly added already-live id is silent");
    }
}
