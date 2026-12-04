//! The Win32 calls the overlay needs: where the pointer is, where the foreground window is, what
//! displays there are, and the hand-offs to T3 Code and the shell.
//!
//! Every call here replaces a PowerShell round trip or an Electron helper the 0.6.x app used, so
//! the answers are the exact physical pixels and handles Windows has, with nothing to parse.

use std::os::windows::process::CommandExt;
use std::process::Command;
use std::ptr;

use t3pet_core::DisplayRect;
use windows_sys::Win32::Foundation::{ERROR_SUCCESS, GetLastError, HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, REG_VALUE_TYPE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
    RegGetValueW,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
};
use windows_sys::Win32::UI::Shell::{
    ASSOCF_IS_PROTOCOL, ASSOCSTR_EXECUTABLE, AssocQueryStringW, SEE_MASK_NOASYNC,
    SHELLEXECUTEINFOW, SetCurrentProcessExplicitAppUserModelID, ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, GetCursorPos, GetForegroundWindow, GetWindowRect, IsIconic,
    SW_SHOWNORMAL, SetForegroundWindow,
};

/// Where the pointer is, in desktop pixels. `None` when Windows will not say (a locked desktop).
pub fn cursor_pos() -> Option<(i32, i32)> {
    let mut point = POINT::default();
    // SAFETY: `GetCursorPos` writes one `POINT` through the pointer given; `point` is a live local
    // of that type. The return value says whether the desktop allowed the read.
    let ok = unsafe { GetCursorPos(&mut point) };
    (ok != 0).then_some((point.x, point.y))
}

/// The box of the window in front, in physical pixels, for "follow the active window".
pub fn foreground_rect() -> Option<DisplayRect> {
    // SAFETY: both calls take a handle Windows returned and write one `RECT` we own.
    unsafe {
        let hwnd = GetForegroundWindow();
        // A minimised window sits at -32000, which would pick no display at all.
        if hwnd.is_null() || IsIconic(hwnd) != 0 {
            return None;
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect) == 0 {
            return None;
        }
        rect_of(0, rect)
    }
}

/// One display, as Windows reports it: physical pixels and the scale the desktop is drawn at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonitorInfo {
    /// The `HMONITOR` Windows uses to name this display.
    pub id: isize,
    /// The whole display, including the taskbar.
    pub bounds: DisplayRect,
    /// The part the shell leaves to apps, which is where the pet walks.
    pub work_area: DisplayRect,
    /// 1.0 at 96 DPI, 1.5 at 150%, and so on.
    pub scale: f64,
}

/// Every connected display, in the order Windows enumerates them.
///
/// `DisplayRect::id` is the monitor's index in this list, which is what `t3pet_core::physics` uses
/// to name a display; `MonitorInfo::id` is the `HMONITOR` a window is placed against.
pub fn monitors() -> Vec<MonitorInfo> {
    let mut found: Vec<MonitorInfo> = Vec::new();
    // SAFETY: the callback only writes into `found`, whose pointer stays valid for the whole call,
    // and returns 1 so the enumeration keeps going.
    unsafe {
        EnumDisplayMonitors(
            ptr::null_mut(),
            ptr::null(),
            Some(collect_monitor),
            (&mut found as *mut Vec<MonitorInfo>) as isize,
        );
    }
    found
}

// SAFETY: `data` is the pointer to the living `Vec<MonitorInfo>` in `monitors`, and the callback
// runs on this thread during the call.
unsafe extern "system" fn collect_monitor(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _clip: *mut RECT,
    data: isize,
) -> i32 {
    // SAFETY: `data` is the `*mut Vec<MonitorInfo>` passed to `EnumDisplayMonitors`, still alive.
    let found = unsafe { &mut *(data as *mut Vec<MonitorInfo>) };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..MONITORINFO::default()
    };
    // SAFETY: `hmonitor` comes from the enumeration and `info` is a live `MONITORINFO` whose
    // `cbSize` says how large it is.
    if unsafe { GetMonitorInfoW(hmonitor, &mut info) } == 0 {
        return 1;
    }
    let id = found.len() as u32;
    let (Some(bounds), Some(work_area)) = (rect_of(id, info.rcMonitor), rect_of(id, info.rcWork))
    else {
        return 1;
    };
    found.push(MonitorInfo {
        id: hmonitor as isize,
        bounds,
        work_area,
        scale: dpi_scale(hmonitor),
    });
    1
}

fn rect_of(id: u32, rect: RECT) -> Option<DisplayRect> {
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    (width > 0 && height > 0).then(|| {
        DisplayRect::new(
            id,
            rect.left as f32,
            rect.top as f32,
            width as f32,
            height as f32,
        )
    })
}

fn dpi_scale(hmonitor: HMONITOR) -> f64 {
    let (mut x, mut y) = (0u32, 0u32);
    // SAFETY: two live `u32` out-parameters; the monitor handle stays valid for the call.
    let result = unsafe { GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) };
    if result >= 0 && x > 0 {
        f64::from(x) / 96.0
    } else {
        // A virtual desktop that will not report DPI is drawn at 100%.
        1.0
    }
}

/// Whether any mouse button is held right now. The overlay's own window only sees presses that
/// land on it, so this is how a click in another app (which should close the menu) is noticed.
pub fn mouse_buttons_down() -> bool {
    // SAFETY: `GetAsyncKeyState` takes one virtual-key code and only reads the shared key state.
    let down = |key: u16| unsafe { GetAsyncKeyState(i32::from(key)) } < 0;
    down(VK_LBUTTON) || down(VK_RBUTTON) || down(VK_MBUTTON)
}

/// Lets the next foreground request win, whichever process makes it.
///
/// The overlay never takes focus, so T3 Code opening a `t3code://` link would otherwise stay
/// behind other windows; this is what `lendForeground` in the Electron app did.
pub fn lend_foreground(hwnd: isize) {
    // SAFETY: both calls take handles and flags and write nothing we own.
    unsafe {
        if AllowSetForegroundWindow(ASFW_ANY) != 0 {
            return;
        }
        // Refused by the shell: fall back to the overlay itself, which is what Electron did.
        if hwnd != 0 {
            SetForegroundWindow(hwnd as HWND);
        }
    }
}

/// Holds a single-threaded COM apartment for its lifetime, the mode the shell's protocol hand-off
/// needs. Only an apartment this guard actually entered is left on drop: a thread already in
/// another mode must not be unbalanced by `CoUninitialize`.
struct ComStaGuard {
    initialised: bool,
}

impl ComStaGuard {
    fn enter() -> Self {
        // SAFETY: a null reserved pointer is allowed, and the flag pair is the documented STA
        // combination. The return value says whether this call entered the apartment.
        let hr = unsafe {
            CoInitializeEx(
                ptr::null(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            )
        };
        Self {
            initialised: hr >= 0,
        }
    }
}

impl Drop for ComStaGuard {
    fn drop(&mut self) {
        if self.initialised {
            // SAFETY: balances the successful `CoInitializeEx` in `enter` on this same thread.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

/// Opens a URL with whatever Windows has registered for it.
pub fn open_url(url: &str) -> Result<(), String> {
    // A blank target is not a link; the shell would open the working directory instead.
    if url.is_empty() {
        return Err("no URL to open".to_owned());
    }
    // The opener thread is short-lived: without an STA the shell cannot run its protocol
    // hand-off, and without `SEE_MASK_NOASYNC` it may post the activation back to a thread that
    // has already exited.
    let _com = ComStaGuard::enter();
    let url = crate::wide(url);
    let open = crate::wide("open");
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpVerb: open.as_ptr(),
        lpFile: url.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..SHELLEXECUTEINFOW::default()
    };
    // SAFETY: `info` is a live struct whose strings outlive the call; `ShellExecuteExW` fills it
    // and copies what it needs before returning.
    let ok = unsafe { ShellExecuteExW(&mut info) };
    if ok != 0 {
        return Ok(());
    }
    // SAFETY: `GetLastError` only reads the calling thread's last error.
    let error = unsafe { GetLastError() };
    Err(format!(
        "ShellExecuteExW failed ({error}, hInstApp {})",
        info.hInstApp as isize
    ))
}

/// Starts the app registered for `<scheme>://` with no arguments, so a running copy reveals itself
/// instead of navigating (the tray's "Open T3 Code", matching `openApp()`).
pub fn open_protocol_app(scheme: &str) -> Result<(), String> {
    let exe =
        protocol_exe(scheme).ok_or_else(|| format!("no program is registered for {scheme}://"))?;
    // DETACHED_PROCESS: the child gets no console of ours and outlives the pet.
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    Command::new(&exe)
        .creation_flags(DETACHED_PROCESS)
        .spawn()
        .map(drop)
        .map_err(|err| format!("could not start {exe}: {err}"))
}

fn protocol_exe(scheme: &str) -> Option<String> {
    if let Some(exe) = associated_exe(scheme) {
        return Some(exe);
    }
    // AssocQueryStringW is the same lookup Electron uses, but a hand-made registration can be
    // missing from the assoc cache, so the command line is the fallback.
    let subkey = format!(r"Software\Classes\{scheme}\shell\open\command");
    [HKEY_CURRENT_USER, HKEY_CLASSES_ROOT]
        .into_iter()
        .filter_map(|root| reg_string(root, &subkey, None))
        .find_map(|command| exe_from_command(&command))
}

fn associated_exe(scheme: &str) -> Option<String> {
    // The bare scheme: `t3code:`, with or without slashes, is rejected as unassociated.
    let protocol = crate::wide(scheme);
    let mut chars = 0u32;
    // SAFETY: a null output asks only for the length, which `chars` receives.
    let probe = unsafe {
        AssocQueryStringW(
            ASSOCF_IS_PROTOCOL,
            ASSOCSTR_EXECUTABLE,
            protocol.as_ptr(),
            ptr::null(),
            ptr::null_mut(),
            &mut chars,
        )
    };
    if probe < 0 || chars == 0 {
        return None;
    }
    let mut buffer = vec![0u16; chars as usize];
    // SAFETY: the buffer holds `chars` units, which is the size the probe asked for.
    let result = unsafe {
        AssocQueryStringW(
            ASSOCF_IS_PROTOCOL,
            ASSOCSTR_EXECUTABLE,
            protocol.as_ptr(),
            ptr::null(),
            buffer.as_mut_ptr(),
            &mut chars,
        )
    };
    if result < 0 {
        return None;
    }
    let end = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    let exe = String::from_utf16_lossy(&buffer[..end]);
    (!exe.is_empty()).then_some(exe)
}

/// The program a `shell\open\command` value runs: the quoted path up to its closing quote, or the
/// unquoted path up to its `.exe`.
fn exe_from_command(command: &str) -> Option<String> {
    let command = command.trim();
    let exe = match command.strip_prefix('"') {
        Some(rest) => rest.split_once('"')?.0,
        None => {
            let lower = command.to_ascii_lowercase();
            match lower.find(".exe") {
                Some(at) => &command[..at + 4],
                None => command.split_whitespace().next()?,
            }
        }
    }
    .trim();
    // An unexpanded argument is not a program, however plausible it looks.
    (!exe.is_empty() && !exe.starts_with('%')).then(|| exe.to_owned())
}

fn reg_string(root: HKEY, subkey: &str, value: Option<&str>) -> Option<String> {
    let subkey = crate::wide(subkey);
    let value = value.map(crate::wide);
    let value_ptr = value.as_ref().map_or(ptr::null(), |value| value.as_ptr());
    let mut bytes = 0u32;
    // SAFETY: a null data buffer asks only for the size, which `bytes` receives.
    let probe = unsafe {
        RegGetValueW(
            root,
            subkey.as_ptr(),
            value_ptr,
            RRF_RT_REG_SZ,
            ptr::null_mut::<REG_VALUE_TYPE>(),
            ptr::null_mut(),
            &mut bytes,
        )
    };
    if probe != ERROR_SUCCESS || bytes < 2 {
        return None;
    }
    let mut buffer = vec![0u16; bytes as usize / 2 + 1];
    // SAFETY: the buffer has room for `bytes` plus a terminator, and `bytes` stays the size.
    let result = unsafe {
        RegGetValueW(
            root,
            subkey.as_ptr(),
            value_ptr,
            RRF_RT_REG_SZ,
            ptr::null_mut::<REG_VALUE_TYPE>(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if result != ERROR_SUCCESS {
        return None;
    }
    let len = (bytes as usize / 2).min(buffer.len());
    let end = buffer[..len]
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(len);
    Some(String::from_utf16_lossy(&buffer[..end]))
}

fn reg_dword(root: HKEY, subkey: &str, value: &str) -> Option<u32> {
    let subkey = crate::wide(subkey);
    let value = crate::wide(value);
    let mut data = 0u32;
    let mut bytes = std::mem::size_of::<u32>() as u32;
    // SAFETY: `data` is a live `u32` and `bytes` says how much room it has.
    let result = unsafe {
        RegGetValueW(
            root,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            ptr::null_mut::<REG_VALUE_TYPE>(),
            (&mut data as *mut u32).cast(),
            &mut bytes,
        )
    };
    (result == ERROR_SUCCESS).then_some(data)
}

/// Whether the apps themselves are drawn dark, which is the theme the overlay follows when it is
/// set to auto. An unset value means light, as Windows shipped it.
pub fn system_uses_dark_theme() -> bool {
    reg_dword(
        HKEY_CURRENT_USER,
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "AppsUseLightTheme",
    ) == Some(0)
}

/// Names the process in the shell, so notifications and the taskbar group under t3-pet. Best
/// effort: a session that refuses the id simply keeps the executable's name.
pub fn set_app_user_model_id(id: &str) {
    let id = crate::wide(id);
    // SAFETY: a live NUL-terminated string; the call copies it and only reports success.
    unsafe {
        SetCurrentProcessExplicitAppUserModelID(id.as_ptr());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_lines_reduce_to_the_program_they_run() {
        assert_eq!(
            exe_from_command(r#""C:\Program Files\T3 Code\T3 Code.exe" "%1""#),
            Some(r"C:\Program Files\T3 Code\T3 Code.exe".to_owned())
        );
        assert_eq!(
            exe_from_command(r"  C:\Windows\notepad.exe %1  "),
            Some(r"C:\Windows\notepad.exe".to_owned())
        );
        assert_eq!(
            exe_from_command(r"C:\Program Files\T3\t3.exe --open %1"),
            Some(r"C:\Program Files\T3\t3.exe".to_owned())
        );
        assert_eq!(
            exe_from_command(r"C:\Tools\t3.EXE"),
            Some(r"C:\Tools\t3.EXE".to_owned())
        );
        assert_eq!(
            exe_from_command(r#""C:\Tools\t3 pet.exe""#),
            Some(r"C:\Tools\t3 pet.exe".to_owned())
        );
        assert_eq!(exe_from_command("t3code"), Some("t3code".to_owned()));
        assert_eq!(exe_from_command(""), None);
        assert_eq!(exe_from_command("   "), None);
        assert_eq!(exe_from_command(r#""C:\Tools\t3.exe"#), None);
        assert_eq!(exe_from_command(r#""""#), None);
        assert_eq!(exe_from_command(r#""%1""#), None);
    }

    #[test]
    fn the_cursor_is_somewhere_on_a_desktop() {
        if let Some((x, y)) = cursor_pos() {
            // A desktop can be any size, but not beyond what a 32-bit coordinate can hold.
            assert!(x.abs() < i32::MAX && y.abs() < i32::MAX);
        }
    }

    #[test]
    fn a_windows_desktop_has_at_least_one_display() {
        let displays = monitors();
        assert!(!displays.is_empty(), "EnumDisplayMonitors found nothing");
        for display in displays {
            assert!(display.bounds.width > 0.0 && display.bounds.height > 0.0);
            assert!(display.work_area.width > 0.0 && display.work_area.height > 0.0);
            assert!(display.scale >= 0.5 && display.scale <= 4.0);
            assert_eq!(display.bounds.id, display.work_area.id);
            assert!(display.id != 0);
        }
    }

    #[test]
    fn the_foreground_window_and_the_theme_are_read_without_panicking() {
        let _ = foreground_rect();
        let _ = system_uses_dark_theme();
    }

    #[test]
    fn a_protocol_handler_resolves_to_a_program_on_disk() {
        // T3 Code is not always installed; when it is, the lookup must find the real program.
        if let Some(exe) = protocol_exe("t3code") {
            assert!(std::path::Path::new(&exe).is_file(), "{exe} is not a file");
        }
    }

    #[test]
    fn a_fresh_thread_can_enter_and_leave_the_sta() {
        let joined = std::thread::spawn(|| {
            let guard = ComStaGuard::enter();
            assert!(
                guard.initialised,
                "COM refused a fresh thread its apartment"
            );
            drop(guard); // CoUninitialize must balance the successful enter.
            ComStaGuard::enter().initialised
        })
        .join();
        assert!(
            matches!(joined, Ok(true)),
            "a second enter on the same thread"
        );
    }

    #[test]
    fn an_empty_url_is_an_error() {
        assert!(open_url("").is_err());
    }
}
