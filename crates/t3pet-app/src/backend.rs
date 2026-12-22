//! The threads beside the overlay: the tray and SQLite poller, the cursor poll, and the global
//! shortcuts that exist only while the pointer is over the stack or the menu is open.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rune::AppHandle;
use rune::OverlayHandle;
use t3pet_platform::{MonitorInfo, TrayCommand, TrayState, cursor_pos, monitors};
use t3pet_status::{CommandKind, CommandOutcome, FollowUp, Pairing, StatusEvent};
use t3pet_ui::settings::ConnectionView;

use crate::Host;
use crate::live_service::LiveService;
use crate::pet::{Pet, now_ms};
use crate::settings_window::SettingsWindow;

/// What the overlay's key scopes ask the shortcut thread to bind or release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyMsg {
    Stack(bool),
    Menu(bool),
    Test(bool),
    Stop,
}

/// What the tray and the pet ask the backend thread to do.
pub enum BackendIn {
    TrayCommand(TrayCommand),
    TrayState(Box<TrayState>),
    /// A new poll interval from the settings window.
    Poll(u64),
    /// An exchanged pairing from a test run's environment, never saved.
    EnvPairing(Result<Pairing, String>),
    /// An exchanged pairing already saved by the settings window.
    Pairing(Result<Pairing, String>),
    Unpair,
    Retry,
    /// Stop a run (`run.interrupt`).
    Interrupt {
        thread_id: String,
        run_id: String,
    },
    /// Settle a thread (`thread.settle`), naming the run its card shows.
    Settle {
        thread_id: String,
        run_id: String,
    },
    /// Snooze a thread (`thread.snooze`) until an ISO time.
    Snooze {
        thread_id: String,
        until: String,
    },
    /// Send a follow-up (`message.dispatch`): a Reply, a Queue or a Steer.
    Dispatch {
        thread_id: String,
        text: String,
        follow_up: FollowUp,
        target_run_id: Option<String>,
    },
    Stop,
}

/// The menu's fixed keys; they exist only while the menu is open.
pub const MENU_KEYS: [(&str, &str); 4] = [
    ("menu:up", "Up"),
    ("menu:down", "Down"),
    ("menu:enter", "Enter"),
    ("menu:escape", "Escape"),
];

/// A relay so the tray's own command type never reaches the backend thread directly.
pub fn spawn_tray_relay(rx: Receiver<TrayCommand>, tx: Sender<BackendIn>) {
    thread::Builder::new()
        .name("t3pet-tray-relay".to_owned())
        .spawn(move || {
            while let Ok(command) = rx.recv() {
                if tx.send(BackendIn::TrayCommand(command)).is_err() {
                    break;
                }
            }
        })
        .expect("to start the tray relay thread");
}

/// Owns the tray and the status sources, and feeds both into the overlay and the settings window.
pub fn spawn_backend(
    overlay: OverlayHandle<Pet>,
    mut tray: Option<crate::tray::AppTray>,
    initial: TrayState,
    mut service: LiveService,
    rx: Receiver<BackendIn>,
    settings: AppHandle<SettingsWindow>,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("t3pet-backend".to_owned())
        .spawn(move || {
            let mut drawn = initial;
            let mut published: Option<ConnectionView> = None;
            loop {
                for event in service.drain() {
                    let overlay = overlay.clone();
                    overlay.update(move |pet, _| pet.on_status(event));
                }
                let view = service.view();
                if published.as_ref() != Some(&view) {
                    published = Some(view.clone());
                    let connected = service.can_command();
                    let pet = overlay.clone();
                    pet.update(move |pet, _| pet.set_can_command(connected));
                    let settings = settings.clone();
                    settings.update(move |window, _| window.set_connection(view));
                }
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(BackendIn::TrayCommand(command)) => {
                        let overlay = overlay.clone();
                        overlay.update(move |pet, _| pet.on_tray(command));
                    }
                    Ok(BackendIn::TrayState(state)) => {
                        if *state != drawn {
                            drawn = (*state).clone();
                            if let Some(tray) = &tray {
                                tray.update(*state);
                            }
                        }
                    }
                    Ok(BackendIn::Poll(ms)) => service.set_poll_ms(ms),
                    Ok(BackendIn::EnvPairing(Ok(pairing))) => {
                        service.apply_pairing(Some(pairing), true)
                    }
                    Ok(BackendIn::EnvPairing(Err(message))) => service.set_message(message),
                    Ok(BackendIn::Pairing(Ok(pairing))) => {
                        service.apply_pairing(Some(pairing), false)
                    }
                    Ok(BackendIn::Pairing(Err(message))) => service.set_message(message),
                    Ok(BackendIn::Unpair) => service.apply_pairing(None, false),
                    Ok(BackendIn::Retry) => service.retry(),
                    Ok(BackendIn::Interrupt { thread_id, run_id }) => {
                        if let Err(error) = service.interrupt(&thread_id, &run_id) {
                            let outcome = CommandOutcome::refused(
                                CommandKind::Stop,
                                thread_id,
                                error.message,
                            );
                            let pet = overlay.clone();
                            pet.update(move |pet, _| pet.on_status(StatusEvent::Command(outcome)));
                        }
                    }
                    Ok(BackendIn::Settle { thread_id, run_id }) => {
                        if let Err(error) = service.settle(&thread_id, Some(&run_id)) {
                            let outcome = CommandOutcome::refused(
                                CommandKind::Settle,
                                thread_id,
                                error.message,
                            )
                            .for_run(Some(run_id));
                            let pet = overlay.clone();
                            pet.update(move |pet, _| pet.on_status(StatusEvent::Command(outcome)));
                        }
                    }
                    Ok(BackendIn::Snooze { thread_id, until }) => {
                        if let Err(error) = service.snooze(&thread_id, &until) {
                            let outcome = CommandOutcome::refused(
                                CommandKind::Snooze,
                                thread_id,
                                error.message,
                            );
                            let pet = overlay.clone();
                            pet.update(move |pet, _| pet.on_status(StatusEvent::Command(outcome)));
                        }
                    }
                    Ok(BackendIn::Dispatch {
                        thread_id,
                        text,
                        follow_up,
                        target_run_id,
                    }) => {
                        if let Err(error) =
                            service.dispatch(&thread_id, &text, follow_up, target_run_id.as_deref())
                        {
                            let outcome = CommandOutcome::refused(
                                CommandKind::Send,
                                thread_id,
                                error.message,
                            );
                            let pet = overlay.clone();
                            pet.update(move |pet, _| pet.on_status(StatusEvent::Command(outcome)));
                        }
                    }
                    Ok(BackendIn::Stop) => break,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            service.stop();
            drop(tray.take());
        })
        .expect("to start the backend thread")
}

/// The cursor poll: ~30 Hz awake, ~4 Hz asleep, ~60 Hz while the pet moves or is in the hand, and
/// while the menu is open (so a click in another app closes it). A tick is only sent to the
/// overlay when the pointer, the displays or the pet's animation need one.
pub fn spawn_cursor(
    overlay: OverlayHandle<Pet>,
    tick: Receiver<()>,
    phase: Arc<AtomicU8>,
    wake_at: Arc<std::sync::atomic::AtomicU64>,
    menu_open: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("t3pet-cursor".to_owned())
        .spawn(move || {
            let mut last_cursor: Option<(i32, i32)> = None;
            let mut last_instant = Instant::now();
            let mut known: Vec<MonitorInfo> = monitors();
            let mut read_at = Instant::now();
            let mut menu_was_open = false;
            let mut buttons_down = false;
            let mut topmost_at = Instant::now();
            loop {
                // Held: the overlay's 60 Hz drag rate. Otherwise the pet's own next frame, but
                // never more than 250 ms between pointer samples while resting.
                let phase_now = phase.load(Ordering::Relaxed);
                let remaining = wake_at
                    .load(Ordering::Relaxed)
                    .saturating_sub(now_ms())
                    .max(1);
                let wait = if phase_now == 2 {
                    16
                } else {
                    remaining.min(250)
                };
                let woken = match tick.recv_timeout(Duration::from_millis(wait)) {
                    Ok(()) => true,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => false,
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                };
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let instant = Instant::now();
                let dt = (instant - last_instant).as_secs_f64() * 1000.0;
                last_instant = instant;

                // Another topmost window can slip above the pet; bring it back even at rest.
                if instant.duration_since(topmost_at) >= Duration::from_secs(2) {
                    topmost_at = instant;
                    t3pet_platform::reassert_topmost();
                }

                let cursor = cursor_pos();
                // With the menu open, a click outside this pet-sized window lands in another
                // app: only the sampled system button state can see it.
                let menu = menu_open.load(Ordering::Relaxed);
                if menu && let Some(point) = cursor {
                    let down = t3pet_platform::mouse_buttons_down();
                    // The press that opened the menu is still down: sample it, never treat it
                    // as the outside click that closes it.
                    if menu_was_open && down && !buttons_down {
                        let overlay = overlay.clone();
                        overlay.update(move |pet, _| pet.on_global_mouse_down(point));
                    }
                    buttons_down = down;
                } else {
                    buttons_down = false;
                }
                menu_was_open = menu;
                let moved = cursor != last_cursor;
                let due = instant.duration_since(read_at) >= Duration::from_millis(700);
                let mut displays_changed = false;
                if due {
                    read_at = instant;
                    let fresh = monitors();
                    displays_changed = fresh != known;
                    if displays_changed {
                        known = fresh;
                    }
                }
                let resting = phase_now == 0;
                let due_frame = now_ms() >= wake_at.load(Ordering::Relaxed);
                if resting && !woken && !moved && !displays_changed && !due_frame {
                    continue;
                }
                last_cursor = cursor;
                let known = known.clone();
                let overlay = overlay.clone();
                let now = now_ms();
                overlay.update(move |pet, _| pet.tick(now, dt, cursor, known));
            }
        })
        .expect("to start the cursor thread")
}

/// Forwards each scope change to the app thread, where Rune registers shortcuts immediately. The
/// thread is only a mail slot: it never touches the platform itself.
pub fn spawn_keys(app: AppHandle<Host>, rx: Receiver<KeyMsg>) -> JoinHandle<()> {
    thread::Builder::new()
        .name("t3pet-keys".to_owned())
        .spawn(move || {
            for message in rx {
                if message == KeyMsg::Stop {
                    return;
                }
                let app = app.clone();
                app.update(move |host, _| host.apply_keys(message));
            }
        })
        .expect("to start the shortcut thread")
}
