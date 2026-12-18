//! Windows platform glue: the cursor the pet tracks, the notification-area icon and menu, and the
//! hand-offs to T3 Code and the shell.
//!
//! t3-pet is Windows 11 only, so the crate is empty on anything else rather than carrying stubs
//! that pretend to answer.

#![cfg(windows)]
#![deny(unsafe_op_in_unsafe_fn)]

pub mod single_instance;
pub mod tray;
pub mod win32;

pub use single_instance::{InstanceNames, SingleInstance};
pub use tray::{TrayCommand, TrayHandle, TrayState, tray_icon_from_png};
pub use win32::{
    DpapiCipher, MonitorInfo, clear_overlay_taskbar, cursor_pos, foreground_rect, lend_foreground,
    monitors, mouse_buttons_down, open_protocol_app, open_url, protect_data, reassert_topmost,
    set_app_user_model_id, system_reduced_motion, system_uses_dark_theme, unprotect_data,
};

/// A NUL-terminated UTF-16 copy of `text`, the form every Win32 `W` call takes.
pub(crate) fn wide(text: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;

    std::ffi::OsStr::new(text)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::wide;

    #[test]
    fn wide_strings_end_in_a_single_nul() {
        assert_eq!(wide(""), vec![0]);
        assert_eq!(wide("t3"), vec![b't' as u16, b'3' as u16, 0]);
        assert_eq!(wide("é").last(), Some(&0));
    }
}
