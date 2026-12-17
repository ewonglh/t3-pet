//! Linux X11 platform glue: displays, pointer position and mouse-button state.
//!
//! The three queries share one lazily opened `x11rb` connection to the X server that `$DISPLAY`
//! names (XWayland on a Wayland session), cached process-wide so the cursor thread's 60 Hz poll
//! does not reconnect on every sample. A connection-level failure drops the cached connection and
//! retries once; with no reachable X server (a pure Wayland session, say) the queries answer
//! empty, `None` and `false` honestly.
//!
//! This is the first X11 slice. The tray, previews, foreground tracking, opening links, the theme
//! and motion settings, the cipher and `lend_foreground` / `reassert_topmost` stay on `stub`
//! until their own slices land.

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
    }
}
