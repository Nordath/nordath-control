// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! The few things that are the operating system's own: the notification-area icon with its menu, opening the interface in a browser window of its
//! own (without the administrator rights Nordath Control runs with), and keeping a second copy from starting. Windows-only; elsewhere these do nothing, so the rest builds and tests.

use std::sync::Arc;

/// What the tray icon asks of the tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayEvent {
    Open,
    CheckUpdates,
    UnblockAll,
    Exit,
}

/// Called on the tray's own thread.
pub type TrayHandler = Arc<dyn Fn(TrayEvent) + Send + Sync>;

/// Where the running copy writes the address of its interface (with the key in it), so that a second start can open the same window.
pub fn ui_file() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_STATE_HOME"))
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local").join("state")))?;
    Some(base.join("NordathControl").join("ui.url"))
}

/// A line in `NordathControl\nordath-control.log` next to the address file: for what goes wrong where nobody is looking (the program has no console).
pub fn log(line: &str) {
    if let Some(path) = ui_file().map(|p| p.with_file_name("nordath-control.log")) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // kept short: a log that grows for ever is a bug of its own
        if std::fs::metadata(&path).map(|m| m.len() > 64 * 1024).unwrap_or(false) {
            let _ = std::fs::remove_file(&path);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            use std::io::Write;
            let _ = writeln!(f, "{line}");
        }
    }
}

/// The key of the interface, the same from one run to the next: a window left open (or the browser's history) goes on working when Nordath Control is started
/// again. It is kept next to the address file, in the folder of the person who runs Nordath Control, and made once.
pub fn saved_key(make: impl FnOnce() -> String) -> String {
    saved_secret("ui.key", make)
}

/// A key kept in a file of Nordath Control's folder, made once.
pub fn saved_secret(file: &str, make: impl FnOnce() -> String) -> String {
    let path = ui_file().map(|p| p.with_file_name(file));
    if let Some(key) = path
        .as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|k| k.trim().to_string())
        .filter(|k| k.len() == 48 && k.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return key;
    }
    let key = make();
    if let Some(path) = path {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, &key);
    }
    key
}

/// Writes the address for [`open_running_ui`].
pub fn publish_ui(url: &str) {
    if let Some(path) = ui_file() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, url);
    }
}

/// A second copy was started: the running one's interface is opened instead.
pub fn open_running_ui() {
    if let Some(url) = ui_file().and_then(|p| std::fs::read_to_string(p).ok()) {
        let url = url.trim();
        if url.starts_with("http://nordath-control.localhost:") {
            open_window(url);
        }
    }
}

/// The address of this PC on the local network, as a phone would reach it (nothing is sent: the system only says which address it would use).
pub fn local_addresses() -> Vec<String> {
    std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| s.connect("192.0.2.1:9").and_then(|_| s.local_addr()))
        .ok()
        .map(|a| a.ip())
        .filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
        .map(|ip| vec![ip.to_string()])
        .unwrap_or_default()
}

/// `n` bytes from the system's random source (the key of the interface is made of them).
pub fn random_bytes(n: usize) -> Vec<u8> {
    let mut buf = vec![0u8; n];
    #[cfg(windows)]
    unsafe {
        // BCRYPT_USE_SYSTEM_PREFERRED_RNG
        let status = windows_sys::Win32::Security::Cryptography::BCryptGenRandom(std::ptr::null_mut(), buf.as_mut_ptr(), n as u32, 2);
        assert!(status >= 0, "the system has no random numbers");
    }
    #[cfg(not(windows))]
    {
        use std::io::Read;
        std::fs::File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(&mut buf))
            .expect("the system has no random numbers");
    }
    buf
}

/// Windows' own folder of programs (`System32`), asked of Windows and not of the environment, which whoever started the program can change.
#[cfg(windows)]
pub fn system_folder() -> std::path::PathBuf {
    use std::os::windows::ffi::OsStringExt;
    let mut buf = [0u16; 260];
    let n = unsafe { windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    assert!(n > 0 && n < buf.len(), "Windows has no system folder");
    std::ffi::OsString::from_wide(&buf[..n]).into()
}

/// Runs a script in Windows' own PowerShell, without a window, and gives what it prints. The script is fixed text: what varies goes in `values`, which it
/// reads as `$env:NAME`. An error carries what the script threw.
#[cfg(windows)]
pub fn powershell(script: &str, values: &[(&str, &std::ffi::OsStr)]) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    let home = system_folder().join("WindowsPowerShell").join("v1.0");
    let script = format!(
        "[Console]::OutputEncoding=New-Object Text.UTF8Encoding($false);$ProgressPreference='SilentlyContinue';try{{{script}\n}}catch{{$_.Exception.Message;exit 1}}"
    );
    let out = std::process::Command::new(home.join("powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &script])
        // only Windows' own modules: one in the player's folder would run with these rights
        .env("PSModulePath", home.join("Modules"))
        .envs(values.iter().copied())
        .creation_flags(0x0800_0000)
        .output()
        .map_err(|e| format!("Windows PowerShell could not be started ({e})"))?;
    let said = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if out.status.success() {
        return Ok(said);
    }
    let why = said.lines().last().unwrap_or("").trim_end_matches('.').to_string();
    Err(if why.is_empty() { "Windows gave no reason".into() } else { why })
}

/// The scheduled task that starts Nordath Control when the player logs in: with the highest rights (Nordath Control needs them), on battery too, never stopped for running long.
pub fn autostart_xml(exe: &str, user: &str) -> String {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Starts Nordath Control in the tray when you log in.</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Enabled>true</Enabled>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>--background</Arguments></Exec></Actions>
</Task>
"#,
        user = esc(user),
        exe = esc(&format!("\"{exe}\""))
    )
}

#[cfg(test)]
mod tests {
    use super::autostart_xml;

    #[test]
    fn the_startup_task_runs_the_program_in_the_tray_with_full_rights_and_escapes_what_it_is_given() {
        let xml = autostart_xml(r"C:\Program Files\Nordath Control & Co\Nordath Control.exe", r"PC\me");
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(xml.contains("<Arguments>--background</Arguments>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains("&quot;") || xml.contains("\"C:\\Program Files\\Nordath Control &amp; Co\\Nordath Control.exe\""));
        assert!(xml.contains("Nordath Control &amp; Co"));
        assert!(xml.contains(r"<UserId>PC\me</UserId>"));
    }
}

/// Starts a new copy of the program, which waits for this one to end (`--relaunch`) and opens no window (`--background`): the page that is open loads
/// itself again. The caller then ends this process. Started from here, the copy has the same rights, so there is no prompt.
pub fn spawn_restart() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    std::process::Command::new(exe)
        .args(["--relaunch", "--background"])
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(windows)]
pub use imp::*;
#[cfg(not(windows))]
pub use other::*;

#[cfg(not(windows))]
mod other {
    use super::TrayHandler;

    pub struct Tray;
    impl Tray {
        pub fn start(_handler: TrayHandler) -> Option<Self> {
            None
        }
    }
    pub fn already_running(_wait: bool) -> bool {
        false
    }
    pub fn quit() -> ! {
        std::process::exit(0)
    }
    /// Opens the page in a browser window of its own (not on other systems: the address is printed instead).
    pub fn open_window(_url: &str) -> bool {
        false
    }
    /// The small window with the address (Windows only).
    pub fn show_launcher(_url: &str) {}
    pub fn init_dpi() {}
    pub fn is_elevated() -> bool {
        true
    }
    pub fn set_tooltip(_text: &str) {}
    pub fn notify(_title: &str, _text: &str) {}
    pub fn autostart_enabled() -> bool {
        false
    }
    pub fn set_autostart(_on: bool) -> Result<(), String> {
        Err("Starting with the system is only done on Windows.".into())
    }
}

#[cfg(windows)]
mod imp {
    use super::{TrayEvent, TrayHandler};
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        BeginPaint, CreateFontW, CreateRoundRectRgn, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint, FillRect, GetDC, GetDeviceCaps,
        GetStockObject, InvalidateRect, ReleaseDC, RoundRect, SelectObject, SetBkMode, SetMapMode, SetTextColor, SetViewportExtEx,
        SetWindowExtEx, SetWindowRgn, DT_LEFT, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, LOGPIXELSY, MM_ISOTROPIC, NULL_PEN, PAINTSTRUCT,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentThreadId};
    use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
    use windows_sys::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT};
    use windows_sys::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn copy_into(dst: &mut [u16], s: &str) {
        let n = dst.len().saturating_sub(1);
        for (i, c) in s.encode_utf16().take(n).enumerate() {
            dst[i] = c;
        }
    }

    /// Makes the process draw at the screen's real resolution (else Windows stretches its windows and they are blurry). Before any window.
    pub fn init_dpi() {
        unsafe {
            windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
                windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            );
        }
    }

    /// Ends the program at once, without the unloading of the libraries that `exit` does: ASUS's lighting SDK does not come out of that.
    pub fn quit() -> ! {
        unsafe {
            windows_sys::Win32::System::Threading::TerminateProcess(windows_sys::Win32::System::Threading::GetCurrentProcess(), 0);
        }
        std::process::exit(0)
    }

    /// The browsers that can show the interface as a window of its own (no tabs, no address bar), best first.
    fn browsers() -> Vec<std::path::PathBuf> {
        let mut found = Vec::new();
        let roots = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"];
        let parts = [r"Google\Chrome\Application\chrome.exe", r"Microsoft\Edge\Application\msedge.exe"];
        for part in parts {
            for root in roots {
                if let Some(base) = std::env::var_os(root) {
                    let path = std::path::PathBuf::from(base).join(part);
                    if path.is_file() {
                        found.push(path);
                    }
                }
            }
        }
        found
    }

    /// Starts `command_line` with the rights of the person at the desktop: the token of the shell (Explorer), which is not the administrator's. A
    /// browser started with Nordath Control's own rights would run as administrator too, without its sandbox.
    fn start_as_user(command_line: &str) -> bool {
        use windows_sys::Win32::Security::{DuplicateTokenEx, SecurityImpersonation, TokenPrimary, TOKEN_DUPLICATE, TOKEN_QUERY};
        use windows_sys::Win32::System::Threading::{
            CreateProcessWithTokenW, OpenProcess, OpenProcessToken, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, STARTUPINFOW,
        };
        unsafe {
            let shell = GetShellWindow();
            if shell.is_null() {
                super::log("no shell window");
                return false;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(shell, &mut pid);
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                super::log(&format!("OpenProcess failed: {}", GetLastError()));
                return false;
            }
            let mut token = null_mut();
            let opened = OpenProcessToken(process, TOKEN_DUPLICATE | TOKEN_QUERY, &mut token) != 0;
            CloseHandle(process);
            if !opened {
                super::log(&format!("OpenProcessToken failed: {}", GetLastError()));
                return false;
            }
            let mut primary = null_mut();
            // MAXIMUM_ALLOWED
            let duplicated = DuplicateTokenEx(token, 0x0200_0000, null(), SecurityImpersonation, TokenPrimary, &mut primary) != 0;
            CloseHandle(token);
            if !duplicated {
                super::log(&format!("DuplicateTokenEx failed: {}", GetLastError()));
                return false;
            }
            let mut si: STARTUPINFOW = std::mem::zeroed();
            si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
            let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
            let mut line = wide(command_line);
            let ok = CreateProcessWithTokenW(primary, 0, null(), line.as_mut_ptr(), 0, null(), null(), &si, &mut pi) != 0;
            if !ok {
                super::log(&format!("CreateProcessWithTokenW failed: {} ({command_line})", GetLastError()));
            }
            CloseHandle(primary);
            if ok {
                CloseHandle(pi.hProcess);
                CloseHandle(pi.hThread);
            }
            ok
        }
    }

    /// Opens `url` as a tab of Chrome or Edge, started without administrator rights. When that cannot be done the address is handed
    /// to Explorer, which opens it in the default browser as a tab. False when nothing could be started.
    pub fn open_window(url: &str) -> bool {
        for exe in browsers() {
            if start_as_user(&format!("\"{}\" \"{url}\"", exe.display())) {
                return true;
            }
        }
        std::process::Command::new("explorer.exe").arg(url).spawn().is_ok()
    }

    /// True when another copy is running: it is brought to the front and this one should end. `wait` is for a copy started by an update: the one that
    /// started it is still ending, so it is given a few seconds to let go before the other is taken for a second copy.
    pub fn already_running(wait: bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            unsafe {
                let handle = CreateMutexW(null(), 0, wide("Local\\NordathControl-single-instance").as_ptr());
                if GetLastError() != ERROR_ALREADY_EXISTS {
                    // the handle stays open until the process ends, which is what makes the name taken
                    return false;
                }
                CloseHandle(handle);
                if !wait || Instant::now() >= deadline {
                    super::open_running_ui();
                    return true;
                }
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    // ---- the small window: what Nordath Control shows when it is opened. It holds the address and nothing else.
    static LAUNCHER: AtomicIsize = AtomicIsize::new(0);
    static LAUNCHER_URL: Mutex<String> = Mutex::new(String::new());
    static LAUNCHER_HOT: AtomicU32 = AtomicU32::new(0);
    const WIN_W: i32 = 440;
    // the address on top, then the notice of use (always shown: it is the same text as the one asked on the first start)
    const WIN_H: i32 = 430;
    // the palette of web/app.css (the website's: near-black, near-white text, one blue), for what is drawn here and not by the page
    const BACK: u32 = rgb(0x0B, 0x0B, 0x0E);
    const SIDE: u32 = rgb(0x1C, 0x1D, 0x23);
    const LINE: u32 = rgb(0x2A, 0x2B, 0x32);
    const ACCENT: u32 = rgb(0x5B, 0x7C, 0xFF);
    const SOFT: u32 = rgb(0xA1, 0xA7, 0xB3);
    const WHITE: u32 = rgb(0xF5, 0xF6, 0xF8);

    /// Where the address is drawn, and so where a click opens it.
    fn link_rect() -> RECT {
        RECT {
            left: 24,
            top: 74,
            right: WIN_W - 24,
            bottom: 100,
        }
    }

    fn shown_address() -> String {
        let url = LAUNCHER_URL.lock().map(|u| u.clone()).unwrap_or_default();
        url.split('?').next().unwrap_or("").trim_end_matches('/').to_string()
    }

    unsafe fn text(dc: windows_sys::Win32::Graphics::Gdi::HDC, s: &str, size: i32, weight: i32, underline: bool, colour: u32, r: RECT) {
        draw(dc, s, (size, weight, underline, colour), r, DT_SINGLELINE | DT_VCENTER | DT_LEFT);
    }

    /// Text that wraps inside `r`; a blank line separates paragraphs.
    unsafe fn paragraphs(dc: windows_sys::Win32::Graphics::Gdi::HDC, s: &str, size: i32, colour: u32, r: RECT) {
        draw(dc, s, (size, 400, false, colour), r, DT_WORDBREAK | DT_LEFT);
    }

    /// `face` is the size (in the window's own grid), the weight, whether it is underlined and the colour.
    unsafe fn draw(dc: windows_sys::Win32::Graphics::Gdi::HDC, s: &str, face: (i32, i32, bool, u32), mut r: RECT, flags: u32) {
        let (size, weight, underline, colour) = face;
        let font = CreateFontW(
            -size,
            0,
            0,
            0,
            weight,
            0,
            underline as u32,
            0,
            1,
            0,
            0,
            5,
            0,
            wide("Segoe UI").as_ptr(),
        );
        let old = SelectObject(dc, font);
        SetBkMode(dc, 1);
        SetTextColor(dc, colour);
        DrawTextW(dc, wide(s).as_ptr(), -1, &mut r, flags);
        SelectObject(dc, old);
        DeleteObject(font);
    }

    unsafe fn inside(r: &RECT, lparam: LPARAM) -> bool {
        let k = dpi_scale();
        let (x, y) = (
            ((lparam & 0xFFFF) as i16 as f32 / k) as i32,
            (((lparam >> 16) & 0xFFFF) as i16 as f32 / k) as i32,
        );
        x >= r.left && x < r.right && y >= r.top && y < r.bottom
    }

    unsafe extern "system" fn launcher_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(hwnd, &mut ps);
                // drawn in a 400 x 150 grid that is stretched to the real pixels, so the window is sharp at any scale
                let k = dpi_scale();
                SetMapMode(dc, MM_ISOTROPIC);
                SetWindowExtEx(dc, WIN_W, WIN_H, null_mut());
                SetViewportExtEx(dc, (WIN_W as f32 * k).round() as i32, (WIN_H as f32 * k).round() as i32, null_mut());
                let back = CreateSolidBrush(BACK);
                let all = RECT {
                    left: 0,
                    top: 0,
                    right: WIN_W,
                    bottom: WIN_H,
                };
                FillRect(dc, &all, back);
                DeleteObject(back);
                text(
                    dc,
                    "Nordath Control is running",
                    20,
                    600,
                    false,
                    WHITE,
                    RECT {
                        left: 24,
                        top: 18,
                        right: WIN_W - 24,
                        bottom: 50,
                    },
                );
                text(
                    dc,
                    "Open the interface in Chrome:",
                    13,
                    400,
                    false,
                    SOFT,
                    RECT {
                        left: 24,
                        top: 50,
                        right: WIN_W - 24,
                        bottom: 74,
                    },
                );
                let hot = LAUNCHER_HOT.load(Ordering::Relaxed) != 0;
                text(dc, &shown_address(), 16, 400, true, if hot { WHITE } else { ACCENT }, link_rect());
                text(
                    dc,
                    "Closing this window leaves Nordath Control in the tray.",
                    12,
                    400,
                    false,
                    SOFT,
                    RECT {
                        left: 24,
                        top: 108,
                        right: WIN_W - 24,
                        bottom: 134,
                    },
                );
                // the notice of use, always there
                let line = CreateSolidBrush(LINE);
                FillRect(
                    dc,
                    &RECT {
                        left: 24,
                        top: 140,
                        right: WIN_W - 24,
                        bottom: 141,
                    },
                    line,
                );
                DeleteObject(line);
                text(
                    dc,
                    "Notice of use",
                    13,
                    600,
                    false,
                    WHITE,
                    RECT {
                        left: 24,
                        top: 150,
                        right: WIN_W - 24,
                        bottom: 172,
                    },
                );
                paragraphs(
                    dc,
                    &crate::hub::NOTICE.join("\n\n"),
                    11,
                    SOFT,
                    RECT {
                        left: 24,
                        top: 176,
                        right: WIN_W - 24,
                        bottom: WIN_H - 10,
                    },
                );
                EndPaint(hwnd, &ps);
                0
            }
            WM_MOUSEMOVE => {
                let hot = inside(&link_rect(), lparam) as u32;
                if LAUNCHER_HOT.swap(hot, Ordering::Relaxed) != hot {
                    InvalidateRect(hwnd, null(), 0);
                }
                0
            }
            WM_SETCURSOR => {
                if LAUNCHER_HOT.load(Ordering::Relaxed) != 0 && (lparam & 0xFFFF) as u32 == HTCLIENT {
                    SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                } else {
                    SetCursor(LoadCursorW(null_mut(), IDC_ARROW));
                }
                1
            }
            WM_LBUTTONUP => {
                if inside(&link_rect(), lparam) {
                    let url = LAUNCHER_URL.lock().map(|u| u.clone()).unwrap_or_default();
                    std::thread::spawn(move || {
                        super::open_window(&url);
                    });
                }
                0
            }
            WM_DESTROY => {
                LAUNCHER.store(0, Ordering::SeqCst);
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    /// Shows the small window with the address, or brings it forward when it is already there. Closing it only closes it.
    pub fn show_launcher(url: &str) {
        if let Ok(mut u) = LAUNCHER_URL.lock() {
            *u = url.to_string();
        }
        let open = LAUNCHER.load(Ordering::SeqCst);
        if open != 0 {
            unsafe {
                let hwnd = open as HWND;
                ShowWindow(hwnd, SW_RESTORE);
                SetForegroundWindow(hwnd);
            }
            return;
        }
        std::thread::spawn(|| unsafe {
            let hinst = GetModuleHandleW(null());
            let class = wide("NordathControlLauncherWindow");
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(launcher_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: LoadIconW(hinst, std::ptr::without_provenance::<u16>(1)),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: class.as_ptr(),
            };
            RegisterClassW(&wc);
            let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
            let k = dpi_scale();
            let mut frame = RECT {
                left: 0,
                top: 0,
                right: (WIN_W as f32 * k).round() as i32,
                bottom: (WIN_H as f32 * k).round() as i32,
            };
            AdjustWindowRect(&mut frame, style, 0);
            let (w, h) = (frame.right - frame.left, frame.bottom - frame.top);
            let x = (GetSystemMetrics(SM_CXSCREEN) - w) / 2;
            let y = (GetSystemMetrics(SM_CYSCREEN) - h) / 3;
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                wide("Nordath Control").as_ptr(),
                style,
                x,
                y,
                w,
                h,
                null_mut(),
                null_mut(),
                hinst,
                null(),
            );
            if hwnd.is_null() {
                return;
            }
            LAUNCHER.store(hwnd as isize, Ordering::SeqCst);
            // a dark title bar in the palette (Windows 10 and 11 know the dark flag, 11 the colours; older ones ignore them)
            let dark: u32 = 1;
            DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, &dark as *const _ as *const _, 4);
            for (attr, colour) in [(DWMWA_CAPTION_COLOR, SIDE), (DWMWA_TEXT_COLOR, SOFT), (DWMWA_BORDER_COLOR, LINE)] {
                DwmSetWindowAttribute(hwnd, attr as u32, &colour as *const _ as *const _, 4);
            }
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        });
    }

    const CALLBACK: u32 = WM_APP + 1;
    const CMD_OPEN: usize = 1;
    const CMD_UNBLOCK: usize = 2;
    const CMD_UPDATES: usize = 3;
    const CMD_EXIT: usize = 4;

    /// How a menu row is drawn: the menu is owner-drawn so it wears the launcher's colours, not the system's.
    #[derive(Clone, Copy, PartialEq)]
    enum Row {
        Item,
        Danger,
        Line,
    }

    /// The tray menu, top to bottom: (command, text, how it is drawn).
    const MENU: [(usize, &str, Row); 5] = [
        (CMD_OPEN, "Open Nordath Control", Row::Item),
        (CMD_UNBLOCK, "Unblock all", Row::Item),
        (CMD_UPDATES, "Check for updates", Row::Item),
        (0, "", Row::Line),
        (CMD_EXIT, "Exit", Row::Danger),
    ];

    const ODS_SELECTED: u32 = 1;
    const MENU_WIDTH: i32 = 184;

    /// A colour as the GDI wants it (blue, green, red).
    const fn rgb(r: u8, g: u8, b: u8) -> u32 {
        (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
    }
    const MENU_BG: u32 = rgb(0x16, 0x17, 0x1C);
    const MENU_HOVER: u32 = rgb(0x1F, 0x20, 0x27);
    const MENU_TEXT: u32 = rgb(0xF5, 0xF6, 0xF8);
    const MENU_DANGER: u32 = rgb(0xFF, 0x9D, 0x8F);
    const MENU_LINE: u32 = rgb(0x2A, 0x2B, 0x32);

    unsafe fn dpi_scale() -> f32 {
        let dc = GetDC(null_mut());
        let dpi = GetDeviceCaps(dc, LOGPIXELSY as i32);
        ReleaseDC(null_mut(), dc);
        if dpi > 0 {
            dpi as f32 / 96.0
        } else {
            1.0
        }
    }

    unsafe fn measure_row(m: &mut MEASUREITEMSTRUCT) {
        let scale = dpi_scale();
        let height = match MENU.get(m.itemData).map(|r| r.2) {
            Some(Row::Line) => 9,
            _ => 30,
        };
        m.itemWidth = (MENU_WIDTH as f32 * scale) as u32;
        m.itemHeight = (height as f32 * scale) as u32;
    }

    unsafe fn draw_row(d: &DRAWITEMSTRUCT) {
        let Some(&(_, text, row)) = MENU.get(d.itemData) else { return };
        let scale = dpi_scale();
        let px = |v: f32| (v * scale).round() as i32;
        let hot = d.itemState & ODS_SELECTED != 0 && matches!(row, Row::Item | Row::Danger);
        let back = CreateSolidBrush(MENU_BG);
        FillRect(d.hDC, &d.rcItem, back);
        DeleteObject(back);
        if row == Row::Line {
            let line = CreateSolidBrush(MENU_LINE);
            let y = (d.rcItem.top + d.rcItem.bottom) / 2;
            let r = RECT {
                left: d.rcItem.left + px(10.0),
                top: y,
                right: d.rcItem.right - px(10.0),
                bottom: y + 1.max(px(1.0)),
            };
            FillRect(d.hDC, &r, line);
            DeleteObject(line);
            return;
        }
        if hot {
            // a soft rounded highlight, inset from the edges
            let hover = CreateSolidBrush(MENU_HOVER);
            let old_brush = SelectObject(d.hDC, hover);
            let old_pen = SelectObject(d.hDC, GetStockObject(NULL_PEN));
            RoundRect(
                d.hDC,
                d.rcItem.left + px(4.0),
                d.rcItem.top + px(1.0),
                d.rcItem.right - px(4.0),
                d.rcItem.bottom - px(1.0),
                px(8.0),
                px(8.0),
            );
            SelectObject(d.hDC, old_pen);
            SelectObject(d.hDC, old_brush);
            DeleteObject(hover);
        }
        let font = CreateFontW(-px(14.0), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
        let old = SelectObject(d.hDC, font);
        SetBkMode(d.hDC, 1);
        SetTextColor(
            d.hDC,
            match row {
                Row::Danger => MENU_DANGER,
                _ => MENU_TEXT,
            },
        );
        let mut r = RECT {
            left: d.rcItem.left + px(16.0),
            ..d.rcItem
        };
        let w = wide(text);
        DrawTextW(d.hDC, w.as_ptr(), -1, &mut r, DT_SINGLELINE | DT_VCENTER | DT_LEFT);
        SelectObject(d.hDC, old);
        DeleteObject(font);
    }

    /// Rounds the corners of the window Windows made for the menu: the corner preference of Windows 11, or, where that is not known (Windows 10), a
    /// window region with rounded corners.
    unsafe fn round_menu_window(hwnd: HWND) {
        let mut name = [0u16; 16];
        let n = GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32);
        if String::from_utf16_lossy(&name[..n.max(0) as usize]) != "#32768" {
            return;
        }
        let preference = DWMWCP_ROUND;
        let hr = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE as u32, &preference as *const _ as *const _, 4);
        if hr != 0 {
            let mut r: RECT = std::mem::zeroed();
            GetWindowRect(hwnd, &mut r);
            let radius = (12.0 * dpi_scale()).round() as i32;
            let region = CreateRoundRectRgn(0, 0, r.right - r.left + 1, r.bottom - r.top + 1, radius, radius);
            SetWindowRgn(hwnd, region, 1);
        }
    }

    unsafe extern "system" fn menu_shown(
        _hook: HWINEVENTHOOK,
        _event: u32,
        hwnd: HWND,
        _object: i32,
        _child: i32,
        _thread: u32,
        _time: u32,
    ) {
        if !hwnd.is_null() {
            round_menu_window(hwnd);
        }
    }

    unsafe fn tray_menu() -> HMENU {
        let menu = CreatePopupMenu();
        for (i, (cmd, _, _)) in MENU.iter().enumerate() {
            let flags = MF_OWNERDRAW | if *cmd == 0 { MF_GRAYED } else { 0 };
            AppendMenuW(menu, flags, *cmd, i as *const u16);
        }
        let back = CreateSolidBrush(MENU_BG);
        let info = MENUINFO {
            cbSize: std::mem::size_of::<MENUINFO>() as u32,
            fMask: MIM_BACKGROUND,
            dwStyle: 0,
            cyMax: 0,
            hbrBack: back,
            dwContextHelpID: 0,
            dwMenuData: 0,
        };
        SetMenuInfo(menu, &info);
        menu
    }

    static HANDLER: Mutex<Option<TrayHandler>> = Mutex::new(None);
    static TRAY_THREAD: AtomicU32 = AtomicU32::new(0);
    static TRAY_WINDOW: AtomicIsize = AtomicIsize::new(0);

    /// Changes the text that shows when the pointer rests on the tray icon.
    pub fn set_tooltip(text: &str) {
        let hwnd = TRAY_WINDOW.load(Ordering::SeqCst);
        if hwnd == 0 {
            return;
        }
        let mut d = data(hwnd as HWND);
        d.uFlags = NIF_TIP;
        copy_into(&mut d.szTip, text);
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &d);
        }
    }

    /// A Windows notification from the tray icon.
    pub fn notify(title: &str, text: &str) {
        let hwnd = TRAY_WINDOW.load(Ordering::SeqCst);
        if hwnd == 0 {
            return;
        }
        let mut d = data(hwnd as HWND);
        d.uFlags = NIF_INFO;
        d.dwInfoFlags = NIIF_WARNING;
        copy_into(&mut d.szInfoTitle, title);
        copy_into(&mut d.szInfo, text);
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &d);
        }
    }

    const TASK: &str = "NordathControl";
    /// The name of the task while the program was called Helm: taken out when the new one is written.
    const LEGACY_TASK: &str = "Helm";

    fn schtasks(args: &[&str]) -> Option<std::process::Output> {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("schtasks")
            .args(args)
            .creation_flags(0x0800_0000)
            .output()
            .ok()
    }

    /// Takes out the task of the days when the program was called Helm, so that the old program does not start next to the new one.
    fn remove_legacy_task() {
        if schtasks(&["/Query", "/TN", LEGACY_TASK]).is_some_and(|o| o.status.success()) {
            let _ = schtasks(&["/Delete", "/TN", LEGACY_TASK, "/F"]);
        }
    }

    /// Whether Nordath Control runs with administrator rights (the manifest asks for them; the player may have said no).
    pub fn is_elevated() -> bool {
        use windows_sys::Win32::UI::Shell::IsUserAnAdmin;
        unsafe { IsUserAnAdmin() != 0 }
    }

    pub fn autostart_enabled() -> bool {
        schtasks(&["/Query", "/TN", TASK]).is_some_and(|o| o.status.success())
    }

    /// Puts Nordath Control's task in the scheduler (or takes it out). The task is rewritten every time, so that it follows the program when it is moved or updated.
    pub fn set_autostart(on: bool) -> Result<(), String> {
        if !on {
            remove_legacy_task();
            if !autostart_enabled() {
                return Ok(());
            }
            return match schtasks(&["/Delete", "/TN", TASK, "/F"]) {
                Some(o) if o.status.success() => Ok(()),
                _ => Err("Windows would not remove the startup task.".into()),
            };
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let user = format!(
            "{}\\{}",
            std::env::var("USERDOMAIN").unwrap_or_default(),
            std::env::var("USERNAME").unwrap_or_default()
        );
        let xml = super::autostart_xml(&exe.to_string_lossy(), &user);
        // the scheduler wants UTF-16 with a byte order mark
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend(xml.encode_utf16().flat_map(|u| u.to_le_bytes()));
        let file = std::env::temp_dir().join("nordath-task.xml");
        std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
        let done = schtasks(&["/Create", "/TN", TASK, "/XML", &file.to_string_lossy(), "/F"]);
        let _ = std::fs::remove_file(&file);
        match done {
            Some(o) if o.status.success() => {
                remove_legacy_task();
                Ok(())
            }
            Some(o) => Err(format!(
                "Windows would not create the startup task: {}",
                String::from_utf8_lossy(&o.stderr).trim()
            )),
            None => Err("The task scheduler could not be started.".into()),
        }
    }

    fn send(e: TrayEvent) {
        let handler = HANDLER.lock().ok().and_then(|g| g.clone());
        if let Some(h) = handler {
            h(e);
        }
    }

    fn data(hwnd: HWND) -> NOTIFYICONDATAW {
        let mut d: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        d.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        d.hWnd = hwnd;
        d.uID = 1;
        d
    }

    unsafe extern "system" fn tray_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if msg == CALLBACK {
            match (lparam & 0xFFFF) as u32 {
                WM_LBUTTONUP => send(TrayEvent::Open),
                WM_RBUTTONUP => {
                    let menu = tray_menu();
                    let mut at = POINT { x: 0, y: 0 };
                    GetCursorPos(&mut at);
                    SetForegroundWindow(hwnd);
                    // told when Windows has made the menu's window, to round its corners (the menu loop below runs until it closes)
                    let hook = SetWinEventHook(
                        EVENT_SYSTEM_MENUPOPUPSTART,
                        EVENT_SYSTEM_MENUPOPUPSTART,
                        null_mut(),
                        Some(menu_shown),
                        0,
                        GetCurrentThreadId(),
                        WINEVENT_OUTOFCONTEXT,
                    );
                    let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, at.x, at.y, 0, hwnd, null());
                    if !hook.is_null() {
                        UnhookWinEvent(hook);
                    }
                    DestroyMenu(menu);
                    match cmd as usize {
                        CMD_OPEN => send(TrayEvent::Open),
                        CMD_UNBLOCK => send(TrayEvent::UnblockAll),
                        CMD_UPDATES => send(TrayEvent::CheckUpdates),
                        CMD_EXIT => {
                            // the icon goes first, or it stays in the tray until the mouse passes over it
                            Shell_NotifyIconW(NIM_DELETE, &data(hwnd));
                            send(TrayEvent::Exit);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
            return 0;
        }
        match msg {
            WM_MEASUREITEM => {
                measure_row(&mut *(lparam as *mut MEASUREITEMSTRUCT));
                return 1;
            }
            WM_DRAWITEM => {
                draw_row(&*(lparam as *const DRAWITEMSTRUCT));
                return 1;
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    pub struct Tray;

    impl Tray {
        /// Adds the icon from a thread of its own; `None` when there is no tray (a restricted shell): the tool works without it.
        pub fn start(handler: TrayHandler) -> Option<Self> {
            *HANDLER.lock().ok()? = Some(handler);
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || unsafe {
                let hinst = GetModuleHandleW(null());
                let class = wide("NordathControlTrayWindow");
                let wc = WNDCLASSW {
                    style: 0,
                    lpfnWndProc: Some(tray_proc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: hinst,
                    hIcon: null_mut(),
                    hCursor: null_mut(),
                    hbrBackground: null_mut(),
                    lpszMenuName: null(),
                    lpszClassName: class.as_ptr(),
                };
                RegisterClassW(&wc);
                let hwnd = CreateWindowExW(
                    0,
                    class.as_ptr(),
                    wide("Nordath Control tray").as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    null_mut(),
                    hinst,
                    null(),
                );
                if hwnd.is_null() {
                    let _ = tx.send(false);
                    return;
                }
                // the executable's own icon (resource 1) when it has one, else the system's
                let mut icon = LoadIconW(hinst, std::ptr::without_provenance::<u16>(1));
                if icon.is_null() {
                    icon = LoadIconW(null_mut(), IDI_APPLICATION);
                }
                let mut d = data(hwnd);
                d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
                d.uCallbackMessage = CALLBACK;
                d.hIcon = icon;
                copy_into(&mut d.szTip, "Nordath Control");
                let ok = Shell_NotifyIconW(NIM_ADD, &d) != 0;
                TRAY_WINDOW.store(hwnd as isize, Ordering::SeqCst);
                TRAY_THREAD.store(GetCurrentThreadId(), Ordering::SeqCst);
                let _ = tx.send(ok);
                if !ok {
                    return;
                }
                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                Shell_NotifyIconW(NIM_DELETE, &d);
                DestroyWindow(hwnd);
            });
            rx.recv().ok().filter(|ok| *ok).map(|_| Self)
        }
    }

    impl Drop for Tray {
        fn drop(&mut self) {
            let t = TRAY_THREAD.load(Ordering::SeqCst);
            if t != 0 {
                unsafe {
                    PostThreadMessageW(t, WM_QUIT, 0, 0);
                }
            }
        }
    }
}
