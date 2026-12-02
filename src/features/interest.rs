//! Interest streamer list (persisted inside `Settings.interest`) + auto-switch helpers.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct InterestStreamer {
    pub channel_id: String,
    pub name: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum AddResult {
    Added(String),
    Duplicate(String),
    Invalid,
}

fn is_hex32(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Accepts a 32-hex channel id or a chzzk.naver.com URL (`/<id>`, `/live/<id>`, `/<id>/videos`...).
pub fn parse_channel_input(input: &str) -> Option<String> {
    let s = input.trim();
    if is_hex32(s) {
        return Some(s.to_ascii_lowercase());
    }
    let rest = s.strip_prefix("https://").or_else(|| s.strip_prefix("http://")).unwrap_or(s);
    let (host, path) = rest.split_once('/')?;
    let host = host.to_ascii_lowercase();
    if host != "chzzk.naver.com" && !host.ends_with(".chzzk.naver.com") {
        return None;
    }
    let path = path.split(['?', '#']).next().unwrap_or("");
    let mut parts = path.split('/').filter(|p| !p.is_empty());
    let first = parts.next()?;
    let id = if first == "live" { parts.next()? } else { first };
    is_hex32(id).then(|| id.to_ascii_lowercase())
}

pub fn add(list: &mut Vec<InterestStreamer>, input: &str, name: &str) -> AddResult {
    let Some(id) = parse_channel_input(input) else { return AddResult::Invalid };
    if list.iter().any(|s| s.channel_id == id) {
        return AddResult::Duplicate(id);
    }
    list.push(InterestStreamer { channel_id: id.clone(), name: name.trim().to_string() });
    AddResult::Added(id)
}

pub fn remove(list: &mut Vec<InterestStreamer>, channel_id: &str) -> bool {
    let n = list.len();
    list.retain(|s| s.channel_id != channel_id);
    list.len() != n
}

/// Move an entry (priority order matters for auto-switch). Returns false if out of range.
pub fn move_to(list: &mut Vec<InterestStreamer>, from: usize, to: usize) -> bool {
    if from >= list.len() || to >= list.len() {
        return false;
    }
    let it = list.remove(from);
    list.insert(to, it);
    true
}

pub fn set_name(list: &mut [InterestStreamer], channel_id: &str, name: &str) {
    if let Some(s) = list.iter_mut().find(|s| s.channel_id == channel_id) {
        s.name = name.trim().to_string();
    }
}

pub fn list(list: &[InterestStreamer]) -> &[InterestStreamer] {
    list
}

/// `status` values are live-status strings ("OPEN"/"CLOSE"). Returns ids that went not-OPEN -> OPEN.
/// A channel with no previous record is NOT a transition (avoids a notification burst at startup).
pub fn detect_transitions(prev: &HashMap<String, String>, now: &HashMap<String, String>) -> Vec<String> {
    let mut out: Vec<String> = now
        .iter()
        .filter(|(id, st)| st.as_str() == "OPEN" && prev.get(*id).is_some_and(|p| p != "OPEN"))
        .map(|(id, _)| id.clone())
        .collect();
    out.sort();
    out
}

/// First interest streamer (list order = priority) among `live_now`, except the one already watched.
pub fn pick_target(list: &[InterestStreamer], live_now: &[String], watching: Option<&str>) -> Option<String> {
    list.iter()
        .map(|s| &s.channel_id)
        .find(|id| live_now.contains(id) && Some(id.as_str()) != watching)
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: &str = "4de764d9dad3b25602284be6db3ac647";
    const B: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    #[test]
    fn parse() {
        assert_eq!(parse_channel_input(A).as_deref(), Some(A));
        assert_eq!(parse_channel_input(&A.to_uppercase()).as_deref(), Some(A));
        assert_eq!(parse_channel_input(&format!("https://chzzk.naver.com/live/{A}?x=1")).as_deref(), Some(A));
        assert_eq!(parse_channel_input(&format!("chzzk.naver.com/{A}/videos")).as_deref(), Some(A));
        assert_eq!(parse_channel_input(&format!("https://evil.com/{A}")), None);
        assert_eq!(parse_channel_input("hello"), None);
        assert_eq!(parse_channel_input("https://chzzk.naver.com/live"), None);
    }

    #[test]
    fn add_remove_move() {
        let mut l = vec![];
        assert_eq!(add(&mut l, A, " x "), AddResult::Added(A.into()));
        assert_eq!(add(&mut l, A, "y"), AddResult::Duplicate(A.into()));
        assert_eq!(add(&mut l, "nope", ""), AddResult::Invalid);
        add(&mut l, B, "b");
        assert!(move_to(&mut l, 1, 0));
        assert_eq!(l[0].channel_id, B);
        assert!(!move_to(&mut l, 5, 0));
        set_name(&mut l, A, "Alice");
        assert_eq!(l[1].name, "Alice");
        assert!(remove(&mut l, A));
        assert!(!remove(&mut l, A));
        assert_eq!(super::list(&l).len(), 1);
    }

    #[test]
    fn transitions_and_target() {
        let m = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<HashMap<_, _>>();
        let prev = m(&[(A, "CLOSE"), (B, "OPEN")]);
        let now = m(&[(A, "OPEN"), (B, "OPEN"), ("c", "OPEN")]);
        assert_eq!(detect_transitions(&prev, &now), vec![A.to_string()]);
        let mut l = vec![];
        add(&mut l, B, "");
        add(&mut l, A, "");
        let live = vec![A.to_string(), B.to_string()];
        assert_eq!(pick_target(&l, &live, None).as_deref(), Some(B));
        assert_eq!(pick_target(&l, &live, Some(B)).as_deref(), Some(A));
        assert_eq!(pick_target(&l, &[], None), None);
    }
}
