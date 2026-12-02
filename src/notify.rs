//! Windows toast notifications via WinRT with a registered AppUserModelID "BongChzzk".
//! Clicks (Activated) are reported on the sender set by `set_click_sender` as the channel id.
use std::sync::mpsc::Sender;
use std::sync::{Mutex, OnceLock};
use windows::core::{w, HSTRING, IInspectable, Interface};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

pub const APP_ID: &str = "BongChzzk";

static CLICK_TX: OnceLock<Mutex<Option<Sender<String>>>> = OnceLock::new();
static ALIVE: Mutex<Vec<ToastNotification>> = Mutex::new(Vec::new());

/// Receive channel ids of clicked toasts (only those created with `Some(id)`).
pub fn set_click_sender(tx: Sender<String>) {
    *CLICK_TX.get_or_init(|| Mutex::new(None)).lock().unwrap() = Some(tx);
}

fn register_aumid() {
    let sub = w!("Software\\Classes\\AppUserModelId\\BongChzzk");
    let name = "BongChzzk\0".encode_utf16().collect::<Vec<u16>>();
    unsafe {
        let _ = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            sub,
            w!("DisplayName"),
            REG_SZ.0,
            Some(name.as_ptr() as *const _),
            (name.len() * 2) as u32,
        );
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn show(title: &str, body: &str, channel_id: Option<String>) -> windows::core::Result<()> {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    register_aumid();
    let xml = XmlDocument::new()?;
    xml.LoadXml(&HSTRING::from(format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>",
        esc(title),
        esc(body)
    )))?;
    let toast = ToastNotification::CreateToastNotification(&xml)?;
    if let Some(id) = channel_id {
        toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, _| {
            if let Some(m) = CLICK_TX.get() {
                if let Some(tx) = m.lock().unwrap().as_ref() {
                    let _ = tx.send(id.clone());
                }
            }
            Ok(())
        }))?;
    }
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))?;
    notifier.Show(&toast)?;
    let mut alive = ALIVE.lock().unwrap();
    alive.push(toast);
    if alive.len() > 20 {
        alive.remove(0);
    }
    Ok(())
}

/// Show a toast (non-blocking; runs on a short-lived thread).
pub fn toast(title: &str, body: &str, on_click_channel_id: Option<String>) {
    let (t, b) = (title.to_string(), body.to_string());
    std::thread::spawn(move || {
        if let Err(e) = show(&t, &b, on_click_channel_id) {
            eprintln!("[notify] toast failed: {e}");
        }
    });
}
