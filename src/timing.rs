//! Startup timing: writes "<ms> <step>" lines to startup.log next to the exe (overwritten each run).
use std::io::Write;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();
static LOG: Mutex<Option<std::fs::File>> = Mutex::new(None);

pub fn start() {
    START.get_or_init(Instant::now);
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        *LOG.lock().unwrap() = std::fs::File::create(dir.join("startup.log")).ok();
    }
}

pub fn mark(step: &str) {
    let ms = START.get().map(|s| s.elapsed().as_millis()).unwrap_or(0);
    if let Some(f) = LOG.lock().unwrap().as_mut() {
        let _ = writeln!(f, "{ms:>6} {step}");
    }
}
