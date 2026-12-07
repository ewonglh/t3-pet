//! The thread shell as the pet's status: a snapshot, then deltas.
//!
//! [`ShellModel`] applies the `orchestration.subscribeShell` stream — `snapshot`, `thread.updated`,
//! `thread.removed`, `synchronized` — and answers the same questions the SQLite poller does:
//! [`ActivityStatus`] for the pet, [`CompletedRun`]s for the card stack, and the [`LiveCard`] for
//! the live thread. Activity follows the poller's priority (waiting > error > done > working >
//! idle); the live card follows the poller's rule too (the latest waiting thread, else the latest
//! running one).
//!
//! The model holds no clock: [`ShellModel::activity`] takes the current time, because "done" and
//! "error" only show for a few seconds. Snoozed threads follow T3's #111 rules through
//! [`t3pet_core::snooze`]: an asleep thread is hidden like a settled one (no card, not unread, not
//! the live card), and its wake is reported through [`ShellModel::snoozed_threads`] and the
//! [`SnoozeWatcher`](t3pet_core::snooze::SnoozeWatcher). The rest of the mapping is the Electron
//! model's.
//!
//! Anything missing from a shell is treated as absent, so a shell from a newer or older T3 build
//! degrades to "no data" rather than failing.

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::Value;

use t3pet_core::PetState;
use t3pet_core::cards::{CompletedRun, LiveCard, LiveState, RunOutcome};
use t3pet_core::snooze::{SnoozeEntry, SnoozeFacts, state_of};

use crate::queries::{ActivityStatus, RECENT_MS, parse_time};

/// A thread's current status: `idle`, a live run status, or a terminal one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThreadStatus {
    Idle,
    Queued,
    Preparing,
    Starting,
    Running,
    Waiting,
    Completed,
    Interrupted,
    Failed,
    Cancelled,
    RolledBack,
    /// A status this build does not know; treated as neither live nor a card.
    Other(String),
}

impl ThreadStatus {
    pub fn parse(value: &str) -> Self {
        match value {
            "idle" => Self::Idle,
            "queued" => Self::Queued,
            "preparing" => Self::Preparing,
            "starting" => Self::Starting,
            "running" => Self::Running,
            "waiting" => Self::Waiting,
            "completed" => Self::Completed,
            "interrupted" => Self::Interrupted,
            "failed" => Self::Failed,
            "cancelled" => Self::Cancelled,
            "rolled_back" => Self::RolledBack,
            other => Self::Other(other.to_owned()),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::Idle => "idle",
            Self::Queued => "queued",
            Self::Preparing => "preparing",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Waiting => "waiting",
            Self::Completed => "completed",
            Self::Interrupted => "interrupted",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::RolledBack => "rolled_back",
            Self::Other(other) => other,
        }
    }

    /// Still going: the run is doing work or about to.
    pub fn is_live(&self) -> bool {
        matches!(
            self,
            Self::Queued | Self::Preparing | Self::Starting | Self::Running | Self::Waiting
        )
    }

    /// Finished with a turn the pet shows a card for. `interrupted`, `cancelled` and `rolled_back`
    /// end a run without one, matching the database poller.
    pub fn is_card(&self) -> bool {
        matches!(self, Self::Completed | Self::Failed)
    }
}

/// The parts of one `ThreadShell` the pet uses, with defaults for anything missing.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ThreadShell {
    pub thread_id: Option<String>,
    pub id: Option<String>,
    pub title: Option<String>,
    pub status: Option<String>,
    pub latest_run_id: Option<String>,
    pub active_run_id: Option<String>,
    pub latest_run_completed_at: Option<String>,
    pub pending_runtime_request: Option<Value>,
    pub parent_thread_id: Option<String>,
    pub parent_thread: Option<String>,
    pub archived_at: Option<Value>,
    pub deleted_at: Option<Value>,
    pub settled_at: Option<String>,
    pub unsettled_at: Option<String>,
    /// Snooze (#111): the timer, when it was set, the last visit, the last activity, and the last
    /// run's completion, as the shell sends them. Missing keys read as no data.
    pub snoozed_until: Option<String>,
    pub snoozed_at: Option<String>,
    pub last_visited_at: Option<String>,
    pub updated_at: Option<String>,
    pub pending_guest_message_count: Option<u32>,
}

impl ThreadShell {
    /// A shell from one stream value; a value that is not an object reads as an empty shell.
    pub fn from_json(value: &Value) -> Self {
        ThreadShell::deserialize(value).unwrap_or_default()
    }
}

/// True for any JSON value Effect would treat as present (`!!value`).
fn is_present(value: &Option<Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Number(number)) => number.as_f64().is_some_and(|n| n != 0.0),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
    }
}

/// A thread is settled when it was settled more recently than it was un-settled, the same rule the
/// database poller uses. Older builds have neither key, which counts as active.
pub fn is_settled(settled_at: Option<&str>, unsettled_at: Option<&str>) -> bool {
    let Some(settled) = parse_time(settled_at) else {
        return false;
    };
    parse_time(unsettled_at).is_none_or(|unsettled| settled > unsettled)
}

/// One thread as the model keeps it: the shell's fields, normalised.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveThread {
    pub thread_id: String,
    pub title: String,
    pub status: ThreadStatus,
    /// The thread's latest run, or its active one when no latest is named.
    pub run_id: Option<String>,
    pub active_run_id: Option<String>,
    /// When the latest run finished, in epoch milliseconds; 0 when it has not.
    pub completed_at_ms: u64,
    pub waiting: bool,
    /// The thread that started this one, when it is a subagent.
    pub parent: Option<String>,
    pub archived: bool,
    pub deleted: bool,
    pub settled: bool,
    /// The snooze facts as the shell sent them, read again at each `now` (#111).
    pub snooze: SnoozeFacts,
}

impl LiveThread {
    pub fn from_shell(shell: &ThreadShell) -> Self {
        let thread_id = shell
            .thread_id
            .clone()
            .or_else(|| shell.id.clone())
            .unwrap_or_default();
        let run_id = shell
            .latest_run_id
            .clone()
            .or_else(|| shell.active_run_id.clone());
        let request = shell.pending_runtime_request.as_ref();
        let request_kind = request
            .and_then(|request| request.get("kind"))
            .and_then(Value::as_str);
        let request_created_at = request
            .and_then(|request| request.get("createdAt"))
            .and_then(Value::as_str);
        let snooze = SnoozeFacts::from_shell_fields(
            shell.status.as_deref(),
            shell.snoozed_until.as_deref(),
            shell.snoozed_at.as_deref(),
            shell.last_visited_at.as_deref(),
            shell.updated_at.as_deref(),
            shell.latest_run_completed_at.as_deref(),
            request_kind,
            request_created_at,
            shell.pending_guest_message_count.unwrap_or(0),
        );
        Self {
            title: shell.title.clone().unwrap_or_default(),
            status: ThreadStatus::parse(shell.status.as_deref().unwrap_or("idle")),
            run_id,
            active_run_id: shell.active_run_id.clone(),
            completed_at_ms: parse_time(shell.latest_run_completed_at.as_deref()).unwrap_or(0),
            waiting: shell.pending_runtime_request.is_some(),
            parent: shell
                .parent_thread_id
                .clone()
                .or_else(|| shell.parent_thread.clone()),
            archived: is_present(&shell.archived_at),
            deleted: is_present(&shell.deleted_at),
            settled: is_settled(shell.settled_at.as_deref(), shell.unsettled_at.as_deref()),
            thread_id,
            snooze,
        }
    }

    /// A thread that can show on the pet or the live card: not archived, deleted, settled or a
    /// subagent's. A subagent waiting on you still shows through its own thread.
    pub fn is_live(&self) -> bool {
        !self.thread_id.is_empty()
            && !self.archived
            && !self.deleted
            && !self.settled
            && self.parent.is_none()
    }

    /// A thread that can show on the pet or the live card right now: [`Self::is_live`] and not
    /// asleep at `now` (#111). An asleep thread is hidden like a settled one; a woken one (a
    /// hand-raise) shows as usual.
    pub fn is_live_at(&self, now: u64) -> bool {
        self.is_live() && !state_of(&self.snooze, now).asleep
    }
}

/// The snapshot item's payload.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShellSnapshot {
    pub snapshot_sequence: u64,
    pub threads: Vec<ThreadShell>,
    pub archived_threads: Vec<ThreadShell>,
}

/// One value from a `Chunk`.
#[derive(Clone, Debug, PartialEq)]
pub enum ShellItem {
    Snapshot(ShellSnapshot),
    ThreadUpdated {
        sequence: Option<u64>,
        thread: Box<ThreadShell>,
        location: Option<String>,
    },
    ThreadRemoved {
        sequence: Option<u64>,
        thread_id: String,
    },
    /// End of the initial catch-up.
    Synchronized,
    /// `project.updated`, `snapshot-required` and anything new: ignored.
    Other(Option<String>),
}

impl ShellItem {
    pub fn parse(value: &Value) -> Self {
        let kind = value
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match kind {
            "snapshot" => {
                let snapshot = value.get("snapshot").unwrap_or(&Value::Null);
                let shells = |key: &str| {
                    snapshot
                        .get(key)
                        .and_then(Value::as_array)
                        .map(|list| list.iter().map(ThreadShell::from_json).collect::<Vec<_>>())
                        .unwrap_or_default()
                };
                Self::Snapshot(ShellSnapshot {
                    snapshot_sequence: snapshot
                        .get("snapshotSequence")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                    threads: shells("threads"),
                    archived_threads: shells("archivedThreads"),
                })
            }
            "thread.updated" => Self::ThreadUpdated {
                sequence: value.get("sequence").and_then(Value::as_u64),
                thread: Box::new(ThreadShell::from_json(
                    value.get("thread").unwrap_or(&Value::Null),
                )),
                location: value
                    .get("location")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            },
            "thread.removed" => Self::ThreadRemoved {
                sequence: value.get("sequence").and_then(Value::as_u64),
                thread_id: value
                    .get("threadId")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
            },
            "synchronized" => Self::Synchronized,
            "" => Self::Other(None),
            other => Self::Other(Some(other.to_owned())),
        }
    }

    /// The `kind`, for a debug log line.
    pub fn kind(&self) -> &str {
        match self {
            Self::Snapshot(_) => "snapshot",
            Self::ThreadUpdated { .. } => "thread.updated",
            Self::ThreadRemoved { .. } => "thread.removed",
            Self::Synchronized => "synchronized",
            Self::Other(Some(kind)) => kind,
            Self::Other(None) => "-",
        }
    }
}

/// The shell list as the pet's status.
#[derive(Clone, Debug)]
pub struct ShellModel {
    threads: HashMap<String, LiveThread>,
    /// Thread ids, most recently updated first.
    order: Vec<String>,
    sequence: u64,
    synchronized: bool,
    recent_ms: u64,
}

impl ShellModel {
    pub fn new() -> Self {
        Self::with_recent_ms(RECENT_MS)
    }

    /// How long "done" or "error" shows after a run finished.
    pub fn with_recent_ms(recent_ms: u64) -> Self {
        Self {
            threads: HashMap::new(),
            order: Vec::new(),
            sequence: 0,
            synchronized: false,
            recent_ms,
        }
    }

    pub fn reset(&mut self) {
        self.threads.clear();
        self.order.clear();
        self.sequence = 0;
        self.synchronized = false;
    }

    pub fn get(&self, thread_id: &str) -> Option<&LiveThread> {
        self.threads.get(thread_id)
    }

    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    pub fn synchronized(&self) -> bool {
        self.synchronized
    }

    /// The run a thread is doing right now, for `run.interrupt`: the active run while its status
    /// is a live one, else nothing to stop.
    pub fn active_run_id(&self, thread_id: &str) -> Option<&str> {
        let thread = self.get(thread_id)?;
        if !thread.status.is_live() {
            return None;
        }
        thread.active_run_id.as_deref().or(thread.run_id.as_deref())
    }

    /// One value from a `Chunk`. Returns the run that just finished, as
    /// [`StatusEvent::RunCompleted`](crate::StatusEvent) wants it, or `None`. The snapshot itself
    /// reports nothing: the runs it holds finished before the pet looked.
    pub fn apply(&mut self, item: &ShellItem) -> Option<CompletedRun> {
        match item {
            ShellItem::Snapshot(snapshot) => {
                self.reset();
                self.sequence = snapshot.snapshot_sequence;
                self.put_all(&snapshot.threads);
                self.put_all(&snapshot.archived_threads);
                None
            }
            ShellItem::ThreadUpdated {
                sequence, thread, ..
            } => {
                if let Some(sequence) = sequence {
                    self.sequence = self.sequence.max(*sequence);
                }
                let thread = LiveThread::from_shell(thread);
                if thread.thread_id.is_empty() {
                    return None;
                }
                let before = self.threads.get(&thread.thread_id).cloned();
                self.threads
                    .insert(thread.thread_id.clone(), thread.clone());
                self.touch(&thread.thread_id);
                self.finished(before.as_ref(), &thread)
            }
            ShellItem::ThreadRemoved {
                sequence,
                thread_id,
            } => {
                if let Some(sequence) = sequence {
                    self.sequence = self.sequence.max(*sequence);
                }
                if !thread_id.is_empty() {
                    self.threads.remove(thread_id);
                    self.order.retain(|id| id != thread_id);
                }
                None
            }
            ShellItem::Synchronized => {
                self.synchronized = true;
                None
            }
            ShellItem::Other(_) => None,
        }
    }

    fn put_all(&mut self, shells: &[ThreadShell]) {
        for shell in shells {
            let thread = LiveThread::from_shell(shell);
            if thread.thread_id.is_empty() {
                continue;
            }
            self.order.push(thread.thread_id.clone());
            self.threads.insert(thread.thread_id.clone(), thread);
        }
    }

    fn touch(&mut self, thread_id: &str) {
        self.order.retain(|id| id != thread_id);
        self.order.insert(0, thread_id.to_owned());
    }

    /// A thread whose latest run just ended, as the poller's `RunCompleted` reports one. The
    /// snippet is empty: the answer text lives in T3's message table, which only the poller reads.
    fn finished(&self, before: Option<&LiveThread>, thread: &LiveThread) -> Option<CompletedRun> {
        if !thread.is_live() || !thread.status.is_card() || thread.completed_at_ms == 0 {
            return None;
        }
        if before.is_some_and(|before| {
            before.run_id == thread.run_id
                && before.completed_at_ms == thread.completed_at_ms
                && before.status == thread.status
        }) {
            return None;
        }
        Some(CompletedRun {
            run_id: thread
                .run_id
                .clone()
                .unwrap_or_else(|| format!("{}:{}", thread.thread_id, thread.completed_at_ms)),
            thread_id: thread.thread_id.clone(),
            title: thread.title.clone(),
            status: if thread.status == ThreadStatus::Failed {
                RunOutcome::Failed
            } else {
                RunOutcome::Completed
            },
            completed_at_ms: thread.completed_at_ms,
            snippet: String::new(),
        })
    }

    /// Live threads in recency order (asleep threads left out: #111).
    pub fn live_threads(&self) -> Vec<&LiveThread> {
        self.order
            .iter()
            .filter_map(|id| self.threads.get(id))
            .filter(|thread| thread.is_live())
            .collect()
    }

    /// Live threads that are not asleep at `now`, in recency order (#111).
    pub fn live_threads_at(&self, now: u64) -> Vec<&LiveThread> {
        self.order
            .iter()
            .filter_map(|id| self.threads.get(id))
            .filter(|thread| thread.is_live_at(now))
            .collect()
    }

    /// Every thread that has ever been snoozed, with its facts, its state right now, and the
    /// thread as a card when its latest run can supply one (for a wake to bring the card back).
    /// This is what a [`SnoozeWatcher`](t3pet_core::snooze::SnoozeWatcher) observes.
    pub fn snoozed_threads(&self, now: u64) -> Vec<SnoozeEntry> {
        self.order
            .iter()
            .filter_map(|id| self.threads.get(id))
            .filter(|thread| thread.snooze.snoozed_until.is_some())
            .map(|thread| SnoozeEntry {
                thread_id: thread.thread_id.clone(),
                title: thread.title.clone(),
                facts: thread.snooze.clone(),
                // The thread as a card, as the Electron model's `cardOf`: any thread with a
                // completion time, whatever its status (a wait still carries the last turn).
                run: (thread.completed_at_ms > 0).then(|| CompletedRun {
                    run_id: thread
                        .run_id
                        .clone()
                        .unwrap_or_else(|| format!("{}:{}", thread.thread_id, thread.completed_at_ms)),
                    thread_id: thread.thread_id.clone(),
                    title: thread.title.clone(),
                    status: if thread.status == ThreadStatus::Failed {
                        RunOutcome::Failed
                    } else {
                        RunOutcome::Completed
                    },
                    completed_at_ms: thread.completed_at_ms,
                    snippet: String::new(),
                }),
            })
            .collect()
    }

    /// The current activity, deduplicated by the caller. `now` decides whether a finished run is
    /// recent enough to flash "done" or "error", and whether a snoozed thread is asleep (#111).
    pub fn activity(&self, now: u64) -> ActivityStatus {
        let threads = self.live_threads_at(now);
        let waiting: Vec<&LiveThread> = threads
            .iter()
            .copied()
            .filter(|thread| thread.waiting && thread.status.is_live())
            .collect();
        let running: Vec<&LiveThread> = threads
            .iter()
            .copied()
            .filter(|thread| thread.status.is_live())
            .collect();
        let recent: Vec<&LiveThread> = threads
            .iter()
            .copied()
            .filter(|thread| thread.status.is_card() && thread.completed_at_ms > 0)
            .filter(|thread| {
                let age = now as i64 - thread.completed_at_ms as i64;
                age <= self.recent_ms as i64 && age > -60_000
            })
            .collect();
        let live = live_of(&waiting, &running);
        let failed = recent
            .iter()
            .find(|thread| thread.status == ThreadStatus::Failed);
        let completed = recent
            .iter()
            .find(|thread| thread.status == ThreadStatus::Completed);

        if let Some(thread) = waiting.first() {
            return ActivityStatus {
                state: PetState::Waiting,
                title: thread.title.clone(),
                count: waiting.len(),
                key: format!("waiting:{}", thread.thread_id),
                thread_id: Some(thread.thread_id.clone()),
                live,
            };
        }
        if let Some(thread) = failed {
            return ActivityStatus {
                state: PetState::Error,
                title: thread.title.clone(),
                count: 1,
                key: format!("error:{}", thread.run_id.as_deref().unwrap_or("")),
                thread_id: Some(thread.thread_id.clone()),
                live,
            };
        }
        if let Some(thread) = completed {
            return ActivityStatus {
                state: PetState::Done,
                title: thread.title.clone(),
                count: 1,
                key: format!("done:{}", thread.run_id.as_deref().unwrap_or("")),
                thread_id: Some(thread.thread_id.clone()),
                live,
            };
        }
        if let Some(thread) = running.first() {
            return ActivityStatus {
                state: PetState::Working,
                title: thread.title.clone(),
                count: running.len(),
                key: format!("working:{}", thread.thread_id),
                thread_id: Some(thread.thread_id.clone()),
                live,
            };
        }
        ActivityStatus {
            state: PetState::Idle,
            title: String::new(),
            count: 0,
            key: "idle".to_owned(),
            thread_id: None,
            live: None,
        }
    }
}

impl Default for ShellModel {
    fn default() -> Self {
        Self::new()
    }
}

/// The live card: the latest waiting thread, else the latest running one. `thread_ids` lists every
/// running or waiting thread, so their older cards can be hidden.
fn live_of(waiting: &[&LiveThread], running: &[&LiveThread]) -> Option<LiveCard> {
    let top = waiting.first().or_else(|| running.first())?;
    let mut thread_ids: Vec<String> = Vec::new();
    for thread in waiting.iter().chain(running.iter()) {
        if !thread_ids.contains(&thread.thread_id) {
            thread_ids.push(thread.thread_id.clone());
        }
    }
    Some(LiveCard {
        state: if waiting.is_empty() {
            LiveState::Working
        } else {
            LiveState::Waiting
        },
        title: top.title.clone(),
        thread_id: Some(top.thread_id.clone()),
        // The active run, for Stop and a Steer; the latest run is only a fallback (a waiting
        // thread can still have one, but a thread whose run has ended is not in this list).
        run_id: top.active_run_id.clone().or_else(|| top.run_id.clone()),
        more: thread_ids.len().saturating_sub(1) as u32,
        subagents: 0, // the shell does not say how many subagents a thread has
        thread_ids,
        thought: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A fixed "now" that tests move by hand.
    const NOW: u64 = 1_795_600_800_000;

    fn iso(ms_ago: u64) -> String {
        crate::queries::format_iso(NOW - ms_ago)
    }

    /// A time `ms` in the future, for a snooze timer still running.
    fn ahead(ms: u64) -> String {
        crate::queries::format_iso(NOW + ms)
    }

    fn item(value: Value) -> ShellItem {
        ShellItem::parse(&value)
    }

    fn model() -> ShellModel {
        let mut model = ShellModel::new();
        model.apply(&item(json!({
            "kind": "snapshot",
            "snapshot": {
                "schemaVersion": 2,
                "snapshotSequence": 100,
                "threads": [
                    { "threadId": "a", "title": "Build the parser", "status": "running", "activeRunId": "ra" },
                    { "threadId": "b", "title": "Write the docs", "status": "idle" },
                    { "threadId": "c", "title": "Old and settled", "status": "completed", "latestRunId": "rc", "latestRunCompletedAt": iso(60_000), "settledAt": iso(1000) },
                    { "threadId": "d", "title": "Archived thread", "status": "running", "archivedAt": iso(1000) },
                ],
                "archivedThreads": [],
            },
        })));
        model
    }

    #[test]
    fn a_snapshot_sets_the_shell_and_activity_follows_waiting_then_done_then_working_then_idle() {
        let model = model();
        assert!(!model.synchronized());
        let activity = model.activity(NOW);
        assert_eq!(activity.state, PetState::Working);
        assert_eq!(activity.thread_id.as_deref(), Some("a"));
        let live = activity.live.expect("a live card");
        assert_eq!(live.state, LiveState::Working);
        assert_eq!(live.thread_ids, ["a"]);
        assert_eq!(live.more, 0);
    }

    #[test]
    fn waiting_on_you_outranks_everything_and_points_the_live_card_at_that_thread() {
        let mut model = model();
        let finished = model.apply(&item(json!({
            "kind": "thread.updated",
            "sequence": 101,
            "thread": {
                "threadId": "b", "title": "Write the docs", "status": "running",
                "activeRunId": "rb", "pendingRuntimeRequest": { "kind": "approval" },
            },
        })));
        assert_eq!(finished, None);
        let activity = model.activity(NOW);
        assert_eq!(activity.state, PetState::Waiting);
        assert_eq!(activity.thread_id.as_deref(), Some("b"));
        assert_eq!(activity.key, "waiting:b");
        let live = activity.live.expect("a live card");
        assert_eq!(live.state, LiveState::Waiting);
        assert_eq!(live.more, 1);
        let mut ids = live.thread_ids;
        ids.sort();
        assert_eq!(ids, ["a", "b"]);
    }

    #[test]
    fn a_thread_update_that_finishes_a_run_reports_it_once_with_a_card_shaped_record() {
        let mut model = model();
        let done = model
            .apply(&item(json!({
                "kind": "thread.updated",
                "sequence": 102,
                "thread": {
                    "threadId": "a", "title": "Build the parser", "status": "completed",
                    "latestRunId": "ra", "latestRunCompletedAt": iso(200),
                },
            })))
            .expect("a finished run");
        assert_eq!(done.run_id, "ra");
        assert_eq!(done.thread_id, "a");
        assert_eq!(done.title, "Build the parser");
        assert_eq!(done.status, RunOutcome::Completed);
        assert_eq!(done.completed_at_ms, NOW - 200);
        assert_eq!(done.snippet, "");

        // The same thread re-sent does not report the run twice.
        assert_eq!(
            model.apply(&item(json!({
                "kind": "thread.updated",
                "sequence": 103,
                "thread": {
                    "threadId": "a", "title": "Build the parser", "status": "completed",
                    "latestRunId": "ra", "latestRunCompletedAt": iso(200),
                },
            }))),
            None
        );
        assert_eq!(model.activity(NOW).state, PetState::Done);
    }

    #[test]
    fn interrupted_and_cancelled_runs_end_without_a_card_and_settled_threads_are_ignored() {
        let mut model = model();
        assert_eq!(
            model.apply(&item(json!({
                "kind": "thread.updated",
                "thread": {
                    "threadId": "a", "title": "x", "status": "cancelled",
                    "latestRunId": "ra", "latestRunCompletedAt": iso(10),
                },
            }))),
            None
        );
        assert_eq!(
            model.apply(&item(json!({
                "kind": "thread.updated",
                "thread": {
                    "threadId": "a", "title": "x", "status": "completed",
                    "latestRunId": "ra", "latestRunCompletedAt": iso(10), "settledAt": iso(5),
                },
            }))),
            None
        );
        assert_eq!(model.activity(NOW).state, PetState::Idle);
    }

    #[test]
    fn a_removed_thread_leaves_the_shell_and_the_status() {
        let mut model = model();
        model.apply(&item(json!({
            "kind": "thread.removed",
            "sequence": 106,
            "location": "active",
            "threadId": "a",
        })));
        assert!(model.get("a").is_none());
        assert_eq!(model.activity(NOW).state, PetState::Idle);
        assert_eq!(model.sequence(), 106);
    }

    #[test]
    fn synchronized_marks_the_end_of_the_catch_up_and_unknown_items_are_ignored() {
        let mut model = model();
        assert_eq!(
            model.apply(&item(json!({ "kind": "project.updated", "project": {} }))),
            None
        );
        assert_eq!(model.apply(&item(json!({ "kind": "something.new" }))), None);
        model.apply(&item(json!({ "kind": "synchronized" })));
        assert!(model.synchronized());
    }

    #[test]
    fn a_later_snapshot_replaces_the_shell_rather_than_merging_into_it() {
        let mut model = model();
        model.apply(&item(json!({
            "kind": "snapshot",
            "snapshot": {
                "snapshotSequence": 200,
                "threads": [
                    { "threadId": "z", "title": "Only one", "status": "running", "activeRunId": "rz" },
                ],
                "archivedThreads": [],
            },
        })));
        assert!(model.get("a").is_none());
        assert_eq!(model.activity(NOW).thread_id.as_deref(), Some("z"));
        assert_eq!(model.sequence(), 200);
    }

    #[test]
    fn subagents_are_folded_into_their_parent_and_never_become_the_live_thread() {
        let mut model = ShellModel::new();
        model.apply(&item(json!({
            "kind": "snapshot",
            "snapshot": {
                "threads": [
                    { "threadId": "p", "title": "Parent", "status": "idle" },
                    { "threadId": "c1", "title": "Child", "status": "running", "activeRunId": "rc", "parentThreadId": "p" },
                ],
                "archivedThreads": [],
            },
        })));
        assert_eq!(model.activity(NOW).state, PetState::Idle);
        assert_eq!(model.live_threads().len(), 1);
        assert!(
            model.get("c1").is_some(),
            "the child is kept, just not live"
        );
    }

    #[test]
    fn is_settled_follows_the_poller_settled_more_recently_than_un_settled() {
        assert!(!is_settled(None, None));
        assert!(is_settled(Some("2026-11-01T00:00:00Z"), None));
        assert!(!is_settled(
            Some("2026-11-01T00:00:00Z"),
            Some("2026-11-02T00:00:00Z")
        ));
        assert!(is_settled(
            Some("2026-11-03T00:00:00Z"),
            Some("2026-11-02T00:00:00Z")
        ));
        assert!(!is_settled(Some("not a time"), None));
    }

    #[test]
    fn a_shell_reads_the_fields_the_pet_uses_with_defaults_for_anything_missing() {
        let shell = ThreadShell::from_json(&json!({
            "threadId": "th-1", "title": "Fix login", "status": "running",
            "activeRunId": "r1", "latestRunCompletedAt": "2026-11-29T10:00:00Z",
            "pendingRuntimeRequest": { "id": "q" },
        }));
        let thread = LiveThread::from_shell(&shell);
        assert_eq!(thread.thread_id, "th-1");
        assert_eq!(thread.run_id.as_deref(), Some("r1"));
        assert!(thread.waiting);
        assert_eq!(thread.status, ThreadStatus::Running);
        assert_eq!(
            thread.completed_at_ms,
            parse_time(Some("2026-11-29T10:00:00Z")).unwrap()
        );

        let empty = LiveThread::from_shell(&ThreadShell::from_json(&json!({})));
        assert_eq!(empty.thread_id, "");
        assert_eq!(empty.status, ThreadStatus::Idle);
        assert_eq!(empty.completed_at_ms, 0);
        assert!(!empty.is_live());
    }

    #[test]
    fn is_live_skips_archived_deleted_settled_and_subagent_threads() {
        let base = || LiveThread {
            thread_id: "a".to_owned(),
            title: String::new(),
            status: ThreadStatus::Idle,
            run_id: None,
            active_run_id: None,
            completed_at_ms: 0,
            waiting: false,
            parent: None,
            archived: false,
            deleted: false,
            settled: false,
            snooze: SnoozeFacts::default(),
        };
        assert!(base().is_live());
        assert!(
            !LiveThread {
                archived: true,
                ..base()
            }
            .is_live()
        );
        assert!(
            !LiveThread {
                deleted: true,
                ..base()
            }
            .is_live()
        );
        assert!(
            !LiveThread {
                settled: true,
                ..base()
            }
            .is_live()
        );
        assert!(
            !LiveThread {
                parent: Some("p".to_owned()),
                ..base()
            }
            .is_live()
        );
    }

    #[test]
    fn the_live_card_carries_the_active_run_for_stop_and_steer() {
        let model = model();
        let live = model.activity(NOW).live.expect("a live card");
        assert_eq!(live.thread_id.as_deref(), Some("a"));
        assert_eq!(
            live.run_id.as_deref(),
            Some("ra"),
            "the working thread's active run"
        );

        // A thread that has finished is not the live card, so no run id leaks from an old turn.
        let mut done = model;
        done.apply(&item(json!({
            "kind": "thread.updated",
            "thread": {
                "threadId": "a", "title": "Build the parser", "status": "completed",
                "latestRunId": "ra", "latestRunCompletedAt": iso(100),
            },
        })));
        assert_eq!(done.activity(NOW).live, None);
    }

    #[test]
    fn active_run_id_returns_the_active_run_only_while_the_thread_is_doing_a_live_run() {
        let mut model = ShellModel::new();
        model.apply(&item(json!({
            "kind": "snapshot",
            "snapshot": {
                "threads": [
                    { "threadId": "a", "title": "Run", "status": "running", "activeRunId": "ra" },
                    { "threadId": "b", "title": "Done", "status": "completed", "latestRunId": "rb" },
                ],
                "archivedThreads": [],
            },
        })));
        assert_eq!(model.active_run_id("a"), Some("ra"));
        assert_eq!(model.active_run_id("b"), None);
        assert_eq!(model.active_run_id("missing"), None);
    }

    #[test]
    fn a_finished_run_without_a_run_id_gets_one_from_the_thread_and_its_time() {
        let mut model = ShellModel::new();
        model.apply(&item(json!({
            "kind": "thread.updated",
            "thread": {
                "threadId": "a", "title": "Work", "status": "failed",
                "latestRunCompletedAt": iso(1000),
            },
        })));
        let run = model
            .apply(&item(json!({
                "kind": "thread.updated",
                "thread": {
                    "threadId": "a", "title": "Work", "status": "failed",
                    "latestRunCompletedAt": iso(500),
                },
            })))
            .expect("a second failure is a new run");
        assert_eq!(run.run_id, format!("a:{}", NOW - 500));
        assert_eq!(run.status, RunOutcome::Failed);
        assert_eq!(model.activity(NOW).key, "error:");
        assert_eq!(model.activity(NOW).state, PetState::Error);
    }

    #[test]
    fn an_old_finished_run_is_no_flash_but_is_still_reported() {
        let mut model = ShellModel::new();
        let run = model
            .apply(&item(json!({
                "kind": "thread.updated",
                "thread": {
                    "threadId": "a", "title": "Work", "status": "completed",
                    "latestRunId": "r1", "latestRunCompletedAt": iso(60_000),
                },
            })))
            .expect("a finished run");
        assert_eq!(run.run_id, "r1");
        assert_eq!(model.activity(NOW).state, PetState::Idle);
    }

    #[test]
    fn an_unknown_status_is_neither_live_nor_a_card() {
        let mut model = ShellModel::new();
        model.apply(&item(json!({
            "kind": "thread.updated",
            "thread": {
                "threadId": "a", "title": "Work", "status": "teleporting",
                "latestRunId": "r1", "latestRunCompletedAt": iso(100),
            },
        })));
        assert_eq!(
            model.get("a").map(|t| t.status.clone()),
            Some(ThreadStatus::Other("teleporting".to_owned()))
        );
        assert_eq!(model.activity(NOW).state, PetState::Idle);
    }

    #[test]
    fn an_asleep_thread_is_hidden_from_the_live_card_and_the_status() {
        let mut model = ShellModel::new();
        model.apply(&item(json!({
            "kind": "snapshot",
            "snapshot": {
                "schemaVersion": 2,
                "snapshotSequence": 100,
                "threads": [
                    {
                        "threadId": "sleep", "title": "Asleep", "status": "idle",
                        "snoozedUntil": ahead(3_600_000), "snoozedAt": iso(60_000),
                    },
                ],
                "archivedThreads": [],
            },
        })));
        // Asleep: nothing on the pet or the live card.
        assert_eq!(model.activity(NOW).state, PetState::Idle);
        assert!(model.live_threads_at(NOW).is_empty());
        let entries = model.snoozed_threads(NOW);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].thread_id, "sleep");

        // Past the timer it wakes, and the same thread shows as idle (no card, no live card).
        let later = NOW + 3_700_000;
        assert_eq!(model.live_threads_at(later).len(), 1);
    }

    #[test]
    fn a_new_question_after_the_snooze_wakes_a_thread_and_carries_a_card() {
        let mut model = ShellModel::new();
        model.apply(&item(json!({
            "kind": "snapshot",
            "snapshot": {
                "schemaVersion": 2,
                "snapshotSequence": 100,
                "threads": [
                    {
                        "threadId": "q", "title": "Answered", "status": "waiting",
                        "snoozedUntil": ahead(3_600_000), "snoozedAt": iso(60_000),
                        "latestRunId": "rq", "latestRunCompletedAt": iso(120_000),
                        "pendingRuntimeRequest": { "kind": "user_input", "createdAt": iso(30_000) },
                    },
                ],
                "archivedThreads": [],
            },
        })));
        let entry = &model.snoozed_threads(NOW)[0];
        let state = state_of(&entry.facts, NOW);
        assert!(!state.asleep, "a newer question wakes the thread");
        assert_eq!(state.woke_at.as_deref(), Some(iso(30_000).as_str()));
        assert!(entry.run.is_some(), "the wake has a card to bring back");
    }
}
