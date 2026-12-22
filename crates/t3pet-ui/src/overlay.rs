//! The overlay's whole view: the pet, the resting dot, the frosted pill, the card stack and the
//! right-click menu, laid out in work-area coordinates and drawn through a viewport moved by
//! `viewport_origin` so this pet-sized window shows only what is visible.
//!
//! Interactions are reported as [`OverlayEvent`]s to the app ([`view`] takes a sink); this crate
//! owns no state machine and no T3 access.

use rune::{
    Anim, Color, Cursor, El, ImageFilter, Key, LoopSpec, Phase, PointerPress, Shadow, TextEdit,
    TextStyle, WheelEvent, col, edit_access, el, icon, row, text, text_input,
};
use t3pet_core::cards::{
    self, CardView, CompletedCardRef, DeckCard, LiveCard, LiveState, one_line, rel_time,
    thought_line,
};
use t3pet_core::pet_model::{FRAME_H, FRAME_W};
use t3pet_core::physics::{self, PetSimulation, RectF, ViewportBox};
use t3pet_core::settings::ResolvedTheme;
use t3pet_core::shell::{
    self, ChipSide, MenuAction, MenuRow, PetChoice, Placement, RestDot, RestDotKind, ShellState,
    ShellView, Side,
};
use t3pet_core::{ChangeReason, GazeFrame};

use crate::icons;
use crate::sprite::LoadedSprite;
use crate::tokens::{
    CARD_HEIGHT, CARD_WIDTH, DECK_GAP, DECK_HEIGHT, MENU_ITEM_HEIGHT, MENU_PAD, MENU_SEP_HEIGHT,
    MENU_WIDTH, PILL_BUTTON, PILL_HEIGHT, PILL_WIDTH, RADIUS_CARD, RADIUS_PILL, REPLY_BAR_HEIGHT,
    ROUND_BTN, STACK_STEP_FADE, STACK_STEP_SCALE, STACK_STEP_Y, ThemeTokens, glass_surface,
    pill_surface,
};

/// The reply field's element key, for focus and tests.
pub const REPLY_INPUT: &str = "reply-input";

/// Everything the user can do to the overlay. `t3pet-app` turns these into actions.
#[derive(Clone, Debug, PartialEq)]
pub enum OverlayEvent {
    /// A press on the pet, at the pointer in work-area coordinates.
    PetPointerDown(f32, f32),
    /// The pointer in work-area coordinates.
    PetPointerMove(f32, f32),
    PetPointerUp,
    PetRightClick(f32, f32),
    PetHover(bool),
    OpenT3App,
    ToggleStack,
    OpenSettings,
    ShellHover(bool),
    OpenCard(String),
    OpenLive,
    DismissCard(String),
    StepCard(i32),
    BringCardToFront(usize),
    SwipeStart,
    SwipeMove(f32),
    SwipeEnd(f32),
    /// The drag was taken away (focus lost, a system gesture): the card goes back, nothing else.
    SwipeCancel,
    MenuPick(MenuAction),
    /// The top-level row index, or `rows.len() + i` for a submenu row.
    MenuHover(usize),
    MenuSubmenu(bool),
    MenuClose,
    /// Stop the live card's run (`run.interrupt`).
    StopLive,
    /// Open the snooze menu for a finished card's run id.
    SnoozeOpen(String),
    /// Open the follow-up bar for the front card (nothing when it cannot take one).
    ReplyOpen,
    /// Close it, keeping nothing typed.
    ReplyClose,
    /// Send the typed text: a Reply, a Queue or a Steer.
    ReplySend(ReplyMode),
}

/// How the bar sends: a Reply starts a run, a Queue waits behind it, a Steer feeds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplyMode {
    Start,
    Queue,
    Steer,
}

/// The follow-up bar's state. The field's own model lives in [`OverlayViewState::reply_edit`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReplyState {
    pub open: bool,
    /// A command is on its way; buttons wait.
    pub busy: bool,
    /// Why the last send was refused; the text stays.
    pub error: Option<String>,
}

/// The right-click menu: which rows are drawn, where it is anchored and what is highlighted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MenuState {
    pub open: bool,
    /// The press point, in work-area coordinates.
    pub anchor: (f32, f32),
    pub rows: Vec<MenuRow>,
    pub selected: isize,
    pub submenu: bool,
    pub sub_rows: Vec<MenuRow>,
    pub sub_selected: isize,
    /// The run whose card opened this as the snooze menu (#253). `None` for the pet's own menu.
    pub snooze: Option<String>,
}

impl MenuState {
    /// The rows `design/pet.css` draws, from the shared model. `pets` fills the Switch pet submenu.
    pub fn build(
        following: bool,
        gravity: bool,
        unread: u32,
        pets: &[PetChoice],
        chosen: Option<&str>,
    ) -> (Vec<MenuRow>, Vec<MenuRow>) {
        (
            shell::menu_items(following, gravity, unread),
            shell::pet_items(pets, chosen),
        )
    }

    pub fn open_at(x: f32, y: f32, rows: Vec<MenuRow>, sub_rows: Vec<MenuRow>) -> Self {
        let selected = shell::first_row(&rows, None).map_or(0, |i| i as isize);
        Self {
            open: true,
            anchor: (x, y),
            rows,
            selected,
            submenu: false,
            sub_rows,
            sub_selected: 0,
            snooze: None,
        }
    }

    /// The snooze menu for the front card, hung off that card's free edge and flush with its right
    /// side, so it leaves the card in view.
    pub fn snooze_for(v: &OverlayViewState, run_id: &str) -> Self {
        let rows = shell::snooze_items();
        let layout = v.layout();
        let deck = layout.deck_rect();
        let y = match layout.placement.side {
            Side::Below => deck.y + CARD_HEIGHT + DECK_GAP,
            Side::Above => deck.bottom() - CARD_HEIGHT - DECK_GAP - menu_height(&rows),
        };
        let mut menu = Self::open_at(deck.right() - MENU_WIDTH, y, rows, Vec::new());
        menu.snooze = Some(run_id.to_owned());
        menu
    }
}

/// One frame's worth of overlay state. `t3pet-app` owns it, calls [`OverlayViewState::prepare`]
/// once per frame, then [`view`].
pub struct OverlayViewState {
    pub sprite: LoadedSprite,
    pub sim: PetSimulation,
    pub shell: ShellState,
    pub view: ShellView,
    pub rest_dot: Option<RestDot>,
    pub live: Option<LiveCard>,
    /// Completed cards, newest first.
    pub cards: Vec<CardView>,
    /// Index of the front card in [`Self::deck`].
    pub front: usize,
    /// The front card's sideways drag, in DIP.
    pub swipe_x: f32,
    /// A card whose settle or snooze failed, and why. Shown on the card until the next press.
    pub card_error: Option<(String, String)>,
    pub keys_active: bool,
    pub menu: MenuState,
    /// The live socket can take commands: Stop, Reply and the follow-up bar exist only then.
    pub can_command: bool,
    /// A Stop is waiting for its answer.
    pub stop_busy: bool,
    pub reply: ReplyState,
    /// The reply field's model, drawn by [`view`] and edited through its lens.
    pub reply_edit: TextEdit,
    pub theme: ThemeTokens,
    pub reduced_motion: bool,
    pub viewport_origin: (f32, f32),
    pub work: (f32, f32),
    pub unread: usize,
    pub now_ms: u64,
    /// How opaque the ground shadow is this frame; [`Self::prepare`] sets it.
    pub shadow_fade: f32,
}

impl OverlayViewState {
    pub fn new(sprite: LoadedSprite) -> Self {
        let mut sim = PetSimulation::new();
        sim.set_sheet(Some(sprite.metrics.clone()));
        sim.set_bounds(1440.0, 900.0, ChangeReason::Switch, 0.0);
        sim.x = 720.0;
        Self {
            sprite,
            sim,
            shell: ShellState::Idle,
            view: ShellView::None,
            rest_dot: None,
            live: None,
            cards: Vec::new(),
            front: 0,
            swipe_x: 0.0,
            card_error: None,
            keys_active: false,
            menu: MenuState::default(),
            can_command: false,
            stop_busy: false,
            reply: ReplyState::default(),
            reply_edit: TextEdit::new(""),
            theme: ThemeTokens::for_theme(ResolvedTheme::Light),
            reduced_motion: false,
            viewport_origin: (0.0, 0.0),
            work: (1440.0, 900.0),
            unread: 0,
            now_ms: 0,
            shadow_fade: 0.0,
        }
    }

    pub fn deck(&self) -> Vec<DeckCard> {
        let mut deck = Vec::with_capacity(self.cards.len() + 1);
        if let Some(live) = &self.live {
            deck.push(DeckCard::Live(live.clone()));
        }
        deck.extend(self.cards.iter().map(|card| {
            // The view has no thread ids; its own card id is an opaque token good enough for the
            // bar's "can this card take a reply" rule, which is all the deck reads it for.
            DeckCard::Completed(
                CompletedCardRef::new(card.id.clone(), Some(card.id.clone()))
                    .finished_at(card.completed_at)
                    .woke_at(card.woke_at),
            )
        }));
        deck
    }

    /// The theme the stored palette was resolved for.
    pub fn resolved_theme(&self) -> ResolvedTheme {
        if self.theme.dark {
            ResolvedTheme::Dark
        } else {
            ResolvedTheme::Light
        }
    }

    pub fn front_index(&self) -> usize {
        let len = self.cards.len() + usize::from(self.live.is_some());
        if len == 0 { 0 } else { self.front.min(len - 1) }
    }

    pub fn card_view(&self, id: &str) -> Option<&CardView> {
        self.cards.iter().find(|card| card.id == id)
    }

    /// Whether the follow-up bar is drawn: open, on the deck, over a card that can take it, with
    /// the live socket connected.
    pub fn reply_shown(&self) -> bool {
        if self.view != ShellView::Deck || !self.reply.open {
            return false;
        }
        let deck = self.deck();
        let front = deck.get(self.front_index());
        cards::reply_bar_wanted(front, true, true, self.can_command)
    }

    /// Copies the active pet frame and redraws the ground shadow. Call before [`view`]; nothing
    /// else in the view mutates, so a frame that changes no sprite costs two comparisons.
    pub fn prepare(&mut self) {
        let row = self.sim.frame.row;
        let col = self.sim.frame.col;
        let gaze: Option<GazeFrame> = self.sim.gaze;
        self.sprite.sync(row, col, gaze);
        let unit = self.sim.unit().max(1e-3);
        // shortcut: the sitting shadow width (36 art px in pet.js) needs a sit pose the simulation
        // does not expose; upgrade when a sit animation lands.
        self.shadow_fade = self.sprite.shadow(30.0, self.sim.alt / unit);
    }

    fn pet_box(&self) -> t3pet_core::PetBox {
        self.sim.pet_box(false)
    }

    fn art_scale(&self) -> f32 {
        self.sim.unit() / 3.0
    }

    fn shadow_rect(&self) -> RectF {
        let s = self.art_scale();
        let b = self.pet_box();
        let centre = (b.l + b.r) / 2.0;
        RectF::new(
            centre - 22.0 * s,
            self.sim.ground_y() - 5.5 * s,
            44.0 * s,
            8.0 * s,
        )
    }

    fn dot_rect(&self) -> RectF {
        let b = self.pet_box();
        let x = (b.l + b.r) / 2.0 - 5.0;
        let y = (b.t - 16.0).max(2.0);
        RectF::new(x, y, 10.0, 10.0)
    }

    fn shell_box(&self, view: ShellView) -> (f32, f32) {
        match view {
            ShellView::Deck => (
                CARD_WIDTH,
                PILL_HEIGHT
                    + DECK_GAP
                    + DECK_HEIGHT
                    + if self.reply_shown() {
                        reply_lift()
                    } else {
                        0.0
                    },
            ),
            _ => (PILL_WIDTH, PILL_HEIGHT),
        }
    }

    fn layout(&self) -> ShellLayout {
        self.layout_as(self.view)
    }

    /// The shell's layout as it would be with `view` showing. [`compute_overlay_box`] asks for the
    /// deck's layout while the pill or nothing is up, to keep the window big enough for it (#223).
    fn layout_as(&self, view: ShellView) -> ShellLayout {
        let (width, height) = self.shell_box(view);
        let (w, h) = self.work;
        let bar = if self.reply_shown() {
            REPLY_BAR_HEIGHT
        } else {
            0.0
        };
        let reserve = shell::reserve_height(
            PILL_HEIGHT,
            shell::GAP,
            CARD_HEIGHT,
            STACK_STEP_Y,
            cards::BEHIND as f32,
            bar,
        );
        let placement = shell::place(
            self.pet_box(),
            w,
            h,
            width,
            height,
            reserve,
            shell::GAP,
            shell::MARGIN,
        );
        let pill_shift = shell::pill_shift(
            self.pet_box(),
            w,
            placement.left,
            width,
            PILL_WIDTH,
            shell::MARGIN,
        );
        let total = self.cards.len() + usize::from(self.live.is_some());
        let chips = if total >= 2 {
            shell::chip_side(placement.left, width, w, shell::CHIP, shell::MARGIN)
        } else {
            ChipSide::Right
        };
        ShellLayout {
            placement,
            pill_shift,
            chips,
            has_deck: view == ShellView::Deck,
            has_bar: self.reply_shown(),
            shell_width: width,
        }
    }
}

/// The height the bar adds to the deck: its own, one gap from the front card, less the peeking
/// edges it hangs over (Electron's negative margin).
fn reply_lift() -> f32 {
    REPLY_BAR_HEIGHT + DECK_GAP - cards::BEHIND as f32 * STACK_STEP_Y
}

/// One frame's shell placement, shared by drawing and by [`compute_overlay_box`].
struct ShellLayout {
    placement: Placement,
    pill_shift: f32,
    chips: ChipSide,
    has_deck: bool,
    has_bar: bool,
    shell_width: f32,
}

impl ShellLayout {
    fn pill_top(&self) -> f32 {
        match self.placement.side {
            // Above a closed pill reserves only PILL_HEIGHT, so there is no deck to clear.
            Side::Above if self.has_deck => self.deck_top() + DECK_HEIGHT + DECK_GAP,
            _ => self.placement.top,
        }
    }

    fn deck_top(&self) -> f32 {
        match self.placement.side {
            Side::Below => self.placement.top + PILL_HEIGHT + DECK_GAP,
            // The bar lives in the extra room above the deck; the deck keeps its place.
            Side::Above => self.placement.top + if self.has_bar { reply_lift() } else { 0.0 },
        }
    }

    fn pill_rect(&self) -> RectF {
        RectF::new(
            self.placement.left + (self.shell_width - PILL_WIDTH) / 2.0 + self.pill_shift,
            self.pill_top(),
            PILL_WIDTH,
            PILL_HEIGHT,
        )
    }

    fn deck_rect(&self) -> RectF {
        RectF::new(
            self.placement.left,
            self.deck_top(),
            CARD_WIDTH,
            DECK_HEIGHT,
        )
    }

    fn chips_rect(&self) -> RectF {
        let deck = self.deck_rect();
        let x = match self.chips {
            ChipSide::Right => deck.x + deck.width + shell::GAP_CHIP,
            ChipSide::Left => deck.x - CHIP_WIDTH - shell::GAP_CHIP,
        };
        let card_centre = match self.placement.side {
            Side::Below => deck.y + CARD_HEIGHT / 2.0,
            Side::Above => deck.y + deck.height - CARD_HEIGHT / 2.0,
        };
        RectF::new(x, card_centre - CHIP_HEIGHT / 2.0, CHIP_WIDTH, CHIP_HEIGHT)
    }

    /// The bar hangs off the front card's far edge, one gap away, over the peeking cards.
    fn reply_rect(&self) -> Option<RectF> {
        if !self.has_bar {
            return None;
        }
        let deck = self.deck_rect();
        let y = match self.placement.side {
            Side::Below => deck.y + CARD_HEIGHT + DECK_GAP,
            Side::Above => deck.y + deck.height - CARD_HEIGHT - DECK_GAP - REPLY_BAR_HEIGHT,
        };
        Some(RectF::new(deck.x, y, CARD_WIDTH, REPLY_BAR_HEIGHT))
    }
}

/// The chip column's box: two 24px round chips, the count between them and 4px gaps.
const CHIP_WIDTH: f32 = 34.0;
const CHIP_HEIGHT: f32 = 68.0;

// ---- the menu's geometry ------------------------------------------------------------------

fn menu_height(rows: &[MenuRow]) -> f32 {
    MENU_PAD * 2.0
        + rows
            .iter()
            .map(|row| {
                if row.sep {
                    MENU_SEP_HEIGHT
                } else {
                    MENU_ITEM_HEIGHT
                }
            })
            .sum::<f32>()
}

fn menu_rect(menu: &MenuState, work: (f32, f32)) -> RectF {
    let height = menu_height(&menu.rows);
    let max_x = (work.0 - 4.0 - MENU_WIDTH).max(4.0);
    let max_y = (work.1 - 4.0 - height).max(4.0);
    let x = menu.anchor.0.min(max_x).max(4.0);
    let y = menu.anchor.1.min(max_y).max(4.0);
    RectF::new(x, y, MENU_WIDTH, height)
}

fn menu_submenu_rect(menu: &MenuState, work: (f32, f32)) -> Option<RectF> {
    if !menu.submenu || menu.sub_rows.is_empty() {
        return None;
    }
    let panel = menu_rect(menu, work);
    let index = menu
        .rows
        .iter()
        .position(|row| row.id.as_deref() == Some("pet-menu"))?;
    let mut top = panel.y + MENU_PAD;
    for row in &menu.rows[..index] {
        top += if row.sep {
            MENU_SEP_HEIGHT
        } else {
            MENU_ITEM_HEIGHT
        };
    }
    let height = menu_height(&menu.sub_rows);
    let mut x = panel.x + panel.width - 4.0;
    if x + MENU_WIDTH > work.0 - 4.0 {
        x = panel.x - MENU_WIDTH + 4.0;
    }
    let y = top.clamp(4.0, (work.1 - 4.0 - height).max(4.0));
    Some(RectF::new(x.max(4.0), y, MENU_WIDTH, height))
}

/// The open menu panel's rect, in work-area coordinates.
pub fn menu_panel_rect(v: &OverlayViewState) -> RectF {
    menu_rect(&v.menu, v.work)
}

/// The open menu's submenu panel, when it is showing, in work-area coordinates.
pub fn menu_submenu_panel_rect(v: &OverlayViewState) -> Option<RectF> {
    menu_submenu_rect(&v.menu, v.work)
}

/// Whether a work-area point lands on the open menu (or its submenu). A click anywhere else
/// belongs to the desktop and closes the menu.
pub fn menu_contains(v: &OverlayViewState, x: f32, y: f32) -> bool {
    let inside = |r: &RectF| x >= r.x && x < r.right() && y >= r.y && y < r.bottom();
    inside(&menu_panel_rect(v)) || menu_submenu_panel_rect(v).is_some_and(|r| inside(&r))
}

/// The exact union of everything visible this frame, padded by 8 DIP and kept inside the work
/// area: the window's box.
pub fn compute_overlay_box(v: &OverlayViewState, work_w: f32, work_h: f32) -> ViewportBox {
    let mut rects = Vec::with_capacity(6);
    let b = v.pet_box();
    rects.push(RectF::new(b.l, b.t, b.r - b.l, b.b - b.t));
    if v.shadow_fade > 0.0 {
        rects.push(v.shadow_rect());
    }
    // The room for the rest dot stays while the pill or the deck is up and the dot is hidden. The
    // window's top follows this box, so dropping it on hover moved the window down 16 points and
    // back up on leave, and the pet showed a frame out of step with it each time (#228).
    if v.rest_dot.is_some() {
        rects.push(v.dot_rect());
    }
    if v.view != ShellView::None {
        let layout = v.layout();
        rects.push(layout.pill_rect());
        if v.view == ShellView::Deck {
            rects.push(layout.deck_rect());
            if let Some(bar) = layout.reply_rect() {
                rects.push(bar);
            }
            if v.cards.len() + usize::from(v.live.is_some()) >= 2 {
                rects.push(layout.chips_rect());
            }
        }
    }
    // With cards to show, the window keeps the deck's room whether or not the deck is up. Opening
    // and closing it then never resizes or moves the window: a big resize blanked the pet for a
    // frame on every open, and for a while after, because the window and the picture land on
    // different frames (#223). The room is transparent and passes clicks through outside the pet,
    // the pill and the cards (`OverlayInput::Regions`).
    let total = v.cards.len() + usize::from(v.live.is_some());
    if v.view != ShellView::Deck && total >= 1 {
        let layout = v.layout_as(ShellView::Deck);
        rects.push(layout.pill_rect());
        rects.push(layout.deck_rect());
        if total >= 2 {
            rects.push(layout.chips_rect());
        }
    }
    if v.menu.open {
        rects.push(menu_rect(&v.menu, (work_w, work_h)));
        if let Some(sub) = menu_submenu_rect(&v.menu, (work_w, work_h)) {
            rects.push(sub);
        }
    }
    let area = RectF::new(0.0, 0.0, work_w, work_h);
    physics::viewport_box(&rects, area, physics::PAD).unwrap_or(RectF::new(0.0, 0.0, 1.0, 1.0))
}

// ---- drawing ------------------------------------------------------------------------------

type Sink<S> = fn(&mut S, OverlayEvent);

/// Places an element at a work-area position less the window's origin. The place lands at once:
/// the position is the pet's own physics and the window's origin, and neither is a layout change to
/// ease. Left to Rune's layout motion, a window move changed every offset by the same amount and
/// the pet and its card glided back from where they had been, a jump and a slide on screen (#219).
fn put(e: El, x: f32, y: f32, origin: (f32, f32)) -> El {
    e.absolute(x - origin.0, y - origin.1)
        .frame_motion(Anim::INSTANT)
}

/// The whole overlay for this state. `edit` is the lens to the reply field's model, which the app
/// owns.
pub fn view<S: 'static>(
    v: &OverlayViewState,
    on: Sink<S>,
    edit: fn(&mut S) -> &mut TextEdit,
) -> El {
    let t = &v.theme;
    let origin = v.viewport_origin;
    let layout = v.layout();
    let mut children = Vec::with_capacity(8);

    if v.shadow_fade > 0.0 {
        let r = v.shadow_rect();
        children.push(
            put(el().key("shadow"), r.x, r.y, origin)
                .size(r.width, r.height)
                .pixels(&v.sprite.shadow_pixels),
        );
    }

    children.extend(pet_sprite(v, on));
    if v.view == ShellView::None
        && let Some(dot) = &v.rest_dot
    {
        children.push(rest_dot(v, dot, t));
    }
    if v.view != ShellView::None {
        children.push(pill(v, &layout, t, on));
        if v.view == ShellView::Deck {
            children.extend(deck(v, &layout, t, on));
            if v.reply_shown() {
                children.push(reply_bar(v, &layout, t, on, edit));
            }
        }
    }
    if v.menu.open {
        children.extend(menu(v, t, on));
    }

    el().key("overlay").w_full().h_full().children(children)
}

fn pet_sprite<S: 'static>(v: &OverlayViewState, on: Sink<S>) -> Vec<El> {
    let s = v.art_scale();
    let b = v.pet_box();
    let frame_w = FRAME_W as f32 * s;
    let frame_h = FRAME_H as f32 * s;
    let left = (b.l + b.r) / 2.0 - frame_w / 2.0;
    let feet = v.sim.ground_y() - v.sim.alt - v.sim.frame.offset_y * v.sim.unit();
    let top = feet - (v.sprite.metrics.bounds.bottom as f32 + 1.0) * s;
    let origin = v.viewport_origin;
    let label = v
        .rest_dot
        .as_ref()
        .map_or_else(|| "T3 Pet".to_owned(), |dot| dot.label.clone());
    let filter = if (v.sim.scale - 1.0).abs() < f32::EPSILON {
        ImageFilter::Linear
    } else {
        ImageFilter::Nearest
    };
    // The sheet frame carries transparent margins around the painted pet: draw it under a
    // hitbox that is exactly the pet, so a click on the margin is not a grab.
    let art = put(el().key("pet-art"), left, top, origin)
        .size(frame_w, frame_h)
        .pixels(&v.sprite.pet_pixels)
        .image_filter(filter);
    let hit = put(el().key("pet"), b.l, b.t, origin)
        .size(b.r - b.l, b.b - b.t)
        .hit()
        .role("img")
        .label(label)
        .cursor(Cursor::Grab)
        .on_drag::<S>(move |state, drag, _| match drag.phase {
            Phase::Down => {
                let [x, y] = drag.window_point();
                on(
                    state,
                    OverlayEvent::PetPointerDown(x + origin.0, y + origin.1),
                );
            }
            Phase::Move => {
                let [x, y] = drag.window_point();
                on(
                    state,
                    OverlayEvent::PetPointerMove(x + origin.0, y + origin.1),
                );
            }
            Phase::Up => on(state, OverlayEvent::PetPointerUp),
        })
        .on_secondary_press::<S>(move |state, point: PointerPress, _| {
            on(
                state,
                OverlayEvent::PetRightClick(point.x + origin.0, point.y + origin.1),
            );
        })
        .on_hover_change::<S>(move |state, inside, _| on(state, OverlayEvent::PetHover(inside)));
    vec![art, hit]
}

fn rest_dot(v: &OverlayViewState, dot: &RestDot, t: &ThemeTokens) -> El {
    let r = v.dot_rect();
    let colour = match dot.kind {
        RestDotKind::Waiting => t.waiting_foreground,
        RestDotKind::Unread | RestDotKind::Working => t.accent_glass,
    };
    // The breathing loop is left out: a dot that holds still is the reduced-motion look anyway.
    put(el().key("rest-dot"), r.x, r.y, v.viewport_origin)
        .size(r.width, r.height)
        .radius(RADIUS_PILL)
        .fill(colour)
        .box_shadow(Shadow {
            spread: 2.0,
            color: t.popover,
            ..Shadow::default()
        })
        .box_shadow(Shadow {
            y: 2.0,
            blur: 6.0,
            color: Color::BLACK.alpha(0.30),
            ..Shadow::default()
        })
}

/// The working spinner. Rune turns it with a loop, but a loop is frozen under reduced motion,
/// and a still spinner reads as finished (#197); so there it is driven by the clock instead.
fn spinner(v: &OverlayViewState, key: &'static str, size: f32, icon: El) -> El {
    let turn = el().key(key).size(size, size);
    if v.reduced_motion {
        turn.rotate(shell::spin_radians(v.now_ms)).child(icon)
    } else {
        // Rune's rotation loop turns the icon on its own element, not a wrapper's children.
        turn.child(icon.looping(LoopSpec::rotation(1.0)))
    }
}

fn pill<S: 'static>(
    v: &OverlayViewState,
    layout: &ShellLayout,
    t: &ThemeTokens,
    on: Sink<S>,
) -> El {
    let r = layout.pill_rect();
    let unread = v.unread;
    let live_state = v.live.as_ref().map(|live| live.state);

    let open = pill_button(t, &icons::EXTERNAL_LINK, "Open T3 Code")
        .on_press_tx::<S>(move |state, _| on(state, OverlayEvent::OpenT3App));

    let mut bell = pill_button(t, &icons::BELL, "Show completed threads")
        .expanded(v.view == ShellView::Deck)
        .on_press_tx::<S>(move |state, _| on(state, OverlayEvent::ToggleStack));
    match live_state {
        Some(LiveState::Waiting) => {
            bell = pill_button_frame(t, "Show completed threads")
                .expanded(v.view == ShellView::Deck)
                .child(icon(&icons::ALERT_CIRCLE, 17.0).color(t.waiting_foreground))
                .on_press_tx::<S>(move |state, _| on(state, OverlayEvent::ToggleStack));
        }
        Some(LiveState::Working) => {
            // The spinner keeps turning under reduced motion: a still icon read as finished (#197).
            bell = pill_button_frame(t, "Show completed threads")
                .expanded(v.view == ShellView::Deck)
                .child(spinner(
                    v,
                    "spin-bell",
                    17.0,
                    icon(&icons::LOADER, 17.0).color(t.muted_foreground),
                ))
                .on_press_tx::<S>(move |state, _| on(state, OverlayEvent::ToggleStack));
        }
        _ => {}
    }
    if unread > 0 && v.view != ShellView::Deck {
        let count = if unread > 99 {
            "99+".to_owned()
        } else {
            unread.to_string()
        };
        bell = bell.child(
            el().key("badge")
                .absolute(PILL_BUTTON - 14.0, -4.0)
                .h(16.0)
                .min_w(16.0)
                .px(4.0)
                .radius(RADIUS_PILL)
                .fill(t.badge_bg)
                .center()
                .child(
                    text(count)
                        .font(TextStyle::new(10.0, 600.0))
                        .color(t.badge_fg),
                ),
        );
    }

    let gear = pill_button(t, &icons::SETTINGS, "Settings")
        .on_press_tx::<S>(move |state, _| on(state, OverlayEvent::OpenSettings));

    let body = row()
        .size(PILL_WIDTH, PILL_HEIGHT)
        .px(4.0)
        .gap(2.0)
        .center_y()
        .children([open, separator(t, 1), bell, separator(t, 2), gear]);
    pill_surface(put(el().key("pill"), r.x, r.y, v.viewport_origin), t)
        .size(r.width, r.height)
        .hit()
        .role("toolbar")
        .label("Pet actions")
        .on_hover_change::<S>(move |state, inside, _| on(state, OverlayEvent::ShellHover(inside)))
        .child(body)
}

fn pill_button(t: &ThemeTokens, glyph: &'static rune::Icon, label: &str) -> El {
    pill_button_frame(t, label).child(icon(glyph, 17.0).color(t.foreground))
}

/// The button without its glyph, so a caller that draws its own status icon adds exactly one.
fn pill_button_frame(t: &ThemeTokens, label: &str) -> El {
    el().size(PILL_BUTTON, PILL_BUTTON)
        .radius(RADIUS_PILL)
        .center()
        .hover_fill(t.pill_hover)
        .role("button")
        .label(label.to_owned())
}

fn separator(t: &ThemeTokens, at: usize) -> El {
    el().key(format!("sep-{at}"))
        .size(1.0, 16.0)
        .mx(2.0)
        .fill(t.pill_divider)
}

/// The deck's hit rect, cards and chips, all direct children of the window root. Keeping them
/// siblings, rather than nesting absolute cards under an absolute deck, is what places them
/// identically in a window and in an overlay.
fn deck<S: 'static>(
    v: &OverlayViewState,
    layout: &ShellLayout,
    t: &ThemeTokens,
    on: Sink<S>,
) -> Vec<El> {
    let cards = v.deck();
    let front = v.front_index();
    let below = layout.placement.side == Side::Below;
    let rect = layout.deck_rect();

    // Back to front, so each peeking edge is painted under the card in front of it.
    let mut order: Vec<usize> = (0..cards.len()).collect();
    order.sort_by_key(|&i| {
        let depth = match cards::depth(i, front) {
            cards::DeckLevel::Front(d) => d as usize,
            cards::DeckLevel::Passed | cards::DeckLevel::Far => usize::MAX,
        };
        std::cmp::Reverse(depth)
    });

    let mut out = Vec::with_capacity(order.len() + 2);
    out.push(
        put(el().key("deck"), rect.x, rect.y, v.viewport_origin)
            .size(CARD_WIDTH, DECK_HEIGHT)
            .hit()
            .role("list")
            .label("Completed threads")
            .on_wheel::<S>(move |state, wheel: WheelEvent, _| {
                if wheel.dy == 0.0 {
                    return false;
                }
                on(
                    state,
                    OverlayEvent::StepCard(if wheel.dy > 0.0 { 1 } else { -1 }),
                );
                true
            })
            .on_hover_change::<S>(move |state, inside, _| {
                on(state, OverlayEvent::ShellHover(inside))
            }),
    );
    for i in order {
        let depth = match cards::depth(i, front) {
            cards::DeckLevel::Front(d) => d as usize,
            cards::DeckLevel::Passed | cards::DeckLevel::Far => continue,
        };
        // Over the cards behind, under the one being swiped.
        if depth == 0 && !cards[i].is_live() {
            out.extend(settle_cue(v, layout, t, below));
        }
        out.push(deck_card(
            v, &cards[i], i, depth, front, layout, t, below, on,
        ));
    }
    if cards.len() >= 2 {
        out.push(chips(v, layout, t, cards.len(), front, on));
    }
    out
}

const SETTLE_CUE: f32 = 28.0;
/// The swipe that uncovers enough room for the icon.
const SETTLE_CUE_FROM: f32 = SETTLE_CUE + 4.0;

/// The small check a swipe to the right uncovers while it can settle (#252). It sits in the middle
/// of the uncovered strip and fills with the primary colour once letting go settles the thread.
fn settle_cue(
    v: &OverlayViewState,
    layout: &ShellLayout,
    t: &ThemeTokens,
    below: bool,
) -> Option<El> {
    if !v.can_command || v.swipe_x < SETTLE_CUE_FROM {
        return None;
    }
    let armed = v.swipe_x >= cards::SWIPE_DISMISS_PX;
    let deck = layout.deck_rect();
    let card_top = if below {
        deck.y
    } else {
        deck.y + deck.height - CARD_HEIGHT
    };
    let strip = v.swipe_x.min(cards::SWIPE_DISMISS_PX);
    let (fill, edge, colour, label) = if armed {
        (t.primary, t.primary, Color::WHITE, "Release to settle")
    } else {
        (
            t.popover,
            t.card_border,
            t.muted_foreground,
            "Swipe further to settle",
        )
    };
    Some(
        put(
            el().key("settle-cue"),
            deck.x + (strip - SETTLE_CUE) / 2.0,
            card_top + (CARD_HEIGHT - SETTLE_CUE) / 2.0,
            v.viewport_origin,
        )
        .size(SETTLE_CUE, SETTLE_CUE)
        .radius(RADIUS_PILL)
        .center()
        .fill(fill)
        .border(1.0, edge)
        .role("img")
        .label(label)
        .child(icon(&icons::CHECK, 14.0).color(colour)),
    )
}

#[allow(clippy::too_many_arguments)] // one card's placement is one call's worth of context
fn deck_card<S: 'static>(
    v: &OverlayViewState,
    card: &DeckCard,
    index: usize,
    depth: usize,
    front: usize,
    layout: &ShellLayout,
    t: &ThemeTokens,
    below: bool,
    on: Sink<S>,
) -> El {
    let deck = layout.deck_rect();
    let offset = depth as f32 * STACK_STEP_Y;
    let top = if below {
        deck.y + offset
    } else {
        deck.y + deck.height - CARD_HEIGHT - offset
    };
    let swipe = if index == front { v.swipe_x } else { 0.0 };
    let card_el = put(
        el().key(format!("card-{}", card.id())),
        deck.x,
        top,
        v.viewport_origin,
    )
    .size(CARD_WIDTH, CARD_HEIGHT)
    .offset(swipe, 0.0)
    .scale(1.0 - depth as f32 * STACK_STEP_SCALE)
    .origin(0.5, if below { 0.0 } else { 1.0 })
    .opacity(1.0 - depth as f32 * STACK_STEP_FADE);

    // Every card carries one keyed content wrapper, at every depth, so stepping the deck keeps it
    // and swaps only what is inside it. `instant_changes` on the wrapper lands the children it
    // gains or loses at once: a card dropping behind gives up its text in the same frame, and the
    // card that becomes front shows its own whole, instead of the two fading through each other.
    // As in the Electron stack (`design/pet.css`), a back card is glass only. The wrapper takes
    // the flag rather than the card, which would snap the stack's own gliding transform too.
    let content = el()
        .key(format!("card-{}-content", card.id()))
        .size(CARD_WIDTH, CARD_HEIGHT)
        .instant_changes();

    if depth > 0 {
        // A peeking card shows only its glass edge; pressing it brings it to the front.
        return wheel_step(
            glass_surface(card_el, t, RADIUS_CARD, false)
                .child(content)
                .hit()
                .on_press_tx::<S>(move |state, _| on(state, OverlayEvent::BringCardToFront(index)))
                .on_hover_change::<S>(move |state, inside, _| {
                    on(state, OverlayEvent::ShellHover(inside))
                }),
            on,
        );
    }

    let id = card.id().to_owned();
    let mut surface =
        glass_surface(card_el, t, RADIUS_CARD, false).hover_fill(t.card_hover_surface);
    surface = match card {
        DeckCard::Live(live) => {
            let open_live = live.thread_id.is_some();
            surface
                .role("listitem")
                .label(format!("Live: {}", live.title))
                .on_press_tx::<S>(move |state, _| {
                    if open_live {
                        on(state, OverlayEvent::OpenLive);
                    }
                })
        }
        DeckCard::Completed(_) => {
            let view = v.card_view(&id);
            let label = match view {
                Some(c) if c.status == cards::RunOutcome::Failed => {
                    format!("Failed: {}", c.title)
                }
                Some(c) => format!("Completed: {}", c.title),
                None => "Completed thread".to_owned(),
            };
            let open = id.clone();
            let dismiss = id.clone();
            surface = surface
                .role("listitem")
                .label(label)
                .on_press_tx::<S>(move |state, _| on(state, OverlayEvent::OpenCard(open.clone())))
                .on_drag::<S>(move |state, drag, _| match drag.phase {
                    Phase::Down => on(state, OverlayEvent::SwipeStart),
                    Phase::Move => on(state, OverlayEvent::SwipeMove(drag.dx)),
                    Phase::Up if drag.cancelled() => on(state, OverlayEvent::SwipeCancel),
                    Phase::Up => on(state, OverlayEvent::SwipeEnd(drag.dx)),
                })
                .child(
                    round_button(t, &icons::X, "Dismiss")
                        .absolute(-7.0, -7.0)
                        .on_press_tx::<S>(move |state, _| {
                            on(state, OverlayEvent::DismissCard(dismiss.clone()))
                        }),
                );
            surface
        }
    };
    wheel_step(
        surface
            .on_hover_change::<S>(move |state, inside, _| {
                on(state, OverlayEvent::ShellHover(inside))
            })
            .child(content.child(card_body(v, card, t, on))),
        on,
    )
}

/// The deck's wheel navigation, shared by every element that the pointer can rest on there.
fn wheel_step<S: 'static>(el: El, on: Sink<S>) -> El {
    el.on_wheel::<S>(move |state, wheel: WheelEvent, _| {
        if wheel.dy == 0.0 {
            return false;
        }
        on(
            state,
            OverlayEvent::StepCard(if wheel.dy > 0.0 { 1 } else { -1 }),
        );
        true
    })
}

fn card_body<S: 'static>(
    v: &OverlayViewState,
    card: &DeckCard,
    t: &ThemeTokens,
    on: Sink<S>,
) -> El {
    let (status_icon, status_colour, status_word) = match card {
        DeckCard::Live(live) if live.state == LiveState::Waiting => (
            &icons::ALERT_CIRCLE,
            t.waiting_foreground,
            "Needs your input",
        ),
        DeckCard::Live(_) => (&icons::LOADER, t.muted_foreground, "Working…"),
        DeckCard::Completed(reference) => {
            let failed = v
                .card_view(&reference.id)
                .is_some_and(|c| c.status == cards::RunOutcome::Failed);
            if failed {
                (&icons::X_CIRCLE, t.error_foreground, "Failed")
            } else {
                (&icons::CHECK_CIRCLE, t.success_foreground, "Completed")
            }
        }
    };

    let status = el().size(18.0, 18.0).center();
    let status = match card {
        DeckCard::Live(live) if live.state == LiveState::Working => status.child(spinner(
            v,
            "spin-card",
            18.0,
            icon(status_icon, 18.0).color(status_colour),
        )),
        _ => status.child(icon(status_icon, 18.0).color(status_colour)),
    };

    let (title, detail) = match card {
        DeckCard::Live(live) => {
            let thought = live
                .thought
                .as_deref()
                .map(thought_line)
                .filter(|line| !line.is_empty());
            let word = if live.state == LiveState::Waiting || thought.is_none() {
                status_word.to_owned()
            } else {
                thought.unwrap_or_default()
            };
            let mut extras = Vec::new();
            if live.subagents > 0 {
                extras.push(format!(
                    "{} subagent{}",
                    live.subagents,
                    if live.subagents == 1 { "" } else { "s" }
                ));
            }
            if live.more > 0 {
                extras.push(format!("+{} more", live.more));
            }
            (live.title.clone(), (word, extras))
        }
        DeckCard::Completed(reference) => {
            let snippet = v
                .card_view(&reference.id)
                .map(|c| c.snippet.clone())
                .unwrap_or_default();
            (String::new(), (snippet, Vec::new()))
        }
    };

    let title_text = match card {
        DeckCard::Live(_) => one_line(&title, 34),
        DeckCard::Completed(reference) => v
            .card_view(&reference.id)
            .map(|c| one_line(&c.title, 34))
            .unwrap_or_default(),
    };
    let (detail_text, extras) = detail;
    let failed = matches!(card, DeckCard::Completed(_)) && status_word == "Failed";

    // Char caps alone cannot fit proportional text: every line also cuts with "…" at the card edge.
    let mut line1 = row().gap(6.0).center_y().min_w(0.0);
    if !title_text.is_empty() {
        line1 = line1.child(
            text(title_text)
                .font(TextStyle::new(13.0, 600.0))
                .color(t.card_foreground())
                .truncate(),
        );
    }
    match card {
        DeckCard::Live(_) => {
            if !detail_text.is_empty() {
                line1 = line1.child(
                    text(one_line(&detail_text, 52))
                        .font(TextStyle::new(12.5, 400.0))
                        .color(t.muted_foreground)
                        .truncate(),
                );
            }
            for extra in extras {
                line1 = line1.child(
                    text(extra)
                        .font(TextStyle::new(12.5, 400.0))
                        .color(t.muted_foreground.alpha(0.75))
                        .truncate(),
                );
            }
        }
        DeckCard::Completed(_) if failed => {
            line1 = line1.child(
                text("Failed")
                    .font(TextStyle::new(12.5, 600.0))
                    .color(t.error_foreground),
            );
        }
        DeckCard::Completed(_) => {}
    }

    // A woken card (#111): a small alarm clock and "Woke" say the thread came back from a snooze,
    // not a new turn. The clock is decorative; the word is read with the card's text. Like the
    // Electron card, it shows beside the status word, so a woken failure keeps both.
    if let DeckCard::Completed(reference) = card
        && v.card_view(&reference.id)
            .is_some_and(|c| c.woke_at.is_some())
    {
        let chip = row()
            .gap(4.0)
            .center_y()
            .child(icon(&icons::ALARM_CLOCK, 12.0).color(t.waiting_foreground))
            .child(
                text("Woke")
                    .font(TextStyle::new(12.5, 600.0))
                    .color(t.waiting_foreground),
            );
        line1 = line1.child(chip);
    }

    let mut column = col().gap(3.0).min_w(0.0);
    column = column.child(line1);
    let card_error = v
        .card_error
        .as_ref()
        .filter(|(id, _)| id == card.id())
        .map(|(_, reason)| reason);
    if let Some(reason) = card_error {
        column = column.child(
            text(one_line(reason, 52))
                .font(TextStyle::new(12.5, 400.0))
                .color(t.error_foreground)
                .truncate(),
        );
    } else if matches!(card, DeckCard::Completed(_)) && !detail_text.is_empty() {
        column = column.child(
            text(one_line(&detail_text, 52))
                .font(TextStyle::new(12.5, 400.0))
                .color(t.muted_foreground)
                .truncate(),
        );
    }

    // Commands (#25): the live card can be stopped and, while it works, messaged; a completed
    // card can be replied to. All of them only while the live socket is connected.
    let title = match card {
        DeckCard::Live(live) => live.title.clone(),
        DeckCard::Completed(reference) => v
            .card_view(&reference.id)
            .map(|c| c.title.clone())
            .unwrap_or_default(),
    };
    let mut controls: Vec<El> = Vec::new();
    match card {
        DeckCard::Live(live) if v.can_command && live.thread_id.is_some() => {
            if cards::followable(Some(card)) {
                controls.push(
                    card_reply_button(t, &format!("Message {}", title))
                        .key("card-message")
                        .child(icon(&icons::REPLY, CARD_ACTION_ICON).color(Color::WHITE))
                        .on_press_tx::<S>(move |state, tx| {
                            on(state, OverlayEvent::ReplyOpen);
                            tx.focus(REPLY_INPUT, false);
                        }),
                );
            }
            if live.run_id.is_some() {
                let busy = v.stop_busy;
                let label = if busy {
                    format!("Stopping {title}")
                } else {
                    format!("Stop {title}")
                };
                // Always red with a solid white square, as T3 Code's own stop button is (#233).
                let button = card_stop_button(t, &label)
                    .key("card-stop")
                    .disabled(busy)
                    .child(if busy {
                        spinner(
                            v,
                            "spin-stop",
                            CARD_ACTION_ICON,
                            icon(&icons::LOADER, CARD_ACTION_ICON).color(Color::WHITE),
                        )
                    } else {
                        icon(&icons::SQUARE_FILLED, CARD_ACTION_ICON).color(Color::WHITE)
                    })
                    .on_press_tx::<S>(move |state, _| on(state, OverlayEvent::StopLive));
                controls.push(button);
            }
        }
        DeckCard::Completed(reference) if v.can_command && v.card_view(&reference.id).is_some() => {
            // Not while the bar is open: snoozing would take the card away from a typed reply.
            if !v.reply.open {
                let run_id = reference.id.clone();
                controls.push(
                    card_action_sized(t, &format!("Snooze {title}"), CARD_ACTION_BTN)
                        .key("card-snooze")
                        .child(
                            icon(&icons::ALARM_CLOCK, CARD_ACTION_ICON).color(t.muted_foreground),
                        )
                        .on_press_tx::<S>(move |state, _| {
                            on(state, OverlayEvent::SnoozeOpen(run_id.clone()));
                        }),
                );
            }
            controls.push(
                card_reply_button(t, &format!("Reply to {title}"))
                    .key("card-reply")
                    .child(icon(&icons::REPLY, CARD_ACTION_ICON).color(Color::WHITE))
                    .on_press_tx::<S>(move |state, tx| {
                        on(state, OverlayEvent::ReplyOpen);
                        tx.focus(REPLY_INPUT, false);
                    }),
            );
        }
        _ => {}
    }
    // The age of a finished card, kept at the far right.
    let age = match card {
        DeckCard::Completed(reference) => v
            .card_view(&reference.id)
            .map(|view| rel_time(view.completed_at, v.now_ms)),
        DeckCard::Live(_) => None,
    };
    // The buttons and the age are one group at the card's right edge: the age at the edge, the
    // buttons a fixed 8 px before it, whatever the age says. The text column takes the rest.
    let controls_w = if controls.is_empty() {
        0.0
    } else {
        controls.len() as f32 * CARD_ACTION_BTN + (controls.len() - 1) as f32 * 6.0
    };
    let age_w = if age.is_some() { CARD_AGE_WIDTH } else { 0.0 };
    let both = !controls.is_empty() && age.is_some();
    let group_w = controls_w + age_w + if both { 8.0 } else { 0.0 };
    let gaps = if group_w > 0.0 { 16.0 } else { 8.0 };
    let text_w = (CARD_WIDTH - 14.0 - 16.0 - 18.0 - gaps - group_w).max(96.0);
    column = column.w(text_w);

    let mut main = row()
        .size(CARD_WIDTH, CARD_HEIGHT)
        .pl(14.0)
        .pr(16.0)
        .gap(8.0)
        .center_y()
        .hit()
        .child(status)
        .child(column);
    if group_w > 0.0 {
        let mut group = row().gap(8.0).center_y().w(group_w).justify_end();
        if !controls.is_empty() {
            group = group.child(row().gap(6.0).children(controls));
        }
        if let Some(age) = age {
            group = group.child(
                text(age)
                    .font(TextStyle::new(11.0, 400.0))
                    .color(t.muted_foreground),
            );
        }
        main = main.child(group);
    }
    main
}

/// The Stop, Message and Reply buttons on a card: a little bigger than the follow-up bar's, so
/// they are easy to hit (#233).
const CARD_ACTION_BTN: f32 = 28.0;
const CARD_ACTION_ICON: f32 = 14.0;
/// The most width a finished card's age ("now", "30m", "6h", "12d") takes at its right edge.
const CARD_AGE_WIDTH: f32 = 44.0;

/// A solid, defined card button in T3 Code's style: a `fill` with a matching edge, a faint shadow
/// of the same colour and a 1px white highlight along the top inside. Under the pointer it turns
/// to `hover`, which is the fill or a little darker, never translucent. Only the buttons inside a
/// card use this; the pill, the chips and the follow-up bar keep theirs (#233).
fn card_solid_button(label: &str, fill: Color, hover: Color) -> El {
    el().size(CARD_ACTION_BTN, CARD_ACTION_BTN)
        .radius(RADIUS_PILL)
        .center()
        .fill(fill)
        .border(1.0, fill)
        .box_shadow(Shadow {
            y: 1.0,
            blur: 2.0,
            color: fill.alpha(0.24),
            inset: false,
            ..Shadow::default()
        })
        .box_shadow(Shadow {
            y: 1.0,
            color: Color::WHITE.alpha(0.16),
            inset: true,
            ..Shadow::default()
        })
        .hover_fill(hover)
        .hover_border(hover)
        .hit()
        .role("button")
        .label(label.to_owned())
}

/// The card's Reply and Message button: T3 blue, a little darker under the pointer.
fn card_reply_button(t: &ThemeTokens, label: &str) -> El {
    card_solid_button(label, t.primary, t.primary_hover)
}

/// The card's Stop button: red with a white square, the same red hovered or not.
fn card_stop_button(t: &ThemeTokens, label: &str) -> El {
    card_solid_button(label, t.error_fill, t.error_fill)
}

/// A round action in the follow-up bar: Queue, Steer, Send or Close.
fn card_action(t: &ThemeTokens, label: &str) -> El {
    card_action_sized(t, label, ROUND_BTN)
}

fn card_action_sized(t: &ThemeTokens, label: &str, size: f32) -> El {
    el().size(size, size)
        .radius(RADIUS_PILL)
        .center()
        .fill(t.popover)
        .border(1.0, t.card_border)
        .shadow(2.0, 6.0, Color::BLACK.alpha(0.25))
        .hover_fill(t.pill_hover)
        .hit()
        .role("button")
        .label(label.to_owned())
}

/// The follow-up bar: one line under (or over) the front card, as wide as it, with the text field
/// and the actions the card allows. Enter sends the primary action; Ctrl+Enter the other on a live
/// card.
fn reply_bar<S: 'static>(
    v: &OverlayViewState,
    layout: &ShellLayout,
    t: &ThemeTokens,
    on: Sink<S>,
    edit: fn(&mut S) -> &mut TextEdit,
) -> El {
    let Some(rect) = layout.reply_rect() else {
        return el().key("reply-bar");
    };
    let deck = v.deck();
    let live = matches!(deck.get(v.front_index()), Some(DeckCard::Live(_)));
    let has_run = matches!(
        deck.get(v.front_index()),
        Some(DeckCard::Live(live)) if live.run_id.is_some()
    );
    let empty = v.reply_edit.text.trim().is_empty();
    let busy = v.reply.busy;

    let field = text_input(&v.reply_edit, TextStyle::new(13.0, 400.0))
        .key(REPLY_INPUT)
        .single_line()
        .max_len(2000)
        .label("Follow-up message")
        .placeholder("Send a follow-up.", t.muted_foreground)
        .caret(t.foreground, t.primary.alpha(0.22))
        .grow(1.0)
        .min_w(0.0)
        .on_edit(edit_access(edit))
        .on_input_key(move |state: &mut S, event, tx: &mut rune::Tx| {
            if event.key == Key::Escape {
                on(state, OverlayEvent::ReplyClose);
                tx.instant();
                return true;
            }
            if event.key != Key::Enter {
                return false;
            }
            let mode = if !live {
                ReplyMode::Start
            } else if event.mods.ctrl {
                ReplyMode::Steer
            } else {
                ReplyMode::Queue
            };
            on(state, OverlayEvent::ReplySend(mode));
            tx.instant();
            true
        });

    let mut bar = glass_surface(
        put(row().key("reply-bar"), rect.x, rect.y, v.viewport_origin),
        t,
        RADIUS_PILL,
        false,
    )
    .size(CARD_WIDTH, REPLY_BAR_HEIGHT)
    .pl(16.0)
    .pr(5.0)
    .gap(8.0)
    .center_y()
    .hit()
    .role("group")
    .label("Follow-up")
    .child(field);

    if let Some(error) = &v.reply.error {
        bar = bar.child(
            text(one_line(error, 64))
                .font(TextStyle::new(12.0, 400.0))
                .color(t.error_foreground)
                .max_w(150.0)
                .truncate(),
        );
    }

    if busy {
        bar = bar.child(spinner(
            v,
            "spin-reply",
            14.0,
            icon(&icons::LOADER, 14.0).color(t.muted_foreground),
        ));
    } else if live {
        bar = bar
            .child(
                card_action(t, "Queue message")
                    .key("reply-queue")
                    .disabled(empty)
                    .child(icon(&icons::LIST_END, 12.0).color(t.foreground))
                    .on_press_tx::<S>(move |state, _| {
                        on(state, OverlayEvent::ReplySend(ReplyMode::Queue))
                    }),
            )
            .child(
                card_action(t, "Steer run with message")
                    .key("reply-steer")
                    .disabled(empty || !has_run)
                    .child(icon(&icons::NAVIGATION, 12.0).color(t.foreground))
                    .on_press_tx::<S>(move |state, _| {
                        on(state, OverlayEvent::ReplySend(ReplyMode::Steer))
                    }),
            );
    } else {
        bar = bar.child(
            card_action(t, "Send follow-up")
                .key("reply-send")
                .disabled(empty)
                .child(icon(&icons::ARROW_UP, 12.0).color(t.foreground))
                .on_press_tx::<S>(move |state, _| {
                    on(state, OverlayEvent::ReplySend(ReplyMode::Start))
                }),
        );
    }

    bar.child(
        card_action(t, "Close follow-up")
            .key("reply-close")
            .child(icon(&icons::X, 12.0).color(t.foreground))
            .on_press_tx::<S>(move |state, _| on(state, OverlayEvent::ReplyClose)),
    )
}

fn round_button(t: &ThemeTokens, glyph: &'static rune::Icon, label: &str) -> El {
    el().size(ROUND_BTN, ROUND_BTN)
        .radius(RADIUS_PILL)
        .center()
        .fill(t.popover)
        .border(1.0, t.card_border)
        .shadow(2.0, 6.0, Color::BLACK.alpha(0.25))
        .hit()
        .role("button")
        .label(label.to_owned())
        .child(icon(glyph, 12.0).color(t.foreground))
}

fn chips<S: 'static>(
    v: &OverlayViewState,
    layout: &ShellLayout,
    t: &ThemeTokens,
    total: usize,
    front: usize,
    on: Sink<S>,
) -> El {
    let rect = layout.chips_rect();
    let active = v.keys_active;
    let count = format!("{} / {}", front + 1, total);
    let chip = |glyph: &'static rune::Icon, label: &str| {
        let surface = el()
            .size(ROUND_BTN, ROUND_BTN)
            .radius(RADIUS_PILL)
            .center()
            .fill(t.popover)
            .border(1.0, t.card_border)
            .hover_fill(t.pill_hover)
            .hit()
            .role("button")
            .label(label.to_owned());
        // The wash is always the first child and only its colour changes. Adding and removing it
        // moved the icon from the second child slot to the first, and Rune matched the icon with
        // the wash that used to be there, so the icon grew from the wash's size and shrank back
        // each time the keys came on or went off (#224).
        let wash = if active {
            t.pill_hover
        } else {
            t.pill_hover.alpha(0.0)
        };
        surface
            .child(
                el().key(format!("chip-wash-{label}"))
                    .absolute(0.0, 0.0)
                    .size(ROUND_BTN, ROUND_BTN)
                    .radius(RADIUS_PILL)
                    .fill(wash),
            )
            .child(
                icon(glyph, 12.0)
                    .key(format!("chip-icon-{label}"))
                    .color(t.foreground),
            )
    };
    put(col(), rect.x, rect.y, v.viewport_origin)
        .size(rect.width, rect.height)
        .items_center()
        .on_hover_change::<S>(move |state, inside, _| on(state, OverlayEvent::ShellHover(inside)))
        .gap(4.0)
        .role("group")
        .label("Browse completed threads")
        .child(
            chip(&icons::ARROW_UP, "Previous card")
                .on_press_tx::<S>(move |state, _| on(state, OverlayEvent::StepCard(-1))),
        )
        .child(
            text(count)
                .font(TextStyle::new(10.0, 600.0))
                .color(if active { t.accent_glass } else { t.foreground }),
        )
        .child(
            chip(&icons::ARROW_DOWN, "Next card")
                .on_press_tx::<S>(move |state, _| on(state, OverlayEvent::StepCard(1))),
        )
}

// ---- the menu -----------------------------------------------------------------------------

fn menu<S: 'static>(v: &OverlayViewState, t: &ThemeTokens, on: Sink<S>) -> Vec<El> {
    let origin = v.viewport_origin;
    let (w, h) = v.work;
    let backdrop = put(el().key("menu-backdrop"), 0.0, 0.0, origin)
        .size(w, h)
        .hit()
        .role("presentation")
        .on_background_press_tx::<S>(move |state, _| on(state, OverlayEvent::MenuClose));

    let rect = menu_rect(&v.menu, v.work);
    let panel = glass_surface(
        put(col().key("menu"), rect.x, rect.y, origin),
        t,
        RADIUS_CARD,
        false,
    )
    .size(rect.width, rect.height)
    .py(MENU_PAD)
    .hit()
    .role("menu")
    .label(if v.menu.snooze.is_some() {
        "Snooze"
    } else {
        "Pet menu"
    })
    .children(menu_rows(v, &v.menu.rows, 0, t, on));

    let mut out = vec![backdrop, panel];
    if let Some(sub) = menu_submenu_rect(&v.menu, v.work) {
        out.push(
            glass_surface(
                put(col().key("menu-sub"), sub.x, sub.y, origin),
                t,
                RADIUS_CARD,
                false,
            )
            .size(sub.width, sub.height)
            .py(MENU_PAD)
            .hit()
            .role("menu")
            .label("Switch pet")
            .children(menu_rows(v, &v.menu.sub_rows, v.menu.rows.len(), t, on)),
        );
    }
    out
}

fn menu_rows<S: 'static>(
    v: &OverlayViewState,
    rows: &[MenuRow],
    offset: usize,
    t: &ThemeTokens,
    on: Sink<S>,
) -> Vec<El> {
    let selected = if offset == 0 {
        v.menu.selected
    } else {
        v.menu.sub_selected
    };
    rows.iter()
        .enumerate()
        .map(|(i, row)| {
            if row.sep {
                return el().h(1.0).my(4.0).mx(6.0).fill(t.border);
            }
            let highlighted = selected == (i as isize);
            let mut item = el()
                .key(format!("menu-row-{offset}-{i}"))
                .h(MENU_ITEM_HEIGHT)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .radius(8.0)
                .role(if row.toggle {
                    "menuitemcheckbox"
                } else {
                    "menuitem"
                })
                .checked(row.checked)
                .label(row.label.clone().unwrap_or_default());
            if highlighted {
                item = item.fill(t.control_hover());
            } else {
                item = item.hover_fill(t.control_hover());
            }
            if let Some(glyph) = row.icon.as_deref().and_then(icons::for_menu) {
                item = item.child(icon(glyph, 16.0).color(t.muted_foreground));
            }
            item = item.child(
                el().grow(1.0).child(
                    text(row.label.clone().unwrap_or_default())
                        .font(TextStyle::new(13.0, 400.0))
                        .color(t.card_foreground()),
                ),
            );
            if row.checked {
                item = item.child(icon(&icons::CHECK, 16.0).color(t.foreground));
            }
            if let Some(hint) = &row.hint {
                item = item.child(
                    text(hint.clone())
                        .font(TextStyle::new(11.0, 400.0))
                        .color(t.muted_foreground),
                );
            }
            if row.id.as_deref() == Some("pet-menu") {
                item = item
                    .child(icon(&icons::CHEVRON_RIGHT, 14.0).color(t.muted_foreground))
                    .expanded(v.menu.submenu);
            }
            let action = shell::menu_action(row);
            let is_submenu = row.id.as_deref() == Some("pet-menu");
            let open = v.menu.submenu;
            let hover_index = offset + i;
            item.hit()
                .on_press_tx::<S>(move |state, _| match (&action, is_submenu) {
                    (Some(action), false) => on(state, OverlayEvent::MenuPick(action.clone())),
                    (_, true) => on(state, OverlayEvent::MenuSubmenu(!open)),
                    _ => {}
                })
                .on_hover::<S>(move |state| on(state, OverlayEvent::MenuHover(hover_index)))
        })
        .collect()
}

// ---- demo scenes --------------------------------------------------------------------------

/// A fixed sample state for each UI scene, so Phase 3B can snapshot the overlay headlessly.
pub fn demo_state(scene: &str) -> OverlayViewState {
    demo_state_with_theme(scene, ResolvedTheme::Dark)
}

/// [`demo_state`] in the requested theme, for light and dark snapshots.
pub fn demo_state_with_theme(scene: &str, theme: ResolvedTheme) -> OverlayViewState {
    let mut state = OverlayViewState::new(LoadedSprite::pip());
    state.theme = ThemeTokens::for_theme(theme);
    state.now_ms = 1_700_000_000_000;
    state.sim.cursor = t3pet_core::physics::Cursor {
        x: 300.0,
        y: 400.0,
        has: true,
        moved_at: 0.0,
    };
    state.sim.x = 720.0;
    state.sim.alt = 0.0;
    state.sim.frame.row = 0;
    state.rest_dot = shell::rest_dot(Some("working"), 2);
    state.cards = demo_cards(state.now_ms);

    match scene {
        "idle" => {}
        "working" => {
            state.shell = ShellState::Hovered;
            state.view = ShellView::Pill;
            state.rest_dot = None;
            state.live = Some(demo_live(LiveState::Working));
            state.sim.frame.row = 7;
        }
        "waiting" => {
            state.shell = ShellState::Hovered;
            state.view = ShellView::Pill;
            state.rest_dot = None;
            state.live = Some(demo_live(LiveState::Waiting));
            state.sim.frame.row = 6;
        }
        "expanded-stack" => {
            state.shell = ShellState::Expanded;
            state.view = ShellView::Deck;
            state.rest_dot = None;
            state.keys_active = true;
            state.cards.truncate(4);
        }
        "swipe-settle" | "swipe-settle-armed" | "settle-refused" => {
            state.shell = ShellState::Expanded;
            state.view = ShellView::Deck;
            state.rest_dot = None;
            state.can_command = true;
            state.cards.truncate(3);
            match scene {
                "swipe-settle" => state.swipe_x = 60.0,
                "swipe-settle-armed" => state.swipe_x = 120.0,
                _ => {
                    let id = state.cards[0].id.clone();
                    state.card_error = Some((id, "Not settled: no answer".to_owned()));
                }
            }
        }
        "snooze-menu" | "snooze-refused" => {
            state.shell = ShellState::Expanded;
            state.view = ShellView::Deck;
            state.rest_dot = None;
            state.can_command = true;
            state.cards.truncate(3);
            let id = state.cards[0].id.clone();
            if scene == "snooze-menu" {
                state.prepare();
                state.menu = MenuState::snooze_for(&state, &id);
            } else {
                state.card_error = Some((id, "Not snoozed: no answer".to_owned()));
            }
        }
        "live-stop" => {
            state.shell = ShellState::Expanded;
            state.view = ShellView::Deck;
            state.rest_dot = None;
            state.live = Some(demo_live(LiveState::Working));
            state.can_command = true;
            state.cards.truncate(2);
            state.sim.frame.row = 7;
        }
        "reply-bar" => {
            state.shell = ShellState::Expanded;
            state.view = ShellView::Deck;
            state.rest_dot = None;
            state.can_command = true;
            state.reply.open = true;
            state.reply_edit = TextEdit::new("Send the release notes first.");
            state.cards.truncate(2);
        }
        "live-reply" => {
            state.shell = ShellState::Expanded;
            state.view = ShellView::Deck;
            state.rest_dot = None;
            state.live = Some(demo_live(LiveState::Working));
            state.can_command = true;
            state.reply.open = true;
            state.reply_edit = TextEdit::new("Also check the timer on the second card.");
            state.cards.truncate(2);
            state.sim.frame.row = 7;
        }
        "context-menu" => {
            state.view = ShellView::Pill;
            state.shell = ShellState::Hovered;
            let (rows, sub) = MenuState::build(true, false, 2, &[], None);
            state.menu = MenuState::open_at(843.0, 573.0, rows, sub);
        }
        _ => panic!("unknown demo scene {scene}"),
    }
    state.prepare();
    let b = compute_overlay_box(&state, state.work.0, state.work.1);
    state.viewport_origin = (b.x, b.y);
    state
}

fn demo_live(state: LiveState) -> LiveCard {
    LiveCard {
        state,
        title: "Fix the flaky card spinner".to_owned(),
        thread_id: Some("thread-1".to_owned()),
        run_id: Some("run-live".to_owned()),
        more: 2,
        subagents: 1,
        thread_ids: vec!["thread-1".to_owned(), "thread-2".to_owned()],
        thought: Some("Checking the frame timing".to_owned()),
    }
}

fn demo_cards(now: u64) -> Vec<CardView> {
    let sample = [
        (
            "run-1",
            "Fix the flaky card spinner",
            cards::RunOutcome::Completed,
            "The spinner now keeps its phase between updates.",
            2,
            false,
        ),
        (
            "run-2",
            "Port the status poller to Rust",
            cards::RunOutcome::Completed,
            "Read-only SQLite, 250 ms poll, one worker thread.",
            18,
            false,
        ),
        (
            "run-3",
            "Release v0.6.3",
            cards::RunOutcome::Failed,
            "The tag push was rejected because the branch moved.",
            240,
            true,
        ),
        (
            "run-4",
            "Design the glass card stack",
            cards::RunOutcome::Completed,
            "Four layers, 7px apart, 2% smaller and 22% fainter each.",
            2_000,
            true,
        ),
    ];
    sample
        .iter()
        .map(|(id, title, status, snippet, minutes, read)| CardView {
            id: (*id).to_owned(),
            title: (*title).to_owned(),
            status: *status,
            completed_at: now.saturating_sub(minutes * 60_000),
            snippet: (*snippet).to_owned(),
            read: *read,
            woke_at: None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Cx, Env, Runtime};

    /// The overlay's real view, with a state that records the events it gets. A headless frame
    /// runs the same element tree, Taffy layout and hit lists the app would.
    struct Demo {
        state: OverlayViewState,
        events: Vec<OverlayEvent>,
    }

    impl Demo {
        fn new(state: OverlayViewState) -> Self {
            Self {
                state,
                events: Vec::new(),
            }
        }
    }

    fn demo_sink(s: &mut Demo, event: OverlayEvent) {
        // The app's half, only as far as the view needs it: opening and closing the bar.
        match &event {
            OverlayEvent::ReplyOpen => s.state.reply.open = true,
            OverlayEvent::ReplyClose => s.state.reply.open = false,
            _ => {}
        }
        s.events.push(event);
    }

    fn demo_view(s: &Demo, cx: &mut Cx<Demo>) -> El {
        cx.reduced_motion(s.state.reduced_motion);
        view(&s.state, demo_sink, |demo: &mut Demo| {
            &mut demo.state.reply_edit
        })
    }

    fn demo_runtime(state: OverlayViewState) -> Runtime<Demo> {
        Runtime::new(
            Demo::new(state),
            demo_view,
            (1100.0, 800.0),
            Env::new(true, 1.0),
        )
    }

    fn press_at(rt: &mut Runtime<Demo>, key: &str) {
        let rect = rect_of(rt, key);
        let (x, y) = (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
    }

    fn labels(rt: &Runtime<Demo>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|info| !info.exiting)
            .filter_map(|info| info.label)
            .collect()
    }

    fn focused_key(rt: &Runtime<Demo>) -> Option<String> {
        rt.elements()
            .into_iter()
            .find(|element| element.focused)
            .and_then(|element| element.key)
    }

    #[test]
    fn every_demo_scene_lays_out_headlessly() {
        for scene in [
            "idle",
            "working",
            "waiting",
            "expanded-stack",
            "context-menu",
        ] {
            let mut rt = demo_runtime(demo_state(scene));
            rt.frame(0.0);
            assert_eq!(rt.state.state.view, demo_state(scene).view);
        }
    }

    #[test]
    fn a_right_swipe_uncovers_the_settle_icon_only_while_it_can_settle() {
        let cue = |swipe_x: f32, can_command: bool, live: bool| {
            let mut state = demo_state("swipe-settle");
            state.swipe_x = swipe_x;
            state.can_command = can_command;
            if live {
                state.live = Some(demo_live(LiveState::Working));
            }
            let mut rt = demo_runtime(state);
            rt.frame(0.0);
            labels(&rt)
                .into_iter()
                .find(|label| label.ends_with("to settle"))
        };
        assert_eq!(
            cue(60.0, true, false).as_deref(),
            Some("Swipe further to settle")
        );
        assert_eq!(cue(96.0, true, false).as_deref(), Some("Release to settle"));
        assert_eq!(cue(20.0, true, false), None, "too little room yet");
        assert_eq!(cue(-120.0, true, false), None, "left only dismisses");
        assert_eq!(cue(120.0, false, false), None, "not connected");
        assert_eq!(cue(120.0, true, true), None, "a live card cannot be swiped");
    }

    #[test]
    fn a_finished_card_offers_snooze_only_while_connected_and_not_replying() {
        let offered = |change: fn(&mut OverlayViewState)| {
            let mut state = demo_state("snooze-refused");
            change(&mut state);
            let mut rt = demo_runtime(state);
            rt.frame(0.0);
            rect_of_opt(&rt, "card-snooze").is_some()
        };
        assert!(offered(|_| {}));
        assert!(!offered(|s| s.can_command = false));
        assert!(!offered(|s| s.reply.open = true));
        assert!(!offered(|s| s.live = Some(demo_live(LiveState::Working))));
    }

    #[test]
    fn the_snooze_button_asks_for_its_card_and_nothing_else() {
        let mut rt = demo_runtime(demo_state("snooze-refused"));
        rt.frame(0.0);
        press_at(&mut rt, "card-snooze");
        assert!(
            rt.state
                .events
                .contains(&OverlayEvent::SnoozeOpen("run-1".to_owned()))
        );
        assert!(
            !rt.state
                .events
                .iter()
                .any(|event| matches!(event, OverlayEvent::OpenCard(_)))
        );
    }

    #[test]
    fn the_snooze_menu_leaves_its_card_in_view_and_picks_a_row() {
        let state = demo_state("snooze-menu");
        let menu = menu_panel_rect(&state);
        let deck = state.layout().deck_rect();
        let card_y = match state.layout().placement.side {
            Side::Below => deck.y,
            Side::Above => deck.bottom() - CARD_HEIGHT,
        };
        assert!(menu.y >= card_y + CARD_HEIGHT || menu.bottom() <= card_y);
        assert!((menu.right() - deck.right()).abs() < 0.5);

        let mut rt = demo_runtime(state);
        rt.frame(0.0);
        let labels = labels(&rt);
        assert!(labels.iter().any(|label| label == "Snooze"));
        assert!(!labels.iter().any(|label| label == "Pet menu"));
        press_at(&mut rt, "menu-row-0-1");
        assert!(rt.state.events.iter().any(|event| matches!(
            event,
            OverlayEvent::MenuPick(action) if action.id == "snooze-tomorrow"
        )));
    }

    fn rect_of(rt: &Runtime<Demo>, key: &str) -> [f32; 4] {
        rect_of_opt(rt, key).unwrap_or_else(|| panic!("no element keyed {key}"))
    }

    fn rect_of_opt(rt: &Runtime<Demo>, key: &str) -> Option<[f32; 4]> {
        rt.elements()
            .into_iter()
            .find(|info| info.key.as_deref() == Some(key) && !info.exiting)
            .map(|info| info.rect)
    }

    #[test]
    fn the_pet_pill_deck_and_cards_land_where_the_layout_says() {
        let state = demo_state("expanded-stack");
        let (ox, oy) = state.viewport_origin;
        let layout = state.layout();
        let deck = layout.deck_rect();
        let pill = layout.pill_rect();
        let mut rt = demo_runtime(demo_state("expanded-stack"));
        rt.frame(0.0);

        // The drawn sheet frame is 192 art px wide at scale 1, feet on the ground; the element
        // that takes the pointer is the painted pet inside it, not the transparent margin.
        let art = rect_of(&rt, "pet-art");
        assert!((art[2] - 192.0).abs() < 0.5, "art width {art:?}");
        assert!((art[3] - 208.0).abs() < 0.5, "art height {art:?}");
        let pet = rect_of(&rt, "pet");
        let boxed = state.pet_box();
        assert!((pet[0] - (boxed.l - ox)).abs() < 0.5, "pet left {pet:?}");
        assert!((pet[1] - (boxed.t - oy)).abs() < 0.5, "pet top {pet:?}");
        assert!(
            (pet[2] - (boxed.r - boxed.l)).abs() < 0.5,
            "pet width {pet:?}"
        );
        assert!(
            (pet[3] - (boxed.b - boxed.t)).abs() < 0.5,
            "pet height {pet:?}"
        );
        assert!(
            pet[2] < art[2] - 1.0,
            "the hitbox is tighter than the frame"
        );
        assert!(
            pet[3] < art[3] - 1.0,
            "the hitbox is tighter than the frame"
        );

        let deck_rect = rect_of(&rt, "deck");
        assert!((deck_rect[0] - (deck.x - ox)).abs() < 0.5);
        assert!((deck_rect[1] - (deck.y - oy)).abs() < 0.5);
        assert!((deck_rect[2] - CARD_WIDTH).abs() < 0.5);

        let pill_rect = rect_of(&rt, "pill");
        assert!((pill_rect[0] - (pill.x - ox)).abs() < 0.5);
        assert!((pill_rect[1] - (pill.y - oy)).abs() < 0.5);

        let card = rect_of(&rt, "card-run-1");
        assert!(card[3] > 0.0, "the front card is laid out");
        // The card is a sibling of the deck, so it sits on the deck rather than one deck-origin
        // below it (the bug a live overlay showed but a headless window, with the deck at the
        // top of its box, hid).
        let below = layout.placement.side == Side::Below;
        let expected_y = if below {
            deck_rect[1]
        } else {
            deck_rect[1] + deck_rect[3] - CARD_HEIGHT
        };
        assert!((card[0] - deck_rect[0]).abs() < 0.5, "card x {card:?}");
        assert!((card[1] - expected_y).abs() < 0.5, "card y {card:?}");
    }

    #[test]
    fn the_menu_and_its_submenu_stay_inside_the_work_area() {
        let mut state = demo_state("context-menu");
        state.menu.submenu = true;
        let menu = menu_rect(&state.menu, state.work);
        let sub = menu_submenu_rect(&state.menu, state.work).unwrap();
        for rect in [menu, sub] {
            assert!(rect.x >= 0.0 && rect.right() <= state.work.0);
            assert!(rect.y >= 0.0 && rect.bottom() <= state.work.1);
        }
        let mut rt = demo_runtime(state);
        rt.frame(0.0);
        assert!(rect_of(&rt, "menu")[3] > 0.0);
        assert!(rect_of(&rt, "menu-sub")[3] > 0.0);
    }

    #[test]
    fn every_demo_scene_builds_and_has_a_box() {
        for scene in [
            "idle",
            "working",
            "waiting",
            "expanded-stack",
            "live-stop",
            "reply-bar",
            "live-reply",
            "context-menu",
        ] {
            let state = demo_state(scene);
            assert!(state.viewport_origin.0 >= 0.0);
            let b = compute_overlay_box(&state, state.work.0, state.work.1);
            assert!(b.width >= 1.0 && b.height >= 1.0);
            assert!(b.x >= 0.0 && b.y >= 0.0);
            assert!(b.right() <= state.work.0 && b.bottom() <= state.work.1);
        }
    }

    #[test]
    fn a_woken_card_shows_its_text_until_the_wake_is_acknowledged() {
        let mut state = demo_state("expanded-stack");
        state.live = None;
        state.front = 0;
        state.cards[0].woke_at = Some(state.cards[0].completed_at + 1);
        let mut rt = demo_runtime(state);
        let shows_woke = |rt: &Runtime<Demo>| {
            rt.elements().into_iter().any(|element| {
                !element.exiting
                    && element.text.as_deref() == Some("Woke")
                    && element.rect[2] > 0.0
                    && element.rect[3] > 0.0
            })
        };
        rt.frame(0.0);
        assert!(shows_woke(&rt));

        rt.update(|demo, _| demo.state.cards[0].woke_at = None);
        rt.frame(1.0 / 60.0);
        assert!(!shows_woke(&rt));
    }

    #[test]
    fn the_stack_scene_shows_four_cards_and_the_menu_opens() {
        let stack = demo_state("expanded-stack");
        assert_eq!(stack.view, ShellView::Deck);
        assert_eq!(stack.deck().len(), 4);
        let menu = demo_state("context-menu");
        assert!(menu.menu.open);
        assert!(!menu.menu.rows.is_empty());
    }

    #[test]
    fn the_box_keeps_the_rest_dot_room_while_the_pill_is_up() {
        let mut state = demo_state("idle");
        assert!(state.rest_dot.is_some());
        assert_eq!(state.view, ShellView::None);
        // A pet with room below it, so the pill sits under it, as on a pet standing on the floor
        // with the pill below (#228).
        let mut raised = false;
        for alt in [100.0, 200.0, 300.0, 400.0, 500.0] {
            state.sim.alt = alt;
            if state.layout().placement.side == Side::Below {
                raised = true;
                break;
            }
        }
        assert!(raised, "no height puts the pill below the pet");
        let idle = compute_overlay_box(&state, state.work.0, state.work.1);
        state.view = ShellView::Pill;
        let hovered = compute_overlay_box(&state, state.work.0, state.work.1);
        assert_eq!(
            idle.y, hovered.y,
            "the window's top must not move when the pill appears (#228)"
        );
    }

    #[test]
    fn the_box_holds_the_pet_and_the_open_stack() {
        let state = demo_state("expanded-stack");
        let b = compute_overlay_box(&state, state.work.0, state.work.1);
        let layout = state.layout();
        let deck = layout.deck_rect();
        assert!(b.x <= deck.x && b.right() >= deck.right());
        assert!(b.y <= deck.y && b.bottom() >= deck.bottom());
        let pet = state.pet_box();
        assert!(b.x <= pet.l && b.right() >= pet.r);
    }

    #[test]
    fn opening_and_closing_the_deck_does_not_change_the_box() {
        // With cards the window already holds the deck's room, so the deck coming and going never
        // resizes or moves it (#223).
        let mut state = demo_state("expanded-stack");
        assert_eq!(state.view, ShellView::Deck);
        let open = compute_overlay_box(&state, state.work.0, state.work.1);
        for view in [ShellView::None, ShellView::Pill] {
            state.view = view;
            let shut = compute_overlay_box(&state, state.work.0, state.work.1);
            assert_eq!(shut, open, "the box changed with the deck {view:?}");
        }
    }

    #[test]
    fn without_cards_the_box_stays_pet_sized() {
        let mut state = demo_state("expanded-stack");
        state.live = None;
        state.cards.clear();
        state.view = ShellView::None;
        let none = compute_overlay_box(&state, state.work.0, state.work.1);
        let with_cards = demo_state("expanded-stack");
        let deck = compute_overlay_box(&with_cards, with_cards.work.0, with_cards.work.1);
        assert!(none.width < deck.width && none.height < deck.height);
    }

    #[test]
    fn stepping_and_keeping_the_front_stay_in_range() {
        let mut state = demo_state("expanded-stack");
        state.front = 3;
        assert_eq!(state.front_index(), 3);
        state.cards.truncate(1);
        assert_eq!(state.front_index(), 0);
    }

    #[test]
    fn a_menu_near_the_edge_is_kept_inside_the_work_area() {
        let mut state = demo_state("context-menu");
        state.menu.anchor = (1435.0, 895.0);
        let rect = menu_rect(&state.menu, state.work);
        assert!(rect.right() <= state.work.0);
        assert!(rect.bottom() <= state.work.1);
    }

    #[test]
    fn a_closed_pill_above_the_pet_does_not_cover_its_face() {
        for scene in ["working", "waiting"] {
            let state = demo_state(scene);
            assert_eq!(state.view, ShellView::Pill);
            let layout = state.layout();
            assert_eq!(layout.placement.side, Side::Above, "{scene}");
            let pill = layout.pill_rect();
            let pet = state.pet_box();
            let pet_rect = RectF::new(pet.l, pet.t, pet.r - pet.l, pet.b - pet.t);
            assert_eq!(
                physics::overlap(pill, pet_rect),
                0.0,
                "{scene}: pill {pill:?} overlaps pet {pet_rect:?}"
            );
        }
    }

    #[test]
    fn an_open_stack_centres_the_pill_on_the_pet() {
        let state = demo_state("expanded-stack");
        assert_eq!(state.view, ShellView::Deck);
        let layout = state.layout();
        let pet = state.pet_box();
        let pill = layout.pill_rect();
        let pill_centre = pill.x + pill.width / 2.0;
        let pet_centre = (pet.l + pet.r) / 2.0;
        assert!(
            (pill_centre - pet_centre).abs() < 1.0,
            "pill centre {pill_centre}, pet centre {pet_centre}"
        );
    }

    #[test]
    fn the_spinner_turns_under_reduced_motion() {
        use std::f32::consts::{FRAC_PI_2, TAU};

        let mut state = demo_state("working");
        state.shell = ShellState::Expanded;
        state.view = ShellView::Deck;
        state.reduced_motion = true;
        assert_eq!(
            state.now_ms % 1000,
            0,
            "the test starts at the top of a turn"
        );
        let mut rt = demo_runtime(state);
        rt.frame(0.0);
        let bell = rt.presented_pose("spin-bell").expect("the bell spinner");
        let card = rt.presented_pose("spin-card").expect("the card spinner");
        assert_eq!(bell.rotation(), 0.0);

        rt.update(|s, _| s.state.now_ms += 250);
        rt.frame(0.0);
        let turned_bell = rt.presented_pose("spin-bell").expect("the bell spinner");
        let turned_card = rt.presented_pose("spin-card").expect("the card spinner");
        let quarter = |from: f32, to: f32| (to - from).rem_euclid(TAU);
        assert!(
            (quarter(bell.rotation(), turned_bell.rotation()) - FRAC_PI_2).abs() < 1e-3,
            "the bell spinner turned {:?} in 250 ms",
            turned_bell.rotation() - bell.rotation()
        );
        assert!(
            (quarter(card.rotation(), turned_card.rotation()) - FRAC_PI_2).abs() < 1e-3,
            "the card spinner turned {:?} in 250 ms",
            turned_card.rotation() - card.rotation()
        );
    }

    #[test]
    fn the_spinner_keeps_its_loop_without_reduced_motion() {
        let mut state = demo_state("working");
        state.shell = ShellState::Expanded;
        state.view = ShellView::Deck;
        state.reduced_motion = false;
        let mut rt = demo_runtime(state);
        rt.frame(0.0);
        assert!(rt.presented_pose("spin-bell").is_some());
        assert!(rt.presented_pose("spin-card").is_some());
    }

    #[test]
    fn the_spinner_drawing_turns_without_reduced_motion() {
        fn spinner_view(state: &OverlayViewState, cx: &mut Cx<OverlayViewState>) -> El {
            cx.reduced_motion(state.reduced_motion);
            spinner(
                state,
                "spinner",
                18.0,
                icon(&icons::LOADER, 18.0).color(Color::WHITE),
            )
        }

        let mut state = demo_state("working");
        state.reduced_motion = false;
        let mut rt = Runtime::new(state, spinner_view, (18.0, 18.0), Env::new(true, 1.0));
        let drawing = |rt: &Runtime<OverlayViewState>| {
            rt.instances
                .iter()
                .map(|i| [i.rect, i.radii, i.border, i.params, i.uv])
                .collect::<Vec<_>>()
        };

        assert!(rt.frame(0.0), "the spinner requests more frames");
        let before = drawing(&rt);
        assert!(!before.is_empty(), "the loader icon is drawn");
        assert!(rt.frame(0.25), "the spinner keeps requesting frames");
        assert_ne!(drawing(&rt), before, "the drawn icon turns in 250 ms");

        // App updates rebuild the view while a thread streams; they must not reset the loop.
        let before_update = drawing(&rt);
        rt.update(|state, _| state.now_ms += 250);
        rt.frame(0.0);
        assert_eq!(drawing(&rt), before_update, "a rebuild keeps the phase");
        assert!(rt.frame(0.25), "the loop survives a view rebuild");
        assert_ne!(drawing(&rt), before_update, "the icon keeps turning");
    }

    #[test]
    fn the_bell_button_has_one_status_icon() {
        for scene in ["working", "waiting"] {
            let mut rt = demo_runtime(demo_state(scene));
            rt.frame(0.0);
            let elements = rt.elements();
            let bell = elements
                .iter()
                .position(|info| {
                    info.role == "button" && info.label.as_deref() == Some("Show completed threads")
                })
                .unwrap_or_else(|| panic!("{scene}: no bell button"));
            let children = elements
                .iter()
                .filter(|info| info.parent == Some(bell))
                .count();
            assert_eq!(children, 1, "{scene}: bell has {children} icon children");
        }
    }

    #[test]
    fn stop_and_message_exist_only_on_a_connected_live_card() {
        let mut rt = demo_runtime(demo_state("live-stop"));
        rt.frame(0.0);
        let words = labels(&rt);
        assert!(
            words
                .iter()
                .any(|label| label == "Stop Fix the flaky card spinner"),
            "{words:?}"
        );
        assert!(
            words
                .iter()
                .any(|label| label == "Message Fix the flaky card spinner"),
            "{words:?}"
        );
        assert!(rect_of(&rt, "card-stop")[3] > 0.0);

        // No live socket, no commands.
        rt.update(|demo, _| demo.state.can_command = false);
        rt.frame(0.0);
        let words = labels(&rt);
        assert!(
            !words.iter().any(|label| label.starts_with("Stop ")),
            "{words:?}"
        );
        assert!(
            !words.iter().any(|label| label.starts_with("Message ")),
            "{words:?}"
        );
    }

    #[test]
    fn the_reply_bar_opens_focused_sends_and_closes() {
        let mut state = demo_state("expanded-stack");
        state.can_command = true;
        let mut rt = demo_runtime(state);
        rt.frame(0.0);
        assert!(
            labels(&rt)
                .iter()
                .any(|label| label.starts_with("Reply to ")),
            "a completed card can be replied to"
        );

        press_at(&mut rt, "card-reply");
        assert!(rt.state.state.reply.open);
        assert!(rt.state.events.contains(&OverlayEvent::ReplyOpen));
        assert_eq!(
            focused_key(&rt).as_deref(),
            Some(REPLY_INPUT),
            "the field takes the keys when the bar opens"
        );
        assert!(rect_of(&rt, "reply-send")[3] > 0.0);
        assert!(
            labels(&rt)
                .iter()
                .all(|label| label != "Queue message" && label != "Steer run with message"),
            "a completed card sends, it does not queue or steer"
        );

        rt.key(rune::KeyEvent {
            key: Key::Escape,
            mods: Default::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.state.reply.open, "Escape closes the bar");
        assert!(rt.state.events.contains(&OverlayEvent::ReplyClose));
        assert_eq!(focused_key(&rt), None, "the field gives the keys back");
        assert!(rect_of_opt(&rt, "reply-bar").is_none(), "the bar is gone");

        press_at(&mut rt, "card-reply");
        rt.key(rune::KeyEvent {
            key: Key::Text("H".into()),
            mods: Default::default(),
        });
        rt.key(rune::KeyEvent {
            key: Key::Text("i".into()),
            mods: Default::default(),
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state.state.reply_edit.text, "Hi",
            "typing reaches the app's field"
        );
        press_at(&mut rt, "reply-send");
        assert!(
            rt.state
                .events
                .contains(&OverlayEvent::ReplySend(ReplyMode::Start)),
            "Send is usable once there is text"
        );
    }

    #[test]
    fn a_live_card_chooses_queue_or_steer() {
        let mut rt = demo_runtime(demo_state("live-reply"));
        rt.frame(0.0);
        let labels = labels(&rt);
        assert!(
            labels.iter().any(|label| label == "Queue message"),
            "{labels:?}"
        );
        assert!(
            labels.iter().any(|label| label == "Steer run with message"),
            "{labels:?}"
        );
        assert!(
            labels.iter().all(|label| label != "Send follow-up"),
            "a live card queues or steers rather than starting a run"
        );
        assert!(rect_of(&rt, "reply-queue")[3] > 0.0);
        assert!(rect_of(&rt, "reply-steer")[3] > 0.0);

        press_at(&mut rt, "reply-queue");
        assert!(
            rt.state
                .events
                .contains(&OverlayEvent::ReplySend(ReplyMode::Queue))
        );
        press_at(&mut rt, "reply-steer");
        assert!(
            rt.state
                .events
                .contains(&OverlayEvent::ReplySend(ReplyMode::Steer))
        );
    }

    #[test]
    fn the_reply_bar_sits_one_gap_from_the_front_card_inside_the_box() {
        let state = demo_state("reply-bar");
        let layout = state.layout();
        let bar = layout.reply_rect().expect("a bar");
        let deck = layout.deck_rect();
        let below = layout.placement.side == Side::Below;
        let card_y = if below {
            deck.y
        } else {
            deck.y + deck.height - CARD_HEIGHT
        };
        let expected = if below {
            card_y + CARD_HEIGHT + DECK_GAP
        } else {
            card_y - DECK_GAP - REPLY_BAR_HEIGHT
        };
        assert!((bar.y - expected).abs() < 0.01, "bar {bar:?}");
        assert_eq!(bar.width, CARD_WIDTH);
        assert_eq!(bar.height, REPLY_BAR_HEIGHT);
        let boxed = compute_overlay_box(&state, state.work.0, state.work.1);
        assert!(boxed.y <= bar.y && boxed.bottom() >= bar.bottom());

        // Opening the bar reserves its room, so the deck and the pill do not move.
        let mut closed = demo_state("reply-bar");
        closed.reply.open = false;
        let open_layout = state.layout();
        let closed_layout = closed.layout();
        assert!((open_layout.deck_rect().y - closed_layout.deck_rect().y).abs() < 0.01);
        assert!((open_layout.pill_rect().y - closed_layout.pill_rect().y).abs() < 0.01);

        let mut rt = demo_runtime(demo_state("reply-bar"));
        rt.frame(0.0);
        let drawn = rect_of(&rt, "reply-bar");
        let (_, oy) = demo_state("reply-bar").viewport_origin;
        assert!((drawn[1] - (bar.y - oy)).abs() < 0.5, "{drawn:?}");
        assert!((drawn[3] - REPLY_BAR_HEIGHT).abs() < 0.5, "{drawn:?}");
    }

    #[test]
    fn a_click_on_the_transparent_margin_does_not_grab_the_pet() {
        let state = demo_state("expanded-stack");
        let (ox, oy) = state.viewport_origin;
        let b = state.pet_box();
        let mut rt = demo_runtime(demo_state("expanded-stack"));
        rt.frame(0.0);
        let art = rect_of(&rt, "pet-art");
        // Inside the drawn frame, just outside the painted pet's left edge.
        let (mx, my) = (b.l - ox - 2.0, (b.t + b.b) / 2.0 - oy);
        assert!(
            mx >= art[0] && my >= art[1] && my <= art[1] + art[3],
            "the chosen point is not in the margin"
        );
        let picked = rt.element_at_with(mx, my, rune::Pick::new().interactive(true));
        assert_ne!(
            picked.and_then(|p| p.key().map(str::to_owned)).as_deref(),
            Some("pet"),
            "the margin grabs the pet"
        );
        // The middle of the pet is.
        let (cx, cy) = ((b.l + b.r) / 2.0 - ox, (b.t + b.b) / 2.0 - oy);
        let picked = rt.element_at_with(cx, cy, rune::Pick::new().interactive(true));
        assert_eq!(
            picked.and_then(|p| p.key().map(str::to_owned)).as_deref(),
            Some("pet")
        );
    }

    #[test]
    fn a_point_outside_the_menu_is_not_on_it() {
        let mut state = demo_state("context-menu");
        let panel = menu_panel_rect(&state);
        let inside = (panel.x + 4.0, panel.y + 4.0);
        assert!(menu_contains(&state, inside.0, inside.1));

        let outside = (panel.right() + 20.0, panel.bottom() + 20.0);
        assert!(!menu_contains(&state, outside.0, outside.1));

        // The submenu counts as the menu too, so opening a pet does not close it.
        state.menu.submenu = true;
        let sub = menu_submenu_panel_rect(&state).expect("a submenu rect");
        assert!(menu_contains(&state, sub.x + 4.0, sub.y + 4.0));
        assert!(!menu_contains(&state, 0.0, 0.0));
    }

    /// Re-origins a demo scene onto a pet-sized window, as the app does each frame: the box is the
    /// content's union and the origin is where the window sits, kept inside the work area.
    fn pet_sized(state: &mut OverlayViewState) -> ViewportBox {
        let b = compute_overlay_box(state, state.work.0, state.work.1);
        state.viewport_origin = (b.x, b.y);
        b
    }

    #[test]
    fn visible_children_fit_inside_the_pet_sized_runtime() {
        // The window shows only the box around the content and the renderer subtracts the box's
        // origin from every position (#189). So with the origin well away from the work area's
        // top-left corner, no drawn element may land at a negative window coordinate: that is the
        // cut-off a wrong origin causes, and a full-work-area window could not show it.
        for scene in [
            "idle",
            "working",
            "waiting",
            "expanded-stack",
            "live-stop",
            "reply-bar",
            "live-reply",
            "context-menu",
        ] {
            let mut state = demo_state(scene);
            state.sim.x = 900.0;
            let bounds = pet_sized(&mut state);
            let (ox, oy) = state.viewport_origin;
            let mut rt = Runtime::new(
                Demo::new(state),
                demo_view,
                (bounds.width, bounds.height),
                Env::new(true, 1.0),
            );
            assert!(
                ox > 0.0 && oy >= 0.0,
                "{scene}: origin {ox},{oy} is at the corner"
            );
            rt.frame(0.0);
            for key in [
                "pet",
                "pill",
                "deck",
                "card-run-1",
                "rest-dot",
                "reply-bar",
                "menu",
            ] {
                let Some([x, y, w, h]) = rect_of_opt(&rt, key) else {
                    continue;
                };
                assert!(
                    x >= -1.0 && y >= -1.0,
                    "{scene}: {key} at {x},{y} is above or left of the window origin"
                );
                assert!(w >= 0.0 && h >= 0.0, "{scene}: {key} has a negative size");
                assert!(
                    x + w <= bounds.width + 1.0 && y + h <= bounds.height + 1.0,
                    "{scene}: {key} extends past the viewport's right or bottom edge"
                );
            }
        }
    }
}
