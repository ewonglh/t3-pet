//! Shared vocabulary for t3-pet: what the pet is showing, and the small value types the status,
//! petdex and UI crates pass around.
//!
//! Nothing here touches T3, the file system or the GPU, so it is the one crate every other crate
//! may depend on.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

pub mod cards;
pub mod pet_model;
pub mod physics;
pub mod secret;
pub mod settings;
pub mod shell;
pub mod snooze;
pub mod thread_link;

pub use cards::{
    CardStore, CompletedRun, DeckCard, HANDOFF_MS, LiveCard, LiveState, RunOutcome, thought_line,
};
pub use pet_model::{AnimKind, LoadedPet, PetAnim, PetError, PetImage, SheetScan};
pub use physics::{
    ChangeReason, DisplayRect, GazeFrame, GazeKind, Mode, PetBox, PetSimulation, PressKind, RectF,
    SheetMetrics, Status, ViewportBox, ViewportSizer,
};
pub use secret::Cipher;
pub use settings::{
    DisplayMode, FollowUpBehavior, IdleDelay, Keymap, PetScale, Section, Settings, ThemeChoice,
    WindowSize, read_settings, resolve_theme, write_settings,
};
pub use shell::{
    ChipSide, MenuRow, NoteBlock, RestDot, ShellEvent, ShellState, ShellView, Side, UpdateState,
};
pub use snooze::{
    INDEFINITE_SNOOZE_UNTIL, MAX_WAKE_WAIT_MS, SnoozeChange, SnoozeEntry, SnoozeFacts, SnoozeState,
    SnoozeWatcher, next_wake_in, state_of, thread_woke_at, woke_card, woke_unseen,
};

/// The crate version, so the app can say what it was built from.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What the pet is showing. These mirror the states the Electron overlay renders today and the
/// tray's State submenu lists them in this order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PetState {
    /// T3 has activity right now.
    Live,
    /// Nothing is running.
    #[default]
    Idle,
    /// A run is in progress.
    Working,
    /// A run is waiting on the user.
    Waiting,
    /// A run has just finished.
    Done,
    /// A run failed.
    Error,
}

impl PetState {
    /// Every state, in tray menu order.
    pub const ALL: [PetState; 6] = [
        PetState::Live,
        PetState::Idle,
        PetState::Working,
        PetState::Waiting,
        PetState::Done,
        PetState::Error,
    ];

    /// The name shown in the tray menu and in `--state` style test flags.
    pub fn label(self) -> &'static str {
        match self {
            PetState::Live => "Live",
            PetState::Idle => "Idle",
            PetState::Working => "Working",
            PetState::Waiting => "Waiting",
            PetState::Done => "Done",
            PetState::Error => "Error",
        }
    }

    /// The stable lower-case key used in settings files and T3PET_PET style environment flags.
    pub fn key(self) -> &'static str {
        match self {
            PetState::Live => "live",
            PetState::Idle => "idle",
            PetState::Working => "working",
            PetState::Waiting => "waiting",
            PetState::Done => "done",
            PetState::Error => "error",
        }
    }

    /// Whether a run of some kind is still going. The overlay keeps the working animation looping
    /// for these and lets the rest settle.
    pub fn is_busy(self) -> bool {
        matches!(self, PetState::Live | PetState::Working | PetState::Waiting)
    }
}

/// A point in desktop pixels, with the primary display's top-left as the origin, which is the
/// space T3's thread links and the overlay's placement use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const ZERO: Point = Point { x: 0.0, y: 0.0 };

    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// Straight-line distance to `other`, which the gaze frames use to pick a look direction.
    pub fn distance_to(self, other: Point) -> f32 {
        ((other.x - self.x).powi(2) + (other.y - self.y).powi(2)).sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_and_keys_are_unique_and_complete() {
        let mut labels: Vec<&str> = PetState::ALL.iter().map(|s| s.label()).collect();
        let mut keys: Vec<&str> = PetState::ALL.iter().map(|s| s.key()).collect();
        labels.sort_unstable();
        keys.sort_unstable();
        labels.dedup();
        keys.dedup();
        assert_eq!(labels.len(), PetState::ALL.len());
        assert_eq!(keys.len(), PetState::ALL.len());
    }

    #[test]
    fn idle_is_the_default_state() {
        assert_eq!(PetState::default(), PetState::Idle);
        assert!(!PetState::Idle.is_busy());
        assert!(PetState::Working.is_busy());
    }

    #[test]
    fn states_round_trip_through_json() {
        for state in PetState::ALL {
            let json = serde_json::to_string(&state).unwrap();
            assert_eq!(json, format!("\"{}\"", state.key()));
            assert_eq!(serde_json::from_str::<PetState>(&json).unwrap(), state);
        }
    }

    #[test]
    fn distance_is_symmetric() {
        let a = Point::new(10.0, 10.0);
        let b = Point::new(13.0, 14.0);
        assert!((a.distance_to(b) - 5.0).abs() < f32::EPSILON);
        assert_eq!(a.distance_to(b), b.distance_to(a));
    }
}
