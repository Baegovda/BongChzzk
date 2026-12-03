//! Windows tray icon (tray-icon crate) on its own thread with a message pump.
//! Left click -> Show, menu "열기" -> Show, "종료" -> Quit.
use std::sync::mpsc::{channel, Receiver, Sender};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, PostThreadMessageW, TranslateMessage, MSG, WM_QUIT,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayEvent {
    Show,
    Quit,
}

pub struct Tray {
    thread_id: u32,
    join: Option<std::thread::JoinHandle<()>>,
}

/// App icon pixels (n x n RGBA): Chzzk-green rounded square with a dark play triangle.
/// Used for both the tray and the window/taskbar icon.
pub fn icon_rgba(n: usize) -> Vec<u8> {
    let mut rgba = vec![0u8; n * n * 4];
    let s = n as f32;
    let rad = s * 0.22;
    for y in 0..n {
        for x in 0..n {
            let i = (y * n + x) * 4;
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            // rounded-square coverage (simple distance to the corner circle)
            let cx = px.clamp(rad, s - rad);
            let cy = py.clamp(rad, s - rad);
            let d = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
            let a = (rad - d + 0.5).clamp(0.0, 1.0);
            if a <= 0.0 {
                continue;
            }
            // play triangle, centered a bit right
            let (tx0, tx1, cyy) = (s * 0.36, s * 0.72, s * 0.5);
            let in_tri = px >= tx0 && px <= tx1 && (py - cyy).abs() <= (tx1 - px) * 0.62;
            let (r, g, b) = if in_tri { (20, 21, 23) } else { (0, 255, 163) };
            rgba[i..i + 4].copy_from_slice(&[r, g, b, (a * 255.0) as u8]);
        }
    }
    rgba
}

fn make_icon() -> Icon {
    let n = 32usize;
    Icon::from_rgba(icon_rgba(n), n as u32, n as u32).expect("icon")
}

impl Tray {
    pub fn start(ctx: eframe::egui::Context) -> (Tray, Receiver<TrayEvent>) {
        let (tx, rx) = channel::<TrayEvent>();
        let (id_tx, id_rx) = channel::<u32>();
        let join = std::thread::Builder::new()
            .name("tray".into())
            .spawn(move || run(ctx, tx, id_tx))
            .expect("spawn tray thread");
        let thread_id = id_rx.recv().unwrap_or(0);
        (Tray { thread_id, join: Some(join) }, rx)
    }
}

fn run(ctx: eframe::egui::Context, tx: Sender<TrayEvent>, id_tx: Sender<u32>) {
    let tid = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
    let _ = id_tx.send(tid);

    let menu = Menu::new();
    let open = MenuItem::new("열기", true, None);
    let quit = MenuItem::new("종료", true, None);
    let _ = menu.append(&open);
    let _ = menu.append(&quit);
    let (open_id, quit_id) = (open.id().clone(), quit.id().clone());

    {
        let (tx, ctx) = (tx.clone(), ctx.clone());
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                let _ = tx.send(TrayEvent::Show);
                ctx.request_repaint();
            }
        }));
    }
    {
        let (tx, ctx) = (tx.clone(), ctx.clone());
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
            let ev = if e.id == open_id {
                TrayEvent::Show
            } else if e.id == quit_id {
                TrayEvent::Quit
            } else {
                return;
            };
            let _ = tx.send(ev);
            ctx.request_repaint();
        })));
    }

    let icon = TrayIconBuilder::new()
        .with_tooltip("BongChzzk")
        .with_icon(make_icon())
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build();
    let _icon = match icon {
        Ok(i) => i,
        Err(e) => {
            eprintln!("[tray] failed to create icon: {e}");
            return;
        }
    };

    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        if self.thread_id != 0 {
            unsafe {
                let _ = PostThreadMessageW(self.thread_id, WM_QUIT, Default::default(), Default::default());
            }
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}
