//! Completed-thread cards: one per thread (its latest finished turn), newest first, and which are
//! read or dismissed. Marks are saved in `cards.json`, so a restart does not bring dismissed cards
//! back; marks older than 25 hours are dropped when the file is written.
//!
//! Snoozed threads (#111). A thread that is asleep has its card taken out of the list (`hide`); a
//! wake brings its latest card back, unread and at the front, with a "Woke" chip (`wake`). Opening
//! or dismissing the card clears the chip, and so does a visit to the thread in T3 Code
//! (`mark_visited`). Opening or dismissing a woken card is saved too (`wokeSeen`, `wokeGone`: run
//! id -> wake time), so the start-up replay of that same wake does not bring the chip or a
//! dismissed card back. Those two kinds are kept for 30 days; the turn marks for 25 hours.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

/// Cards held; the oldest drop off when a new one arrives.
pub const CAP: usize = 20;
/// A little over the 24 hours the status source replays.
pub const KEEP_MS: u64 = 25 * 60 * 60 * 1000;
/// A wake is replayed at every start-up until the thread is visited in T3 Code, however old it is,
/// so its marks are kept for longer than the turn marks.
pub const WOKE_KEEP_MS: u64 = 30 * 24 * 60 * 60 * 1000;
pub const MAX_MARKS: usize = 1000;
pub const MAX_BYTES: u64 = 256 * 1024;

/// `completed` or `failed`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RunOutcome {
    #[default]
    Completed,
    Failed,
}

impl RunOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            RunOutcome::Completed => "completed",
            RunOutcome::Failed => "failed",
        }
    }
}

/// A finished run from the status source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletedRun {
    pub run_id: String,
    pub thread_id: String,
    pub title: String,
    pub status: RunOutcome,
    pub completed_at_ms: u64,
    pub snippet: String,
}

impl CompletedRun {
    pub fn new(
        run_id: impl Into<String>,
        thread_id: impl Into<String>,
        title: impl Into<String>,
        status: RunOutcome,
        completed_at_ms: u64,
        snippet: impl Into<String>,
    ) -> Self {
        Self {
            run_id: run_id.into(),
            thread_id: thread_id.into(),
            title: title.into(),
            status,
            completed_at_ms,
            snippet: snippet.into(),
        }
    }
}

/// A card held by the store. `woke_at_ms` is set while a wake is still waiting to be acknowledged
/// (opened, dismissed or seen in T3 Code); the "Woke" chip is drawn from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub run_id: String,
    pub thread_id: String,
    pub title: String,
    pub status: RunOutcome,
    pub completed_at_ms: u64,
    pub snippet: String,
    pub woke_at_ms: Option<u64>,
}

/// What the renderer gets: no thread ids (opening goes back through the main process).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardView {
    pub id: String,
    pub title: String,
    pub status: RunOutcome,
    pub completed_at: u64,
    pub snippet: String,
    pub read: bool,
    /// When the card woke, or `None`: the renderer draws its "Woke" chip from it.
    pub woke_at: Option<u64>,
}

/// An id the file may hold: letters, digits, underscore, dot, colon, dash, up to 200 characters.
pub fn is_valid_id(value: &str) -> bool {
    let len = value.chars().count();
    (1..=200).contains(&len)
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-'))
}

fn is_time(value: &Value) -> Option<u64> {
    let at = value.as_f64()?;
    if at.is_finite() && at > 0.0 {
        Some(at as u64)
    } else {
        None
    }
}

type Marks = BTreeMap<String, u64>;

/// The four mark kinds: the turn marks and the two wake marks, with how long each is kept.
const KINDS: [(&str, u64); 4] = [
    ("read", KEEP_MS),
    ("dismissed", KEEP_MS),
    ("wokeSeen", WOKE_KEEP_MS),
    ("wokeGone", WOKE_KEEP_MS),
];

/// Every mark kind, read from the file. `None` for a kind the file does not hold.
#[derive(Default)]
struct AllMarks {
    read: Marks,
    dismissed: Marks,
    woke_seen: Marks,
    woke_gone: Marks,
    /// Keys under the four kinds' names that are not a valid id and time are dropped; anything
    /// else in the file (a key a newer or older build wrote) is kept as it came.
    unknown: Map<String, Value>,
}

fn read_marks_from(file: &Path) -> AllMarks {
    let mut all = AllMarks::default();
    let Ok(metadata) = std::fs::metadata(file) else {
        return all;
    };
    if metadata.len() > MAX_BYTES {
        return all;
    }
    let Ok(text) = std::fs::read_to_string(file) else {
        return all;
    };
    let Ok(Value::Object(raw)) = serde_json::from_str::<Value>(&text) else {
        return all;
    };
    for (kind, value) in raw {
        let known = matches!(
            kind.as_str(),
            "read" | "dismissed" | "wokeSeen" | "wokeGone"
        );
        if known {
            let Value::Object(map) = value else {
                continue;
            };
            let target = match kind.as_str() {
                "read" => &mut all.read,
                "dismissed" => &mut all.dismissed,
                "wokeSeen" => &mut all.woke_seen,
                _ => &mut all.woke_gone,
            };
            for (id, at) in map {
                if is_valid_id(&id)
                    && let Some(at) = is_time(&at)
                {
                    target.insert(id, at);
                }
            }
        } else {
            all.unknown.insert(kind, value);
        }
    }
    all
}

fn write_marks(file: &Path, marks: &mut AllMarks, now: u64) -> bool {
    let prune = |kind_marks: &mut Marks, keep: u64| {
        let mut recent: Vec<(String, u64)> = kind_marks
            .iter()
            .filter(|(_, at)| now.saturating_sub(**at) <= keep)
            .map(|(id, at)| (id.clone(), *at))
            .collect();
        recent.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
        recent.truncate(MAX_MARKS);
        kind_marks.clear();
        kind_marks.extend(recent.iter().cloned());
        let mut map = Map::new();
        for (id, at) in recent {
            map.insert(id, Value::from(at));
        }
        Value::Object(map)
    };
    let mut out = marks.unknown.clone();
    for (kind, keep) in KINDS {
        let target = match kind {
            "read" => &mut marks.read,
            "dismissed" => &mut marks.dismissed,
            "wokeSeen" => &mut marks.woke_seen,
            _ => &mut marks.woke_gone,
        };
        out.insert(kind.to_owned(), prune(target, keep));
    }
    let out = Value::Object(out);
    let mut tmp = file.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, out.to_string()).is_ok() && std::fs::rename(&tmp, file).is_ok()
}

/// The card store. `now` is injectable so tests do not depend on the wall clock.
pub struct CardStore {
    file: Option<PathBuf>,
    cap: usize,
    now: Box<dyn FnMut() -> u64 + Send>,
    read: Marks,
    dismissed: Marks,
    /// Run id -> wake time, for a wake already acknowledged by opening or dismissing its card.
    woke_seen: Marks,
    /// Run id -> wake time, for a wake whose card was dismissed.
    woke_gone: Marks,
    unknown: Map<String, Value>,
    cards: Vec<Card>,
    /// Newest turn seen per thread key, dismissed ones included.
    latest: BTreeMap<String, u64>,
    /// Thread keys that woke while snoozed, so a later run there is not news.
    awake: BTreeSet<String>,
}

impl CardStore {
    /// An in-memory store using the wall clock.
    pub fn new() -> Self {
        Self::with_clock(None, CAP, || {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0)
        })
    }

    /// An in-memory store with a fixed or caller-owned clock.
    pub fn with_clock(
        file: Option<PathBuf>,
        cap: usize,
        now: impl FnMut() -> u64 + Send + 'static,
    ) -> Self {
        let marks = match &file {
            Some(path) => read_marks_from(path),
            None => AllMarks::default(),
        };
        Self {
            file,
            cap,
            now: Box::new(now),
            read: marks.read,
            dismissed: marks.dismissed,
            woke_seen: marks.woke_seen,
            woke_gone: marks.woke_gone,
            unknown: marks.unknown,
            cards: Vec::new(),
            latest: BTreeMap::new(),
            awake: BTreeSet::new(),
        }
    }

    fn save(&mut self) -> bool {
        let Some(file) = self.file.clone() else {
            return true;
        };
        let now = (self.now)();
        let mut marks = AllMarks {
            read: std::mem::take(&mut self.read),
            dismissed: std::mem::take(&mut self.dismissed),
            woke_seen: std::mem::take(&mut self.woke_seen),
            woke_gone: std::mem::take(&mut self.woke_gone),
            unknown: std::mem::take(&mut self.unknown),
        };
        let saved = write_marks(&file, &mut marks, now);
        self.read = marks.read;
        self.dismissed = marks.dismissed;
        self.woke_seen = marks.woke_seen;
        self.woke_gone = marks.woke_gone;
        self.unknown = marks.unknown;
        saved
    }

    fn key_of(card: &CompletedRun) -> String {
        if card.thread_id.is_empty() {
            format!("run:{}", card.run_id)
        } else {
            card.thread_id.clone()
        }
    }

    fn key_of_card(card: &Card) -> String {
        if card.thread_id.is_empty() {
            format!("run:{}", card.run_id)
        } else {
            card.thread_id.clone()
        }
    }

    /// The finished run as the store keeps it, with its title filled in.
    fn card_of(run: &CompletedRun) -> Card {
        Card {
            run_id: run.run_id.clone(),
            thread_id: run.thread_id.clone(),
            title: if run.title.is_empty() {
                "Untitled thread".to_owned()
            } else {
                run.title.clone()
            },
            status: if run.status == RunOutcome::Failed {
                RunOutcome::Failed
            } else {
                RunOutcome::Completed
            },
            completed_at_ms: run.completed_at_ms,
            snippet: run.snippet.clone(),
            woke_at_ms: None,
        }
    }

    /// A woken card is news: it sorts by its wake too, so it comes to the front even though its
    /// turn finished earlier.
    fn sort_at(card: &Card) -> u64 {
        match card.woke_at_ms {
            Some(woke_at) if woke_at > card.completed_at_ms => woke_at,
            _ => card.completed_at_ms,
        }
    }

    /// A woken card's read and dismissed marks are dated by its wake, so a turn older than the
    /// replay window does not lose them at the next write.
    fn mark_at(card: &Card) -> u64 {
        Self::sort_at(card)
    }

    /// Opening or dismissing a woken card answers that wake for good: saved, so its replay at the
    /// next start-up stays quiet.
    fn ack_wake(&mut self, card: &Card, gone: bool) {
        let Some(at) = card.woke_at_ms else {
            return;
        };
        self.woke_seen.insert(card.run_id.clone(), at);
        if gone {
            self.woke_gone.insert(card.run_id.clone(), at);
        }
    }

    fn clear_chip(&mut self, run_id: &str) {
        if let Some(card) = self.cards.iter_mut().find(|card| card.run_id == run_id) {
            card.woke_at_ms = None;
        }
    }

    /// A finished run. A newer turn on a thread replaces that thread's card (and is unread again).
    /// Returns true if the list changed.
    pub fn add(&mut self, run: &CompletedRun) -> bool {
        if !is_valid_id(&run.run_id) || run.completed_at_ms == 0 {
            return false;
        }
        let key = Self::key_of(run);
        if self.cards.iter().any(|card| card.run_id == run.run_id) {
            return false;
        }
        if let Some(seen) = self.latest.get(&key)
            && run.completed_at_ms <= *seen
        {
            return false; // an older turn
        }
        // A new turn on a thread that woke earlier ends that wake: its old card (with the chip) is
        // replaced by the fresh one below.
        if self.awake.remove(&key) {
            let stale: Vec<String> = self
                .cards
                .iter()
                .filter(|card| Self::key_of_card(card) == key)
                .map(|card| card.run_id.clone())
                .collect();
            for run_id in stale {
                self.clear_chip(&run_id);
            }
        }
        self.latest.insert(key.clone(), run.completed_at_ms);
        let before = self.cards.len();
        self.cards.retain(|card| Self::key_of_card(card) != key);
        let replaced = self.cards.len() != before;
        if self.dismissed.contains_key(&run.run_id) {
            return replaced;
        }
        self.cards.push(Self::card_of(run));
        self.cards
            .sort_by_key(|card| std::cmp::Reverse(Self::sort_at(card)));
        self.cards.truncate(self.cap);
        self.cards.iter().any(|card| card.run_id == run.run_id) || replaced
    }

    /// A thread went to sleep (#111): its card comes out of the list. Returns true if it changed.
    pub fn hide(&mut self, thread_id: &str) -> bool {
        if thread_id.is_empty() {
            return false;
        }
        let before = self.cards.len();
        self.cards
            .retain(|card| Self::key_of_card(card) != thread_id);
        self.cards.len() != before
    }

    /// A thread woke (#111). Its latest card comes back at the front and unread, with its chip,
    /// even if it was dismissed before; `seen` (T3 Code was visited after the wake) brings it back
    /// with no chip and its marks intact, or leaves it dismissed. `run` is the wake's thread as a
    /// card; without one there is no card to bring back (the wake shows as the live card instead).
    /// Returns true if the list changed.
    pub fn wake(
        &mut self,
        thread_id: &str,
        run: &CompletedRun,
        woke_at_ms: u64,
        seen: bool,
    ) -> bool {
        if thread_id.is_empty()
            || !is_valid_id(&run.run_id)
            || run.completed_at_ms == 0
            || woke_at_ms == 0
        {
            return false;
        }
        // This wake was already opened or dismissed in the pet (maybe before a restart).
        if self
            .woke_gone
            .get(&run.run_id)
            .is_some_and(|at| *at >= woke_at_ms)
        {
            return false;
        }
        let mut seen = seen;
        if self
            .woke_seen
            .get(&run.run_id)
            .is_some_and(|at| *at >= woke_at_ms)
        {
            seen = true;
            self.read.entry(run.run_id.clone()).or_insert(woke_at_ms);
        }
        if seen && self.dismissed.contains_key(&run.run_id) {
            return false;
        }
        let key = thread_id.to_owned();
        self.awake.insert(key.clone());
        let known = self.latest.get(&key).copied();
        if known.is_none_or(|known| run.completed_at_ms >= known) {
            self.latest.insert(key.clone(), run.completed_at_ms);
        }
        let rest: Vec<Card> = self
            .cards
            .iter()
            .filter(|card| Self::key_of_card(card) != key)
            .cloned()
            .collect();
        if !seen {
            self.read.remove(&run.run_id);
            self.dismissed.remove(&run.run_id);
        }
        let mut base = Self::card_of(run);
        base.thread_id = key;
        base.woke_at_ms = (!seen).then_some(woke_at_ms);
        let mut cards = rest;
        cards.push(base);
        cards.sort_by_key(|card| std::cmp::Reverse(Self::sort_at(card)));
        cards.truncate(self.cap);
        self.cards = cards;
        true
    }

    /// The thread was visited in T3 Code at `at` (#111): its card, if woken at or before that
    /// visit, is no longer news, so its chip goes. Other threads' chips are untouched. Returns true
    /// if a chip was cleared.
    pub fn mark_visited(&mut self, thread_id: &str, at: u64) -> bool {
        if thread_id.is_empty() {
            return false;
        }
        let mut changed = false;
        for card in &mut self.cards {
            if Self::key_of_card(card) != thread_id {
                continue;
            }
            if card.woke_at_ms.is_some_and(|woke_at| woke_at <= at) {
                card.woke_at_ms = None;
                changed = true;
            }
        }
        changed
    }

    pub fn get(&self, run_id: &str) -> Option<&Card> {
        self.cards.iter().find(|card| card.run_id == run_id)
    }

    pub fn cards(&self) -> &[Card] {
        &self.cards
    }

    /// Opening a card marks it read, which clears its Woke chip too (#111).
    pub fn mark_read(&mut self, run_id: &str) -> bool {
        let Some(card) = self.get(run_id).cloned() else {
            return false;
        };
        if self.read.contains_key(run_id) {
            return false;
        }
        let at = Self::mark_at(&card);
        self.read.insert(run_id.to_owned(), at);
        self.ack_wake(&card, false);
        self.clear_chip(run_id);
        self.save();
        true
    }

    pub fn mark_all_read(&mut self) -> bool {
        let mut changed = false;
        let cards = self.cards.clone();
        for card in &cards {
            if !self.read.contains_key(&card.run_id) {
                self.read.insert(card.run_id.clone(), Self::mark_at(card));
                changed = true;
            }
            if card.woke_at_ms.is_some() {
                self.ack_wake(card, false);
                self.clear_chip(&card.run_id);
                changed = true;
            }
        }
        if changed {
            self.save();
        }
        changed
    }

    pub fn dismiss(&mut self, run_id: &str) -> bool {
        let Some(card) = self.get(run_id).cloned() else {
            return false;
        };
        self.cards.retain(|c| c.run_id != card.run_id);
        self.dismissed
            .insert(run_id.to_owned(), Self::mark_at(&card));
        self.ack_wake(&card, true);
        self.save();
        true
    }

    pub fn unread_count(&self) -> usize {
        self.cards
            .iter()
            .filter(|card| !self.read.contains_key(&card.run_id))
            .count()
    }

    pub fn view(&self) -> Vec<CardView> {
        self.cards
            .iter()
            .map(|card| CardView {
                id: card.run_id.clone(),
                title: card.title.clone(),
                status: card.status,
                completed_at: card.completed_at_ms,
                snippet: card.snippet.clone(),
                read: self.read.contains_key(&card.run_id),
                woke_at: card.woke_at_ms,
            })
            .collect()
    }
}

impl Default for CardStore {
    fn default() -> Self {
        Self::new()
    }
}

// ---- card-view: relative times, deck depth and placement --------------------------------

/// Cards drawn behind the front one (four layers in all).
pub const BEHIND: u8 = 3;
/// How long a finished live card waits for its completed card before its older cards reappear.
pub const HANDOFF_MS: u64 = 2_500;
pub const LIVE_ID: &str = "live";

/// `"now"`, `"5m"`, `"3h"`, `"2d"`. Times in the future read as `"now"`.
pub fn rel_time(at: u64, now: u64) -> String {
    let seconds = now.saturating_sub(at) / 1000;
    if seconds < 60 {
        "now".to_owned()
    } else if seconds < 3600 {
        format!("{}m", seconds / 60)
    } else if seconds < 86_400 {
        format!("{}h", seconds / 3600)
    } else {
        format!("{}d", seconds / 86_400)
    }
}

/// A card's place in the deck, matching `data-d` in `design/pet.css`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeckLevel {
    Passed,
    Front(u8),
    Far,
}

impl DeckLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            DeckLevel::Passed => "passed",
            DeckLevel::Far => "far",
            DeckLevel::Front(n) => match n {
                0 => "0",
                1 => "1",
                2 => "2",
                _ => "3",
            },
        }
    }
}

/// `i` is the card index (0 = newest), `current` the card at the front.
pub fn depth(i: usize, current: usize) -> DeckLevel {
    let rel = i as isize - current as isize;
    if rel < 0 {
        DeckLevel::Passed
    } else if rel > BEHIND as isize {
        DeckLevel::Far
    } else {
        DeckLevel::Front(rel as u8)
    }
}

/// After the list changes, keep the same card at the front if it is still there; otherwise stay at
/// the same position, clamped to the list.
pub fn keep_front(old_ids: &[String], new_ids: &[String], current: usize) -> usize {
    if let Some(id) = old_ids.get(current)
        && let Some(at) = new_ids.iter().position(|new| new == id)
    {
        return at;
    }
    if new_ids.is_empty() {
        0
    } else {
        current.min(new_ids.len() - 1)
    }
}

/// One step from `current` in a list of `n`; the ends do not wrap.
pub fn step_index(current: usize, delta: i32, n: usize) -> usize {
    if n == 0 {
        return 0;
    }
    let next = current as isize + if delta < 0 { -1 } else { 1 };
    next.clamp(0, n as isize - 1) as usize
}

/// What the open and settle keys do to the front card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyEffect {
    Live,
    Open,
    Settle,
}

/// A completed card as the deck sees it: its id, its opaque thread token, when it finished and,
/// for a woken card, when it woke (#111). A wake that happened while the pet runs is dated by its
/// wake, so it opens the stack like a finished run (`crate::shell::new_card_id`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletedCardRef {
    pub id: String,
    pub thread: Option<String>,
    pub completed_at: u64,
    pub woke_at: Option<u64>,
}

impl CompletedCardRef {
    pub fn new(id: impl Into<String>, thread: impl Into<Option<String>>) -> Self {
        Self {
            id: id.into(),
            thread: thread.into(),
            completed_at: 0,
            woke_at: None,
        }
    }

    pub fn finished_at(mut self, completed_at: u64) -> Self {
        self.completed_at = completed_at;
        self
    }

    pub fn woke_at(mut self, woke_at: Option<u64>) -> Self {
        self.woke_at = woke_at;
        self
    }

    /// When the card should sort and be judged by: its wake when that is later than its turn.
    pub fn effective_at(&self) -> u64 {
        match self.woke_at {
            Some(woke_at) if woke_at > self.completed_at => woke_at,
            _ => self.completed_at,
        }
    }
}

/// The live card's state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LiveState {
    #[default]
    Working,
    Waiting,
}

impl LiveState {
    pub fn as_str(self) -> &'static str {
        match self {
            LiveState::Working => "working",
            LiveState::Waiting => "waiting",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "working" => Some(LiveState::Working),
            "waiting" => Some(LiveState::Waiting),
            _ => None,
        }
    }
}

/// The live card: what T3 is doing now, plus every other active thread counted in "+N more".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveCard {
    pub state: LiveState,
    pub title: String,
    pub thread_id: Option<String>,
    /// The run going now, as `run.interrupt` names it: the Stop button's target, and a Steer's
    /// `targetRunId`. Both sources fill it while the card is working; it is `None` when idle.
    pub run_id: Option<String>,
    pub more: u32,
    pub subagents: u32,
    pub thread_ids: Vec<String>,
    pub thought: Option<String>,
}

/// One entry in the deck: the live card, or a completed card reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeckCard {
    Live(LiveCard),
    Completed(CompletedCardRef),
}

impl DeckCard {
    pub fn id(&self) -> &str {
        match self {
            DeckCard::Live(_) => LIVE_ID,
            DeckCard::Completed(card) => &card.id,
        }
    }

    pub fn thread(&self) -> Option<&str> {
        match self {
            DeckCard::Live(card) => card.thread_id.as_deref(),
            DeckCard::Completed(card) => card.thread.as_deref(),
        }
    }

    pub fn is_live(&self) -> bool {
        matches!(self, DeckCard::Live(_))
    }
}

/// The deck: the live card (if any) at the front, then the completed cards. Every active thread
/// hides its older card, and `held` ids stay hidden for now.
pub fn with_live(
    list: &[CompletedCardRef],
    live: Option<&LiveCard>,
    held: &BTreeSet<String>,
) -> Vec<DeckCard> {
    let mut busy: BTreeSet<&str> = BTreeSet::new();
    if let Some(live) = live {
        for id in &live.thread_ids {
            busy.insert(id);
        }
        if let Some(thread) = &live.thread_id {
            busy.insert(thread);
        }
    }
    let keep = |card: &CompletedCardRef| {
        !card
            .thread
            .as_deref()
            .is_some_and(|thread| busy.contains(thread))
            && !held.contains(&card.id)
    };
    let mut deck: Vec<DeckCard> = Vec::with_capacity(list.len() + 1);
    if let Some(live) = live {
        deck.push(DeckCard::Live(live.clone()));
    }
    deck.extend(
        list.iter()
            .filter(|card| keep(card))
            .cloned()
            .map(DeckCard::Completed),
    );
    deck
}

/// What the open and settle keys do to the front card. `open` opens the front card's thread,
/// `settle` is its x; a live card has no x, so settle does nothing to it.
pub fn key_effect(action: &str, front: Option<&DeckCard>) -> Option<KeyEffect> {
    let front = front?;
    match action {
        "open" => match front {
            DeckCard::Live(card) => card.thread_id.as_ref().map(|_| KeyEffect::Live),
            DeckCard::Completed(_) => Some(KeyEffect::Open),
        },
        "settle" => match front {
            DeckCard::Live(_) => None,
            DeckCard::Completed(_) => Some(KeyEffect::Settle),
        },
        _ => None,
    }
}

/// Whether a card can take a follow-up at all: a completed card (Reply), or a live one that is
/// working. A live card that waits on you cannot.
pub fn followable(card: Option<&DeckCard>) -> bool {
    let Some(card) = card else {
        return false;
    };
    let has_thread = card.thread().is_some();
    match card {
        DeckCard::Completed(_) => has_thread,
        DeckCard::Live(live) => has_thread && live.state != LiveState::Waiting,
    }
}

/// Which bar a card gets: `Live` (input, Queue, Steer, close) or `Reply` (input, Send, close).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarKind {
    Live,
    Reply,
}

pub fn bar_kind(card: Option<&DeckCard>) -> BarKind {
    match card {
        Some(DeckCard::Live(_)) => BarKind::Live,
        _ => BarKind::Reply,
    }
}

/// The follow-up bar belongs to the front card while it is open, the deck is shown and the live
/// socket can command.
pub fn reply_bar_wanted(
    front: Option<&DeckCard>,
    open: bool,
    shown: bool,
    can_command: bool,
) -> bool {
    open && shown && can_command && followable(front)
}

/// A swipe's outcome from its direction, final distance and velocity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwipeOutcome {
    /// Settle the thread in T3 Code: a swipe to the right while the live socket can command (#252).
    Settle,
    /// Hide the card in the pet only.
    Dismiss,
    Snap,
}

pub const SWIPE_DISMISS_PX: f32 = 96.0;
pub const SWIPE_FLICK_PX_PER_MS: f32 = 0.6;
pub const SWIPE_FLICK_MIN_PX: f32 = 48.0;

/// A swipe's final position and smoothed velocity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swipe {
    pub x: f32,
    pub vx: f32,
    pub distance: f32,
    pub flick: f32,
    pub min_flick_travel: f32,
}

impl Default for Swipe {
    fn default() -> Self {
        Self {
            x: 0.0,
            vx: 0.0,
            distance: SWIPE_DISMISS_PX,
            flick: SWIPE_FLICK_PX_PER_MS,
            min_flick_travel: SWIPE_FLICK_MIN_PX,
        }
    }
}

/// Past the distance, or a fast flick the same way it travelled and far enough, lets the card go:
/// to the right it settles when `can_settle`, otherwise it is dismissed.
pub fn swipe_outcome(swipe: &Swipe, can_settle: bool) -> SwipeOutcome {
    let x = swipe.x.abs();
    let far = x >= swipe.distance;
    let flicked = x >= swipe.min_flick_travel
        && swipe.vx.abs() >= swipe.flick
        && swipe.vx.signum() == swipe.x.signum();
    if !far && !flicked {
        SwipeOutcome::Snap
    } else if can_settle && swipe.x > 0.0 {
        SwipeOutcome::Settle
    } else {
        SwipeOutcome::Dismiss
    }
}

/// A pointer held still this long before the release was not a flick.
const SWIPE_REST_MS: u64 = 80;

/// Follows one drag's position and smoothed velocity. Times are in milliseconds.
#[derive(Clone, Copy, Debug, Default)]
pub struct SwipeTracker {
    x: f32,
    vx: f32,
    at: u64,
}

impl SwipeTracker {
    pub fn start(now: u64) -> Self {
        Self {
            at: now,
            ..Self::default()
        }
    }

    pub fn moved(&mut self, x: f32, now: u64) {
        let dt = now.saturating_sub(self.at);
        // Moves within one millisecond add up into the next one's distance.
        if dt == 0 || x == self.x {
            return;
        }
        let latest = (x - self.x) / dt as f32;
        self.vx = self.vx * 0.4 + latest * 0.6;
        self.x = x;
        self.at = now;
    }

    /// The finished swipe, released at `x`.
    pub fn released(mut self, x: f32, now: u64) -> Swipe {
        if now.saturating_sub(self.at) > SWIPE_REST_MS {
            self.vx = 0.0;
        } else {
            self.moved(x, now);
        }
        Swipe {
            x,
            vx: self.vx,
            ..Swipe::default()
        }
    }
}

pub const WHEEL_LINE_PX: f32 = 40.0;
pub const WHEEL_PAGE_PX: f32 = 400.0;

/// Turns wheel events into one-card steps, adding up small trackpad deltas and pacing a fling.
pub struct WheelStepper {
    threshold: f32,
    gap: f32,
    idle: f32,
    acc: f32,
    last_event: f64,
    last_step: f64,
}

impl WheelStepper {
    pub fn new(threshold: f32, gap: f32, idle: f32) -> Self {
        Self {
            threshold,
            gap,
            idle,
            acc: 0.0,
            last_event: f64::NEG_INFINITY,
            last_step: f64::NEG_INFINITY,
        }
    }

    /// `delta_mode`: 0 pixels, 1 lines, 2 pages. Returns -1 (newer), 0 or 1 (older).
    pub fn step(&mut self, delta_y: f32, delta_mode: u8, now: f64) -> i32 {
        let px = delta_y
            * match delta_mode {
                1 => WHEEL_LINE_PX,
                2 => WHEEL_PAGE_PX,
                _ => 1.0,
            };
        if px == 0.0 {
            return 0;
        }
        if now - self.last_event > self.idle as f64 || px.signum() != self.acc.signum() {
            self.acc = 0.0;
        }
        self.last_event = now;
        self.acc += px;
        if self.acc.abs() < self.threshold || now - self.last_step < self.gap as f64 {
            return 0;
        }
        let dir = if self.acc < 0.0 { -1 } else { 1 };
        self.acc = 0.0;
        self.last_step = now;
        dir
    }
}

impl Default for WheelStepper {
    fn default() -> Self {
        Self::new(50.0, 150.0, 250.0)
    }
}

// ---- the thought line --------------------------------------------------------------------

/// The live card's thought line: one short line, about 60 characters.
pub const THOUGHT_MAX: usize = 60;

/// A reasoning text to one short line, or `""` when there is nothing to show. Fenced code blocks
/// are dropped; a fence left open drops everything after it. The first non-empty line loses its
/// markdown marks, its whitespace collapses, and it is cut at `max` with `…`.
pub fn one_line(text: &str, max: usize) -> String {
    let mut clean = text.replace("\r\n", "\n").replace('\r', "\n");
    // Drop complete fences, then everything after an unmatched one.
    let mut out = String::with_capacity(clean.len());
    let mut i = 0;
    while let Some(open) = clean[i..].find("```") {
        let at = i + open;
        out.push_str(&clean[i..at]);
        let after = at + 3;
        let Some(newline) = clean[after..].find('\n') else {
            clean = out;
            return one_line_plain(&clean, max);
        };
        let body = after + newline + 1;
        match clean[body..].find("```") {
            Some(close) => {
                out.push('\n');
                i = body + close + 3;
            }
            None => {
                clean = out;
                return one_line_plain(&clean, max);
            }
        }
    }
    out.push_str(&clean[i..]);
    one_line_plain(&out, max)
}

fn one_line_plain(text: &str, max: usize) -> String {
    for raw in text.split('\n') {
        let line = strip_markdown_line(raw);
        let line = collapse_whitespace(&line);
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let count = line.chars().count();
        if max > 0 && count > max {
            let kept: String = line.chars().take(max - 1).collect();
            return format!("{}…", kept.trim_end());
        }
        return line.to_owned();
    }
    String::new()
}

fn strip_markdown_line(line: &str) -> String {
    // Heading, list, blockquote or numbered-list marker at the start.
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < 3 && chars.get(i).is_some_and(|c| c.is_whitespace()) {
        i += 1;
    }
    let mut marker_end = None;
    let mut j = i;
    if chars.get(j) == Some(&'#') {
        let mut n = 0;
        while chars.get(j) == Some(&'#') && n < 6 {
            n += 1;
            j += 1;
        }
        if n > 0 && chars.get(j).is_some_and(|c| c.is_whitespace()) {
            marker_end = Some(j);
        }
    } else if chars
        .get(j)
        .is_some_and(|c| matches!(c, '-' | '*' | '+' | '>'))
    {
        if chars.get(j + 1).is_some_and(|c| c.is_whitespace()) {
            marker_end = Some(j + 1);
        }
    } else {
        let mut n = j;
        while chars.get(n).is_some_and(|c| c.is_ascii_digit()) {
            n += 1;
        }
        if n > j
            && chars.get(n).is_some_and(|c| matches!(c, '.' | ')'))
            && chars.get(n + 1).is_some_and(|c| c.is_whitespace())
        {
            marker_end = Some(n + 1);
        }
    }
    let start = match marker_end {
        Some(end) => {
            let mut k = end;
            while chars.get(k).is_some_and(|c| c.is_whitespace()) {
                k += 1;
            }
            k
        }
        None => 0,
    };
    let line: String = chars[start..].iter().collect();
    let mut stripped = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if matches!(c, '[') || (c == '!' && chars.peek() == Some(&'[')) {
            let mut inner = String::new();
            let mut closed = false;
            for next in chars.by_ref() {
                if next == ']' {
                    closed = true;
                    break;
                }
                inner.push(next);
            }
            if closed && chars.peek() == Some(&'(') {
                chars.next();
                let mut depth = 1;
                for next in chars.by_ref() {
                    if next == '(' {
                        depth += 1;
                    } else if next == ')' {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                }
                stripped.push_str(&inner);
                continue;
            }
            stripped.push('[');
            stripped.push_str(&inner);
            continue;
        }
        if matches!(c, '*' | '_' | '`' | '~') {
            continue;
        }
        stripped.push(c);
    }
    stripped
}

fn collapse_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            space = true;
        } else {
            if space && !out.is_empty() {
                out.push(' ');
            }
            space = false;
            out.push(c);
        }
    }
    out
}

/// The public entry point, using the 60-character default.
pub fn thought_line(text: &str) -> String {
    one_line(text, THOUGHT_MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: u64 = 3600 * 1000;
    const NOW: u64 = 1_800_000_000_000;

    fn run(n: u64) -> CompletedRun {
        run_with(
            n,
            NOW - n * 60_000,
            RunOutcome::Completed,
            &format!("thread-{n}"),
        )
    }

    fn run_with(n: u64, at: u64, status: RunOutcome, thread: &str) -> CompletedRun {
        CompletedRun::new(
            format!("run-{n}"),
            thread,
            format!("Thread {n}"),
            status,
            at,
            format!("Answer {n}"),
        )
    }

    fn id_list(store: &CardStore) -> Vec<&str> {
        store.cards().iter().map(|c| c.run_id.as_str()).collect()
    }

    fn fixed_store(cap: usize) -> CardStore {
        CardStore::with_clock(None, cap, || NOW)
    }

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("t3pet-cards-{name}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn newest_first_no_duplicates_and_no_thread_ids_in_the_view() {
        let mut store = fixed_store(CAP);
        assert!(store.add(&run(3)));
        assert!(store.add(&run(1)));
        assert!(store.add(&run_with(
            2,
            NOW - 2 * 60_000,
            RunOutcome::Failed,
            "thread-2"
        )));
        assert!(!store.add(&run(1)));
        let view = store.view();
        assert_eq!(
            view.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["run-1", "run-2", "run-3"]
        );
        assert_eq!(view[1].status, RunOutcome::Failed);
        assert_eq!(store.get("run-2").unwrap().thread_id, "thread-2");
    }

    #[test]
    fn bad_runs_are_ignored() {
        let mut store = fixed_store(CAP);
        assert!(!store.add(&CompletedRun::new(
            "",
            "t",
            "",
            RunOutcome::Completed,
            NOW,
            ""
        )));
        assert!(!store.add(&CompletedRun::new(
            "../x y",
            "t",
            "",
            RunOutcome::Completed,
            NOW,
            ""
        )));
        assert!(!store.add(&run_with(1, 0, RunOutcome::Completed, "t")));
        assert!(store.view().is_empty());
    }

    #[test]
    fn cap_keeps_the_newest_and_an_older_late_run_does_not_push_a_newer_out() {
        let mut store = fixed_store(3);
        for n in [5, 4, 3, 2] {
            store.add(&run(n));
        }
        assert_eq!(id_list(&store), ["run-2", "run-3", "run-4"]);
        assert!(!store.add(&run(9)));
        assert!(store.add(&run(1)));
        assert_eq!(id_list(&store), ["run-1", "run-2", "run-3"]);
    }

    #[test]
    fn read_unread_mark_all_and_dismiss() {
        let mut store = fixed_store(CAP);
        for n in [1, 2, 3] {
            store.add(&run(n));
        }
        assert_eq!(store.unread_count(), 3);
        assert!(store.mark_read("run-2"));
        assert!(!store.mark_read("run-2"));
        assert_eq!(store.unread_count(), 2);
        assert!(store.view().iter().find(|c| c.id == "run-2").unwrap().read);
        assert!(store.dismiss("run-1"));
        assert!(!store.dismiss("run-1"));
        assert_eq!(store.unread_count(), 1);
        assert!(store.mark_all_read());
        assert_eq!(store.unread_count(), 0);
        assert!(!store.mark_read("nope"));
    }

    #[test]
    fn marks_survive_a_restart_and_a_new_turn_is_unread_again() {
        let dir = temp_dir("restart");
        let file = dir.join("cards.json");
        let mut store = CardStore::with_clock(Some(file.clone()), CAP, || NOW);
        for n in [1, 2] {
            store.add(&run(n));
        }
        assert!(store.mark_all_read());
        assert!(!store.mark_all_read());
        let mut store = CardStore::with_clock(Some(file), CAP, || NOW);
        for n in [1, 2] {
            store.add(&run(n));
        }
        assert_eq!(store.unread_count(), 0);
        store.add(&run_with(
            0,
            NOW + 60_000,
            RunOutcome::Completed,
            "thread-0",
        ));
        let read: Vec<(String, bool)> = store.view().into_iter().map(|c| (c.id, c.read)).collect();
        assert_eq!(
            read,
            [
                ("run-0".to_owned(), false),
                ("run-1".to_owned(), true),
                ("run-2".to_owned(), true)
            ]
        );
        assert_eq!(store.unread_count(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn dismissed_cards_stay_gone_and_old_marks_are_dropped() {
        let dir = temp_dir("marks");
        let file = dir.join("cards.json");
        let mut store = CardStore::with_clock(Some(file.clone()), CAP, || NOW);
        for n in [1, 2, 3] {
            store.add(&run(n));
        }
        store.dismiss("run-1");
        store.mark_read("run-2");
        let mut store = CardStore::with_clock(Some(file.clone()), CAP, || NOW);
        for n in [1, 2, 3] {
            store.add(&run(n));
        }
        let view: Vec<(String, bool)> = store.view().into_iter().map(|c| (c.id, c.read)).collect();
        assert_eq!(
            view,
            [("run-2".to_owned(), true), ("run-3".to_owned(), false)]
        );

        let later = NOW + KEEP_MS + H;
        let mut store = CardStore::with_clock(Some(file.clone()), CAP, move || later);
        store.add(&run_with(
            0,
            NOW + KEEP_MS,
            RunOutcome::Completed,
            "thread-0",
        ));
        store.mark_read("run-0");
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(
            saved["read"]
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["run-0"]
        );
        assert!(saved["dismissed"].as_object().unwrap().is_empty());

        std::fs::write(&file, "{oops").unwrap();
        let mut store = CardStore::with_clock(Some(file), CAP, || NOW);
        store.add(&run(1));
        assert_eq!(store.view().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn one_card_per_thread_showing_its_latest_turn() {
        let mut store = fixed_store(CAP);
        store.add(&run(50));
        assert!(store.add(&run_with(
            1,
            NOW - 30 * 60_000,
            RunOutcome::Completed,
            "thread-a"
        )));
        assert!(store.add(&run_with(
            2,
            NOW - 10 * 60_000,
            RunOutcome::Completed,
            "thread-a"
        )));
        assert_eq!(id_list(&store), ["run-2", "run-50"]);
        assert!(!store.add(&run_with(
            0,
            NOW - 60 * 60_000,
            RunOutcome::Completed,
            "thread-a"
        )));
        assert_eq!(id_list(&store), ["run-2", "run-50"]);
        store.mark_read("run-2");
        assert_eq!(store.unread_count(), 1);
        store.add(&run_with(
            3,
            NOW - 60_000,
            RunOutcome::Completed,
            "thread-a",
        ));
        let view: Vec<(String, bool)> = store.view().into_iter().map(|c| (c.id, c.read)).collect();
        assert_eq!(
            view,
            [("run-3".to_owned(), false), ("run-50".to_owned(), false)]
        );
        store.dismiss("run-3");
        assert!(store.add(&run_with(4, NOW, RunOutcome::Completed, "thread-a")));
        assert_eq!(store.view()[0].id, "run-4");
    }

    #[test]
    fn a_dismissed_latest_turn_keeps_older_turns_away_after_a_restart() {
        let dir = temp_dir("dismissed");
        let file = dir.join("cards.json");
        let mut store = CardStore::with_clock(Some(file.clone()), CAP, || NOW);
        store.add(&run_with(
            1,
            NOW - 30 * 60_000,
            RunOutcome::Completed,
            "thread-a",
        ));
        store.add(&run_with(
            2,
            NOW - 10 * 60_000,
            RunOutcome::Completed,
            "thread-a",
        ));
        store.dismiss("run-2");
        let mut store = CardStore::with_clock(Some(file), CAP, || NOW);
        assert!(store.add(&run_with(
            1,
            NOW - 30 * 60_000,
            RunOutcome::Completed,
            "thread-a"
        )));
        assert!(store.add(&run_with(
            2,
            NOW - 10 * 60_000,
            RunOutcome::Completed,
            "thread-a"
        )));
        assert!(store.view().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn relative_times() {
        assert_eq!(rel_time(NOW - 10_000, NOW), "now");
        assert_eq!(rel_time(NOW + 60_000, NOW), "now");
        assert_eq!(rel_time(NOW - 5 * 60_000, NOW), "5m");
        assert_eq!(rel_time(NOW - 3 * H, NOW), "3h");
        assert_eq!(rel_time(NOW - 50 * H, NOW), "2d");
    }

    #[test]
    fn deck_depth_and_keeping_the_front_card() {
        let levels: Vec<&str> = (0..6).map(|i| depth(i, 1).as_str()).collect();
        assert_eq!(levels, ["passed", "0", "1", "2", "3", "far"]);
        let old = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
        assert_eq!(
            keep_front(&old, &["n".into(), "a".into(), "b".into(), "c".into()], 1),
            2
        );
        assert_eq!(keep_front(&old, &["a".into(), "c".into()], 1), 1);
        assert_eq!(keep_front(&["a".into(), "b".into()], &["a".into()], 1), 0);
        assert_eq!(keep_front(&[], &[], 0), 0);
    }

    #[test]
    fn a_step_stops_at_the_ends_instead_of_wrapping() {
        assert_eq!(step_index(0, 1, 5), 1);
        assert_eq!(step_index(3, 1, 5), 4);
        assert_eq!(step_index(4, 1, 5), 4);
        assert_eq!(step_index(4, -1, 5), 3);
        assert_eq!(step_index(0, -1, 5), 0);
        assert_eq!(step_index(0, 1, 1), 0);
        assert_eq!(step_index(0, 1, 0), 0);
        assert_eq!(step_index(0, -5, 5), 0);
    }

    #[test]
    fn open_and_settle_keys_act_like_a_click() {
        let done = DeckCard::Completed(CompletedCardRef::new("r1", Some("t1".into())));
        assert_eq!(key_effect("open", Some(&done)), Some(KeyEffect::Open));
        assert_eq!(key_effect("settle", Some(&done)), Some(KeyEffect::Settle));
        let live = DeckCard::Live(LiveCard {
            thread_id: Some("t9".into()),
            ..LiveCard::default()
        });
        assert_eq!(key_effect("open", Some(&live)), Some(KeyEffect::Live));
        assert_eq!(key_effect("settle", Some(&live)), None);
        let forced = DeckCard::Live(LiveCard::default());
        assert_eq!(key_effect("open", Some(&forced)), None);
        assert_eq!(key_effect("open", None), None);
        assert_eq!(key_effect("next", Some(&done)), None);
    }

    #[test]
    fn wheel_steps_add_up_and_pace_a_fling() {
        let mut step = WheelStepper::new(50.0, 150.0, 250.0);
        assert_eq!(step.step(100.0, 0, 0.0), 1);
        assert_eq!(step.step(100.0, 0, 50.0), 0);
        assert_eq!(step.step(-100.0, 0, 400.0), -1);
        assert_eq!(step.step(0.0, 0, 410.0), 0);

        let mut pad = WheelStepper::new(50.0, 150.0, 250.0);
        assert_eq!(pad.step(20.0, 0, 0.0), 0);
        assert_eq!(pad.step(20.0, 0, 16.0), 0);
        assert_eq!(pad.step(20.0, 0, 32.0), 1);
        assert_eq!(pad.step(20.0, 0, 1000.0), 0);
        assert_eq!(pad.step(-20.0, 0, 1016.0), 0);
        assert_eq!(pad.step(-40.0, 0, 1032.0), -1);

        let mut lines = WheelStepper::default();
        assert_eq!(lines.step(3.0, 1, 0.0), 1);
    }

    #[test]
    fn the_live_card_goes_in_front_and_hides_older_cards_of_active_threads() {
        let list = vec![
            CompletedCardRef::new("r1", Some("t1".into())),
            CompletedCardRef::new("r2", Some("t2".into())),
            CompletedCardRef::new("r3", Some("t3".into())),
        ];
        assert_eq!(with_live(&list, None, &BTreeSet::new()).len(), 3);
        let live = LiveCard {
            state: LiveState::Working,
            title: "Fix it".into(),
            thread_id: Some("t2".into()),
            run_id: None,
            more: 1,
            subagents: 0,
            thread_ids: vec!["t2".into(), "t1".into()],
            thought: None,
        };
        let deck = with_live(&list, Some(&live), &BTreeSet::new());
        assert_eq!(
            deck.iter().map(DeckCard::id).collect::<Vec<_>>(),
            ["live", "r3"]
        );
        assert!(matches!(&deck[0], DeckCard::Live(card) if card.more == 1));
        assert_eq!(deck[0].thread(), Some("t2"));
        let held: BTreeSet<String> = ["r1".to_owned()].into_iter().collect();
        let deck = with_live(&list, None, &held);
        assert_eq!(
            deck.iter().map(DeckCard::id).collect::<Vec<_>>(),
            ["r2", "r3"]
        );
        let forced = LiveCard {
            state: LiveState::Waiting,
            ..LiveCard::default()
        };
        let deck = with_live(&list, Some(&forced), &BTreeSet::new());
        assert_eq!(
            deck.iter().map(DeckCard::id).collect::<Vec<_>>(),
            ["live", "r1", "r2", "r3"]
        );
    }

    #[test]
    fn a_swipe_right_settles_only_while_the_socket_can_command() {
        let swipe = |x: f32, vx: f32, can_settle: bool| {
            let swipe = Swipe {
                x,
                vx,
                ..Swipe::default()
            };
            swipe_outcome(&swipe, can_settle)
        };
        assert_eq!(swipe(96.0, 0.0, true), SwipeOutcome::Settle);
        assert_eq!(swipe(60.0, 0.9, true), SwipeOutcome::Settle);
        assert_eq!(swipe(95.0, 0.0, true), SwipeOutcome::Snap);
        assert_eq!(swipe(60.0, -0.9, true), SwipeOutcome::Snap);
        assert_eq!(swipe(-96.0, 0.0, true), SwipeOutcome::Dismiss);
        assert_eq!(swipe(-60.0, -0.9, true), SwipeOutcome::Dismiss);
        assert_eq!(swipe(96.0, 0.0, false), SwipeOutcome::Dismiss);
        assert_eq!(swipe(60.0, 0.9, false), SwipeOutcome::Dismiss);
    }

    #[test]
    fn a_tracked_swipe_flicks_when_thrown_and_not_after_a_rest() {
        let mut thrown = SwipeTracker::start(1_000);
        for step in 1..=4u64 {
            thrown.moved(15.0 * step as f32, 1_000 + 16 * step);
        }
        let flick = thrown.released(60.0, 1_066);
        assert!(flick.vx > SWIPE_FLICK_PX_PER_MS, "{flick:?}");
        assert_eq!(swipe_outcome(&flick, true), SwipeOutcome::Settle);

        let held = thrown.released(60.0, 1_300);
        assert_eq!(held.vx, 0.0, "a pause ends the throw");
        assert_eq!(swipe_outcome(&held, true), SwipeOutcome::Snap);

        let mut slow = SwipeTracker::start(0);
        for step in 1..=10u64 {
            slow.moved(6.0 * step as f32, 30 * step);
        }
        assert_eq!(
            swipe_outcome(&slow.released(60.0, 310), true),
            SwipeOutcome::Snap
        );
    }

    #[test]
    fn swipe_distance_and_flick_decide_dismiss_or_snap() {
        let swipe = |x: f32, vx: f32| {
            let swipe = Swipe {
                x,
                vx,
                ..Swipe::default()
            };
            swipe_outcome(&swipe, false)
        };
        assert_eq!(swipe(0.0, 0.0), SwipeOutcome::Snap);
        assert_eq!(swipe(40.0, 0.0), SwipeOutcome::Snap);
        assert_eq!(swipe(95.0, 0.0), SwipeOutcome::Snap);
        assert_eq!(swipe(96.0, 0.0), SwipeOutcome::Dismiss);
        assert_eq!(swipe(160.0, 0.0), SwipeOutcome::Dismiss);
        assert_eq!(swipe(-160.0, 0.0), SwipeOutcome::Dismiss);
        assert_eq!(swipe(60.0, 0.9), SwipeOutcome::Dismiss);
        assert_eq!(swipe(-60.0, -0.9), SwipeOutcome::Dismiss);
        assert_eq!(swipe(30.0, 0.9), SwipeOutcome::Snap);
        assert_eq!(swipe(30.0, -0.9), SwipeOutcome::Snap);
        assert_eq!(swipe(0.0, 0.9), SwipeOutcome::Snap);
        assert_eq!(swipe(60.0, 0.3), SwipeOutcome::Snap);
    }

    #[test]
    fn reply_bar_wanted_only_while_every_condition_holds() {
        let done = DeckCard::Completed(CompletedCardRef::new("a", Some("tok".into())));
        assert!(reply_bar_wanted(Some(&done), true, true, true));
        assert!(!reply_bar_wanted(Some(&done), false, true, true));
        assert!(!reply_bar_wanted(Some(&done), true, false, true));
        assert!(!reply_bar_wanted(Some(&done), true, true, false));
        assert!(!reply_bar_wanted(None, true, true, true));
        let working = DeckCard::Live(LiveCard {
            state: LiveState::Working,
            thread_id: Some("t".into()),
            ..LiveCard::default()
        });
        assert!(reply_bar_wanted(Some(&working), true, true, true));
        let waiting = DeckCard::Live(LiveCard {
            state: LiveState::Waiting,
            thread_id: Some("t".into()),
            ..LiveCard::default()
        });
        assert!(!reply_bar_wanted(Some(&waiting), true, true, true));
        assert_eq!(bar_kind(Some(&working)), BarKind::Live);
        assert_eq!(bar_kind(Some(&done)), BarKind::Reply);
        assert_eq!(bar_kind(None), BarKind::Reply);
    }

    #[test]
    fn thought_lines_strip_markdown_and_shorten() {
        assert_eq!(
            thought_line("Looking at the file first.\nThen the tests."),
            "Looking at the file first."
        );
        assert_eq!(
            thought_line("```js\nconst x = 1;\n```\nReading the config next"),
            "Reading the config next"
        );
        assert_eq!(
            thought_line("```js\nconst token = readSecret();\nmore code"),
            ""
        );
        assert_eq!(thought_line("\n```\nconst token = 1;"), "");
        assert_eq!(thought_line("```\na\n```\n```py\nsecret = 1"), "");
        assert_eq!(
            thought_line("**Checking** the [login flow](http://x/y) now"),
            "Checking the login flow now"
        );
        assert_eq!(thought_line("## Plan\n- one\n- two"), "Plan");
        assert_eq!(thought_line("  lots   of\t\tspace  "), "lots of space");
        assert_eq!(thought_line("first line\r\nsecond"), "first line");
        let long = thought_line(&"a".repeat(200));
        assert_eq!(long.chars().count(), THOUGHT_MAX);
        assert!(long.ends_with('…'));
        assert_eq!(thought_line("short"), "short");
        assert_eq!(
            thought_line(&"x".repeat(THOUGHT_MAX)).chars().count(),
            THOUGHT_MAX
        );
        for empty in ["", "   ", "\n\n", "```\nabc\n```"] {
            assert_eq!(thought_line(empty), "");
        }
    }

    fn wake_run(id: &str, thread: &str, at: u64) -> CompletedRun {
        CompletedRun::new(id, thread, "Fix it", RunOutcome::Completed, at, "")
    }

    #[test]
    fn a_sleep_hides_the_card_and_a_wake_brings_it_back_dated_by_its_wake() {
        let mut store = fixed_store(CAP);
        store.add(&run_with(1, NOW - 60_000, RunOutcome::Completed, "th-1"));
        assert_eq!(store.view().len(), 1);
        assert!(store.hide("th-1"), "a sleep takes the card off the stack");
        assert!(!store.hide("th-1"));
        assert!(store.view().is_empty());
        let woke_at = NOW - 30_000;
        assert!(store.wake(
            "th-1",
            &wake_run("run-1", "th-1", NOW - 60_000),
            woke_at,
            false
        ));
        let view = store.view();
        assert_eq!(view.len(), 1);
        assert_eq!(view[0].id, "run-1");
        assert!(!view[0].read);
        assert_eq!(view[0].woke_at, Some(woke_at), "the chip shows");
        // Wake time determines order even when an older wake arrives later.
        assert!(store.wake(
            "th-2",
            &wake_run("run-2", "th-2", NOW - 90_000),
            NOW - 40_000,
            false
        ));
        assert_eq!(store.view()[0].id, "run-1");
    }

    #[test]
    fn opening_or_dismissing_a_wake_acknowledges_that_wake_across_a_restart() {
        let dir = temp_dir("woke-ack");
        let file = dir.join("cards.json");
        let woke_at = NOW - 30_000;
        let mut store = CardStore::with_clock(Some(file.clone()), CAP, || NOW);
        store.add(&run_with(1, NOW - 60_000, RunOutcome::Completed, "th-1"));
        store.hide("th-1");
        assert!(store.wake(
            "th-1",
            &wake_run("run-1", "th-1", NOW - 60_000),
            woke_at,
            false
        ));
        assert!(store.mark_read("run-1"));
        assert_eq!(store.view()[0].woke_at, None, "opening clears the chip");

        // The same wake replayed at start-up stays quiet, and its read mark survives.
        let mut store = CardStore::with_clock(Some(file.clone()), CAP, || NOW);
        store.add(&run_with(1, NOW - 60_000, RunOutcome::Completed, "th-1"));
        assert!(store.wake(
            "th-1",
            &wake_run("run-1", "th-1", NOW - 60_000),
            woke_at,
            false
        ));
        assert_eq!(
            store.view()[0].woke_at,
            None,
            "a replayed wake keeps its chip off"
        );
        assert_eq!(store.unread_count(), 0);

        // A dismissed wake stays dismissed across a restart.
        assert!(store.dismiss("run-1"));
        let mut store = CardStore::with_clock(Some(file), CAP, || NOW);
        store.add(&run_with(1, NOW - 60_000, RunOutcome::Completed, "th-1"));
        assert!(!store.wake(
            "th-1",
            &wake_run("run-1", "th-1", NOW - 60_000),
            woke_at,
            false
        ));
        assert!(
            store.view().is_empty(),
            "a dismissed wake does not come back"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_visit_at_or_after_the_wake_clears_the_chip_and_the_rest_is_untouched() {
        let mut store = fixed_store(CAP);
        let woke_at = NOW - 30_000;
        assert!(store.wake(
            "th-1",
            &wake_run("run-1", "th-1", NOW - 60_000),
            woke_at,
            false
        ));
        assert!(store.wake(
            "th-2",
            &wake_run("run-2", "th-2", NOW - 90_000),
            woke_at,
            false
        ));
        assert!(
            !store.mark_visited("th-1", woke_at - 1),
            "an earlier visit is not news"
        );
        assert!(store.mark_visited("th-1", woke_at));
        let view = store.view();
        assert!(
            view.iter()
                .find(|c| c.id == "run-1")
                .unwrap()
                .woke_at
                .is_none()
        );
        assert_eq!(
            view.iter().find(|c| c.id == "run-2").unwrap().woke_at,
            Some(woke_at),
            "another thread's chip stays"
        );
    }

    #[test]
    fn a_wake_already_seen_in_t3_returns_quietly_or_stays_dismissed() {
        let mut store = fixed_store(CAP);
        let woke_at = NOW - 30_000;
        // The card was read, then its thread slept; a wake T3 Code already saw keeps that mark.
        store.add(&run_with(1, NOW - 60_000, RunOutcome::Completed, "th-1"));
        store.mark_read("run-1");
        store.hide("th-1");
        assert!(store.wake(
            "th-1",
            &wake_run("run-1", "th-1", NOW - 60_000),
            woke_at,
            true
        ));
        let view = store.view();
        assert_eq!(view[0].woke_at, None, "seen: no chip");
        assert!(view[0].read, "seen: the read mark is kept");

        store.add(&run_with(2, NOW - 60_000, RunOutcome::Completed, "th-2"));
        store.dismiss("run-2");
        assert!(!store.wake(
            "th-2",
            &wake_run("run-2", "th-2", NOW - 60_000),
            woke_at,
            true
        ));
        assert!(store.get("run-2").is_none());
    }

    #[test]
    fn replaying_a_woken_turn_preserves_the_wake_chip() {
        let mut store = fixed_store(CAP);
        let woke_at = NOW - 30_000;
        let completed = wake_run("run-1", "th-1", NOW - 60_000);
        assert!(store.wake("th-1", &completed, woke_at, false));
        assert!(!store.add(&completed));
        assert_eq!(store.view()[0].woke_at, Some(woke_at));

        let older = wake_run("run-old", "th-1", NOW - 90_000);
        assert!(!store.add(&older));
        assert_eq!(store.view()[0].woke_at, Some(woke_at));
    }

    #[test]
    fn a_new_turn_after_a_wake_ends_the_wake_and_is_unread() {
        let mut store = fixed_store(CAP);
        let woke_at = NOW - 30_000;
        assert!(store.wake(
            "th-1",
            &wake_run("run-1", "th-1", NOW - 60_000),
            woke_at,
            false
        ));
        assert!(store.add(&run_with(2, NOW - 10_000, RunOutcome::Completed, "th-1")));
        let view = store.view();
        assert_eq!(view.len(), 1);
        assert_eq!(view[0].id, "run-2");
        assert_eq!(view[0].woke_at, None, "the new turn ends the wake");
        assert!(!view[0].read);
    }

    #[test]
    fn wake_marks_are_pruned_at_thirty_days_and_unknown_keys_are_kept() {
        let dir = temp_dir("woke-marks");
        let file = dir.join("cards.json");
        std::fs::write(
            &file,
            "{\"read\": {}, \"dismissed\": {}, \"wokeSeen\": {}, \"wokeGone\": {}, \"futureKey\": [1, 2]}",
        )
        .unwrap();
        let mut store = CardStore::with_clock(Some(file.clone()), CAP, || NOW);
        store.add(&run(1));
        store.mark_read("run-1");
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(saved["futureKey"], serde_json::json!([1, 2]));

        // A woke mark older than 30 days is dropped at the next write, and a read mark older than
        // 25 hours too.
        let mark = |file: &std::path::Path, at: u64| {
            std::fs::write(
                file,
                format!(
                    "{{\"read\": {{\"old\": {at}}}, \"dismissed\": {{}}, \"wokeSeen\": {{\"old\": {at}}}, \"wokeGone\": {{}}, \"futureKey\": 1}}"
                ),
            )
            .unwrap();
        };
        mark(&file, NOW - WOKE_KEEP_MS - 1);
        let mut store = CardStore::with_clock(Some(file.clone()), CAP, || NOW);
        store.add(&run(2));
        store.mark_read("run-2");
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert!(saved["read"].as_object().unwrap().get("old").is_none());
        assert!(saved["wokeSeen"].as_object().unwrap().get("old").is_none());
        assert_eq!(saved["futureKey"], serde_json::json!(1));

        // Inside the window both survive.
        mark(&file, NOW - 60_000);
        let mut store = CardStore::with_clock(Some(file.clone()), CAP, || NOW);
        store.add(&run(3));
        store.mark_read("run-3");
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert!(saved["read"].as_object().unwrap().get("old").is_some());
        assert!(saved["wokeSeen"].as_object().unwrap().get("old").is_some());
        let _ = std::fs::remove_dir_all(dir);
    }
}
