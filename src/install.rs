//! Windows integration: "Installed apps" entry, Start menu + desktop shortcuts, run-at-startup, uninstall.
//! Everything is per-user (HKCU / user folders), so no admin rights are needed.
use std::path::{Path, PathBuf};
use windows::core::{Interface, HSTRING};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegGetValueW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE,
    REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
};
use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Programs, IShellLinkW, SHGetKnownFolderPath, ShellLink, KF_FLAG_DEFAULT};
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_YESNO};

const APP: &str = "BongChzzk";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\BongChzzk";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const OWN_KEY: &str = r"Software\BongChzzk";

fn exe() -> Option<PathBuf> {
    std::env::current_exe().ok()
}

/// Dev/test builds (cargo target folders) must not register themselves.
fn is_dev(p: &Path) -> bool {
    let s = p.to_string_lossy().to_lowercase();
    s.contains(r"\target\") || s.contains(r"\buildtemp\")
}

fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

fn shortcut_paths() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(p) = known_folder(&FOLDERID_Programs) {
        v.push(p.join(format!("{APP}.lnk")));
    }
    if let Some(p) = known_folder(&FOLDERID_Desktop) {
        v.push(p.join(format!("{APP}.lnk")));
    }
    v
}

fn make_shortcut(lnk: &Path, target: &Path) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let sl: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| e.to_string())?;
        let t = HSTRING::from(target.as_os_str());
        sl.SetPath(&t).map_err(|e| e.to_string())?;
        if let Some(dir) = target.parent() {
            sl.SetWorkingDirectory(&HSTRING::from(dir.as_os_str())).map_err(|e| e.to_string())?;
        }
        sl.SetIconLocation(&t, 0).map_err(|e| e.to_string())?;
        sl.SetDescription(&HSTRING::from("치지직 방송 보기")).map_err(|e| e.to_string())?;
        let pf: IPersistFile = sl.cast().map_err(|e| e.to_string())?;
        pf.Save(&HSTRING::from(lnk.as_os_str()), true).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn open_key(path: &str) -> Option<HKEY> {
    unsafe {
        let mut k = HKEY::default();
        let r = RegCreateKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), None, None, REG_OPTION_NON_VOLATILE, KEY_WRITE, None, &mut k, None);
        r.is_ok().then_some(k)
    }
}

fn set_str(k: HKEY, name: &str, val: &str) {
    let w: Vec<u16> = val.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = unsafe { std::slice::from_raw_parts(w.as_ptr() as *const u8, w.len() * 2) };
    unsafe {
        let _ = RegSetValueExW(k, &HSTRING::from(name), None, REG_SZ, Some(bytes));
    }
}

fn set_dword(k: HKEY, name: &str, val: u32) {
    unsafe {
        let _ = RegSetValueExW(k, &HSTRING::from(name), None, REG_DWORD, Some(&val.to_le_bytes()));
    }
}

fn get_str(path: &str, name: &str) -> Option<String> {
    unsafe {
        let mut buf = vec![0u16; 2048];
        let mut len = (buf.len() * 2) as u32;
        let r = RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut len));
        if r.is_err() {
            return None;
        }
        let n = (len as usize / 2).saturating_sub(1);
        Some(String::from_utf16_lossy(&buf[..n]))
    }
}

fn delete_value(path: &str, name: &str) {
    if let Some(k) = open_key(path) {
        unsafe {
            let _ = RegDeleteValueW(k, &HSTRING::from(name));
            let _ = RegCloseKey(k);
        }
    }
}

fn dir_size_kb(dir: &Path) -> u32 {
    std::fs::read_dir(dir)
        .map(|rd| rd.flatten().filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum::<u64>() / 1024)
        .unwrap_or(0) as u32
}

/// Called at startup (on a worker thread). Keeps the Installed-apps entry current, and creates the
/// Start menu and desktop shortcuts the first time this exe path is seen.
pub fn ensure_registered() {
    let Some(exe) = exe() else { return };
    if is_dev(&exe) {
        return;
    }
    let exe_s = exe.to_string_lossy().to_string();
    let dir = exe.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    // Installed apps (Settings > Apps) entry
    if let Some(k) = open_key(UNINSTALL_KEY) {
        set_str(k, "DisplayName", APP);
        set_str(k, "DisplayIcon", &format!("{exe_s},0"));
        set_str(k, "DisplayVersion", env!("CARGO_PKG_VERSION"));
        set_str(k, "Publisher", "Baegovda");
        set_str(k, "InstallLocation", &dir.to_string_lossy());
        set_str(k, "UninstallString", &format!("\"{exe_s}\" --uninstall"));
        set_str(k, "URLInfoAbout", "https://github.com/Baegovda/BongChzzk");
        set_dword(k, "NoModify", 1);
        set_dword(k, "NoRepair", 1);
        set_dword(k, "EstimatedSize", dir_size_kb(&dir));
        unsafe {
            let _ = RegCloseKey(k);
        }
    }
    let first = get_str(OWN_KEY, "RegisteredExe").as_deref() != Some(exe_s.as_str());
    let paths = shortcut_paths();
    for (i, lnk) in paths.iter().enumerate() {
        // Start menu: always keep it. Desktop: only on first registration (the user may delete it).
        if first || (i == 0 && !lnk.exists()) {
            if let Err(e) = make_shortcut(lnk, &exe) {
                eprintln!("[install] shortcut {}: {e}", lnk.display());
            }
        }
    }
    if first {
        if let Some(k) = open_key(OWN_KEY) {
            set_str(k, "RegisteredExe", &exe_s);
            unsafe {
                let _ = RegCloseKey(k);
            }
        }
        // keep run-at-startup pointing at the current exe
        if autostart_enabled() {
            set_autostart(true);
        }
    }
}

pub fn autostart_enabled() -> bool {
    get_str(RUN_KEY, APP).is_some()
}

pub fn set_autostart(on: bool) {
    if on {
        let Some(exe) = exe() else { return };
        if let Some(k) = open_key(RUN_KEY) {
            set_str(k, APP, &format!("\"{}\" --autostart", exe.to_string_lossy()));
            unsafe {
                let _ = RegCloseKey(k);
            }
        }
    } else {
        delete_value(RUN_KEY, APP);
    }
}

fn msg(text: &str, flags: windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE) -> windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_RESULT {
    unsafe { MessageBoxW(Some(HWND::default()), &HSTRING::from(text), &HSTRING::from(APP), flags) }
}

/// `BongChzzk.exe --uninstall` (run from Settings > Apps): removes shortcuts, startup entry,
/// the Installed-apps entry and the exe itself. Settings and login files are kept.
pub fn uninstall() {
    if msg("BongChzzk를 지울까요?\n\n바로 가기, 자동 시작, 프로그램 목록 항목과 실행 파일이 지워져요.\n설정 파일은 남아요.", MB_YESNO | MB_ICONQUESTION) != IDYES {
        return;
    }
    // close a running copy so its exe can be deleted
    let me = std::process::id();
    let _ = std::process::Command::new("taskkill")
        .args(["/F", "/IM", "BongChzzk.exe", "/FI", &format!("PID ne {me}")])
        .creation_flags_hidden()
        .status();
    for lnk in shortcut_paths() {
        let _ = std::fs::remove_file(lnk);
    }
    set_autostart(false);
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(UNINSTALL_KEY));
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(OWN_KEY));
    }
    if let Some(exe) = exe() {
        if !is_dev(&exe) {
            // delete the exe after this process exits
            let cmd = format!("ping 127.0.0.1 -n 3 > nul & del /f /q \"{}\"", exe.to_string_lossy());
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new("cmd").raw_arg(format!("/c {cmd}")).creation_flags_hidden().spawn();
        }
    }
    msg("BongChzzk를 지웠어요.", MB_OK | MB_ICONINFORMATION);
}

trait Hidden {
    fn creation_flags_hidden(&mut self) -> &mut Self;
}
impl Hidden for std::process::Command {
    fn creation_flags_hidden(&mut self) -> &mut Self {
        use std::os::windows::process::CommandExt;
        self.creation_flags(0x0800_0000) // CREATE_NO_WINDOW
    }
}
