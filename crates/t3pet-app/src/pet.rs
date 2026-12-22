//! The pet's whole run: simulation, shell state, cards, the right-click menu and the actions the
//! tray, the menu and the global keys share. It lives in the overlay's runtime, so every change
//! drawn is one sent to the overlay; the threads in `backend` only feed it.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{Sender, SyncSender};
use std::time::{SystemTime, UNIX_EPOCH};

use rune::{AppHandle, DisplayTarget, OverlayHandle, OverlayPlacement};
use t3pet_core::cards::{self, CardStore, DeckCard, LiveCard, LiveState};
use t3pet_core::pet_model::{self, ListedPet};
use t3pet_core::physics::{self, ChangeReason, DisplayRect, RectF, ViewportSizer};
use t3pet_core::settings::{self, DisplayMode, Settings};
use t3pet_core::shell::{
    self, MenuAction, PetChoice, ShellEvent, ShellState, ShellView, TrayAction, UpdateState,
};
use t3pet_core::thread_link::build_thread_link;
use t3pet_core::{Mode, PetSimulation, PetState, Point};
use t3pet_platform::{
    MonitorInfo, TrayCommand, TrayState, foreground_rect, lend_foreground, open_protocol_app,
    open_url, tomorrow_at_nine,
};
use t3pet_status::{
    CommandKind, CommandOutcome, FollowUp, SourceMode, StatusEvent, format_iso, read_environment_id,
};
use t3pet_ui::overlay::{self, MenuState, OverlayEvent, OverlayViewState, ReplyMode};
use t3pet_ui::settings::{SettingsSnapshot, update_event};
use t3pet_ui::sprite::LoadedSprite;

use crate::Host;
use crate::appearance;
use crate::backend::{BackendIn, KeyMsg};
use crate::preview;
use crate::settings_window::{self, SettingsWindow};

/// Forced done/error behave like the real thing for this long, then go idle.
const FORCED_FLASH_MS: u64 = 6_000;
/// The grace period that lets the pointer cross the gap between the pet and the pill.
const LEAVE_MS: u64 = 350;
/// How often the foreground window is read in Window display mode.
const FOREGROUND_POLL_MS: u64 = 700;

/// How often a reduced-motion spinner is redrawn: about 30 fps, like the Rune loop it replaces.
const SPIN_FRAME_MS: u64 = 33;

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// The pet walks only while following on the ground; reduce motion holds it still as well, without
/// changing the saved follow or gravity choice.
fn motion_paused(settings: &Settings) -> bool {
    settings.reduce_motion || !(settings.follow && settings.gravity)
}

/// Whether a working spinner is on screen with reduced motion on, so no Rune loop keeps the
/// frames coming and the tick has to.
fn spinner_needs_frames(vs: &OverlayViewState) -> bool {
    vs.reduced_motion
        && vs
            .live
            .as_ref()
            .is_some_and(|live| live.state == LiveState::Working)
        && vs.view != ShellView::None
}

/// The overlay window's display-local logical rect for a monitor's work area. Rune offsets a
/// `Rect` placement from the monitor's full bounds, not its work area, so a left or top taskbar
/// is part of the rect.
pub(crate) fn work_area_placement(m: &MonitorInfo) -> (f32, f32, f32, f32) {
    let scale = if m.scale > 0.0 { m.scale as f32 } else { 1.0 };
    (
        (m.work_area.x - m.bounds.x) / scale,
        (m.work_area.y - m.bounds.y) / scale,
        (m.work_area.width / scale).max(1.0),
        (m.work_area.height / scale).max(1.0),
    )
}

/// The `Rect` placement for a viewport `box` in work-area DIP on `m` (#189). The work area's own
/// offset from the monitor's full bounds is added, because that is what Rune measures a `Rect`
/// from; the box's own position is then within the work area, as the renderer lays it out.
pub(crate) fn viewport_placement(m: &MonitorInfo, viewport: RectF) -> (f32, f32, f32, f32) {
    let (area_x, area_y, _, _) = work_area_placement(m);
    (
        area_x + viewport.x,
        area_y + viewport.y,
        viewport.width.max(1.0),
        viewport.height.max(1.0),
    )
}

pub struct Pet {
    pub vs: OverlayViewState,
    pub settings: Settings,
    /// Production, or the validated preview profile: the side-effect guards read it.
    mode: preview::Mode,
    cards: CardStore,
    live: Option<LiveCard>,
    forced: Option<PetState>,
    forced_until: Option<u64>,
    /// The settings window's updater state, mirrored for the tray's update row.
    update: UpdateState,
    source: SourceMode,
    title: String,
    env_id: Option<String>,
    /// The display's index in `monitors`.
    display: usize,
    /// That display's work area in physical desktop pixels.
    work: DisplayRect,
    monitors: Vec<MonitorInfo>,
    last_foreground_ms: u64,
    settings_path: PathBuf,
    chosen_key: Option<String>,
    pet_name: String,
    installed: Vec<ListedPet>,
    front: usize,
    /// The drag in progress on the front card.
    swipe: Option<CardSwipe>,
    /// Settles and snoozes whose answer has not arrived. Their cards are hidden, not dismissed, so
    /// a refusal (or a restart) brings them back.
    waiting: Vec<Waiting>,
    over_pet: bool,
    over_shell: bool,
    leave_at: Option<u64>,
    keys_on: bool,
    cards_since: u64,
    status_seen: bool,
    /// The live socket can take commands: Stop, Reply, Queue and Steer exist only then.
    can_command: bool,
    /// The card (its id and thread token) the open bar belongs to; a new front card closes it.
    reply_target: Option<(String, Option<String>)>,
    app: Option<AppHandle<Host>>,
    overlay: Option<OverlayHandle<Pet>>,
    settings_window: Option<AppHandle<SettingsWindow>>,
    /// The current pet's own frame rates, before any saved override.
    fps_defaults: Vec<f32>,
    pet_builtin: bool,
    backend: Sender<BackendIn>,
    keys: Sender<KeyMsg>,
    tick: SyncSender<()>,
    phase: Arc<AtomicU8>,
    wake_at: Arc<std::sync::atomic::AtomicU64>,
    /// The menu's open state, which the cursor thread checks for outside clicks.
    menu_open: Arc<AtomicBool>,
    /// The monitor, work area and scale the overlay window was placed for last frame. A real
    /// display, taskbar or DPI change is what moves the window to another display; the pet-sized
    /// box itself moves it every frame.
    last_display: Option<usize>,
    last_work: Option<DisplayRect>,
    last_scale: Option<f64>,
    /// The pet-sized window's size while it follows what the pet draws (#189). Its position is
    /// not smoothed: it moves with the content each frame, so only the size remembers anything.
    sizer: ViewportSizer,
    /// The last `Rect` asked of the overlay, so an unchanged one is not sent again.
    last_placement: Option<(f32, f32, f32, f32)>,
    /// The window rectangle last chosen, in work-area DIP. While the size holds, a window that still
    /// holds the content stays put (see [`physics::viewport_window_from`]).
    last_window: Option<RectF>,
    announced_test: bool,
    /// The appearance version the theme was last resolved for.
    appearance_version: u64,
    quit: bool,
    /// A preview's last simulated command, for the tray's source line. Always `None` in
    /// production.
    preview_note: Option<String>,
}

impl Pet {
    #[allow(clippy::too_many_arguments)] // one start-up is one call's worth of context
    pub fn new(
        sprite: LoadedSprite,
        settings: Settings,
        mode: preview::Mode,
        chosen_key: Option<String>,
        pet_name: String,
        pet_builtin: bool,
        fps_defaults: Vec<f32>,
        cards: CardStore,
        settings_path: PathBuf,
        installed: Vec<ListedPet>,
        env_id: Option<String>,
        monitors: Vec<MonitorInfo>,
        display: usize,
        backend: Sender<BackendIn>,
        keys: Sender<KeyMsg>,
        tick: SyncSender<()>,
        phase: Arc<AtomicU8>,
        wake_at: Arc<std::sync::atomic::AtomicU64>,
        menu_open: Arc<AtomicBool>,
    ) -> Self {
        let now = now_ms();
        let mut vs = OverlayViewState::new(sprite);
        vs.sim.set_scale(settings.pet_scale.value());
        vs.sim.set_gaze_radius(settings.gaze_radius as f32);
        vs.sim.set_idle_delay(settings.idle_delay_ms);
        vs.sim.set_gravity(settings.gravity, now as f64);
        vs.sim.set_paused(motion_paused(&settings));
        let appearance_version = appearance::version();
        vs.theme = t3pet_ui::tokens::ThemeTokens::for_theme(t3pet_core::settings::resolve_theme(
            settings.theme,
            appearance::system_dark(),
        ));

        let work = monitors
            .get(display)
            .map_or(DisplayRect::new(0, 0.0, 0.0, 1.0, 1.0), |m| m.work_area);
        let scale = monitors.get(display).map_or(1.0, |m| m.scale) as f32;
        let last_scale = monitors.get(display).map(|m| m.scale);
        let (w, h) = (work.width / scale, work.height / scale);
        vs.work = (w, h);
        vs.sim.set_bounds(w, h, ChangeReason::Switch, now as f64);
        vs.sim.x = w * 0.72;
        vs.sim.alt = (h * 0.55).min(420.0);

        let mut pet = Self {
            vs,
            settings,
            mode,
            cards,
            live: None,
            forced: None,
            forced_until: None,
            update: UpdateState::initial(),
            source: SourceMode::Demo,
            title: String::new(),
            env_id,
            display,
            work,
            monitors,
            last_foreground_ms: 0,
            settings_path,
            chosen_key,
            pet_name,
            pet_builtin,
            fps_defaults,
            installed,
            front: 0,
            swipe: None,
            waiting: Vec::new(),
            over_pet: false,
            over_shell: false,
            leave_at: None,
            keys_on: false,
            cards_since: now,
            status_seen: false,
            can_command: false,
            reply_target: None,
            app: None,
            overlay: None,
            settings_window: None,
            backend,
            keys,
            tick,
            phase,
            wake_at,
            menu_open,
            last_display: Some(display),
            last_work: Some(work),
            last_scale,
            sizer: ViewportSizer::default(),
            last_placement: None,
            last_window: None,
            announced_test: false,
            appearance_version,
            quit: false,
            preview_note: None,
        };
        pet.refresh_cards();
        pet.prepare();
        pet
    }

    /// Set once the overlay exists; the same handle is used to move and resize it.
    pub fn attach(&mut self, overlay: OverlayHandle<Pet>, app: AppHandle<Host>) {
        self.overlay = Some(overlay);
        self.app = Some(app);
    }

    /// The window's first `Rect`, for the overlay to be created at before the first tick: the box
    /// around what the pet already draws, never the whole work area, so start-up shows a pet-sized
    /// window rather than flashing a full-screen one. Seeds the sizer with that size so the first
    /// frame agrees with the window the renderer is already drawing into.
    pub fn initial_placement(&mut self, m: &MonitorInfo) -> (f32, f32, f32, f32) {
        let area = RectF::new(0.0, 0.0, self.vs.work.0, self.vs.work.1);
        let content = overlay::compute_overlay_box(&self.vs, self.vs.work.0, self.vs.work.1);
        let size = (content.width, content.height);
        self.sizer = ViewportSizer::start_at(size);
        let win = physics::viewport_window(content, size, area);
        self.vs.viewport_origin = (win.x, win.y);
        self.last_window = Some(win);
        let rect = viewport_placement(m, win);
        self.last_placement = Some(rect);
        rect
    }
    /// Set once the settings window exists, so the gear, the menu and the tray can open it. The
    /// first push also starts loading the pet previews, before anyone opens the window.
    pub fn attach_settings(&mut self, window: AppHandle<SettingsWindow>) {
        self.settings_window = Some(window);
        self.push_settings();
    }

    /// Whether the live socket is up and synchronised, from the backend. Losing it closes the bar
    /// and clears Stop's busy state, because neither has a socket to send to.
    pub fn set_can_command(&mut self, on: bool) {
        if self.can_command == on {
            return;
        }
        self.can_command = on;
        if !on {
            self.vs.stop_busy = false;
            if self.vs.reply.open {
                self.close_reply();
            }
        }
        self.send_tick();
    }

    /// One frame's worth of simulation and layout. `dt_ms` is measured by the cursor thread.
    pub fn tick(
        &mut self,
        now: u64,
        dt_ms: f64,
        cursor: Option<(i32, i32)>,
        monitors: Vec<MonitorInfo>,
    ) {
        // The first frame runs in the live event loop, the first moment a shortcut can be bound.
        if !self.announced_test {
            self.announced_test = true;
            if self.test_keys_on() {
                let _ = self.keys.send(KeyMsg::Test(true));
            }
        }
        self.monitors = monitors;
        self.sync_display(cursor, now);
        if let Some((x, y)) = cursor {
            let (lx, ly) = self.local_point(x, y);
            self.vs.sim.pointer_move(lx, ly, now as f64);
        }
        if let Some(until) = self.forced_until
            && now >= until
        {
            self.forced = None;
            self.forced_until = None;
            self.send_tray();
        }
        self.vs.sim.step(dt_ms.clamp(0.0, 50.0), now as f64);
        self.refresh_shell(now);
        self.expire_waiting(now);
        self.refresh_cards();
        self.apply_status(now);
        self.prepare();
        self.sync_window_area(now);
        self.update_phase();
        let next = self.next_wake_ms(now);
        self.wake_at.store(now + next, Ordering::Relaxed);
    }

    /// When this frame's next one is due, from the pet's own pause, a reduced-motion spinner, and a
    /// viewport shrink waiting out its delay. Pulled out so the shrink's idle wake can be tested
    /// without a live overlay.
    fn next_wake_ms(&self, now: u64) -> u64 {
        // When the pet's next frame is due: a long pause while resting, a frame interval while
        // animating. The cursor thread waits for it instead of drawing at 30 Hz all the time.
        let mut next = self.vs.sim.next_wake_ms().ceil().max(1.0) as u64;
        if spinner_needs_frames(&self.vs) {
            next = next.min(SPIN_FRAME_MS);
        }
        if let Some(due) = self.waiting.iter().map(|w| w.since + GIVE_UP_MS).min() {
            next = next.min(due.saturating_sub(now).max(1));
        }
        // A shrink waiting out its delay must be woken for, or a deck that closes while the pet
        // sits still would leave the window oversized until the mouse moved.
        if let Some(due) = self.sizer.pending_shrink_at() {
            next = next.min(due.saturating_sub(now).max(1));
        }
        next
    }

    /// Whether the pet moves at a rate that needs the 60 Hz tick: gravity, a chase, a drag, a
    /// float's drift, a swipe, the leave grace, or an open menu (whose outside clicks the cursor
    /// thread samples).
    fn smooth_motion(&self) -> bool {
        sim_smooth(&self.vs.sim)
            || self.swipe.is_some()
            || self.leave_at.is_some()
            || self.vs.menu.open
    }

    /// Stores this frame's tick rate for the cursor thread: 2 = 60 Hz motion, 0 = resting on the
    /// slow timer, 1 = the spritesheet's own frame timer.
    fn update_phase(&self) {
        self.phase.store(
            phase_for(&self.vs.sim, self.smooth_motion()),
            Ordering::Relaxed,
        );
        self.menu_open.store(self.vs.menu.open, Ordering::Relaxed);
    }

    fn prepare(&mut self) {
        self.vs.now_ms = now_ms();
        self.vs.reduced_motion = self.settings.reduce_motion || appearance::system_reduced_motion();
        let appearance_version = appearance::version();
        if appearance_version != self.appearance_version {
            self.appearance_version = appearance_version;
            self.vs.theme = t3pet_ui::tokens::ThemeTokens::for_theme(
                t3pet_core::settings::resolve_theme(self.settings.theme, appearance::system_dark()),
            );
        }
        self.vs.view = shell::shell_view(self.vs.shell, self.vs.sim.held);
        self.vs.can_command = self.can_command;
        self.vs.rest_dot = shell::rest_dot(
            self.vs.live.as_ref().map(|l| l.state.as_str()),
            self.vs.unread,
        );
        self.prepare_reply();
        self.vs.prepare();
    }

    /// Hides the bar when the socket drops, its card leaves the front, or the card can no longer
    /// take a follow-up, and gives the keys back. The app is the only place that knows all three.
    fn prepare_reply(&mut self) {
        if !self.vs.reply.open {
            return;
        }
        let front = self.vs.deck().get(self.vs.front_index()).cloned();
        let target = front
            .as_ref()
            .map(|card| (card.id().to_owned(), card.thread().map(str::to_owned)));
        let wanted = target.is_some()
            && target == self.reply_target
            && self.vs.view == ShellView::Deck
            && cards::reply_bar_wanted(front.as_ref(), true, true, self.can_command);
        if !wanted {
            self.vs.reply.open = false;
            self.vs.reply.busy = false;
            self.vs.reply.error = None;
            self.reply_target = None;
            if let Some(overlay) = &self.overlay {
                overlay.release_keys();
            }
        }
    }

    fn refresh_cards(&mut self) {
        let old: Vec<String> = self.vs.deck().iter().map(|c| c.id().to_owned()).collect();
        self.vs.live = match self.forced {
            Some(PetState::Working) => Some(LiveCard {
                state: LiveState::Working,
                ..LiveCard::default()
            }),
            Some(PetState::Waiting) => Some(LiveCard {
                state: LiveState::Waiting,
                ..LiveCard::default()
            }),
            Some(_) => None,
            None => self.live.clone(),
        };
        if !self.settings.show_thought
            && let Some(live) = &mut self.vs.live
        {
            live.thought = None;
        }
        self.vs.cards = self.shown_cards();
        self.vs.unread = self.unread_count();
        let deck = self.vs.deck();
        let new: Vec<String> = deck.iter().map(|c| c.id().to_owned()).collect();
        self.front = cards::keep_front(&old, &new, self.front);
        self.vs.front = self.front;
        // A swipe belongs to the card it started on: another card at the front ends it.
        if let Some(swipe) = &self.swipe
            && deck.get(self.front).map(DeckCard::id) != Some(swipe.card.as_str())
        {
            self.end_swipe();
        }
    }

    /// The stack without the cards waiting to be settled or snoozed. A settle is for one run; a
    /// snooze is for the whole thread, so it hides every card of it.
    fn shown_cards(&self) -> Vec<cards::CardView> {
        let mut shown = self.cards.view();
        shown.retain(|card| {
            !self.waiting.iter().any(|w| match w.kind {
                WaitKind::Settle => w.run_id == card.id,
                WaitKind::Snooze => self
                    .cards
                    .get(&card.id)
                    .is_some_and(|stored| stored.thread_id == w.thread_id),
            })
        });
        shown
    }

    /// Unread cards on the stack, without those waiting to be settled or snoozed.
    fn unread_count(&self) -> usize {
        self.shown_cards().iter().filter(|card| !card.read).count()
    }

    /// Keeps the window on the box around what the pet draws this frame (#189), and moves it every
    /// frame so a walking pet is a small window that walks rather than one that grows. The renderer
    /// lays everything out in work-area coordinates and subtracts `viewport_origin`, so that origin
    /// is set here, in the same turn, before the placement is queued: the frame Rune draws next and
    /// the hit regions it registers both read it.
    ///
    /// Only the size is smoothed ([`ViewportSizer`]): a grow is immediate, a shrink waits for the
    /// smaller size to hold, and a drag, an open menu or a swipe keeps the current size.
    fn sync_window_area(&mut self, now: u64) {
        let Some(overlay) = &self.overlay else {
            return;
        };
        let Some(m) = self.monitors.get(self.display) else {
            return;
        };
        let display_changed = self.last_display != Some(self.display)
            || self.last_work != Some(m.work_area)
            || self.last_scale != Some(m.scale);
        if display_changed {
            // A new display, taskbar or DPI is a new frame of reference: the held size and any
            // pending shrink belong to the old work area, so the box arriving here is taken as it
            // is. A DPI change alone keeps the same physical work area but alters what a DIP is.
            self.last_display = Some(self.display);
            self.last_work = Some(m.work_area);
            self.last_scale = Some(m.scale);
            self.sizer.reset();
            self.last_window = None;
        }

        let area = RectF::new(0.0, 0.0, self.vs.work.0, self.vs.work.1);
        let content = overlay::compute_overlay_box(&self.vs, self.vs.work.0, self.vs.work.1);
        let want = (content.width, content.height);
        let hold = self.vs.sim.held || self.vs.menu.open || self.swipe.is_some();
        let size = self.sizer.step(want, now, hold);
        let win = physics::viewport_window_from(self.last_window, content, size, area);
        self.last_window = Some(win);
        self.vs.viewport_origin = (win.x, win.y);
        let rect = viewport_placement(m, win);
        if !display_changed && self.last_placement == Some(rect) {
            return;
        }
        self.last_placement = Some(rect);
        let (x, y, width, height) = rect;
        if display_changed {
            overlay.set_display(DisplayTarget::Native(crate::native_display_id(m.id)));
        }
        // A fixed-size overlay takes the `Rect`'s width and height as its content size on every
        // placement. Queue it with the renderer origin above; visible resize and DPI behaviour
        // still needs Windows verification.
        overlay.set_placement(Some(OverlayPlacement::Rect {
            x,
            y,
            width,
            height,
        }));
    }

    // ---- display following ------------------------------------------------------------------

    fn local_point(&self, x: i32, y: i32) -> (f32, f32) {
        let scale = self.monitors.get(self.display).map_or(1.0, |m| m.scale) as f32;
        (
            (x as f32 - self.work.x) / scale,
            (y as f32 - self.work.y) / scale,
        )
    }

    fn display_rects(&self) -> Vec<DisplayRect> {
        self.monitors
            .iter()
            .enumerate()
            .map(|(i, m)| {
                DisplayRect::new(
                    i as u32,
                    m.bounds.x,
                    m.bounds.y,
                    m.bounds.width,
                    m.bounds.height,
                )
            })
            .collect()
    }

    fn monitor_at(&self, x: f32, y: f32) -> Option<usize> {
        physics::display_for_point(&self.display_rects(), Point::new(x, y)).map(|d| d.id as usize)
    }

    fn sync_display(&mut self, cursor: Option<(i32, i32)>, now: u64) {
        if self.monitors.is_empty() {
            return;
        }
        let held = self.vs.sim.held;
        let target = if held {
            cursor.and_then(|(x, y)| self.monitor_at(x as f32, y as f32))
        } else {
            match self.settings.display {
                DisplayMode::Never => {
                    // The display the pet is on; if it is gone, the pointer's display is the
                    // nearest thing to where it was.
                    (self.display < self.monitors.len())
                        .then_some(self.display)
                        .or_else(|| cursor.and_then(|(x, y)| self.monitor_at(x as f32, y as f32)))
                }
                DisplayMode::Cursor => {
                    cursor.and_then(|(x, y)| self.monitor_at(x as f32, y as f32))
                }
                DisplayMode::Window => {
                    if self.monitors.len() <= 1 || self.vs.sim.asleep {
                        Some(self.display)
                    } else if now.saturating_sub(self.last_foreground_ms) >= FOREGROUND_POLL_MS {
                        self.last_foreground_ms = now;
                        foreground_rect()
                            .and_then(|rect| {
                                physics::pick_display(&self.display_rects(), rect.bounds())
                                    .map(|d| d.id as usize)
                            })
                            .or(Some(self.display))
                    } else {
                        None
                    }
                }
            }
        };
        let Some(target) = target else { return };
        if target >= self.monitors.len() {
            return;
        }
        let Some(m) = self.monitors.get(target) else {
            return;
        };
        let scale = if m.scale > 0.0 { m.scale as f32 } else { 1.0 };
        let (w, h) = (m.work_area.width / scale, m.work_area.height / scale);
        // A DPI change keeps the same display and physical work area, but alters what a DIP is, so
        // the logical size is part of the "already there" test.
        if target == self.display && m.work_area == self.work && (w, h) == self.vs.work {
            return;
        }
        self.display = target;
        self.work = m.work_area;
        self.vs.work = (w, h);
        let reason = if held {
            ChangeReason::Carry
        } else {
            ChangeReason::Switch
        };
        self.vs.sim.set_bounds(w, h, reason, now as f64);
        // A switched pet is dropped in near the pointer; a carried one keeps following it.
        if let Some((x, y)) = cursor {
            let (lx, ly) = self.local_point(x, y);
            if reason == ChangeReason::Carry {
                self.vs.sim.pointer_move(lx, ly, now as f64);
            } else {
                self.vs.sim.place_cursor(lx, ly);
            }
        }
        self.send_tick_at(now);
    }

    // ---- the shell -------------------------------------------------------------------------

    /// Asks the cursor thread for a frame and lays the new shell out now: Rune draws this turn
    /// with what the handlers changed, so the box must be queued before that draw, not a tick
    /// later.
    fn send_tick(&mut self) {
        self.send_tick_at(now_ms());
    }

    /// [`Self::send_tick`] at a caller-supplied time, for a frame that also needs the same clock
    /// the viewport box and its shrink delay use.
    fn send_tick_at(&mut self, now: u64) {
        self.prepare();
        self.sync_window_area(now);
        self.update_phase();
        let _ = self.tick.try_send(());
    }

    fn wake(&mut self) {
        self.vs.shell = shell::next_state(self.vs.shell, ShellEvent::Wake);
        self.send_tick();
        self.sync_keys();
    }

    fn refresh_shell(&mut self, now: u64) {
        if self.vs.sim.held {
            self.leave_at = None;
        } else if self.over_pet || self.over_shell || self.vs.reply.open {
            // The open bar keeps the deck up while the pointer wanders off to type elsewhere.
            self.leave_at = None;
            if self.vs.shell == ShellState::Idle {
                self.vs.shell = shell::next_state(self.vs.shell, ShellEvent::Enter);
            }
        } else if self.vs.shell == ShellState::Hovered {
            let at = *self.leave_at.get_or_insert(now + LEAVE_MS);
            if now >= at {
                self.vs.shell = shell::next_state(self.vs.shell, ShellEvent::Leave);
                self.leave_at = None;
            }
        }
        self.sync_keys();
    }

    fn toggle_stack(&mut self) {
        self.vs.shell = shell::next_state(self.vs.shell, ShellEvent::Toggle);
        self.send_tick();
        self.sync_keys();
    }

    fn sync_keys(&mut self) {
        let on = self.vs.view == ShellView::Deck
            && (self.over_pet || self.over_shell)
            && !self.vs.sim.held
            && !self.vs.menu.open
            && !self.vs.reply.open;
        if on == self.keys_on {
            return;
        }
        self.keys_on = on;
        self.vs.keys_active = on;
        let _ = self.keys.send(KeyMsg::Stack(on));
    }

    // ---- status and tray -------------------------------------------------------------------

    pub fn on_status(&mut self, event: StatusEvent) {
        match event {
            StatusEvent::Mode(mode) => {
                self.source = mode;
                self.send_tray();
            }
            StatusEvent::Activity(activity) => {
                let previous = self.live.clone();
                match activity {
                    Some(activity) => {
                        if !activity.title.is_empty() {
                            self.title = activity.title.clone();
                        }
                        self.live = activity.live.clone();
                    }
                    None => self.live = None,
                }
                let fresh = self.status_seen
                    && shell::live_started_waiting(previous.as_ref(), self.live.as_ref());
                self.status_seen = true;
                self.send_tray();
                self.send_tick();
                if fresh {
                    self.front = 0;
                    self.wake();
                }
            }
            StatusEvent::RunCompleted(run) => {
                if self.cards.add(&run) {
                    let fresh = run.completed_at_ms > self.cards_since;
                    self.refresh_cards();
                    self.send_tray();
                    if fresh {
                        self.front = self
                            .vs
                            .deck()
                            .iter()
                            .position(|card| card.id() == run.run_id)
                            .unwrap_or(0);
                        self.wake();
                    }
                    self.send_tick();
                }
            }
            StatusEvent::Command(outcome) => self.on_command(outcome),
            StatusEvent::Snooze(change) => self.on_snooze(change),
        }
    }

    /// Snooze (#111), from the status source: a thread went to sleep, woke, or stopped being
    /// snoozed. Asleep: its card comes off the stack. A wake: its latest card returns to the front,
    /// unread, with a "Woke" chip, unless T3 Code was already visited at or after the wake (then it
    /// returns quietly or stays dismissed). A visit in T3 Code clears the chip of any card woken at
    /// or before it. A wake that happened while the pet runs opens the stack (its time is after
    /// `cards_since`), and one restored at start-up does not.
    fn on_snooze(&mut self, change: t3pet_core::snooze::SnoozeChange) {
        if change.thread_id.is_empty() {
            return;
        }
        // T3 Code's own word on the thread outranks a snooze still waiting for its answer, so a late
        // yes cannot hide a card that has since woken.
        let waited = self.waiting.len();
        if change.asleep || change.woke_at_ms().is_some() {
            self.waiting
                .retain(|w| w.kind != WaitKind::Snooze || w.thread_id != change.thread_id);
        }
        if self.waiting.len() != waited {
            self.refresh_cards();
            self.send_tray();
            self.send_tick();
        }
        if change.asleep {
            if self.cards.hide(&change.thread_id) {
                self.refresh_cards();
                self.send_tray();
                self.send_tick();
            }
            return;
        }
        let visited = change
            .last_visited_at
            .as_deref()
            .and_then(t3pet_core::snooze::parse_iso_ms);
        if let Some(visited) = visited
            && self.cards.mark_visited(&change.thread_id, visited)
        {
            self.refresh_cards();
            self.send_tick();
        }
        let Some(woke_at) = change.woke_at_ms() else {
            return; // no longer snoozed: nothing to add or clear
        };
        let Some(run) = change.run.as_ref() else {
            return;
        };
        if self
            .cards
            .wake(&change.thread_id, run, woke_at, change.seen)
        {
            let fresh = woke_at > self.cards_since;
            self.refresh_cards();
            self.send_tray();
            if fresh {
                let id = run.run_id.clone();
                self.front = self
                    .vs
                    .deck()
                    .iter()
                    .position(|card| card.id() == id)
                    .unwrap_or(0);
                self.wake();
            }
            self.send_tick();
        }
    }

    /// A Stop or a send answered (or timed out). Success closes the bar and keeps the card; a
    /// refusal shows its reason in the bar, with the typed text still there.
    fn on_command(&mut self, outcome: CommandOutcome) {
        if !matches!(outcome.kind, CommandKind::Settle | CommandKind::Snooze) {
            self.vs.stop_busy = false;
            self.vs.reply.busy = false;
        }
        if outcome.ok && self.mode.is_preview() {
            // The answer was simulated in the app, not sent. Record that on the tray's line, then
            // take the normal success path so the reply bar behaves exactly as it would for real.
            let label = match outcome.kind {
                CommandKind::Stop => "Stop simulated",
                CommandKind::Send => "Reply simulated",
                CommandKind::Settle => "Settle simulated",
                CommandKind::Snooze => "Snooze simulated",
            };
            self.preview_note = Some(format!("{label}: nothing left this app"));
            self.send_tray();
        }
        if matches!(outcome.kind, CommandKind::Settle | CommandKind::Snooze) {
            self.on_answered(outcome);
            return;
        }
        if outcome.ok {
            if outcome.kind == CommandKind::Send {
                self.vs.reply_edit.clear();
            }
            if self.vs.reply.open {
                self.close_reply();
            } else {
                self.send_tick();
            }
            return;
        }
        let message = outcome
            .error
            .unwrap_or_else(|| "T3 Code refused it.".to_owned());
        if !self.vs.reply.open {
            // A failed Stop has no bar of its own; open the card's message bar to say why.
            self.open_reply();
        }
        self.vs.reply.error = Some(message);
        self.send_tick();
    }

    pub fn on_tray(&mut self, command: TrayCommand) {
        let now = now_ms();
        match command {
            TrayCommand::OpenSettings => self.open_settings(),
            TrayCommand::ToggleFollow(on) => self.set_follow(on),
            TrayCommand::ToggleGravity(on) => self.set_gravity(on, now),
            TrayCommand::SetDisplay(mode) => {
                self.settings.display = mode;
                self.save_settings();
                self.last_foreground_ms = 0;
                self.send_tray();
                self.send_tick();
            }
            TrayCommand::PetIt => {
                self.vs.sim.pet_it(now as f64);
                self.send_tick();
            }
            TrayCommand::MarkAllRead => self.mark_all_read(),
            TrayCommand::GoToSleep => {
                self.vs.sim.go_to_sleep(now as f64);
                self.send_tick();
            }
            TrayCommand::ChoosePet(key) => self.choose_pet(key, now),
            TrayCommand::ForceState(state) => {
                self.forced = state.as_deref().and_then(parse_state);
                self.forced_until = self
                    .forced
                    .filter(|s| matches!(s, PetState::Done | PetState::Error))
                    .map(|_| now + FORCED_FLASH_MS);
                self.send_tray();
                self.send_tick();
            }
            TrayCommand::Update(action) => self.on_update_action(action),
            TrayCommand::MenuOpening => {
                self.installed = pet_model::list_pets(&self.mode.pet_roots());
                self.send_tray();
            }
            TrayCommand::Quit => self.quit(),
        }
    }

    /// The tray's updater row runs the same handler as the About pane's button. Before the
    /// settings window is attached there is nobody to run it, so the click is ignored.
    fn on_update_action(&self, action: TrayAction) {
        if self.mode.is_preview() {
            // The tray's updater row does not exist in a preview; refuse it even if one were
            // drawn, so no check, download or restart can start from this path.
            return;
        }
        let Some(window) = &self.settings_window else {
            return;
        };
        window.update(move |window, _| window.on_event(update_event(action)));
    }

    /// Mirrors the settings window's updater state for the tray's row; a change rebuilds the menu.
    pub fn set_update(&mut self, state: UpdateState) {
        if self.update == state {
            return;
        }
        self.update = state;
        self.send_tray();
    }

    /// The tray's whole readable state. The backend skips a rebuild when it is unchanged.
    pub fn tray_state(&self) -> TrayState {
        let state = self.effective_state();
        let head = head_line(state, &self.title);
        let source = if self.mode.is_preview() {
            // Named for what it is, ahead of the source line, so the owner always knows which
            // icon they are about to quit. A simulated command replaces the tail, never hides
            // that the data is sample data.
            match &self.preview_note {
                Some(note) => format!("{} {note}", preview::TRAY_SOURCE),
                None => preview::TRAY_SOURCE.to_owned(),
            }
        } else if self.forced.is_some() {
            if self.test_keys_on() {
                "Forced state (Ctrl+Alt+0 for live)".to_owned()
            } else {
                "Forced state (choose Live T3 status to undo)".to_owned()
            }
        } else {
            match self.source {
                SourceMode::Live => "Live: reading T3 Code state".to_owned(),
                SourceMode::Demo => "Demo mode: no T3 database found".to_owned(),
                SourceMode::Error => "T3 database unreadable, retrying".to_owned(),
            }
        };
        TrayState {
            head,
            source,
            gravity: self.settings.gravity,
            following: self.settings.follow,
            display: self.settings.display,
            unread_count: self.unread_count() as u32,
            installed_pets: self
                .installed
                .iter()
                .map(|pet| (pet.key.clone(), pet.name.clone()))
                .collect(),
            chosen_pet_key: self.chosen_key.clone(),
            forced_state: self.forced.map(|s| s.key().to_owned()),
            test_keys_on: self.test_keys_on(),
            test_key_labels: std::array::from_fn(|i| {
                let (command, _) = settings::TEST_COMMANDS[i];
                (
                    command.to_owned(),
                    settings::accelerator_label(self.settings.test.get(command).unwrap_or("")),
                )
            }),
            update: if self.mode.is_preview() {
                // No updater row in a preview, whatever state a stray event carried in.
                None
            } else {
                self.update.tray()
            },
            preview: if self.mode.is_preview() {
                Some(preview::tray_label())
            } else {
                None
            },
        }
    }

    fn test_keys_on(&self) -> bool {
        self.settings.test_keys || std::env::var("T3PET_TEST_KEYS").is_ok_and(|v| v == "1")
    }

    fn effective_state(&self) -> PetState {
        if let Some(forced) = self.forced {
            return forced;
        }
        match self.live.as_ref().map(|l| l.state) {
            Some(LiveState::Waiting) => PetState::Waiting,
            Some(LiveState::Working) => PetState::Working,
            None => PetState::Idle,
        }
    }

    fn apply_status(&mut self, now: u64) {
        let state = self.effective_state();
        self.vs.sim.set_status(
            state,
            if self.title.is_empty() {
                ""
            } else {
                &self.title
            },
            now as f64,
        );
    }

    fn send_tray(&self) {
        let _ = self
            .backend
            .send(BackendIn::TrayState(Box::new(self.tray_state())));
    }

    // ---- settings and pets -----------------------------------------------------------------

    fn save_settings(&self) {
        if !settings::write_settings(&self.settings_path, &self.settings) {
            eprintln!("t3-pet: could not save settings; the choice lasts until quit");
        }
        self.push_settings();
    }

    /// The app's copy for the settings window: what was saved, the folders found, and the current
    /// pet's frame-rate key and default.
    fn snapshot(&self) -> SettingsSnapshot {
        SettingsSnapshot {
            settings: self.settings.clone(),
            pets: settings_window::tiles(&self.installed),
            chosen: self.chosen_key.clone(),
            pet_name: self.pet_name.clone(),
            fps_key: settings::fps_key_for((!self.pet_builtin).then_some(self.pet_name.as_str())),
            fps_default: self.fps_defaults.first().copied().unwrap_or(8.0).round() as u32,
            system_dark: appearance::system_dark(),
        }
    }

    fn push_settings(&self) {
        let Some(window) = &self.settings_window else {
            return;
        };
        let snapshot = self.snapshot();
        window.update(move |window, _| window.sync(snapshot));
    }

    fn open_settings(&self) {
        self.push_settings();
        if let Some(window) = &self.settings_window {
            window.open();
        }
    }

    /// Replaces the saved settings from the settings window, applies them live and writes them.
    pub fn apply_settings(&mut self, next: Settings) {
        let now = now_ms();
        let old = std::mem::replace(&mut self.settings, next);

        if self.settings.keys != old.keys || self.settings.test != old.test {
            self.sync_key_maps();
        }
        if self.settings.theme != old.theme {
            self.vs.theme = t3pet_ui::tokens::ThemeTokens::for_theme(
                t3pet_core::settings::resolve_theme(self.settings.theme, appearance::system_dark()),
            );
        }
        if self.settings.pet_scale != old.pet_scale {
            self.vs.sim.set_scale(self.settings.pet_scale.value());
        }
        if self.settings.gaze_radius != old.gaze_radius {
            self.vs
                .sim
                .set_gaze_radius(self.settings.gaze_radius as f32);
        }
        if self.settings.idle_delay_ms != old.idle_delay_ms {
            self.vs.sim.set_idle_delay(self.settings.idle_delay_ms);
        }
        if self.settings.gravity != old.gravity {
            self.vs.sim.set_gravity(self.settings.gravity, now as f64);
        }
        if self.settings.follow != old.follow
            || self.settings.gravity != old.gravity
            || self.settings.reduce_motion != old.reduce_motion
        {
            self.vs.sim.set_paused(motion_paused(&self.settings));
        }
        if self.settings.poll_ms != old.poll_ms {
            let _ = self
                .backend
                .send(BackendIn::Poll(self.settings.poll_ms as u64));
        }
        if self.settings.pet_fps != old.pet_fps {
            if self.vs.sprite.metrics.fps.len() == self.fps_defaults.len() {
                self.vs.sprite.metrics.fps = self.fps_defaults.clone();
            }
            apply_fps(
                &mut self.vs.sprite,
                &self.pet_name,
                self.pet_builtin,
                &self.settings,
            );
        }
        if self.settings.show_thought != old.show_thought {
            self.refresh_cards();
        }
        if self.settings.pet != old.pet {
            self.choose_pet(self.settings.pet.clone(), now);
        }
        if self.settings.test_keys != old.test_keys {
            let _ = self.keys.send(KeyMsg::Test(self.test_keys_on()));
        }

        self.save_settings();
        self.send_tray();
        self.send_tick();
    }

    /// The installed folders changed (a pet was removed): rescan, tell the tray and repaint the
    /// picker from this pet's side.
    pub fn pets_changed(&mut self) {
        self.installed = pet_model::list_pets(&self.mode.pet_roots());
        self.send_tray();
        self.push_settings();
    }

    fn sync_key_maps(&self) {
        let Some(app) = &self.app else {
            return;
        };
        let cards = self.settings.keys.clone();
        let test = self.settings.test.clone();
        let stack = self.keys_on;
        let test_on = self.test_keys_on();
        app.update(move |host, _| {
            host.cards = cards;
            host.test = test;
            host.apply_keys(KeyMsg::Stack(false));
            if stack {
                host.apply_keys(KeyMsg::Stack(true));
            }
            host.apply_keys(KeyMsg::Test(false));
            if test_on {
                host.apply_keys(KeyMsg::Test(true));
            }
        });
    }

    fn set_follow(&mut self, on: bool) {
        self.settings.follow = on;
        self.vs.sim.set_paused(motion_paused(&self.settings));
        self.save_settings();
        self.send_tray();
        self.send_tick();
    }

    fn set_gravity(&mut self, on: bool, now: u64) {
        self.settings.gravity = on;
        self.vs.sim.set_gravity(on, now as f64);
        self.vs.sim.set_paused(motion_paused(&self.settings));
        self.save_settings();
        // The snooze menu has no gravity row to redraw.
        if self.vs.menu.open && self.vs.menu.snooze.is_none() {
            let (rows, sub) = self.menu_rows();
            let selected = self.vs.menu.selected;
            self.vs.menu =
                MenuState::open_at(self.vs.menu.anchor.0, self.vs.menu.anchor.1, rows, sub);
            self.vs.menu.selected = selected;
        }
        self.send_tray();
        self.send_tick();
    }

    fn choose_pet(&mut self, key: Option<String>, now: u64) {
        let chosen = load_chosen(key.as_deref(), &self.mode.pet_roots());
        if chosen.key == self.chosen_key && chosen.name == self.pet_name {
            self.send_tray();
            return;
        }
        self.vs.sprite = chosen.sprite;
        self.fps_defaults = self.vs.sprite.metrics.fps.clone();
        apply_fps(
            &mut self.vs.sprite,
            &chosen.name,
            chosen.builtin,
            &self.settings,
        );
        self.vs.sim.set_sheet(Some(self.vs.sprite.metrics.clone()));
        self.chosen_key = chosen.key;
        self.pet_name = chosen.name;
        self.pet_builtin = chosen.builtin;
        self.settings.pet = self.chosen_key.clone();
        self.save_settings();
        self.vs.sim.pet_it(now as f64);
        self.send_tray();
        self.send_tick();
    }

    fn mark_all_read(&mut self) {
        if self.cards.mark_all_read() {
            self.refresh_cards();
            self.send_tray();
            self.send_tick();
        }
    }

    pub fn petit(&mut self) {
        self.vs.sim.pet_it(now_ms() as f64);
        self.send_tick();
    }

    // ---- actions ---------------------------------------------------------------------------

    fn open_app(&self) {
        if self.mode.is_preview() {
            // A preview opens no app, protocol handler or URL: it stays a closed loop.
            eprintln!("t3-pet: {}", preview::OPEN_OFF);
            return;
        }
        lend_foreground(0);
        if let Err(error) = open_protocol_app(&scheme()) {
            eprintln!("t3-pet: {error}");
        }
    }

    fn open_thread(&mut self, thread: &str) -> bool {
        if self.mode.is_preview() {
            eprintln!("t3-pet: {}", preview::OPEN_OFF);
            return false;
        }
        if self.env_id.is_none() {
            self.env_id = read_environment_id();
        }
        let Some(environment) = self.env_id.as_deref() else {
            eprintln!("t3-pet: no environment id, so no thread link");
            return false;
        };
        let Some(link) = build_thread_link(&scheme(), environment, thread) else {
            eprintln!("t3-pet: no usable thread link for {thread}");
            return false;
        };
        lend_foreground(0);
        if let Err(error) = open_url(&link) {
            eprintln!("t3-pet: could not open the thread: {error}");
            return false;
        }
        true
    }

    fn open_card(&mut self, run_id: &str) {
        let Some(card) = self.cards.get(run_id) else {
            return;
        };
        let thread = card.thread_id.clone();
        if self.open_thread(&thread) && self.cards.mark_read(run_id) {
            self.refresh_cards();
            self.send_tray();
            self.send_tick();
        }
    }

    fn open_live(&mut self) {
        if let Some(thread) = self.live.as_ref().and_then(|live| live.thread_id.clone()) {
            self.open_thread(&thread);
        }
    }

    fn dismiss_card(&mut self, run_id: &str) {
        if self.cards.dismiss(run_id) {
            self.refresh_cards();
            self.send_tray();
            self.send_tick();
        }
    }

    /// Settle a card's thread in T3 Code (#252). The card hides at once and is dismissed for good
    /// only when T3 Code says yes.
    fn settle_card(&mut self, run_id: &str) {
        let Some(thread_id) = self.cards.get(run_id).map(|card| card.thread_id.clone()) else {
            return;
        };
        self.wait_for(WaitKind::Settle, run_id, &thread_id);
        let _ = self.backend.send(BackendIn::Settle {
            thread_id,
            run_id: run_id.to_owned(),
        });
    }

    /// Hides a card until T3 Code answers for it.
    fn wait_for(&mut self, kind: WaitKind, run_id: &str, thread_id: &str) {
        self.waiting.push(Waiting {
            kind,
            run_id: run_id.to_owned(),
            thread_id: thread_id.to_owned(),
            since: now_ms(),
        });
        self.refresh_cards();
        self.send_tray();
        self.send_tick();
    }

    /// The snooze menu for a finished card (#253), only while its card is the front one.
    fn open_snooze(&mut self, run_id: &str) {
        let front = self.vs.deck().get(self.vs.front_index()).cloned();
        if !self.can_command
            || self.vs.reply.open
            || front.is_none_or(|card| card.is_live() || card.id() != run_id)
        {
            return;
        }
        self.vs.card_error = None;
        self.show_menu(MenuState::snooze_for(&self.vs, run_id));
    }

    /// Snooze a card's thread in T3 Code. The card hides at once; a card that left the stack while
    /// the menu was open is left alone. `until` is `None` when the local time could not be read.
    fn snooze_card(&mut self, run_id: &str, until: Option<String>) {
        if !self.vs.cards.iter().any(|card| card.id == run_id) {
            return;
        }
        let Some(thread_id) = self.cards.get(run_id).map(|card| card.thread_id.clone()) else {
            return;
        };
        let Some(until) = until else {
            self.command_failed(
                WaitKind::Snooze,
                run_id.to_owned(),
                "could not read the local time",
            );
            self.send_tick();
            return;
        };
        self.wait_for(WaitKind::Snooze, run_id, &thread_id);
        let _ = self.backend.send(BackendIn::Snooze { thread_id, until });
    }

    /// The answer to a settle or a snooze. A yes dismisses the settled card, or takes the snoozed
    /// thread's cards off until it wakes; a refusal brings the card back with the reason. A settle's
    /// answer names its run, a snooze's only its thread.
    fn on_answered(&mut self, outcome: CommandOutcome) {
        let Some(at) = self.waiting.iter().position(|w| match w.kind {
            WaitKind::Settle => {
                outcome.kind == CommandKind::Settle && Some(&w.run_id) == outcome.run_id.as_ref()
            }
            WaitKind::Snooze => {
                outcome.kind == CommandKind::Snooze && w.thread_id == outcome.thread_id
            }
        }) else {
            return;
        };
        let answered = self.waiting.remove(at);
        if outcome.ok {
            match answered.kind {
                WaitKind::Settle => self.cards.dismiss(&answered.run_id),
                WaitKind::Snooze => self.cards.hide(&answered.thread_id),
            };
            self.refresh_cards();
        } else {
            let reason = outcome
                .error
                .unwrap_or_else(|| "T3 Code refused it".to_owned());
            self.command_failed(answered.kind, answered.run_id, &reason);
        }
        self.send_tray();
        self.send_tick();
    }

    fn command_failed(&mut self, kind: WaitKind, run_id: String, reason: &str) {
        self.refresh_cards();
        // Bring it forward, unless that would take a typed reply or a swipe off its card.
        if !self.vs.reply.open
            && self.swipe.is_none()
            && let Some(front) = self.vs.deck().iter().position(|c| c.id() == run_id)
        {
            self.front = front;
            self.vs.front = front;
        }
        let what = match kind {
            WaitKind::Settle => "Not settled",
            WaitKind::Snooze => "Not snoozed",
        };
        self.vs.card_error = Some((run_id, format!("{what}: {reason}")));
    }

    /// Pairing again or Retry replaces the socket and loses its answers, so a command that
    /// hears nothing gives its card back.
    fn expire_waiting(&mut self, now: u64) {
        let (late, waiting) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition::<Vec<_>, _>(|w| now.saturating_sub(w.since) >= GIVE_UP_MS);
        self.waiting = waiting;
        if late.is_empty() {
            return;
        }
        for gone in late {
            self.command_failed(gone.kind, gone.run_id, "no answer");
        }
        self.send_tray();
    }

    fn end_swipe(&mut self) {
        self.swipe = None;
        self.vs.swipe_x = 0.0;
    }

    fn step_card(&mut self, delta: i32) {
        self.front = cards::step_index(self.front, delta, self.vs.deck().len());
        self.send_tick();
    }

    // ---- live commands ---------------------------------------------------------------------

    /// Stop the live card's run. Only with the live socket up and a run to name.
    fn stop_live(&mut self) {
        if !self.can_command || self.vs.stop_busy {
            return;
        }
        let Some(live) = &self.live else {
            return;
        };
        let (Some(thread_id), Some(run_id)) = (live.thread_id.clone(), live.run_id.clone()) else {
            return;
        };
        self.vs.stop_busy = true;
        let _ = self
            .backend
            .send(BackendIn::Interrupt { thread_id, run_id });
        self.send_tick();
    }

    /// Open the follow-up bar on the front card, and take the keys for its field: the pet's global
    /// shortcuts give way until the bar closes.
    fn open_reply(&mut self) {
        if !self.can_command {
            return;
        }
        let front = self.vs.deck().get(self.vs.front_index()).cloned();
        if !cards::followable(front.as_ref()) {
            return;
        }
        self.reply_target =
            front.map(|card| (card.id().to_owned(), card.thread().map(str::to_owned)));
        self.vs.reply.open = true;
        self.vs.reply.busy = false;
        self.vs.reply.error = None;
        self.sync_keys();
        if let Some(overlay) = &self.overlay {
            overlay.request_keys();
        }
        self.send_tick();
    }

    fn close_reply(&mut self) {
        self.vs.reply.open = false;
        self.vs.reply.busy = false;
        self.vs.reply.error = None;
        self.reply_target = None;
        if let Some(overlay) = &self.overlay {
            overlay.release_keys();
        }
        self.send_tick();
        self.sync_keys();
    }

    /// Send the typed text as the chosen action: a Reply on a completed card, a Queue or a Steer on
    /// the live one. The bar stays open with a busy state until the answer arrives.
    fn send_reply(&mut self, mode: ReplyMode) {
        if !self.can_command || self.vs.reply.busy {
            return;
        }
        let text = self.vs.reply_edit.text.trim().to_owned();
        if text.is_empty() {
            return;
        }
        let Some(front) = self.vs.deck().get(self.vs.front_index()).cloned() else {
            return;
        };
        let kind = cards::bar_kind(Some(&front));
        let thread = match &front {
            DeckCard::Live(live) => live.thread_id.clone(),
            DeckCard::Completed(reference) => self
                .cards
                .get(&reference.id)
                .map(|card| card.thread_id.clone()),
        };
        let Some(thread) = thread else {
            return;
        };
        let (follow_up, target_run_id) = match (kind, mode) {
            (cards::BarKind::Reply, ReplyMode::Start) => (FollowUp::Start, None),
            (cards::BarKind::Live, ReplyMode::Queue) => (FollowUp::Queue, None),
            (cards::BarKind::Live, ReplyMode::Steer) => {
                let run_id = self
                    .live
                    .as_ref()
                    .filter(|live| live.thread_id.as_deref() == Some(thread.as_str()))
                    .and_then(|live| live.run_id.clone());
                let Some(run_id) = run_id else {
                    self.vs.reply.error = Some("That thread is not running any more.".to_owned());
                    self.send_tick();
                    return;
                };
                (FollowUp::Steer, Some(run_id))
            }
            _ => return,
        };
        self.vs.reply.busy = true;
        self.vs.reply.error = None;
        let _ = self.backend.send(BackendIn::Dispatch {
            thread_id: thread,
            text,
            follow_up,
            target_run_id,
        });
        self.send_tick();
    }

    fn quit(&mut self) {
        if self.quit {
            return;
        }
        self.quit = true;
        let _ = self.backend.send(BackendIn::Stop);
        if let Some(app) = &self.app {
            app.quit();
        }
    }

    /// Restart to update: `windowed` starts the new exe once this app has quit and released the
    /// single-instance lock, so the new copy does not find a running pet and exit.
    pub fn restart_for_update(&mut self) {
        if self.mode.is_preview() {
            // Restarting is how an update installs itself; a preview never does either.
            return;
        }
        crate::update::request_restart();
        self.quit();
    }

    // ---- the menu --------------------------------------------------------------------------

    fn menu_rows(&self) -> (Vec<shell::MenuRow>, Vec<shell::MenuRow>) {
        let pets: Vec<PetChoice> = self
            .installed
            .iter()
            .map(|pet| PetChoice {
                key: Some(pet.key.clone()),
                name: pet.name.clone(),
            })
            .collect();
        MenuState::build(
            self.settings.follow,
            self.settings.gravity,
            self.unread_count() as u32,
            &pets,
            self.chosen_key.as_deref(),
        )
    }

    fn open_menu(&mut self, x: f32, y: f32) {
        let (rows, sub) = self.menu_rows();
        self.show_menu(MenuState::open_at(x, y, rows, sub));
    }

    fn show_menu(&mut self, menu: MenuState) {
        self.vs.menu = menu;
        let _ = self.keys.send(KeyMsg::Stack(false));
        self.keys_on = false;
        self.vs.keys_active = false;
        let _ = self.keys.send(KeyMsg::Menu(true));
        self.send_tick();
    }

    fn close_menu(&mut self) {
        self.vs.menu.open = false;
        let _ = self.keys.send(KeyMsg::Menu(false));
        self.send_tick();
        self.sync_keys();
    }

    /// A mouse press anywhere on the desktop, in desktop pixels, sampled by the cursor thread
    /// while the menu is open. A click outside this overlay's small window never reaches it, so
    /// this is what closes the menu on a click in another app.
    pub fn on_global_mouse_down(&mut self, cursor: (i32, i32)) {
        if !self.vs.menu.open {
            return;
        }
        let (x, y) = self.local_point(cursor.0, cursor.1);
        if !overlay::menu_contains(&self.vs, x, y) {
            self.close_menu();
        }
    }

    /// Menu keyboard navigation, from the shortcuts bound only while the menu is open.
    pub fn menu_key(&mut self, key: &str) {
        if !self.vs.menu.open {
            return;
        }
        match key {
            "escape" => {
                if self.vs.menu.submenu {
                    self.vs.menu.submenu = false;
                } else {
                    self.close_menu();
                }
            }
            "enter" => {
                let (rows, selected) = if self.vs.menu.submenu {
                    (&self.vs.menu.sub_rows, self.vs.menu.sub_selected)
                } else {
                    (&self.vs.menu.rows, self.vs.menu.selected)
                };
                let Some(row) = rows.get(selected.max(0) as usize).cloned() else {
                    return;
                };
                if row.sep {
                    return;
                }
                if row.id.as_deref() == Some("pet-menu") {
                    self.vs.menu.submenu = true;
                    return;
                }
                if let Some(action) = shell::menu_action(&row) {
                    self.close_menu();
                    self.run_menu_action(&action);
                }
            }
            "up" | "down" => {
                let up = key == "up";
                if self.vs.menu.submenu && !self.vs.menu.sub_rows.is_empty() {
                    let count = self.vs.menu.sub_rows.len() as isize;
                    self.vs.menu.sub_selected =
                        (self.vs.menu.sub_selected + if up { -1 } else { 1 }).rem_euclid(count);
                } else {
                    let count = self.vs.menu.rows.len() as isize;
                    if count > 0 {
                        self.vs.menu.selected =
                            (self.vs.menu.selected + if up { -1 } else { 1 }).rem_euclid(count);
                    }
                }
            }
            _ => {}
        }
        self.send_tick();
    }

    fn run_menu_action(&mut self, action: &MenuAction) {
        match action.id.as_str() {
            "open-app" => self.open_app(),
            "mark-all-read" => self.mark_all_read(),
            "pet" => self.petit(),
            "follow" => self.set_follow(!self.settings.follow),
            "gravity" => self.set_gravity(!self.settings.gravity, now_ms()),
            "settings" => self.open_settings(),
            "quit" => self.quit(),
            "snooze-hour" | "snooze-tomorrow" | "snooze-forever" => {
                let Some(run_id) = self.vs.menu.snooze.take() else {
                    return;
                };
                let until = snooze_until(&action.id, now_ms());
                self.snooze_card(&run_id, until);
            }
            id if id.starts_with("pet:") => self.choose_pet(action.pet_key.clone(), now_ms()),
            _ => {}
        }
    }

    // ---- the global keys -------------------------------------------------------------------

    /// One action from the hover-scoped card keys, the menu's keys or the test keys.
    pub fn key_action(&mut self, action: &str) {
        if let Some(menu) = action.strip_prefix("menu:") {
            self.menu_key(menu);
            return;
        }
        if let Some(test) = action.strip_prefix("test:") {
            self.on_tray(TrayCommand::ForceState(
                (test != "live").then(|| test.to_owned()),
            ));
            return;
        }
        if !self.keys_on {
            return;
        }
        match action {
            "prev" => self.step_card(-1),
            "next" => self.step_card(1),
            _ => {
                let front = self.vs.deck().get(self.front).cloned();
                match cards::key_effect(action, front.as_ref()) {
                    Some(cards::KeyEffect::Live) => self.open_live(),
                    Some(cards::KeyEffect::Open) => {
                        if let Some(card) = front.as_ref().map(|c| c.id().to_owned()) {
                            self.open_card(&card);
                        }
                    }
                    Some(cards::KeyEffect::Settle) => {
                        if let Some(card) = front.as_ref().map(|c| c.id().to_owned()) {
                            self.dismiss_card(&card);
                        }
                    }
                    None => {}
                }
            }
        }
    }

    // ---- the overlay's events ---------------------------------------------------------------

    pub fn on_event(&mut self, event: OverlayEvent) {
        let now = now_ms();
        match event {
            OverlayEvent::PetPointerDown(x, y) => {
                // The press carries its real work-area point; moving the pointer to the pet's
                // centre here made the next motion look like a jump and snapped the pet.
                self.vs.sim.pointer_move(x, y, now as f64);
                self.vs.sim.pointer_down(now as f64);
                self.send_tick();
            }
            OverlayEvent::PetPointerMove(x, y) => {
                self.vs.sim.pointer_move(x, y, now as f64);
                self.send_tick();
            }
            OverlayEvent::PetPointerUp => {
                self.vs.sim.pointer_up(now as f64);
                self.send_tick();
            }
            OverlayEvent::PetRightClick(x, y) => self.open_menu(x, y),
            OverlayEvent::PetHover(on) => {
                self.over_pet = on;
                self.refresh_shell(now);
                self.send_tick();
            }
            OverlayEvent::ShellHover(on) => {
                self.over_shell = on;
                self.refresh_shell(now);
                self.send_tick();
            }
            OverlayEvent::OpenT3App => self.open_app(),
            OverlayEvent::ToggleStack => self.toggle_stack(),
            OverlayEvent::OpenSettings => self.open_settings(),
            OverlayEvent::OpenCard(id) => self.open_card(&id),
            OverlayEvent::OpenLive => self.open_live(),
            OverlayEvent::DismissCard(id) => self.dismiss_card(&id),
            OverlayEvent::StepCard(delta) => self.step_card(delta),
            OverlayEvent::BringCardToFront(index) => {
                self.front = index;
                self.send_tick();
            }
            OverlayEvent::SwipeStart => {
                self.vs.swipe_x = 0.0;
                self.vs.card_error = None;
                self.swipe = self.vs.deck().get(self.front).map(|card| CardSwipe {
                    card: card.id().to_owned(),
                    track: cards::SwipeTracker::start(now),
                });
            }
            OverlayEvent::SwipeMove(dx) => {
                if let Some(swipe) = &mut self.swipe {
                    swipe.track.moved(dx, now);
                    self.vs.swipe_x = dx;
                    self.send_tick();
                }
            }
            OverlayEvent::SwipeEnd(dx) => {
                let swipe = self.swipe.take();
                self.vs.swipe_x = 0.0;
                // Only the card the swipe started on: a new card may have come to the front.
                if let Some(swipe) = swipe
                    && let Some(front) = self.vs.deck().get(self.front)
                    && front.id() == swipe.card
                    && !front.is_live()
                {
                    let end = swipe.track.released(dx, now);
                    match cards::swipe_outcome(&end, self.can_command) {
                        cards::SwipeOutcome::Settle => self.settle_card(&swipe.card),
                        cards::SwipeOutcome::Dismiss => self.dismiss_card(&swipe.card),
                        cards::SwipeOutcome::Snap => {}
                    }
                }
                self.send_tick();
            }
            OverlayEvent::SwipeCancel => {
                self.end_swipe();
                self.send_tick();
            }
            OverlayEvent::MenuPick(action) => {
                self.close_menu();
                self.run_menu_action(&action);
            }
            OverlayEvent::MenuHover(index) => {
                if index >= self.vs.menu.rows.len() {
                    self.vs.menu.sub_selected = (index - self.vs.menu.rows.len()) as isize;
                } else {
                    self.vs.menu.selected = index as isize;
                    self.vs.menu.submenu = self.vs.menu.rows[index]
                        .id
                        .as_deref()
                        .is_some_and(|id| id == "pet-menu");
                }
                self.send_tick();
            }
            OverlayEvent::MenuSubmenu(open) => {
                self.vs.menu.submenu = open;
                self.send_tick();
            }
            OverlayEvent::MenuClose => self.close_menu(),
            OverlayEvent::StopLive => self.stop_live(),
            OverlayEvent::SnoozeOpen(id) => self.open_snooze(&id),
            OverlayEvent::ReplyOpen => self.open_reply(),
            OverlayEvent::ReplyClose => self.close_reply(),
            OverlayEvent::ReplySend(mode) => self.send_reply(mode),
        }
    }
}

/// A drag on one card.
struct CardSwipe {
    card: String,
    track: cards::SwipeTracker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WaitKind {
    Settle,
    Snooze,
}

/// A card waiting for T3 Code's answer to its settle or snooze.
struct Waiting {
    kind: WaitKind,
    run_id: String,
    thread_id: String,
    since: u64,
}

/// When a snooze menu row wakes the thread, as T3 Code's ISO time. `None` for another row, or when
/// the system cannot say what tomorrow 09:00 is here.
fn snooze_until(row: &str, now: u64) -> Option<String> {
    match row {
        "snooze-hour" => Some(format_iso(now + 60 * 60 * 1_000)),
        "snooze-tomorrow" => tomorrow_at_nine(now).map(format_iso),
        "snooze-forever" => Some(t3pet_core::INDEFINITE_SNOOZE_UNTIL.to_owned()),
        _ => None,
    }
}

/// How long to wait for that answer: longer than the live source's own 5 s request timeout, which
/// normally answers first.
const GIVE_UP_MS: u64 = 8_000;

fn head_line(state: PetState, title: &str) -> String {
    let label = if state == PetState::Waiting {
        "Waiting on you"
    } else {
        state.label()
    };
    let mut head = format!("T3: {label}");
    if !title.is_empty() && state != PetState::Idle {
        head.push_str(&format!(" — {title}"));
    }
    head
}

fn parse_state(key: &str) -> Option<PetState> {
    Some(match key {
        "idle" => PetState::Idle,
        "working" => PetState::Working,
        "waiting" => PetState::Waiting,
        "done" => PetState::Done,
        "error" => PetState::Error,
        _ => return None,
    })
}

fn scheme() -> String {
    std::env::var("T3PET_SCHEME").unwrap_or_else(|_| "t3code".to_owned())
}

/// Whether the simulation itself is moving fast enough that only a 60 Hz tick looks right.
fn sim_smooth(sim: &PetSimulation) -> bool {
    sim.held || sim.moving() || sim.vx.abs() > 0.1 || sim.vy.abs() > 0.1 || sim.chasing
}

/// The cursor thread's tick rate: 2 = 60 Hz motion, 0 = resting on the slow timer, 1 = the
/// spritesheet's own frame timer.
fn phase_for(sim: &PetSimulation, smooth: bool) -> u8 {
    if sim.held || smooth {
        2
    } else if sim.is_resting() && sim.mode == Mode::Ground {
        0
    } else {
        1
    }
}

/// One pet load's result: the sprite, the menu key (None for Pip or a folder path) and its name.
pub struct Chosen {
    pub sprite: LoadedSprite,
    pub key: Option<String>,
    pub name: String,
    pub builtin: bool,
}

pub fn load_chosen(spec: Option<&str>, roots: &[PathBuf]) -> Chosen {
    if let Some(spec) = spec {
        match pet_model::resolve_pet(spec, roots) {
            Ok(pet) => {
                let sheet = pet.bytes.as_deref().unwrap_or_default();
                let gaze = pet.gaze.as_ref().and_then(|g| g.bytes.as_deref());
                match LoadedSprite::load(sheet, gaze, b"{}") {
                    Ok(mut sprite) => {
                        if sprite.metrics.fps.len() == pet.fps.len() {
                            sprite.metrics.fps = pet.fps;
                        }
                        return Chosen {
                            sprite,
                            key: pet_model::valid_pet_key(spec).then(|| spec.to_owned()),
                            name: pet.name,
                            builtin: false,
                        };
                    }
                    Err(error) => eprintln!("t3-pet: pet \"{spec}\" not used: {error}; using Pip"),
                }
            }
            Err(error) => eprintln!("t3-pet: pet \"{spec}\" not used: {error}; using Pip"),
        }
    }
    Chosen {
        sprite: LoadedSprite::pip(),
        key: None,
        name: "Pip".to_owned(),
        builtin: true,
    }
}

/// The saved frame rate for this pet, applied to every row.
pub fn apply_fps(sprite: &mut LoadedSprite, name: &str, builtin: bool, saved: &Settings) {
    let key = settings::fps_key_for((!builtin).then_some(name));
    let fps = settings::pet_fps_for(&saved.pet_fps, &key).map(i64::from);
    let rows = sprite.metrics.fps.len();
    sprite.metrics.fps = pet_model::override_fps(Some(&sprite.metrics.fps), rows, fps);
}

#[cfg(test)]
mod tests {
    use super::*;
    use t3pet_core::pet_model::FrameBox;
    use t3pet_core::physics::{GazeKind, SheetMetrics};

    fn sheet() -> SheetMetrics {
        SheetMetrics {
            frames: vec![4; 9],
            fps: vec![8.0; 9],
            bounds: FrameBox {
                left: 20,
                right: 170,
                top: 10,
                bottom: 200,
            },
            gaze: GazeKind::Grid,
        }
    }

    fn grounded() -> PetSimulation {
        let mut sim = PetSimulation::new();
        sim.set_sheet(Some(sheet()));
        sim.set_bounds(1200.0, 800.0, ChangeReason::Switch, 0.0);
        sim.x = 600.0;
        sim.mode = Mode::Ground;
        sim.alt = 0.0;
        sim
    }

    #[test]
    fn a_moving_pet_asks_for_sixty_hertz() {
        let mut sim = grounded();
        // A fall from the sky.
        sim.mode = Mode::Fall;
        sim.alt = 200.0;
        sim.vy = 100.0;
        assert_eq!(phase_for(&sim, sim_smooth(&sim)), 2, "a fall");

        // A slow walk is still motion, not the spritesheet's 8 fps timer.
        sim.mode = Mode::Ground;
        sim.alt = 0.0;
        sim.vy = 0.0;
        sim.vx = 0.2;
        sim.frame.resting = true;
        assert_eq!(phase_for(&sim, sim_smooth(&sim)), 2, "a slow walk");

        // Held in the hand.
        sim.vx = 0.0;
        sim.held = true;
        assert_eq!(phase_for(&sim, sim_smooth(&sim)), 2, "in the hand");

        // A resting ground pet sleeps on the slow timer.
        sim.held = false;
        assert_eq!(phase_for(&sim, sim_smooth(&sim)), 0, "at rest");

        // An idle animation that has not rested keeps its own frame timer.
        sim.frame.resting = false;
        assert_eq!(phase_for(&sim, sim_smooth(&sim)), 1, "the anim timer");

        // Floating is motion while it drifts, and the open menu always asks for 60 Hz.
        sim.mode = Mode::Float;
        assert_eq!(phase_for(&sim, sim_smooth(&sim)), 2, "a float");
        sim.asleep = true;
        assert!(!sim_smooth(&sim), "an asleep float holds still");
        assert_eq!(phase_for(&sim, true), 2, "the open menu");
    }

    #[test]
    fn pressing_the_pet_uses_the_real_pointer_and_never_snaps_it() {
        let mut sim = grounded();
        let b = sim.pet_box(false);
        // The frame's transparent margin: two points left of the painted body.
        sim.pointer_move(b.l - 2.0, (b.t + b.b) / 2.0, 1_000.0);
        assert!(!sim.pointer_down(1_000.0), "the margin is not a grab");

        // A press just inside the painted body: the pet holds still and the pointer stays put.
        let b = sim.pet_box(false);
        let (px, py) = (b.l + 4.0, b.t + 4.0);
        let (x0, alt0) = (sim.x, sim.alt);
        sim.pointer_move(px, py, 1_100.0);
        assert!(sim.pointer_down(1_100.0), "the pet is a grab");
        assert_eq!(
            (sim.x, sim.alt),
            (x0, alt0),
            "a press must not move the pet"
        );
        assert_eq!((sim.cursor.x, sim.cursor.y), (px, py), "the real pointer");
    }

    fn monitor(bounds: DisplayRect, work_area: DisplayRect, scale: f64) -> MonitorInfo {
        MonitorInfo {
            id: 1,
            bounds,
            work_area,
            scale,
        }
    }

    #[test]
    fn a_viewport_box_is_placed_off_the_work_area_at_every_scale() {
        // Rune measures a `Rect` from the full display, so the work area's own logical offset is
        // added to the box's position within it. No scale is applied to the box: it is DIP.
        let viewport = RectF::new(40.0, 300.0, 260.0, 400.0);
        let at_100 = monitor(
            DisplayRect::new(0, 0.0, 0.0, 1920.0, 1080.0),
            DisplayRect::new(0, 0.0, 0.0, 1920.0, 1040.0),
            1.0,
        );
        assert_eq!(
            viewport_placement(&at_100, viewport),
            (40.0, 300.0, 260.0, 400.0)
        );
        // 150% with a top taskbar 40 physical px high: the work area starts 26.67 logical points
        // down the display, and the box is added to that.
        let at_150 = monitor(
            DisplayRect::new(0, 0.0, 0.0, 3840.0, 2160.0),
            DisplayRect::new(0, 0.0, 40.0, 3840.0, 2120.0),
            1.5,
        );
        let (x, y, w, h) = viewport_placement(&at_150, viewport);
        assert!((x - 40.0).abs() < 0.01, "{x}");
        assert!((y - (40.0 / 1.5 + 300.0)).abs() < 0.01, "{y}");
        assert_eq!((w, h), (260.0, 400.0));
        // A monitor left of the primary with a left taskbar: its own origin's offset, not the
        // desktop's.
        let offset = monitor(
            DisplayRect::new(1, -1920.0, 0.0, 1920.0, 1080.0),
            DisplayRect::new(1, -1872.0, 0.0, 1872.0, 1040.0),
            1.0,
        );
        assert_eq!(
            viewport_placement(&offset, viewport),
            (88.0, 300.0, 260.0, 400.0)
        );
    }

    #[test]
    fn the_first_window_is_the_pet_not_the_work_area() {
        let displays = vec![monitor(
            DisplayRect::new(0, 0.0, 0.0, 1920.0, 1080.0),
            DisplayRect::new(0, 0.0, 0.0, 1920.0, 1040.0),
            1.0,
        )];
        let mut pet = test_pet(displays, 0);
        let (_, _, w, h) = pet.initial_placement(&monitor(
            DisplayRect::new(0, 0.0, 0.0, 1920.0, 1080.0),
            DisplayRect::new(0, 0.0, 0.0, 1920.0, 1040.0),
            1.0,
        ));
        // The pet at the default scale draws in a box well inside the 1920 by 1040 work area, so
        // the window starts there rather than covering it, and the first frame agrees.
        let (work_w, work_h) = pet.vs.work;
        assert!(
            w < work_w && h < work_h,
            "a pet-sized window, not {w} by {h}"
        );
        assert_eq!(pet.sizer.size(), Some((w, h)), "the first frame agrees");
    }

    #[test]
    fn a_pending_shrink_wakes_an_idle_pet_for_its_deadline() {
        let displays = vec![monitor(
            DisplayRect::new(0, 0.0, 0.0, 1920.0, 1080.0),
            DisplayRect::new(0, 0.0, 0.0, 1920.0, 1040.0),
            1.0,
        )];
        let mut pet = test_pet(displays, 0);
        // Make the pet rest on the ground with a long pause, so the shrink's deadline, not the
        // pet's next animation frame, decides when the idle pet wakes.
        pet.vs.sim.mode = Mode::Ground;
        pet.vs.sim.frame.resting = true;
        pet.vs.sim.frame.wait_ms = 5_000.0;
        pet.sizer = ViewportSizer::start_at((300.0, 600.0));
        // A smaller size queues a shrink; with no other motion, the next frame is its deadline.
        let now = 1_000;
        assert_eq!(pet.sizer.step((120.0, 200.0), now, false), (300.0, 600.0));
        let next = pet.next_wake_ms(now);
        assert_eq!(next, physics::VIEWPORT_SHRINK_MS, "woken at the deadline");
        // With no pending shrink the pet's own pause decides the frame.
        pet.sizer = ViewportSizer::start_at((120.0, 200.0));
        assert_eq!(
            pet.next_wake_ms(now),
            pet.vs.sim.next_wake_ms().ceil().max(1.0) as u64
        );
    }

    /// A pet with no overlay, enough for the box and wake maths.
    fn test_pet(displays: Vec<MonitorInfo>, display: usize) -> Pet {
        test_pet_in(preview::Mode::Production, displays, display)
    }

    fn test_pet_in(mode: preview::Mode, displays: Vec<MonitorInfo>, display: usize) -> Pet {
        let (backend, _rx) = std::sync::mpsc::channel();
        let (keys, _krx) = std::sync::mpsc::channel();
        let (tick, _trx) = std::sync::mpsc::sync_channel(1);
        Pet::new(
            LoadedSprite::pip(),
            Settings::default(),
            mode,
            None,
            "Pip".to_owned(),
            true,
            Vec::new(),
            CardStore::with_clock(None, cards::CAP, || 0),
            PathBuf::from("settings.json"),
            Vec::new(),
            None,
            displays,
            display,
            backend,
            keys,
            tick,
            Arc::new(std::sync::atomic::AtomicU8::new(1)),
            Arc::new(std::sync::atomic::AtomicU64::new(0)),
            Arc::new(AtomicBool::new(false)),
        )
    }

    #[test]
    fn the_overlay_covers_the_work_area_in_logical_points() {
        let at_100 = monitor(
            DisplayRect::new(0, 0.0, 0.0, 1920.0, 1080.0),
            DisplayRect::new(0, 0.0, 0.0, 1920.0, 1040.0),
            1.0,
        );
        assert_eq!(work_area_placement(&at_100), (0.0, 0.0, 1920.0, 1040.0));

        let at_125 = monitor(
            DisplayRect::new(0, 0.0, 0.0, 2560.0, 1440.0),
            DisplayRect::new(0, 0.0, 0.0, 2560.0, 1400.0),
            1.25,
        );
        let (x, y, w, h) = work_area_placement(&at_125);
        assert!((x, y, w) == (0.0, 0.0, 2048.0));
        assert!((h - 1120.0).abs() < 0.01, "{h}");

        let at_150 = monitor(
            DisplayRect::new(0, 0.0, 0.0, 3840.0, 2160.0),
            DisplayRect::new(0, 0.0, 0.0, 3840.0, 2120.0),
            1.5,
        );
        let (_, _, w, h) = work_area_placement(&at_150);
        assert!((w - 2560.0).abs() < 0.01 && (h - 1413.3333).abs() < 0.01);

        // A monitor left of the primary with a left and top taskbar: the rect is measured from
        // that display's own origin, not from the desktop's or the work area's.
        let offset = monitor(
            DisplayRect::new(1, -1920.0, 0.0, 1920.0, 1080.0),
            DisplayRect::new(1, -1872.0, 40.0, 1872.0, 1040.0),
            1.0,
        );
        assert_eq!(work_area_placement(&offset), (48.0, 40.0, 1872.0, 1040.0));
    }

    #[test]
    fn forced_states_parse_and_unknown_ones_fall_back_to_live() {
        assert_eq!(parse_state("waiting"), Some(PetState::Waiting));
        assert_eq!(parse_state("done"), Some(PetState::Done));
        assert_eq!(parse_state("live"), None);
        assert_eq!(parse_state("nonsense"), None);
    }

    #[test]
    fn reduce_motion_pauses_the_pet_without_touching_follow_or_gravity() {
        let mut settings = Settings {
            follow: true,
            gravity: true,
            ..Settings::default()
        };
        assert!(!motion_paused(&settings));
        settings.reduce_motion = true;
        assert!(motion_paused(&settings));
        assert!(
            settings.follow && settings.gravity,
            "the saved choice stays"
        );
    }

    #[test]
    fn a_reduced_motion_spinner_keeps_the_frames_coming() {
        let mut vs = OverlayViewState::new(LoadedSprite::pip());
        vs.live = Some(LiveCard {
            state: LiveState::Working,
            ..LiveCard::default()
        });
        vs.reduced_motion = true;
        for view in [ShellView::Pill, ShellView::Deck] {
            vs.view = view;
            assert!(spinner_needs_frames(&vs), "{view:?} shows a spinner");
        }
        vs.view = ShellView::None;
        assert!(!spinner_needs_frames(&vs), "no spinner on screen");
        vs.view = ShellView::Pill;
        vs.reduced_motion = false;
        assert!(!spinner_needs_frames(&vs), "the Rune loop drives it");
    }

    /// A profile built without touching the disk: only the fields the guards read matter.
    fn preview_mode() -> preview::Mode {
        let root = PathBuf::from(r"C:\Temp\t3pet-native-preview-test");
        preview::Mode::Preview(std::sync::Arc::new(preview::Profile {
            root: root.clone(),
            home: root.join("home"),
            appdata: root.join("appdata"),
            local_appdata: root.join("localappdata"),
            pets: root.join("pets"),
            state_db: root.join(r"home\.t3\userdata\statev2.sqlite"),
            environment_id_file: root.join(r"home\.t3\userdata\environment-id"),
            pet_roots: vec![root.join("pets"), root.join(r"home\.codex\pets")],
        }))
    }

    fn one_display() -> Vec<MonitorInfo> {
        vec![monitor(
            DisplayRect::new(0, 0.0, 0.0, 1920.0, 1080.0),
            DisplayRect::new(0, 0.0, 0.0, 1920.0, 1040.0),
            1.0,
        )]
    }

    #[test]
    fn a_preview_labels_its_tray_and_refuses_to_open_anything() {
        let mut pet = test_pet_in(preview_mode(), one_display(), 0);
        let state = pet.tray_state();
        assert_eq!(
            state.preview.as_deref(),
            Some("t3-pet-preview (preview, sample data)")
        );
        assert!(state.source.starts_with(preview::TRAY_SOURCE));
        assert!(
            state.update.is_none(),
            "a preview never offers an update row, whatever leaked in"
        );

        // Opening a thread is refused before the environment id is looked for: a preview never
        // reads a real user-data file or hands a link to the shell.
        assert!(!pet.open_thread("thread-1"), "a preview opens no thread");
        assert!(!pet.open_thread(""), "not even an empty one");
    }

    #[test]
    fn production_keeps_its_tray_line_and_adds_no_preview_row() {
        let pet = test_pet(one_display(), 0);
        let state = pet.tray_state();
        assert!(state.preview.is_none());
        assert!(!state.source.starts_with(preview::TRAY_SOURCE));
    }

    #[test]
    fn a_simulated_command_is_never_reported_as_a_real_send() {
        let mut pet = test_pet_in(preview_mode(), one_display(), 0);
        pet.on_command(CommandOutcome {
            kind: CommandKind::Send,
            thread_id: "thread-1".to_owned(),
            run_id: None,
            ok: true,
            error: None,
        });
        let source = pet.tray_state().source;
        assert!(source.starts_with(preview::TRAY_SOURCE), "{source}");
        assert!(source.contains("Reply simulated"), "{source}");
        assert!(source.contains("nothing left this app"), "{source}");
    }

    /// A pet with two finished cards, `run-2` at the front, and the backend's end of its channel.
    fn pet_with_cards(
        can_command: bool,
    ) -> (Pet, std::sync::mpsc::Receiver<crate::backend::BackendIn>) {
        let mut pet = test_pet(one_display(), 0);
        let (tx, rx) = std::sync::mpsc::channel();
        pet.backend = tx;
        for n in 1..=2u64 {
            pet.cards.add(&cards::CompletedRun::new(
                format!("run-{n}"),
                format!("thread-{n}"),
                format!("Card {n}"),
                cards::RunOutcome::Completed,
                n * 1_000,
                "",
            ));
        }
        pet.refresh_cards();
        pet.front = 0;
        pet.can_command = can_command;
        while rx.try_recv().is_ok() {}
        (pet, rx)
    }

    fn swipe(pet: &mut Pet, dx: f32) {
        pet.on_event(OverlayEvent::SwipeStart);
        pet.on_event(OverlayEvent::SwipeMove(dx));
        pet.on_event(OverlayEvent::SwipeEnd(dx));
    }

    fn settles(rx: &std::sync::mpsc::Receiver<BackendIn>) -> Vec<(String, String)> {
        rx.try_iter()
            .filter_map(|message| match message {
                BackendIn::Settle { thread_id, run_id } => Some((thread_id, run_id)),
                _ => None,
            })
            .collect()
    }

    fn shown(pet: &Pet) -> Vec<String> {
        pet.vs.cards.iter().map(|card| card.id.clone()).collect()
    }

    fn settle_answer(run: &str, error: Option<&str>) -> StatusEvent {
        StatusEvent::Command(CommandOutcome {
            kind: CommandKind::Settle,
            thread_id: run.replace("run", "thread"),
            run_id: Some(run.to_owned()),
            ok: error.is_none(),
            error: error.map(str::to_owned),
        })
    }

    #[test]
    fn a_right_swipe_settles_the_card_and_a_yes_dismisses_it() {
        let (mut pet, rx) = pet_with_cards(true);
        swipe(&mut pet, 120.0);
        assert_eq!(
            settles(&rx),
            [("thread-2".to_owned(), "run-2".to_owned())],
            "the card's thread and its latest run"
        );
        assert_eq!(shown(&pet), ["run-1"], "hidden while it waits");
        assert_eq!(pet.vs.unread, 1);
        assert!(pet.cards.get("run-2").is_some(), "but not dismissed yet");

        pet.on_status(settle_answer("run-2", None));
        assert!(pet.cards.get("run-2").is_none());
        assert!(pet.waiting.is_empty());
        assert!(pet.vs.card_error.is_none());
    }

    #[test]
    fn a_refused_settle_brings_the_card_back_with_the_reason() {
        let (mut pet, _rx) = pet_with_cards(true);
        pet.vs.stop_busy = true;
        swipe(&mut pet, 120.0);
        pet.on_status(settle_answer("run-2", Some("T3 Code refused it")));
        assert_eq!(shown(&pet), ["run-2", "run-1"]);
        assert_eq!(pet.front, 0);
        assert_eq!(
            pet.vs.card_error,
            Some((
                "run-2".to_owned(),
                "Not settled: T3 Code refused it".to_owned()
            ))
        );
        assert!(!pet.vs.reply.open, "no message bar for a settle");
        assert!(pet.vs.stop_busy, "another card's Stop still waits");
    }

    #[test]
    fn two_settles_on_one_thread_each_take_their_own_answer() {
        let (mut pet, rx) = pet_with_cards(true);
        swipe(&mut pet, 120.0);
        // The thread finishes another run before T3 Code answers, and that card is swiped too.
        pet.cards.add(&cards::CompletedRun::new(
            "run-3",
            "thread-2",
            "Card 3",
            cards::RunOutcome::Completed,
            3_000,
            "",
        ));
        pet.refresh_cards();
        pet.front = 0;
        swipe(&mut pet, 120.0);
        assert_eq!(settles(&rx).len(), 2);

        // The newer settle is answered first; the older one never is.
        let mut newer = settle_answer("run-3", None);
        if let StatusEvent::Command(outcome) = &mut newer {
            outcome.thread_id = "thread-2".to_owned();
        }
        pet.on_status(newer);
        assert!(pet.cards.get("run-3").is_none(), "settled for good");
        assert_eq!(pet.waiting.len(), 1);
        assert_eq!(pet.waiting[0].run_id, "run-2");

        let since = pet.waiting[0].since;
        pet.expire_waiting(since + GIVE_UP_MS);
        assert_eq!(shown(&pet), ["run-1"], "neither card comes back");
    }

    #[test]
    fn a_settle_that_hears_nothing_gives_its_card_back() {
        let (mut pet, _rx) = pet_with_cards(true);
        swipe(&mut pet, 120.0);
        let since = pet.waiting[0].since;
        pet.expire_waiting(since + GIVE_UP_MS - 1);
        assert_eq!(shown(&pet), ["run-1"]);
        assert!(pet.next_wake_ms(since) <= GIVE_UP_MS);
        pet.expire_waiting(since + GIVE_UP_MS);
        assert_eq!(shown(&pet), ["run-2", "run-1"]);
        assert!(pet.vs.card_error.is_some());
    }

    fn pick_snooze(pet: &mut Pet, run: &str, row: &str) {
        pet.on_event(OverlayEvent::SnoozeOpen(run.to_owned()));
        assert!(pet.vs.menu.open, "the snooze menu for {run}");
        pet.on_event(OverlayEvent::MenuPick(MenuAction {
            id: row.to_owned(),
            pet_key: None,
        }));
    }

    fn snoozes(rx: &std::sync::mpsc::Receiver<BackendIn>) -> Vec<(String, String)> {
        rx.try_iter()
            .filter_map(|message| match message {
                BackendIn::Snooze { thread_id, until } => Some((thread_id, until)),
                _ => None,
            })
            .collect()
    }

    fn snooze_answer(thread: &str, error: Option<&str>) -> StatusEvent {
        StatusEvent::Command(CommandOutcome {
            kind: CommandKind::Snooze,
            thread_id: thread.to_owned(),
            run_id: None,
            ok: error.is_none(),
            error: error.map(str::to_owned),
        })
    }

    fn snooze_change(thread: &str, woke_at: Option<&str>) -> StatusEvent {
        StatusEvent::Snooze(t3pet_core::snooze::SnoozeChange {
            thread_id: thread.to_owned(),
            title: String::new(),
            asleep: woke_at.is_none(),
            woke_at: woke_at.map(str::to_owned),
            seen: false,
            last_visited_at: None,
            run: woke_at.map(|_| {
                cards::CompletedRun::new(
                    "run-2",
                    thread,
                    "Card 2",
                    cards::RunOutcome::Completed,
                    2_000,
                    "",
                )
            }),
        })
    }

    #[test]
    fn a_snooze_hides_the_card_and_a_yes_leaves_it_able_to_wake() {
        let (mut pet, rx) = pet_with_cards(true);
        pick_snooze(&mut pet, "run-2", "snooze-forever");
        assert!(!pet.vs.menu.open);
        assert_eq!(
            snoozes(&rx),
            [(
                "thread-2".to_owned(),
                t3pet_core::INDEFINITE_SNOOZE_UNTIL.to_owned()
            )]
        );
        assert_eq!(shown(&pet), ["run-1"], "hidden while it waits");
        assert_eq!(pet.vs.unread, 1);

        pet.on_status(snooze_answer("thread-2", None));
        assert!(pet.waiting.is_empty());
        assert_eq!(shown(&pet), ["run-1"]);

        // Off the stack, not dismissed: the thread brings its card back when it wakes.
        pet.on_status(snooze_change("thread-2", Some("2026-12-22T10:00:00.000Z")));
        assert_eq!(shown(&pet), ["run-2", "run-1"]);
    }

    #[test]
    fn a_refused_or_unanswered_snooze_brings_the_card_back_with_the_reason() {
        let (mut pet, _rx) = pet_with_cards(true);
        pet.vs.stop_busy = true;
        pick_snooze(&mut pet, "run-2", "snooze-hour");
        pet.on_status(snooze_answer("thread-2", Some("T3 Code refused it")));
        assert_eq!(shown(&pet), ["run-2", "run-1"]);
        assert_eq!(
            pet.vs.card_error,
            Some((
                "run-2".to_owned(),
                "Not snoozed: T3 Code refused it".to_owned()
            ))
        );
        assert!(!pet.vs.reply.open, "no message bar for a snooze");
        assert!(pet.vs.stop_busy, "another card's Stop still waits");

        pick_snooze(&mut pet, "run-2", "snooze-hour");
        assert!(pet.vs.card_error.is_none(), "cleared by the next press");
        let since = pet.waiting[0].since;
        pet.expire_waiting(since + GIVE_UP_MS);
        assert_eq!(shown(&pet), ["run-2", "run-1"]);
        assert!(pet.vs.card_error.is_some());
    }

    #[test]
    fn a_late_yes_does_not_hide_a_card_that_already_woke() {
        let (mut pet, _rx) = pet_with_cards(true);
        pick_snooze(&mut pet, "run-2", "snooze-hour");
        pet.on_status(snooze_change("thread-2", None));
        assert!(pet.waiting.is_empty(), "T3 Code said it is asleep");
        assert_eq!(shown(&pet), ["run-1"]);
        pet.on_status(snooze_change("thread-2", Some("2026-12-22T10:00:00.000Z")));
        pet.on_status(snooze_answer("thread-2", None));
        assert_eq!(shown(&pet), ["run-2", "run-1"]);
    }

    #[test]
    fn a_waiting_snooze_hides_every_card_of_its_thread_and_ignores_a_settle_answer() {
        let (mut pet, _rx) = pet_with_cards(true);
        pick_snooze(&mut pet, "run-2", "snooze-hour");
        pet.cards.add(&cards::CompletedRun::new(
            "run-3",
            "thread-2",
            "Card 3",
            cards::RunOutcome::Completed,
            3_000,
            "",
        ));
        pet.refresh_cards();
        assert_eq!(shown(&pet), ["run-1"]);
        assert_eq!(pet.unread_count(), 1);
        pet.on_status(settle_answer("run-2", None));
        assert_eq!(pet.waiting.len(), 1, "a settle's answer is not a snooze's");
    }

    #[test]
    fn the_snooze_menu_needs_its_card_and_the_connection() {
        let (mut pet, _rx) = pet_with_cards(false);
        pet.on_event(OverlayEvent::SnoozeOpen("run-2".to_owned()));
        assert!(!pet.vs.menu.open, "not connected");

        let (mut pet, rx) = pet_with_cards(true);
        pet.on_event(OverlayEvent::SnoozeOpen("run-1".to_owned()));
        assert!(!pet.vs.menu.open, "not the front card");

        pet.on_event(OverlayEvent::SnoozeOpen("run-2".to_owned()));
        let rows = pet.vs.menu.rows.clone();
        let saved = std::env::temp_dir().join(format!("t3pet-snooze-{}.json", std::process::id()));
        pet.settings_path = saved.clone();
        pet.set_gravity(false, now_ms());
        let _ = std::fs::remove_file(saved);
        assert_eq!(pet.vs.menu.rows, rows, "still the snooze menu");
        pet.cards.dismiss("run-2");
        pet.refresh_cards();
        pet.menu_key("enter");
        assert!(snoozes(&rx).is_empty(), "its card has gone");
        assert_eq!(shown(&pet), ["run-1"]);
    }

    #[test]
    fn each_snooze_row_has_its_own_time() {
        let now = 1_795_600_800_000; // 2026-11-25T10:00:00Z
        assert_eq!(
            snooze_until("snooze-hour", now).as_deref(),
            Some("2026-11-25T11:00:00.000Z")
        );
        let tomorrow = snooze_until("snooze-tomorrow", now).expect("a local time");
        let at = t3pet_core::snooze::parse_iso_ms(&tomorrow).expect("an ISO time");
        assert!(at > now && at <= now + 48 * 60 * 60 * 1_000, "{tomorrow}");
        assert_eq!(snooze_until("quit", now), None);
        for row in shell::snooze_items() {
            let id = row.id.expect("an id");
            assert!(snooze_until(&id, now).is_some(), "{id}");
        }
    }

    #[test]
    fn a_left_swipe_and_an_unpaired_right_swipe_stay_local() {
        for (can_command, dx) in [(true, -120.0), (false, 120.0), (false, -120.0)] {
            let (mut pet, rx) = pet_with_cards(can_command);
            swipe(&mut pet, dx);
            assert!(settles(&rx).is_empty(), "{can_command} {dx}");
            assert!(pet.cards.get("run-2").is_none(), "{can_command} {dx}");
        }
    }

    #[test]
    fn a_cancelled_swipe_or_one_whose_card_left_the_front_does_nothing() {
        let (mut pet, rx) = pet_with_cards(true);
        pet.on_event(OverlayEvent::SwipeStart);
        pet.on_event(OverlayEvent::SwipeMove(120.0));
        pet.on_event(OverlayEvent::SwipeCancel);
        assert_eq!(pet.vs.swipe_x, 0.0);
        pet.on_event(OverlayEvent::SwipeEnd(120.0));

        pet.on_event(OverlayEvent::SwipeStart);
        pet.on_event(OverlayEvent::SwipeMove(120.0));
        pet.front = 1;
        pet.on_event(OverlayEvent::SwipeEnd(120.0));

        pet.front = 0;
        pet.on_event(OverlayEvent::SwipeStart);
        pet.on_event(OverlayEvent::SwipeMove(120.0));
        pet.front = 1;
        pet.refresh_cards();
        assert!(pet.swipe.is_none() && pet.vs.swipe_x == 0.0);

        assert!(settles(&rx).is_empty());
        assert_eq!(shown(&pet), ["run-2", "run-1"]);
    }

    #[test]
    fn the_tray_head_names_the_state_and_its_thread() {
        assert_eq!(head_line(PetState::Idle, "ignored"), "T3: Idle");
        assert_eq!(
            head_line(PetState::Waiting, "Port the poller"),
            "T3: Waiting on you — Port the poller"
        );
        assert_eq!(
            head_line(PetState::Working, ""),
            "T3: Working",
            "no title, no dash"
        );
    }
}
