//! All feature settings, persisted as `settings.json` next to the exe (atomic write) + backup/restore.
use super::interest::InterestStreamer;
use super::logs::{LogEntry, MAX_HISTORY};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const BACKUP_KIND: &str = "bongchzzk-backup";
pub const BACKUP_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // buffering recovery
    #[serde(alias = "enabled")]
    pub buffer_recovery: bool,
    pub threshold_sec: u32,
    pub cooldown_sec: u32,
    #[serde(alias = "toast")]
    pub recovery_toast: bool,
    #[serde(alias = "retryTimer")]
    pub retry_timer: bool,
    // picture
    #[serde(alias = "lockQuality")]
    pub lock_quality: bool,
    /// Max height to lock to: 144/270/360/480/720/1080.
    #[serde(alias = "targetQuality")]
    pub target_quality: u32,
    pub vivid: bool,
    // layout / player
    #[serde(alias = "autoWide")]
    pub auto_wide: bool,
    #[serde(alias = "wideFullscreen")]
    pub wide_fullscreen: bool,
    #[serde(alias = "autoPlay")]
    pub auto_play: bool,
    #[serde(alias = "arrowSeek")]
    pub arrow_seek: bool,
    /// 5, 10, 15 or 30.
    #[serde(alias = "seekSeconds")]
    pub seek_seconds: u32,
    pub hw_accel: bool,
    pub close_notices: bool,
    pub hide_time_guide: bool,
    // viewer count
    #[serde(alias = "viewerOverlay")]
    pub viewer_overlay: bool,
    #[serde(alias = "viewerChat")]
    pub viewer_chat: bool,
    // chat / ranking
    #[serde(alias = "hideRanking")]
    pub hide_ranking: bool,
    #[serde(alias = "blurRankNames")]
    pub blur_rank_names: bool,
    /// 0 = default, else 12..=28.
    #[serde(alias = "chatFontSize")]
    pub chat_font_size: u32,
    pub chat_panel_width: f32,
    // log (통나무)
    #[serde(alias = "autoLogPower")]
    pub auto_log_power: bool,
    #[serde(alias = "logPowerCount")]
    pub log_power_count: bool,
    // following
    #[serde(alias = "followRefresh")]
    pub follow_refresh: bool,
    /// 5, 10, 30 or 60.
    #[serde(alias = "followInterval")]
    pub follow_interval: u32,
    // interest streamers / auto switch
    #[serde(alias = "watchEnabled")]
    pub watch_enabled: bool,
    pub notify_interest: bool,
    #[serde(alias = "watchList")]
    pub interest: Vec<InterestStreamer>,
    pub log_history: Vec<LogEntry>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            buffer_recovery: true,
            threshold_sec: 5,
            cooldown_sec: 10,
            recovery_toast: true,
            retry_timer: true,
            lock_quality: true,
            target_quality: 1080,
            vivid: true,
            auto_wide: true,
            wide_fullscreen: true,
            auto_play: true,
            arrow_seek: true,
            seek_seconds: 5,
            hw_accel: true,
            close_notices: true,
            hide_time_guide: true,
            viewer_overlay: true,
            viewer_chat: true,
            hide_ranking: true,
            blur_rank_names: false,
            chat_font_size: 0,
            chat_panel_width: 340.0,
            auto_log_power: true,
            log_power_count: true,
            follow_refresh: true,
            follow_interval: 5,
            watch_enabled: true,
            notify_interest: true,
            interest: vec![],
            log_history: vec![],
        }
    }
}

impl Settings {
    /// Clamp every value into its valid range (used after load/import).
    pub fn normalize(&mut self) {
        self.threshold_sec = self.threshold_sec.clamp(1, 60);
        self.cooldown_sec = self.cooldown_sec.clamp(1, 120);
        const Q: [u32; 6] = [144, 270, 360, 480, 720, 1080];
        if !Q.contains(&self.target_quality) {
            self.target_quality = 1080;
        }
        if ![5, 10, 15, 30].contains(&self.seek_seconds) {
            self.seek_seconds = 5;
        }
        self.follow_interval = super::following_refresh::normalize_interval(self.follow_interval);
        if self.chat_font_size != 0 && !(12..=28).contains(&self.chat_font_size) {
            self.chat_font_size = 0;
        }
        if !self.chat_panel_width.is_finite() {
            self.chat_panel_width = 340.0;
        }
        self.chat_panel_width = self.chat_panel_width.clamp(200.0, 800.0);
        self.interest.retain(|s| s.channel_id.len() == 32);
        let mut seen = std::collections::HashSet::new();
        self.interest.retain(|s| seen.insert(s.channel_id.clone()));
        self.log_history.truncate(MAX_HISTORY);
    }

    pub fn buffer_config(&self) -> super::buffer_recovery::Config {
        super::buffer_recovery::Config {
            enabled: self.buffer_recovery,
            threshold_sec: self.threshold_sec as f64,
            cooldown_sec: self.cooldown_sec as f64,
            show_timer: self.retry_timer,
        }
    }
}

/// `<exe dir>/settings.json`.
pub fn default_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("settings.json")))
        .unwrap_or_else(|| PathBuf::from("settings.json"))
}

/// Missing file -> defaults. Corrupt file -> defaults, original kept as `settings.json.bad`.
pub fn load_from(path: &Path) -> Settings {
    let Ok(text) = std::fs::read_to_string(path) else { return Settings::default() };
    match serde_json::from_str::<Settings>(&text) {
        Ok(mut s) => {
            s.normalize();
            s
        }
        Err(_) => {
            let _ = std::fs::rename(path, path.with_extension("json.bad"));
            Settings::default()
        }
    }
}

pub fn load() -> Settings {
    load_from(&default_path())
}

/// Atomic: write `<path>.tmp`, fsync, rename over the target.
pub fn save_to(path: &Path, s: &Settings) -> std::io::Result<()> {
    let json = serde_json::to_string_pretty(s).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(json.as_bytes())?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

pub fn save(s: &Settings) -> std::io::Result<()> {
    save_to(&default_path(), s)
}

#[derive(Serialize, Deserialize)]
struct Backup {
    kind: String,
    version: u32,
    exported_at_ms: u64,
    settings: Settings,
}

/// Backup JSON text (settings + interest streamers + log history).
pub fn export_backup(s: &Settings, now_ms: u64) -> String {
    let b = Backup { kind: BACKUP_KIND.into(), version: BACKUP_VERSION, exported_at_ms: now_ms, settings: s.clone() };
    serde_json::to_string_pretty(&b).unwrap_or_default()
}

/// Accepts a backup file or a bare settings object (also BongExtend-style camelCase keys). Returns normalized settings.
pub fn import_backup(text: &str) -> Result<Settings, String> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
    let obj = if v.get("kind").and_then(|k| k.as_str()) == Some(BACKUP_KIND) {
        if v.get("version").and_then(|n| n.as_u64()).unwrap_or(0) > BACKUP_VERSION as u64 {
            return Err("backup is from a newer version".into());
        }
        v.get("settings").cloned().ok_or("backup has no settings")?
    } else if v.is_object() {
        v
    } else {
        return Err("unrecognized backup".into());
    };
    let mut s: Settings = serde_json::from_value(obj).map_err(|e| format!("bad settings: {e}"))?;
    s.normalize();
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::interest;

    fn tmpdir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("bongchzzk-test-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn defaults_roundtrip_and_atomic_save() {
        let d = tmpdir("save");
        let p = d.join("settings.json");
        assert_eq!(load_from(&p), Settings::default());
        let mut s = Settings::default();
        s.chat_font_size = 18;
        interest::add(&mut s.interest, "4de764d9dad3b25602284be6db3ac647", "A");
        save_to(&p, &s).unwrap();
        save_to(&p, &s).unwrap(); // overwrite
        assert!(!p.with_extension("json.tmp").exists());
        assert_eq!(load_from(&p), s);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn corrupt_file_falls_back_and_is_kept() {
        let d = tmpdir("bad");
        let p = d.join("settings.json");
        std::fs::write(&p, "{ not json").unwrap();
        assert_eq!(load_from(&p), Settings::default());
        assert!(p.with_extension("json.bad").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn partial_file_gets_defaults_and_clamps() {
        let d = tmpdir("part");
        let p = d.join("settings.json");
        std::fs::write(&p, r#"{"chat_font_size": 99, "seek_seconds": 7, "follow_interval": 3}"#).unwrap();
        let s = load_from(&p);
        assert_eq!((s.chat_font_size, s.seek_seconds, s.follow_interval), (0, 5, 5));
        assert!(s.auto_play);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn backup_roundtrip_includes_interest_and_history() {
        let mut s = Settings::default();
        s.blur_rank_names = true;
        interest::add(&mut s.interest, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "x");
        s.log_history.push(LogEntry { at_ms: 5, channel: "c".into(), ..Default::default() });
        let text = export_backup(&s, 123);
        assert_eq!(import_backup(&text).unwrap(), s);
    }

    #[test]
    fn import_rejects_garbage_and_newer() {
        assert!(import_backup("nope").is_err());
        assert!(import_backup("[1]").is_err());
        assert!(import_backup(r#"{"kind":"bongchzzk-backup","version":99,"settings":{}}"#).is_err());
    }

    #[test]
    fn import_bongextend_style_keys() {
        let s = import_backup(r#"{"retryTimer":false,"targetQuality":720,"followInterval":30,"chatFontSize":16,
            "watchList":[{"channel_id":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}]}"#)
        .unwrap();
        assert!(!s.retry_timer);
        assert_eq!((s.target_quality, s.follow_interval, s.chat_font_size), (720, 30, 16));
        assert_eq!(s.interest.len(), 1);
    }

    #[test]
    fn normalize_dedups_interest() {
        let mut s = Settings::default();
        let e = InterestStreamer { channel_id: "a".repeat(32), name: String::new() };
        s.interest = vec![e.clone(), e, InterestStreamer { channel_id: "short".into(), name: String::new() }];
        s.normalize();
        assert_eq!(s.interest.len(), 1);
    }

    #[test]
    fn default_path_is_next_to_exe() {
        assert_eq!(default_path().file_name().unwrap(), "settings.json");
    }
}
