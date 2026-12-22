//! The app's tray icon: `t3pet_platform`'s `TrayHandle` on Windows, and Rune's `Tray` on macOS
//! (`NSStatusItem`) and Linux (StatusNotifierItem). Both show the same [`TrayState`] and answer
//! with the same [`TrayCommand`]s.

use std::sync::mpsc::Sender;

use rune::TrayItem;
use t3pet_core::{DisplayMode, PetState};
use t3pet_platform::{TrayCommand, TrayState};

#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::sync::{Arc, Mutex};

/// How long the tooltip's one line may be, and how long the menu's first row may be.
const TOOLTIP_CHARS: usize = 120;
const HEADER_CHARS: usize = 60;

/// The running tray icon. Dropping it takes the icon down.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub struct AppTray {
    handle: t3pet_platform::TrayHandle,
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
impl AppTray {
    /// Puts the icon in the notification area and starts its message thread. `commands` receives
    /// the menu's choices and tray clicks, and is the app's cue to act.
    pub fn spawn(
        artwork: &[u8],
        state: TrayState,
        commands: Sender<TrayCommand>,
    ) -> Result<Self, String> {
        let icon = t3pet_platform::tray_icon_from_png(artwork)?;
        let handle = t3pet_platform::TrayHandle::spawn(icon, state, commands)?;
        Ok(Self { handle })
    }

    /// Redraws the menu and tooltip from the state the app just rebuilt.
    pub fn update(&self, state: TrayState) {
        self.handle.update(state);
    }
}

/// The running Rune tray on macOS and Linux, plus the state its menu and click handler read.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub struct AppTray {
    tray: rune::Tray,
    state: Arc<Mutex<TrayState>>,
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
impl AppTray {
    /// Puts the icon in the menu bar on macOS (where Rune builds the `NSStatusItem`, so this
    /// must run on the main thread) or in the StatusNotifierItem tray host on Linux. `commands`
    /// receives the menu's choices and clicks, and is the app's cue to act.
    pub fn spawn(
        artwork: &[u8],
        state: TrayState,
        commands: Sender<TrayCommand>,
    ) -> Result<Self, String> {
        let (rgba, width, height) = t3pet_platform::tray_icon_rgba(artwork)?;
        let icon = rune::TrayIcon::rgba(width, height, rgba);
        let id = if state.preview.is_some() {
            "dev.t3.pet.preview"
        } else {
            "dev.t3.pet"
        };
        let title = state.preview.clone().unwrap_or_else(|| "T3 Pet".to_owned());
        let spec = rune::TraySpec::new(id, title, icon)
            .tooltip(tooltip_for(&state))
            .menu(menu_for(&state));
        let latest = Arc::new(Mutex::new(state));
        let shared = Arc::clone(&latest);
        let sender = Mutex::new(commands);
        let tray = rune::Tray::new(spec, move |event| match event {
            rune::TrayEvent::Activate { .. } => {
                let sender = sender.lock().unwrap_or_else(|e| e.into_inner());
                let _ = sender.send(TrayCommand::MenuOpening);
            }
            rune::TrayEvent::Menu(id) => {
                let state = latest.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if let Some(command) = command_for(&id, &state) {
                    let sender = sender.lock().unwrap_or_else(|e| e.into_inner());
                    let _ = sender.send(command);
                }
            }
            _ => {}
        })
        .map_err(|err| format!("could not create the tray: {err}"))?;
        Ok(Self {
            tray,
            state: shared,
        })
    }

    /// Redraws the menu and tooltip from the state the app just rebuilt. On macOS Rune posts
    /// the AppKit updates to the main queue when this runs on the backend thread; on Linux the
    /// tray's own thread applies them.
    pub fn update(&self, state: TrayState) {
        let (tooltip, menu) = {
            let mut latest = self.state.lock().unwrap_or_else(|e| e.into_inner());
            *latest = state.clone();
            (tooltip_for(&state), menu_for(&state))
        };
        self.tray.set_tooltip(tooltip);
        self.tray.set_menu(menu);
    }
}

/// The command a menu id stands for, given the state that drew it. `None` for an id this menu did
/// not draw.
#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
fn command_for(id: &str, state: &TrayState) -> Option<TrayCommand> {
    Some(match id {
        "settings" => TrayCommand::OpenSettings,
        "follow" => TrayCommand::ToggleFollow(!state.following),
        "gravity" => TrayCommand::ToggleGravity(!state.gravity),
        "display:cursor" => TrayCommand::SetDisplay(DisplayMode::Cursor),
        "display:window" => TrayCommand::SetDisplay(DisplayMode::Window),
        "display:never" => TrayCommand::SetDisplay(DisplayMode::Never),
        "pet-it" => TrayCommand::PetIt,
        "mark-all-read" => TrayCommand::MarkAllRead,
        "sleep" => TrayCommand::GoToSleep,
        "pet:builtin" => TrayCommand::ChoosePet(None),
        "state:live" => TrayCommand::ForceState(None),
        "update" => TrayCommand::Update(state.update.as_ref().and_then(|item| item.action)?),
        "quit" => TrayCommand::Quit,
        other if other.starts_with("state:") => {
            TrayCommand::ForceState(Some(other["state:".len()..].to_owned()))
        }
        other if other.starts_with("pet:") => {
            TrayCommand::ChoosePet(Some(other["pet:".len()..].to_owned()))
        }
        _ => return None,
    })
}

/// The flat menu Rune's tray draws: the same rows and command ids as the Windows `build_menu`,
/// with the submenus folded in as `Display: ...`, `Pet: ...` and `State: ...` rows.
#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
fn menu_for(state: &TrayState) -> Vec<TrayItem> {
    let mut menu = Vec::new();
    // A preview says so in its own row before anything else, so the owner can tell the two icons
    // apart and knows which one they are quitting.
    if let Some(preview) = &state.preview {
        menu.push(TrayItem::action("preview", preview.as_str()).enabled(false));
    }
    menu.push(TrayItem::action("header", header(&state.head)).enabled(false));
    menu.push(TrayItem::action("source", state.source.as_str()).enabled(false));
    menu.push(TrayItem::Separator);
    if let Some(update) = &state.update {
        menu.push(TrayItem::action("update", update.label.as_str()).enabled(update.enabled));
        menu.push(TrayItem::Separator);
    }
    menu.push(TrayItem::action("settings", "Settings"));
    // Following needs gravity, because the pet has to walk the floor to keep up.
    if state.gravity {
        menu.push(TrayItem::check("follow", "Follow cursor", state.following));
    }
    menu.push(TrayItem::check("gravity", "Gravity", state.gravity));
    for (id, label, mode) in [
        (
            "display:cursor",
            "Display: Follow the cursor",
            DisplayMode::Cursor,
        ),
        (
            "display:window",
            "Display: Follow the active window",
            DisplayMode::Window,
        ),
        (
            "display:never",
            "Display: Stay on one display",
            DisplayMode::Never,
        ),
    ] {
        menu.push(TrayItem::check(id, label, state.display == mode));
    }
    menu.push(TrayItem::action("pet-it", "Pet it"));
    menu.push(TrayItem::action("mark-all-read", "Mark all read").enabled(state.unread_count > 0));
    menu.push(TrayItem::action("sleep", "Go to sleep"));
    menu.push(TrayItem::check(
        "pet:builtin",
        "Pet: Pip (built-in)",
        state.chosen_pet_key.is_none(),
    ));
    menu.push(TrayItem::Separator);
    if state.installed_pets.is_empty() {
        menu.push(
            TrayItem::action(
                "pet-none",
                "Pet: No pets found in ~/.petdex/pets or ~/.codex/pets",
            )
            .enabled(false),
        );
    } else {
        for (key, name) in &state.installed_pets {
            menu.push(TrayItem::check(
                format!("pet:{key}"),
                format!("Pet: {name}"),
                state.chosen_pet_key.as_deref() == Some(key.as_str()),
            ));
        }
    }
    let live = shortcut(state, "live", "Live T3 status");
    menu.push(TrayItem::check(
        "state:live",
        format!("State: {live}"),
        state.forced_state.is_none(),
    ));
    menu.push(TrayItem::Separator);
    for pet_state in PetState::ALL.into_iter().filter(|s| *s != PetState::Live) {
        let label = shortcut(state, pet_state.key(), state_label(pet_state));
        menu.push(TrayItem::check(
            format!("state:{}", pet_state.key()),
            format!("State: {label}"),
            state.forced_state.as_deref() == Some(pet_state.key()),
        ));
    }
    menu.push(TrayItem::Separator);
    menu.push(TrayItem::action("quit", "Quit"));
    menu
}

/// The name the tray uses, which says "Waiting on you" rather than `PetState::label`'s "Waiting".
#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
fn state_label(state: PetState) -> &'static str {
    match state {
        PetState::Waiting => "Waiting on you",
        other => other.label(),
    }
}

/// The label with the saved test shortcut after a tab, when the test keys are on (as #38 asked).
#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
fn shortcut(state: &TrayState, command: &str, label: &str) -> String {
    if !state.test_keys_on {
        return label.to_owned();
    }
    match state
        .test_key_labels
        .iter()
        .find(|(name, _)| name == command)
        .map(|(_, keys)| keys.as_str())
    {
        Some(keys) if !keys.is_empty() => format!("{label}\t{keys}"),
        _ => label.to_owned(),
    }
}

#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
fn tooltip(head: &str) -> String {
    clip(head, TOOLTIP_CHARS)
}

/// The tooltip's line. A preview names itself first, so the two tray icons are never confused.
#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
fn tooltip_for(state: &TrayState) -> String {
    match &state.preview {
        Some(preview) => clip(&format!("{preview}: {}", state.head), TOOLTIP_CHARS),
        None => tooltip(&state.head),
    }
}

#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
fn header(head: &str) -> String {
    clip(head, HEADER_CHARS)
}

#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut clipped: String = text.chars().take(max.saturating_sub(1)).collect();
    clipped.push('\u{2026}');
    clipped
}

#[cfg(test)]
mod tests {
    use t3pet_core::shell::TrayAction;

    use super::*;

    #[derive(Debug, PartialEq)]
    enum Row {
        Action {
            id: String,
            label: String,
            enabled: bool,
        },
        Check {
            id: String,
            label: String,
            enabled: bool,
            checked: bool,
        },
        Separator,
        Other,
    }

    fn rows(state: &TrayState) -> Vec<Row> {
        menu_for(state)
            .into_iter()
            .map(|item| match item {
                TrayItem::Action { id, label, enabled } => Row::Action { id, label, enabled },
                TrayItem::Check {
                    id,
                    label,
                    enabled,
                    checked,
                } => Row::Check {
                    id,
                    label,
                    enabled,
                    checked,
                },
                TrayItem::Separator => Row::Separator,
                _ => Row::Other,
            })
            .collect()
    }

    fn keys(rows: &[Row]) -> Vec<String> {
        rows.iter()
            .map(|row| match row {
                Row::Action { id, .. } | Row::Check { id, .. } => id.clone(),
                Row::Separator => "-".to_owned(),
                Row::Other => "?".to_owned(),
            })
            .collect()
    }

    fn row<'a>(rows: &'a [Row], id: &str) -> &'a Row {
        rows.iter()
            .find(|row| match row {
                Row::Action { id: row_id, .. } | Row::Check { id: row_id, .. } => row_id == id,
                _ => false,
            })
            .unwrap_or_else(|| panic!("no menu row with id {id}"))
    }

    fn is_checked(rows: &[Row], id: &str) -> bool {
        match row(rows, id) {
            Row::Check { checked, .. } => *checked,
            other => panic!("{id} is not a check row: {other:?}"),
        }
    }

    fn base_state() -> TrayState {
        TrayState {
            head: "T3: Working".to_owned(),
            source: "Live: reading T3 Code state".to_owned(),
            gravity: true,
            following: true,
            display: DisplayMode::Cursor,
            unread_count: 0,
            installed_pets: vec![("pip".to_owned(), "Pip".to_owned())],
            chosen_pet_key: None,
            forced_state: None,
            test_keys_on: false,
            test_key_labels: Default::default(),
            update: None,
            preview: None,
        }
    }

    #[test]
    fn the_flat_menu_keeps_the_windows_ids_in_order() {
        let state = base_state();
        let menu = rows(&state);
        assert_eq!(
            keys(&menu),
            vec![
                "header",
                "source",
                "-",
                "settings",
                "follow",
                "gravity",
                "display:cursor",
                "display:window",
                "display:never",
                "pet-it",
                "mark-all-read",
                "sleep",
                "pet:builtin",
                "-",
                "pet:pip",
                "state:live",
                "-",
                "state:idle",
                "state:working",
                "state:waiting",
                "state:done",
                "state:error",
                "-",
                "quit",
            ]
        );
        assert_eq!(
            row(&menu, "header"),
            &Row::Action {
                id: "header".to_owned(),
                label: "T3: Working".to_owned(),
                enabled: false,
            }
        );
        assert!(matches!(
            row(&menu, "source"),
            Row::Action { enabled: false, .. }
        ));
        assert_eq!(
            row(&menu, "display:window"),
            &Row::Check {
                id: "display:window".to_owned(),
                label: "Display: Follow the active window".to_owned(),
                enabled: true,
                checked: false,
            }
        );
        assert_eq!(
            row(&menu, "pet:pip"),
            &Row::Check {
                id: "pet:pip".to_owned(),
                label: "Pet: Pip".to_owned(),
                enabled: true,
                checked: false,
            }
        );
        assert_eq!(
            row(&menu, "state:waiting"),
            &Row::Check {
                id: "state:waiting".to_owned(),
                label: "State: Waiting on you".to_owned(),
                enabled: true,
                checked: false,
            }
        );
    }

    #[test]
    fn the_preview_and_update_rows_come_before_settings() {
        let state = TrayState {
            preview: Some("Preview".to_owned()),
            update: Some(t3pet_core::shell::TrayItem {
                label: "Update to v0.8.0\u{2026}".to_owned(),
                enabled: true,
                action: Some(TrayAction::Download),
            }),
            ..base_state()
        };
        let menu = rows(&state);
        assert_eq!(
            keys(&menu)[..7],
            [
                "preview", "header", "source", "-", "update", "-", "settings"
            ]
        );
        assert_eq!(
            row(&menu, "preview"),
            &Row::Action {
                id: "preview".to_owned(),
                label: "Preview".to_owned(),
                enabled: false,
            }
        );
        assert_eq!(
            row(&menu, "update"),
            &Row::Action {
                id: "update".to_owned(),
                label: "Update to v0.8.0\u{2026}".to_owned(),
                enabled: true,
            }
        );
    }

    #[test]
    fn the_checked_rows_reflect_the_state() {
        let state = base_state();
        let menu = rows(&state);
        assert!(is_checked(&menu, "follow"));
        assert!(is_checked(&menu, "gravity"));
        assert!(is_checked(&menu, "display:cursor"));
        assert!(!is_checked(&menu, "display:window"));
        assert!(!is_checked(&menu, "display:never"));
        assert!(is_checked(&menu, "pet:builtin"));
        assert!(!is_checked(&menu, "pet:pip"));
        assert!(is_checked(&menu, "state:live"));
        assert!(!is_checked(&menu, "state:working"));
        assert_eq!(
            row(&menu, "mark-all-read"),
            &Row::Action {
                id: "mark-all-read".to_owned(),
                label: "Mark all read".to_owned(),
                enabled: false,
            }
        );

        let state = TrayState {
            gravity: false,
            following: false,
            display: DisplayMode::Window,
            unread_count: 3,
            chosen_pet_key: Some("pip".to_owned()),
            forced_state: Some("working".to_owned()),
            ..base_state()
        };
        let menu = rows(&state);
        assert!(!keys(&menu).contains(&"follow".to_owned()));
        assert!(!is_checked(&menu, "gravity"));
        assert!(is_checked(&menu, "display:window"));
        assert!(!is_checked(&menu, "display:cursor"));
        assert!(!is_checked(&menu, "pet:builtin"));
        assert!(is_checked(&menu, "pet:pip"));
        assert!(!is_checked(&menu, "state:live"));
        assert!(is_checked(&menu, "state:working"));
        assert!(matches!(
            row(&menu, "mark-all-read"),
            Row::Action { enabled: true, .. }
        ));
    }

    #[test]
    fn empty_installed_pets_shows_a_disabled_row() {
        let state = TrayState {
            installed_pets: Vec::new(),
            ..base_state()
        };
        let menu = rows(&state);
        assert!(keys(&menu).contains(&"pet-none".to_owned()));
        assert_eq!(
            row(&menu, "pet-none"),
            &Row::Action {
                id: "pet-none".to_owned(),
                label: "Pet: No pets found in ~/.petdex/pets or ~/.codex/pets".to_owned(),
                enabled: false,
            }
        );
        assert_eq!(command_for("pet-none", &state), None);
    }

    #[test]
    fn command_for_maps_every_menu_id() {
        let state = base_state();
        assert_eq!(
            command_for("settings", &state),
            Some(TrayCommand::OpenSettings)
        );
        assert_eq!(
            command_for("follow", &state),
            Some(TrayCommand::ToggleFollow(false))
        );
        assert_eq!(
            command_for(
                "follow",
                &TrayState {
                    following: false,
                    ..base_state()
                }
            ),
            Some(TrayCommand::ToggleFollow(true))
        );
        assert_eq!(
            command_for("gravity", &state),
            Some(TrayCommand::ToggleGravity(false))
        );
        assert_eq!(
            command_for(
                "gravity",
                &TrayState {
                    gravity: false,
                    ..base_state()
                }
            ),
            Some(TrayCommand::ToggleGravity(true))
        );
        assert_eq!(
            command_for("display:cursor", &state),
            Some(TrayCommand::SetDisplay(DisplayMode::Cursor))
        );
        assert_eq!(
            command_for("display:window", &state),
            Some(TrayCommand::SetDisplay(DisplayMode::Window))
        );
        assert_eq!(
            command_for("display:never", &state),
            Some(TrayCommand::SetDisplay(DisplayMode::Never))
        );
        assert_eq!(command_for("pet-it", &state), Some(TrayCommand::PetIt));
        assert_eq!(
            command_for("mark-all-read", &state),
            Some(TrayCommand::MarkAllRead)
        );
        assert_eq!(command_for("sleep", &state), Some(TrayCommand::GoToSleep));
        assert_eq!(
            command_for("pet:builtin", &state),
            Some(TrayCommand::ChoosePet(None))
        );
        assert_eq!(
            command_for("pet:custom", &state),
            Some(TrayCommand::ChoosePet(Some("custom".to_owned())))
        );
        assert_eq!(
            command_for("state:live", &state),
            Some(TrayCommand::ForceState(None))
        );
        assert_eq!(
            command_for("state:working", &state),
            Some(TrayCommand::ForceState(Some("working".to_owned())))
        );
        assert_eq!(command_for("quit", &state), Some(TrayCommand::Quit));
        assert_eq!(command_for("bogus", &state), None);
        assert_eq!(command_for("header", &state), None);
        assert_eq!(command_for("preview", &state), None);
    }

    #[test]
    fn the_update_row_maps_to_its_action() {
        let offered = TrayState {
            update: Some(t3pet_core::shell::TrayItem {
                label: "Update to v0.8.0\u{2026}".to_owned(),
                enabled: true,
                action: Some(TrayAction::Download),
            }),
            ..base_state()
        };
        assert_eq!(
            command_for("update", &offered),
            Some(TrayCommand::Update(TrayAction::Download))
        );
        let restart = TrayState {
            update: Some(t3pet_core::shell::TrayItem {
                label: "Restart to update".to_owned(),
                enabled: true,
                action: Some(TrayAction::Restart),
            }),
            ..base_state()
        };
        assert_eq!(
            command_for("update", &restart),
            Some(TrayCommand::Update(TrayAction::Restart))
        );
        let downloading = TrayState {
            update: Some(t3pet_core::shell::TrayItem {
                label: "Downloading update\u{2026} 40%".to_owned(),
                enabled: false,
                action: None,
            }),
            ..base_state()
        };
        assert_eq!(command_for("update", &downloading), None);
        assert_eq!(command_for("update", &base_state()), None);
        let menu = rows(&downloading);
        assert!(matches!(
            row(&menu, "update"),
            Row::Action { enabled: false, .. }
        ));
    }

    #[test]
    fn the_state_menu_shows_shortcuts_only_while_the_test_keys_are_on() {
        let mut state = base_state();
        assert_eq!(shortcut(&state, "idle", "Idle"), "Idle");
        assert_eq!(
            row(&rows(&state), "state:live"),
            &Row::Check {
                id: "state:live".to_owned(),
                label: "State: Live T3 status".to_owned(),
                enabled: true,
                checked: true,
            }
        );

        state.test_keys_on = true;
        state.test_key_labels = [
            ("live".to_owned(), "Ctrl+Alt+0".to_owned()),
            ("idle".to_owned(), "Ctrl+Alt+1".to_owned()),
            ("working".to_owned(), String::new()),
            ("waiting".to_owned(), "Ctrl+Alt+3".to_owned()),
            ("done".to_owned(), "Ctrl+Alt+4".to_owned()),
            ("error".to_owned(), "Ctrl+Alt+5".to_owned()),
        ];
        assert_eq!(
            shortcut(&state, "live", "Live T3 status"),
            "Live T3 status\tCtrl+Alt+0"
        );
        assert_eq!(shortcut(&state, "working", "Working"), "Working");
        let menu = rows(&state);
        assert_eq!(
            row(&menu, "state:live"),
            &Row::Check {
                id: "state:live".to_owned(),
                label: "State: Live T3 status\tCtrl+Alt+0".to_owned(),
                enabled: true,
                checked: true,
            }
        );
        assert_eq!(
            row(&menu, "state:waiting"),
            &Row::Check {
                id: "state:waiting".to_owned(),
                label: "State: Waiting on you\tCtrl+Alt+3".to_owned(),
                enabled: true,
                checked: false,
            }
        );
    }

    #[test]
    fn the_state_labels_match_the_electron_tray() {
        assert_eq!(state_label(PetState::Idle), "Idle");
        assert_eq!(state_label(PetState::Working), "Working");
        assert_eq!(state_label(PetState::Waiting), "Waiting on you");
        assert_eq!(state_label(PetState::Done), "Done");
        assert_eq!(state_label(PetState::Error), "Error");
    }

    #[test]
    fn the_tooltip_and_header_are_clipped() {
        let long = "x".repeat(130);
        assert_eq!(clip(&long, HEADER_CHARS).chars().count(), HEADER_CHARS);
        assert!(clip(&long, HEADER_CHARS).ends_with('\u{2026}'));
        assert_eq!(clip("short", HEADER_CHARS), "short");

        let state = TrayState {
            head: long.clone(),
            preview: Some("Preview".to_owned()),
            ..base_state()
        };
        assert_eq!(tooltip_for(&state).chars().count(), TOOLTIP_CHARS);
        assert!(tooltip_for(&state).starts_with("Preview: "));
        let plain = TrayState {
            head: long,
            ..base_state()
        };
        assert_eq!(tooltip_for(&plain), clip(&plain.head, TOOLTIP_CHARS));
        assert_eq!(header(&plain.head), clip(&plain.head, HEADER_CHARS));
    }
}
