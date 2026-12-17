//! macOS platform glue: displays, pointer, appearance, opening links and the Keychain.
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
use image::RgbaImage;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSScreen, NSWorkspace, NSWorkspaceOpenConfiguration};
use objc2_core_foundation::{CFDictionary, CFNumber, CFString, CFType, CGRect};
use objc2_core_graphics::{
    CGDisplayBounds, CGEvent, CGEventSource, CGEventSourceStateID, CGMouseButton,
    CGRectMakeWithDictionaryRepresentation, CGWindowListCopyWindowInfo, CGWindowListOption,
    kCGNullWindowID, kCGWindowBounds, kCGWindowLayer, kCGWindowOwnerPID,
};
use objc2_foundation::{NSString, NSURL, NSUserDefaults};
use security_framework::base::Error;
use security_framework::passwords::{
    PasswordOptions, delete_generic_password_options, generic_password,
    set_generic_password_options,
};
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

/// The box of the window in front, in physical pixels, for "follow the active window".
///
/// AppKit names the frontmost application on the main thread; Core Graphics then lists the
/// on-screen windows front to back, and the first standard-layer window owned by that
/// application is the one the user sees. Windows with empty bounds are skipped.
pub fn foreground_rect() -> Option<DisplayRect> {
    let pid = on_main_thread(|_| {
        NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .map(|application| i64::from(application.processIdentifier()))
    })??;
    let windows = CGWindowListCopyWindowInfo(
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements,
        kCGNullWindowID,
    )?;
    let screens = cached_screen_snapshot().map(|snapshot| snapshot.screens);
    // SAFETY: Core Graphics defines these window dictionary keys for the life of the process.
    let (owner_key, layer_key, bounds_key) =
        unsafe { (kCGWindowOwnerPID, kCGWindowLayer, kCGWindowBounds) };
    for index in 0..windows.count() {
        // SAFETY: `index` is within the copied list, which is immutable while `windows` is held.
        let entry = unsafe { windows.value_at_index(index) };
        // SAFETY: Core Graphics documents every window-list entry as a CFDictionary.
        let Some(dict) = (unsafe { entry.cast::<CFType>().as_ref() })
            .and_then(CFType::downcast_ref::<CFDictionary>)
        else {
            continue;
        };
        if dict_i64(dict, owner_key) != Some(pid) || dict_i64(dict, layer_key) != Some(0) {
            continue;
        }
        let Some(bounds) =
            dict_value(dict, bounds_key).and_then(CFType::downcast_ref::<CFDictionary>)
        else {
            continue;
        };
        let mut rect = CGRect::ZERO;
        // SAFETY: `bounds` is the window's own bounds dictionary and `rect` is a live local.
        if !unsafe { CGRectMakeWithDictionaryRepresentation(Some(bounds), &mut rect) } {
            continue;
        }
        let bounds = [
            rect.origin.x,
            rect.origin.y,
            rect.size.width,
            rect.size.height,
        ];
        let centre = (bounds[0] + bounds[2] / 2.0, bounds[1] + bounds[3] / 2.0);
        let scale = screens
            .as_deref()
            .map_or(1.0, |screens| screen_scale_at(centre, screens));
        let Some(foreground) = window_bounds_to_physical(bounds, scale) else {
            continue;
        };
        return Some(foreground);
    }
    None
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

/// Starts the app registered for `<scheme>://` with no arguments, so a running copy reveals
/// itself instead of navigating (the tray's "Open T3 Code", matching `openApp()`).
pub fn open_protocol_app(scheme: &str) -> Result<(), String> {
    let scheme = normalize_scheme(scheme)
        .ok_or_else(|| format!("not a valid URL scheme: {}", scheme.trim()))?;
    let url = format!("{scheme}://");
    on_main_thread(move |_| {
        let Some(ns_url) = NSURL::URLWithString(&NSString::from_str(&url)) else {
            return Err(format!("not a valid URL: {url}"));
        };
        let workspace = NSWorkspace::sharedWorkspace();
        let Some(app_url) = workspace.URLForApplicationToOpenURL(&ns_url) else {
            return Err(format!("no program is registered for {scheme}://"));
        };
        let configuration = NSWorkspaceOpenConfiguration::configuration();
        configuration.setActivates(true);
        workspace.openApplicationAtURL_configuration_completionHandler(
            &app_url,
            &configuration,
            None,
        );
        Ok(())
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

/// Reads one entry of a Core Graphics window dictionary as a borrowed Core Foundation value.
fn dict_value<'a>(dict: &'a CFDictionary, key: &CFString) -> Option<&'a CFType> {
    let key: *const CFString = key;
    // SAFETY: the copied window list and its dictionaries are immutable while borrowed, and
    // `key` is a valid CFString.
    let value = unsafe { dict.value(key.cast()) };
    if value.is_null() {
        return None;
    }
    // SAFETY: Core Graphics window dictionaries hold only Core Foundation objects, and the value
    // stays alive as long as the dictionary.
    Some(unsafe { &*value.cast::<CFType>() })
}

/// Reads an integer entry of a Core Graphics window dictionary.
fn dict_i64(dict: &CFDictionary, key: &CFString) -> Option<i64> {
    dict_value(dict, key)?
        .downcast_ref::<CFNumber>()
        .and_then(CFNumber::as_i64)
}

/// Converts Core Graphics window bounds in top-down global points to top-down physical pixels.
///
/// Returns `None` unless every coordinate is finite and the window has a positive size.
fn window_bounds_to_physical(bounds: [f64; 4], scale: f64) -> Option<DisplayRect> {
    let [x, y, width, height] = bounds;
    if ![x, y, width, height].into_iter().all(f64::is_finite) || width <= 0.0 || height <= 0.0 {
        return None;
    }
    let scale = valid_scale(scale);
    let px = (x * scale).round() as i32;
    let py = (y * scale).round() as i32;
    let pw = (width * scale).round().max(1.0) as u32;
    let ph = (height * scale).round().max(1.0) as u32;
    Some(DisplayRect::new(
        0, px as f32, py as f32, pw as f32, ph as f32,
    ))
}

/// A bare URL scheme after trimming whitespace and the trailing `://` or `/` URL punctuation.
///
/// Returns `None` for an empty string or anything that is not an RFC 3986 scheme name, so a
/// stray path or argument can never reach Launch Services.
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

/// The frame the tray icon is cut from: frame (0, 0) of a Petdex sheet, which is the idle row.
const FRAME_W: u32 = 192;
const FRAME_H: u32 = 208;
/// A pixel this faint is not painted, as in `src/shared/icon-crop.js`.
const ALPHA_MIN: u8 = 16;
/// The air left around the character, as a fraction of the icon's width.
const MARGIN: f32 = 0.05;
/// The tray icon's size in physical pixels (32 covers the 2x representation of a 16 pt icon).
const ICON_PX: u32 = 32;

/// The 32×32 RGBA tray icon for a pet sheet: frame (0, 0), cropped to the painted pixels with
/// a small margin and scaled to 32×32, the same crop the Windows tray makes in
/// `tray_icon_from_sheet`.
pub fn tray_icon_rgba(sheet: &[u8]) -> Result<(Vec<u8>, u32, u32), String> {
    let sheet = image::load_from_memory(sheet)
        .map_err(|err| format!("could not read the pet sheet: {err}"))?
        .to_rgba8();
    Ok(icon_rgba(&sheet))
}

/// The 32×32 RGBA icon from the sheet's first frame, kept separate from Rune's `TrayIcon` so it
/// can be checked without a desktop.
fn icon_rgba(sheet: &RgbaImage) -> (Vec<u8>, u32, u32) {
    let frame = image::imageops::crop_imm(
        sheet,
        0,
        0,
        FRAME_W.min(sheet.width()),
        FRAME_H.min(sheet.height()),
    )
    .to_image();
    let (x, y, size) = icon_square(frame.as_raw(), frame.width(), frame.height());
    let square = image::imageops::crop_imm(&frame, x, y, size, size).to_image();
    let icon = image::imageops::resize(
        &square,
        ICON_PX,
        ICON_PX,
        image::imageops::FilterType::Lanczos3,
    );
    (icon.into_raw(), ICON_PX, ICON_PX)
}

/// The square to cut: centred on the painted pixels, big enough that they leave `MARGIN` on every
/// side, and never larger than the frame.
fn icon_square(rgba: &[u8], width: u32, height: u32) -> (u32, u32, u32) {
    let mut left = width;
    let mut right = 0;
    let mut top = height;
    let mut bottom = 0;
    for y in 0..height {
        for x in 0..width {
            let alpha = rgba[((y * width + x) * 4 + 3) as usize];
            if alpha < ALPHA_MIN {
                continue;
            }
            left = left.min(x);
            right = right.max(x + 1);
            top = top.min(y);
            bottom = bottom.max(y + 1);
        }
    }
    if right <= left || bottom <= top {
        // Nothing painted: the whole frame, so the icon is still something.
        let size = width.min(height);
        return (0, 0, size);
    }
    let painted = (right - left).max(bottom - top) as f32;
    let size = (painted / (1.0 - 2.0 * MARGIN))
        .ceil()
        .max(1.0)
        .min(width.min(height) as f32) as u32;
    let centre_x = (left + right) as f32 / 2.0;
    let centre_y = (top + bottom) as f32 / 2.0;
    let x = (centre_x - size as f32 / 2.0)
        .round()
        .clamp(0.0, (width - size) as f32);
    let y = (centre_y - size as f32 / 2.0)
        .round()
        .clamp(0.0, (height - size) as f32);
    (x as u32, y as u32, size)
}

/// The Keychain service the pairing token is filed under: this app's bundle identifier.
const KEYCHAIN_SERVICE: &str = "dev.t3.pet";
/// The Keychain account the pairing token is filed under.
const KEYCHAIN_ACCOUNT: &str = "pairing-token";
/// What [`protect_data`] writes to `t3-token.bin`. The token itself lives in the Keychain, so
/// the file holds only this marker; any other bytes are foreign and are left untouched.
const KEYCHAIN_MARKER: &[u8] = b"t3pet-keychain-v1";
/// `errSecItemNotFound` from the Security framework: no item matches the query.
const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;

/// The generic-password query naming one Keychain item. The item stays local to this Mac
/// (`kSecAttrSynchronizable = false`) and is never synced to the iCloud Keychain.
fn keychain_options(service: &str, account: &str) -> PasswordOptions {
    let mut options = PasswordOptions::new_generic_password(service, account);
    options.set_access_synchronized(Some(false));
    options
}

/// Saves bytes in the login Keychain under `service`/`account`, replacing any existing item.
fn keychain_save(service: &str, account: &str, plain: &[u8]) -> Result<(), Error> {
    set_generic_password_options(plain, keychain_options(service, account))
}

/// Reads the bytes saved under `service`/`account`. A missing item fails with
/// `errSecItemNotFound`.
fn keychain_load(service: &str, account: &str) -> Result<Vec<u8>, Error> {
    generic_password(keychain_options(service, account))
}

/// Deletes the item under `service`/`account`; a missing item is not an error.
fn keychain_delete(service: &str, account: &str) -> Result<(), Error> {
    match delete_generic_password_options(keychain_options(service, account)) {
        Err(error) if error.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(()),
        other => other,
    }
}

/// Whether `sealed` is the exact marker [`protect_data`] writes.
fn is_keychain_marker(sealed: &[u8]) -> bool {
    sealed == KEYCHAIN_MARKER
}

/// Saves `plain` in this user's login Keychain and returns the marker the token file holds.
///
/// The pairing token never reaches the disk in plaintext: `t3-token.bin` gets only the marker,
/// and the Keychain encrypts the item at rest for this account.
pub fn protect_data(plain: &[u8]) -> Result<Vec<u8>, String> {
    keychain_save(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT, plain)
        .map_err(|error| format!("could not save the pairing token in the Keychain: {error}"))?;
    Ok(KEYCHAIN_MARKER.to_vec())
}

/// Opens a marker written by [`protect_data`] by reading the Keychain item.
///
/// Only the exact marker is accepted: a token file from another reader or format (for example a
/// DPAPI blob) is rejected, so it stays untouched while the app treats the token as absent.
pub fn unprotect_data(sealed: &[u8]) -> Result<Vec<u8>, String> {
    if !is_keychain_marker(sealed) {
        return Err("the saved token file is not a macOS Keychain marker".to_owned());
    }
    keychain_load(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT)
        .map_err(|error| format!("could not read the pairing token from the Keychain: {error}"))
}

/// Removes this app's pairing-token item from the login Keychain; a missing item is already
/// forgotten.
fn forget_keychain_item() -> Result<(), String> {
    keychain_delete(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT)
        .map_err(|error| format!("could not remove the pairing token from the Keychain: {error}"))
}

/// The token store cipher. Named `DpapiCipher` because the app imports that name on every
/// platform; on macOS it is Keychain-backed, not DPAPI.
#[derive(Clone, Copy, Debug, Default)]
pub struct DpapiCipher;

impl t3pet_core::Cipher for DpapiCipher {
    /// Saves the token in the Keychain and returns the marker that goes to the token file.
    fn encrypt(&self, plain: &[u8]) -> Result<Vec<u8>, String> {
        protect_data(plain)
    }

    /// Reads the token from the Keychain when the token file holds the marker.
    fn decrypt(&self, sealed: &[u8]) -> Result<Vec<u8>, String> {
        unprotect_data(sealed)
    }

    /// Deletes the Keychain item; a missing item counts as already forgotten.
    fn forget(&self) -> Result<(), String> {
        forget_keychain_item()
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use image::Rgba;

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

    #[test]
    fn window_bounds_convert_to_top_down_physical_pixels() {
        assert_eq!(
            window_bounds_to_physical([100.0, 50.0, 800.0, 600.0], 2.0),
            Some(DisplayRect::new(0, 200.0, 100.0, 1600.0, 1200.0))
        );
        // A window on a screen left of the primary keeps its negative origin.
        assert_eq!(
            window_bounds_to_physical([-1500.0, 30.0, 400.0, 300.0], 1.0),
            Some(DisplayRect::new(0, -1500.0, 30.0, 400.0, 300.0))
        );
        // A window smaller than one pixel still covers a positive pixel.
        assert_eq!(
            window_bounds_to_physical([10.0, 20.0, 0.25, 0.25], 1.0),
            Some(DisplayRect::new(0, 10.0, 20.0, 1.0, 1.0))
        );
        // Empty and non-finite bounds cannot name a window.
        assert_eq!(window_bounds_to_physical([0.0, 0.0, 0.0, 100.0], 1.0), None);
        assert_eq!(
            window_bounds_to_physical([0.0, 0.0, 100.0, -1.0], 1.0),
            None
        );
        assert_eq!(
            window_bounds_to_physical([f64::NAN, 0.0, 100.0, 40.0], 1.0),
            None
        );
        // Invalid scales fall back to 1:1.
        assert_eq!(
            window_bounds_to_physical([16.0, 32.0, 80.0, 60.0], 0.0),
            Some(DisplayRect::new(0, 16.0, 32.0, 80.0, 60.0))
        );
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
        assert_eq!(normalize_scheme("://"), None);
    }

    #[test]
    fn a_pet_sheet_becomes_a_32_pixel_square_icon() {
        let sheet =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/pets/pip/spritesheet.png");
        let bytes = std::fs::read(&sheet).expect("Pip's spritesheet is part of the repo");
        let (rgba, width, height) =
            tray_icon_rgba(&bytes).expect("Pip's spritesheet makes an icon");
        assert_eq!((width, height), (ICON_PX, ICON_PX));
        assert_eq!(rgba.len(), (ICON_PX * ICON_PX * 4) as usize);
        // Pip is drawn: some pixel in the icon is painted. Alpha is every fourth byte.
        assert!(
            rgba.iter()
                .skip(3)
                .step_by(4)
                .any(|alpha| *alpha >= ALPHA_MIN)
        );
    }

    #[test]
    fn a_blank_frame_falls_back_to_the_whole_frame() {
        let blank = RgbaImage::from_pixel(FRAME_W, FRAME_H, Rgba([0, 0, 0, 0]));
        assert_eq!(
            icon_square(blank.as_raw(), FRAME_W, FRAME_H),
            (0, 0, FRAME_W.min(FRAME_H))
        );
    }

    #[test]
    fn a_small_painted_subject_is_centred_with_a_margin() {
        let mut frame = RgbaImage::from_pixel(FRAME_W, FRAME_H, Rgba([0, 0, 0, 0]));
        for y in 100..110 {
            for x in 90..100 {
                frame.put_pixel(x, y, Rgba([255, 0, 0, 255]));
            }
        }
        let (x, y, size) = icon_square(frame.as_raw(), FRAME_W, FRAME_H);
        // 10 painted pixels need 10 / 0.9 = 12, and the square is centred on them.
        assert_eq!(size, 12);
        assert!(x <= 90 && x + size >= 100);
        assert!(y <= 100 && y + size >= 110);
    }

    #[test]
    fn only_the_exact_keychain_marker_is_accepted() {
        assert!(is_keychain_marker(KEYCHAIN_MARKER));
        assert!(!is_keychain_marker(b""));
        assert!(!is_keychain_marker(b"not a DPAPI blob"));
        assert!(!is_keychain_marker(b"t3pet-keychain-v2"));
        assert!(!is_keychain_marker(b"t3pet-keychain-v1 "));
        assert!(!is_keychain_marker(b"t3pet-keychain-v10"));
    }

    #[test]
    fn unprotect_rejects_foreign_bytes_without_touching_the_keychain() {
        // Anything that is not the marker is refused before the Keychain is consulted, so a stale
        // DPAPI file reads as no token and is preserved.
        assert!(unprotect_data(b"").is_err());
        assert!(unprotect_data(b"not a DPAPI blob").is_err());
        assert!(unprotect_data(b"t3pet-keychain-v10").is_err());
    }

    #[test]
    #[ignore = "needs an unlocked macOS Keychain"]
    fn a_keychain_item_round_trips_and_is_removed() {
        // Unique names so the real pairing-token item is never touched.
        let service = format!("dev.t3.pet.test.{}", std::process::id());
        let account = "token-round-trip";
        let _ = keychain_delete(&service, account);
        keychain_save(&service, account, b"a-secret-value").expect("saving to the Keychain");
        let loaded = keychain_load(&service, account);
        // Clean up before asserting so a failed check leaves nothing behind.
        keychain_delete(&service, account).expect("deleting the Keychain item");
        assert_eq!(
            loaded.expect("reading the Keychain item"),
            b"a-secret-value"
        );
        assert!(
            keychain_load(&service, account).is_err(),
            "the item is gone"
        );
        keychain_delete(&service, account).expect("deleting a missing item is not an error");
    }
}
