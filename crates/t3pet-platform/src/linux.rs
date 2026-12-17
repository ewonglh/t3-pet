//! Linux X11 platform glue: displays, pointer position and mouse-button state.
//!
//! The three queries share one lazily opened `x11rb` connection to the X server that `$DISPLAY`
//! names (XWayland on a Wayland session), cached process-wide so the cursor thread's 60 Hz poll
//! does not reconnect on every sample. A connection-level failure drops the cached connection and
//! retries once; with no reachable X server (a pure Wayland session, say) the queries answer
//! empty, `None` and `false` honestly.
//!
//! This slice covers displays, the pointer, mouse buttons, the EWMH foreground window, the
//! `xdg-open` hand-offs and `reassert_topmost`. The tray, previews, the theme and motion
//! settings, the cipher, `lend_foreground` and `set_app_user_model_id` stay on `stub` until
//! their own slices land.

use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};

use t3pet_core::DisplayRect;
use x11rb::connection::Connection as _;
use x11rb::errors::ReplyError;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::{self, ConnectionExt as _};
use x11rb::rust_connection::RustConnection;

/// One display, in the same shape the Windows and macOS versions report.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonitorInfo {
    /// The RandR CRTC's XID, which is also what Rune's X11 backend reports as a monitor's native
    /// id and what the app turns into `NativeDisplayId::X11Crtc`.
    pub id: isize,
    /// The whole display in X11 root-window pixels, top-down from the root's top-left corner.
    pub bounds: DisplayRect,
    /// The part the shell leaves to apps, in the same pixels.
    pub work_area: DisplayRect,
    /// 1.0 for this first X11 slice: X11 has no per-monitor scale factor without asking Xft for
    /// the DPI, so a mixed-DPI desktop is not represented yet.
    pub scale: f64,
}

/// A rectangle in X11 root-window pixels: top-down, origin at the root's top-left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PixelRect {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

impl PixelRect {
    /// The first column past the right edge.
    fn right(self) -> i32 {
        self.x
            .saturating_add(i32::try_from(self.width).unwrap_or(i32::MAX))
    }

    /// The first row past the bottom edge.
    fn bottom(self) -> i32 {
        self.y
            .saturating_add(i32::try_from(self.height).unwrap_or(i32::MAX))
    }

    /// The overlap with `other`, or `None` when the two do not share a pixel.
    fn intersect(self, other: Self) -> Option<Self> {
        let left = self.x.max(other.x);
        let top = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        if right <= left || bottom <= top {
            return None;
        }
        Some(Self {
            x: left,
            y: top,
            width: (right - left) as u32,
            height: (bottom - top) as u32,
        })
    }

    /// The same rectangle in the shape the app and `t3pet_core::physics` use.
    fn to_display_rect(self, id: u32) -> DisplayRect {
        DisplayRect::new(
            id,
            self.x as f32,
            self.y as f32,
            self.width as f32,
            self.height as f32,
        )
    }
}

/// The one cached X11 connection and the root window of the screen it was opened on.
struct X11 {
    connection: RustConnection,
    root: xproto::Window,
}

/// The process-wide X11 connection; `None` until the first query opens one.
static X11_CONNECTION: OnceLock<Mutex<Option<X11>>> = OnceLock::new();

/// Opens the connection named by `$DISPLAY` and remembers the default screen's root window.
fn open_x11() -> Option<X11> {
    let (connection, screen) = x11rb::connect(None).ok()?;
    let root = connection.setup().roots.get(screen)?.root;
    Some(X11 { connection, root })
}

/// Runs one request on the cached X11 connection, opening it on first use.
///
/// A connection-level failure drops the cached connection and retries once on a fresh one;
/// protocol-level errors (an unsupported RandR request, say) and a missing `$DISPLAY` answer
/// `None` without retrying.
fn with_x11<T>(mut request: impl FnMut(&X11) -> Result<T, ReplyError>) -> Option<T> {
    let cell = X11_CONNECTION.get_or_init(|| Mutex::new(None));
    for attempt in 0..2 {
        let mut cached = cell.lock().ok()?;
        if cached.is_none() {
            *cached = open_x11();
        }
        let Some(x11) = cached.as_ref() else {
            return None;
        };
        match request(x11) {
            Ok(answer) => return Some(answer),
            Err(ReplyError::ConnectionError(_)) if attempt == 0 => *cached = None,
            Err(_) => return None,
        }
    }
    None
}

/// Every active monitor, in RandR's order.
///
/// `DisplayRect::id` is the monitor's index in this list, which is what `t3pet_core::physics`
/// uses to name a display; `MonitorInfo::id` is the RandR CRTC's XID that Rune's X11 backend
/// reports as the monitor's native id, and that the app turns into `NativeDisplayId::X11Crtc`.
///
/// Coordinates are X11 root-window pixels, which already run top-down from the root's top-left
/// corner. `scale` is 1.0 throughout this first slice. The work area is the root window's
/// `_NET_WORKAREA` for the current desktop, intersected with each monitor's bounds: a
/// multi-monitor desktop whose panels sit on only one monitor therefore gets approximate work
/// areas on the other monitors. Without `_NET_WORKAREA` (no EWMH window manager, WSLg's XWayland
/// included) every work area equals its monitor's bounds.
pub fn monitors() -> Vec<MonitorInfo> {
    with_x11(|x11| {
        let raw = read_monitors(x11)?;
        let work_area = net_work_area(x11)?;
        Ok(monitor_list(&raw, work_area))
    })
    .unwrap_or_default()
}

/// Where the pointer is, in root-window pixels (top-down from the root's top-left corner).
pub fn cursor_pos() -> Option<(i32, i32)> {
    with_x11(|x11| {
        let pointer = x11.connection.query_pointer(x11.root)?.reply()?;
        Ok(pointer
            .same_screen
            .then(|| (i32::from(pointer.root_x), i32::from(pointer.root_y))))
    })
    .flatten()
}

/// Whether the left, middle or right mouse button is held right now.
///
/// The overlay's own window only sees presses that land on it, so this is how a click in another
/// app (which should close the menu) is noticed. `QueryPointer` is the request that carries the
/// pointer's current button mask, so it shares the cached connection with [`cursor_pos`].
pub fn mouse_buttons_down() -> bool {
    with_x11(|x11| {
        let pointer = x11.connection.query_pointer(x11.root)?.reply()?;
        Ok(pointer.same_screen && buttons_down(pointer.mask))
    })
    .unwrap_or(false)
}

/// The box of the window in front, in X11 root-window pixels, for "follow the active window".
///
/// Windows are read through EWMH: the root window's `_NET_ACTIVE_WINDOW` names the focused client
/// window, that window's origin is translated to root coordinates and its `_NET_FRAME_EXTENTS`
/// add the window manager's decorations when they are published. Without an EWMH window manager
/// (a bare X session, or WSLg's XWayland, where `_NET_ACTIVE_WINDOW` is absent or zero) this
/// answers `None`.
pub fn foreground_rect() -> Option<DisplayRect> {
    with_x11(|x11| {
        let Some(window) = active_window(x11)? else {
            return Ok(None);
        };
        Ok(window_rect(x11, window)?.map(|rect| rect.to_display_rect(0)))
    })
    .flatten()
}

/// `_NET_ACTIVE_WINDOW` on the root window, or `None` before a window manager publishes one.
fn active_window(x11: &X11) -> Result<Option<xproto::Window>, ReplyError> {
    let atom = x11
        .connection
        .intern_atom(false, b"_NET_ACTIVE_WINDOW")?
        .reply()?
        .atom;
    let reply = x11
        .connection
        .get_property(false, x11.root, atom, xproto::AtomEnum::WINDOW, 0, 1)?
        .reply()?;
    Ok(window_from_property(&reply.value))
}

/// The 32-bit window id stored by a `_NET_ACTIVE_WINDOW` property; window 0 means "none".
fn window_from_property(value: &[u8]) -> Option<xproto::Window> {
    let bytes: [u8; 4] = value.get(..4)?.try_into().ok()?;
    let window = u32::from_ne_bytes(bytes);
    (window != 0).then_some(window)
}

/// One child of the root window as the topmost scan sees it; lists run bottom-to-top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StackEntry {
    window: u32,
    ours: bool,
    overlay: bool,
    viewable: bool,
}

/// Raises this process's override-redirect overlay windows whenever a viewable foreign window
/// sits above them, and reports how many windows were restacked.
///
/// Rune's overlay windows on X11 are mapped override-redirect windows, and winit tags every window
/// it creates with `_NET_WM_PID`. A window manager or a later-mapped full-screen window can put
/// another app's window in front of them, so every child of the root window is read bottom-to-top
/// and our overlays are restacked `ABOVE` in their existing order when a viewable foreign window
/// sits above the topmost one. Our managed windows (the Settings window) and foreign windows are
/// never touched. A protocol error on one child (a window closing mid-scan, say) skips that child;
/// a connection-level failure propagates so `with_x11` retries once.
pub fn reassert_topmost() -> usize {
    with_x11(|x11| -> Result<usize, ReplyError> {
        let entries = stack_entries(x11)?;
        let targets = windows_to_raise(&entries);
        if targets.is_empty() {
            return Ok(0);
        }
        for &window in &targets {
            x11.connection.configure_window(
                window,
                &xproto::ConfigureWindowAux::new().stack_mode(xproto::StackMode::ABOVE),
            )?;
        }
        x11.connection.flush()?;
        Ok(targets.len())
    })
    .unwrap_or(0)
}

/// Every child of the root window in bottom-to-top stacking order, with its own-window facts.
fn stack_entries(x11: &X11) -> Result<Vec<StackEntry>, ReplyError> {
    let children = x11.connection.query_tree(x11.root)?.reply()?.children;
    let pid_atom = x11
        .connection
        .intern_atom(false, b"_NET_WM_PID")?
        .reply()?
        .atom;
    let own_pid = std::process::id();
    let mut entries = Vec::with_capacity(children.len());
    for child in children {
        match stack_entry(x11, child, pid_atom, own_pid) {
            Ok(entry) => entries.push(entry),
            Err(error @ ReplyError::ConnectionError(_)) => return Err(error),
            // A window that vanished mid-scan is no longer part of the stack.
            Err(_) => {}
        }
    }
    Ok(entries)
}

/// Reads one root child's `_NET_WM_PID` and window attributes into a [`StackEntry`].
fn stack_entry(
    x11: &X11,
    window: xproto::Window,
    pid_atom: xproto::Atom,
    own_pid: u32,
) -> Result<StackEntry, ReplyError> {
    let pid = x11
        .connection
        .get_property(false, window, pid_atom, xproto::AtomEnum::CARDINAL, 0, 1)?
        .reply()?;
    let ours = pid_from_property(&pid.value) == Some(own_pid);
    let attrs = x11.connection.get_window_attributes(window)?.reply()?;
    let viewable = attrs.map_state == xproto::MapState::VIEWABLE;
    Ok(StackEntry {
        window,
        ours,
        overlay: attrs.override_redirect && viewable,
        viewable,
    })
}

/// The process id stored by a `_NET_WM_PID` property; 0 is unset and names no process.
fn pid_from_property(value: &[u8]) -> Option<u32> {
    let bytes: [u8; 4] = value.get(..4)?.try_into().ok()?;
    let pid = u32::from_ne_bytes(bytes);
    (pid != 0).then_some(pid)
}

/// The own overlay windows to restack, bottom-to-top, when a viewable foreign window sits above
/// the topmost own overlay; empty when the overlays are already on top or there are none.
fn windows_to_raise(entries: &[StackEntry]) -> Vec<u32> {
    let Some(topmost_overlay) = entries
        .iter()
        .rposition(|entry| entry.ours && entry.overlay)
    else {
        return Vec::new();
    };
    let foreign_above = entries[topmost_overlay + 1..]
        .iter()
        .any(|entry| !entry.ours && entry.viewable);
    if !foreign_above {
        return Vec::new();
    }
    entries
        .iter()
        .filter(|entry| entry.ours && entry.overlay)
        .map(|entry| entry.window)
        .collect()
}

/// The client window's box in root pixels, grown by its `_NET_FRAME_EXTENTS` decorations.
fn window_rect(x11: &X11, window: xproto::Window) -> Result<Option<PixelRect>, ReplyError> {
    let geometry = x11.connection.get_geometry(window)?.reply()?;
    let origin = x11
        .connection
        .translate_coordinates(window, x11.root, 0, 0)?
        .reply()?;
    if !origin.same_screen {
        return Ok(None);
    }
    let extents = frame_extents(x11, window)?;
    Ok(framed_rect(
        i32::from(origin.dst_x),
        i32::from(origin.dst_y),
        u32::from(geometry.width),
        u32::from(geometry.height),
        extents,
    ))
}

/// The window manager's decorations around `window` from `_NET_FRAME_EXTENTS`, or no frame.
fn frame_extents(x11: &X11, window: xproto::Window) -> Result<FrameExtents, ReplyError> {
    let atom = x11
        .connection
        .intern_atom(false, b"_NET_FRAME_EXTENTS")?
        .reply()?
        .atom;
    let reply = x11
        .connection
        .get_property(false, window, atom, xproto::AtomEnum::CARDINAL, 0, 4)?
        .reply()?;
    Ok(frame_extents_from_property(&reply.value))
}

/// The frame around a window manager's client window: left, right, top and bottom in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FrameExtents {
    left: u32,
    right: u32,
    top: u32,
    bottom: u32,
}

/// `_NET_FRAME_EXTENTS` is `CARDINAL[4]/32`: left, right, top, bottom. A missing or truncated
/// value means the window manager publishes no frame, so the client geometry is the whole box.
fn frame_extents_from_property(value: &[u8]) -> FrameExtents {
    let Some(value) = value.get(..16) else {
        return FrameExtents::default();
    };
    let word = |offset: usize| -> u32 {
        let bytes: [u8; 4] = (&value[offset..offset + 4]).try_into().unwrap_or([0; 4]);
        u32::from_ne_bytes(bytes)
    };
    FrameExtents {
        left: word(0),
        right: word(4),
        top: word(8),
        bottom: word(12),
    }
}

/// Places `width` by `height` at root position `(x, y)` inside the frame `extents`, or `None`
/// when the result has no area or no longer fits the rectangle's coordinate types.
fn framed_rect(
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    extents: FrameExtents,
) -> Option<PixelRect> {
    let left = i64::from(extents.left);
    let right = i64::from(extents.right);
    let top = i64::from(extents.top);
    let bottom = i64::from(extents.bottom);
    let width = i64::from(width) + left + right;
    let height = i64::from(height) + top + bottom;
    if width <= 0 || height <= 0 {
        return None;
    }
    Some(PixelRect {
        x: i32::try_from(i64::from(x) - left).ok()?,
        y: i32::try_from(i64::from(y) - top).ok()?,
        width: u32::try_from(width).ok()?,
        height: u32::try_from(height).ok()?,
    })
}

/// One active monitor's raw geometry: its RandR CRTC id and its box in root pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RawMonitor {
    crtc: u32,
    rect: PixelRect,
}

/// Reads every active monitor's CRTC id and box in root pixels.
///
/// RandR 1.5's `GetMonitors` is asked first because it is the one request that already carries a
/// monitor's full box; each monitor's first output names the CRTC driving it. When the server
/// predates 1.5, or answers with no monitors, the CRTC list from `GetScreenResourcesCurrent`
/// supplies the same monitors — the list winit's X11 backend builds its monitor handles from.
fn read_monitors(x11: &X11) -> Result<Vec<RawMonitor>, ReplyError> {
    match monitors_via_get_monitors(x11) {
        Ok(monitors) if !monitors.is_empty() => Ok(monitors),
        Ok(_) => monitors_via_crtcs(x11),
        Err(error @ ReplyError::ConnectionError(_)) => Err(error),
        Err(_) => monitors_via_crtcs(x11),
    }
}

/// Monitors from RandR 1.5's `GetMonitors`, naming each one by its first output's CRTC.
fn monitors_via_get_monitors(x11: &X11) -> Result<Vec<RawMonitor>, ReplyError> {
    let reply = x11.connection.randr_get_monitors(x11.root, true)?.reply()?;
    let mut monitors = Vec::with_capacity(reply.monitors.len());
    for monitor in &reply.monitors {
        let Some(&output) = monitor.outputs.first() else {
            continue;
        };
        let crtc = x11
            .connection
            .randr_get_output_info(output, x11rb::CURRENT_TIME)?
            .reply()?
            .crtc;
        let rect = PixelRect {
            x: i32::from(monitor.x),
            y: i32::from(monitor.y),
            width: u32::from(monitor.width),
            height: u32::from(monitor.height),
        };
        push_active(&mut monitors, crtc, rect);
    }
    Ok(monitors)
}

/// Monitors from every active CRTC in `GetScreenResourcesCurrent`, as winit's X11 backend does.
fn monitors_via_crtcs(x11: &X11) -> Result<Vec<RawMonitor>, ReplyError> {
    let resources = x11
        .connection
        .randr_get_screen_resources_current(x11.root)?
        .reply()?;
    let mut monitors = Vec::with_capacity(resources.crtcs.len());
    for &crtc in &resources.crtcs {
        let info = x11
            .connection
            .randr_get_crtc_info(crtc, x11rb::CURRENT_TIME)?
            .reply()?;
        if info.outputs.is_empty() {
            continue;
        }
        let rect = PixelRect {
            x: i32::from(info.x),
            y: i32::from(info.y),
            width: u32::from(info.width),
            height: u32::from(info.height),
        };
        push_active(&mut monitors, crtc, rect);
    }
    Ok(monitors)
}

/// Records a monitor when its CRTC is set and its box has area.
fn push_active(monitors: &mut Vec<RawMonitor>, crtc: u32, rect: PixelRect) {
    if crtc != 0 && rect.width > 0 && rect.height > 0 {
        monitors.push(RawMonitor { crtc, rect });
    }
}

/// The root window's `_NET_WORKAREA` rect for the current desktop, when one is published.
fn net_work_area(x11: &X11) -> Result<Option<PixelRect>, ReplyError> {
    let desktop = current_desktop(x11).unwrap_or(0);
    let atom = x11
        .connection
        .intern_atom(false, b"_NET_WORKAREA")?
        .reply()?
        .atom;
    let reply = x11
        .connection
        .get_property(false, x11.root, atom, xproto::AtomEnum::CARDINAL, 0, 64)?
        .reply()?;
    Ok(work_area_from_property(&reply.value, desktop))
}

/// `_NET_CURRENT_DESKTOP` as a plain number, or `None` before a window manager sets it.
fn current_desktop(x11: &X11) -> Option<u32> {
    let atom = x11
        .connection
        .intern_atom(false, b"_NET_CURRENT_DESKTOP")
        .ok()?
        .reply()
        .ok()?
        .atom;
    let value = x11
        .connection
        .get_property(false, x11.root, atom, xproto::AtomEnum::CARDINAL, 0, 1)
        .ok()?
        .reply()
        .ok()?
        .value;
    let bytes: [u8; 4] = value.get(..4)?.try_into().ok()?;
    Some(u32::from_ne_bytes(bytes))
}

/// Turns raw RandR monitors and the desktop work area into the app's `MonitorInfo` list.
fn monitor_list(raw: &[RawMonitor], work_area: Option<PixelRect>) -> Vec<MonitorInfo> {
    raw.iter()
        .enumerate()
        .map(|(index, monitor)| {
            let index = index as u32;
            let area = work_area
                .and_then(|work_area| monitor.rect.intersect(work_area))
                .unwrap_or(monitor.rect);
            MonitorInfo {
                id: monitor.crtc as isize,
                bounds: monitor.rect.to_display_rect(index),
                work_area: area.to_display_rect(index),
                scale: 1.0,
            }
        })
        .collect()
}

/// The work area stored in a `_NET_WORKAREA` property value for `desktop`.
///
/// The property is `CARDINAL[][4]/32`: four native-endian 32-bit values (x, y, width, height)
/// per desktop. A desktop past the published entries falls back to the first one; a value that
/// is not a whole number of entries, or whose size is empty, has no work area.
fn work_area_from_property(value: &[u8], desktop: u32) -> Option<PixelRect> {
    if value.len() < 16 || value.len() % 16 != 0 {
        return None;
    }
    let entries = value.len() / 16;
    let index = usize::try_from(desktop)
        .ok()
        .filter(|&desktop| desktop < entries)
        .unwrap_or(0);
    let entry = &value[index * 16..index * 16 + 16];
    let x = i32::from_ne_bytes(entry[0..4].try_into().ok()?);
    let y = i32::from_ne_bytes(entry[4..8].try_into().ok()?);
    let width = u32::from_ne_bytes(entry[8..12].try_into().ok()?);
    let height = u32::from_ne_bytes(entry[12..16].try_into().ok()?);
    (width > 0 && height > 0).then_some(PixelRect {
        x,
        y,
        width,
        height,
    })
}

/// Whether a `QueryPointer` button mask has button 1, 2 or 3 (left, middle or right) held.
fn buttons_down(mask: xproto::KeyButMask) -> bool {
    let primary = u16::from(xproto::KeyButMask::BUTTON1)
        | u16::from(xproto::KeyButMask::BUTTON2)
        | u16::from(xproto::KeyButMask::BUTTON3);
    u16::from(mask) & primary != 0
}

/// Opens a URL with the desktop's default handler through `xdg-open`.
///
/// `xdg-open` is spawned with the URL as its only argument and no shell in between, then left to
/// finish on its own. Whether the desktop has a handler is only reported by the child, so a spawn
/// that succeeds answers `Ok(())`.
pub fn open_url(url: &str) -> Result<(), String> {
    // A blank target is not a link; `xdg-open` would open something unrelated.
    if url.trim().is_empty() {
        return Err("no URL to open".to_owned());
    }
    spawn_xdg_open(url)
}

/// Hands `<scheme>://` to `xdg-open`, which passes it to the handler registered for the scheme.
///
/// Unlike Windows, the scheme URL is passed rather than starting the registered program with no
/// arguments: the handler decides whether `t3code://` reveals a running copy or navigates. As
/// with [`open_url`], only a failed spawn is an error; `xdg-open` reporting an unregistered scheme
/// happens in the detached child and is not seen here.
pub fn open_protocol_app(scheme: &str) -> Result<(), String> {
    let scheme = normalize_scheme(scheme)
        .ok_or_else(|| format!("not a valid URL scheme: {}", scheme.trim()))?;
    spawn_xdg_open(&format!("{scheme}://"))
}

/// Spawns `xdg-open` with one argument and no inherited streams, without waiting for it.
fn spawn_xdg_open(target: &str) -> Result<(), String> {
    let mut child = Command::new("xdg-open")
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("could not start xdg-open: {err}"))?;
    // Dropping a Child on Unix does not reap it; wait on a detached thread so link clicks do not
    // leave zombies behind in this long-lived app.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// A bare RFC 3986 scheme from `raw`: trimmed, with a trailing `://` or `/` dropped, starting
/// with an ASCII letter and continuing with ASCII letters, digits, `+`, `-` or `.`.
fn normalize_scheme(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let trimmed = trimmed.strip_suffix("://").unwrap_or(trimmed);
    let scheme = trimmed.strip_suffix('/').unwrap_or(trimmed);
    let mut chars = scheme.chars();
    let first = chars.next()?;
    let valid = first.is_ascii_alphabetic()
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    valid.then(|| scheme.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, width: u32, height: u32) -> PixelRect {
        PixelRect {
            x,
            y,
            width,
            height,
        }
    }

    fn work_area_bytes(entries: &[(i32, i32, u32, u32)]) -> Vec<u8> {
        entries
            .iter()
            .flat_map(|&(x, y, width, height)| {
                let mut bytes = Vec::with_capacity(16);
                bytes.extend_from_slice(&x.to_ne_bytes());
                bytes.extend_from_slice(&y.to_ne_bytes());
                bytes.extend_from_slice(&width.to_ne_bytes());
                bytes.extend_from_slice(&height.to_ne_bytes());
                bytes
            })
            .collect()
    }

    #[test]
    fn intersection_keeps_only_the_shared_pixels() {
        let bounds = rect(0, 24, 1920, 1056);
        assert_eq!(
            bounds.intersect(rect(0, 0, 1920, 1080)),
            Some(rect(0, 24, 1920, 1056))
        );
        assert_eq!(
            bounds.intersect(rect(1900, 1000, 100, 100)),
            Some(rect(1900, 1000, 20, 80))
        );
        // No shared pixel when the rects are disjoint or only touch at an edge.
        assert_eq!(bounds.intersect(rect(1920, 0, 800, 600)), None);
        assert_eq!(bounds.intersect(rect(0, 1080, 1920, 100)), None);
        assert_eq!(bounds.intersect(rect(0, 0, 0, 100)), None);
    }

    #[test]
    fn work_area_property_picks_the_current_desktop() {
        let value = work_area_bytes(&[(0, 0, 1920, 1040), (0, 24, 1920, 1056)]);
        assert_eq!(
            work_area_from_property(&value, 0),
            Some(rect(0, 0, 1920, 1040))
        );
        assert_eq!(
            work_area_from_property(&value, 1),
            Some(rect(0, 24, 1920, 1056))
        );
        // A desktop past the published entries falls back to the first one.
        assert_eq!(
            work_area_from_property(&value, 7),
            Some(rect(0, 0, 1920, 1040))
        );
        // Missing, truncated, misaligned or zero-sized properties have no work area.
        assert_eq!(work_area_from_property(&[], 0), None);
        assert_eq!(work_area_from_property(&value[..12], 0), None);
        assert_eq!(work_area_from_property(&value[..20], 0), None);
        assert_eq!(
            work_area_from_property(&work_area_bytes(&[(0, 0, 0, 1040)]), 0),
            None
        );
    }

    #[test]
    fn monitors_map_crtcs_to_indices_and_work_areas() {
        let raw = [
            RawMonitor {
                crtc: 63,
                rect: rect(0, 0, 1920, 1080),
            },
            RawMonitor {
                crtc: 64,
                rect: rect(1920, 0, 2560, 1440),
            },
        ];
        let work_area = Some(rect(0, 24, 1920, 1056));
        assert_eq!(
            monitor_list(&raw, work_area),
            vec![
                MonitorInfo {
                    id: 63,
                    bounds: DisplayRect::new(0, 0.0, 0.0, 1920.0, 1080.0),
                    work_area: DisplayRect::new(0, 0.0, 24.0, 1920.0, 1056.0),
                    scale: 1.0,
                },
                MonitorInfo {
                    id: 64,
                    bounds: DisplayRect::new(1, 1920.0, 0.0, 2560.0, 1440.0),
                    work_area: DisplayRect::new(1, 1920.0, 0.0, 2560.0, 1440.0),
                    scale: 1.0,
                },
            ]
        );
        // Without `_NET_WORKAREA` every work area is the monitor's own bounds.
        assert_eq!(
            monitor_list(&raw[..1], None)[0].work_area,
            raw[0].rect.to_display_rect(0)
        );
    }

    #[test]
    fn button_masks_count_only_the_three_primary_buttons() {
        let mask = xproto::KeyButMask::from;
        assert!(!buttons_down(mask(0u16)));
        assert!(buttons_down(xproto::KeyButMask::BUTTON1));
        assert!(buttons_down(xproto::KeyButMask::BUTTON2));
        assert!(buttons_down(xproto::KeyButMask::BUTTON3));
        assert!(buttons_down(
            xproto::KeyButMask::BUTTON3 | xproto::KeyButMask::BUTTON4
        ));
        assert!(!buttons_down(
            xproto::KeyButMask::BUTTON4
                | xproto::KeyButMask::BUTTON5
                | xproto::KeyButMask::SHIFT
                | xproto::KeyButMask::CONTROL
                | xproto::KeyButMask::MOD4
        ));
    }

    fn entry(window: u32, ours: bool, overlay: bool, viewable: bool) -> StackEntry {
        StackEntry {
            window,
            ours,
            overlay,
            viewable,
        }
    }

    #[test]
    fn reassert_topmost_raises_own_overlays_only_for_a_viewable_foreign_window_above() {
        // No own overlay on screen: nothing to raise.
        assert!(
            windows_to_raise(&[entry(1, false, false, true), entry(2, false, false, true),])
                .is_empty()
        );
        // Own overlay already the topmost window.
        assert!(
            windows_to_raise(&[entry(1, false, false, true), entry(2, true, true, true),])
                .is_empty()
        );
        // A viewable foreign window above an own overlay: every own overlay goes bottom-to-top,
        // even with several own overlays and foreign windows on both sides of the topmost one.
        assert_eq!(
            windows_to_raise(&[
                entry(1, true, true, true),
                entry(2, false, false, true),
                entry(3, true, false, true),
                entry(4, true, true, true),
                entry(5, false, true, true),
                entry(6, false, false, false),
            ]),
            vec![1, 4]
        );
        // A foreign window that is not viewable above does not matter.
        assert!(
            windows_to_raise(&[entry(1, true, true, true), entry(2, false, true, false),])
                .is_empty()
        );
        // Own non-overlay window (Settings) above own overlays is not foreign.
        assert!(
            windows_to_raise(&[entry(1, true, true, true), entry(2, true, false, true),])
                .is_empty()
        );
        assert!(
            windows_to_raise(&[
                entry(1, true, true, true),
                entry(2, true, false, true),
                entry(3, false, false, false),
            ])
            .is_empty()
        );
        // Foreign viewable windows below the topmost own overlay do not matter.
        assert!(
            windows_to_raise(&[
                entry(1, false, false, true),
                entry(2, true, true, true),
                entry(3, false, false, true),
                entry(4, true, true, true),
            ])
            .is_empty()
        );
    }

    #[test]
    fn net_wm_pid_property_names_only_a_nonzero_process() {
        assert_eq!(pid_from_property(&4242u32.to_ne_bytes()), Some(4242));
        // An unset pid (0) names no process, and wrong lengths carry no pid.
        assert_eq!(pid_from_property(&0u32.to_ne_bytes()), None);
        assert_eq!(pid_from_property(&[]), None);
        assert_eq!(pid_from_property(&[1, 2, 3]), None);
    }

    #[test]
    #[ignore = "needs an X11 display"]
    fn live_x11_reassert_topmost_does_not_panic() {
        assert!(
            std::env::var_os("DISPLAY").is_some(),
            "the live X11 test needs DISPLAY pointing at an X server"
        );
        let _ = reassert_topmost();
    }

    #[test]
    #[ignore = "needs an X11 display"]
    fn live_x11_reports_monitors_and_the_pointer() {
        assert!(
            std::env::var_os("DISPLAY").is_some(),
            "the live X11 test needs DISPLAY pointing at an X server"
        );
        let monitors = monitors();
        assert!(
            !monitors.is_empty(),
            "RandR reported no active monitors on this X11 display"
        );
        for (index, monitor) in monitors.iter().enumerate() {
            assert_eq!(monitor.bounds.id, index as u32);
            assert_eq!(monitor.work_area.id, index as u32);
            assert!(monitor.id > 0, "a monitor id is a non-zero CRTC XID");
            assert!(monitor.bounds.width > 0.0 && monitor.bounds.height > 0.0);
            assert!(monitor.work_area.width > 0.0 && monitor.work_area.height > 0.0);
            assert_eq!(monitor.scale, 1.0);
        }
        let (x, y) = cursor_pos().expect("QueryPointer answers on an X11 display");
        let inside = monitors.iter().any(|monitor| {
            let bounds = monitor.bounds;
            (x as f32) >= bounds.x
                && (y as f32) >= bounds.y
                && (x as f32) < bounds.x + bounds.width
                && (y as f32) < bounds.y + bounds.height
        });
        assert!(inside, "the pointer ({x}, {y}) should sit inside a monitor");
        // The button state is sampled on the same connection; a live desktop need not hold one.
        let _ = mouse_buttons_down();
        // No EWMH window manager (WSLg's XWayland, say) legitimately answers `None`.
        let _ = foreground_rect();
    }

    fn extents_bytes(left: u32, right: u32, top: u32, bottom: u32) -> Vec<u8> {
        [left, right, top, bottom]
            .into_iter()
            .flat_map(u32::to_ne_bytes)
            .collect()
    }

    #[test]
    fn frame_extents_read_the_four_cardinal_words() {
        let bytes = extents_bytes(1, 2, 30, 4);
        assert_eq!(
            frame_extents_from_property(&bytes),
            FrameExtents {
                left: 1,
                right: 2,
                top: 30,
                bottom: 4,
            }
        );
        // Missing or truncated properties mean the window manager publishes no frame.
        assert_eq!(frame_extents_from_property(&[]), FrameExtents::default());
        assert_eq!(
            frame_extents_from_property(&bytes[..12]),
            FrameExtents::default()
        );
        let mut long = bytes.clone();
        long.extend_from_slice(&7u32.to_ne_bytes());
        assert_eq!(
            frame_extents_from_property(&long),
            FrameExtents {
                left: 1,
                right: 2,
                top: 30,
                bottom: 4,
            }
        );
    }

    #[test]
    fn framed_rect_adds_the_frame_to_the_client_box() {
        let extents = FrameExtents {
            left: 1,
            right: 1,
            top: 32,
            bottom: 2,
        };
        assert_eq!(
            framed_rect(100, 50, 800, 600, extents),
            Some(rect(99, 18, 802, 634))
        );
        // Without published extents the client geometry is the whole box.
        assert_eq!(
            framed_rect(-10, 20, 400, 300, FrameExtents::default()),
            Some(rect(-10, 20, 400, 300))
        );
        // Zero-sized boxes and boxes whose frame no longer fits are rejected.
        assert_eq!(framed_rect(0, 0, 0, 0, FrameExtents::default()), None);
        assert_eq!(framed_rect(0, 0, 0, 100, FrameExtents::default()), None);
        assert_eq!(framed_rect(0, 0, 100, 0, FrameExtents::default()), None);
        let wide = FrameExtents {
            left: 1,
            right: 0,
            top: 0,
            bottom: 0,
        };
        assert_eq!(framed_rect(0, 0, u32::MAX, 100, wide), None);
        assert_eq!(
            framed_rect(
                0,
                0,
                100,
                100,
                FrameExtents {
                    left: u32::MAX,
                    right: 1,
                    top: 0,
                    bottom: 0,
                }
            ),
            None
        );
        assert_eq!(
            framed_rect(
                0,
                0,
                100,
                100,
                FrameExtents {
                    left: 0,
                    right: 0,
                    top: u32::MAX,
                    bottom: 0,
                }
            ),
            None
        );
    }

    #[test]
    fn active_window_property_is_a_nonzero_window_id() {
        assert_eq!(
            window_from_property(&0x1234_5678u32.to_ne_bytes()),
            Some(0x1234_5678)
        );
        assert_eq!(window_from_property(&0u32.to_ne_bytes()), None);
        assert_eq!(window_from_property(&[]), None);
        assert_eq!(window_from_property(&[1, 2, 3]), None);
    }

    #[test]
    fn schemes_are_trimmed_and_must_be_bare_names() {
        assert_eq!(normalize_scheme("t3code").as_deref(), Some("t3code"));
        assert_eq!(normalize_scheme("  t3code:// ").as_deref(), Some("t3code"));
        assert_eq!(normalize_scheme("t3code/").as_deref(), Some("t3code"));
        assert_eq!(
            normalize_scheme("t3-code.v2+x").as_deref(),
            Some("t3-code.v2+x")
        );
        assert_eq!(normalize_scheme(""), None);
        assert_eq!(normalize_scheme("   "), None);
        assert_eq!(normalize_scheme("t3 code"), None);
        assert_eq!(normalize_scheme("t3/code"), None);
        assert_eq!(normalize_scheme("t3\\code"), None);
        assert_eq!(normalize_scheme("t3code:thread"), None);
        assert_eq!(normalize_scheme("https://example.com"), None);
        assert_eq!(normalize_scheme("://"), None);
        assert_eq!(normalize_scheme("9code"), None);
    }

    #[test]
    fn blank_or_invalid_hand_offs_fail_before_spawning() {
        assert_eq!(open_url("").unwrap_err(), "no URL to open");
        assert_eq!(open_url("   ").unwrap_err(), "no URL to open");
        assert_eq!(
            open_protocol_app("t3 code").unwrap_err(),
            "not a valid URL scheme: t3 code"
        );
    }
}
