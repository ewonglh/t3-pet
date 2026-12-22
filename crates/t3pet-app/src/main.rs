//! t3-pet on Rune: the pet lives in a transparent, non-activating overlay; a hidden windowless app
//! owns the tray, the status poller, the cursor poll and the hover-scoped keys.
//!
//! Headless tooling renders the same overlay view without a desktop:
//!
//! ```sh
//! cargo run -p t3pet-app -- --snap target/snaps/idle.png --tree target/snaps/idle.json
//! ```
//!
//! `T3PET_SCENE` picks the scene and `T3PET_THEME` picks `dark` (default) or `light`. Overlay
//! scenes: `idle`, `working`, `waiting`, `expanded-stack`, `swipe-settle`,
//! `swipe-settle-armed`, `settle-refused`, `snooze-menu`, `snooze-refused`, `live-stop`,
//! `reply-bar`, `live-reply`, `context-menu`. Settings scenes: `settings-general`, `settings-pets`, `settings-browse`
//! (gallery), `settings-browse-list`, `settings-cards`, `settings-connection`, `settings-keyboard`,
//! `settings-about`. `scripts/snap-scenes.ps1` renders every scene in both themes.
//!
//! `T3PET_OPEN_SETTINGS=1` opens the settings window at start-up, for checking it without the tray.
//!
//! `T3PET_PREVIEW_ROOT` runs the guarded preview (`preview`): its own profile, identity and
//! instance names, sample status and no production side effects. Set only by the preview
//! launcher; an invalid profile exits before any app data is read.

#![forbid(unsafe_code)]
// A debug build keeps its console for the log lines; a release build is a desktop pet with no
// console window behind it.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod appearance;
mod backend;
mod cipher;
mod live_service;
mod pet;
mod preview;
mod settings_window;
mod tray;
mod update;

#[cfg(test)]
mod icon;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8};
use std::sync::mpsc;

use rune::{
    App, AppHandle, AppSpec, Cx, DisplayTarget, El, KeyPolicy, NativeDisplayId, OverlayHandle,
    OverlayInput, OverlayLevel, OverlayOptions, OverlayPlacement, OverlaySpec, Shortcut,
    ShortcutId, Tx, WindowOptions, WindowSpec, el,
};
use t3pet_core::Keymap;
use t3pet_core::cards::{CAP, CardStore};
use t3pet_core::pet_model::list_pets;
use t3pet_core::settings::{self, ResolvedTheme};
use t3pet_platform::{
    SingleInstance, clear_overlay_taskbar, cursor_pos, monitors, set_app_user_model_id,
};
use t3pet_status::{HttpExchanger, LiveConfig, PairingStore, default_state_db, pair_with};
use t3pet_ui::overlay::{self, OverlayEvent, OverlayViewState, compute_overlay_box};
use t3pet_ui::settings::{SETTINGS_SIZE, SettingsEvent, SettingsUi};

use backend::{BackendIn, KeyMsg};
use live_service::LiveService;
use pet::{Pet, apply_fps, load_chosen};
use settings_window::SettingsWindow;

const APP_ICON: &[u8] = include_bytes!("../../../assets/icons/pip.png");

/// The sans and mono families both windows draw in, as `AppSpec::families` takes them. The Electron
/// app's `--font-sans` resolves to Segoe UI on Windows, so the native app asks for it first and
/// falls back to Rune's own Inter when it is not installed (#221). Segoe UI is a system font and is
/// not bundled.
const UI_FONTS: (&str, &str) = ("\"Segoe UI\", Inter", "ui-monospace");

/// The windowless app's state: only what the global-key handlers need.
pub struct Host {
    pub overlay: Option<OverlayHandle<Pet>>,
    app: Option<AppHandle<Host>>,
    cards: Keymap,
    test: Keymap,
    stack_keys: Vec<ShortcutId>,
    menu_keys: Vec<ShortcutId>,
    test_keys: Vec<ShortcutId>,
}

impl Host {
    /// Bind or release one key scope. Runs on the app thread, where Rune registers at once.
    pub fn apply_keys(&mut self, message: KeyMsg) {
        let Some(app) = self.app.clone() else {
            return;
        };
        match message {
            KeyMsg::Stack(on) => {
                release(&app, &mut self.stack_keys);
                if on {
                    for (action, accelerator) in self.cards.entries() {
                        bind(&app, accelerator, action, &mut self.stack_keys);
                    }
                }
            }
            KeyMsg::Menu(on) => {
                release(&app, &mut self.menu_keys);
                if on {
                    for (action, accelerator) in backend::MENU_KEYS {
                        bind(&app, accelerator, action, &mut self.menu_keys);
                    }
                }
            }
            KeyMsg::Test(on) => {
                release(&app, &mut self.test_keys);
                if on {
                    for (command, accelerator) in self.test.entries() {
                        bind(
                            &app,
                            accelerator,
                            &format!("test:{command}"),
                            &mut self.test_keys,
                        );
                    }
                }
            }
            KeyMsg::Stop => {}
        }
    }
}

fn bind(app: &AppHandle<Host>, accelerator: &str, action: &str, ids: &mut Vec<ShortcutId>) {
    let Ok(shortcut) = accelerator.parse::<Shortcut>() else {
        eprintln!("t3-pet: could not use {accelerator} for {action}");
        return;
    };
    let label = action.to_owned();
    let handler = move |host: &mut Host, _: &mut Tx| {
        let action = label.clone();
        if let Some(overlay) = &host.overlay {
            overlay.update(move |pet, _| pet.key_action(&action));
        }
    };
    match app.register_shortcut(shortcut, handler) {
        Ok(id) => ids.push(id),
        Err(error) => eprintln!("t3-pet: could not register {accelerator} for {action} ({error})"),
    }
}

fn release(app: &AppHandle<Host>, ids: &mut Vec<ShortcutId>) {
    for id in ids.drain(..) {
        let _ = app.unregister_shortcut(id);
    }
}

fn empty_host() -> Host {
    Host {
        overlay: None,
        app: None,
        cards: Keymap::default(),
        test: Keymap::test_defaults(),
        stack_keys: Vec::new(),
        menu_keys: Vec::new(),
        test_keys: Vec::new(),
    }
}

fn host_view(_: &Host, _: &mut Cx<Host>) -> El {
    el().key("root").w_full().h_full()
}

/// One headless scene: the overlay, or the settings window.
#[allow(clippy::large_enum_variant)] // one demo value per process, not a hot path
enum SnapKind {
    Overlay(OverlayViewState),
    Settings(SettingsUi),
}

struct Snap {
    kind: SnapKind,
}

fn snap_init() -> Snap {
    Snap {
        kind: SnapKind::Overlay(overlay::demo_state("expanded-stack")),
    }
}

fn snap_view(snap: &Snap, _: &mut Cx<Snap>) -> El {
    match &snap.kind {
        SnapKind::Overlay(vs) => {
            overlay::view(vs, snap_sink, |snap: &mut Snap| match &mut snap.kind {
                SnapKind::Overlay(vs) => &mut vs.reply_edit,
                SnapKind::Settings(_) => unreachable!("an overlay view has overlay state"),
            })
        }
        SnapKind::Settings(ui) => t3pet_ui::settings::view(
            ui,
            SETTINGS_SIZE.0,
            SETTINGS_SIZE.1,
            snap_settings_sink,
            |snap: &mut Snap| match &mut snap.kind {
                SnapKind::Settings(ui) => &mut ui.query_edit,
                SnapKind::Overlay(_) => unreachable!("a settings view has settings state"),
            },
            |snap: &mut Snap| match &mut snap.kind {
                SnapKind::Settings(ui) => &mut ui.browse.query_edit,
                SnapKind::Overlay(_) => unreachable!("a settings view has settings state"),
            },
            |snap: &mut Snap| match &mut snap.kind {
                SnapKind::Settings(ui) => &mut ui.connection.input,
                SnapKind::Overlay(_) => unreachable!("a settings view has settings state"),
            },
        ),
    }
}

fn snap_sink(_: &mut Snap, _: OverlayEvent) {}

fn snap_settings_sink(_: &mut Snap, _: SettingsEvent) {}

fn main() {
    if rune::is_headless() {
        headless();
        return;
    }
    windowed();
}

fn headless() {
    let scene = std::env::var("T3PET_SCENE").unwrap_or_else(|_| "expanded-stack".to_owned());
    let theme = match std::env::var("T3PET_THEME").as_deref() {
        Ok("light") => ResolvedTheme::Light,
        _ => ResolvedTheme::Dark,
    };
    let (size, kind) = if scene.starts_with("settings-") {
        (
            SETTINGS_SIZE,
            SnapKind::Settings(t3pet_ui::settings::demo_state(&scene, theme)),
        )
    } else {
        let mut vs = overlay::demo_state_with_theme(&scene, theme);
        let b = compute_overlay_box(&vs, vs.work.0, vs.work.1);
        vs.viewport_origin = (b.x, b.y);
        ((b.width.max(1.0), b.height.max(1.0)), SnapKind::Overlay(vs))
    };
    let spec = AppSpec::new("t3-pet", size, snap_init, snap_view);
    App::new(spec).init(move || Snap { kind }).run();
}

/// Production, or one validated preview profile. The validation runs before this function
/// does anything else: no app data is read or created and no platform call is made for a profile
/// that is refused.
fn windowed() {
    let facts = preview::Facts::from_process();
    let mode: preview::Mode = match preview::detect(&facts, &preview::RealFs) {
        Ok(detection) => detection.into(),
        Err(refusal) => {
            eprintln!("t3-pet: preview profile refused: {}", refusal.reason);
            std::process::exit(preview::EXIT_INVALID_PROFILE);
        }
    };
    run_windowed(mode);
}

/// The Rune display handle naming a platform monitor: a `CGDirectDisplayID` on macOS, a RandR
/// CRTC id on Linux X11, and an `HMONITOR` everywhere else.
pub(crate) fn native_display_id(id: isize) -> NativeDisplayId {
    #[cfg(target_os = "macos")]
    {
        NativeDisplayId::MacOS(id as u32)
    }
    #[cfg(target_os = "linux")]
    {
        NativeDisplayId::X11Crtc(id as u32)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        NativeDisplayId::Windows(id)
    }
}

fn run_windowed(mode: preview::Mode) {
    if let Some(profile) = mode.profile() {
        // One line naming the accepted profile, so a failed Windows check can be read off the
        // console without guessing which fixture set was live.
        eprintln!("t3-pet: preview profile accepted: {}", profile.describe());
    }
    set_app_user_model_id(mode.app_id());
    appearance::start();
    rune::set_app_id(mode.app_id());

    let data_dir = mode.data_dir();
    let _ = std::fs::create_dir_all(&data_dir);
    let settings_path = data_dir.join("settings.json");
    let cards_path = data_dir.join("cards.json");
    let settings = settings::read_settings(&settings_path);

    let displays = monitors();
    if displays.is_empty() {
        eprintln!("t3-pet: Windows reported no displays");
        std::process::exit(1);
    }
    let display = cursor_pos()
        .and_then(|(x, y)| {
            displays.iter().position(|m| {
                let b = m.bounds;
                (x as f32) >= b.x
                    && (y as f32) >= b.y
                    && (x as f32) < b.x + b.width
                    && (y as f32) < b.y + b.height
            })
        })
        .unwrap_or(0);
    // The window is the box around what the pet draws, not the work area (#189): it is created at
    // that box and then moves with the pet, so start-up never shows a full-screen flash and a
    // walking pet is a small window that moves. The rect itself is read from the pet's own first
    // frame, `pet.initial_placement`.

    // The folders the picker, the menu and every load read: pinned for a preview, the
    // environment's own for production, exactly as before.
    let roots = mode.pet_roots();
    // A preview takes its pet from its own saved settings only: the launcher clears this
    // override, so a stray one must not reach into the fixture set or a real folder.
    let env_pet = if mode.is_preview() {
        None
    } else {
        std::env::var("T3PET_PET")
            .ok()
            .filter(|spec| !spec.is_empty())
    };
    let mut chosen = load_chosen(env_pet.as_deref().or(settings.pet.as_deref()), &roots);
    let fps_defaults = chosen.sprite.metrics.fps.clone();
    apply_fps(&mut chosen.sprite, &chosen.name, chosen.builtin, &settings);
    let chosen_key = chosen.key.take();
    let pet_builtin = chosen.builtin;
    let pet_name = chosen.name;
    let sprite = chosen.sprite;

    let cards = CardStore::with_clock(Some(cards_path.clone()), CAP, || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    });
    let installed = list_pets(&roots);
    // A preview reads only the id path validation accepted; production reads the one file the
    // status crate names. Either way the rule for what the line means stays in that crate.
    let env_id = mode.environment_id();

    let (backend_tx, backend_rx) = mpsc::channel::<BackendIn>();
    // A preview has no server to talk to: no base URL, no stored pairing, no token exchange, and
    // a simulated command path instead of a socket. Any real token in the environment is
    // ignored outright, whatever the launcher did or did not clear.
    let is_preview = mode.is_preview();
    let base_url = if is_preview {
        String::new()
    } else {
        LiveConfig::from_env().base_url
    };
    let env_raw = if is_preview {
        None
    } else {
        std::env::var("T3PET_T3_TOKEN")
            .ok()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
    };
    let poll_ms = settings.poll_ms as u64;
    let mut live_service = if let Some(profile) = mode.profile() {
        LiveService::preview(profile.state_db.clone(), poll_ms)
    } else {
        let saved = if env_raw.is_some() {
            // A test run's token wins and is never saved; do not read a stored pairing either.
            None
        } else {
            PairingStore::in_dir(&data_dir, crate::cipher::pairing_cipher(), &base_url).load()
        };
        LiveService::new(
            default_state_db(),
            poll_ms,
            base_url.clone(),
            saved,
            env_raw.is_some(),
        )
    };
    let initial_connection = live_service.view();
    if let Some(raw) = env_raw {
        // Exchanging a test run's token can take seconds: do it off the backend and UI threads,
        // and keep it in memory only.
        let target = {
            let from_link = t3pet_status::server_from_input(&raw);
            if from_link.is_empty() {
                base_url.clone()
            } else {
                from_link
            }
        };
        let tx = backend_tx.clone();
        let spawned = std::thread::Builder::new()
            .name("t3pet-env-pair".to_owned())
            .spawn(move || {
                let outcome = match pair_with(&HttpExchanger, &target, &raw) {
                    Ok(pairing) => Ok(pairing),
                    Err(error) => Err(error.message),
                };
                let _ = tx.send(BackendIn::EnvPairing(outcome));
            });
        if spawned.is_err() {
            live_service.set_message("Could not start the pairing.");
        }
    }
    let (key_tx, key_rx) = mpsc::channel::<KeyMsg>();
    let (tick_tx, tick_rx) = mpsc::sync_channel::<()>(1);
    let phase = Arc::new(AtomicU8::new(1));
    let wake_at = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let menu_open = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    let mut pet = Pet::new(
        sprite,
        settings.clone(),
        mode.clone(),
        chosen_key,
        pet_name,
        pet_builtin,
        fps_defaults,
        cards,
        settings_path.clone(),
        installed,
        env_id,
        displays.clone(),
        display,
        backend_tx.clone(),
        key_tx.clone(),
        tick_tx.clone(),
        phase.clone(),
        wake_at.clone(),
        menu_open.clone(),
    );
    let initial_tray = pet.tray_state();
    // The first rect, from the pet's own first frame: a pet-sized window, not the work area.
    let (first_x, first_y, first_width, first_height) = pet.initial_placement(&displays[display]);

    let app_name = mode.app_name();
    let mut app = App::new(AppSpec {
        families: UI_FONTS,
        ..AppSpec::<Host>::new(app_name, (1.0, 1.0), empty_host, host_view)
    });
    let monitor_id = displays[display].id;
    let overlay = app.overlay(
        OverlaySpec::new(app_name, (first_width, first_height), pet_view)
            .options(OverlayOptions {
                placement: Some(OverlayPlacement::Rect {
                    x: first_x,
                    y: first_y,
                    width: first_width,
                    height: first_height,
                }),
                display: DisplayTarget::Native(native_display_id(monitor_id)),
                level: OverlayLevel::AboveOverlays,
                input: OverlayInput::Regions,
                // OnDemand lets the reply bar take the keys when it opens, and never merely on show.
                keys: KeyPolicy::OnDemand,
                ..Default::default()
            })
            // winit marks every unowned window `WS_EX_APPWINDOW` at creation, and Windows puts a
            // taskbar button on the overlay for it even though Rune also sets `WS_EX_TOOLWINDOW`.
            // Clear the taskbar bit as soon as the native window exists; the cursor thread's
            // periodic `reassert_topmost` keeps it clear after later style passes.
            .on_created(|_| {
                clear_overlay_taskbar();
            }),
        pet,
    );

    // The settings window is a second window of the same app, hidden until the gear, the menu or
    // the tray opens it. Closing it hides it; the pet keeps running.
    let mut settings_app = App::new(AppSpec {
        families: UI_FONTS,
        on_key: Some(settings_window::on_key),
        ..AppSpec::new(
            mode.settings_name(),
            SETTINGS_SIZE,
            || unreachable!("the settings state is built by App::init"),
            settings_window::view,
        )
    });
    let settings_handle = settings_app.handle();
    let init_window = settings_handle.clone();
    let init_overlay = overlay.clone();
    let init_path = settings_path.clone();
    let init_settings = settings.clone();
    let init_connection = initial_connection.clone();
    let init_backend = backend_tx.clone();
    let init_base_url = base_url.clone();
    let init_mode = mode.clone();
    let system_dark = appearance::system_dark();
    // A preview never checks, downloads or installs, whatever the installed-path rule says: the
    // launcher copies the exe inside its own profile, and a path check alone would decide that
    // differently one day.
    let update_off = if is_preview {
        Some(preview::UPDATES_OFF)
    } else {
        update::off_message()
    };
    let update_enabled = update_off.is_none();
    let update_off = update_off.unwrap_or_default().to_owned();
    settings_app = settings_app.init(move || {
        let mut window = SettingsWindow::new(
            init_settings.clone(),
            system_dark,
            init_overlay.clone(),
            init_path.clone(),
            init_window.clone(),
            init_connection.clone(),
            init_backend.clone(),
            init_base_url.clone(),
            init_mode.clone(),
        );
        window.set_update(update_enabled, update_off.clone());
        window
    });
    let settings_spec = WindowSpec::from_app("settings", settings_app).options(WindowOptions {
        visible: false,
        min_size: Some((720.0, 520.0)),
        ..Default::default()
    });
    let (settings_window, _) = app.window(settings_spec);
    let attached = settings_window.clone();
    overlay.update(move |pet, _| pet.attach_settings(attached.clone()));
    if std::env::var("T3PET_OPEN_SETTINGS").is_ok_and(|value| value == "1") {
        let opening = settings_window.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(2));
            opening.open();
        });
    }

    let host_handle = app.handle();
    let app_for_pet = app.handle();
    let pet_handle = overlay.clone();
    overlay.update(move |pet, _| pet.attach(pet_handle.clone(), app_for_pet.clone()));

    // A later launch pets the pet rather than starting a second copy, under this mode's own
    // names: a preview can neither block nor wake the owner's real pet, and the real pet cannot
    // block a preview.
    let pet_it = overlay.clone();
    let guard = SingleInstance::acquire_with(&mode.instance_names(), &data_dir, move || {
        pet_it.update(|pet, _| pet.petit());
    });
    if guard.is_none() {
        eprintln!("t3-pet: already running");
        std::process::exit(0);
    }

    let (tray_tx, tray_rx) = mpsc::channel();
    let tray = crate::tray::AppTray::spawn(APP_ICON, initial_tray.clone(), tray_tx)
        .map_err(|error| eprintln!("t3-pet: tray unavailable: {error}"))
        .ok();

    backend::spawn_tray_relay(tray_rx, backend_tx.clone());
    let backend = backend::spawn_backend(
        overlay.clone(),
        tray,
        initial_tray,
        live_service,
        backend_rx,
        settings_handle,
    );
    let keys = backend::spawn_keys(host_handle, key_rx);
    let cursor = backend::spawn_cursor(
        overlay.clone(),
        tick_rx,
        phase,
        wake_at,
        menu_open,
        stop.clone(),
    );

    overlay.show();
    let host_app = app.handle();
    app = app
        .init(move || Host {
            overlay: Some(overlay),
            app: Some(host_app),
            cards: settings.keys.clone(),
            test: settings.test.clone(),
            stack_keys: Vec::new(),
            menu_keys: Vec::new(),
            test_keys: Vec::new(),
        })
        .windowless()
        .allow_unmodified_shortcuts();
    // Rune ends a normal quit with a fast exit, skipping everything after `run`. An orderly exit
    // lets `run` return so the teardown below drops the single-instance lock and, for a "Restart
    // now", starts the new exe.
    rune::orderly_exit();
    app.run();

    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = tick_tx.try_send(());
    let _ = key_tx.send(KeyMsg::Stop);
    let _ = backend_tx.send(BackendIn::Stop);
    let _ = keys.join();
    let _ = cursor.join();
    let _ = backend.join();
    // The tray relay is not joined: it ends when Rune drops the tray callback, which on Linux may
    // never happen, and waiting for it kept a quit pet running with the lock held.
    drop(guard);
    // A "Restart now" waits until the lock above is free, or the new copy would find this one
    // still running and exit as a second instance. A preview never restarts itself.
    if !is_preview
        && update::restart_requested()
        && let Err(error) = update::spawn_self()
    {
        eprintln!("t3-pet: could not restart: {error}");
    }
}

fn pet_view(pet: &Pet, cx: &mut Cx<Pet>) -> El {
    cx.reduced_motion(pet.vs.reduced_motion);
    overlay::view(&pet.vs, on_event, |pet: &mut Pet| &mut pet.vs.reply_edit)
}

fn on_event(pet: &mut Pet, event: OverlayEvent) {
    pet.on_event(event);
}

/// Where settings and cards live: `%APPDATA%\t3-pet` on Windows.
#[cfg(windows)]
fn data_dir() -> PathBuf {
    let home = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
        .unwrap_or_default();
    home.join("t3-pet")
}

/// Where settings and cards live: `~/Library/Application Support/t3-pet` on macOS.
#[cfg(target_os = "macos")]
fn data_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    home.join("Library")
        .join("Application Support")
        .join("t3-pet")
}

/// Where settings and cards live: `$XDG_CONFIG_HOME/t3-pet`, or `~/.config/t3-pet`, elsewhere.
#[cfg(not(any(windows, target_os = "macos")))]
fn data_dir() -> PathBuf {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_default();
    config.join("t3-pet")
}

/// The test container imports the pure helpers without starting a pet.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_data_folder_is_named_for_the_app() {
        let dir = super::data_dir();
        assert_eq!(dir.file_name().and_then(|n| n.to_str()), Some("t3-pet"));
    }

    /// Production keeps the folder, the identity and the instance names every release has used.
    #[test]
    fn production_defaults_are_unchanged() {
        let mode = preview::Mode::Production;
        assert_eq!(mode.data_dir(), super::data_dir());
        assert_eq!(mode.app_id(), "dev.t3.pet");
        assert_eq!(mode.app_name(), "T3 Pet");
        assert_eq!(mode.settings_name(), "T3 Pet settings");
        let names = mode.instance_names();
        // Since #241 the names carry the user's SID, so only the prefix is fixed.
        // `Local\` is the Windows object namespace; the lock files elsewhere have no such part.
        let namespace = if cfg!(windows) { r"Local\" } else { "" };
        let prefix = format!("{namespace}dev.t3.pet.");
        assert!(names.mutex.starts_with(&format!("{prefix}single-instance")));
        assert!(names.wake.starts_with(&format!("{prefix}wake")));
    }
}
