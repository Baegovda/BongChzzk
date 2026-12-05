//! Startup timing. Each run appends one block to startup.log next to the exe (last ~20 runs kept):
//! how long Windows took to get to `main` (exe loading, virus scan), minutes since boot, and each step.
use std::io::Write;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::SystemInformation::{GetSystemTimeAsFileTime, GetTickCount64};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

static START: OnceLock<Instant> = OnceLock::new();
static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());
static DONE: Mutex<bool> = Mutex::new(false);

fn ft(f: FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
}

/// ms from process creation to now (time Windows spent before our code ran).
fn since_process_created() -> u64 {
    unsafe {
        let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        if GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u).is_err() {
            return 0;
        }
        let now = GetSystemTimeAsFileTime();
        ft(now).saturating_sub(ft(c)) / 10_000
    }
}

pub fn start() {
    START.get_or_init(Instant::now);
    let pre = since_process_created();
    let up_min = unsafe { GetTickCount64() } / 60_000;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut l = LINES.lock().unwrap();
    l.push(format!("== run (computer on for {up_min} min) args: {}", args.join(" ")));
    l.push(format!("{pre:>6} windows loaded the program (before main)"));
}

pub fn mark(step: &str) {
    if *DONE.lock().unwrap() {
        return;
    }
    let ms = START.get().map(|s| s.elapsed().as_millis()).unwrap_or(0);
    LINES.lock().unwrap().push(format!("{ms:>6} {step}"));
}

/// Write this run's block to startup.log (keeps the newest ~20 runs). Call once startup is over.
pub fn finish() {
    {
        let mut d = DONE.lock().unwrap();
        if *d {
            return;
        }
        *d = true;
    }
    let Some(path) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("startup.log"))) else { return };
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let mut blocks: Vec<&str> = old.split("\n== ").collect();
    if blocks.len() > 19 {
        blocks.drain(..blocks.len() - 19);
    }
    let mut out = blocks.join("\n== ");
    if !out.is_empty() && !out.starts_with("== ") {
        out = format!("== {out}");
    }
    if let Ok(mut f) = std::fs::File::create(&path) {
        let _ = f.write_all(out.as_bytes());
        if !out.is_empty() && !out.ends_with('\n') {
            let _ = f.write_all(b"\n");
        }
        for line in LINES.lock().unwrap().iter() {
            let _ = writeln!(f, "{line}");
        }
    }
}

/// Call every frame: writes the log once the first data arrived (`ready`) or after 20 s.
pub fn maybe_finish(ready: bool) {
    let late = START.get().map(|s| s.elapsed().as_secs() >= 20).unwrap_or(false);
    if ready || late {
        finish();
    }
}
