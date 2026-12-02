//! Buffering auto-recovery state machine (pure; same escalation/backoff as BongExtend content.js + retrytimer.js).
//! The caller feeds `Sample`s (e.g. every 250 ms from `Player::status()`), executes the returned `Action`,
//! and paints `Decision::overlay` (the on-screen countdown ring).

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    pub enabled: bool,
    /// Seconds of stall before the first recovery (BongExtend `threshold`, default 5).
    pub threshold_sec: f64,
    /// Base seconds between recoveries; grows x1.5 per level (default 10).
    pub cooldown_sec: f64,
    /// Show the countdown overlay (BongExtend `retryTimer`).
    pub show_timer: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self { enabled: true, threshold_sec: 5.0, cooldown_sec: 10.0, show_timer: true }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Audio {
    pub volume: f32,
    pub muted: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub now_ms: u64,
    /// Current playback position in seconds (must advance while playing).
    pub position_secs: f64,
    /// Player says it is waiting for data (empty buffer / loading).
    pub buffering: bool,
    pub user_paused: bool,
    pub ended: bool,
    /// Stream closed / offline / auth needed: never retry.
    pub offline: bool,
    pub audio: Audio,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// 1: nudge to live edge and play again.
    Replay = 0,
    /// 2: pause, jump to live edge, play.
    RestartPlayer = 1,
    /// 3: re-fetch live-detail playback JSON and reload the stream (same Player).
    ReloadStream = 2,
    /// 4: stop and create a fresh Player + play_hls.
    RebuildPlayer = 3,
}
impl Step {
    pub fn from_level(l: u32) -> Step {
        match l {
            0 => Step::Replay,
            1 => Step::RestartPlayer,
            2 => Step::ReloadStream,
            _ => Step::RebuildPlayer,
        }
    }
    pub fn label_ko(self) -> &'static str {
        match self {
            Step::Replay => "1단계: 다시 재생",
            Step::RestartPlayer => "2단계: 플레이어 다시 시작",
            Step::ReloadStream => "3단계: 방송 다시 불러오기",
            Step::RebuildPlayer => "4단계: 플레이어 새로 띄우기",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// Run this recovery step, then re-apply `restore` audio (a rebuilt player resets volume/mute).
    Recover { step: Step, restore: Audio },
    /// Playback is healthy again but audio differs from what was captured before recovery.
    RestoreAudio(Audio),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Overlay {
    /// Milliseconds until the next recovery (0 while busy).
    pub remaining_ms: u64,
    /// Total wait for the ring (remaining/total = ring fill).
    pub total_ms: u64,
    pub step: Step,
    /// A recovery just ran: show "recovering...".
    pub busy: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Decision {
    pub action: Option<Action>,
    pub overlay: Option<Overlay>,
}

pub const SHOW_AFTER_MS: u64 = 1200;
const BUSY_MS: u64 = 1500;
/// Position must advance less than this over `NO_PROGRESS_MS` to count as a stall.
const PROGRESS_EPS: f64 = 0.05;
const NO_PROGRESS_MS: u64 = 1500;
/// Healthy this long -> escalation level resets to step 1.
const GOOD_RESET_MS: u64 = 10_000;

pub fn backoff_ms(level: u32, cooldown_sec: f64) -> f64 {
    cooldown_sec * 1000.0 * 1.5f64.powi(level.saturating_sub(1) as i32)
}

#[derive(Debug, Default)]
pub struct Recovery {
    pub cfg: Config,
    last_pos: f64,
    last_pos_change_ms: u64,
    have_pos: bool,
    stall_since: Option<u64>,
    last_recover: Option<u64>,
    level: u32,
    good_since: Option<u64>,
    busy_until: u64,
    saved_audio: Option<Audio>,
}

impl Recovery {
    pub fn new(cfg: Config) -> Self {
        Self { cfg, ..Default::default() }
    }

    pub fn level(&self) -> u32 {
        self.level
    }

    /// Call when a new stream is loaded (channel switch): forgets everything.
    pub fn reset(&mut self) {
        *self = Recovery::new(self.cfg);
    }

    fn clear_stall(&mut self) {
        self.stall_since = None;
    }

    pub fn update(&mut self, s: &Sample) -> Decision {
        let now = s.now_ms;
        // progress tracking
        if !self.have_pos || (s.position_secs - self.last_pos).abs() >= PROGRESS_EPS || s.position_secs < self.last_pos {
            self.last_pos = s.position_secs;
            self.last_pos_change_ms = now;
            self.have_pos = true;
        }
        if !self.cfg.enabled || s.user_paused || s.ended || s.offline {
            self.clear_stall();
            self.good_since = None;
            return Decision::default();
        }
        let no_progress = now.saturating_sub(self.last_pos_change_ms) >= NO_PROGRESS_MS;
        let stalled = s.buffering || no_progress;

        if !stalled {
            self.clear_stall();
            let gs = *self.good_since.get_or_insert(now);
            let mut d = Decision::default();
            if let Some(a) = self.saved_audio {
                if now >= self.busy_until && a != s.audio {
                    d.action = Some(Action::RestoreAudio(a));
                }
                if now >= self.busy_until {
                    self.saved_audio = None;
                }
            }
            if now.saturating_sub(gs) >= GOOD_RESET_MS {
                self.level = 0;
                self.last_recover = None;
            }
            return d;
        }

        self.good_since = None;
        let since = *self.stall_since.get_or_insert(now);
        let busy = now < self.busy_until;
        let thr = (self.cfg.threshold_sec * 1000.0) as i64;
        let a = thr - (now.saturating_sub(since) as i64);
        let b = match self.last_recover {
            Some(l) => backoff_ms(self.level, self.cfg.cooldown_sec) as i64 - (now.saturating_sub(l) as i64),
            None => i64::MIN,
        };
        let left = a.max(b).max(0) as u64;

        if !busy && left == 0 {
            let step = Step::from_level(self.level);
            let restore = *self.saved_audio.get_or_insert(s.audio);
            self.last_recover = Some(now);
            self.level = (self.level + 1).min(3);
            self.busy_until = now + BUSY_MS;
            self.stall_since = Some(now);
            return Decision {
                action: Some(Action::Recover { step, restore }),
                overlay: self.overlay_busy(step),
            };
        }

        let overlay = if !self.cfg.show_timer {
            None
        } else if busy {
            self.overlay_busy(Step::from_level(self.level.saturating_sub(1)))
        } else if now.saturating_sub(since) < SHOW_AFTER_MS {
            None
        } else {
            let end_a = since as f64 + self.cfg.threshold_sec * 1000.0;
            let end_b = self.last_recover.map(|l| l as f64 + backoff_ms(self.level, self.cfg.cooldown_sec)).unwrap_or(0.0);
            let start = (since.max(self.last_recover.unwrap_or(0))) as f64;
            let total = (end_a.max(end_b) - start).max(1.0) as u64;
            Some(Overlay { remaining_ms: left, total_ms: total, step: Step::from_level(self.level), busy: false })
        };
        Decision { action: None, overlay }
    }

    fn overlay_busy(&self, step: Step) -> Option<Overlay> {
        self.cfg.show_timer.then_some(Overlay { remaining_ms: 0, total_ms: BUSY_MS, step, busy: true })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const AU: Audio = Audio { volume: 0.7, muted: false };

    fn smp(now: u64, pos: f64, buffering: bool) -> Sample {
        Sample { now_ms: now, position_secs: pos, buffering, user_paused: false, ended: false, offline: false, audio: AU }
    }

    /// Feed a stalled stream (buffering, position frozen) every 250 ms; collect (time, action).
    fn run_stall(r: &mut Recovery, from: u64, to: u64) -> Vec<(u64, Action)> {
        let mut out = vec![];
        let mut t = from;
        while t <= to {
            if let Some(a) = r.update(&smp(t, 10.0, true)).action {
                out.push((t, a));
            }
            t += 250;
        }
        out
    }

    #[test]
    fn healthy_does_nothing() {
        let mut r = Recovery::new(Config::default());
        for i in 0..100 {
            let d = r.update(&smp(i * 250, i as f64 * 0.25, false));
            assert_eq!(d, Decision::default());
        }
    }

    #[test]
    fn escalates_with_backoff() {
        let mut r = Recovery::new(Config::default());
        let acts = run_stall(&mut r, 0, 120_000);
        let steps: Vec<Step> = acts.iter().filter_map(|(_, a)| if let Action::Recover { step, .. } = a { Some(*step) } else { None }).collect();
        assert_eq!(&steps[..4], &[Step::Replay, Step::RestartPlayer, Step::ReloadStream, Step::RebuildPlayer]);
        assert_eq!(steps[4], Step::RebuildPlayer);
        // first at threshold (5 s)
        assert_eq!(acts[0].0, 5000);
        // second: backoff(level 1)=10 s after first
        assert_eq!(acts[1].0, 15_000);
        // third: backoff(level 2)=15 s
        assert_eq!(acts[2].0, 30_000);
        // fourth: backoff(level 3)=22.5 s -> 52.5 s
        assert_eq!(acts[3].0, 52_500);
    }

    #[test]
    fn overlay_counts_down() {
        let mut r = Recovery::new(Config::default());
        assert!(r.update(&smp(0, 1.0, true)).overlay.is_none());
        assert!(r.update(&smp(1000, 1.0, true)).overlay.is_none()); // < SHOW_AFTER
        let o = r.update(&smp(2000, 1.0, true)).overlay.unwrap();
        assert_eq!((o.remaining_ms, o.total_ms, o.busy, o.step), (3000, 5000, false, Step::Replay));
        let d = r.update(&smp(5000, 1.0, true));
        assert!(matches!(d.action, Some(Action::Recover { step: Step::Replay, .. })));
        assert!(d.overlay.unwrap().busy);
        // after busy window the countdown targets the next step
        let o = r.update(&smp(7000, 1.0, true)).overlay.unwrap();
        assert_eq!(o.step, Step::RestartPlayer);
        assert_eq!(o.remaining_ms, 8000);
    }

    #[test]
    fn timer_hidden_when_disabled() {
        let mut r = Recovery::new(Config { show_timer: false, ..Default::default() });
        assert!(r.update(&smp(0, 1.0, true)).overlay.is_none());
        assert!(r.update(&smp(3000, 1.0, true)).overlay.is_none());
        assert!(r.update(&smp(5000, 1.0, true)).action.is_some());
    }

    #[test]
    fn no_progress_counts_as_stall_without_flag() {
        let mut r = Recovery::new(Config::default());
        let mut got = None;
        for i in 0..40u64 {
            if let Some(a) = r.update(&smp(i * 250, 5.0, false)).action {
                got = Some(i * 250);
                let _ = a;
                break;
            }
        }
        // stall starts being detected after NO_PROGRESS_MS, then threshold
        assert_eq!(got, Some(NO_PROGRESS_MS + 5000));
    }

    #[test]
    fn user_pause_offline_ended_disabled_never_recover() {
        for f in 0..4 {
            let mut r = Recovery::new(Config { enabled: f != 3, ..Default::default() });
            for i in 0..80u64 {
                let mut s = smp(i * 250, 1.0, true);
                s.user_paused = f == 0;
                s.offline = f == 1;
                s.ended = f == 2;
                assert_eq!(r.update(&s), Decision::default());
            }
        }
    }

    #[test]
    fn recovery_ends_and_level_resets_after_good_run() {
        let mut r = Recovery::new(Config::default());
        run_stall(&mut r, 0, 5000);
        assert_eq!(r.level(), 1);
        // recovered: position advances for >10 s
        let mut t = 6000;
        let mut pos = 10.0;
        while t < 20_000 {
            pos += 0.25;
            r.update(&smp(t, pos, false));
            t += 250;
        }
        assert_eq!(r.level(), 0);
        // next stall starts again at step 1 after threshold
        let acts = run_stall(&mut r, 20_000, 26_000);
        assert!(matches!(acts[0].1, Action::Recover { step: Step::Replay, .. }));
    }

    #[test]
    fn audio_restored_after_recovery() {
        let mut r = Recovery::new(Config::default());
        let acts = run_stall(&mut r, 0, 5000);
        assert!(matches!(acts[0].1, Action::Recover { restore, .. } if restore == AU));
        // player rebuilt: volume reset to 1.0, playing fine
        let mut t = 6000;
        let mut pos = 10.0;
        let mut restored = false;
        while t < 10_000 {
            pos += 0.25;
            let mut s = smp(t, pos, false);
            s.audio = Audio { volume: 1.0, muted: false };
            if let Some(Action::RestoreAudio(a)) = r.update(&s).action {
                assert_eq!(a, AU);
                restored = true;
            }
            t += 250;
        }
        assert!(restored);
    }
}
