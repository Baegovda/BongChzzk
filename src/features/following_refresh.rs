//! Following list auto-refresh policy (pure). The caller owns the timer and the HTTP call.

pub const ALLOWED_SECS: [u32; 4] = [5, 10, 30, 60];
const MAX_DELAY_MS: u64 = 300_000;

/// Invalid values -> 5 s.
pub fn normalize_interval(sec: u32) -> u32 {
    if ALLOWED_SECS.contains(&sec) { sec } else { 5 }
}

/// Delay before the next refresh: base * 2^failures (failures capped at 10), max 5 min.
pub fn next_delay_ms(interval_sec: u32, failures: u32) -> u64 {
    let base = normalize_interval(interval_sec) as u64 * 1000;
    (base << failures.min(10)).min(MAX_DELAY_MS)
}

#[derive(Debug, Clone, Default)]
pub struct RefreshState {
    pub last_attempt_ms: Option<u64>,
    pub failures: u32,
    pub last_signature: Option<String>,
}

pub struct RefreshInput {
    pub now_ms: u64,
    pub enabled: bool,
    /// Following screen is shown or the app is visible (avoid polling while minimized/hidden).
    pub visible: bool,
    pub interval_sec: u32,
}

impl RefreshState {
    /// True when a refresh should start now. Always true on the very first call (if enabled+visible).
    pub fn should_refresh(&self, i: &RefreshInput) -> bool {
        if !i.enabled || !i.visible {
            return false;
        }
        match self.last_attempt_ms {
            None => true,
            Some(t) => i.now_ms.saturating_sub(t) >= next_delay_ms(i.interval_sec, self.failures),
        }
    }

    /// Milliseconds until the next refresh is due (0 = now).
    pub fn wait_ms(&self, now_ms: u64, interval_sec: u32) -> u64 {
        match self.last_attempt_ms {
            None => 0,
            Some(t) => (t + next_delay_ms(interval_sec, self.failures)).saturating_sub(now_ms),
        }
    }

    pub fn on_attempt(&mut self, now_ms: u64) {
        self.last_attempt_ms = Some(now_ms);
    }

    pub fn on_failure(&mut self) {
        self.failures = self.failures.saturating_add(1);
    }

    /// Record a successful fetch. Returns true when the live set changed since the last success
    /// (first observation is not a change).
    pub fn on_success(&mut self, signature: String) -> bool {
        self.failures = 0;
        let changed = self.last_signature.as_ref().is_some_and(|p| *p != signature);
        self.last_signature = Some(signature);
        changed
    }
}

/// Order-independent signature of the live channel ids.
pub fn live_signature(live_ids: &[String]) -> String {
    let mut v: Vec<&str> = live_ids.iter().map(|s| s.as_str()).collect();
    v.sort_unstable();
    v.dedup();
    v.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays() {
        assert_eq!(normalize_interval(7), 5);
        assert_eq!(normalize_interval(30), 30);
        assert_eq!(next_delay_ms(5, 0), 5000);
        assert_eq!(next_delay_ms(5, 3), 40_000);
        assert_eq!(next_delay_ms(60, 10), 300_000);
        assert_eq!(next_delay_ms(60, 99), 300_000);
    }

    #[test]
    fn policy() {
        let mut s = RefreshState::default();
        let inp = |now, vis| RefreshInput { now_ms: now, enabled: true, visible: vis, interval_sec: 10 };
        assert!(s.should_refresh(&inp(0, true)));
        assert!(!s.should_refresh(&inp(0, false)));
        s.on_attempt(1000);
        assert!(!s.should_refresh(&inp(5000, true)));
        assert!(s.should_refresh(&inp(11_000, true)));
        assert_eq!(s.wait_ms(5000, 10), 6000);
        s.on_failure();
        assert!(!s.should_refresh(&inp(11_000, true)));
        assert!(s.should_refresh(&inp(21_000, true)));
        let off = RefreshInput { now_ms: 99999, enabled: false, visible: true, interval_sec: 5 };
        assert!(!s.should_refresh(&off));
    }

    #[test]
    fn change_detection() {
        let mut s = RefreshState::default();
        assert!(!s.on_success(live_signature(&["b".into(), "a".into()])));
        assert!(!s.on_success(live_signature(&["a".into(), "b".into()])));
        assert!(s.on_success(live_signature(&["a".into()])));
        s.on_failure();
        s.on_success("x".into());
        assert_eq!(s.failures, 0);
    }
}
