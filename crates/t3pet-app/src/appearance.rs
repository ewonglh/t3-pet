//! Follows the desktop's dark-theme and reduced-motion preferences.
//!
//! On Linux the XDG Settings portal (`org.freedesktop.portal.Settings`) is watched through Rune's
//! `desktop_setting`, so the app follows the desktop's colour scheme and motion preference live.
//! Everywhere else the platform crate answers as before, and [`version`] stays 0.

#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[cfg(target_os = "linux")]
use std::sync::{Mutex, OnceLock};

#[cfg(target_os = "linux")]
const APPEARANCE_NAMESPACE: &str = "org.freedesktop.appearance";
#[cfg(target_os = "linux")]
const COLOR_SCHEME_KEY: &str = "color-scheme";
#[cfg(target_os = "linux")]
const REDUCED_MOTION_KEY: &str = "reduced-motion";
#[cfg(target_os = "linux")]
const GNOME_INTERFACE_NAMESPACE: &str = "org.gnome.desktop.interface";
#[cfg(target_os = "linux")]
const ENABLE_ANIMATIONS_KEY: &str = "enable-animations";

#[cfg(target_os = "linux")]
static DARK: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "linux")]
static REDUCED_MOTION: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "linux")]
static VERSION: AtomicU64 = AtomicU64::new(0);
#[cfg(target_os = "linux")]
static PREFERENCES: Mutex<Preferences> = Mutex::new(Preferences::new());
/// The portal watches, kept alive so the callbacks run for the process lifetime.
#[cfg(target_os = "linux")]
static WATCHES: OnceLock<Vec<rune::DesktopSettingWatch>> = OnceLock::new();

/// The portal values seen so far and the effective preferences they mean. Plain fields, no
/// statics, so the interpretation can be tested on any OS.
#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Preferences {
    color_scheme: Option<i64>,
    reduced_motion: Option<i64>,
    enable_animations: Option<bool>,
    /// Bumped whenever an effective value changes.
    version: u64,
}

#[cfg(any(target_os = "linux", test))]
impl Preferences {
    const fn new() -> Self {
        Self {
            color_scheme: None,
            reduced_motion: None,
            enable_animations: None,
            version: 0,
        }
    }

    /// Whether the desktop asks for a dark theme: `color-scheme` 1 is dark, anything else or no
    /// answer is light.
    fn dark(&self) -> bool {
        self.color_scheme == Some(1)
    }

    /// Whether the desktop asks for reduced motion: the portal's `reduced-motion` is 1, or GNOME's
    /// animations are switched off. A `reduced-motion` of 0 does not cancel animations off.
    fn reduced_motion(&self) -> bool {
        self.reduced_motion == Some(1) || self.enable_animations == Some(false)
    }

    /// Records a `color-scheme` value, reporting whether the effective dark preference changed.
    fn set_color_scheme(&mut self, value: &rune::DesktopSetting) -> bool {
        let before = self.dark();
        self.color_scheme = value.as_i64();
        let changed = self.dark() != before;
        self.note_change(changed)
    }

    /// Records a `reduced-motion` value, reporting whether the effective motion preference
    /// changed.
    fn set_reduced_motion(&mut self, value: &rune::DesktopSetting) -> bool {
        let before = self.reduced_motion();
        self.reduced_motion = value.as_i64();
        let changed = self.reduced_motion() != before;
        self.note_change(changed)
    }

    /// Records an `enable-animations` value, reporting whether the effective motion preference
    /// changed.
    fn set_enable_animations(&mut self, value: &rune::DesktopSetting) -> bool {
        let before = self.reduced_motion();
        self.enable_animations = value.as_bool();
        let changed = self.reduced_motion() != before;
        self.note_change(changed)
    }

    fn note_change(&mut self, changed: bool) -> bool {
        self.version += u64::from(changed);
        changed
    }
}

/// Applies one portal value to the cached preferences and the statics the app reads.
#[cfg(target_os = "linux")]
fn record(update: impl FnOnce(&mut Preferences) -> bool) {
    let mut preferences = PREFERENCES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if update(&mut preferences) {
        DARK.store(preferences.dark(), Ordering::Relaxed);
        REDUCED_MOTION.store(preferences.reduced_motion(), Ordering::Relaxed);
        VERSION.store(preferences.version, Ordering::Release);
    }
}

/// Starts following the desktop's preferences. Idempotent; a no-op off Linux, where the platform
/// crate answers instead.
pub fn start() {
    #[cfg(target_os = "linux")]
    {
        WATCHES.get_or_init(|| {
            vec![
                rune::desktop_setting(APPEARANCE_NAMESPACE, COLOR_SCHEME_KEY, |value| {
                    record(|preferences| preferences.set_color_scheme(&value));
                }),
                rune::desktop_setting(APPEARANCE_NAMESPACE, REDUCED_MOTION_KEY, |value| {
                    record(|preferences| preferences.set_reduced_motion(&value));
                }),
                rune::desktop_setting(GNOME_INTERFACE_NAMESPACE, ENABLE_ANIMATIONS_KEY, |value| {
                    record(|preferences| preferences.set_enable_animations(&value));
                }),
            ]
        });
    }
}

/// Whether the desktop asks for a dark theme.
pub fn system_dark() -> bool {
    #[cfg(target_os = "linux")]
    {
        DARK.load(Ordering::Relaxed)
    }
    #[cfg(not(target_os = "linux"))]
    {
        t3pet_platform::system_uses_dark_theme()
    }
}

/// Whether the desktop asks for reduced motion.
pub fn system_reduced_motion() -> bool {
    #[cfg(target_os = "linux")]
    {
        REDUCED_MOTION.load(Ordering::Relaxed)
    }
    #[cfg(not(target_os = "linux"))]
    {
        t3pet_platform::system_reduced_motion()
    }
}

/// How many times an effective preference has changed since start-up; always 0 off Linux.
pub fn version() -> u64 {
    #[cfg(target_os = "linux")]
    {
        VERSION.load(Ordering::Acquire)
    }
    #[cfg(not(target_os = "linux"))]
    {
        0
    }
}

#[cfg(test)]
mod tests {
    use rune::DesktopSetting;

    use super::Preferences;

    fn int(value: i64) -> DesktopSetting {
        DesktopSetting::Int(value)
    }

    #[test]
    fn color_scheme_one_is_dark_and_two_or_zero_is_light() {
        let mut preferences = Preferences::new();
        assert!(!preferences.dark());
        assert!(preferences.set_color_scheme(&int(1)));
        assert!(preferences.dark());
        assert!(!preferences.set_color_scheme(&int(1)));
        assert!(preferences.set_color_scheme(&int(2)));
        assert!(!preferences.dark());
        assert!(!preferences.set_color_scheme(&int(0)));
        assert!(!preferences.dark());
    }

    #[test]
    fn color_scheme_that_is_not_an_integer_is_light() {
        let mut preferences = Preferences::new();
        assert!(preferences.set_color_scheme(&int(1)));
        assert!(preferences.set_color_scheme(&DesktopSetting::Str("dark".to_owned())));
        assert!(!preferences.dark());
        assert!(!preferences.set_color_scheme(&DesktopSetting::Bool(true)));
        assert!(!preferences.set_color_scheme(&DesktopSetting::Double(1.0)));
        assert!(!preferences.dark());
    }

    #[test]
    fn reduced_motion_one_is_reduced_and_zero_is_not() {
        let mut preferences = Preferences::new();
        assert!(!preferences.reduced_motion());
        assert!(preferences.set_reduced_motion(&int(1)));
        assert!(preferences.reduced_motion());
        assert!(preferences.set_reduced_motion(&int(0)));
        assert!(!preferences.reduced_motion());
    }

    #[test]
    fn animations_off_is_reduced_motion() {
        let mut preferences = Preferences::new();
        assert!(preferences.set_enable_animations(&DesktopSetting::Bool(false)));
        assert!(preferences.reduced_motion());
        assert!(preferences.set_enable_animations(&DesktopSetting::Bool(true)));
        assert!(!preferences.reduced_motion());
    }

    #[test]
    fn reduced_motion_zero_does_not_cancel_animations_off() {
        let mut preferences = Preferences::new();
        assert!(preferences.set_enable_animations(&DesktopSetting::Bool(false)));
        assert!(!preferences.set_reduced_motion(&int(0)));
        assert!(preferences.reduced_motion());
        assert!(!preferences.set_reduced_motion(&int(1)));
        assert!(!preferences.set_enable_animations(&DesktopSetting::Bool(true)));
        assert!(preferences.reduced_motion());
        assert!(preferences.set_reduced_motion(&int(0)));
        assert!(!preferences.reduced_motion());
    }

    #[test]
    fn version_bumps_only_on_a_real_change() {
        let mut preferences = Preferences::new();
        assert_eq!(preferences.version, 0);
        assert!(preferences.set_color_scheme(&int(1)));
        assert_eq!(preferences.version, 1);
        assert!(preferences.set_color_scheme(&int(2)));
        assert_eq!(preferences.version, 2);
        assert!(!preferences.set_color_scheme(&int(0)));
        assert!(!preferences.set_color_scheme(&int(3)));
        assert_eq!(preferences.version, 2);
        assert!(!preferences.set_reduced_motion(&int(0)));
        assert_eq!(preferences.version, 2);
        assert!(preferences.set_enable_animations(&DesktopSetting::Bool(false)));
        assert_eq!(preferences.version, 3);
        assert!(!preferences.set_reduced_motion(&int(1)));
        assert_eq!(preferences.version, 3);
        assert!(!preferences.set_reduced_motion(&int(0)));
        assert_eq!(preferences.version, 3);
        assert!(preferences.set_enable_animations(&DesktopSetting::Bool(true)));
        assert_eq!(preferences.version, 4);
        assert!(!preferences.set_enable_animations(&DesktopSetting::Bool(true)));
        assert_eq!(preferences.version, 4);
    }
}
