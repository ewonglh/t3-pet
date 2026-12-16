//! macOS platform glue: displays, pointer, appearance and opening links.
//!
//! CoreGraphics answers the pointer and mouse-button queries from any thread; AppKit and
//! Foundation answer the screen layout, the appearance defaults and the URL hand-off. AppKit is
//! main-thread only, so the screen layout is read on the main thread into a process-wide cache
//! that the cursor thread reads without waiting on the main queue. The rare AppKit queries run on
//! the main queue with a short bounded wait.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSScreen, NSWorkspace};
use objc2_core_graphics::{
    CGDisplayBounds, CGEvent, CGEventSource, CGEventSourceStateID, CGMouseButton,
};
use objc2_foundation::{NSString, NSURL, NSUserDefaults};
use t3pet_core::DisplayRect;

/// One display, in the same shape the Windows version reports.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonitorInfo {
    /// The `CGDirectDisplayID` of the display.
    pub id: isize,
    /// The whole display, in top-down physical desktop pixels.
    pub bounds: DisplayRect,
    /// The part the shell leaves to apps, in top-down physical desktop pixels.
    pub work_area: DisplayRect,
    /// 1.0 at standard resolution, 2.0 on a Retina display, and so on.
    pub scale: f64,
}

/// One screen's raw geometry, cached so background threads can answer without AppKit.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CachedScreen {
    /// The `CGDirectDisplayID` of the screen.
    id: u32,
    /// `CGDisplayBounds`: the whole screen in top-down global points.
    bounds: [f64; 4],
    /// `NSScreen.visibleFrame`: the usable area in bottom-up global points.
    visible_frame: [f64; 4],
    /// The backing scale factor, already passed through `valid_scale`.
    scale: f64,
}

/// Every screen's raw geometry, plus the primary screen's height in points, in AppKit's order.
#[derive(Clone, Debug, PartialEq)]
struct ScreenSnapshot {
    primary_height: f64,
    screens: Vec<CachedScreen>,
}

/// The latest snapshot read from AppKit, or `None` until the main thread seeds it.
static SCREEN_CACHE: Mutex<Option<ScreenSnapshot>> = Mutex::new(None);

/// Set while an asynchronous screen refresh is already queued on the main queue.
static REFRESH_PENDING: AtomicBool = AtomicBool::new(false);

/// Longest a background caller waits for the main thread to answer an AppKit query.
const MAIN_THREAD_WAIT: Duration = Duration::from_millis(100);

/// Every connected display, in AppKit's order.
///
/// `DisplayRect::id` is the monitor's index in this list, which is what `t3pet_core::physics`
/// uses to name a display; `MonitorInfo::id` is the `CGDirectDisplayID` a window is placed
/// against.
///
/// On the main thread the screens are read fresh and the cache is replaced. Background threads
/// answer from the cache immediately — never waiting on the main queue, which may have stopped
/// draining during shutdown — and queue an asynchronous refresh for a later poll.
pub fn monitors() -> Vec<MonitorInfo> {
    let snapshot = match MainThreadMarker::new() {
        Some(mtm) => refresh_screen_cache(mtm),
        None => {
            schedule_screen_refresh();
            cached_screen_snapshot()
        }
    };
    let Some(snapshot) = snapshot else {
        return Vec::new();
    };
    monitors_from_snapshot(&snapshot)
}

/// Where the pointer is, in top-down physical desktop pixels.
pub fn cursor_pos() -> Option<(i32, i32)> {
    let event = CGEvent::new(None)?;
    let point = CGEvent::location(Some(&event));
    let point = (point.x, point.y);
    Some(cursor_point_to_physical(point, cached_cursor_scale(point)))
}

/// Whether any mouse button is held right now.
///
/// The overlay's own window only sees presses that land on it, so this is how a click in another
/// app (which should close the menu) is noticed.
pub fn mouse_buttons_down() -> bool {
    let state = CGEventSourceStateID::CombinedSessionState;
    let down = |button| CGEventSource::button_state(state, button);
    down(CGMouseButton::Left) || down(CGMouseButton::Right) || down(CGMouseButton::Center)
}

/// Whether apps are drawn dark: `AppleInterfaceStyle` is `Dark` while dark mode is on.
pub fn system_uses_dark_theme() -> bool {
    on_main_thread(|_| {
        let defaults = NSUserDefaults::standardUserDefaults();
        let key = NSString::from_str("AppleInterfaceStyle");
        defaults
            .stringForKey(&key)
            .is_some_and(|style| style.to_string().eq_ignore_ascii_case("dark"))
    })
    .unwrap_or(false)
}

/// Whether the system asks for reduced motion; a failed read animates, the macOS default.
pub fn system_reduced_motion() -> bool {
    on_main_thread(|_| NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion())
        .unwrap_or(false)
}

/// Opens a URL through the workspace, the same hand-off a click in Safari would make.
pub fn open_url(url: &str) -> Result<(), String> {
    // A blank target is not a link; the workspace would have nothing to open.
    if url.trim().is_empty() {
        return Err("no URL to open".to_owned());
    }
    let url = url.to_owned();
    on_main_thread(move |_| {
        let Some(ns_url) = NSURL::URLWithString(&NSString::from_str(&url)) else {
            return Err(format!("not a valid URL: {url}"));
        };
        if NSWorkspace::sharedWorkspace().openURL(&ns_url) {
            Ok(())
        } else {
            Err(format!("NSWorkspace could not open {url}"))
        }
    })
    .unwrap_or_else(|| Err("the main thread is unavailable".to_owned()))
}

/// Runs `work` on the AppKit main thread and returns its answer.
///
/// The workspace and appearance defaults belong to the main thread, but the pet may call in from
/// its cursor thread. When this is already the main thread the work runs directly. Otherwise it
/// is queued asynchronously and the caller waits only a short, bounded time: the main queue may
/// have stopped draining during shutdown, and a background caller must not block forever on it.
fn on_main_thread<R: Send + 'static>(
    work: impl FnOnce(MainThreadMarker) -> R + Send + 'static,
) -> Option<R> {
    if let Some(mtm) = MainThreadMarker::new() {
        return Some(work(mtm));
    }
    let (sender, receiver) = mpsc::channel();
    DispatchQueue::main().exec_async(move || {
        if let Some(mtm) = MainThreadMarker::new() {
            let _ = sender.send(work(mtm));
        }
    });
    receiver.recv_timeout(MAIN_THREAD_WAIT).ok()
}

/// Reads every screen from AppKit and CoreGraphics. Must be called on the main thread.
fn read_screen_snapshot(mtm: MainThreadMarker) -> Option<ScreenSnapshot> {
    let screens = NSScreen::screens(mtm);
    let primary_height = screens.iter().next()?.frame().size.height;
    let cached = screens
        .iter()
        .map(|screen| {
            let id = screen.CGDirectDisplayID();
            let bounds = CGDisplayBounds(id);
            let visible = screen.visibleFrame();
            CachedScreen {
                id,
                bounds: [
                    bounds.origin.x,
                    bounds.origin.y,
                    bounds.size.width,
                    bounds.size.height,
                ],
                visible_frame: [
                    visible.origin.x,
                    visible.origin.y,
                    visible.size.width,
                    visible.size.height,
                ],
                scale: valid_scale(screen.backingScaleFactor()),
            }
        })
        .collect();
    Some(ScreenSnapshot {
        primary_height,
        screens: cached,
    })
}

/// Re-reads the screens on the main thread, replaces the cache and returns the fresh snapshot.
fn refresh_screen_cache(mtm: MainThreadMarker) -> Option<ScreenSnapshot> {
    let snapshot = read_screen_snapshot(mtm);
    if let Ok(mut guard) = SCREEN_CACHE.lock() {
        *guard = snapshot.clone();
    }
    snapshot
}

/// The latest cached screen snapshot, read without touching the main thread.
fn cached_screen_snapshot() -> Option<ScreenSnapshot> {
    SCREEN_CACHE.lock().ok().and_then(|guard| guard.clone())
}

/// Queues one asynchronous screen refresh on the main queue, unless one is already queued.
fn schedule_screen_refresh() {
    if REFRESH_PENDING.swap(true, Ordering::AcqRel) {
        return;
    }
    DispatchQueue::main().exec_async(|| {
        REFRESH_PENDING.store(false, Ordering::Release);
        if let Some(mtm) = MainThreadMarker::new() {
            let _ = refresh_screen_cache(mtm);
        }
    });
}

/// The cached screen geometry as `MonitorInfo`s, in AppKit's order.
fn monitors_from_snapshot(snapshot: &ScreenSnapshot) -> Vec<MonitorInfo> {
    snapshot
        .screens
        .iter()
        .enumerate()
        .map(|(index, screen)| {
            let id = index as u32;
            MonitorInfo {
                id: screen.id as isize,
                bounds: point_rect_to_physical(id, screen.bounds, screen.scale),
                work_area: visible_frame_to_work_area(
                    id,
                    snapshot.primary_height,
                    screen.visible_frame,
                    screen.scale,
                ),
                scale: screen.scale,
            }
        })
        .collect()
}

/// The backing scale of the screen under a top-down global point, read from the cache.
///
/// Falls back to 1.0 when the cache is empty or no screen contains the point. Never touches the
/// main queue.
fn cached_cursor_scale(point: (f64, f64)) -> f64 {
    match cached_screen_snapshot() {
        Some(snapshot) => screen_scale_at(point, &snapshot.screens),
        None => 1.0,
    }
}

/// The scale of the cached screen whose top-down point bounds contain `point`, or 1.0.
fn screen_scale_at(point: (f64, f64), screens: &[CachedScreen]) -> f64 {
    screens
        .iter()
        .find(|screen| {
            let [x, y, width, height] = screen.bounds;
            point.0 >= x && point.0 < x + width && point.1 >= y && point.1 < y + height
        })
        .map_or(1.0, |screen| valid_scale(screen.scale))
}

/// A backing scale factor is usable only when finite and positive; anything else is 1:1.
fn valid_scale(scale: f64) -> f64 {
    if scale > 0.0 && scale.is_finite() {
        scale
    } else {
        1.0
    }
}

/// A CoreGraphics display rectangle in top-down points, scaled to physical pixels.
fn point_rect_to_physical(id: u32, rect: [f64; 4], scale: f64) -> DisplayRect {
    let scale = valid_scale(scale);
    let [x, y, width, height] = rect;
    DisplayRect::new(
        id,
        (x * scale).round() as i32 as f32,
        (y * scale).round() as i32 as f32,
        (width * scale).round().max(0.0) as u32 as f32,
        (height * scale).round().max(0.0) as u32 as f32,
    )
}

/// Converts an AppKit bottom-up `NSScreen.visibleFrame` rectangle (global points, relative to
/// the primary screen's bottom-left with height `primary_height`) into top-down physical desktop
/// pixels, matching Rune's `macos_visible_frame_to_work_area`.
fn visible_frame_to_work_area(
    id: u32,
    primary_height: f64,
    visible_frame: [f64; 4],
    scale: f64,
) -> DisplayRect {
    let scale = valid_scale(scale);
    let [x, y, raw_width, raw_height] = visible_frame;
    let (width, height) = (raw_width.max(0.0), raw_height.max(0.0));
    let top_y = primary_height - y - height;
    DisplayRect::new(
        id,
        (x * scale).round() as i32 as f32,
        (top_y * scale).round() as i32 as f32,
        (width * scale).round() as u32 as f32,
        (height * scale).round() as u32 as f32,
    )
}

/// A top-down global point in display points converted to physical pixels.
fn cursor_point_to_physical(point: (f64, f64), scale: f64) -> (i32, i32) {
    let scale = valid_scale(scale);
    (
        (point.0 * scale).round() as i32,
        (point.1 * scale).round() as i32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cached_screen(
        id: u32,
        bounds: [f64; 4],
        visible_frame: [f64; 4],
        scale: f64,
    ) -> CachedScreen {
        CachedScreen {
            id,
            bounds,
            visible_frame,
            scale,
        }
    }

    #[test]
    fn display_bounds_scale_points_to_physical_pixels() {
        // A Retina display at 2x: CGDisplayBounds is in points, the pet wants pixels.
        assert_eq!(
            point_rect_to_physical(0, [0.0, 0.0, 1512.0, 982.0], 2.0),
            DisplayRect::new(0, 0.0, 0.0, 3024.0, 1964.0)
        );
        // A secondary display left of the primary keeps its negative origin.
        assert_eq!(
            point_rect_to_physical(1, [-1920.0, -98.0, 1920.0, 1080.0], 1.0),
            DisplayRect::new(1, -1920.0, -98.0, 1920.0, 1080.0)
        );
        // Invalid scales fall back to 1:1.
        assert_eq!(
            point_rect_to_physical(2, [16.0, 32.0, 800.0, 600.0], 0.0),
            DisplayRect::new(2, 16.0, 32.0, 800.0, 600.0)
        );
        assert_eq!(
            point_rect_to_physical(2, [16.0, 32.0, 800.0, 600.0], f64::NAN),
            DisplayRect::new(2, 16.0, 32.0, 800.0, 600.0)
        );
    }

    #[test]
    fn visible_frame_converts_bottom_up_points_to_top_down_physical_pixels() {
        // Primary 1512x982 pt display at 2x scale: 38 pt menu bar at top, 70 pt Dock at bottom.
        // AppKit bottom-up visibleFrame = [0, 70, 1512, 874] -> top-down [0, 38, 1512, 874] pt.
        assert_eq!(
            visible_frame_to_work_area(0, 982.0, [0.0, 70.0, 1512.0, 874.0], 2.0),
            DisplayRect::new(0, 0.0, 76.0, 3024.0, 1748.0)
        );
        // Secondary 1920x1080 pt display to the left at 1x, top-aligned with primary.
        assert_eq!(
            visible_frame_to_work_area(1, 982.0, [-1920.0, -98.0, 1920.0, 1055.0], 1.0),
            DisplayRect::new(1, -1920.0, 25.0, 1920.0, 1055.0)
        );
        // Secondary 2560x1440 pt display above primary at 2x scale.
        assert_eq!(
            visible_frame_to_work_area(2, 982.0, [0.0, 982.0, 2560.0, 1415.0], 2.0),
            DisplayRect::new(2, 0.0, -2830.0, 5120.0, 2830.0)
        );
        // Left-pinned Dock and invalid or negative scales fall back to 1.0.
        assert_eq!(
            visible_frame_to_work_area(0, 982.0, [64.0, 0.0, 1448.0, 944.0], 0.0),
            DisplayRect::new(0, 64.0, 38.0, 1448.0, 944.0)
        );
        assert_eq!(
            visible_frame_to_work_area(0, 982.0, [0.0, 0.0, -10.0, -5.0], 2.0),
            DisplayRect::new(0, 0.0, 1964.0, 0.0, 0.0)
        );
    }

    #[test]
    fn cursor_points_scale_by_their_screen_scale() {
        assert_eq!(cursor_point_to_physical((100.5, 40.0), 2.0), (201, 80));
        assert_eq!(cursor_point_to_physical((-30.0, 12.0), 1.0), (-30, 12));
        assert_eq!(cursor_point_to_physical((10.0, 20.0), -1.0), (10, 20));
        assert_eq!(
            cursor_point_to_physical((10.0, 20.0), f64::INFINITY),
            (10, 20)
        );
    }

    #[test]
    fn cursor_scale_uses_cached_top_down_screen_bounds() {
        // Top-down CG point bounds: the primary at 2x, a screen above it, and one to its left.
        let screens = [
            cached_screen(
                1,
                [0.0, 0.0, 1512.0, 982.0],
                [0.0, 70.0, 1512.0, 874.0],
                2.0,
            ),
            cached_screen(
                2,
                [0.0, -1415.0, 2560.0, 1415.0],
                [0.0, 982.0, 2560.0, 1415.0],
                1.0,
            ),
            cached_screen(
                3,
                [-1920.0, -98.0, 1920.0, 1080.0],
                [-1920.0, -98.0, 1920.0, 1055.0],
                1.5,
            ),
        ];

        assert_eq!(screen_scale_at((100.0, 100.0), &screens), 2.0);
        assert_eq!(screen_scale_at((1511.0, 981.0), &screens), 2.0);
        assert_eq!(screen_scale_at((100.0, -1.0), &screens), 1.0);
        assert_eq!(screen_scale_at((100.0, -1415.0), &screens), 1.0);
        assert_eq!(screen_scale_at((-30.0, 0.0), &screens), 1.5);
        // Off every screen, and with an empty cache, the scale falls back to 1:1.
        assert_eq!(screen_scale_at((4000.0, 4000.0), &screens), 1.0);
        assert_eq!(screen_scale_at((10.0, 10.0), &[]), 1.0);
    }

    #[test]
    fn cached_snapshot_converts_to_monitor_info() {
        let snapshot = ScreenSnapshot {
            primary_height: 982.0,
            screens: vec![
                cached_screen(
                    1,
                    [0.0, 0.0, 1512.0, 982.0],
                    [0.0, 70.0, 1512.0, 874.0],
                    2.0,
                ),
                cached_screen(
                    2,
                    [-1920.0, -98.0, 1920.0, 1080.0],
                    [-1920.0, -98.0, 1920.0, 1055.0],
                    1.0,
                ),
            ],
        };
        assert_eq!(
            monitors_from_snapshot(&snapshot),
            vec![
                MonitorInfo {
                    id: 1,
                    bounds: DisplayRect::new(0, 0.0, 0.0, 3024.0, 1964.0),
                    work_area: DisplayRect::new(0, 0.0, 76.0, 3024.0, 1748.0),
                    scale: 2.0,
                },
                MonitorInfo {
                    id: 2,
                    bounds: DisplayRect::new(1, -1920.0, -98.0, 1920.0, 1080.0),
                    work_area: DisplayRect::new(1, -1920.0, 25.0, 1920.0, 1055.0),
                    scale: 1.0,
                },
            ]
        );
    }
}
