//! Prints live Chzzk chat. Usage: chat_cli <chatChannelId> [seconds]
//! Find chatChannelId: api live-detail -> content.chatChannelId.
#[path = "../src/chat/mod.rs"]
mod chat;

use chat::ChatEvent;
use std::time::{Duration, Instant};

fn main() {
    let mut a = std::env::args().skip(1);
    let cid = a.next().expect("usage: chat_cli <chatChannelId> [seconds]");
    let secs: u64 = a.next().and_then(|s| s.parse().ok()).unwrap_or(30);
    let auth = match (std::env::var("NID_AUT"), std::env::var("NID_SES")) {
        (Ok(a), Ok(s)) => Some(chat::ChatAuth { nid_aut: a, nid_ses: s }),
        _ => None,
    };
    let c = chat::ChatClient::connect(cid, auth);
    let rx = c.events();
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        let Ok(e) = rx.recv_timeout(Duration::from_millis(200)) else { continue };
        match e {
            ChatEvent::Message { sender, text, emojis, recent, .. } => println!(
                "{}[{}] {} (badges={}, color={:?}, emojis={}): {}",
                if recent { "(old) " } else { "" }, sender.role, sender.nickname, sender.badges.len(), sender.nickname_color, emojis.len(), text),
            ChatEvent::Donation { sender, amount, text, kind, .. } => println!("DONATION {:?} {} won from {}: {}", kind, amount, sender.nickname, text),
            other => println!("{:?}", other),
        }
    }
    c.close();
    println!("closed");
}
