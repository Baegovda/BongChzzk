//! Real fullscreen on Windows: cover the whole monitor and tell the taskbar to step back.
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{ITaskbarList2, TaskbarList};
use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, HWND_NOTOPMOST, HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW};

static MAIN: AtomicIsize = AtomicIsize::new(0);
/// 0 = nothing pending; otherwise frames left (high bit pattern: >0 on, <0 off).
static PENDING: AtomicIsize = AtomicIsize::new(0);

/// Ask for `apply(on)` a couple of frames from now (after winit has handled its own fullscreen command).
pub fn request(on: bool) {
    PENDING.store(if on { 3 } else { -3 }, Ordering::SeqCst);
}

/// Call once per frame.
pub fn tick() {
    let p = PENDING.load(Ordering::SeqCst);
    if p == 0 {
        return;
    }
    let next = if p > 0 { p - 1 } else { p + 1 };
    PENDING.store(next, Ordering::SeqCst);
    if next == 0 {
        apply(p > 0);
    }
}

/// Remember the main window handle (called once at startup).
pub fn set_main(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let Ok(h) = cc.window_handle() {
        if let RawWindowHandle::Win32(w) = h.as_raw() {
            MAIN.store(w.hwnd.get(), Ordering::SeqCst);
        }
    }
}

/// Call after the winit fullscreen command. Safe to call repeatedly.
pub fn apply(on: bool) {
    let raw = MAIN.load(Ordering::SeqCst);
    if raw == 0 {
        return;
    }
    let hwnd = HWND(raw as *mut _);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if let Ok(tb) = CoCreateInstance::<_, ITaskbarList2>(&TaskbarList, None, CLSCTX_INPROC_SERVER) {
            if tb.HrInit().is_ok() {
                let _ = tb.MarkFullscreenWindow(hwnd, on);
            }
        }
        if on {
            let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetMonitorInfoW(mon, &mut mi).as_bool() {
                let r: RECT = mi.rcMonitor;
                let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_SHOWWINDOW | SWP_FRAMECHANGED);
            }
        } else {
            let _ = SetWindowPos(hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
        }
    }
}

/// True while an apply is still waiting for its frame.
pub fn busy() -> bool {
    PENDING.load(Ordering::SeqCst) != 0
}
