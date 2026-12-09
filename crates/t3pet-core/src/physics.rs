//! The pet's motion, its press and drag handling, and the pure display and viewport maths.
//!
//! [`PetSimulation::step`] is deterministic: it takes the elapsed and absolute time and touches no
//! DOM, GPU or clock, so a headless test can drive it frame by frame and the Rune renderer can let
//! it rest at ~0% CPU between animation plays.

use crate::pet_model::{FrameBox, PetAnim, idle_cycle};
use crate::{PetState, Point};

// ---- rectangle maths and the display ----------------------------------------------------

/// A rectangle in DIP, with the primary display's top-left as the origin.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// The pet's hit box in window pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PetBox {
    pub l: f32,
    pub r: f32,
    pub t: f32,
    pub b: f32,
}

impl RectF {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(self) -> f32 {
        self.y + self.height
    }

    pub fn centre(self) -> Point {
        Point::new(self.x + self.width / 2.0, self.y + self.height / 2.0)
    }
}

/// Slack around the content, so a corner badge is never cut off.
pub const PAD: f32 = 8.0;

/// The window's box as a viewport onto one display's work area.
pub type ViewportBox = RectF;

/// The smallest rectangle containing every non-empty rectangle.
pub fn union(rects: &[RectF]) -> Option<RectF> {
    let mut left = f32::INFINITY;
    let mut top = f32::INFINITY;
    let mut right = f32::NEG_INFINITY;
    let mut bottom = f32::NEG_INFINITY;
    let mut any = false;
    for rect in rects {
        if !rect.x.is_finite()
            || !rect.y.is_finite()
            || !rect.width.is_finite()
            || !rect.height.is_finite()
        {
            continue;
        }
        if rect.width <= 0.0 && rect.height <= 0.0 {
            continue;
        }
        any = true;
        left = left.min(rect.x);
        top = top.min(rect.y);
        right = right.max(rect.x + rect.width);
        bottom = bottom.max(rect.y + rect.height);
    }
    any.then(|| RectF::new(left, top, right - left, bottom - top))
}

/// The rectangle grown by `n` DIP on every side.
pub fn pad_rect(rect: RectF, n: f32) -> RectF {
    RectF::new(
        rect.x - n,
        rect.y - n,
        rect.width + 2.0 * n,
        rect.height + 2.0 * n,
    )
}

/// The rectangle moved inside the work area, at least 1 by 1.
pub fn clamp_rect(rect: RectF, area: RectF) -> RectF {
    let left = area.x;
    let top = area.y;
    let right = area.x + area.width;
    let bottom = area.y + area.height;
    let x0 = left.max(rect.x.min(right - 1.0));
    let y0 = top.max(rect.y.min(bottom - 1.0));
    let x1 = right.min((rect.x + rect.width).max(x0 + 1.0));
    let y1 = bottom.min((rect.y + rect.height).max(y0 + 1.0));
    RectF::new(x0, y0, x1 - x0, y1 - y0)
}

/// Whole DIP: the near edges floored and the size rounded up plus one, so the box always holds the
/// content and keeps the same size while the content moves by fractions of a DIP.
pub fn round_rect(rect: RectF) -> RectF {
    RectF::new(
        rect.x.floor(),
        rect.y.floor(),
        rect.width.ceil().max(1.0) + 1.0,
        rect.height.ceil().max(1.0) + 1.0,
    )
}

/// The window's box for this frame: union, padded, kept inside the work area and rounded.
pub fn viewport_box(rects: &[RectF], area: RectF, padding: f32) -> Option<RectF> {
    if area.width.is_nan() || area.height.is_nan() || area.width <= 0.0 || area.height <= 0.0 {
        return None;
    }
    let union = union(rects)?;
    Some(clamp_rect(round_rect(pad_rect(union, padding)), area))
}

/// The box in screen DIP, which is what a window's `setBounds` takes.
pub fn to_screen(rect: RectF, area: RectF) -> RectF {
    RectF::new(area.x + rect.x, area.y + rect.y, rect.width, rect.height)
}

/// How long the window keeps a size its content has grown out of before it shrinks. A card deck
/// opening and closing, or a menu, changes the content for a moment; shrinking on the same frame
/// would add another resize during a brief layout transition.
pub const VIEWPORT_SHRINK_MS: u64 = 130;

/// The overlay window's size while the pet-sized viewport follows what it draws (#189). The
/// window's position is not smoothed: it moves with the content every frame, so only the size
/// needs care. A grow happens at once, because content that does not fit would be clipped, and a
/// shrink waits [`VIEWPORT_SHRINK_MS`] for the smaller size to hold, to reduce repeated
/// surface reconfiguration.
///
/// Pure and clock-free: the caller passes the frame's time, so a headless test can drive it. The
/// content's position is never passed in, so a pet walking while the size holds still cannot keep
/// a shrink waiting.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewportSizer {
    /// The size the window is at, in DIP. `None` before the first frame: that frame's wanted size
    /// is taken as it is, so the window starts at the pet rather than at the whole work area.
    size: Option<(f32, f32)>,
    /// A smaller size the content has wanted since the given millisecond.
    pending: Option<((f32, f32), u64)>,
}

impl ViewportSizer {
    /// A sizer already at `size`, for the box `main` creates the window at before the first tick.
    pub fn start_at(size: (f32, f32)) -> Self {
        Self {
            size: Some((size.0.max(1.0), size.1.max(1.0))),
            pending: None,
        }
    }

    /// Forgets the size and any pending shrink: a new display, scale or work area is a new frame
    /// of reference, so the box that arrives with it is taken as it is.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// This frame's window size for content wanting `want` DIP, at `now_ms`. `hold` keeps the
    /// current size and forgets a pending shrink: a held pet, an open menu or a swipe is content
    /// about to change again, and shrinking under the user's hand resizes the surface mid-gesture.
    pub fn step(&mut self, want: (f32, f32), now_ms: u64, hold: bool) -> (f32, f32) {
        let want = (want.0.max(1.0), want.1.max(1.0));
        let Some(size) = self.size else {
            self.size = Some(want);
            return want;
        };
        if want.0 > size.0 || want.1 > size.1 {
            // Grow at once on the axes that need it and leave the others alone; a smaller axis is
            // a shrink, which waits below.
            let grown = (size.0.max(want.0), size.1.max(want.1));
            self.size = Some(grown);
            self.pending = None;
            return grown;
        }
        if want == size || hold {
            self.pending = None;
            return size;
        }
        match self.pending {
            Some((held, since)) if held == want => {
                if now_ms.saturating_sub(since) >= VIEWPORT_SHRINK_MS {
                    self.size = Some(want);
                    self.pending = None;
                    want
                } else {
                    size
                }
            }
            _ => {
                self.pending = Some((want, now_ms));
                size
            }
        }
    }

    /// When a pending shrink falls due, so a caller with an idle pet can wake it for that frame.
    pub fn pending_shrink_at(&self) -> Option<u64> {
        self.pending.map(|(_, since)| since + VIEWPORT_SHRINK_MS)
    }

    /// The size the window is at, once a frame has run.
    pub fn size(&self) -> Option<(f32, f32)> {
        self.size
    }
}

/// The window's rectangle in work-area DIP: `content`'s box at the sizer's `size`, kept inside
/// `area` and moved as little as possible off the content.
///
/// The window's origin is the point the renderer subtracts from every position (#189), so the
/// content is only fully visible when it fits `size` and starts at or after the origin; the sizer
/// keeps the size at or above the content for that reason, and this clamps the window to the work
/// area at the screen's edges.
pub fn viewport_window(content: RectF, size: (f32, f32), area: RectF) -> RectF {
    viewport_window_from(None, content, size, area)
}

/// [`viewport_window`] that also knows the window it is moving from. While the size has not
/// changed, a window that still holds the content stays where it is: a held size (a shrink waiting
/// out [`VIEWPORT_SHRINK_MS`]) would otherwise slide the window toward the content or the screen
/// edge for no reason, a move the user sees as the whole pet and its card jumping (#219). A window
/// that has to move, or that is changing size, is placed as [`viewport_window`] places it.
pub fn viewport_window_from(
    prev: Option<RectF>,
    content: RectF,
    size: (f32, f32),
    area: RectF,
) -> RectF {
    let right = area.x + area.width;
    let bottom = area.y + area.height;
    let width = size.0.clamp(1.0, area.width.max(1.0));
    let height = size.1.clamp(1.0, area.height.max(1.0));
    let x = window_axis(
        prev.map(|p| (p.x, p.width)),
        width,
        (content.x, content.x + content.width),
        (area.x, right),
    );
    let y = window_axis(
        prev.map(|p| (p.y, p.height)),
        height,
        (content.y, content.y + content.height),
        (area.y, bottom),
    );
    RectF::new(x, y, width, height)
}

/// One axis of [`viewport_window_from`]: the window's start for a window of `len`.
fn window_axis(prev: Option<(f32, f32)>, len: f32, content: (f32, f32), area: (f32, f32)) -> f32 {
    let last_start = (area.1 - len).max(area.0);
    // The content's near edge if it fits, otherwise the far edge that keeps the window on screen;
    // the content is drawn exactly at its work-area position, so this also keeps its origin
    // within the window whenever it fits the size.
    let ideal = content.0.clamp(area.0, last_start);
    if let Some((start, prev_len)) = prev
        && prev_len == len
    {
        // The starts that still hold the content: not after its near edge, not before the point
        // that puts its far edge inside.
        let earliest = content.1 - len;
        let latest = content.0;
        if earliest <= latest {
            return start.clamp(earliest, latest).clamp(area.0, last_start);
        }
    }
    ideal
}

/// Whether a window got the rectangle it was asked for. A size 1 DIP off at a fractional scale is
/// Windows rounding, so it counts as applied.
pub fn rect_matches(want: RectF, got: RectF) -> bool {
    got.x == want.x
        && got.y == want.y
        && (got.width - want.width).abs() <= 1.0
        && (got.height - want.height).abs() <= 1.0
}

/// A display's bounds, with an id the caller chooses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayRect {
    pub id: u32,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl DisplayRect {
    pub fn new(id: u32, x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            id,
            x,
            y,
            width,
            height,
        }
    }

    pub fn bounds(self) -> RectF {
        RectF::new(self.x, self.y, self.width, self.height)
    }
}

/// Two rectangles' overlap area; 0 when they do not touch.
pub fn overlap(a: RectF, b: RectF) -> f32 {
    let w = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
    let h = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
    if w > 0.0 && h > 0.0 { w * h } else { 0.0 }
}

/// The display a rectangle overlaps most, or whose centre is nearest when it touches none.
pub fn pick_display(displays: &[DisplayRect], rect: RectF) -> Option<&DisplayRect> {
    if displays.is_empty() {
        return None;
    }
    let mut best = None;
    let mut best_area = 0.0;
    for display in displays {
        let area = overlap(rect, display.bounds());
        if area > best_area {
            best_area = area;
            best = Some(display);
        }
    }
    if let Some(best) = best {
        return Some(best);
    }
    let centre = rect.centre();
    displays.iter().min_by(|a, b| {
        let da = a.bounds().centre().distance_to(centre);
        let db = b.bounds().centre().distance_to(centre);
        da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
    })
}

/// The display a point is on: the first whose bounds contain it, else the nearest centre.
pub fn display_for_point(displays: &[DisplayRect], point: Point) -> Option<&DisplayRect> {
    for display in displays {
        if point.x >= display.x
            && point.x < display.x + display.width
            && point.y >= display.y
            && point.y < display.y + display.height
        {
            return Some(display);
        }
    }
    displays.iter().min_by(|a, b| {
        let da = a.bounds().centre().distance_to(point);
        let db = b.bounds().centre().distance_to(point);
        da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
    })
}

/// A screen point in a work area's own coordinates.
pub fn rebase(point: Point, work_area: RectF) -> Point {
    Point::new(point.x - work_area.x, point.y - work_area.y)
}

/// Why the overlay was told its display changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeReason {
    Init,
    Switch,
    Carry,
    Resize,
    Window,
}

impl ChangeReason {
    pub fn as_str(self) -> &'static str {
        match self {
            ChangeReason::Init => "init",
            ChangeReason::Switch => "switch",
            ChangeReason::Carry => "carry",
            ChangeReason::Resize => "resize",
            ChangeReason::Window => "window",
        }
    }
}

/// A carried pet keeps its drag going; otherwise a move to a different display is a fresh drop-in,
/// and a same-display re-fit keeps the caller's reason.
pub fn carry_reason(held: bool, changed: bool, fallback: ChangeReason) -> ChangeReason {
    if held {
        ChangeReason::Carry
    } else if changed {
        ChangeReason::Switch
    } else {
        fallback
    }
}

/// One line from the Windows helper: `left,top,right,bottom` in physical px, right and bottom
/// exclusive.
pub fn parse_rect(line: &str) -> Option<RectF> {
    let parts: Vec<&str> = line.trim().split(',').collect();
    if parts.len() != 4 {
        return None;
    }
    let mut values = [0i32; 4];
    for (slot, part) in values.iter_mut().zip(parts) {
        *slot = part.trim().parse().ok()?;
    }
    let [l, t, r, b] = values;
    if r <= l || b <= t {
        return None;
    }
    Some(RectF::new(
        l as f32,
        t as f32,
        (r - l) as f32,
        (b - t) as f32,
    ))
}

// ---- floating ---------------------------------------------------------------------------

pub mod float {
    /// A few seconds per breath.
    pub const BOB_MS: f64 = 3200.0;
    /// About a minute to cross the window sideways.
    pub const DRIFT_MS: f64 = 24_000.0;
    /// Keep the pet off the window edges.
    pub const MARGIN: f32 = 28.0;

    fn clamp(value: f64, low: f64, high: f64) -> f64 {
        high.min(low.max(value))
    }

    /// A point in the middle band of the window, moving two-dimensionally in slow loops.
    pub fn point(now_ms: f64, seed: f32, w: f32, h: f32) -> (f32, f32) {
        let t = now_ms / 1000.0;
        let seed = seed as f64;
        let tau = std::f64::consts::TAU;
        let sx = (t * (tau * 1000.0 / DRIFT_MS) + seed).sin() * 0.5
            + (t * (tau * 1000.0 / (DRIFT_MS * 0.61)) + seed * 2.3).sin() * 0.5;
        let sy = (t * (tau * 1000.0 / (DRIFT_MS * 0.83)) + seed * 1.7).sin() * 0.5
            + (t * (tau * 1000.0 / (DRIFT_MS * 0.37)) + seed * 3.1).sin() * 0.5;
        let w = w as f64;
        let h = h as f64;
        let margin = MARGIN as f64;
        let band_top = h * 0.22;
        let band_bottom = h - margin;
        let x = clamp(w / 2.0 + sx * (w / 2.0 - margin), margin, w - margin);
        let alt = clamp(
            band_top + ((sy + 1.0) / 2.0) * (band_bottom - band_top).max(0.0),
            0.0,
            band_bottom.max(0.0),
        );
        (x as f32, alt as f32)
    }

    /// A small vertical offset (art px) that makes a still float feel like hovering.
    pub fn bob(now_ms: f64, seed: f32) -> f32 {
        ((now_ms / BOB_MS) * std::f64::consts::TAU + seed as f64).sin() as f32 * 1.6
    }
}

// ---- press classification ---------------------------------------------------------------

/// A press released sooner than this, without a drag, is a tap.
pub const TAP_MS: f64 = 500.0;
/// Travel in either axis beyond this is a drag.
pub const DRAG_PX: f32 = 5.0;

pub fn is_drag(dx: f32, dy: f32) -> bool {
    dx.abs() > DRAG_PX || dy.abs() > DRAG_PX
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PressKind {
    Tap,
    Hold,
    Drag,
}

/// A drag wins over a hold; otherwise the press is a tap while it is short, and a hold from
/// [`TAP_MS`] on.
pub fn classify_press(ms: f64, dx: f32, dy: f32) -> PressKind {
    if is_drag(dx, dy) {
        PressKind::Drag
    } else if ms < TAP_MS {
        PressKind::Tap
    } else {
        PressKind::Hold
    }
}

// ---- loop rate and the bob clock ---------------------------------------------------------

pub const FLOAT_FPS: u32 = 30;
pub const ACTIVE_FPS: u32 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Ground,
    Float,
    Fall,
    Drag,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Ground => "ground",
            Mode::Float => "float",
            Mode::Fall => "fall",
            Mode::Drag => "drag",
        }
    }
}

/// What the loop-rate rule needs to know.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RateState {
    pub mode: Mode,
    pub chasing: bool,
    pub vx: f32,
    pub smooth: bool,
    pub asleep: bool,
    pub hold: bool,
    pub hover: bool,
    pub press: bool,
}

/// A floating pet rests when it is asleep, held or hovered; a press does not rest.
pub fn float_rests(state: &RateState) -> bool {
    (state.asleep || state.hold || state.hover) && !state.press
}

pub fn is_moving(state: &RateState) -> bool {
    if state.mode == Mode::Float {
        return !float_rests(state);
    }
    state.mode != Mode::Ground || state.chasing || state.vx.abs() > 0.5
}

/// Loops a second the pet needs right now, or 0 when it can rest on the slow timer.
pub fn loop_fps(state: &RateState) -> u32 {
    if state.mode != Mode::Ground && state.mode != Mode::Float {
        return ACTIVE_FPS;
    }
    if state.chasing || state.vx.abs() > 0.5 || state.smooth {
        return ACTIVE_FPS;
    }
    if state.mode == Mode::Float && !float_rests(state) {
        FLOAT_FPS
    } else {
        0
    }
}

/// Milliseconds to wait before the next loop, so loops start `1000 / fps` apart.
pub fn frame_delay(fps: u32, since_last: f64) -> f64 {
    (1000.0 / fps as f64 - since_last.max(0.0)).max(0.0)
}

/// The clock the bob reads: it runs with real time while awake and stands still while resting.
#[derive(Clone, Debug, Default)]
pub struct BobClock {
    shift: f64,
    since: Option<f64>,
}

impl BobClock {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn at(&mut self, now: f64, resting: bool) -> f64 {
        if resting {
            if self.since.is_none() {
                self.since = Some(now);
            }
            return self.since.unwrap() - self.shift;
        }
        if let Some(since) = self.since.take() {
            self.shift += now - since;
        }
        now - self.shift
    }
}

// ---- the simulation ---------------------------------------------------------------------

/// The pet's behaviour constants, in CSS px at the 3x design size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PetConfig {
    /// How close the pet gets to the cursor.
    pub stop_dist: f32,
    /// Cursor must be at least this far away before it sets off.
    pub start_dist: f32,
    pub walk_speed: f32,
    pub run_speed: f32,
    /// Distance at which it starts running.
    pub run_above: f32,
    pub gravity: f32,
    /// ms without cursor movement before it sleeps.
    pub sleep_after: f64,
    pub foot_pad: f32,
    /// Landing faster than this hurts.
    pub hurt_floor_speed: f32,
    /// Hitting a screen edge faster than this hurts.
    pub hurt_wall_speed: f32,
    /// ms; 3 clicks inside it make him cry, 5 knock him out.
    pub poke_window: f64,
    /// Inside this the idle pet looks at the cursor.
    pub gaze_radius: f32,
    /// Closer than this to the sprite centre, show the centre gaze frame.
    pub gaze_near: f32,
    /// The pixels one art pixel covers at 100% before the size setting.
    pub base_unit: f32,
}

impl Default for PetConfig {
    fn default() -> Self {
        Self {
            stop_dist: 70.0,
            start_dist: 130.0,
            walk_speed: 150.0,
            run_speed: 540.0,
            run_above: 420.0,
            gravity: 2600.0,
            sleep_after: 30_000.0,
            foot_pad: 2.0,
            hurt_floor_speed: 1250.0,
            hurt_wall_speed: 650.0,
            poke_window: 1200.0,
            gaze_radius: 220.0,
            gaze_near: 24.0,
            base_unit: 3.0,
        }
    }
}

/// Which gaze frames a pet's art has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GazeKind {
    None,
    Grid,
    Ring,
}

/// One frame of a pet's sheet layout, as the simulation needs it.
#[derive(Clone, Debug, PartialEq)]
pub struct SheetMetrics {
    pub frames: Vec<usize>,
    pub fps: Vec<f32>,
    pub bounds: FrameBox,
    pub gaze: GazeKind,
}

impl SheetMetrics {
    pub fn frames(&self, row: usize) -> usize {
        self.frames.get(row).copied().unwrap_or(1).max(1)
    }

    pub fn fps(&self, row: usize) -> f32 {
        self.fps
            .get(row)
            .copied()
            .filter(|fps| fps.is_finite() && *fps > 0.0)
            .unwrap_or(8.0)
    }

    /// Seconds to play every frame of the row once.
    pub fn seconds(&self, row: usize) -> f64 {
        self.frames(row) as f64 / self.fps(row) as f64
    }

    fn usable_row(&self, row: usize) -> usize {
        row.min(self.frames.len().saturating_sub(1))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GazeFrame {
    Grid(usize),
    Ring(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct AnimFrame {
    pub anim: PetAnim,
    pub row: usize,
    pub col: usize,
    pub fps: f32,
    pub resting: bool,
    pub wait_ms: f64,
    pub offset_y: f32,
    pub smooth: bool,
}

impl Default for AnimFrame {
    fn default() -> Self {
        Self {
            anim: PetAnim::Idle,
            row: 0,
            col: 0,
            fps: 8.0,
            resting: false,
            wait_ms: 0.0,
            offset_y: 0.0,
            smooth: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub state: PetState,
    pub title: String,
    pub since: f64,
}

impl Default for Status {
    fn default() -> Self {
        Self {
            state: PetState::Idle,
            title: String::new(),
            since: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cursor {
    pub x: f32,
    pub y: f32,
    pub has: bool,
    pub moved_at: f64,
}

#[derive(Clone, Copy, Debug, Default)]
struct Timers {
    land: f64,
    wake: f64,
    petted: f64,
    hurt: f64,
    ouch: f64,
    drag: f64,
    fall: f64,
}

impl Timers {
    fn new() -> Self {
        Self {
            land: f64::INFINITY,
            wake: f64::INFINITY,
            petted: f64::INFINITY,
            hurt: f64::INFINITY,
            ouch: f64::INFINITY,
            drag: 0.0,
            fall: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct PressState {
    gx: f32,
    gy: f32,
    sx: f32,
    sy: f32,
    at: f64,
    px: f32,
    palt: f32,
    mode: Mode,
}

#[derive(Clone, Copy, Debug)]
struct DragState {
    gx: f32,
    gy: f32,
    vx: f32,
    vy: f32,
    swing: f32,
}

/// The pet's whole behaviour state.
#[derive(Clone, Debug)]
pub struct PetSimulation {
    pub config: PetConfig,
    pub width: f32,
    pub height: f32,
    pub x: f32,
    pub alt: f32,
    pub vx: f32,
    pub vy: f32,
    pub mode: Mode,
    pub gravity: bool,
    pub scale: f32,
    pub cursor: Cursor,
    pub status: Status,
    pub paused: bool,
    pub asleep: bool,
    pub sleep_since: f64,
    pub facing: i32,
    pub chasing: bool,
    pub running: bool,
    pub hover: bool,
    pub hold: bool,
    /// True when the pointer is over the pet, which the host uses to make it clickable.
    pub clickable: bool,
    /// True while the pet is in hand and the window should follow the pointer's display.
    pub held: bool,
    pub frame: AnimFrame,
    /// The gaze frame to draw instead of the row's frame, when the idle pet is looking.
    pub gaze: Option<GazeFrame>,
    /// Art pixels moved up by the current animation (always 0 until animated hops land).
    pub bob: f32,
    seed: f32,
    face_hold: f64,
    phase: f32,
    timers: Timers,
    hurt_side: i8,
    pokes: Vec<f64>,
    drag: Option<DragState>,
    press: Option<PressState>,
    bob_clock: BobClock,
    idle_delay_ms: u32,
    anim_since: f64,
    sheet: Option<SheetMetrics>,
    sized: bool,
    soft_landing: bool,
}

impl Default for PetSimulation {
    fn default() -> Self {
        Self::new()
    }
}

impl PetSimulation {
    pub fn new() -> Self {
        Self {
            config: PetConfig::default(),
            width: 800.0,
            height: 600.0,
            x: 400.0,
            alt: 0.0,
            vx: 0.0,
            vy: 0.0,
            mode: Mode::Float,
            gravity: false,
            scale: 1.0,
            cursor: Cursor::default(),
            status: Status::default(),
            paused: false,
            asleep: false,
            sleep_since: 0.0,
            facing: 0,
            chasing: false,
            running: false,
            hover: false,
            hold: false,
            clickable: false,
            held: false,
            frame: AnimFrame::default(),
            gaze: None,
            bob: 0.0,
            seed: 1.7,
            face_hold: 0.0,
            phase: 0.0,
            timers: Timers::new(),
            hurt_side: 0,
            pokes: Vec::new(),
            drag: None,
            press: None,
            bob_clock: BobClock::new(),
            idle_delay_ms: crate::settings::IDLE_DELAY_DEFAULT,
            anim_since: 0.0,
            sheet: None,
            sized: false,
            soft_landing: false,
        }
    }

    /// With a chosen seed, so a test's float path is repeatable.
    pub fn with_seed(seed: f32) -> Self {
        Self {
            seed,
            ..Self::new()
        }
    }

    pub fn sheet(&self) -> Option<&SheetMetrics> {
        self.sheet.as_ref()
    }

    pub fn set_sheet(&mut self, sheet: Option<SheetMetrics>) {
        self.sheet = sheet;
        self.fit();
    }

    pub fn set_scale(&mut self, scale: f32) {
        let scale = crate::settings::PetScale::new(scale).value();
        if scale == self.scale {
            return;
        }
        self.scale = scale;
        self.fit();
    }

    pub fn set_gaze_radius(&mut self, radius: f32) {
        if radius.is_finite() {
            self.config.gaze_radius = radius.clamp(80.0, 400.0);
        }
    }

    pub fn set_idle_delay(&mut self, ms: u32) {
        self.idle_delay_ms = ms.min(10_000) / 500 * 500;
    }

    /// The unit one art pixel covers, after the size setting.
    pub fn unit(&self) -> f32 {
        self.config.base_unit * self.scale
    }

    fn k(&self) -> f32 {
        self.unit() / 3.0
    }

    pub fn ground_y(&self) -> f32 {
        self.height - self.config.foot_pad
    }

    pub fn set_bounds(&mut self, width: f32, height: f32, reason: ChangeReason, now_ms: f64) {
        let first = !self.sized;
        self.width = width;
        self.height = height;
        self.sized = true;
        if reason == ChangeReason::Carry
            && self.mode == Mode::Drag
            && let Some(drag) = self.drag
        {
            self.x = (self.cursor.x - drag.gx).clamp(10.0, width - 10.0);
            self.alt = (self.ground_y() - (self.cursor.y - drag.gy)).max(0.0);
            return;
        }
        if first || reason == ChangeReason::Switch {
            let target = if self.cursor.has {
                self.cursor.x - self.config.stop_dist * self.k()
            } else {
                width * 0.72
            };
            self.x = target.clamp(40.0, width - 40.0);
            self.alt = (height * 0.55).min(420.0);
            self.vx = 0.0;
            self.vy = 0.0;
            self.mode = if self.gravity {
                Mode::Fall
            } else {
                Mode::Float
            };
            self.timers.fall = 0.0;
            self.soft_landing = true;
            self.wake_up(false, now_ms);
        } else {
            self.x = self.x.clamp(30.0, width - 30.0);
        }
    }

    pub fn place_cursor(&mut self, x: f32, y: f32) {
        self.cursor.x = x;
        self.cursor.y = y;
        self.cursor.has = true;
    }

    pub fn set_gravity(&mut self, on: bool, now_ms: f64) {
        if on == self.gravity {
            return;
        }
        self.gravity = on;
        if !on {
            if matches!(self.mode, Mode::Fall | Mode::Ground) {
                self.mode = Mode::Float;
                self.vy = 0.0;
            }
            self.chasing = false;
            self.running = false;
            if self.asleep {
                self.wake_up(false, now_ms);
            }
        } else if self.mode == Mode::Float {
            self.mode = Mode::Fall;
            self.vy = 0.0;
            self.vx = 0.0;
            self.soft_landing = true;
        }
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    pub fn set_hold(&mut self, hold: bool) {
        self.hold = hold;
        if hold {
            self.chasing = false;
        }
    }

    pub fn set_status(&mut self, state: PetState, title: &str, now_ms: f64) {
        if state != self.status.state || title != self.status.title {
            self.status = Status {
                state,
                title: title.to_owned(),
                since: now_ms / 1000.0,
            };
            if state != PetState::Idle && self.asleep {
                self.wake_up(true, now_ms);
            }
        }
    }

    /// Re-draw the current sheet's animation without advancing physics.
    pub fn render_only(&mut self, now_ms: f64) {
        self.render(now_ms / 1000.0);
    }

    /// Whether the pet is in a stationary loop's pause, so the host can stop drawing altogether.
    pub fn is_resting(&self) -> bool {
        self.frame.resting
    }

    /// How long the host may sleep before the next frame is due, in ms.
    pub fn next_wake_ms(&self) -> f64 {
        if self.frame.resting {
            self.frame.wait_ms.max(1.0)
        } else {
            (1000.0 / self.frame.fps.max(1.0) as f64).max(1.0)
        }
    }

    pub fn pointer_move(&mut self, x: f32, y: f32, now_ms: f64) {
        let now = now_ms / 1000.0;
        if !self.cursor.has || (x - self.cursor.x).abs() + (y - self.cursor.y).abs() > 2.0 {
            self.cursor.moved_at = now;
            if self.asleep {
                self.wake_up(true, now_ms);
            }
        }
        self.cursor.x = x;
        self.cursor.y = y;
        self.cursor.has = true;
        self.update_hover();
    }

    pub fn pointer_down(&mut self, now_ms: f64) -> bool {
        if !self.hover || self.mode == Mode::Drag || self.press.is_some() {
            return false;
        }
        let now = now_ms / 1000.0;
        let feet = self.ground_y() - self.alt;
        self.press = Some(PressState {
            gx: self.cursor.x - self.x,
            gy: self.cursor.y - feet,
            sx: self.cursor.x,
            sy: self.cursor.y,
            at: now,
            px: self.x,
            palt: self.alt,
            mode: self.mode,
        });
        if self.asleep {
            self.wake_up(false, now_ms);
        }
        self.clickable = true;
        true
    }

    pub fn pointer_up(&mut self, now_ms: f64) {
        if let Some(press) = self.press {
            let kind = classify_press(
                (now_ms / 1000.0 - press.at) * 1000.0,
                self.cursor.x - press.sx,
                self.cursor.y - press.sy,
            );
            self.press = None;
            if kind != PressKind::Hold {
                self.mode = press.mode;
                self.x = press.px;
                self.alt = press.palt;
                self.vx = 0.0;
                self.vy = 0.0;
                self.timers.fall = 0.0;
                self.poke(now_ms);
                self.update_hover();
                return;
            }
            self.press = Some(press);
            self.lift(now_ms);
        }
        self.release(true, now_ms);
    }

    pub fn pointer_cancel(&mut self, now_ms: f64) {
        if self.drag.is_some() {
            self.release(false, now_ms);
        } else if self.press.is_some() {
            self.cancel_press(now_ms);
        }
    }

    fn cancel_press(&mut self, now_ms: f64) {
        if self.drag.is_some() {
            self.release(false, now_ms);
            return;
        }
        if let Some(press) = self.press.take() {
            self.mode = press.mode;
            self.x = press.px;
            self.alt = press.palt;
            self.vx = 0.0;
            self.vy = 0.0;
            self.timers.fall = 0.0;
        }
        self.update_hover();
    }

    fn lift(&mut self, _now_ms: f64) {
        let Some(press) = self.press.take() else {
            return;
        };
        self.drag = Some(DragState {
            gx: press.gx,
            gy: press.gy,
            vx: 0.0,
            vy: 0.0,
            swing: 0.0,
        });
        self.mode = Mode::Drag;
        self.timers.drag = 0.0;
        self.soft_landing = false;
        self.held = true;
    }

    /// The pet leaves the hand. Returns true when it ended a drag.
    pub fn release(&mut self, thrown: bool, _now_ms: f64) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        self.held = false;
        self.soft_landing = false;
        if !self.gravity {
            self.mode = Mode::Float;
            self.vy = 0.0;
            self.vx = 0.0;
        } else {
            self.mode = Mode::Fall;
            self.timers.fall = 0.0;
            let k = if thrown { 1.0 } else { 0.0 };
            self.vx = (drag.vx * 0.6 * k).clamp(-1400.0, 1400.0);
            self.vy = (-drag.vy * 0.5 * k).clamp(-600.0, 900.0);
        }
        self.update_hover();
        true
    }

    pub fn pet_it(&mut self, now_ms: f64) {
        self.timers.petted = 0.0;
        if self.asleep {
            self.wake_up(false, now_ms);
        }
    }

    fn poke(&mut self, now_ms: f64) {
        let now = now_ms / 1000.0;
        self.pokes
            .retain(|at| now - at < self.config.poke_window / 1000.0);
        self.pokes.push(now);
        if self.pokes.len() >= 5 {
            self.pokes.clear();
            self.bonk(0, now_ms);
        } else if self.pokes.len() >= 3 {
            self.timers.ouch = 0.0;
            self.timers.petted = f64::INFINITY;
            self.wake_up(false, now_ms);
        } else {
            self.pet_it(now_ms);
        }
    }

    fn bonk(&mut self, side: i8, now_ms: f64) {
        self.timers.hurt = 0.0;
        self.timers.ouch = f64::INFINITY;
        self.timers.petted = f64::INFINITY;
        self.timers.land = f64::INFINITY;
        self.hurt_side = side;
        if self.asleep {
            self.wake_up(false, now_ms);
        }
    }

    pub fn go_to_sleep(&mut self, now_ms: f64) {
        if !matches!(self.mode, Mode::Ground | Mode::Float) {
            return;
        }
        self.asleep = true;
        self.sleep_since = now_ms / 1000.0;
        self.chasing = false;
        self.vx = 0.0;
    }

    fn wake_up(&mut self, startle: bool, now_ms: f64) {
        let was = self.asleep;
        self.asleep = false;
        self.cursor.moved_at = now_ms / 1000.0;
        if was && startle {
            self.timers.wake = 0.0;
        }
    }

    /// The screen side the last hurt came from: -1 or 1 for an edge, 0 for the floor.
    pub fn hurt_side(&self) -> i8 {
        self.hurt_side
    }

    pub fn update_hover(&mut self) {
        if !self.cursor.has {
            return;
        }
        let b = self.pet_box(false);
        let c = self.cursor;
        self.hover = self.mode == Mode::Drag
            || self.press.is_some()
            || (c.x >= b.l && c.x <= b.r && c.y >= b.t && c.y <= b.b);
        self.clickable = self.hover;
    }

    /// The pointer has not moved, but the host needs the hover answer again.
    pub fn resend_hover(&mut self) -> bool {
        if !self.cursor.has {
            return self.hover;
        }
        let b = self.pet_box(false);
        let c = self.cursor;
        self.hover = self.mode == Mode::Drag
            || self.press.is_some()
            || (c.x >= b.l && c.x <= b.r && c.y >= b.t && c.y <= b.b);
        self.hover
    }

    /// The box around what the pet has drawn: the sprite frame, in work-area coordinates.
    pub fn pet_box(&self, steady: bool) -> PetBox {
        let u = self.unit();
        let feet = self.ground_y() - self.alt - if steady { 0.0 } else { self.frame.offset_y * u };
        let Some(sheet) = &self.sheet else {
            return PetBox {
                l: self.x,
                r: self.x,
                t: feet,
                b: feet,
            };
        };
        let s = u / 3.0;
        let b = sheet.bounds;
        PetBox {
            l: self.x + (b.left as f32 - 192.0 / 2.0) * s,
            r: self.x + (b.right as f32 + 1.0 - 192.0 / 2.0) * s,
            t: feet - (b.bottom - b.top + 1) as f32 * s,
            b: feet + u,
        }
    }

    /// The highest the feet can be with the head still inside the window.
    pub fn max_alt(&self) -> f32 {
        if self.sheet.is_none() {
            return f32::INFINITY;
        }
        let b = self.pet_box(true);
        (self.ground_y() - (b.b - b.t) - 4.0).max(0.0)
    }

    pub fn fit(&mut self) {
        if !self.sized {
            return;
        }
        let b = self.pet_box(true);
        let half = (b.r - b.l) / 2.0;
        if half * 2.0 < self.width {
            self.x = self.x.clamp(half, self.width - half);
        }
        self.alt = self.alt.clamp(0.0, self.max_alt());
    }

    fn dur(&self, anim: PetAnim) -> f64 {
        let Some(sheet) = &self.sheet else {
            return 0.0;
        };
        if anim == PetAnim::Dizzy {
            return 0.0;
        }
        sheet.seconds(sheet.usable_row(anim.row_for(Some(self.facing))))
    }

    fn busy_anim(&self, now: f64) -> bool {
        let t = &self.timers;
        if t.land < self.dur(PetAnim::Land)
            || t.wake < self.dur(PetAnim::Wake)
            || t.petted < self.dur(PetAnim::Petted)
        {
            return true;
        }
        if t.hurt < self.dur(PetAnim::Hurt) + self.dur(PetAnim::Dizzy)
            || t.ouch < self.dur(PetAnim::Ouch)
        {
            return true;
        }
        self.status.state == PetState::Done && now - self.status.since < self.dur(PetAnim::Done)
    }

    fn rate(&self) -> RateState {
        RateState {
            mode: self.mode,
            chasing: self.chasing,
            vx: self.vx,
            smooth: self.frame.smooth,
            asleep: self.asleep,
            hold: self.hold,
            hover: self.hover,
            press: self.press.is_some(),
        }
    }

    pub fn moving(&self) -> bool {
        is_moving(&self.rate())
    }

    pub fn loop_fps(&self) -> u32 {
        loop_fps(&self.rate())
    }

    /// Advance the pet by `dt_ms`, then pick the animation frame to draw.
    pub fn step(&mut self, dt_ms: f64, now_ms: f64) {
        let dt = (dt_ms / 1000.0).clamp(0.0, 0.05);
        let now = now_ms / 1000.0;
        self.timers.land += dt;
        self.timers.wake += dt;
        self.timers.petted += dt;
        self.timers.hurt += dt;
        self.timers.ouch += dt;
        self.timers.drag += dt;
        self.timers.fall += dt;

        if let Some(press) = self.press
            && classify_press(
                (now - press.at) * 1000.0,
                self.cursor.x - press.sx,
                self.cursor.y - press.sy,
            ) != PressKind::Tap
        {
            self.lift(now_ms);
        }

        match self.mode {
            Mode::Drag => self.step_drag(dt),
            Mode::Fall => self.step_fall(dt, now_ms),
            Mode::Float => self.step_float(dt, now),
            Mode::Ground => self.step_ground(dt, now),
        }
        self.render(now);
    }

    fn step_drag(&mut self, dt: f64) {
        let Some(mut drag) = self.drag else {
            return;
        };
        let nx = self.cursor.x - drag.gx;
        let nalt = (self.ground_y() - (self.cursor.y - drag.gy)).max(0.0);
        let step = dt.max(1.0 / 240.0) as f32;
        let ivx = (nx - self.x) / step;
        let ivy = (nalt - self.alt) / step;
        let a = 1.0 - (-dt * 14.0).exp() as f32;
        drag.vx += (ivx - drag.vx) * a;
        drag.vy += (-ivy - drag.vy) * a;
        let swinging = 1.0 - (-dt * 8.0).exp() as f32;
        drag.swing += ((drag.vx / 700.0).clamp(-1.0, 1.0) - drag.swing) * swinging;
        self.x = nx.clamp(10.0, self.width - 10.0);
        self.alt = nalt;
        self.vx = 0.0;
        self.drag = Some(drag);
    }

    fn step_fall(&mut self, dt: f64, now_ms: f64) {
        self.vy -= self.config.gravity * dt as f32;
        self.alt += self.vy * dt as f32;
        self.x += self.vx * dt as f32;
        self.vx *= (-dt * 0.8).exp() as f32;
        let k = self.k();
        let hurt_k = self.config.base_unit / 3.0;
        for side in [-1.0f32, 1.0] {
            let edge = if side < 0.0 {
                20.0 * k
            } else {
                self.width - 20.0 * k
            };
            if side * (self.x - edge) <= 0.0 {
                continue;
            }
            if self.vx.abs() > self.config.hurt_wall_speed * hurt_k && self.timers.hurt > 0.5 {
                self.bonk(if side < 0.0 { -1 } else { 1 }, now_ms);
            }
            self.x = edge;
            self.vx = -side * self.vx.abs() * 0.5;
        }
        if self.alt <= 0.0 {
            let impact = -self.vy;
            self.alt = 0.0;
            self.vy = 0.0;
            self.vx *= 0.25;
            self.mode = Mode::Ground;
            if impact > self.config.hurt_floor_speed * hurt_k
                && self.timers.hurt > 0.5
                && !self.soft_landing
            {
                self.bonk(0, now_ms);
            } else if self.timers.hurt > self.dur(PetAnim::Hurt) {
                self.timers.land = 0.0;
            }
            self.soft_landing = false;
        }
    }

    fn step_float(&mut self, dt: f64, now: f64) {
        if !self.asleep
            && self.status.state == PetState::Idle
            && now - self.cursor.moved_at > self.config.sleep_after / 1000.0
            && !self.busy_anim(now)
            && !self.paused
        {
            self.asleep = true;
            self.sleep_since = now;
        }
        let (point_x, point_alt) = float::point(now * 1000.0, self.seed, self.width, self.height);
        let still = self.paused || self.asleep || self.hold || self.hover;
        let b = self.pet_box(true);
        let half = (b.r - b.l) / 2.0;
        let goal_x = if still {
            self.x
        } else {
            point_x.clamp(
                half.min(self.width / 2.0),
                (self.width - half).max(self.width / 2.0),
            )
        };
        let goal_alt = if still {
            self.alt
        } else {
            point_alt.max(0.0).clamp(0.0, self.max_alt())
        };
        let e = 1.0 - (-dt * 2.5).exp() as f32;
        self.x += (goal_x - self.x) * e;
        self.alt += (goal_alt - self.alt) * e;
        self.vx = 0.0;
        self.vy = 0.0;
        self.chasing = false;
        self.running = false;
        self.phase = 0.0;
    }

    fn step_ground(&mut self, dt: f64, now: f64) {
        let idle_for = now - self.cursor.moved_at;
        if !self.asleep
            && self.status.state == PetState::Idle
            && !self.chasing
            && self.vx.abs() < 1.0
            && idle_for > self.config.sleep_after / 1000.0
            && !self.busy_anim(now)
        {
            self.asleep = true;
            self.sleep_since = now;
        }

        let k = self.k();
        let mut desired = 0.0;
        let can_move = !self.paused
            && !self.asleep
            && self.cursor.has
            && !self.busy_anim(now)
            && !self.hover
            && !self.hold;
        if can_move {
            let dx = self.cursor.x - self.x;
            let side = if dx > 0.0 { -1.0 } else { 1.0 };
            let goal = (self.cursor.x + side * self.config.stop_dist * k)
                .clamp(24.0 * k, self.width - 24.0 * k);
            let err = goal - self.x;
            if !self.chasing && dx.abs() > self.config.start_dist * k && err.abs() > 6.0 {
                self.chasing = true;
            }
            if self.chasing {
                let threshold = if self.running {
                    160.0
                } else {
                    self.config.run_above
                };
                self.running = err.abs() > threshold * k;
                let vmax = if self.running {
                    self.config.run_speed
                } else {
                    self.config.walk_speed
                } * k;
                desired = (err * 3.2).clamp(-vmax, vmax);
                if err.abs() < 2.0 && self.vx.abs() < 20.0 * k {
                    self.chasing = false;
                    desired = 0.0;
                }
            }
        } else {
            self.chasing = false;
        }
        if !self.chasing {
            self.running = false;
        }
        self.vx += (desired - self.vx) * (1.0 - (-dt * 7.0).exp() as f32);
        if !self.chasing && self.vx.abs() < 2.0 {
            self.vx = 0.0;
        }
        self.x = (self.x + self.vx * dt as f32).clamp(16.0 * k, self.width - 16.0 * k);
        let stride = if self.running { 20.0 } else { 14.0 } * self.unit();
        self.phase = (self.phase + (self.vx.abs() * dt as f32) / stride) % 1.0;
        if self.vx.abs() > 25.0 * k {
            self.facing = if self.vx < 0.0 { -1 } else { 1 };
            self.face_hold = 0.25;
        } else {
            self.face_hold -= dt;
            if self.face_hold <= 0.0 {
                self.facing = 0;
            }
        }
    }

    /// The animation to play now, and how long it has been playing.
    pub fn pick_anim(&self, now_ms: f64) -> (PetAnim, f64) {
        let now = now_ms / 1000.0;
        let t = &self.timers;
        if self.mode == Mode::Drag {
            return (PetAnim::Picked, t.drag);
        }
        let hurt_for = self.dur(PetAnim::Hurt);
        if t.hurt < hurt_for {
            return (PetAnim::Hurt, t.hurt);
        }
        if self.mode == Mode::Fall {
            return (PetAnim::Fall, t.fall);
        }
        if t.hurt < hurt_for + self.dur(PetAnim::Dizzy) {
            return (PetAnim::Dizzy, t.hurt - hurt_for);
        }
        if t.ouch < self.dur(PetAnim::Ouch) {
            return (PetAnim::Ouch, t.ouch);
        }
        if t.land < self.dur(PetAnim::Land) {
            return (PetAnim::Land, t.land);
        }
        if t.wake < self.dur(PetAnim::Wake) {
            return (PetAnim::Wake, t.wake);
        }
        if t.petted < self.dur(PetAnim::Petted) {
            return (PetAnim::Petted, t.petted);
        }
        if self.asleep {
            return (PetAnim::Sleep, now - self.sleep_since);
        }
        if self.vx.abs() > 12.0 && self.facing != 0 {
            return (
                if self.running {
                    PetAnim::Run
                } else {
                    PetAnim::Walk
                },
                now,
            );
        }
        let since = now - self.status.since;
        if matches!(
            self.status.state,
            PetState::Working | PetState::Waiting | PetState::Done | PetState::Error
        ) {
            return (status_anim(self.status.state), since);
        }
        (PetAnim::Idle, now)
    }

    fn render(&mut self, now: f64) {
        let (anim, t) = self.pick_anim(now * 1000.0);
        if anim != self.frame.anim {
            self.anim_since = now;
        }
        let mut frame = AnimFrame {
            anim,
            ..AnimFrame::default()
        };
        if let Some(sheet) = &self.sheet {
            let row = sheet.usable_row(anim.row_for(Some(self.facing)));
            frame.row = row;
            if anim.is_idle_anim() {
                let cycle = idle_cycle(
                    now - self.anim_since,
                    sheet.frames(row),
                    sheet.fps(row),
                    self.idle_delay_ms as f64,
                );
                frame.col = cycle.col;
                frame.fps = sheet.fps(row);
                if cycle.resting {
                    frame.resting = true;
                    frame.wait_ms = cycle.wait_ms;
                    frame.fps = 1.0;
                }
            } else {
                frame.col = ((t * sheet.fps(row) as f64).floor() as usize) % sheet.frames(row);
                frame.fps = sheet.fps(row);
            }
        }
        let bob_time = if self.mode == Mode::Float {
            self.bob_clock.at(now * 1000.0, float_rests(&self.rate()))
        } else {
            now * 1000.0
        };
        self.bob = if self.mode == Mode::Float {
            float::bob(bob_time, self.seed)
        } else {
            0.0
        };
        self.gaze = self.gaze_frame(anim, now);
        self.frame = frame;
    }

    /// Which gaze frame to show, or `None` to draw the normal frame.
    fn gaze_frame(&self, anim: PetAnim, now: f64) -> Option<GazeFrame> {
        let sheet = self.sheet.as_ref()?;
        if anim != PetAnim::Idle || sheet.gaze == GazeKind::None {
            return None;
        }
        let in_air = matches!(self.mode, Mode::Fall | Mode::Drag);
        let cursor = self.cursor;
        if !cursor.has || self.asleep || in_air {
            return None;
        }
        if self.mode != Mode::Float && (self.moving() || self.busy_anim(now)) {
            return None;
        }
        let k = self.unit() / 3.0;
        let b = self.pet_box(true);
        let sx = (b.l + b.r) / 2.0;
        let sy = (b.t + b.b) / 2.0;
        let radius = self.config.gaze_radius * k;
        let dx = cursor.x - sx;
        let dy = cursor.y - sy;
        if dx * dx + dy * dy > radius * radius {
            return None;
        }
        let near = (self.config.gaze_near * k) as f64;
        Some(match sheet.gaze {
            GazeKind::Grid => GazeFrame::Grid(crate::pet_model::frame_for_cursor(
                sx as f64,
                sy as f64,
                cursor.x as f64,
                cursor.y as f64,
                near,
            )),
            GazeKind::Ring => GazeFrame::Ring(crate::pet_model::ring_frame_for_cursor(
                sx as f64,
                sy as f64,
                cursor.x as f64,
                cursor.y as f64,
                near,
            )),
            GazeKind::None => return None,
        })
    }

    /// The reason the overlay's bounds changed on a drag across displays.
    pub fn carry_to(&mut self, display: &DisplayRect, now_ms: f64) {
        let work_area = display.bounds();
        let cursor = rebase(Point::new(self.cursor.x, self.cursor.y), work_area);
        self.place_cursor(cursor.x, cursor.y);
        let reason = carry_reason(self.held, true, ChangeReason::Resize);
        self.set_bounds(work_area.width, work_area.height, reason, now_ms);
    }
}

fn status_anim(state: PetState) -> PetAnim {
    match state {
        PetState::Working | PetState::Live => PetAnim::Working,
        PetState::Waiting => PetAnim::Waiting,
        PetState::Done => PetAnim::Done,
        PetState::Error => PetAnim::Error,
        PetState::Idle => PetAnim::Idle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    const W: f32 = 1200.0;
    const H: f32 = 800.0;

    #[test]
    fn float_points_stay_inside_and_move_in_two_dimensions() {
        for now in (0..120_000).step_by(137) {
            let (x, alt) = float::point(now as f64, 1.7, W, H);
            assert!(
                (float::MARGIN..=W - float::MARGIN).contains(&x),
                "x {x} at {now}"
            );
            assert!(
                (0.0..=H - float::MARGIN).contains(&alt),
                "alt {alt} at {now}"
            );
        }
        for now in (0..120_000).step_by(61) {
            let (_, alt) = float::point(now as f64, 3.1, W, H);
            assert!(alt > 0.0, "alt touched 0 at {now}");
        }
        let (ax, aa) = float::point(0.0, 0.5, W, H);
        let (bx, ba) = float::point(9000.0, 0.5, W, H);
        assert!((ax - bx).abs() > 1.0);
        assert!((aa - ba).abs() > 1.0);
        let (cx, ca) = float::point(4321.0, 0.2, W, H);
        let (dx, da) = float::point(4321.0, 2.9, W, H);
        assert!((cx - dx).abs() > 1.0 || (ca - da).abs() > 1.0);
    }

    #[test]
    fn the_bob_is_small_and_oscillates() {
        let values: Vec<f32> = (0..16)
            .map(|k| float::bob(k as f64 * float::BOB_MS / 8.0, 0.4))
            .collect();
        let max = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let min = values.iter().copied().fold(f32::INFINITY, f32::min);
        assert!(max <= 2.0 && min >= -2.0);
        assert!(max - min > 1.0);
    }

    #[test]
    fn press_reads_tap_hold_and_drag() {
        assert_eq!(classify_press(0.0, 0.0, 0.0), PressKind::Tap);
        assert_eq!(classify_press(120.0, 1.0, -1.0), PressKind::Tap);
        assert_eq!(classify_press(TAP_MS - 1.0, 0.0, 0.0), PressKind::Tap);
        assert_eq!(classify_press(50.0, DRAG_PX, -DRAG_PX), PressKind::Tap);
        assert_eq!(classify_press(TAP_MS, 0.0, 0.0), PressKind::Hold);
        assert_eq!(classify_press(900.0, DRAG_PX, 0.0), PressKind::Hold);
        assert_eq!(classify_press(10.0, DRAG_PX + 1.0, 0.0), PressKind::Drag);
        assert_eq!(classify_press(10.0, 0.0, -(DRAG_PX + 1.0)), PressKind::Drag);
        assert_eq!(classify_press(2000.0, 40.0, 0.0), PressKind::Drag);
        assert!(!is_drag(DRAG_PX, DRAG_PX));
        assert!(is_drag(0.0, DRAG_PX + 0.5));
    }

    fn awake_float() -> RateState {
        RateState {
            mode: Mode::Float,
            chasing: false,
            vx: 0.0,
            smooth: false,
            asleep: false,
            hold: false,
            hover: false,
            press: false,
        }
    }

    #[test]
    fn loop_rate_follows_what_the_pet_is_doing() {
        assert_eq!(loop_fps(&awake_float()), 30);
        for mode in [Mode::Drag, Mode::Fall] {
            let state = RateState {
                mode,
                ..awake_float()
            };
            assert_eq!(loop_fps(&state), 60);
            assert!(is_moving(&state));
        }
        let ground = RateState {
            mode: Mode::Ground,
            ..awake_float()
        };
        assert_eq!(loop_fps(&ground), 0);
        assert_eq!(
            loop_fps(&RateState {
                chasing: true,
                ..ground
            }),
            60
        );
        assert_eq!(loop_fps(&RateState { vx: 80.0, ..ground }), 60);
        assert_eq!(
            loop_fps(&RateState {
                smooth: true,
                ..ground
            }),
            60
        );
        for key in ["asleep", "hold", "hover"] {
            let mut state = awake_float();
            match key {
                "asleep" => state.asleep = true,
                "hold" => state.hold = true,
                _ => state.hover = true,
            }
            assert!(float_rests(&state));
            assert_eq!(loop_fps(&state), 0);
            assert!(!is_moving(&state));
            let pressed = RateState {
                press: true,
                ..state
            };
            assert!(!float_rests(&pressed));
            assert_eq!(loop_fps(&pressed), 30);
        }
        assert_eq!(
            loop_fps(&RateState {
                asleep: true,
                smooth: true,
                ..awake_float()
            }),
            60
        );
        assert!(!is_moving(&RateState {
            mode: Mode::Ground,
            hover: true,
            ..awake_float()
        }));
        assert!(is_moving(&RateState {
            mode: Mode::Ground,
            asleep: true,
            chasing: true,
            ..awake_float()
        }));
    }

    #[test]
    fn frame_delay_spaces_loops() {
        assert!((frame_delay(30, 0.0) - 33.333).abs() < 0.01);
        assert!((frame_delay(60, 0.0) - 16.667).abs() < 0.01);
        assert!((frame_delay(60, 5.0) - 11.667).abs() < 0.01);
        assert_eq!(frame_delay(60, 40.0), 0.0);
        assert!((frame_delay(30, -5.0) - 33.333).abs() < 0.01);
    }

    #[test]
    fn the_bob_clock_freezes_while_resting_and_carries_on_after() {
        let mut clock = BobClock::new();
        for now in [0.0, 1000.0, 53_000.0, 900_000.0] {
            assert_eq!(clock.at(now, false), now);
        }
        let mut clock = BobClock::new();
        clock.at(10_000.0, false);
        let frozen = clock.at(10_500.0, true);
        assert_eq!(frozen, 10_500.0);
        for now in [11_000.0, 20_000.0, 3_600_000.0] {
            assert_eq!(clock.at(now, true), frozen);
        }
        let wake_at = 10_500.0 + 47_000.0;
        assert_eq!(
            float::bob(clock.at(wake_at, false), 0.7),
            float::bob(10_500.0, 0.7)
        );
        assert_eq!(clock.at(wake_at + 400.0, false), 10_500.0 + 400.0);
    }

    const DISPLAYS: [DisplayRect; 2] = [
        DisplayRect {
            id: 1,
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
        },
        DisplayRect {
            id: 2,
            x: 1920.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
        },
    ];

    #[test]
    fn a_point_picks_its_display_and_a_seam_belongs_to_the_first() {
        assert_eq!(
            display_for_point(&DISPLAYS, Point::new(100.0, 100.0))
                .unwrap()
                .id,
            1
        );
        assert_eq!(
            display_for_point(&DISPLAYS, Point::new(2000.0, 500.0))
                .unwrap()
                .id,
            2
        );
        assert_eq!(
            display_for_point(&DISPLAYS, Point::new(1919.0, 100.0))
                .unwrap()
                .id,
            1
        );
        assert_eq!(
            display_for_point(&DISPLAYS, Point::new(1920.0, 100.0))
                .unwrap()
                .id,
            2
        );
        assert_eq!(
            display_for_point(&DISPLAYS, Point::new(5000.0, 100.0))
                .unwrap()
                .id,
            2
        );
        assert_eq!(
            display_for_point(&DISPLAYS, Point::new(960.0, 3000.0))
                .unwrap()
                .id,
            1
        );
        assert!(display_for_point(&[], Point::new(0.0, 0.0)).is_none());
    }

    #[test]
    fn a_window_picks_the_display_it_covers_most_of() {
        let mostly_left = RectF::new(1700.0, 100.0, 500.0, 600.0);
        assert_eq!(pick_display(&DISPLAYS, mostly_left).unwrap().id, 2);
        let left = RectF::new(1500.0, 100.0, 500.0, 600.0);
        assert_eq!(pick_display(&DISPLAYS, left).unwrap().id, 1);
        assert_eq!(
            pick_display(&DISPLAYS, RectF::new(100.0, 100.0, 0.0, 0.0))
                .unwrap()
                .id,
            1
        );
        assert_eq!(
            pick_display(&DISPLAYS, RectF::new(2000.0, 100.0, 0.0, 0.0))
                .unwrap()
                .id,
            2
        );
        assert_eq!(
            pick_display(&DISPLAYS, RectF::new(-5000.0, -5000.0, 100.0, 100.0))
                .unwrap()
                .id,
            1
        );
        assert!(pick_display(&[], RectF::new(0.0, 0.0, 1.0, 1.0)).is_none());
        assert_eq!(
            overlap(
                RectF::new(0.0, 0.0, 100.0, 100.0),
                RectF::new(50.0, 50.0, 100.0, 100.0)
            ),
            2500.0
        );
        assert_eq!(
            overlap(
                RectF::new(0.0, 0.0, 100.0, 100.0),
                RectF::new(200.0, 0.0, 10.0, 10.0)
            ),
            0.0
        );
    }

    #[test]
    fn carry_reasons_and_rebasing() {
        assert_eq!(
            carry_reason(true, true, ChangeReason::Switch),
            ChangeReason::Carry
        );
        assert_eq!(
            carry_reason(false, true, ChangeReason::Resize),
            ChangeReason::Switch
        );
        assert_eq!(
            carry_reason(false, false, ChangeReason::Window),
            ChangeReason::Window
        );
        assert_eq!(
            carry_reason(false, false, ChangeReason::Resize),
            ChangeReason::Resize
        );
        let moved = rebase(
            Point::new(900.0, -5.0),
            RectF::new(-120.0, -1440.0, 2160.0, 1400.0),
        );
        assert_eq!((moved.x, moved.y), (1020.0, 1435.0));
    }

    #[test]
    fn helper_lines_parse_to_rects_or_nothing() {
        assert_eq!(
            parse_rect("100,200,700,900"),
            Some(RectF::new(100.0, 200.0, 600.0, 700.0))
        );
        assert_eq!(
            parse_rect("-50,-20,150,80"),
            Some(RectF::new(-50.0, -20.0, 200.0, 100.0))
        );
        assert_eq!(parse_rect("none"), None);
        assert_eq!(parse_rect(""), None);
        assert_eq!(parse_rect("10,10,10,50"), None);
        assert_eq!(parse_rect("50,50,10,10"), None);
    }

    const TOP: RectF = RectF {
        x: 0.0,
        y: 0.0,
        width: 2048.0,
        height: 1152.0,
    };
    const PET: RectF = RectF {
        x: 1000.0,
        y: 900.0,
        width: 120.0,
        height: 200.0,
    };

    #[test]
    fn the_viewport_union_pads_clamps_and_rounds() {
        assert_eq!(PAD, 8.0);
        assert_eq!(union(&[PET]), Some(PET));
        let pill = RectF::new(960.0, 870.0, 90.0, 30.0);
        assert_eq!(
            union(&[PET, pill]),
            Some(RectF::new(960.0, 870.0, 160.0, 230.0))
        );
        let nothing = RectF::new(5.0, 5.0, 0.0, 0.0);
        assert_eq!(union(&[nothing, PET]), Some(PET));
        assert_eq!(union(&[]), None);
        assert_eq!(union(&[RectF::new(f32::NAN, 0.0, 1.0, 1.0)]), None);
        assert_eq!(
            pad_rect(RectF::new(10.0, 20.0, 100.0, 50.0), 8.0),
            RectF::new(2.0, 12.0, 116.0, 66.0)
        );
        assert_eq!(
            clamp_rect(RectF::new(100.0, 100.0, 50.0, 50.0), TOP),
            RectF::new(100.0, 100.0, 50.0, 50.0)
        );
        assert_eq!(
            clamp_rect(RectF::new(-20.0, 10.0, 40.0, 40.0), TOP),
            RectF::new(0.0, 10.0, 20.0, 40.0)
        );
        assert_eq!(
            clamp_rect(RectF::new(2040.0, 1140.0, 40.0, 40.0), TOP),
            RectF::new(2040.0, 1140.0, 8.0, 12.0)
        );
        let past = clamp_rect(RectF::new(5000.0, 5000.0, 10.0, 10.0), TOP);
        assert!(past.width >= 1.0 && past.height >= 1.0);
        assert!(past.right() <= TOP.width && past.bottom() <= TOP.height);
        assert_eq!(
            clamp_rect(RectF::new(-50.0, -50.0, 4000.0, 4000.0), TOP),
            TOP
        );
        assert_eq!(
            round_rect(RectF::new(10.4, 20.6, 100.2, 50.2)),
            RectF::new(10.0, 20.0, 102.0, 52.0)
        );
    }

    #[test]
    fn the_viewport_box_follows_the_pet_and_never_past_the_work_area() {
        assert_eq!(
            viewport_box(&[PET], TOP, PAD),
            Some(RectF::new(992.0, 892.0, 137.0, 217.0))
        );
        let pill = RectF::new(960.0, 870.0, 90.0, 30.0);
        assert_eq!(
            viewport_box(&[PET, pill], TOP, PAD),
            Some(RectF::new(952.0, 862.0, 177.0, 247.0))
        );
        let pet = RectF::new(1000.0, 880.0, 120.0, 200.0);
        let cards = RectF::new(940.0, 1088.0, 240.0, 300.0);
        let b = viewport_box(&[pet, cards], TOP, PAD).unwrap();
        assert_eq!(b.x, 932.0);
        assert_eq!(b.y, 872.0);
        assert_eq!(b.bottom(), TOP.height);
        assert!(viewport_box(&[], TOP, PAD).is_none());
        assert!(viewport_box(&[PET], RectF::new(0.0, 0.0, 0.0, 0.0), PAD).is_none());
        let flush = viewport_box(&[RectF::new(0.0, 900.0, 120.0, 200.0)], TOP, PAD).unwrap();
        assert_eq!((flush.x, flush.width), (0.0, 129.0));
        assert_eq!(
            to_screen(RectF::new(992.0, 892.0, 137.0, 217.0), TOP),
            RectF::new(992.0, 892.0, 137.0, 217.0)
        );
        assert!(rect_matches(
            RectF::new(10.0, 20.0, 135.0, 216.0),
            RectF::new(10.0, 20.0, 136.0, 215.0)
        ));
        assert!(!rect_matches(
            RectF::new(10.0, 20.0, 136.0, 216.0),
            RectF::new(11.0, 20.0, 136.0, 216.0)
        ));
        assert!(!rect_matches(
            RectF::new(10.0, 20.0, 136.0, 216.0),
            RectF::new(10.0, 20.0, 138.0, 216.0)
        ));
    }

    #[test]
    fn the_viewport_window_holds_the_content_and_stays_in_the_area() {
        let area = RectF::new(0.0, 0.0, 1920.0, 1040.0);
        // The window is the same size as its content. It sits exactly on the content (the content
        // is never above or left of its own origin), so nothing is cut.
        let content = RectF::new(400.0, 500.0, 300.0, 400.0);
        assert_eq!(
            viewport_window(content, (300.0, 400.0), area),
            RectF::new(400.0, 500.0, 300.0, 400.0)
        );
        // A window taller than its content never covers the content's top edge: the origin stays
        // at or above it, so the content is still drawn from its own coordinates.
        let win = viewport_window(RectF::new(400.0, 100.0, 120.0, 200.0), (300.0, 700.0), area);
        assert_eq!(win, RectF::new(400.0, 100.0, 300.0, 700.0));
        // At the screen edges it is clamped, and an oversized axis is cut to the work area.
        let edge = viewport_window(RectF::new(1880.0, 1010.0, 40.0, 40.0), (300.0, 200.0), area);
        assert_eq!(edge, RectF::new(1620.0, 840.0, 300.0, 200.0));
        let big = viewport_window(RectF::new(-20.0, -10.0, 40.0, 40.0), (4000.0, 3000.0), area);
        assert_eq!(big, area);
    }

    #[test]
    fn a_window_that_still_holds_the_content_does_not_slide_for_a_held_size() {
        let area = RectF::new(0.0, 0.0, 1920.0, 1040.0);
        // A deck at the right edge: the window is 440 wide and starts at 1454, held there.
        let held = RectF::new(1454.0, 700.0, 440.0, 280.0);
        // The deck hides, the content shrinks to the pet and its pill further right, and the size
        // is still held. The window stays where it is, because it still holds the content.
        let content = RectF::new(1600.0, 720.0, 133.0, 195.0);
        assert_eq!(
            viewport_window_from(Some(held), content, (440.0, 280.0), area),
            held
        );
        // Without a previous window it is placed on the content, then clamped on screen: the slide.
        assert_eq!(
            viewport_window_from(None, content, (440.0, 280.0), area),
            RectF::new(1480.0, 720.0, 440.0, 280.0)
        );
        // Once the content leaves the window, the window follows it, as little as it can.
        let walked = RectF::new(1700.0, 720.0, 200.0, 195.0);
        let win = viewport_window_from(Some(held), walked, (440.0, 280.0), area);
        assert_eq!(
            win.x, 1460.0,
            "moved only as far as it must to hold the content"
        );
        let left = RectF::new(1300.0, 720.0, 133.0, 195.0);
        assert_eq!(
            viewport_window_from(Some(held), left, (440.0, 280.0), area).x,
            1300.0,
            "content past the near edge pulls the window to it"
        );
        // A different size is placed afresh.
        assert_eq!(
            viewport_window_from(Some(held), content, (133.0, 195.0), area).x,
            1600.0
        );
    }

    #[test]
    fn the_sizer_moves_a_moving_pet_at_a_constant_size_with_no_trail() {
        let mut sizer = ViewportSizer::default();
        let (w, h) = (300.0, 420.0);
        let mut now = 0;
        for i in 0..120 {
            now += 16;
            // The content slides across the screen: only its size reaches the sizer.
            let got = sizer.step((w, h), now, false);
            assert_eq!(got, (w, h), "the window walked at frame {i}");
        }
        assert_eq!(sizer.size(), Some((w, h)));
        assert_eq!(sizer.pending_shrink_at(), None);
    }

    #[test]
    fn the_sizer_grows_at_once_and_waits_for_a_smaller_size_to_hold() {
        let mut sizer = ViewportSizer::default();
        assert_eq!(sizer.step((120.0, 200.0), 0, false), (120.0, 200.0));
        // A deck opening grows the window on that frame, on both axes.
        assert_eq!(sizer.step((260.0, 600.0), 16, false), (260.0, 600.0));
        // One axis growing keeps the other.
        assert_eq!(sizer.step((300.0, 400.0), 32, false), (300.0, 600.0));
        // The deck closing is a smaller size: held until it has wanted it for the whole delay.
        assert_eq!(sizer.step((120.0, 200.0), 48, false), (300.0, 600.0));
        assert_eq!(sizer.pending_shrink_at(), Some(48 + VIEWPORT_SHRINK_MS));
        assert_eq!(sizer.step((120.0, 200.0), 100, false), (300.0, 600.0));
        assert_eq!(
            sizer.step((120.0, 200.0), 48 + VIEWPORT_SHRINK_MS, false),
            (120.0, 200.0),
            "the smaller size held for the delay"
        );
        assert_eq!(sizer.pending_shrink_at(), None);
    }

    #[test]
    fn moving_content_does_not_postpone_a_stable_size_shrink() {
        // A pet walking with the deck closed: the size stays put, and the shrinking size is the
        // same in every frame even though the window keeps moving, so the delay runs down.
        let mut sizer = ViewportSizer::start_at((300.0, 600.0));
        let mut now = 0;
        for _ in 0..8 {
            now += 16;
            assert_eq!(sizer.step((120.0, 200.0), now, false), (300.0, 600.0));
        }
        assert_eq!(sizer.step((120.0, 200.0), 200, false), (120.0, 200.0));
    }

    #[test]
    fn the_sizer_gives_up_a_shrink_that_grows_back() {
        let mut sizer = ViewportSizer::start_at((300.0, 600.0));
        assert_eq!(sizer.step((120.0, 200.0), 0, false), (300.0, 600.0));
        assert_eq!(sizer.pending_shrink_at(), Some(VIEWPORT_SHRINK_MS));
        // The content grows again before the delay: the pending shrink is forgotten, not paused, so
        // a deck that closes and reopens does not leave a stale deadline behind.
        assert_eq!(sizer.step((320.0, 600.0), 50, false), (320.0, 600.0));
        assert_eq!(sizer.pending_shrink_at(), None);
        assert_eq!(sizer.step((120.0, 200.0), 60, false), (320.0, 600.0));
        assert_eq!(sizer.pending_shrink_at(), Some(60 + VIEWPORT_SHRINK_MS));
    }

    #[test]
    fn the_sizer_holds_its_size_while_a_gesture_is_in_flight() {
        let mut sizer = ViewportSizer::start_at((300.0, 600.0));
        let mut now = 0;
        while now < 1000 {
            now += 16;
            assert_eq!(
                sizer.step((120.0, 200.0), now, true),
                (300.0, 600.0),
                "held at {now}"
            );
        }
        assert_eq!(sizer.pending_shrink_at(), None, "no shrink was ever queued");
        // The gesture ends and the smaller size holds for the delay, then applies.
        assert_eq!(sizer.step((120.0, 200.0), 1016, false), (300.0, 600.0));
        assert_eq!(
            sizer.step((120.0, 200.0), 1016 + VIEWPORT_SHRINK_MS, false),
            (120.0, 200.0)
        );
    }

    #[test]
    fn the_sizer_takes_the_first_frame_and_resets_cleanly() {
        let mut sizer = ViewportSizer::default();
        // The first frame is the pet-sized window, never the whole work area.
        assert_eq!(sizer.step((180.0, 260.0), 0, false), (180.0, 260.0));
        assert_eq!(sizer.size(), Some((180.0, 260.0)));
        assert_eq!(sizer.step((120.0, 200.0), 10, false), (180.0, 260.0));
        // A new display's box arrives as it is, with no shrink carried across.
        sizer.reset();
        assert_eq!(sizer.size(), None);
        assert_eq!(sizer.pending_shrink_at(), None);
        assert_eq!(sizer.step((90.0, 160.0), 20, false), (90.0, 160.0));
    }

    fn grounded() -> PetSimulation {
        let mut sim = PetSimulation::new();
        sim.set_sheet(Some(sheet()));
        sim.set_gravity(true, 0.0);
        sim.set_bounds(W, H, ChangeReason::Init, 0.0);
        sim
    }

    #[test]
    fn a_new_pet_drops_in_and_lands_on_the_floor() {
        let mut sim = grounded();
        assert_eq!(sim.mode, Mode::Fall);
        for i in 0..600 {
            sim.step(16.0, i as f64 * 16.0);
        }
        assert_eq!(sim.mode, Mode::Ground);
        assert_eq!(sim.alt, 0.0);
    }

    #[test]
    fn a_tap_pets_the_pet_and_pokes_three_times_make_it_cry() {
        let mut sim = grounded();
        for i in 0..400 {
            sim.step(16.0, i as f64 * 16.0);
        }
        sim.pointer_move(sim.x, sim.ground_y() - 50.0, 7000.0);
        assert!(sim.hover);
        assert!(sim.pointer_down(7000.0));
        sim.pointer_up(7040.0);
        sim.step(16.0, 7056.0);
        assert_eq!(sim.mode, Mode::Ground);
        assert_eq!(sim.frame.anim, PetAnim::Petted);
        for i in 0..10 {
            sim.pointer_down(7100.0 + i as f64 * 10.0);
            sim.pointer_up(7120.0 + i as f64 * 10.0);
        }
        sim.step(16.0, 7400.0);
        assert_eq!(sim.frame.anim, PetAnim::Hurt);
    }

    #[test]
    fn a_hold_lifts_the_pet_and_release_drops_it() {
        let mut sim = grounded();
        for i in 0..400 {
            sim.step(16.0, i as f64 * 16.0);
        }
        sim.pointer_move(sim.x, sim.ground_y() - 50.0, 7000.0);
        assert!(sim.pointer_down(7000.0));
        sim.step(16.0, 7100.0);
        sim.step(16.0, 7500.0);
        assert_eq!(sim.mode, Mode::Drag);
        assert!(sim.held);
        sim.pointer_move(sim.x + 100.0, sim.ground_y() - 200.0, 7600.0);
        sim.step(16.0, 7616.0);
        assert!(sim.x > 0.0);
        assert!(sim.alt > 0.0);
        sim.pointer_up(7700.0);
        assert_eq!(sim.mode, Mode::Fall);
        assert!(!sim.held);
    }

    #[test]
    fn an_idle_pet_sleeps_after_thirty_seconds_and_wakes_on_a_move() {
        let mut sim = grounded();
        for i in 0..400 {
            sim.step(16.0, i as f64 * 16.0);
        }
        sim.cursor.moved_at = 0.0;
        sim.step(16.0, 31_000.0);
        assert!(sim.asleep);
        sim.pointer_move(sim.x + 40.0, sim.ground_y() - 40.0, 32_000.0);
        assert!(!sim.asleep);
    }

    #[test]
    fn an_idle_loop_rests_on_frame_zero_between_plays() {
        let mut sim = PetSimulation::new();
        sim.idle_delay_ms = 2500;
        sim.set_sheet(Some(sheet()));
        sim.set_bounds(W, H, ChangeReason::Init, 0.0);
        sim.status.state = PetState::Idle;
        sim.cursor.moved_at = 0.0;
        sim.asleep = false;
        sim.step(16.0, 0.0);
        // 4 frames at 8 fps is 0.5 s of play, then a 2.5 s pause.
        let mut resting_at = None;
        for i in 0..200 {
            let now = 600.0 + i as f64 * 16.0;
            sim.step(16.0, now);
            if sim.is_resting() {
                resting_at = Some(now);
                break;
            }
        }
        assert!(resting_at.is_some(), "the idle loop never rested");
        assert_eq!(sim.frame.col, 0);
        assert!(sim.frame.wait_ms > 0.0);
        assert!(sim.next_wake_ms() > 0.0);
    }

    #[test]
    fn a_near_cursor_makes_the_idle_pet_look_at_it() {
        let mut sim = PetSimulation::new();
        sim.config.gaze_radius = 220.0;
        sim.config.gaze_near = 24.0;
        sim.set_sheet(Some(sheet()));
        sim.set_bounds(W, H, ChangeReason::Init, 0.0);
        sim.asleep = false;
        sim.cursor.moved_at = 0.0;
        let b = sim.pet_box(true);
        sim.pointer_move((b.l + b.r) / 2.0 + 60.0, (b.t + b.b) / 2.0, 1000.0);
        sim.step(16.0, 1000.0);
        assert!(matches!(sim.gaze, Some(GazeFrame::Grid(_))));
        sim.pointer_move(5000.0, 5000.0, 1100.0);
        sim.step(16.0, 1100.0);
        assert!(sim.gaze.is_none());
    }
}
