//! Receives the Naver login cookies from the BongExtend browser extension over
//! http://127.0.0.1:47653 and keeps them in `login.json` next to the exe.
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const PORT: u16 = 47653;

#[derive(Clone, Default)]
pub struct Cookies {
    pub nid_aut: String,
    pub nid_ses: String,
}

#[derive(Default)]
pub struct Store {
    pub cookies: Mutex<Option<Cookies>>,
    /// Bumped every time new cookies arrive.
    pub generation: std::sync::atomic::AtomicU64,
}

fn data_path() -> std::path::PathBuf {
    let dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_default();
    dir.join("login.json")
}

fn load_file() -> Option<Cookies> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(data_path()).ok()?).ok()?;
    let c = Cookies { nid_aut: v["nid_aut"].as_str()?.into(), nid_ses: v["nid_ses"].as_str()?.into() };
    (!c.nid_aut.is_empty() && !c.nid_ses.is_empty()).then_some(c)
}

pub fn clear() {
    let _ = std::fs::remove_file(data_path());
}

pub fn start(ctx: eframe::egui::Context) -> Arc<Store> {
    let store = Arc::new(Store::default());
    if let Some(c) = load_file() {
        *store.cookies.lock().unwrap() = Some(c);
        store.generation.store(1, std::sync::atomic::Ordering::SeqCst);
    }
    let s = store.clone();
    std::thread::spawn(move || {
        let Ok(l) = TcpListener::bind(("127.0.0.1", PORT)) else {
            eprintln!("[login] port {PORT} busy (another BongChzzk running?)");
            return;
        };
        for conn in l.incoming().flatten() {
            let _ = handle(conn, &s, &ctx);
        }
    });
    store
}

fn respond(c: &mut TcpStream, status: &str, body: &str, origin: &str) {
    let h = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: {origin}\r\nAccess-Control-Allow-Headers: Content-Type, X-BongChzzk\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = c.write_all(h.as_bytes());
}

fn handle(mut c: TcpStream, s: &Store, ctx: &eframe::egui::Context) -> std::io::Result<()> {
    c.set_read_timeout(Some(Duration::from_secs(3)))?;
    let mut buf = Vec::new();
    let mut tmp = [0u8; 2048];
    let (head_end, content_len) = loop {
        let n = c.read(&mut tmp)?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if buf.len() > 65536 {
            return Ok(());
        }
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..p]).to_lowercase();
            let cl = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
            break (p + 4, cl);
        }
    };
    while buf.len() < head_end + content_len {
        let n = c.read(&mut tmp)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let first = head.lines().next().unwrap_or("");
    let origin = head
        .lines()
        .find_map(|l| l.to_lowercase().starts_with("origin:").then(|| l[7..].trim().to_string()))
        .unwrap_or_default();
    // Only browser extensions (or no Origin, e.g. curl) may talk to us.
    let origin_ok = origin.is_empty() || origin.starts_with("chrome-extension://") || origin.starts_with("moz-extension://");
    if !origin_ok {
        respond(&mut c, "403 Forbidden", "no", "null");
        return Ok(());
    }
    if first.starts_with("OPTIONS") {
        respond(&mut c, "204 No Content", "", &origin);
    } else if first.starts_with("GET /ping") {
        respond(&mut c, "200 OK", "BongChzzk", &origin);
    } else if first.starts_with("POST /login") && head.to_lowercase().contains("x-bongchzzk:") {
        let body = &buf[head_end..(head_end + content_len).min(buf.len())];
        let v: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
        let (a, e) = (v["nid_aut"].as_str().unwrap_or(""), v["nid_ses"].as_str().unwrap_or(""));
        if a.is_empty() || e.is_empty() || a.len() > 8192 || e.len() > 8192 {
            respond(&mut c, "400 Bad Request", "{\"ok\":false}", &origin);
            return Ok(());
        }
        let new = Cookies { nid_aut: a.into(), nid_ses: e.into() };
        let changed = {
            let mut g = s.cookies.lock().unwrap();
            let ch = g.as_ref().map(|o| o.nid_aut != new.nid_aut || o.nid_ses != new.nid_ses).unwrap_or(true);
            *g = Some(new.clone());
            ch
        };
        if changed {
            let _ = std::fs::write(data_path(), serde_json::json!({"nid_aut": new.nid_aut, "nid_ses": new.nid_ses}).to_string());
            s.generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            ctx.request_repaint();
        }
        respond(&mut c, "200 OK", "{\"ok\":true}", &origin);
    } else {
        respond(&mut c, "404 Not Found", "no", &origin);
    }
    Ok(())
}
