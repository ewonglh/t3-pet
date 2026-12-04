//! Windows platform glue: the cursor the pet tracks, the tray menu, and (later) the native
//! overlay window styles.
//!
//! t3-pet is Windows 11 only, so everything here may assume Win32. The non-Windows arms exist so
//! `cargo check` and `cargo test` still run when the workspace is opened on another machine, and
//! they return "no answer" rather than a fake one.

#![deny(unsafe_op_in_unsafe_fn)]

use t3pet_core::PetState;

/// A cursor position in desktop pixels, with the primary display's top-left as the origin and
/// positive y pointing down (the space `t3pet_core::Point` uses).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorPosition {
    pub x: i32,
    pub y: i32,
}

/// Where the pointer is now, or `None` when Windows will not say (a service session, a locked
/// desktop). The overlay polls this on its animation tick rather than hooking the mouse, which is
/// what the Electron version does too.
#[cfg(windows)]
pub fn cursor_position() -> Option<CursorPosition> {
    let mut point = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
    // SAFETY: `GetCursorPos` reads no memory and writes exactly one `POINT` through the pointer
    // given; `point` is a live local of that type, so the write stays inside it. The return value
    // says whether the desktop allowed the read.
    let ok = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut point) };
    (ok != 0).then_some(CursorPosition {
        x: point.x,
        y: point.y,
    })
}

/// Non-Windows builds have no cursor to read here; the app is Windows 11 only anyway.
#[cfg(not(windows))]
pub fn cursor_position() -> Option<CursorPosition> {
    None
}

/// What the tray menu asks the app to do. Phase 0 defines the vocabulary; the menu and its icons
/// arrive with the settings work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayCommand {
    /// Open the settings window.
    Settings,
    /// Force a state, for testing without a live T3.
    ForceState(PetState),
    /// Follow the cursor with the pet's head.
    FollowCursor(bool),
    /// Open a pet folder by its name.
    ChoosePet,
    /// Quit the app.
    Quit,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asking_for_the_cursor_never_panics() {
        let position = cursor_position();
        if let Some(position) = position {
            // A desktop can be any size, but not negative in extent.
            assert!(position.x.abs() < i32::MAX && position.y.abs() < i32::MAX);
        }
    }
}
