//! Platform glue: the cursor the pet tracks, the notification-area icon and menu, and the
//! hand-offs to T3 Code and the shell.
//!
//! Windows has the real implementation, and macOS has its own single-instance lock. Every other
//! name compiles from `stub`, which answers honestly rather than pretending, so the app crate can
//! build while the rest of the macOS and the Linux versions are written.

#![deny(unsafe_op_in_unsafe_fn)]

#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(windows)]
pub mod single_instance;
#[cfg(target_os = "macos")]
pub mod single_instance_macos;
#[cfg(windows)]
pub mod tray;
#[cfg(any(windows, target_os = "macos"))]
mod tray_icon;
#[cfg(windows)]
pub mod win32;

#[cfg(not(windows))]
mod stub;

#[cfg(target_os = "macos")]
pub use self::tray_icon::tray_icon_rgba;
#[cfg(windows)]
pub use single_instance::{InstanceNames, SingleInstance};
#[cfg(target_os = "macos")]
pub use single_instance_macos::SingleInstance;
#[cfg(all(not(windows), not(target_os = "macos")))]
pub use stub::SingleInstance;
#[cfg(windows)]
pub use tray::{TrayCommand, TrayHandle, TrayState, tray_icon_from_png};
#[cfg(windows)]
pub use win32::{
    DpapiCipher, MonitorInfo, clear_overlay_taskbar, cursor_pos, foreground_rect, lend_foreground,
    monitors, mouse_buttons_down, open_protocol_app, open_url, protect_data, reassert_topmost,
    set_app_user_model_id, system_reduced_motion, system_uses_dark_theme, unprotect_data,
};

#[cfg(all(not(windows), not(target_os = "macos")))]
pub use stub::{
    DpapiCipher, Icon, InstanceNames, MonitorInfo, TrayCommand, TrayHandle, TrayState,
    clear_overlay_taskbar, cursor_pos, foreground_rect, lend_foreground, monitors,
    mouse_buttons_down, open_protocol_app, open_url, protect_data, reassert_topmost,
    set_app_user_model_id, system_reduced_motion, system_uses_dark_theme, tray_icon_from_png,
    unprotect_data,
};

#[cfg(target_os = "macos")]
pub use macos::{
    DpapiCipher, MonitorInfo, cursor_pos, foreground_rect, monitors, mouse_buttons_down,
    open_protocol_app, open_url, protect_data, system_reduced_motion, system_uses_dark_theme,
    unprotect_data,
};
#[cfg(target_os = "macos")]
pub use stub::{
    Icon, InstanceNames, TrayCommand, TrayHandle, TrayState, clear_overlay_taskbar,
    lend_foreground, reassert_topmost, set_app_user_model_id, tray_icon_from_png,
};

/// A NUL-terminated UTF-16 copy of `text`, the form every Win32 `W` call takes.
#[cfg(windows)]
pub(crate) fn wide(text: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;

    std::ffi::OsStr::new(text)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(all(test, windows))]
mod tests {
    use super::wide;

    #[test]
    fn wide_strings_end_in_a_single_nul() {
        assert_eq!(wide(""), vec![0]);
        assert_eq!(wide("t3"), vec![b't' as u16, b'3' as u16, 0]);
        assert_eq!(wide("é").last(), Some(&0));
    }
}
