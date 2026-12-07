//! Snoozed ("asleep") threads and the wake that ends a snooze: a port of T3 Code's own client
//! rules (#111) — `effectiveSnoozed`, `threadRaisedHandWhileSnoozed`, `threadWokeAt`,
//! `pendingQuestionAt` and `failureEdgeAt` — and of the pet's `src/shared/snooze.js`.
//!
//! Plain facts in, plain answers out, so both status paths (the live shell and the database
//! poller) and the card store share one rule and the tests pin it down without a socket or a
//! database.
//!
//! A missing or odd value means "no data" and never counts as snoozed, so an older T3 build keeps
//! working. A thread is asleep when its snooze timer is in the future and it has not raised its
//! hand since it was snoozed. A hand-raise is a pending approval or other runtime request, a
//! question newer than the snooze, a subagent request, a waiting guest message, or a run that
//! failed after the snooze. A completed run never ends a snooze.
//!
//! When it woke: the earliest hand-raise that ended the snooze, or the timer once that has passed.

use std::collections::HashMap;

use crate::cards::{CompletedRun, RunOutcome};

/// A snooze so far out it never ends by itself: the thread stays asleep until woken by hand.
pub const INDEFINITE_SNOOZE_UNTIL: &str = "9999-12-31T23:59:59.000Z";

/// The most a timer may be scheduled for: a wake further off is re-checked in day-sized chunks.
pub const MAX_WAKE_WAIT_MS: u64 = 24 * 60 * 60 * 1000;

/// The facts every rule below reads. `latest_run_status` is the latest run's status (`failed`
/// when the thread's latest turn failed); `request_kind` is the kind of the one pending runtime
/// request, if any (`user_input` for a question, anything else for an approval or other request).
///
/// Times are kept as the ISO strings they arrived as, so a comparison can tell "missing" from a
/// readable instant exactly as the JavaScript does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SnoozeFacts {
    pub snoozed_until: Option<String>,
    pub snoozed_at: Option<String>,
    pub last_visited_at: Option<String>,
    pub updated_at: Option<String>,
    pub latest_run_completed_at: Option<String>,
    pub request_kind: Option<String>,
    pub request_created_at: Option<String>,
    pub latest_run_status: Option<String>,
    pub latest_run_completed: Option<String>,
    pub pending_subagent_request: bool,
    pub pending_guest_message_count: u32,
}

/// A non-empty string, else nothing: the JavaScript `str()` helper.
fn str_of(value: Option<&str>) -> Option<String> {
    value.filter(|text| !text.is_empty()).map(str::to_owned)
}

/// Epoch milliseconds from an ISO-8601 timestamp, or from a plain epoch number. `None` when it
/// cannot be read, which is the JavaScript `NaN` every rule treats as "no data".
pub fn parse_iso_ms(value: &str) -> Option<u64> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if value.bytes().all(|b| b.is_ascii_digit()) {
        let number: u64 = value.parse().ok()?;
        return Some(if number > 1_000_000_000_000 {
            number
        } else {
            number.saturating_mul(1000)
        });
    }
    let bytes = value.as_bytes();
    let mut i = 0;
    let year = number(bytes, &mut i, 4)?;
    symbol(bytes, &mut i, b'-')?;
    let month = number(bytes, &mut i, 2)?;
    symbol(bytes, &mut i, b'-')?;
    let day = number(bytes, &mut i, 2)?;
    let (mut hour, mut minute, mut second, mut millis) = (0, 0, 0, 0u64);
    let mut offset_minutes = 0i64;
    if i < bytes.len() {
        if !matches!(bytes[i], b'T' | b't' | b' ') {
            return None;
        }
        i += 1;
        hour = number(bytes, &mut i, 2)?;
        symbol(bytes, &mut i, b':')?;
        minute = number(bytes, &mut i, 2)?;
        if bytes.get(i) == Some(&b':') {
            i += 1;
            second = number(bytes, &mut i, 2)?;
            if bytes.get(i) == Some(&b'.') {
                i += 1;
                let start = i;
                while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                    i += 1;
                }
                for (n, digit) in value[start..i].chars().take(3).enumerate() {
                    millis += (digit as u64 - '0' as u64) * 10u64.pow(2 - n as u32);
                }
            }
        }
        match bytes.get(i) {
            None => {}
            Some(b'Z' | b'z') => i += 1,
            Some(&sign @ (b'+' | b'-')) => {
                i += 1;
                let hours = number(bytes, &mut i, 2)?;
                if bytes.get(i) == Some(&b':') {
                    i += 1;
                }
                let minutes = number(bytes, &mut i, 2)?;
                let offset = (hours * 60 + minutes) as i64;
                offset_minutes = if sign == b'-' { -offset } else { offset };
            }
            Some(_) => return None,
        }
        if i != bytes.len() {
            return None;
        }
    }
    let days = days_from_civil(year as i64, month, day)?;
    let seconds = days * 86_400 + (hour as i64) * 3600 + (minute as i64) * 60 + second as i64
        - offset_minutes * 60;
    if seconds < 0 {
        return None;
    }
    Some(seconds as u64 * 1000 + millis)
}

fn number(bytes: &[u8], i: &mut usize, n: usize) -> Option<u32> {
    let chunk = bytes.get(*i..*i + n)?;
    if !chunk.iter().all(u8::is_ascii_digit) {
        return None;
    }
    *i += n;
    std::str::from_utf8(chunk).ok()?.parse().ok()
}

fn symbol(bytes: &[u8], i: &mut usize, expected: u8) -> Option<()> {
    (bytes.get(*i) == Some(&expected)).then(|| *i += 1)
}

fn days_from_civil(year: i64, month: u32, day: u32) -> Option<i64> {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = month as i64;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// Milliseconds for an optional time field.
fn ms(value: Option<&str>) -> Option<u64> {
    value.and_then(parse_iso_ms)
}

/// `a <= b`, false when either side is unreadable: exactly a `NaN` comparison in JavaScript.
fn le(a: Option<&str>, b: Option<&str>) -> bool {
    matches!((ms(a), ms(b)), (Some(a), Some(b)) if a <= b)
}

/// `a > b`, false when either side is unreadable.
fn gt(a: Option<&str>, b: Option<&str>) -> bool {
    matches!((ms(a), ms(b)), (Some(a), Some(b)) if a > b)
}

/// The facts from a plain input, keeping only readable strings.
impl SnoozeFacts {
    /// Builds facts from strings, dropping empty values as the JavaScript `facts()` does.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        snoozed_until: Option<&str>,
        snoozed_at: Option<&str>,
        last_visited_at: Option<&str>,
        updated_at: Option<&str>,
        latest_run_completed_at: Option<&str>,
    ) -> Self {
        Self {
            snoozed_until: str_of(snoozed_until),
            snoozed_at: str_of(snoozed_at),
            last_visited_at: str_of(last_visited_at),
            updated_at: str_of(updated_at),
            latest_run_completed_at: str_of(latest_run_completed_at),
            ..Self::default()
        }
    }

    /// A live v2 shell (`OrchestrationV2ThreadShell`). `status` is the thread's shell status,
    /// which is `idle` or a run status; T3 reads the latest run as `completed` once the thread is
    /// idle. `pendingSubagentRequest` is not on this wire shape (subagent shells are not listed in
    /// the snapshot), so it stays false and the child thread's own request is what shows.
    #[allow(clippy::too_many_arguments)]
    pub fn from_shell_fields(
        status: Option<&str>,
        snoozed_until: Option<&str>,
        snoozed_at: Option<&str>,
        last_visited_at: Option<&str>,
        updated_at: Option<&str>,
        latest_run_completed_at: Option<&str>,
        request_kind: Option<&str>,
        request_created_at: Option<&str>,
        pending_guest_message_count: u32,
    ) -> Self {
        Self {
            snoozed_until: str_of(snoozed_until),
            snoozed_at: str_of(snoozed_at),
            last_visited_at: str_of(last_visited_at),
            updated_at: str_of(updated_at),
            latest_run_completed_at: str_of(latest_run_completed_at),
            request_kind: str_of(request_kind),
            request_created_at: str_of(request_created_at),
            latest_run_status: str_of(status).map(|status| {
                if status == "idle" {
                    "completed".to_owned()
                } else {
                    status
                }
            }),
            latest_run_completed: str_of(latest_run_completed_at),
            pending_subagent_request: false,
            pending_guest_message_count,
        }
    }

    /// A projection row from `crate::queries`: the thread's `payload_json` snooze keys, its latest
    /// pending runtime request, and its latest run. A missing value is no data.
    #[allow(clippy::too_many_arguments)]
    pub fn from_row(
        snoozed_until: Option<&str>,
        snoozed_at: Option<&str>,
        last_visited_at: Option<&str>,
        updated_at: Option<&str>,
        latest_run_completed_at: Option<&str>,
        request_kind: Option<&str>,
        request_created_at: Option<&str>,
        run_status: Option<&str>,
        run_completed_at: Option<&str>,
        guest_count: u32,
    ) -> Self {
        Self {
            snoozed_until: str_of(snoozed_until),
            snoozed_at: str_of(snoozed_at),
            last_visited_at: str_of(last_visited_at),
            updated_at: str_of(updated_at),
            latest_run_completed_at: str_of(latest_run_completed_at),
            request_kind: str_of(request_kind),
            request_created_at: str_of(request_created_at),
            latest_run_status: str_of(run_status),
            latest_run_completed: str_of(run_completed_at),
            pending_subagent_request: false,
            pending_guest_message_count: guest_count,
        }
    }

    /// When the thread last asked for you: the question's creation time. A separate
    /// `pendingUserInputAt` exists in T3; the shell's request `createdAt` is the one the pet sees.
    pub fn pending_question_at(&self) -> Option<&str> {
        if self.request_kind.as_deref() == Some("user_input") {
            self.request_created_at.as_deref()
        } else {
            None
        }
    }

    /// When the latest run failed, or `None` when nothing failed. A failure with no completion
    /// time is [`FailureEdge::Undated`]: T3 does not treat it as a wake, since it cannot tell
    /// whether it came after the snooze.
    pub fn failure_edge_at(&self) -> FailureEdge<'_> {
        match self.latest_run_status.as_deref() {
            Some("failed") | Some("error") => match self.latest_run_completed.as_deref() {
                Some(at) => FailureEdge::At(at),
                None => FailureEdge::Undated,
            },
            _ => FailureEdge::None,
        }
    }

    /// Any of these ends a snooze early, ported from T3's `threadRaisedHandWhileSnoozed` check for
    /// check. The approval check also covers `auth_refresh`: T3's `hasPendingApprovals` leaves
    /// that one out, but the request check beside it brings it back.
    pub fn raised_hand(&self) -> bool {
        if let Some(kind) = self.request_kind.as_deref()
            && kind != "user_input"
        {
            return true;
        }
        if self.request_kind.as_deref() == Some("user_input")
            && (self.snoozed_at.is_none()
                || self.request_created_at.is_none()
                || !le(
                    self.request_created_at.as_deref(),
                    self.snoozed_at.as_deref(),
                ))
        {
            // Snoozing an existing question means "ask me later": only a newer question wakes it
            // early. A missing or unusable time keeps the request visible, as T3 does.
            return true;
        }
        if self.pending_subagent_request {
            return true;
        }
        if self.pending_guest_message_count > 0 {
            return true;
        }
        match self.failure_edge_at() {
            FailureEdge::None => false,
            FailureEdge::Undated => self.snoozed_at.is_none(),
            FailureEdge::At(failed_at) => {
                self.snoozed_at.is_none() || gt(Some(failed_at), self.snoozed_at.as_deref())
            }
        }
    }

    /// Whether the snooze timer never fires by itself.
    pub fn is_indefinite_snooze(&self) -> bool {
        match (
            ms(self.snoozed_until.as_deref()),
            parse_iso_ms(INDEFINITE_SNOOZE_UNTIL),
        ) {
            (Some(until), Some(indefinite)) => until >= indefinite,
            _ => false,
        }
    }

    /// Asleep: the timer is still in the future and nothing has raised its hand since the snooze.
    pub fn effective_snoozed(&self, now_ms: u64) -> bool {
        let Some(until) = ms(self.snoozed_until.as_deref()) else {
            return false;
        };
        if until <= now_ms {
            return false;
        }
        !self.raised_hand()
    }

    /// When the snooze timer passes, if it is still in the future. `None` for an indefinite snooze.
    pub fn future_wake_at(&self, now_ms: u64) -> Option<u64> {
        if !self.effective_snoozed(now_ms) || self.is_indefinite_snooze() {
            return None;
        }
        ms(self.snoozed_until.as_deref()).filter(|at| *at > now_ms)
    }
}

/// What a finished run's failure says about a wake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureEdge<'a> {
    /// Nothing failed.
    None,
    /// Failed, but with no completion time: not a wake.
    Undated,
    /// Failed at this time.
    At(&'a str),
}

/// When it woke: the earliest hand-raise that ended the snooze, or the timer once that has passed.
/// An early hand-raise stays authoritative after the scheduled time: reporting the timer then
/// would bring back a chip the user already cleared by visiting.
pub fn thread_woke_at(f: &SnoozeFacts, now_ms: u64) -> Option<String> {
    let until = f.snoozed_until.as_deref()?;
    let wake_at = ms(Some(until))?;
    if f.raised_hand() {
        let failed_at = match f.failure_edge_at() {
            FailureEdge::At(at) => Some(at),
            _ => None,
        };
        let question_at = f.pending_question_at();
        let fresh_failure = failed_at
            .is_some_and(|at| f.snoozed_at.is_none() || gt(Some(at), f.snoozed_at.as_deref()));
        let fresh_question = question_at
            .is_some_and(|at| f.snoozed_at.is_some() && gt(Some(at), f.snoozed_at.as_deref()));
        if fresh_failure && (!fresh_question || le(question_at, failed_at)) {
            return failed_at.map(str::to_owned);
        }
        if fresh_question {
            return question_at.map(str::to_owned);
        }
        return f.updated_at.clone().or_else(|| f.snoozed_at.clone());
    }
    if wake_at <= now_ms {
        Some(until.to_owned())
    } else {
        None
    }
}

/// Whether the wake has not been seen yet: the thread has not been visited at or after it. The
/// card's own opened and dismissed marks are kept by the card store, which clears the chip too.
pub fn woke_unseen(f: &SnoozeFacts, woke_at: Option<&str>) -> bool {
    let Some(at) = woke_at.and_then(parse_iso_ms) else {
        return false;
    };
    match ms(f.last_visited_at.as_deref()) {
        None => true,
        Some(visited) => visited < at,
    }
}

/// What the pet does with one thread: asleep (no card, not unread, never the live card), woken at
/// (a chip, once seen), and whether that wake is still showing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SnoozeState {
    pub asleep: bool,
    pub woke_at: Option<String>,
    pub chip: bool,
}

impl SnoozeState {
    /// The state signature the watcher compares: asleep, a wake with its chip or seen, or awake.
    pub fn signature(&self) -> String {
        if self.asleep {
            "asleep".to_owned()
        } else if let Some(woke_at) = &self.woke_at {
            format!(
                "wake:{}:{}",
                woke_at,
                if self.chip { "chip" } else { "seen" }
            )
        } else {
            "awake".to_owned()
        }
    }
}

/// The state of one thread right now.
pub fn state_of(f: &SnoozeFacts, now_ms: u64) -> SnoozeState {
    if f.effective_snoozed(now_ms) {
        return SnoozeState {
            asleep: true,
            ..SnoozeState::default()
        };
    }
    let woke_at = thread_woke_at(f, now_ms);
    let chip = woke_unseen(f, woke_at.as_deref());
    SnoozeState {
        asleep: false,
        woke_at,
        chip,
    }
}

/// How long until the next snooze timer passes among these threads, so the live path can
/// re-check without waiting for a frame from the shell. Only the earliest future timer counts, and
/// a timer that never fires is left alone. `None` when nothing is waiting.
pub fn next_wake_in<'a>(
    facts: impl IntoIterator<Item = &'a SnoozeFacts>,
    now_ms: u64,
) -> Option<u64> {
    let mut soonest: Option<u64> = None;
    for f in facts {
        let Some(at) = f.future_wake_at(now_ms) else {
            continue;
        };
        if soonest.is_none_or(|soonest_at| at < soonest_at) {
            soonest = Some(at);
        }
    }
    soonest.map(|at| at.saturating_sub(now_ms))
}

/// The card a wake brings back: the thread's latest card, carrying the wake's time so the stack
/// can tell a live wake from a replay at start-up (the live one has a time after the stack started
/// watching, so it opens the stack; `crate::shell::new_card_id`).
pub fn woke_card(run: &CompletedRun, woke_at_ms: u64) -> Option<CompletedRun> {
    if run.thread_id.is_empty() || run.completed_at_ms == 0 || woke_at_ms == 0 {
        return None;
    }
    let run_id = if run.run_id.is_empty() {
        format!("{}:{}", run.thread_id, run.completed_at_ms)
    } else {
        run.run_id.clone()
    };
    Some(CompletedRun {
        run_id,
        thread_id: run.thread_id.clone(),
        title: run.title.clone(),
        status: if run.status == RunOutcome::Failed {
            RunOutcome::Failed
        } else {
            RunOutcome::Completed
        },
        completed_at_ms: run.completed_at_ms,
        snippet: String::new(),
    })
}

/// One thread as a source hands it to the watcher: its facts, and the thread as a card
/// (its latest finished run) for a wake to bring back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnoozeEntry {
    pub thread_id: String,
    pub title: String,
    pub facts: SnoozeFacts,
    pub run: Option<CompletedRun>,
}

/// One change worth telling the app about. `asleep` true: hide the thread's card. `asleep` false
/// with `woke_at`: it woke, so its card comes back; `seen` says T3 Code was already visited at or
/// after the wake, so the card returns with no "Woke" chip. `asleep` false with no `woke_at`: the
/// thread is no longer snoozed; clear its card state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnoozeChange {
    pub thread_id: String,
    pub title: String,
    pub asleep: bool,
    pub woke_at: Option<String>,
    pub seen: bool,
    pub last_visited_at: Option<String>,
    pub run: Option<CompletedRun>,
}

impl SnoozeChange {
    /// Whether this change says the thread is asleep.
    pub fn is_asleep(&self) -> bool {
        self.asleep
    }

    /// The wake time in epoch milliseconds, when there is one.
    pub fn woke_at_ms(&self) -> Option<u64> {
        self.woke_at.as_deref().and_then(parse_iso_ms)
    }
}

/// The snooze state of each thread as it was on the last observation, so a source can tell what
/// changed. The first observation emits each thread's current state too, so a start-up replay
/// hides what was asleep then; its sleep and wake times are older than the card stack's watch, so
/// a restored wake does not open the stack.
#[derive(Clone, Debug, Default)]
pub struct SnoozeWatcher {
    last: HashMap<String, String>,
}

impl SnoozeWatcher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.last.clear();
    }

    /// The signature last reported for a thread, so two sources feeding one watcher can drop a
    /// repeat.
    pub fn signature(&self, thread_id: &str) -> Option<&str> {
        self.last.get(thread_id).map(String::as_str)
    }

    /// The state changes since the last observation, one per thread that changed.
    pub fn observe(&mut self, entries: &[SnoozeEntry], now_ms: u64) -> Vec<SnoozeChange> {
        let mut out = Vec::new();
        let mut present: Vec<String> = Vec::with_capacity(entries.len());
        for entry in entries {
            if entry.thread_id.is_empty() {
                continue;
            }
            present.push(entry.thread_id.clone());
            let state = state_of(&entry.facts, now_ms);
            let signature = state.signature();
            let previous = self.last.get(&entry.thread_id).cloned();
            if previous.as_deref() == Some(signature.as_str()) {
                continue;
            }
            self.last.insert(entry.thread_id.clone(), signature);
            let base = |asleep: bool, woke_at: Option<String>, seen: bool| SnoozeChange {
                thread_id: entry.thread_id.clone(),
                title: entry.title.clone(),
                asleep,
                woke_at,
                seen,
                last_visited_at: entry.facts.last_visited_at.clone(),
                run: entry.run.clone(),
            };
            if state.asleep {
                out.push(base(true, None, false));
            } else if let Some(woke_at) = state.woke_at {
                out.push(base(false, Some(woke_at), !state.chip));
            } else if previous
                .as_deref()
                .is_some_and(|prev| prev.starts_with("wake"))
            {
                out.push(base(false, None, false));
            }
        }
        self.last.retain(|id, _| present.contains(id));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SNOOZED_AT: &str = "2026-04-10T09:00:00.000Z";
    const FUTURE_WAKE: &str = "2026-04-11T09:00:00.000Z";
    const PAST_WAKE: &str = "2026-04-10T10:00:00.000Z";
    /// 2026-04-10T12:00:00.000Z, the JavaScript test's NOW.
    const JS_NOW_MS: u64 = 1_775_822_400_000;

    fn shell() -> SnoozeFacts {
        SnoozeFacts::default()
    }

    fn snoozed(extra: impl FnOnce(&mut SnoozeFacts)) -> SnoozeFacts {
        let mut f = SnoozeFacts::new(Some(FUTURE_WAKE), Some(SNOOZED_AT), None, None, None);
        extra(&mut f);
        f
    }

    fn now_ms_js() -> u64 {
        JS_NOW_MS
    }

    #[test]
    fn the_constants_and_parser_agree_with_the_javascript() {
        assert_eq!(parse_iso_ms(FUTURE_WAKE), Some(1_775_898_000_000));
        assert_eq!(
            parse_iso_ms(JS_NOW_MS.to_string().as_str()),
            Some(JS_NOW_MS)
        );
        assert_eq!(parse_iso_ms("not-a-date"), None);
        assert_eq!(parse_iso_ms(""), None);
        assert_eq!(
            parse_iso_ms(INDEFINITE_SNOOZE_UNTIL),
            Some(253_402_300_799_000)
        );
        // The offset form and a space for the T both read the same instant.
        assert_eq!(
            parse_iso_ms("2026-04-10T10:00:00+02:00"),
            Some(1_775_808_000_000)
        );
        assert_eq!(
            parse_iso_ms("2026-04-10 10:00:00.000Z"),
            Some(1_775_815_200_000)
        );
    }

    #[test]
    fn no_snooze_a_malformed_one_or_one_already_past_is_awake() {
        assert!(!shell().effective_snoozed(now_ms_js()));
        let bad = SnoozeFacts::new(Some("not-a-date"), Some(SNOOZED_AT), None, None, None);
        assert!(!bad.effective_snoozed(now_ms_js()));
        let past = SnoozeFacts::new(Some(PAST_WAKE), Some(SNOOZED_AT), None, None, None);
        assert!(!past.effective_snoozed(now_ms_js()));
        assert_eq!(thread_woke_at(&shell(), now_ms_js()), None);
        assert_eq!(thread_woke_at(&bad, now_ms_js()), None);
    }

    #[test]
    fn a_future_snooze_is_asleep_and_at_the_timer_it_wakes_with_the_timer_as_when() {
        let f = snoozed(|_| {});
        assert!(f.effective_snoozed(now_ms_js()));
        assert_eq!(thread_woke_at(&f, now_ms_js()), None);
        let at_timer = parse_iso_ms(FUTURE_WAKE).unwrap();
        assert!(!f.effective_snoozed(at_timer));
        assert_eq!(thread_woke_at(&f, at_timer).as_deref(), Some(FUTURE_WAKE));
    }

    #[test]
    fn an_indefinite_snooze_never_wakes_by_itself_and_schedules_nothing() {
        let f = SnoozeFacts::new(
            Some(INDEFINITE_SNOOZE_UNTIL),
            Some(SNOOZED_AT),
            None,
            None,
            None,
        );
        assert!(f.is_indefinite_snooze());
        assert!(f.effective_snoozed(now_ms_js()));
        assert_eq!(thread_woke_at(&f, now_ms_js()), None);
        assert_eq!(next_wake_in([&f], now_ms_js()), None);
        // At the far timer it lapses, as T3's rule says.
        assert!(!f.effective_snoozed(parse_iso_ms(INDEFINITE_SNOOZE_UNTIL).unwrap()));
    }

    #[test]
    fn an_existing_question_is_deferred_to_the_timer_and_a_new_one_wakes_at_once() {
        let q = snoozed(|f| {
            f.request_kind = Some("user_input".into());
            f.request_created_at = Some(SNOOZED_AT.into());
        });
        assert!(q.effective_snoozed(now_ms_js()));
        assert_eq!(thread_woke_at(&q, now_ms_js()), None);

        let mut fresh = q.clone();
        fresh.request_created_at = Some(PAST_WAKE.into());
        assert!(!fresh.effective_snoozed(now_ms_js()));
        assert_eq!(
            thread_woke_at(&fresh, now_ms_js()).as_deref(),
            Some(PAST_WAKE)
        );

        let mut unreadable = q.clone();
        unreadable.request_created_at = Some("invalid".into());
        assert!(!unreadable.effective_snoozed(now_ms_js()));
    }

    #[test]
    fn an_approval_wakes_at_once_even_one_from_before_the_snooze() {
        let f = snoozed(|f| {
            f.request_kind = Some("command".into());
            f.request_created_at = Some(SNOOZED_AT.into());
            f.updated_at = Some("2026-04-10T11:00:00.000Z".into());
        });
        assert!(!f.effective_snoozed(now_ms_js()));
        assert_eq!(
            thread_woke_at(&f, now_ms_js()).as_deref(),
            Some("2026-04-10T11:00:00.000Z")
        );
    }

    #[test]
    fn a_guest_message_wakes_it() {
        let two = snoozed(|f| f.pending_guest_message_count = 2);
        assert!(!two.effective_snoozed(now_ms_js()));
        assert!(snoozed(|f| f.pending_guest_message_count = 0).effective_snoozed(now_ms_js()));
    }

    #[test]
    fn a_completed_run_never_wakes_a_snoozed_thread() {
        let f = snoozed(|f| {
            f.latest_run_status = Some("completed".into());
            f.latest_run_completed = Some("2026-04-10T10:30:00.000Z".into());
        });
        assert!(f.effective_snoozed(now_ms_js()));
        assert_eq!(thread_woke_at(&f, now_ms_js()), None);
    }

    #[test]
    fn a_stale_failure_or_one_with_no_completion_time_does_not_wake_it() {
        let stale = snoozed(|f| {
            f.latest_run_status = Some("failed".into());
            f.latest_run_completed = Some("2026-04-10T08:00:00.000Z".into());
        });
        assert!(stale.effective_snoozed(now_ms_js()));
        assert_eq!(thread_woke_at(&stale, now_ms_js()), None);
        let undated = snoozed(|f| f.latest_run_status = Some("failed".into()));
        assert!(undated.effective_snoozed(now_ms_js()));
        assert_eq!(thread_woke_at(&undated, now_ms_js()), None);
        assert_eq!(undated.failure_edge_at(), FailureEdge::Undated);
    }

    #[test]
    fn a_fresh_failure_wakes_it_at_the_failure_time() {
        let f = snoozed(|f| {
            f.latest_run_status = Some("failed".into());
            f.latest_run_completed = Some(PAST_WAKE.into());
        });
        assert!(!f.effective_snoozed(now_ms_js()));
        assert_eq!(thread_woke_at(&f, now_ms_js()).as_deref(), Some(PAST_WAKE));
    }

    #[test]
    fn an_approval_after_a_stale_failure_wakes_at_the_approval_not_the_failure() {
        let f = snoozed(|f| {
            f.request_kind = Some("command".into());
            f.request_created_at = Some(SNOOZED_AT.into());
            f.latest_run_status = Some("failed".into());
            f.latest_run_completed = Some("2026-04-10T08:00:00.000Z".into());
            f.updated_at = Some("2026-04-10T11:00:00.000Z".into());
        });
        assert!(!f.effective_snoozed(now_ms_js()));
        assert_eq!(
            thread_woke_at(&f, now_ms_js()).as_deref(),
            Some("2026-04-10T11:00:00.000Z")
        );
    }

    #[test]
    fn with_a_fresh_question_and_a_fresh_failure_the_later_one_is_the_wake() {
        let q_first = snoozed(|f| {
            f.request_kind = Some("user_input".into());
            f.request_created_at = Some("2026-04-10T09:30:00.000Z".into());
            f.latest_run_status = Some("failed".into());
            f.latest_run_completed = Some(PAST_WAKE.into());
        });
        assert_eq!(
            thread_woke_at(&q_first, now_ms_js()).as_deref(),
            Some(PAST_WAKE)
        );
        let f_first = snoozed(|f| {
            f.request_kind = Some("user_input".into());
            f.request_created_at = Some(PAST_WAKE.into());
            f.latest_run_status = Some("failed".into());
            f.latest_run_completed = Some("2026-04-10T10:30:00.000Z".into());
        });
        assert_eq!(
            thread_woke_at(&f_first, now_ms_js()).as_deref(),
            Some("2026-04-10T10:30:00.000Z")
        );
    }

    #[test]
    fn an_early_wake_stays_authoritative_after_the_timer() {
        let f = snoozed(|f| {
            f.request_kind = Some("command".into());
            f.updated_at = Some(PAST_WAKE.into());
        });
        let after_timer = parse_iso_ms(FUTURE_WAKE).unwrap();
        assert_eq!(thread_woke_at(&f, after_timer).as_deref(), Some(PAST_WAKE));
    }

    #[test]
    fn state_of_reads_asleep_woken_unseen_woken_seen_and_awake() {
        assert_eq!(
            state_of(&snoozed(|_| {}), now_ms_js()),
            SnoozeState {
                asleep: true,
                woke_at: None,
                chip: false
            }
        );
        let woke = snoozed(|f| {
            f.request_kind = Some("command".into());
            f.updated_at = Some(PAST_WAKE.into());
            f.last_visited_at = Some("2026-04-10T09:30:00.000Z".into());
        });
        assert_eq!(
            state_of(&woke, now_ms_js()),
            SnoozeState {
                asleep: false,
                woke_at: Some(PAST_WAKE.into()),
                chip: true
            }
        );
        let mut seen = woke.clone();
        seen.last_visited_at = Some(PAST_WAKE.into());
        assert!(!state_of(&seen, now_ms_js()).chip);
        seen.last_visited_at = Some("2026-04-10T11:00:00.000Z".into());
        assert!(!state_of(&seen, now_ms_js()).chip);
        assert_eq!(state_of(&shell(), now_ms_js()).signature(), "awake");
    }

    #[test]
    fn next_wake_in_takes_the_earliest_future_timer_and_skips_an_indefinite_one() {
        let a = SnoozeFacts::new(
            Some("2026-04-10T13:00:00.000Z"),
            Some(SNOOZED_AT),
            None,
            None,
            None,
        );
        let b = SnoozeFacts::new(
            Some("2026-04-10T12:30:00.000Z"),
            Some(SNOOZED_AT),
            None,
            None,
            None,
        );
        let c = SnoozeFacts::new(
            Some(INDEFINITE_SNOOZE_UNTIL),
            Some(SNOOZED_AT),
            None,
            None,
            None,
        );
        assert_eq!(
            next_wake_in([&a, &b, &c], now_ms_js()),
            Some(30 * 60 * 1000)
        );
        assert_eq!(next_wake_in([&c], now_ms_js()), None);
        let none: [&SnoozeFacts; 0] = [];
        assert_eq!(next_wake_in(none, now_ms_js()), None);
        let past = SnoozeFacts::new(Some(PAST_WAKE), Some(SNOOZED_AT), None, None, None);
        assert_eq!(next_wake_in([&past], now_ms_js()), None);
    }

    #[test]
    fn from_shell_reads_idle_as_a_completed_latest_run_and_only_failed_is_a_failure() {
        let f = SnoozeFacts::from_shell_fields(
            Some("idle"),
            Some(FUTURE_WAKE),
            Some(SNOOZED_AT),
            Some(PAST_WAKE),
            Some(PAST_WAKE),
            Some(PAST_WAKE),
            None,
            None,
            0,
        );
        assert_eq!(f.latest_run_status.as_deref(), Some("completed"));
        assert!(f.effective_snoozed(now_ms_js()));

        let approval = SnoozeFacts::from_shell_fields(
            Some("waiting"),
            Some(FUTURE_WAKE),
            Some(SNOOZED_AT),
            None,
            Some(PAST_WAKE),
            None,
            Some("command"),
            Some(SNOOZED_AT),
            0,
        );
        assert_eq!(approval.latest_run_status.as_deref(), Some("waiting"));
        assert!(!approval.effective_snoozed(now_ms_js()));

        let failed = SnoozeFacts::from_shell_fields(
            Some("failed"),
            Some(FUTURE_WAKE),
            Some(SNOOZED_AT),
            None,
            None,
            Some(PAST_WAKE),
            None,
            None,
            0,
        );
        assert!(!failed.effective_snoozed(now_ms_js()));
        assert_eq!(
            thread_woke_at(&failed, now_ms_js()).as_deref(),
            Some(PAST_WAKE)
        );
        let done = SnoozeFacts::from_shell_fields(
            Some("completed"),
            Some(FUTURE_WAKE),
            Some(SNOOZED_AT),
            None,
            None,
            Some(PAST_WAKE),
            None,
            None,
            0,
        );
        assert!(done.effective_snoozed(now_ms_js()));
    }

    #[test]
    fn from_row_maps_a_projection_row() {
        let f = SnoozeFacts::from_row(
            Some(FUTURE_WAKE),
            Some(SNOOZED_AT),
            None,
            Some(PAST_WAKE),
            Some(PAST_WAKE),
            Some("user_input"),
            Some("2026-04-10T11:00:00.000Z"),
            Some("completed"),
            Some(PAST_WAKE),
            0,
        );
        assert!(!f.effective_snoozed(now_ms_js()));
        assert_eq!(
            thread_woke_at(&f, now_ms_js()).as_deref(),
            Some("2026-04-10T11:00:00.000Z")
        );
    }

    #[test]
    fn woke_card_dates_the_thread_by_its_turn_and_refuses_a_missing_wake() {
        let run = CompletedRun::new(
            "r1",
            "th-1",
            "Fix it",
            RunOutcome::Failed,
            1_776_081_599_000,
            "",
        );
        let card = woke_card(&run, parse_iso_ms(PAST_WAKE).unwrap()).unwrap();
        assert_eq!(card.run_id, "r1");
        assert_eq!(card.status, RunOutcome::Failed);
        assert_eq!(card.snippet, "");
        let generated = CompletedRun::new("", "th-1", "", RunOutcome::Completed, 1_000, "");
        assert_eq!(woke_card(&generated, 5_000).unwrap().run_id, "th-1:1000");
        assert!(
            woke_card(
                &CompletedRun::new("r", "th-1", "", RunOutcome::Completed, 0, ""),
                5_000
            )
            .is_none()
        );
        assert!(woke_card(&run, 0).is_none());
    }

    fn entry(facts: &SnoozeFacts, title: &str) -> SnoozeEntry {
        SnoozeEntry {
            thread_id: "th-1".into(),
            title: title.into(),
            facts: facts.clone(),
            run: None,
        }
    }

    #[test]
    fn the_watcher_reports_each_change_once_and_a_start_up_observation_reports_the_state() {
        let mut w = SnoozeWatcher::new();
        let s = snoozed(|_| {});
        let first = w.observe(&[entry(&s, "A")], now_ms_js());
        assert_eq!(first.len(), 1);
        assert!(first[0].asleep);
        assert_eq!(first[0].thread_id, "th-1");
        assert!(w.observe(&[entry(&s, "A")], now_ms_js()).is_empty());

        let mut woke = s.clone();
        woke.request_kind = Some("command".into());
        woke.updated_at = Some(PAST_WAKE.into());
        woke.last_visited_at = Some("2026-04-10T09:30:00.000Z".into());
        let woken = w.observe(&[entry(&woke, "A")], now_ms_js());
        assert_eq!(woken.len(), 1);
        assert!(!woken[0].asleep);
        assert_eq!(woken[0].woke_at.as_deref(), Some(PAST_WAKE));
        assert!(!woken[0].seen);
        assert_eq!(
            woken[0].last_visited_at.as_deref(),
            Some("2026-04-10T09:30:00.000Z")
        );

        let mut visited = woke.clone();
        visited.last_visited_at = Some("2026-04-10T11:00:00.000Z".into());
        let seen = w.observe(&[entry(&visited, "A")], now_ms_js());
        assert_eq!(seen.len(), 1);
        assert!(seen[0].seen);

        let cleared = w.observe(&[entry(&shell(), "A")], now_ms_js());
        assert_eq!(cleared.len(), 1);
        assert_eq!(cleared[0].woke_at, None);

        // A thread gone from the snapshot is forgotten, and comes back fresh next time.
        w.observe(&[], now_ms_js());
        assert!(w.observe(&[entry(&shell(), "A")], now_ms_js()).is_empty());
        w.observe(&[], now_ms_js());
        assert_eq!(w.observe(&[entry(&s, "A")], now_ms_js()).len(), 1);
    }

    #[test]
    fn the_watcher_carries_the_thread_as_a_card() {
        let mut w = SnoozeWatcher::new();
        let s = snoozed(|_| {});
        let mut e = entry(&s, "A");
        e.run = Some(CompletedRun::new(
            "r1",
            "th-1",
            "A",
            RunOutcome::Completed,
            1_000,
            "",
        ));
        let first = w.observe(&[e], now_ms_js());
        assert_eq!(first[0].run.as_ref().map(|r| r.run_id.as_str()), Some("r1"));
    }

    #[test]
    fn the_watcher_reports_no_change_for_a_thread_with_no_id() {
        let mut w = SnoozeWatcher::new();
        let mut e = entry(&snoozed(|_| {}), "A");
        e.thread_id = String::new();
        assert!(w.observe(&[e], now_ms_js()).is_empty());
    }
}
