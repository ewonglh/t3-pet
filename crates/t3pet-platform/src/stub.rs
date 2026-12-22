//! The non-Windows face of this crate: honest stubs for every name the app imports.
//!
//! Nothing here pretends to work. Each item names the macOS or Linux API that the real version
//! needs, and answers with the empty, absent or failed value until that version lands. The tray
//! and the secure store refuse outright rather than acting as if they succeeded.

use std::path::Path;
use std::sync::mpsc::Sender;

use t3pet_core::DisplayMode;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
use t3pet_core::DisplayRect;
use t3pet_core::shell::{TrayAction, TrayItem};

/// The name prefixes for the single-instance lock; portable, so previews and tests agree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstanceNames {
    /// The lock name; macOS and Linux map it to a lock file in the user data directory.
    pub mutex: String,
    /// The wake name; macOS and Linux map it to a Unix-domain socket in the per-user runtime or
    /// temporary directory.
    pub wake: String,
}

impl InstanceNames {
    /// The production names; macOS and Linux scope them through the per-user data and runtime or
    /// temporary directories.
    pub fn production() -> Self {
        Self {
            mutex: "dev.t3.pet.single-instance".to_owned(),
            wake: "dev.t3.pet.wake".to_owned(),
        }
    }

    /// A preview's own names, hashed from its root so no path text reaches a lock name.
    pub fn for_preview_root(root: &Path) -> Self {
        let leaf = root
            .file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_else(|| "root".to_owned());
        let tag = format!(
            "{:016x}-{:08x}",
            fnv1a(root.to_string_lossy().to_lowercase().as_bytes()),
            fnv1a(leaf.as_bytes()) as u32
        );
        Self {
            mutex: format!("dev.t3.pet.preview.{tag}.single-instance"),
            wake: format!("dev.t3.pet.preview.{tag}.wake"),
        }
    }
}

/// FNV-1a, 64-bit: the same stable digest the Windows names use.
pub(crate) fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// The single-instance guard once a real lock exists; today it holds nothing and locks nothing.
/// Windows, macOS and Linux have the real versions in `single_instance` and
/// `single_instance_unix`; this is the stub for everything else.
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub struct SingleInstance;

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
impl SingleInstance {
    /// Always `Some`: a real guard will take a lock file in the user data directory.
    pub fn acquire(_on_second_instance: impl Fn() + Send + 'static) -> Option<Self> {
        Some(Self)
    }

    /// Always `Some`: a preview will take its own lock file named by [`InstanceNames`].
    pub fn acquire_with(
        _names: &InstanceNames,
        _data_dir: &Path,
        _on_second_instance: impl Fn() + Send + 'static,
    ) -> Option<Self> {
        Some(Self)
    }
}

/// A tray icon image; macOS will build one from `NSImage` through `tray-icon` on the main thread.
#[derive(Clone, Debug, Default)]
pub struct Icon;

/// What the tray shows; portable, so the app can build it before any platform can draw it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrayState {
    /// The status line, for example `T3: Working - Add a T3 Code Screen Pet`.
    pub head: String,
    /// Where the status came from, for example `Live: reading T3 Code state`.
    pub source: String,
    pub gravity: bool,
    pub following: bool,
    pub display: DisplayMode,
    pub unread_count: u32,
    /// Installed pets as `(key, name)`, in menu order.
    pub installed_pets: Vec<(String, String)>,
    pub chosen_pet_key: Option<String>,
    /// The state forced from the State submenu, as a `PetState::key`; `None` means live.
    pub forced_state: Option<String>,
    pub test_keys_on: bool,
    /// The accelerator shown for `live`, `idle`, `working`, `waiting`, `done` and `error`.
    pub test_key_labels: [(String, String); 6],
    /// The updater row at the top of the menu, absent when there is nothing to offer.
    pub update: Option<TrayItem>,
    /// A preview's own label; `None` is the production pet.
    pub preview: Option<String>,
}

/// What the menu asks the app to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayCommand {
    OpenSettings,
    ToggleFollow(bool),
    ToggleGravity(bool),
    SetDisplay(DisplayMode),
    PetIt,
    MarkAllRead,
    GoToSleep,
    /// A pet by key, or Pip (the built-in pet) for `None`.
    ChoosePet(Option<String>),
    /// A forced state by key, or live T3 status for `None`.
    ForceState(Option<String>),
    /// The updater row: download the offered release, or restart to install it.
    Update(TrayAction),
    Quit,
    /// The icon was clicked.
    MenuOpening,
}

/// The text a tray attempt fails with until a real tray exists.
const TRAY_NOT_SUPPORTED: &str = "the tray icon is not supported on this platform yet";

/// The running tray icon once one exists; today nothing is ever created.
pub struct TrayHandle;

impl TrayHandle {
    /// Always `Err`: macOS will create an `NSStatusItem` through `tray-icon` on the main thread.
    pub fn spawn(
        _icon: Icon,
        _state: TrayState,
        _commands: Sender<TrayCommand>,
    ) -> Result<Self, String> {
        Err(TRAY_NOT_SUPPORTED.to_owned())
    }

    /// A no-op: with no status item there is nothing to redraw.
    pub fn update(&self, _state: TrayState) {}
}

/// The tray icon from the dedicated square artwork; macOS will build an `NSImage` for the status
/// item.
pub fn tray_icon_from_png(_png: &[u8]) -> Result<Icon, String> {
    Err(TRAY_NOT_SUPPORTED.to_owned())
}

/// Where the pointer is; macOS will read `CGEvent` location through Core Graphics.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn cursor_pos() -> Option<(i32, i32)> {
    None
}

/// The box of the front window; macOS uses `CGWindowListCopyWindowInfo` from Core Graphics.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn foreground_rect() -> Option<DisplayRect> {
    None
}

/// One display, in the same shape the Windows version reports.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonitorInfo {
    /// The display handle; macOS will use a `CGDirectDisplayID`.
    pub id: isize,
    /// The whole display, including the menu bar and Dock.
    pub bounds: DisplayRect,
    /// The part the shell leaves to apps, which is where the pet walks.
    pub work_area: DisplayRect,
    /// 1.0 at standard resolution, 2.0 on a Retina display, and so on.
    pub scale: f64,
}

/// Every connected display; macOS will enumerate `CGDirectDisplayID`s through Core Graphics.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn monitors() -> Vec<MonitorInfo> {
    Vec::new()
}

/// Whether any mouse button is held; macOS will read `NSEvent.pressedMouseButtons` from AppKit.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn mouse_buttons_down() -> bool {
    false
}

/// Lets the next app take focus; macOS will activate it with `NSRunningApplication` from AppKit.
pub fn lend_foreground(_hwnd: isize) {}

/// Re-raises the overlay above other windows; macOS will set `NSWindow.level` from AppKit, and
/// Linux restacks its X11 overlay windows in `linux.rs`.
#[cfg(not(target_os = "linux"))]
pub fn reassert_topmost() -> usize {
    0
}

/// Removes the taskbar bit from the overlay windows; not Windows, so nothing changes.
pub fn clear_overlay_taskbar() -> usize {
    0
}

/// The text an open attempt fails with until the platform hand-off exists.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
const OPEN_NOT_SUPPORTED: &str = "opening links is not supported on this platform yet";

/// Opens a URL; macOS and Linux hand it to the shell, and this answers for the rest.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn open_url(_url: &str) -> Result<(), String> {
    Err(OPEN_NOT_SUPPORTED.to_owned())
}

/// Starts the app registered for a scheme; macOS and Linux ask the shell, and this answers for
/// the rest.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn open_protocol_app(_scheme: &str) -> Result<(), String> {
    Err(OPEN_NOT_SUPPORTED.to_owned())
}

/// Whether apps are drawn dark; macOS will read the `AppleInterfaceStyle` default from Foundation.
#[cfg(not(target_os = "macos"))]
pub fn system_uses_dark_theme() -> bool {
    false
}

/// Whether the system asks for reduced motion; macOS will read it from `NSWorkspace` in AppKit.
#[cfg(not(target_os = "macos"))]
pub fn system_reduced_motion() -> bool {
    false
}

/// Names the process in the shell; macOS will set the bundle identity, which needs a real bundle.
pub fn set_app_user_model_id(_id: &str) {}

/// The text a secure-storage attempt fails with on platforms with no secure store yet.
#[cfg(not(target_os = "macos"))]
const NO_SECURE_STORAGE: &str = "no secure storage on this platform yet";

/// Seals bytes for this user; Linux has no secure store yet.
#[cfg(not(target_os = "macos"))]
pub fn protect_data(_plain: &[u8]) -> Result<Vec<u8>, String> {
    Err(NO_SECURE_STORAGE.to_owned())
}

/// Opens sealed bytes; Linux has no secure store yet.
#[cfg(not(target_os = "macos"))]
pub fn unprotect_data(_sealed: &[u8]) -> Result<Vec<u8>, String> {
    Err(NO_SECURE_STORAGE.to_owned())
}

/// The token store cipher; Linux has no secure store yet, so it refuses rather than passing the
/// token through.
#[cfg(not(target_os = "macos"))]
#[derive(Clone, Copy, Debug, Default)]
pub struct DpapiCipher;

#[cfg(not(target_os = "macos"))]
impl t3pet_core::Cipher for DpapiCipher {
    /// Always fails: Linux has no secure store yet.
    fn encrypt(&self, _plain: &[u8]) -> Result<Vec<u8>, String> {
        Err(NO_SECURE_STORAGE.to_owned())
    }

    /// Always fails: Linux has no secure store yet.
    fn decrypt(&self, _sealed: &[u8]) -> Result<Vec<u8>, String> {
        Err(NO_SECURE_STORAGE.to_owned())
    }
}
