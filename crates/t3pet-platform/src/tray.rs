//! The notification-area icon and its menu, built with `tray-icon` and `muda` on a Win32 message
//! thread of its own so Rune's `winit` loop keeps its own thread and message queue untouched.

use std::ptr;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::thread::{self, JoinHandle};

use image::RgbaImage;
use t3pet_core::shell::{TrayAction, TrayItem};
use t3pet_core::{DisplayMode, PetState};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
    TranslateMessage, WM_APP, WM_QUIT,
};

/// How long the tooltip's one line may be, and how long the menu's first row may be.
const TOOLTIP_CHARS: usize = 120;
const HEADER_CHARS: usize = 60;

/// The frame the tray icon is cut from: frame (0, 0) of a Petdex sheet, which is the idle row.
const FRAME_W: u32 = 192;
const FRAME_H: u32 = 208;
/// A pixel this faint is not painted, as in `src/shared/icon-crop.js`.
const ALPHA_MIN: u8 = 16;
/// The air left around the character, as a fraction of the icon's width.
const MARGIN: f32 = 0.05;
/// The tray icon's size in physical pixels (32 covers the 2x representation of a 16 pt icon).
const ICON_PX: u32 = 32;

/// A message posted to the tray thread, above `WM_APP` so Windows never sends it itself.
const UPDATE_MESSAGE: u32 = WM_APP + 1;

/// What the tray shows, which the app rebuilds whenever any of it changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrayState {
    /// The status line, for example `T3: Working — Add a T3 Code Screen Pet`.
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
    /// The updater's row at the top of the menu, from `UpdateState::tray`; absent when there is
    /// nothing to offer.
    pub update: Option<TrayItem>,
    /// A preview's own label, shown in the tooltip and the menu's first rows. `None` is the
    /// production pet, whose rows have always named it exactly as before.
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
    /// The updater's row: download the offered release, or restart to install it.
    Update(TrayAction),
    Quit,
    /// The icon was clicked. The app rescans installed pets and calls [`TrayHandle::update`]; the
    /// popup itself is always drawn from the last state the tray was given.
    MenuOpening,
}

/// The running tray icon. Dropping it takes the icon down and joins its thread.
pub struct TrayHandle {
    thread_id: u32,
    updates: Sender<TrayState>,
    thread: Option<JoinHandle<()>>,
}

impl TrayHandle {
    /// Puts the icon in the notification area and starts its message thread. `commands` receives
    /// the menu's choices and tray clicks, and is the app's cue to act.
    pub fn spawn(
        icon: Icon,
        state: TrayState,
        commands: Sender<TrayCommand>,
    ) -> Result<Self, String> {
        let (ready, ready_for_us) = mpsc::sync_channel::<Result<u32, String>>(1);
        let (updates, incoming) = mpsc::channel::<TrayState>();
        let thread = thread::Builder::new()
            .name("t3pet-tray".to_owned())
            .spawn(move || run(icon, state, commands, incoming, ready))
            .map_err(|err| format!("could not start the tray thread: {err}"))?;
        match ready_for_us.recv() {
            Ok(Ok(thread_id)) => Ok(Self {
                thread_id,
                updates,
                thread: Some(thread),
            }),
            Ok(Err(err)) => {
                let _ = thread.join();
                Err(err)
            }
            Err(_) => {
                let _ = thread.join();
                Err("the tray thread stopped before it was ready".to_owned())
            }
        }
    }

    /// Rebuilds the menu and tooltip on the tray thread.
    pub fn update(&self, state: TrayState) {
        if self.updates.send(state).is_ok() {
            // SAFETY: posting a message shares no memory; the thread it names owns its queue.
            unsafe {
                PostThreadMessageW(self.thread_id, UPDATE_MESSAGE, 0, 0);
            }
        }
    }
}

impl Drop for TrayHandle {
    fn drop(&mut self) {
        // SAFETY: `WM_QUIT` ends the tray thread's message loop, and it drops the icon on the way
        // out, before the thread is joined and its queue disappears.
        unsafe {
            PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(
    icon: Icon,
    mut state: TrayState,
    commands: Sender<TrayCommand>,
    incoming: Receiver<TrayState>,
    ready: SyncSender<Result<u32, String>>,
) {
    // Menu events are process-global in muda, so they are routed here and mapped with the state
    // that drew the menu.
    let (clicked, clicks) = mpsc::channel::<String>();
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        let _ = clicked.send(event.id().0.clone());
    })));
    let tray = match TrayIconBuilder::new()
        .with_icon(icon)
        .with_tooltip(tooltip_for(&state))
        .with_menu(Box::new(build_menu(&state)))
        .build()
    {
        Ok(tray) => tray,
        Err(err) => {
            let _ = ready.send(Err(format!("could not add the tray icon: {err}")));
            return;
        }
    };

    // Creating the queue before announcing the thread id is what lets `update` post from the start.
    let mut message = MSG::default();
    // SAFETY: `PM_NOREMOVE` leaves any message in the queue, and `message` is a live local.
    unsafe {
        PeekMessageW(&mut message, ptr::null_mut(), 0, 0, PM_NOREMOVE);
    }
    // SAFETY: reading the current thread's id writes nothing.
    let thread_id = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    let _ = ready.send(Ok(thread_id));

    loop {
        // SAFETY: `message` is a live `MSG`, and this loop runs on the thread that owns the
        // tray's window, which is where its messages are dispatched.
        let got = unsafe { GetMessageW(&mut message, ptr::null_mut(), 0, 0) };
        if got <= 0 {
            // `WM_QUIT` from `Drop`, or a queue that failed: either way the tray is done.
            break;
        }
        // Drained on every wake, not only on the poke itself: a menu's own popup loop pumps
        // messages too, and would discard a thread message it finds in the queue.
        let mut refreshed = false;
        while let Ok(next) = incoming.try_recv() {
            state = next;
            refreshed = true;
        }
        if refreshed {
            let _ = tray.set_tooltip(Some(tooltip_for(&state)));
            tray.set_menu(Some(Box::new(build_menu(&state))));
        }
        // A thread message has no window to dispatch to.
        if !(message.hwnd.is_null() && message.message == UPDATE_MESSAGE) {
            // SAFETY: the message came out of this thread's queue in the form the API expects.
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        // The icon's events arrive on the global channel, not a handler: a handler would clone the
        // command sender into a process-wide `OnceLock` that can never be cleared, so the tray
        // relay would never see the sender drop when the app quits.
        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button_state: MouseButtonState::Up,
                    ..
                } | TrayIconEvent::DoubleClick { .. }
            ) {
                let _ = commands.send(TrayCommand::MenuOpening);
            }
        }
        while let Ok(id) = clicks.try_recv() {
            if let Some(command) = command_for(&id, &state)
                && commands.send(command).is_err()
            {
                break;
            }
        }
    }

    MenuEvent::set_event_handler(None);
}

/// The command a menu id stands for, given the state that drew it. `None` for an id this menu did
/// not draw.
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

fn build_menu(state: &TrayState) -> Menu {
    let menu = Menu::new();
    // A preview says so in its own row before anything else, so the owner can tell the two
    // icons apart and knows which one they are quitting.
    if let Some(preview) = &state.preview {
        let _ = menu.append(&MenuItem::new(preview.as_str(), false, None));
    }
    let _ = menu.append(&MenuItem::new(header(&state.head), false, None));
    let _ = menu.append(&MenuItem::new(&state.source, false, None));
    let _ = menu.append(&PredefinedMenuItem::separator());
    if let Some(update) = &state.update {
        let _ = menu.append(&MenuItem::with_id(
            "update",
            update.label.as_str(),
            update.enabled,
            None,
        ));
        let _ = menu.append(&PredefinedMenuItem::separator());
    }
    let _ = menu.append(&MenuItem::with_id("settings", "Settings", true, None));
    // Following needs gravity, because the pet has to walk the floor to keep up.
    if state.gravity {
        let _ = menu.append(&CheckMenuItem::with_id(
            "follow",
            "Follow cursor",
            true,
            state.following,
            None,
        ));
    }
    let _ = menu.append(&CheckMenuItem::with_id(
        "gravity",
        "Gravity",
        true,
        state.gravity,
        None,
    ));
    let _ = menu.append(&display_menu(state.display));
    let _ = menu.append(&MenuItem::with_id("pet-it", "Pet it", true, None));
    let _ = menu.append(&MenuItem::with_id(
        "mark-all-read",
        "Mark all read",
        state.unread_count > 0,
        None,
    ));
    let _ = menu.append(&MenuItem::with_id("sleep", "Go to sleep", true, None));
    let _ = menu.append(&pet_menu(state));
    let _ = menu.append(&state_menu(state));
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&MenuItem::with_id("quit", "Quit", true, None));
    menu
}

fn display_menu(mode: DisplayMode) -> Submenu {
    let menu = Submenu::with_id("display", "Display", true);
    for (id, label, item) in [
        ("display:cursor", "Follow the cursor", DisplayMode::Cursor),
        (
            "display:window",
            "Follow the active window",
            DisplayMode::Window,
        ),
        ("display:never", "Stay on one display", DisplayMode::Never),
    ] {
        let _ = menu.append(&CheckMenuItem::with_id(id, label, true, mode == item, None));
    }
    menu
}

fn pet_menu(state: &TrayState) -> Submenu {
    let menu = Submenu::with_id("pet", "Pet", true);
    let _ = menu.append(&CheckMenuItem::with_id(
        "pet:builtin",
        "Pip (built-in)",
        true,
        state.chosen_pet_key.is_none(),
        None,
    ));
    let _ = menu.append(&PredefinedMenuItem::separator());
    if state.installed_pets.is_empty() {
        let _ = menu.append(&MenuItem::new(
            "No pets found in ~/.petdex/pets or ~/.codex/pets",
            false,
            None,
        ));
    } else {
        for (key, name) in &state.installed_pets {
            let _ = menu.append(&CheckMenuItem::with_id(
                format!("pet:{key}"),
                name,
                true,
                state.chosen_pet_key.as_deref() == Some(key.as_str()),
                None,
            ));
        }
    }
    menu
}

fn state_menu(state: &TrayState) -> Submenu {
    let menu = Submenu::with_id("state", "State", true);
    let live = shortcut(state, "live", "Live T3 status");
    let _ = menu.append(&CheckMenuItem::with_id(
        "state:live",
        live,
        true,
        state.forced_state.is_none(),
        None,
    ));
    let _ = menu.append(&PredefinedMenuItem::separator());
    for pet_state in PetState::ALL.into_iter().filter(|s| *s != PetState::Live) {
        let label = shortcut(state, pet_state.key(), state_label(pet_state));
        let _ = menu.append(&CheckMenuItem::with_id(
            format!("state:{}", pet_state.key()),
            label,
            true,
            state.forced_state.as_deref() == Some(pet_state.key()),
            None,
        ));
    }
    menu
}

/// The name the tray uses, which says "Waiting on you" rather than `PetState::label`'s "Waiting".
fn state_label(state: PetState) -> &'static str {
    match state {
        PetState::Waiting => "Waiting on you",
        other => other.label(),
    }
}

/// The label with the saved test shortcut after a tab, when the test keys are on (as #38 asked).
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

fn tooltip(head: &str) -> String {
    clip(head, TOOLTIP_CHARS)
}

/// The tooltip's line. A preview names itself first, so the two tray icons are never confused.
fn tooltip_for(state: &TrayState) -> String {
    match &state.preview {
        Some(preview) => clip(&format!("{preview}: {}", state.head), TOOLTIP_CHARS),
        None => tooltip(&state.head),
    }
}

fn header(head: &str) -> String {
    clip(head, HEADER_CHARS)
}

fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut clipped: String = text.chars().take(max.saturating_sub(1)).collect();
    clipped.push('…');
    clipped
}

/// The tray icon for a pet sheet: frame (0, 0), cropped to the painted pixels with a small margin
/// and scaled to 32×32, the same crop `scripts/make-ico.mjs` makes for the app icon.
pub fn tray_icon_from_sheet(sheet: &[u8]) -> Result<Icon, String> {
    let sheet = image::load_from_memory(sheet)
        .map_err(|err| format!("could not read the pet sheet: {err}"))?
        .to_rgba8();
    let (rgba, width, height) = icon_rgba(&sheet);
    Icon::from_rgba(rgba, width, height).map_err(|err| format!("could not build the icon: {err}"))
}

/// The 32×32 RGBA icon from the sheet's first frame, kept separate from `Icon` so it can be
/// checked without a desktop.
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

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    use std::path::Path;

    fn head_of(length: usize) -> String {
        std::iter::repeat_n('a', length).collect()
    }

    #[test]
    fn the_tooltip_and_the_header_cut_long_lines_with_an_ellipsis() {
        let short = "T3: Idle";
        assert_eq!(tooltip(short), short);
        assert_eq!(header(short), short);

        let at_limit = head_of(TOOLTIP_CHARS);
        assert_eq!(tooltip(&at_limit), at_limit);
        assert_eq!(
            tooltip(&head_of(TOOLTIP_CHARS + 1)).chars().count(),
            TOOLTIP_CHARS
        );
        assert!(tooltip(&head_of(500)).ends_with('…'));

        assert_eq!(
            header(&head_of(HEADER_CHARS + 1)).chars().count(),
            HEADER_CHARS
        );
        assert!(header(&head_of(500)).ends_with('…'));
    }

    #[test]
    fn a_preview_names_itself_in_the_tooltip_and_production_does_not() {
        let plain = TrayState {
            head: "T3: Idle".to_owned(),
            ..TrayState::default()
        };
        assert_eq!(tooltip_for(&plain), "T3: Idle");

        let preview = TrayState {
            head: "T3: Working".to_owned(),
            preview: Some("t3-pet-preview (preview, sample data)".to_owned()),
            ..TrayState::default()
        };
        let line = tooltip_for(&preview);
        assert!(line.starts_with("t3-pet-preview"));
        assert!(line.contains("sample data"));
        assert!(line.chars().count() <= TOOLTIP_CHARS);
    }

    #[test]
    fn the_menu_ids_map_to_the_commands_they_stand_for() {
        let state = TrayState {
            following: true,
            gravity: true,
            ..TrayState::default()
        };
        assert_eq!(
            command_for("settings", &state),
            Some(TrayCommand::OpenSettings)
        );
        assert_eq!(
            command_for("follow", &state),
            Some(TrayCommand::ToggleFollow(false))
        );
        assert_eq!(
            command_for("gravity", &state),
            Some(TrayCommand::ToggleGravity(false))
        );
        assert_eq!(
            command_for("display:window", &state),
            Some(TrayCommand::SetDisplay(DisplayMode::Window))
        );
        assert_eq!(
            command_for("state:live", &state),
            Some(TrayCommand::ForceState(None))
        );
        assert_eq!(
            command_for("state:waiting", &state),
            Some(TrayCommand::ForceState(Some("waiting".to_owned())))
        );
        assert_eq!(
            command_for("pet:builtin", &state),
            Some(TrayCommand::ChoosePet(None))
        );
        assert_eq!(
            command_for("pet:boba", &state),
            Some(TrayCommand::ChoosePet(Some("boba".to_owned())))
        );
        assert_eq!(command_for("quit", &state), Some(TrayCommand::Quit));
        assert_eq!(command_for("something-else", &state), None);
    }

    #[test]
    fn the_update_row_follows_the_updater_and_is_clickable_only_when_it_has_an_action() {
        use t3pet_core::shell::UpdateState;

        let available = UpdateState::Available {
            version: "0.8.0".to_owned(),
            notes: String::new(),
            blocks: Vec::new(),
        };
        let state = TrayState {
            update: available.tray(),
            ..TrayState::default()
        };
        let row = state.update.as_ref().expect("an offered update has a row");
        assert_eq!(row.label, "Update to v0.8.0…");
        assert!(row.enabled);
        assert_eq!(row.action, Some(TrayAction::Download));
        assert_eq!(
            command_for("update", &state),
            Some(TrayCommand::Update(TrayAction::Download))
        );

        let downloading = UpdateState::Downloading {
            version: "0.8.0".to_owned(),
            notes: String::new(),
            blocks: Vec::new(),
            percent: 40,
        };
        let state = TrayState {
            update: downloading.tray(),
            ..TrayState::default()
        };
        let row = state.update.as_ref().expect("a download has a row");
        assert_eq!(row.label, "Downloading update… 40%");
        assert!(!row.enabled);
        assert_eq!(row.action, None);
        assert_eq!(command_for("update", &state), None);

        let ready = UpdateState::Ready {
            version: "0.8.0".to_owned(),
        };
        let state = TrayState {
            update: ready.tray(),
            ..TrayState::default()
        };
        let row = state.update.as_ref().expect("a ready update has a row");
        assert_eq!(row.label, "Restart to update");
        assert!(row.enabled);
        assert_eq!(row.action, Some(TrayAction::Restart));
        assert_eq!(
            command_for("update", &state),
            Some(TrayCommand::Update(TrayAction::Restart))
        );

        for quiet in [UpdateState::Idle, UpdateState::None, UpdateState::Checking] {
            let state = TrayState {
                update: quiet.tray(),
                ..TrayState::default()
            };
            assert!(state.update.is_none(), "{:?} has no row", quiet.kind());
            assert_eq!(command_for("update", &state), None);
        }
    }

    #[test]
    fn the_state_menu_shows_shortcuts_only_while_the_test_keys_are_on() {
        let mut state = TrayState {
            forced_state: None,
            ..TrayState::default()
        };
        assert_eq!(shortcut(&state, "idle", "Idle"), "Idle");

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
        assert_eq!(
            shortcut(&state, "waiting", "Waiting on you"),
            "Waiting on you\tCtrl+Alt+3"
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
    fn a_pet_sheet_becomes_a_32_pixel_square_icon() {
        let sheet =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/pets/pip/spritesheet.png");
        let bytes = std::fs::read(&sheet).expect("Pip's spritesheet is part of the repo");
        let sheet = image::load_from_memory(&bytes).unwrap().to_rgba8();
        let (rgba, width, height) = icon_rgba(&sheet);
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
}
