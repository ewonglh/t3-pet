//! The Win32 calls the overlay needs: where the pointer is, where the foreground window is, what
//! displays there are, and the hand-offs to T3 Code and the shell.
//!
//! Every call here replaces a PowerShell round trip or an Electron helper the 0.6.x app used, so
//! the answers are the exact physical pixels and handles Windows has, with nothing to parse.

use std::os::windows::process::CommandExt;
use std::process::Command;
use std::ptr;
use std::slice;

use t3pet_core::DisplayRect;
use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HWND, LocalFree, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, REG_VALUE_TYPE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
    RegGetValueW,
};
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
};
use windows_sys::Win32::UI::Shell::{
    ASSOCF_IS_PROTOCOL, ASSOCSTR_EXECUTABLE, AssocQueryStringW,
    SetCurrentProcessExplicitAppUserModelID, ShellExecuteW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, EnumWindows, GWL_EXSTYLE, GetCursorPos,
    GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, HWND_TOPMOST,
    IsIconic, IsWindowVisible, SPI_GETCLIENTAREAANIMATION, SW_SHOWNORMAL, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, SystemParametersInfoW, WS_EX_APPWINDOW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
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

/// The extended style every overlay window carries: above normal windows, out of Alt+Tab, layered
/// for transparency, and never activating.
const OVERLAY_EX_STYLE: u32 = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_NOACTIVATE;

/// Whether a window is this process's overlay: same process, shown, and shaped like one. An
/// ordinary top-level window, such as the settings window, fails the style test.
fn is_overlay_window(same_process: bool, visible: bool, ex_style: u32) -> bool {
    same_process && visible && ex_style & OVERLAY_EX_STYLE == OVERLAY_EX_STYLE
}

/// The extended styles that keep an overlay off the taskbar and out of Alt+Tab: a tool window with
/// no `WS_EX_APPWINDOW`.
///
/// winit gives every unowned window `WS_EX_APPWINDOW` at creation (`WindowFlags::ON_TASKBAR`), and
/// Rune's overlay styling adds `WS_EX_TOOLWINDOW` without clearing it. Windows lets
/// `WS_EX_APPWINDOW` win, so the overlay shows a taskbar button until that bit is cleared.
fn without_taskbar_button(ex_style: u32) -> u32 {
    (ex_style | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW
}

/// Whether an enumerated window is in the overlay's taskbar policy: this process's tool windows
/// (the overlay in any key state; `KeyPolicy::OnDemand` never sets `WS_EX_NOACTIVATE`) and its
/// topmost windows (the overlay right after winit creates it, before Rune layers
/// `WS_EX_TOOLWINDOW` on). The Settings window is ordinary and not topmost, so it never matches.
fn is_overlay_taskbar_window(same_process: bool, ex_style: u32) -> bool {
    same_process && ex_style & (WS_EX_TOOLWINDOW | WS_EX_TOPMOST) != 0
}

/// Clears `WS_EX_APPWINDOW` from `hwnd` when present (keeping `WS_EX_TOOLWINDOW`) and flushes the
/// frame so the shell re-reads the style and drops the taskbar button. Returns whether it changed.
fn clear_taskbar_button(hwnd: HWND) -> bool {
    // SAFETY: `hwnd` is a live top-level window of this process; `GWL_EXSTYLE` is read and the
    // updated style written with the taskbar bits, and `SetWindowPos` flushes the frame without
    // moving, sizing, reordering or activating the window.
    unsafe {
        let current = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let next = without_taskbar_button(current);
        if next == current {
            return false;
        }
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next as isize);
        SetWindowPos(
            hwnd,
            ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        true
    }
}

struct TopmostScan {
    process_id: u32,
    raised: usize,
    cleared: usize,
}

/// Removes `WS_EX_APPWINDOW` from this process's overlay windows and returns how many changed.
///
/// Call as soon as the overlay's native window exists: winit marks every unowned window
/// `WS_EX_APPWINDOW` at creation, and Windows shows a taskbar button for it even though Rune also
/// marks the overlay `WS_EX_TOOLWINDOW`. The Settings window is left alone.
pub fn clear_overlay_taskbar() -> usize {
    let mut scan = TopmostScan {
        // SAFETY: reads this process's id, which never fails.
        process_id: unsafe { GetCurrentProcessId() },
        raised: 0,
        cleared: 0,
    };
    // SAFETY: the callback only writes into `scan`, whose pointer stays valid for the whole call,
    // and returns 1 so the enumeration keeps going.
    unsafe {
        EnumWindows(
            Some(clear_taskbar_window),
            (&mut scan as *mut TopmostScan) as isize,
        );
    }
    scan.cleared
}

// SAFETY: `data` is the pointer to the living `TopmostScan` in `clear_overlay_taskbar`, and the
// callback runs on this thread during the call.
unsafe extern "system" fn clear_taskbar_window(hwnd: HWND, data: isize) -> i32 {
    // SAFETY: `data` is the `*mut TopmostScan` passed to `EnumWindows`, still alive.
    let scan = unsafe { &mut *(data as *mut TopmostScan) };
    // SAFETY: `hwnd` comes from the enumeration; the calls only read its id and style, or update
    // the taskbar bits.
    unsafe {
        let mut process_id = 0u32;
        GetWindowThreadProcessId(hwnd, &mut process_id);
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if is_overlay_taskbar_window(process_id == scan.process_id, ex_style)
            && clear_taskbar_button(hwnd)
        {
            scan.cleared += 1;
        }
    }
    1
}

/// Re-raises this process's overlay windows above any other topmost window, and returns how many
/// were raised. Also clears `WS_EX_APPWINDOW` from the overlay windows, so a later winit style
/// pass cannot leave a taskbar button behind.
///
/// Another topmost window appearing (Task Manager, another overlay, an app next to a full-screen
/// one) can leave the pet behind. The cursor thread calls this every couple of seconds so the pet
/// comes back. An exclusive-fullscreen game is drawn above every topmost window and cannot be
/// overridden.
pub fn reassert_topmost() -> usize {
    let mut scan = TopmostScan {
        // SAFETY: reads this process's id, which never fails.
        process_id: unsafe { GetCurrentProcessId() },
        raised: 0,
        cleared: 0,
    };
    // SAFETY: the callback only writes into `scan`, whose pointer stays valid for the whole call,
    // and returns 1 so the enumeration keeps going.
    unsafe {
        EnumWindows(
            Some(raise_topmost),
            (&mut scan as *mut TopmostScan) as isize,
        );
    }
    scan.raised
}

// SAFETY: `data` is the pointer to the living `TopmostScan` in `reassert_topmost`, and the callback
// runs on this thread during the call.
unsafe extern "system" fn raise_topmost(hwnd: HWND, data: isize) -> i32 {
    // SAFETY: `data` is the `*mut TopmostScan` passed to `EnumWindows`, still alive.
    let scan = unsafe { &mut *(data as *mut TopmostScan) };
    // SAFETY: `hwnd` comes from the enumeration; the calls only read its ids and style, or raise it.
    unsafe {
        let mut process_id = 0u32;
        GetWindowThreadProcessId(hwnd, &mut process_id);
        let same_process = process_id == scan.process_id;
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        // A later winit style pass can put `WS_EX_APPWINDOW` back on the overlay; keep it off.
        if is_overlay_taskbar_window(same_process, ex_style) && clear_taskbar_button(hwnd) {
            scan.cleared += 1;
        }
        if is_overlay_window(same_process, IsWindowVisible(hwnd) != 0, ex_style) {
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
            scan.raised += 1;
        }
    }
    1
}

/// Opens a URL with whatever Windows has registered for it.
pub fn open_url(url: &str) -> Result<(), String> {
    // A blank target is not a link; the shell would open the working directory instead.
    if url.trim().is_empty() {
        return Err("no URL to open".to_owned());
    }
    let url = crate::wide(url);
    let open = crate::wide("open");
    // SAFETY: both strings are live, NUL-terminated locals for the call; `ShellExecuteW` copies
    // what it needs.
    let result = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            open.as_ptr(),
            url.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW reports values above 32 as success and anything else as an error code.
    if result as isize > 32 {
        Ok(())
    } else {
        Err(format!("ShellExecuteW returned {}", result as isize))
    }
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

/// Whether Windows is set to animate controls: the "Animation effects" switch in Settings. The
/// overlay treats this as reduced motion, so a system-wide preference reaches the pet even when
/// its own Reduce motion switch is off. A failed read animates, the Windows default.
pub fn system_reduced_motion() -> bool {
    let mut enabled = 1i32;
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one `BOOL` through the pointer given; `enabled`
    // is a live local of that size, and the call reads nothing else.
    let ok = unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut enabled).cast(), 0)
    };
    ok != 0 && enabled == 0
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

/// Encrypts bytes for this Windows account with DPAPI (`CryptProtectData`).
///
/// The result can only be read by the same user on this machine, which is what keeps the live
/// source's pairing token out of another account's reach.
pub fn protect_data(plain: &[u8]) -> Result<Vec<u8>, String> {
    crypt(plain, true)
}

/// Decrypts what [`protect_data`] wrote. A file from another account or machine fails here.
pub fn unprotect_data(sealed: &[u8]) -> Result<Vec<u8>, String> {
    crypt(sealed, false)
}

/// DPAPI as the token store's [`t3pet_core::Cipher`]: the pairing token is sealed for this
/// Windows account, so another account cannot read the file.
#[derive(Clone, Copy, Debug, Default)]
pub struct DpapiCipher;

impl t3pet_core::Cipher for DpapiCipher {
    fn encrypt(&self, plain: &[u8]) -> Result<Vec<u8>, String> {
        protect_data(plain)
    }

    fn decrypt(&self, sealed: &[u8]) -> Result<Vec<u8>, String> {
        unprotect_data(sealed)
    }
}

/// One DPAPI call. `CRYPTPROTECT_UI_FORBIDDEN` keeps it from ever showing a prompt.
fn crypt(input: &[u8], protect: bool) -> Result<Vec<u8>, String> {
    let input_blob = CRYPT_INTEGER_BLOB {
        cbData: input.len() as u32,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut output_blob = CRYPT_INTEGER_BLOB::default();
    // SAFETY: both blobs are live locals; `input_blob` describes `input` and `output_blob` is
    // written by the call. On success Windows allocates `output_blob.pbData`, released below with
    // `LocalFree`. The `unsafe` calls take only pointers to these locals and no aliasing data.
    let result = unsafe {
        if protect {
            CryptProtectData(
                &input_blob,
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output_blob,
            )
        } else {
            CryptUnprotectData(
                &input_blob,
                ptr::null_mut(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output_blob,
            )
        }
    };
    if result == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    // SAFETY: on success Windows set `pbData` to a buffer of `cbData` bytes owned by the call.
    let output = unsafe { slice::from_raw_parts(output_blob.pbData, output_blob.cbData as usize) };
    let output = output.to_vec();
    // SAFETY: `pbData` is the `LocalAlloc` block DPAPI just returned, freed exactly once.
    unsafe {
        LocalFree(output_blob.pbData.cast());
    }
    Ok(output)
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
    fn only_a_visible_overlay_of_this_process_is_raised() {
        let overlay = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_NOACTIVATE;
        assert!(is_overlay_window(true, true, overlay));
        assert!(!is_overlay_window(false, true, overlay), "another process");
        assert!(!is_overlay_window(true, false, overlay), "hidden");
        assert!(!is_overlay_window(true, true, 0), "not an overlay");
        assert!(
            !is_overlay_window(true, true, overlay & !WS_EX_TOPMOST),
            "missing topmost"
        );
        assert!(
            !is_overlay_window(true, true, overlay & !WS_EX_TOOLWINDOW),
            "missing tool window"
        );
        assert!(
            !is_overlay_window(true, true, overlay & !WS_EX_LAYERED),
            "missing layered"
        );
        assert!(
            !is_overlay_window(true, true, overlay & !WS_EX_NOACTIVATE),
            "missing no-activate"
        );
        assert!(
            is_overlay_window(true, true, overlay | 0x0000_0004),
            "other style bits do not matter"
        );
    }

    #[test]
    fn the_overlay_style_loses_only_appwindow() {
        // The style the running overlay was observed with: TOOLWINDOW | TOPMOST | LAYERED |
        // APPWINDOW | NOREDIRECTIONBITMAP | TRANSPARENT | ACCEPTFILES | WINDOWEDGE.
        let observed: u32 = 0x002C_01B8;
        assert_ne!(
            observed & WS_EX_APPWINDOW,
            0,
            "the report's style has APPWINDOW"
        );
        assert_ne!(observed & WS_EX_TOOLWINDOW, 0, "and TOOLWINDOW too");
        assert_eq!(
            without_taskbar_button(observed),
            observed & !WS_EX_APPWINDOW
        );
        assert_eq!(without_taskbar_button(WS_EX_APPWINDOW), WS_EX_TOOLWINDOW);
        assert_eq!(without_taskbar_button(WS_EX_TOOLWINDOW), WS_EX_TOOLWINDOW);
    }

    #[test]
    fn the_overlay_is_matched_in_any_key_state_and_settings_is_not() {
        let overlay = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED;
        assert!(is_overlay_taskbar_window(true, overlay));
        assert!(
            is_overlay_taskbar_window(true, overlay | WS_EX_APPWINDOW),
            "winit's taskbar bit must not hide the overlay from the fix"
        );
        assert!(
            is_overlay_taskbar_window(true, WS_EX_TOPMOST | WS_EX_APPWINDOW),
            "fresh from winit, before Rune adds the tool-window bit"
        );
        assert!(
            is_overlay_taskbar_window(true, WS_EX_TOOLWINDOW),
            "a tool window without topmost or no-activate"
        );
        let settings = WS_EX_APPWINDOW | 0x0000_0100 | 0x0000_0010;
        assert!(
            !is_overlay_taskbar_window(true, settings),
            "the Settings window stays an ordinary taskbar window"
        );
        assert!(
            !is_overlay_taskbar_window(false, overlay),
            "another process"
        );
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
        let _ = system_reduced_motion();
    }

    #[test]
    fn a_protocol_handler_resolves_to_a_program_on_disk() {
        // T3 Code is not always installed; when it is, the lookup must find the real program.
        if let Some(exe) = protocol_exe("t3code") {
            assert!(std::path::Path::new(&exe).is_file(), "{exe} is not a file");
        }
    }

    #[test]
    fn an_empty_url_is_an_error() {
        assert!(open_url("").is_err());
        assert!(open_url("   ").is_err());
    }

    #[test]
    fn dpapi_round_trips_a_token_and_refuses_garbage() {
        let plain = "a pairing token with an accent: é";
        let sealed = protect_data(plain.as_bytes()).expect("to protect");
        assert_ne!(sealed, plain.as_bytes(), "the bytes are encrypted");
        assert_eq!(
            unprotect_data(&sealed).expect("to unprotect"),
            plain.as_bytes()
        );
        assert!(
            unprotect_data(b"not a DPAPI blob").is_err(),
            "garbage is an error, not a panic"
        );
    }

    #[test]
    fn the_token_cipher_is_dpapi() {
        let cipher = DpapiCipher;
        let sealed = t3pet_core::Cipher::encrypt(&cipher, b"a-token").expect("to seal");
        assert_eq!(
            t3pet_core::Cipher::decrypt(&cipher, &sealed).expect("to open"),
            b"a-token"
        );
    }
}
