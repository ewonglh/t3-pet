//! The pill and card stack that hang off the pet, the right-click menu's model, the working
//! spinner's phase, and the updater's state machine.

use std::collections::BTreeSet;

use crate::cards::{DeckCard, LiveCard, LiveState};
use crate::physics::{PetBox, RectF};

// ---- overlay shell ----------------------------------------------------------------------

pub const GAP: f32 = 8.0;
pub const MARGIN: f32 = 8.0;
/// Grace period, so the pointer can cross the gap between pet and pill.
pub const LEAVE_MS: u64 = 350;
/// The room a single chip needs beyond the deck: a 24px chip and its 4px gap.
pub const CHIP: f32 = 28.0;
pub const GAP_CHIP: f32 = 4.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShellState {
    #[default]
    Idle,
    Hovered,
    Expanded,
}

impl ShellState {
    pub fn as_str(self) -> &'static str {
        match self {
            ShellState::Idle => "idle",
            ShellState::Hovered => "hovered",
            ShellState::Expanded => "expanded",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellEvent {
    Enter,
    Leave,
    Toggle,
    Wake,
}

/// Open stays open and closed stays closed as the pointer comes and goes: `leave` only folds a
/// hovered pill away, `enter` never opens the stack, only the bell toggles it and only a wake
/// opens it.
pub fn next_state(state: ShellState, event: ShellEvent) -> ShellState {
    match event {
        ShellEvent::Enter if state == ShellState::Idle => ShellState::Hovered,
        ShellEvent::Toggle => match state {
            ShellState::Hovered => ShellState::Expanded,
            ShellState::Expanded => ShellState::Hovered,
            ShellState::Idle => ShellState::Idle,
        },
        ShellEvent::Wake => ShellState::Expanded,
        ShellEvent::Leave if state == ShellState::Hovered => ShellState::Idle,
        _ => state,
    }
}

/// What to draw: the pet alone, the pill, or the pill plus the stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellView {
    None,
    Pill,
    Deck,
}

pub fn shell_view(state: ShellState, drag: bool) -> ShellView {
    if drag {
        return ShellView::Pill;
    }
    match state {
        ShellState::Expanded => ShellView::Deck,
        ShellState::Hovered => ShellView::Pill,
        ShellState::Idle => ShellView::None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestDotKind {
    Waiting,
    Unread,
    Working,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestDot {
    pub kind: RestDotKind,
    pub pulse: bool,
    pub label: String,
}

/// The dot shown near the pet at rest, or `None` when there is nothing to say.
pub fn rest_dot(live: Option<&str>, unread: usize) -> Option<RestDot> {
    let waiting = live == Some("waiting");
    let working = live == Some("working");
    if !waiting && !working && unread == 0 {
        return None;
    }
    let mut parts = Vec::new();
    if waiting {
        parts.push("Needs your input".to_owned());
    } else if working {
        parts.push("Working".to_owned());
    }
    if unread > 0 {
        parts.push(format!(
            "{} unread",
            if unread > 99 {
                "99+".to_owned()
            } else {
                unread.to_string()
            }
        ));
    }
    Some(RestDot {
        kind: if waiting {
            RestDotKind::Waiting
        } else if unread > 0 {
            RestDotKind::Unread
        } else {
            RestDotKind::Working
        },
        pulse: working,
        label: parts.join(", "),
    })
}

/// Whether the pet stands still for the shell. Held only while the user is on it, or a card is
/// being swiped, or the follow-up bar is open.
pub fn holds_pet(
    state: ShellState,
    over_pet: bool,
    over_shell: bool,
    swiping: bool,
    replying: bool,
) -> bool {
    if swiping || replying {
        return true;
    }
    state != ShellState::Idle && (over_pet || over_shell)
}

/// Which new card opens the stack: one that was not there before and finished after `since`. A
/// woken card is dated by its wake (#111), so a wake that happens while the pet runs opens the
/// stack like a finished run, and one restored at start-up does not.
pub fn new_card_id(prev_ids: &BTreeSet<String>, list: &[DeckCard], since: u64) -> Option<String> {
    for card in list {
        let DeckCard::Completed(completed) = card else {
            continue;
        };
        if prev_ids.contains(&completed.id) {
            continue;
        }
        if completed.effective_at() > since {
            return Some(completed.id.clone());
        }
    }
    None
}

/// Whether a status change means a thread newly started waiting on you.
pub fn live_started_waiting(prev: Option<&LiveCard>, next: Option<&LiveCard>) -> bool {
    let Some(next) = next else {
        return false;
    };
    if next.state != LiveState::Waiting {
        return false;
    }
    let Some(prev) = prev else {
        return true;
    };
    prev.state != LiveState::Waiting || prev.thread_id != next.thread_id
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Below,
    Above,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub side: Side,
    pub left: f32,
    pub top: f32,
}

fn clamp(value: f32, low: f32, high: f32) -> f32 {
    high.min(low.max(value))
}

/// Where the shell goes. The side is decided on the expanded height, so expanding never flips it.
#[allow(clippy::too_many_arguments)] // mirrors the JS object field for field
pub fn place(
    pet: PetBox,
    w: f32,
    h: f32,
    width: f32,
    height: f32,
    reserve: f32,
    gap: f32,
    margin: f32,
) -> Placement {
    let below = pet.b + gap + reserve.max(height) + margin <= h;
    let centre = (pet.l + pet.r) / 2.0;
    let left = clamp(
        centre - width / 2.0,
        margin,
        (w - width - margin).max(margin),
    );
    let top = if below {
        pet.b + gap
    } else {
        pet.t - gap - height
    };
    Placement {
        side: if below { Side::Below } else { Side::Above },
        left,
        top: clamp(top, margin, (h - height - margin).max(margin)),
    }
}

/// How far the pill shifts sideways inside the shell so it lands where its own placement puts it.
pub fn pill_shift(pet: PetBox, w: f32, left: f32, width: f32, pill_width: f32, margin: f32) -> f32 {
    let centre = (pet.l + pet.r) / 2.0;
    let own = clamp(
        centre - pill_width / 2.0,
        margin,
        (w - pill_width - margin).max(margin),
    );
    own - (left + (width - pill_width) / 2.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipSide {
    Right,
    Left,
}

/// The chips hang off the deck's right edge when the screen has the room, otherwise the left.
pub fn chip_side(left: f32, width: f32, w: f32, chip: f32, margin: f32) -> ChipSide {
    if left + width + chip <= w - margin {
        return ChipSide::Right;
    }
    if left - chip >= margin {
        return ChipSide::Left;
    }
    if w - (left + width) >= left {
        ChipSide::Right
    } else {
        ChipSide::Left
    }
}

/// The shell's height when the stack is open: the pill, one gap, the deck, and the larger of the
/// peeking edges and the follow-up bar.
pub fn reserve_height(pill: f32, gap: f32, card: f32, step: f32, behind: f32, bar: f32) -> f32 {
    pill + gap + card + (behind * step).max(if bar > 0.0 { gap + bar } else { 0.0 })
}

/// The follow-up bar sits on the side the cards behind peek away to.
pub fn reply_bar_edge(side: Side) -> Side {
    side
}

/// A rect hit test with padding. The rect is in window pixels.
pub fn contains(rect: RectF, x: f32, y: f32, pad: f32) -> bool {
    x >= rect.x - pad
        && x <= rect.x + rect.width + pad
        && y >= rect.y - pad
        && y <= rect.y + rect.height + pad
}

// ---- the right-click menu ---------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuRow {
    pub sep: bool,
    pub id: Option<String>,
    pub label: Option<String>,
    pub icon: Option<String>,
    pub toggle: bool,
    pub checked: bool,
    pub hint: Option<String>,
    pub pet_key: Option<String>,
}

impl MenuRow {
    fn item(id: &str, label: &str, icon: &str) -> Self {
        Self {
            id: Some(id.to_owned()),
            label: Some(label.to_owned()),
            icon: Some(icon.to_owned()),
            ..Self::default()
        }
    }

    fn separator() -> Self {
        Self {
            sep: true,
            ..Self::default()
        }
    }
}

/// The items as drawn, with toggles resolved. `follow` appears only while gravity is on.
pub fn menu_items(following: bool, gravity: bool, unread: u32) -> Vec<MenuRow> {
    let mut rows = vec![
        MenuRow::item("open-app", "Open T3 Code", "external-link"),
        MenuRow::item("mark-all-read", "Mark all read", "check-check"),
        MenuRow::separator(),
        MenuRow::item("pet", "Pet it", "heart"),
    ];
    if gravity {
        let mut follow = MenuRow::item(
            "follow",
            if following {
                "Pause following"
            } else {
                "Resume following"
            },
            if following { "pause" } else { "play" },
        );
        follow.toggle = true;
        follow.checked = following;
        rows.push(follow);
    }
    let mut gravity_row = MenuRow::item(
        "gravity",
        if gravity {
            "Turn gravity off"
        } else {
            "Turn gravity on"
        },
        if gravity { "arrow-down" } else { "arrow-up" },
    );
    gravity_row.toggle = true;
    gravity_row.checked = gravity;
    rows.push(gravity_row);
    rows.push(MenuRow::separator());
    rows.push(MenuRow::item("pet-menu", "Switch pet", "arrow-left-right"));
    rows.push(MenuRow::separator());
    rows.push(MenuRow::item("settings", "Settings…", "settings"));
    rows.push(MenuRow::item("quit", "Quit", "log-out"));
    if unread > 0
        && let Some(row) = rows
            .iter_mut()
            .find(|row| row.id.as_deref() == Some("mark-all-read"))
    {
        row.hint = Some(if unread > 99 {
            "99+".to_owned()
        } else {
            unread.to_string()
        });
    }
    rows
}

/// The snooze menu a finished card opens (#253): T3 Code's hour and Tomorrow presets, and the
/// snooze with no end.
pub fn snooze_items() -> Vec<MenuRow> {
    let mut tomorrow = MenuRow::item("snooze-tomorrow", "Until tomorrow", "sun");
    tomorrow.hint = Some("09:00".to_owned());
    vec![
        MenuRow::item("snooze-hour", "For 1 hour", "clock"),
        tomorrow,
        MenuRow::item("snooze-forever", "Until I wake it", "moon"),
    ]
}

/// A pet in the Switch pet submenu: Pip is the `None` key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PetChoice {
    pub key: Option<String>,
    pub name: String,
}

/// Pip (the built-in pet) and every installed pet, with the one in use ticked.
pub fn pet_items(pets: &[PetChoice], chosen_key: Option<&str>) -> Vec<MenuRow> {
    let mut all = Vec::with_capacity(pets.len() + 1);
    all.push(PetChoice {
        key: None,
        name: "Pip (built-in)".to_owned(),
    });
    all.extend(pets.iter().cloned());
    all.into_iter()
        .map(|pet| {
            let id = match &pet.key {
                None => "pet:builtin".to_owned(),
                Some(key) => format!("pet:{key}"),
            };
            MenuRow {
                id: Some(id),
                label: Some(pet.name),
                checked: pet.key.as_deref() == chosen_key,
                pet_key: pet.key,
                ..MenuRow::default()
            }
        })
        .collect()
}

/// What pressing a drawn row runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuAction {
    pub id: String,
    pub pet_key: Option<String>,
}

pub fn menu_action(row: &MenuRow) -> Option<MenuAction> {
    if row.sep {
        return None;
    }
    let id = row.id.as_ref()?;
    if id.is_empty() {
        return None;
    }
    Some(MenuAction {
        id: id.clone(),
        pet_key: if id.starts_with("pet:") {
            row.pet_key.clone()
        } else {
            None
        },
    })
}

/// Roving focus: where a key moves the highlighted row. At the ends Up/Down wrap.
pub fn menu_move(current: isize, key: &str, count: usize) -> isize {
    if count == 0 {
        return 0;
    }
    let count_i = count as isize;
    let at = if (0..count_i).contains(&current) {
        current
    } else {
        0
    };
    match key {
        "ArrowDown" => (at + 1) % count_i,
        "ArrowUp" => (at - 1 + count_i) % count_i,
        "Home" => 0,
        "End" => count_i - 1,
        _ => current,
    }
}

/// The row that takes focus when the menu opens: the first item, or the item with `id` if given.
pub fn first_row(rows: &[MenuRow], id: Option<&str>) -> Option<usize> {
    if let Some(id) = id
        && let Some(at) = rows
            .iter()
            .position(|row| !row.sep && row.id.as_deref() == Some(id))
    {
        return Some(at);
    }
    rows.iter().position(|row| !row.sep)
}

// ---- the working spinner ----------------------------------------------------------------

pub const SPIN_MS: u64 = 1000;
pub const PHASE_MS: u64 = SPIN_MS;

/// The negative delay for an icon built now, in whole milliseconds inside one turn.
pub fn spin_delay(now: f64) -> String {
    let at = if now.is_finite() { now } else { 0.0 };
    let ms = (((at % PHASE_MS as f64) + PHASE_MS as f64) % PHASE_MS as f64).floor();
    format!("-{ms}ms")
}

/// The spinner's angle for a frame drawn at `now_ms`, in radians: one turn per [`SPIN_MS`].
/// Reduced motion has no Rune loop to turn it, so the view drives the angle from the clock.
pub fn spin_radians(now_ms: u64) -> f32 {
    (now_ms % SPIN_MS) as f32 / SPIN_MS as f32 * std::f32::consts::TAU
}

// ---- automatic updates ------------------------------------------------------------------

pub const MAX_NOTES: usize = 2000;
pub const MAX_ERROR: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NoteKind {
    Heading,
    Paragraph,
    Item,
}

impl NoteKind {
    pub fn as_str(self) -> &'static str {
        match self {
            NoteKind::Heading => "heading",
            NoteKind::Paragraph => "paragraph",
            NoteKind::Item => "item",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct NoteRun {
    pub text: String,
    pub bold: bool,
    pub code: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct NoteBlock {
    pub kind: NoteKind,
    pub level: u8,
    pub depth: u8,
    pub runs: Vec<NoteRun>,
}

/// The update state machine. `Ready` is electron-updater's "downloaded".
#[derive(Clone, Debug, Default, PartialEq)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    Available {
        version: String,
        notes: String,
        blocks: Vec<NoteBlock>,
    },
    Downloading {
        version: String,
        notes: String,
        blocks: Vec<NoteBlock>,
        percent: u8,
    },
    Ready {
        version: String,
    },
    None,
    Error {
        message: String,
    },
}

impl UpdateState {
    pub fn initial() -> Self {
        UpdateState::Idle
    }

    pub fn checking() -> Self {
        UpdateState::Checking
    }

    pub fn kind(&self) -> &'static str {
        match self {
            UpdateState::Idle => "idle",
            UpdateState::Checking => "checking",
            UpdateState::Available { .. } => "available",
            UpdateState::Downloading { .. } => "downloading",
            UpdateState::Ready { .. } => "downloaded",
            UpdateState::None => "none",
            UpdateState::Error { .. } => "error",
        }
    }

    pub fn version(&self) -> &str {
        match self {
            UpdateState::Available { version, .. }
            | UpdateState::Downloading { version, .. }
            | UpdateState::Ready { version } => version,
            _ => "",
        }
    }

    pub fn notes(&self) -> &str {
        match self {
            UpdateState::Available { notes, .. } | UpdateState::Downloading { notes, .. } => notes,
            _ => "",
        }
    }

    pub fn blocks(&self) -> &[NoteBlock] {
        match self {
            UpdateState::Available { blocks, .. } | UpdateState::Downloading { blocks, .. } => {
                blocks
            }
            _ => &[],
        }
    }

    pub fn message(&self) -> &str {
        match self {
            UpdateState::Error { message } => message,
            _ => "",
        }
    }

    pub fn percent(&self) -> Option<u8> {
        match self {
            UpdateState::Downloading { percent, .. } => Some(*percent),
            _ => None,
        }
    }

    /// An update was found: its version, plain-text notes and their blocks.
    pub fn available(version: &str, release_notes: &serde_json::Value) -> Self {
        UpdateState::Available {
            version: clean_version(version),
            notes: notes_text(release_notes),
            blocks: note_blocks(release_notes),
        }
    }

    pub fn none() -> Self {
        UpdateState::None
    }

    /// A download begins, carrying the offered version and notes over.
    pub fn downloading(previous: &UpdateState) -> Self {
        UpdateState::Downloading {
            version: previous.version().to_owned(),
            notes: previous.notes().to_owned(),
            blocks: previous.blocks().to_vec(),
            percent: 0,
        }
    }

    /// A progress event only moves a running download, and only when the whole percent changed.
    pub fn progress(previous: &UpdateState, percent: Option<f64>) -> Self {
        let UpdateState::Downloading {
            version,
            notes,
            blocks,
            percent: current,
        } = previous
        else {
            return previous.clone();
        };
        let Some(percent) = percent else {
            return previous.clone();
        };
        if !percent.is_finite() {
            return previous.clone();
        }
        let percent = percent.round().clamp(0.0, 100.0) as u8;
        if percent == *current {
            return previous.clone();
        }
        UpdateState::Downloading {
            version: version.clone(),
            notes: notes.clone(),
            blocks: blocks.clone(),
            percent,
        }
    }

    pub fn downloaded(previous: &UpdateState, version: &str) -> Self {
        let version = clean_version(version);
        UpdateState::Ready {
            version: if version.is_empty() {
                previous.version().to_owned()
            } else {
                version
            },
        }
    }

    /// A failure. An identical error line makes no change.
    pub fn failed(previous: &UpdateState, message: &str) -> Self {
        let message = error_line(message);
        if matches!(previous, UpdateState::Error { .. }) && previous.message() == message {
            return previous.clone();
        }
        UpdateState::Error { message }
    }

    /// The item at the top of the tray menu, while an update is offered, downloading or ready.
    pub fn tray(&self) -> Option<TrayItem> {
        match self {
            UpdateState::Available { version, .. } => Some(TrayItem {
                label: if version.is_empty() {
                    "Update available…".to_owned()
                } else {
                    format!("Update to v{version}…")
                },
                enabled: true,
                action: Some(TrayAction::Download),
            }),
            UpdateState::Downloading { percent, .. } => Some(TrayItem {
                label: format!("Downloading update… {percent}%"),
                enabled: false,
                action: None,
            }),
            UpdateState::Ready { .. } => Some(TrayItem {
                label: "Restart to update".to_owned(),
                enabled: true,
                action: Some(TrayAction::Restart),
            }),
            _ => None,
        }
    }

    /// The About pane's view. `enabled` is false when this run cannot check at all.
    pub fn about(&self, enabled: bool, off_message: &str) -> AboutView {
        let mut view = AboutView {
            kind: self.kind().to_owned(),
            version: self.version().to_owned(),
            notes: self.notes().to_owned(),
            blocks: self.blocks().to_vec(),
            percent: None,
            message: String::new(),
            primary: None,
            can_check: matches!(
                self,
                UpdateState::Idle | UpdateState::None | UpdateState::Error { .. }
            ),
            tone: String::new(),
        };
        if !enabled {
            view.kind = "idle".to_owned();
            view.notes.clear();
            view.blocks.clear();
            view.message = off_message.to_owned();
            view.can_check = false;
            return view;
        }
        match self {
            UpdateState::Checking => view.message = "Checking for updates…".to_owned(),
            UpdateState::Available { version, .. } => {
                view.message = if version.is_empty() {
                    "An update is available.".to_owned()
                } else {
                    format!("Version {version} is available.")
                };
                view.primary = Some(Primary {
                    action: TrayAction::Download,
                    label: "Update",
                });
            }
            UpdateState::Downloading {
                version, percent, ..
            } => {
                view.percent = Some(*percent);
                view.message = if version.is_empty() {
                    format!("Downloading the update… {percent}%")
                } else {
                    format!("Downloading version {version}… {percent}%")
                };
            }
            UpdateState::Ready { version } => {
                view.message = if version.is_empty() {
                    "The update will install the next time t3-pet quits.".to_owned()
                } else {
                    format!("Version {version} will install the next time t3-pet quits.")
                };
                view.primary = Some(Primary {
                    action: TrayAction::Restart,
                    label: "Restart now",
                });
            }
            UpdateState::None => view.message = "You're up to date.".to_owned(),
            UpdateState::Error { message } => {
                view.message = if message.is_empty() {
                    "Could not check for updates.".to_owned()
                } else {
                    message.clone()
                };
                view.tone = "error".to_owned();
            }
            UpdateState::Idle => {}
        }
        view
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    Download,
    Restart,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayItem {
    pub label: String,
    pub enabled: bool,
    pub action: Option<TrayAction>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Primary {
    pub action: TrayAction,
    pub label: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AboutView {
    pub kind: String,
    pub version: String,
    pub notes: String,
    pub blocks: Vec<NoteBlock>,
    pub percent: Option<u8>,
    pub message: String,
    pub primary: Option<Primary>,
    pub can_check: bool,
    pub tone: String,
}

/// Only an installed build may check, and not when `T3PET_NO_UPDATE=1` is set.
pub fn should_check(packaged: bool, no_update_env: bool) -> bool {
    packaged && !no_update_env
}

fn clean_version(version: &str) -> String {
    let version = version.trim();
    let version = version.strip_prefix(['v', 'V']).unwrap_or(version);
    version.to_owned()
}

fn error_line(message: &str) -> String {
    let line = message.lines().next().unwrap_or("").trim();
    let line: String = if line.chars().count() > MAX_ERROR {
        let kept: String = line.chars().take(MAX_ERROR - 1).collect();
        format!("{}…", kept)
    } else {
        line.to_owned()
    };
    if line.is_empty() {
        "Could not check for updates.".to_owned()
    } else {
        line
    }
}

/// Release notes as plain text; tags are dropped rather than rendered.
pub fn notes_text(release_notes: &serde_json::Value) -> String {
    let raw = match release_notes {
        serde_json::Value::Array(items) => items
            .iter()
            .map(|item| match item {
                serde_json::Value::Object(map) => map
                    .get("note")
                    .or_else(|| map.get("releaseNotes"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or(""),
                serde_json::Value::String(text) => text,
                _ => "",
            })
            .collect::<Vec<_>>()
            .join("\n\n"),
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    };
    let mut text = strip_script_blocks(&raw, "script");
    text = strip_script_blocks(&text, "style");
    text = plain_tags(&text);
    text = decode_entities(&text);
    text = collapse_notes_whitespace(&text);
    if text.chars().count() > MAX_NOTES {
        let kept: String = text.chars().take(MAX_NOTES - 1).collect();
        text = format!("{}…", kept.trim_end());
    }
    text
}

fn strip_script_blocks(text: &str, tag: &str) -> String {
    let open = format!("<{tag}");
    let close = format!("</{tag}");
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let Some(at) = find_ci(rest, &open) else {
            out.push_str(rest);
            return out;
        };
        out.push_str(&rest[..at]);
        let after = &rest[at..];
        let Some(gt) = after.find('>') else {
            return out;
        };
        let tail = &after[gt + 1..];
        match find_ci(tail, &close) {
            Some(start) => match tail[start..].find('>') {
                Some(end) => rest = &tail[start + end + 1..],
                None => return out,
            },
            None => return out,
        }
    }
}

/// Replace tags with their text and block boundaries, never rendering markup.
fn plain_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut i = 0;
    while let Some(relative) = html[i..].find('<') {
        let at = i + relative;
        out.push_str(&html[i..at]);
        let Some(gt) = html[at..].find('>') else {
            out.push_str(&html[at..]);
            return out;
        };
        let gt = at + gt;
        let raw = &html[at + 1..gt];
        let closing = raw.starts_with('/');
        let name = raw
            .trim_start_matches('/')
            .trim()
            .split(char::is_whitespace)
            .next()
            .unwrap_or("")
            .trim_end_matches('/')
            .to_ascii_lowercase();
        if name == "br" {
            out.push('\n');
        } else if !closing && name == "li" {
            out.push_str("- ");
        } else if closing
            && (matches!(name.as_str(), "p" | "div" | "li" | "tr")
                || (name.len() == 2
                    && name.starts_with('h')
                    && name.as_bytes()[1].is_ascii_digit()))
        {
            out.push('\n');
        }
        i = gt + 1;
    }
    out.push_str(&html[i.min(html.len())..]);
    out
}

fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let Some(end) = tail.find(';') else {
            out.push_str(tail);
            return out;
        };
        if end > 12 {
            out.push('&');
            rest = &tail[1..];
            continue;
        }
        let entity = &tail[1..end];
        let decoded = if let Some(hex) = entity
            .strip_prefix("#x")
            .or_else(|| entity.strip_prefix("#X"))
        {
            u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
        } else if let Some(decimal) = entity.strip_prefix('#') {
            decimal.parse::<u32>().ok().and_then(char::from_u32)
        } else {
            match entity.to_ascii_lowercase().as_str() {
                "nbsp" => Some(' '),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "amp" => Some('&'),
                _ => None,
            }
        };
        match decoded {
            Some(c) => out.push(c),
            None => out.push_str(&tail[..=end]),
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

fn collapse_notes_whitespace(text: &str) -> String {
    // HTML collapses runs of spaces, drops the spaces around a newline, and at most one blank line.
    let mut spaced = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        if matches!(c, ' ' | '\t' | '\u{c}' | '\u{b}') {
            if !space {
                spaced.push(' ');
            }
            space = true;
        } else {
            space = false;
            spaced.push(c);
        }
    }
    let mut out = String::with_capacity(spaced.len());
    let mut skip_space = false;
    let mut newlines = 0;
    for c in spaced.chars() {
        if c == '\n' {
            while out.ends_with(' ') {
                out.pop();
            }
            skip_space = true;
            newlines += 1;
            if newlines <= 2 {
                out.push('\n');
            }
        } else if c == ' ' {
            if !skip_space {
                out.push(' ');
            }
        } else {
            skip_space = false;
            newlines = 0;
            out.push(c);
        }
    }
    out.trim().to_owned()
}

/// The notes of one release as blocks, read from the HTML GitHub serves.
pub fn note_blocks(release_notes: &serde_json::Value) -> Vec<NoteBlock> {
    let mut sources: Vec<(String, String)> = Vec::new();
    match release_notes {
        serde_json::Value::Array(items) => {
            for item in items {
                let serde_json::Value::Object(map) = item else {
                    continue;
                };
                let version = clean_version(
                    map.get("version")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or(""),
                );
                let html = map
                    .get("note")
                    .or_else(|| map.get("releaseNotes"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                sources.push((version, html.to_owned()));
            }
        }
        serde_json::Value::Null => {}
        serde_json::Value::String(text) if text.trim().is_empty() => {}
        other => sources.push((
            String::new(),
            match other {
                serde_json::Value::String(text) => text.clone(),
                _ => String::new(),
            },
        )),
    }
    let mut parser = NotesParser::new();
    for (version, html) in sources {
        if parser.cap_left == 0 {
            break;
        }
        if !version.is_empty() {
            let text = format!("Version {version}");
            let count = text.chars().count();
            let cut = count > parser.cap_left;
            let room = parser.cap_left.saturating_sub(1).max(1);
            let shown = if cut {
                let kept: String = text.chars().take(room).collect();
                format!("{}…", kept.trim_end())
            } else {
                text.clone()
            };
            parser.cap_left = if cut { 0 } else { parser.cap_left - count };
            parser.blocks.push(NoteBlock {
                kind: NoteKind::Heading,
                level: 2,
                depth: 0,
                runs: vec![NoteRun {
                    text: shown,
                    bold: false,
                    code: false,
                }],
            });
            if cut {
                continue;
            }
        }
        parser.parse(&html);
    }
    parser.blocks
}

struct NotesParser {
    blocks: Vec<NoteBlock>,
    cap_left: usize,
    lists: i32,
    lis: Vec<(u8, bool)>,
    bold: u8,
    code: u8,
    current: Option<NoteBlock>,
}

impl NotesParser {
    fn new() -> Self {
        Self {
            blocks: Vec::new(),
            cap_left: MAX_NOTES,
            lists: 0,
            lis: Vec::new(),
            bold: 0,
            code: 0,
            current: None,
        }
    }

    fn append(&mut self, mut text: String) {
        let Some(block) = self.current.as_mut() else {
            return;
        };
        if text.starts_with(' ')
            && let Some(last) = block.runs.last()
            && (last.text.ends_with(' ') || last.text.is_empty())
        {
            text.remove(0);
        }
        if text.is_empty() {
            return;
        }
        let bold = self.bold > 0;
        let code = self.code > 0;
        if let Some(last) = block.runs.last_mut()
            && last.bold == bold
            && last.code == code
        {
            last.text.push_str(&text);
            return;
        }
        block.runs.push(NoteRun { text, bold, code });
    }

    fn flush(&mut self) {
        let Some(mut block) = self.current.take() else {
            return;
        };
        block.runs.retain(|run| !run.text.is_empty());
        if block.runs.is_empty() {
            return;
        }
        if let Some(first) = block.runs.first_mut() {
            first.text = first.text.trim_start().to_owned();
        }
        if let Some(last) = block.runs.last_mut() {
            last.text = last.text.trim_end().to_owned();
        }
        block.runs.retain(|run| !run.text.is_empty());
        if block.runs.is_empty() || self.cap_left == 0 {
            return;
        }
        let length: usize = block.runs.iter().map(|run| run.text.chars().count()).sum();
        if length > self.cap_left {
            let mut room = self.cap_left.saturating_sub(1);
            let mut cut = Vec::new();
            for run in &block.runs {
                if room == 0 {
                    break;
                }
                let count = run.text.chars().count();
                if count <= room {
                    cut.push(run.clone());
                    room -= count;
                } else {
                    let text: String = run.text.chars().take(room).collect();
                    cut.push(NoteRun {
                        text,
                        bold: run.bold,
                        code: run.code,
                    });
                    room = 0;
                }
            }
            if cut.is_empty() {
                return;
            }
            if let Some(last) = cut.last_mut() {
                last.text = format!("{}…", last.text.trim_end());
            }
            self.cap_left = 0;
            block.runs = cut;
        } else {
            self.cap_left -= length;
        }
        self.blocks.push(block);
    }

    fn start(&mut self, kind: NoteKind, level: u8, depth: u8) {
        self.flush();
        if self.cap_left == 0 {
            return;
        }
        self.current = Some(NoteBlock {
            kind,
            level,
            depth,
            runs: Vec::new(),
        });
    }

    fn ensure(&mut self) {
        if self.current.is_some() || self.cap_left == 0 {
            return;
        }
        let (kind, depth) = match self.lis.last() {
            Some((depth, false)) => (NoteKind::Item, *depth),
            Some((depth, true)) => (NoteKind::Paragraph, *depth),
            None => (NoteKind::Paragraph, 0),
        };
        if kind == NoteKind::Item
            && let Some(last) = self.lis.last_mut()
        {
            last.1 = true;
        }
        self.current = Some(NoteBlock {
            kind,
            level: 0,
            depth,
            runs: Vec::new(),
        });
    }

    fn on_text(&mut self, raw: &str) {
        let mut text = decode_entities(raw);
        text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let starts_space = raw.chars().next().is_some_and(char::is_whitespace);
        let ends_space = raw.chars().last().is_some_and(char::is_whitespace);
        if text.is_empty() {
            if starts_space || ends_space {
                text.push(' ');
            } else {
                return;
            }
        } else {
            if starts_space {
                text.insert(0, ' ');
            }
            if ends_space {
                text.push(' ');
            }
        }
        if self.current.is_none() && text.trim().is_empty() {
            return;
        }
        self.ensure();
        self.append(text);
    }

    fn on_tag(&mut self, name: &str, closing: bool) {
        if let Some(level) = heading_level(name) {
            if closing {
                self.flush();
            } else {
                self.start(NoteKind::Heading, level, 0);
            }
            return;
        }
        match name {
            "ul" | "ol" => {
                self.flush();
                if closing {
                    if self.lists > 0 {
                        self.lists -= 1;
                    }
                    while let Some((depth, _)) = self.lis.last() {
                        if *depth >= self.lists as u8 {
                            self.lis.pop();
                        } else {
                            break;
                        }
                    }
                } else {
                    if let Some(top) = self.lis.last_mut()
                        && top.0 == (self.lists - 1).max(0) as u8
                    {
                        top.1 = true;
                    }
                    self.lists += 1;
                }
            }
            "li" => {
                self.flush();
                if closing {
                    self.lis.pop();
                } else {
                    let limit = (self.lists - 1).max(0) as u8;
                    while self.lis.last().is_some_and(|(depth, _)| *depth >= limit) {
                        self.lis.pop();
                    }
                    self.lis.push((limit, false));
                }
            }
            "br" => self.append(" ".to_owned()),
            "strong" | "b" => {
                self.bold = if closing {
                    self.bold.saturating_sub(1)
                } else {
                    self.bold + 1
                };
            }
            "code" | "kbd" | "samp" | "pre" => {
                self.code = if closing {
                    self.code.saturating_sub(1)
                } else {
                    self.code + 1
                };
                if name == "pre" {
                    self.flush();
                }
            }
            _ if is_block_tag(name) => self.flush(),
            _ => {}
        }
    }

    fn parse(&mut self, html: &str) {
        let mut i = 0;
        while i < html.len() {
            let Some(relative) = html[i..].find('<') else {
                self.on_text(&html[i..]);
                return;
            };
            let lt = i + relative;
            if lt > i {
                self.on_text(&html[i..lt]);
            }
            let next = html[lt + 1..].chars().next();
            match next {
                Some('!') => {
                    if html[lt..].starts_with("<!--") {
                        i = html[lt + 4..]
                            .find("-->")
                            .map_or(html.len(), |at| lt + 4 + at + 3);
                    } else {
                        i = html[lt..].find('>').map_or(html.len(), |at| lt + at + 1);
                    }
                }
                Some(c) if c == '/' || c.is_ascii_alphabetic() => {
                    let Some(gt) = html[lt..].find('>') else {
                        self.on_text(&html[lt..]);
                        return;
                    };
                    let gt = lt + gt;
                    let raw = &html[lt + 1..gt];
                    let closing = raw.starts_with('/');
                    let name = raw
                        .trim_start_matches('/')
                        .trim()
                        .split(char::is_whitespace)
                        .next()
                        .unwrap_or("")
                        .trim_end_matches('/')
                        .to_ascii_lowercase();
                    if !closing && (name == "script" || name == "style") {
                        let close = format!("</{name}");
                        i = find_ci(&html[gt + 1..], &close)
                            .and_then(|at| {
                                html[gt + 1 + at..]
                                    .find('>')
                                    .map(|end| gt + 1 + at + end + 1)
                            })
                            .unwrap_or(html.len());
                        continue;
                    }
                    self.on_tag(&name, closing);
                    i = gt + 1;
                }
                _ => {
                    self.on_text("<");
                    i = lt + 1;
                }
            }
        }
        self.flush();
    }
}

fn heading_level(name: &str) -> Option<u8> {
    if name.len() == 2 && name.starts_with('h') {
        let digit = name.as_bytes()[1];
        if (b'1'..=b'6').contains(&digit) {
            return Some(digit - b'0');
        }
    }
    None
}

fn is_block_tag(name: &str) -> bool {
    matches!(
        name,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "dd"
            | "div"
            | "dl"
            | "dt"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "header"
            | "hr"
            | "img"
            | "input"
            | "main"
            | "nav"
            | "p"
            | "pre"
            | "section"
            | "table"
            | "tbody"
            | "td"
            | "tfoot"
            | "th"
            | "thead"
            | "tr"
    )
}

fn find_ci(haystack: &str, needle: &str) -> Option<usize> {
    haystack.char_indices().map(|(at, _)| at).find(|&at| {
        haystack
            .get(at..at + needle.len())
            .is_some_and(|slice| slice.eq_ignore_ascii_case(needle))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::CompletedCardRef;
    use serde_json::json;

    fn live(state: LiveState, thread: &str) -> LiveCard {
        LiveCard {
            state,
            thread_id: Some(thread.to_owned()),
            ..LiveCard::default()
        }
    }

    #[test]
    fn state_hover_bell_expand_and_leave() {
        assert_eq!(
            next_state(ShellState::Idle, ShellEvent::Enter),
            ShellState::Hovered
        );
        assert_eq!(
            next_state(ShellState::Hovered, ShellEvent::Enter),
            ShellState::Hovered
        );
        assert_eq!(
            next_state(ShellState::Expanded, ShellEvent::Enter),
            ShellState::Expanded
        );
        assert_eq!(
            next_state(ShellState::Hovered, ShellEvent::Toggle),
            ShellState::Expanded
        );
        assert_eq!(
            next_state(ShellState::Expanded, ShellEvent::Toggle),
            ShellState::Hovered
        );
        assert_eq!(
            next_state(ShellState::Idle, ShellEvent::Toggle),
            ShellState::Idle
        );
        assert_eq!(
            next_state(ShellState::Hovered, ShellEvent::Leave),
            ShellState::Idle
        );
        assert_eq!(
            next_state(ShellState::Expanded, ShellEvent::Leave),
            ShellState::Expanded
        );
        assert_eq!(
            next_state(ShellState::Expanded, ShellEvent::Wake),
            ShellState::Expanded
        );
        assert_eq!(
            next_state(ShellState::Idle, ShellEvent::Wake),
            ShellState::Expanded
        );
    }

    #[test]
    fn view_follows_state_and_carry() {
        assert_eq!(shell_view(ShellState::Idle, false), ShellView::None);
        assert_eq!(shell_view(ShellState::Hovered, false), ShellView::Pill);
        assert_eq!(shell_view(ShellState::Expanded, false), ShellView::Deck);
        assert_eq!(shell_view(ShellState::Expanded, true), ShellView::Pill);
        assert_eq!(shell_view(ShellState::Idle, true), ShellView::Pill);
    }

    #[test]
    fn the_rest_dot_says_what_is_happening() {
        assert_eq!(rest_dot(None, 0), None);
        assert_eq!(rest_dot(Some("idle"), 0), None);
        let unread = rest_dot(None, 2).unwrap();
        assert_eq!(
            (unread.kind, unread.pulse, unread.label.as_str()),
            (RestDotKind::Unread, false, "2 unread")
        );
        assert_eq!(rest_dot(None, 150).unwrap().label, "99+ unread");
        let working = rest_dot(Some("working"), 0).unwrap();
        assert_eq!(
            (working.kind, working.pulse, working.label.as_str()),
            (RestDotKind::Working, true, "Working")
        );
        let both = rest_dot(Some("working"), 3).unwrap();
        assert_eq!(
            (both.kind, both.pulse, both.label.as_str()),
            (RestDotKind::Unread, true, "Working, 3 unread")
        );
        let waiting = rest_dot(Some("waiting"), 1).unwrap();
        assert_eq!(
            (waiting.kind, waiting.pulse, waiting.label.as_str()),
            (RestDotKind::Waiting, false, "Needs your input, 1 unread")
        );
    }

    #[test]
    fn a_new_completed_card_is_news_but_the_start_up_replay_is_not() {
        let since = 1_000_000;
        let mut seen = BTreeSet::new();
        seen.insert("old1".to_owned());
        let list = vec![
            DeckCard::Completed(
                CompletedCardRef::new("new1", Some("t".into())).finished_at(since + 5000),
            ),
            DeckCard::Completed(
                CompletedCardRef::new("old1", None::<String>).finished_at(since + 5000),
            ),
            DeckCard::Completed(
                CompletedCardRef::new("past", None::<String>).finished_at(since - 1),
            ),
            DeckCard::Live(LiveCard::default()),
        ];
        assert_eq!(new_card_id(&seen, &list, since).as_deref(), Some("new1"));
        assert_eq!(new_card_id(&BTreeSet::new(), &[], since), None);
        // A woken card is dated by its wake (#111), so a wake while the pet runs is news even
        // though its turn finished before the stack started watching.
        let woken = vec![DeckCard::Completed(
            CompletedCardRef::new("woke1", Some("t".into()))
                .finished_at(since - 60_000)
                .woke_at(Some(since + 5000)),
        )];
        assert_eq!(
            new_card_id(&BTreeSet::new(), &woken, since).as_deref(),
            Some("woke1")
        );
    }

    #[test]
    fn only_a_fresh_switch_to_waiting_opens_the_stack() {
        let waiting = live(LiveState::Waiting, "t1");
        let working = live(LiveState::Working, "t1");
        assert!(live_started_waiting(None, Some(&waiting)));
        assert!(live_started_waiting(Some(&working), Some(&waiting)));
        assert!(live_started_waiting(
            Some(&waiting),
            Some(&live(LiveState::Waiting, "t2"))
        ));
        assert!(!live_started_waiting(None, Some(&working)));
        assert!(!live_started_waiting(Some(&waiting), Some(&waiting)));
        assert!(!live_started_waiting(Some(&waiting), None));
    }

    const SCREEN: (f32, f32) = (1920.0, 1040.0);

    #[test]
    fn place_goes_above_on_the_floor_and_below_when_there_is_room() {
        let pet = PetBox {
            l: 900.0,
            r: 960.0,
            t: 920.0,
            b: 1030.0,
        };
        let p = place(pet, SCREEN.0, SCREEN.1, 120.0, 38.0, 200.0, GAP, MARGIN);
        assert_eq!(p.side, Side::Above);
        assert_eq!(p.left, 870.0);
        assert_eq!(p.top, 920.0 - 8.0 - 38.0);
        let pet = PetBox {
            l: 900.0,
            r: 960.0,
            t: 200.0,
            b: 300.0,
        };
        let p = place(pet, SCREEN.0, SCREEN.1, 120.0, 38.0, 200.0, GAP, MARGIN);
        assert_eq!(p.side, Side::Below);
        assert_eq!(p.top, 308.0);
    }

    #[test]
    fn the_side_is_chosen_on_the_expanded_height() {
        let pet = PetBox {
            l: 900.0,
            r: 960.0,
            t: 700.0,
            b: 900.0,
        };
        let hovered = place(pet, SCREEN.0, SCREEN.1, 120.0, 38.0, 200.0, GAP, MARGIN);
        let expanded = place(pet, SCREEN.0, SCREEN.1, 384.0, 200.0, 200.0, GAP, MARGIN);
        assert_eq!(hovered.side, Side::Above);
        assert_eq!(expanded.side, Side::Above);
        let left = place(
            PetBox {
                l: 0.0,
                r: 40.0,
                t: 920.0,
                b: 1030.0,
            },
            SCREEN.0,
            SCREEN.1,
            384.0,
            200.0,
            200.0,
            GAP,
            MARGIN,
        );
        assert_eq!(left.left, 8.0);
        let right = place(
            PetBox {
                l: 1880.0,
                r: 1920.0,
                t: 920.0,
                b: 1030.0,
            },
            SCREEN.0,
            SCREEN.1,
            384.0,
            200.0,
            200.0,
            GAP,
            MARGIN,
        );
        assert_eq!(right.left, 1920.0 - 384.0 - 8.0);
    }

    #[test]
    fn contains_is_a_padded_hit_test() {
        let rect = RectF {
            x: 10.0,
            y: 10.0,
            width: 40.0,
            height: 20.0,
        };
        assert!(contains(rect, 10.0, 10.0, 0.0));
        assert!(!contains(rect, 9.0, 10.0, 0.0));
        assert!(contains(rect, 6.0, 10.0, 4.0));
    }

    #[test]
    fn reserve_height_counts_the_pill_gap_deck_and_peek_or_bar() {
        let base = reserve_height(38.0, 4.0, 64.0, 7.0, 3.0, 0.0);
        assert_eq!(base, 38.0 + 4.0 + 64.0 + 21.0);
        assert_eq!(
            reserve_height(38.0, 4.0, 64.0, 7.0, 3.0, 36.0),
            38.0 + 4.0 + 64.0 + 40.0
        );
        assert_eq!(reserve_height(38.0, 4.0, 64.0, 7.0, 3.0, 10.0), base);
        assert_eq!(reply_bar_edge(Side::Below), Side::Below);
        assert_eq!(reply_bar_edge(Side::Above), Side::Above);
    }

    #[test]
    fn chips_flip_to_the_side_with_room() {
        assert_eq!(
            chip_side(768.0, 384.0, 1920.0, CHIP, MARGIN),
            ChipSide::Right
        );
        assert_eq!(
            chip_side(1920.0 - 384.0 - 8.0, 384.0, 1920.0, CHIP, MARGIN),
            ChipSide::Left
        );
        assert_eq!(chip_side(8.0, 384.0, 1920.0, CHIP, MARGIN), ChipSide::Right);
        let fits = 1920.0 - 8.0 - CHIP - 384.0;
        assert_eq!(
            chip_side(fits, 384.0, 1920.0, CHIP, MARGIN),
            ChipSide::Right
        );
        assert_eq!(
            chip_side(fits + 1.0, 384.0, 1920.0, CHIP, MARGIN),
            ChipSide::Left
        );
        assert_eq!(CHIP, 24.0 + GAP_CHIP);
    }

    fn pill_left(centre: f32, width: f32) -> f32 {
        let pet = PetBox {
            l: centre - 30.0,
            r: centre + 30.0,
            t: 900.0,
            b: 1030.0,
        };
        let p = place(
            pet,
            1920.0,
            1040.0,
            width,
            if width == 118.0 { 38.0 } else { 127.0 },
            127.0,
            GAP,
            MARGIN,
        );
        p.left + (width - 118.0) / 2.0 + pill_shift(pet, 1920.0, p.left, width, 118.0, MARGIN)
    }

    #[test]
    fn the_pill_does_not_move_when_the_deck_widens() {
        for centre in [60.0, 140.0, 300.0, 900.0, 1780.0, 1860.0] {
            assert_eq!(
                pill_left(centre, 118.0),
                pill_left(centre, 384.0),
                "cx {centre}"
            );
        }
        let pet = PetBox {
            l: 870.0,
            r: 930.0,
            t: 900.0,
            b: 1030.0,
        };
        let p = place(pet, 1920.0, 1040.0, 118.0, 38.0, 127.0, GAP, MARGIN);
        assert_eq!(pill_shift(pet, 1920.0, p.left, 118.0, 118.0, MARGIN), 0.0);
        assert_eq!(pill_left(60.0, 118.0), 8.0);
    }

    #[test]
    fn holds_the_pet_only_while_the_user_is_on_it() {
        for state in [ShellState::Idle, ShellState::Hovered, ShellState::Expanded] {
            assert!(!holds_pet(state, false, false, false, false), "{state:?}");
        }
        assert!(holds_pet(ShellState::Expanded, true, false, false, false));
        assert!(holds_pet(ShellState::Expanded, false, true, false, false));
        assert!(holds_pet(ShellState::Hovered, true, false, false, false));
        assert!(!holds_pet(ShellState::Idle, true, true, false, false));
        assert!(holds_pet(ShellState::Expanded, false, false, false, true));
        assert!(holds_pet(ShellState::Idle, false, false, true, false));
    }

    #[test]
    fn menu_order_icons_and_toggles() {
        let rows = menu_items(false, true, 0);
        assert_eq!(
            rows.iter()
                .filter(|r| !r.sep)
                .map(|r| r.id.as_deref().unwrap())
                .collect::<Vec<_>>(),
            [
                "open-app",
                "mark-all-read",
                "pet",
                "follow",
                "gravity",
                "pet-menu",
                "settings",
                "quit"
            ]
        );
        assert_eq!(rows.iter().filter(|r| r.sep).count(), 3);
        for row in &rows {
            if row.sep {
                assert!(row.id.is_none() && row.icon.is_none());
            } else {
                assert!(row.label.as_ref().is_some_and(|l| !l.is_empty()));
                assert!(row.icon.as_ref().is_some_and(|i| !i.is_empty()));
            }
        }
        let follow = rows
            .iter()
            .find(|r| r.id.as_deref() == Some("follow"))
            .unwrap();
        assert_eq!(
            (
                follow.label.as_deref(),
                follow.icon.as_deref(),
                follow.checked
            ),
            (Some("Resume following"), Some("play"), false)
        );
        let follow = menu_items(true, true, 0)
            .into_iter()
            .find(|r| r.id.as_deref() == Some("follow"))
            .unwrap();
        assert_eq!(
            (
                follow.label.as_deref(),
                follow.icon.as_deref(),
                follow.checked
            ),
            (Some("Pause following"), Some("pause"), true)
        );
        let gravity = menu_items(false, true, 0)
            .into_iter()
            .find(|r| r.id.as_deref() == Some("gravity"))
            .unwrap();
        assert_eq!(
            (
                gravity.label.as_deref(),
                gravity.icon.as_deref(),
                gravity.checked
            ),
            (Some("Turn gravity off"), Some("arrow-down"), true)
        );
    }

    #[test]
    fn pause_following_disappears_without_gravity_and_never_leaves_two_separators() {
        let ids = |gravity| {
            menu_items(false, gravity, 0)
                .into_iter()
                .filter(|r| !r.sep)
                .map(|r| r.id.unwrap())
                .collect::<Vec<_>>()
        };
        assert!(ids(true).contains(&"follow".to_owned()));
        assert!(!ids(false).contains(&"follow".to_owned()));
        assert!(ids(false).contains(&"gravity".to_owned()));
        for gravity in [true, false] {
            let rows = menu_items(false, gravity, 0);
            for (i, row) in rows.iter().enumerate() {
                if row.sep && i > 0 {
                    assert!(!rows[i - 1].sep, "double separator, gravity {gravity}");
                }
            }
        }
    }

    #[test]
    fn mark_all_read_shows_the_unread_hint() {
        assert!(
            menu_items(false, true, 0)
                .into_iter()
                .find(|r| r.id.as_deref() == Some("mark-all-read"))
                .unwrap()
                .hint
                .is_none()
        );
        assert_eq!(
            menu_items(false, true, 4)
                .into_iter()
                .find(|r| r.id.as_deref() == Some("mark-all-read"))
                .unwrap()
                .hint
                .as_deref(),
            Some("4")
        );
        assert_eq!(
            menu_items(false, true, 150)
                .into_iter()
                .find(|r| r.id.as_deref() == Some("mark-all-read"))
                .unwrap()
                .hint
                .as_deref(),
            Some("99+")
        );
    }

    #[test]
    fn the_switch_pet_submenu_ticks_the_current_pet() {
        let pets = vec![
            PetChoice {
                key: Some("boba".into()),
                name: "Boba".into(),
            },
            PetChoice {
                key: Some("mochi".into()),
                name: "Mochi".into(),
            },
        ];
        let rows = pet_items(&pets, Some("mochi"));
        let shown: Vec<(&str, &str, bool)> = rows
            .iter()
            .map(|r| {
                (
                    r.id.as_deref().unwrap(),
                    r.label.as_deref().unwrap(),
                    r.checked,
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("pet:builtin", "Pip (built-in)", false),
                ("pet:boba", "Boba", false),
                ("pet:mochi", "Mochi", true)
            ]
        );
        assert!(pet_items(&[], None)[0].checked);
        assert_eq!(rows[0].pet_key, None);
        assert_eq!(rows[1].pet_key.as_deref(), Some("boba"));
    }

    #[test]
    fn menu_rows_act_on_their_own_id() {
        let rows = pet_items(
            &[PetChoice {
                key: Some("boba".into()),
                name: "Boba".into(),
            }],
            None,
        );
        assert_eq!(
            menu_action(&rows[1]),
            Some(MenuAction {
                id: "pet:boba".into(),
                pet_key: Some("boba".into())
            })
        );
        assert_eq!(menu_action(&rows[0]).unwrap().pet_key, None);
        assert_eq!(
            menu_action(&menu_items(false, true, 0)[3]),
            Some(MenuAction {
                id: "pet".into(),
                pet_key: None
            })
        );
        assert!(menu_action(&MenuRow::separator()).is_none());
        assert!(menu_action(&MenuRow::default()).is_none());
    }

    #[test]
    fn menu_keys_wrap_and_home_and_end_jump() {
        assert_eq!(menu_move(0, "ArrowDown", 7), 1);
        assert_eq!(menu_move(6, "ArrowDown", 7), 0);
        assert_eq!(menu_move(0, "ArrowUp", 7), 6);
        assert_eq!(menu_move(3, "Home", 7), 0);
        assert_eq!(menu_move(3, "End", 7), 6);
        assert_eq!(menu_move(3, "Enter", 7), 3);
        assert_eq!(menu_move(-1, "ArrowDown", 7), 1);
        assert_eq!(menu_move(0, "ArrowDown", 0), 0);
        assert_eq!(menu_move(9, "ArrowUp", 7), 6);
    }

    #[test]
    fn opening_focuses_the_first_item_or_the_one_came_from() {
        let rows = menu_items(false, true, 0);
        assert_eq!(
            rows[first_row(&rows, None).unwrap()].id.as_deref(),
            Some("open-app")
        );
        assert_eq!(
            rows[first_row(&rows, Some("pet-menu")).unwrap()]
                .id
                .as_deref(),
            Some("pet-menu")
        );
        assert_eq!(first_row(&pet_items(&[], None), None), Some(0));
        assert_eq!(
            rows[first_row(&rows, Some("gone")).unwrap()].id.as_deref(),
            Some("open-app")
        );
    }

    #[test]
    fn the_spinner_resumes_inside_one_turn() {
        assert_eq!(spin_delay(0.0), "-0ms");
        assert_eq!(spin_delay(250.0), "-250ms");
        assert_eq!(spin_delay(999.0), "-999ms");
        assert_eq!(spin_delay(1000.0), "-0ms");
        assert_eq!(spin_delay(1234.0), "-234ms");
        assert_eq!(spin_delay(5400.9), "-400ms");
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(spin_delay(bad).starts_with('-'));
        }
        assert_eq!(spin_delay(-250.0), "-750ms");
    }

    #[test]
    fn the_spinner_angle_turns_once_a_second() {
        use std::f32::consts::{FRAC_PI_2, TAU};

        assert_eq!(spin_radians(0), 0.0);
        assert!((spin_radians(250) - FRAC_PI_2).abs() < 1e-6);
        assert!((spin_radians(999) - 0.999 * TAU).abs() < 1e-4);
        assert_eq!(spin_radians(1000), 0.0);
        assert!((spin_radians(1234) - 0.234 * TAU).abs() < 1e-4);
        // A clock far past one turn keeps the same angle, never a growing one.
        assert!((spin_radians(u64::MAX) - spin_radians(u64::MAX % 1000)).abs() < 1e-6);
    }

    #[test]
    fn update_states_move_through_the_cycle() {
        let mut state = UpdateState::initial();
        assert_eq!(state.kind(), "idle");
        state = UpdateState::checking();
        assert_eq!(state.kind(), "checking");
        state = UpdateState::available("v0.7.0", &json!("Fixed things."));
        assert_eq!(
            (state.kind(), state.version(), state.notes()),
            ("available", "0.7.0", "Fixed things.")
        );
        state = UpdateState::downloading(&state);
        assert_eq!(
            (state.kind(), state.percent(), state.version()),
            ("downloading", Some(0), "0.7.0")
        );
        state = UpdateState::progress(&state, Some(42.4));
        assert_eq!((state.kind(), state.percent()), ("downloading", Some(42)));
        state = UpdateState::downloaded(&state, "0.7.0");
        assert_eq!((state.kind(), state.version()), ("downloaded", "0.7.0"));
    }

    #[test]
    fn no_update_and_failures_are_one_plain_line() {
        assert_eq!(UpdateState::none().kind(), "none");
        let checking = UpdateState::checking();
        let failed = UpdateState::failed(
            &checking,
            "net::ERR_INTERNET_DISCONNECTED\n    at somewhere.js:1:1",
        );
        assert_eq!(
            (failed.kind(), failed.message()),
            ("error", "net::ERR_INTERNET_DISCONNECTED")
        );
        assert_eq!(
            UpdateState::failed(&failed, "net::ERR_INTERNET_DISCONNECTED"),
            failed
        );
        assert_eq!(
            UpdateState::failed(&checking, &"x".repeat(500))
                .message()
                .chars()
                .count(),
            MAX_ERROR
        );
        assert_eq!(
            UpdateState::failed(&checking, "").message(),
            "Could not check for updates."
        );
    }

    #[test]
    fn progress_moves_only_a_running_download() {
        let available = UpdateState::available("1.0.0", &json!(null));
        assert_eq!(
            UpdateState::progress(&available, Some(10.0)).kind(),
            "available"
        );
        let downloading = UpdateState::downloading(&available);
        let a = UpdateState::progress(&downloading, Some(10.0));
        assert_eq!(a.percent(), Some(10));
        assert_eq!(UpdateState::progress(&a, Some(10.2)), a);
        assert_eq!(UpdateState::progress(&a, Some(900.0)).percent(), Some(100));
        assert_eq!(UpdateState::progress(&a, Some(-5.0)).percent(), Some(0));
        assert_eq!(UpdateState::progress(&a, None).percent(), Some(10));
    }

    #[test]
    fn release_notes_are_plain_text_never_markup() {
        let html = "<h3>What's new</h3><ul><li>Faster <b>cards</b></li><li>Fixed <a href=\"https://x.test\">the tray</a></li></ul><script>alert(1)</script><p>A &amp; B</p>";
        let text = notes_text(&json!(html));
        assert!(!text.contains('<') && !text.contains('>'), "{text}");
        assert!(text.contains("Faster cards"));
        assert!(text.contains("Fixed the tray"));
        assert!(text.contains("A & B"));
        assert!(!text.contains("alert(1)"));
        assert_eq!(
            notes_text(&json!([
                { "version": "0.7.0", "note": "One" },
                { "version": "0.6.0", "note": "<p>Two</p>" }
            ])),
            "One\n\nTwo"
        );
        assert_eq!(notes_text(&json!(null)), "");
        assert_eq!(
            notes_text(&json!("İİ <script>bad</script>ok")),
            "İİ ok",
            "non-ASCII text must not shift tag offsets"
        );
        assert_eq!(
            notes_text(&json!("x".repeat(5000))).chars().count(),
            MAX_NOTES
        );
        assert_eq!(
            UpdateState::available("1.0.0", &json!("<img src=x onerror=alert(1)>hi")).notes(),
            "hi"
        );
    }

    #[test]
    fn release_notes_blocks_keep_headings_items_and_nesting() {
        let html = "<p>Summary</p><h2>Fixes</h2><ul><li><strong>The mouse cursor no longer stutters.</strong><ul><li>one</li><li>two</li></ul></li></ul>";
        let blocks = note_blocks(&json!(html));
        assert_eq!(blocks[0].kind, NoteKind::Paragraph);
        assert_eq!((blocks[1].kind, blocks[1].level), (NoteKind::Heading, 2));
        assert_eq!(blocks[1].runs[0].text, "Fixes");
        assert_eq!((blocks[2].kind, blocks[2].depth), (NoteKind::Item, 0));
        assert!(blocks[2].runs[0].bold);
        assert_eq!(
            blocks[3..5]
                .iter()
                .map(|b| (b.kind, b.depth))
                .collect::<Vec<_>>(),
            [(NoteKind::Item, 1), (NoteKind::Item, 1)]
        );
        for block in &blocks {
            assert!(!block.runs.is_empty());
            for run in &block.runs {
                assert!(!run.text.is_empty() && !run.text.contains('\n'));
            }
        }
        assert_eq!(blocks[1].runs[0].text, "Fixes");
    }

    #[test]
    fn note_markup_is_text_only_and_never_followed() {
        for (html, expected) in [
            ("<img src=x onerror=alert(1)>", Vec::<&str>::new()),
            ("<script>alert(1)</script>", vec![]),
            ("<a href=\"javascript:alert(1)\">x</a>", vec!["x"]),
            (
                "<p>a</p><script type=\"text/javascript\">alert(1)</script><style>p{}</style><p>b</p>",
                vec!["a", "b"],
            ),
        ] {
            let blocks = note_blocks(&json!(html));
            assert_eq!(
                blocks
                    .iter()
                    .map(|b| b
                        .runs
                        .iter()
                        .map(|r| r.text.as_str())
                        .collect::<Vec<_>>()
                        .join(" "))
                    .collect::<Vec<_>>(),
                expected,
                "{html}"
            );
            let flat = serde_json::to_string(&blocks).unwrap();
            for bad in ["script", "onerror", "javascript", "style", "href"] {
                assert!(!flat.to_lowercase().contains(bad), "{flat}");
            }
        }
    }

    #[test]
    fn the_array_form_heads_each_release_and_the_text_is_capped() {
        let blocks = note_blocks(&json!([
            { "version": "0.7.0", "note": "<p>One</p>" },
            { "version": "v0.6.0", "note": "<h2>T</h2><ul><li>Two</li></ul>" }
        ]));
        assert_eq!(
            blocks
                .iter()
                .filter(|b| b.kind == NoteKind::Heading)
                .map(|b| b.runs[0].text.as_str())
                .collect::<Vec<_>>(),
            ["Version 0.7.0", "Version 0.6.0", "T"]
        );
        assert_eq!(blocks[0].level, 2);
        let long = note_blocks(&json!(format!(
            "<p>{} </p><p>After</p>",
            "word ".repeat(2000)
        )));
        let total: usize = long
            .iter()
            .map(|b| b.runs.iter().map(|r| r.text.chars().count()).sum::<usize>())
            .sum();
        assert!(total <= MAX_NOTES, "{total}");
        let last = long.last().unwrap().runs.last().unwrap();
        assert!(last.text.ends_with('…'));
        assert!(!serde_json::to_string(&long).unwrap().contains("After"));
        assert!(note_blocks(&json!(null)).is_empty());
        assert!(note_blocks(&json!("")).is_empty());
        assert!(note_blocks(&json!("   ")).is_empty());
        assert!(note_blocks(&json!([])).is_empty());
    }

    #[test]
    fn states_carry_the_blocks_next_to_the_text() {
        let available =
            UpdateState::available("0.7.0", &json!("<h2>Fixes</h2><ul><li>One</li></ul>"));
        assert_eq!(available.notes(), "Fixes\n- One");
        assert_eq!(
            available
                .blocks()
                .iter()
                .map(|b| b.kind)
                .collect::<Vec<_>>(),
            [NoteKind::Heading, NoteKind::Item]
        );
        let downloading = UpdateState::downloading(&available);
        assert_eq!(downloading.blocks(), available.blocks());
        assert_eq!(available.about(true, "").notes, available.notes());
        assert_eq!(
            available.about(true, "").blocks.as_slice(),
            available.blocks()
        );
        assert!(
            UpdateState::initial()
                .about(false, "Updates are off.")
                .blocks
                .is_empty()
        );
    }

    #[test]
    fn the_tray_item_per_state() {
        assert!(UpdateState::initial().tray().is_none());
        assert!(UpdateState::checking().tray().is_none());
        assert!(UpdateState::none().tray().is_none());
        assert_eq!(
            UpdateState::available("0.7.0", &json!(null)).tray(),
            Some(TrayItem {
                label: "Update to v0.7.0…".into(),
                enabled: true,
                action: Some(TrayAction::Download)
            })
        );
        let downloading = UpdateState::downloading(&UpdateState::available("0.7.0", &json!(null)));
        assert_eq!(
            downloading.tray(),
            Some(TrayItem {
                label: "Downloading update… 0%".into(),
                enabled: false,
                action: None
            })
        );
        let ready = UpdateState::downloaded(&downloading, "0.7.0");
        assert_eq!(
            ready.tray(),
            Some(TrayItem {
                label: "Restart to update".into(),
                enabled: true,
                action: Some(TrayAction::Restart)
            })
        );
    }

    #[test]
    fn the_about_text_and_its_one_button_per_state() {
        let idle = UpdateState::initial().about(true, "");
        assert_eq!((idle.message.as_str(), idle.can_check), ("", true));
        assert_eq!(
            UpdateState::checking().about(true, "").message,
            "Checking for updates…"
        );
        let available = UpdateState::available("0.7.0", &json!("<b>Notes</b>")).about(true, "");
        assert_eq!(available.message, "Version 0.7.0 is available.");
        assert_eq!(available.notes, "Notes");
        assert_eq!(
            available.primary,
            Some(Primary {
                action: TrayAction::Download,
                label: "Update"
            })
        );
        assert!(!available.can_check);
        let downloading = UpdateState::progress(
            &UpdateState::downloading(&UpdateState::available("0.7.0", &json!(null))),
            Some(33.0),
        );
        let view = downloading.about(true, "");
        assert_eq!(
            (view.kind.as_str(), view.percent, view.message.as_str()),
            ("downloading", Some(33), "Downloading version 0.7.0… 33%")
        );
        let ready = UpdateState::downloaded(&downloading, "").about(true, "");
        assert_eq!(
            ready.message,
            "Version 0.7.0 will install the next time t3-pet quits."
        );
        assert_eq!(
            ready.primary,
            Some(Primary {
                action: TrayAction::Restart,
                label: "Restart now"
            })
        );
        let none = UpdateState::none().about(true, "");
        assert_eq!(
            (none.message.as_str(), none.can_check),
            ("You're up to date.", true)
        );
        let error = UpdateState::failed(&UpdateState::checking(), "offline").about(true, "");
        assert_eq!(
            (error.message.as_str(), error.tone.as_str(), error.can_check),
            ("offline", "error", true)
        );
        let off = UpdateState::initial().about(false, "Updates are off.");
        assert_eq!(
            (off.message.as_str(), off.can_check, off.primary),
            ("Updates are off.", false, None)
        );
        assert_eq!(
            UpdateState::initial()
                .about(false, "Updates only run in an installed build.")
                .message,
            "Updates only run in an installed build."
        );
    }

    #[test]
    fn which_runs_may_check() {
        assert!(should_check(true, false));
        assert!(!should_check(false, false));
        assert!(!should_check(true, true));
    }
}
