//! Watches T3's state database on a background thread and reports what changed.
//!
//! One thread per source, woken by a condvar, so a poll never touches the frame thread and no
//! async runtime is needed for Phase 2-3.
//!
//! shortcut: SQLite polling is the only wired source; the optional WebSocket live source is in
//! `crate::live` and is wired into the app in a later phase.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::Connection;

use t3pet_core::cards::CompletedRun;
use t3pet_core::snooze::{SnoozeChange, SnoozeEntry, SnoozeWatcher};

use crate::open_read_only;
use crate::queries::{ActivityStatus, Queries, asleep_set};

/// How often to look again while T3's database is missing.
const DEMO_RECHECK_MS: u64 = 5_000;
/// A failed read is not fatal: the database is reopened and read again after this.
const RETRY_MS: u64 = 3_000;

/// Which reader is working: T3 normally, no T3 data found, or data found but unreadable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceMode {
    Demo,
    Live,
    Error,
}

/// What a command over the live socket was: Stop, a sent message, or a settle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandKind {
    Stop,
    Send,
    Settle,
    Snooze,
}

/// The outcome of one live command, reported once the socket answered, refused, or timed out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandOutcome {
    pub kind: CommandKind,
    /// The thread the command was for, so the card that asked can clear its busy state.
    pub thread_id: String,
    /// The run a settle was asked for. A thread can have two settles waiting, one per run, so the
    /// thread alone does not say which card this answers. `None` for Stop and Send.
    pub run_id: Option<String>,
    pub ok: bool,
    /// A short reason for the card when `ok` is false. Never the token or a message body.
    pub error: Option<String>,
}

impl CommandOutcome {
    pub fn refused(
        kind: CommandKind,
        thread_id: impl Into<String>,
        error: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            thread_id: thread_id.into(),
            run_id: None,
            ok: false,
            error: Some(error.into()),
        }
    }

    /// Names the run a settle was for.
    pub fn for_run(mut self, run_id: Option<String>) -> Self {
        self.run_id = run_id;
        self
    }
}

/// One change worth waking the overlay for.
#[derive(Clone, Debug, PartialEq)]
pub enum StatusEvent {
    /// The current activity, deduplicated; `None` means there is no data (demo or error mode).
    Activity(Option<ActivityStatus>),
    /// A finished run, oldest first, each reported once.
    RunCompleted(CompletedRun),
    Mode(SourceMode),
    /// A live command's answer. Only the live source emits these; the poller cannot write.
    Command(CommandOutcome),
    /// A thread went to sleep, woke, or stopped being snoozed (#111). See
    /// [`SnoozeChange`](t3pet_core::snooze::SnoozeChange).
    Snooze(SnoozeChange),
}

/// What the background thread needs from its handle.
struct Control {
    stopped: bool,
    poll_ms: u64,
    latest_title: String,
}

struct Shared {
    control: Mutex<Control>,
    wake: Condvar,
}

fn lock(shared: &Shared) -> MutexGuard<'_, Control> {
    shared.control.lock().unwrap_or_else(|e| e.into_inner())
}

/// A read-only connection plus the queries prepared for its schema.
struct Reader {
    conn: Connection,
    queries: Queries,
}

impl Reader {
    fn read(&mut self, now: u64) -> rusqlite::Result<Poll> {
        // Snooze first (#111): an asleep thread is not a card or the live thread, and both reads
        // filter it out. Read once and pass the asleep set down, so one poll scans the snoozed
        // list once (#210).
        let snoozes = self.queries.snooze_state(&self.conn, now)?;
        let asleep = asleep_set(&snoozes, now);
        let status = self
            .queries
            .compute_status(&self.conn, now, Some(&asleep))?;
        let runs = self.queries.finished_runs(&self.conn, now, Some(&asleep))?;
        let title = self.queries.latest_title(&self.conn);
        Ok(Poll {
            status,
            runs,
            title,
            snoozes,
            now,
        })
    }
}

/// One successful poll's payload.
struct Poll {
    status: ActivityStatus,
    runs: Vec<CompletedRun>,
    title: String,
    snoozes: Vec<SnoozeEntry>,
    /// The clock the whole poll read at, so the snooze state is judged at the same instant.
    now: u64,
}

/// Polls T3 Code's state database read-only and emits [`StatusEvent`]s.
pub struct SqliteStatusPoller {
    shared: Arc<Shared>,
    events: Receiver<StatusEvent>,
    worker: Option<JoinHandle<()>>,
}

impl SqliteStatusPoller {
    /// Starts polling `db_path` every `poll_ms`. The first read happens at once, and reports the
    /// runs finished in the last 24 hours, so runs from while the pet was closed still arrive.
    pub fn start(db_path: impl Into<PathBuf>, poll_ms: u64) -> Self {
        let shared = Arc::new(Shared {
            control: Mutex::new(Control {
                stopped: false,
                poll_ms: poll_ms.max(1),
                latest_title: String::new(),
            }),
            wake: Condvar::new(),
        });
        let (sender, events) = mpsc::channel();
        let path = db_path.into();
        let worker = {
            let shared = Arc::clone(&shared);
            thread::Builder::new()
                .name("t3pet-status".to_owned())
                .spawn(move || run(shared, path, sender))
                .expect("to start the status poll thread")
        };
        Self {
            shared,
            events,
            worker: Some(worker),
        }
    }

    /// Every event since the last call.
    pub fn drain(&self) -> Vec<StatusEvent> {
        self.events.try_iter().collect()
    }

    /// The newest thread title seen, for the bubble caption of the demo hotkeys.
    pub fn latest_title(&self) -> String {
        lock(&self.shared).latest_title.clone()
    }

    /// Changes the cadence while running; the next poll starts at once instead of waiting out the
    /// old interval. Zero is not a cadence and is ignored.
    pub fn set_poll_ms(&self, ms: u64) {
        if ms == 0 {
            return;
        }
        lock(&self.shared).poll_ms = ms;
        self.shared.wake.notify_all();
    }

    /// Stops the thread and releases the database file.
    pub fn stop(&mut self) {
        lock(&self.shared).stopped = true;
        self.shared.wake.notify_all();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for SqliteStatusPoller {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run(shared: Arc<Shared>, db_path: PathBuf, events: Sender<StatusEvent>) {
    let mut reader: Option<Reader> = None;
    let mut known: HashSet<String> = HashSet::new();
    let mut last_activity: Option<Option<ActivityStatus>> = None;
    let mut last_mode: Option<SourceMode> = None;
    let mut snooze = SnoozeWatcher::new();
    loop {
        if lock(&shared).stopped {
            return;
        }

        let (mode, poll) = poll_once(&mut reader, &db_path);
        if last_mode != Some(mode) {
            last_mode = Some(mode);
            let _ = events.send(StatusEvent::Mode(mode));
        }
        let next_ms = match mode {
            // Read the cadence now, so a change made during the read takes effect at once.
            SourceMode::Live => lock(&shared).poll_ms,
            SourceMode::Demo => DEMO_RECHECK_MS,
            SourceMode::Error => RETRY_MS,
        };
        match poll {
            Some(Poll {
                status,
                runs,
                title,
                snoozes,
                now,
            }) => {
                if !title.is_empty() {
                    lock(&shared).latest_title = title;
                }
                // Snooze before the runs and the activity (#111): a wake brings its card back, and
                // an asleep thread is already filtered out of both.
                publish_snooze(&events, &mut snooze, &snoozes, now);
                publish_runs(&events, &mut known, &runs);
                publish_activity(&events, &mut last_activity, Some(status));
            }
            None => publish_activity(&events, &mut last_activity, None),
        }

        let control = lock(&shared);
        if control.stopped {
            return;
        }
        let (control, _) = shared
            .wake
            .wait_timeout(control, Duration::from_millis(next_ms))
            .unwrap_or_else(|e| e.into_inner());
        if control.stopped {
            return;
        }
    }
}

fn poll_once(reader: &mut Option<Reader>, db_path: &Path) -> (SourceMode, Option<Poll>) {
    if !db_path.is_file() {
        *reader = None; // demo mode: no reader of a file that is gone
        return (SourceMode::Demo, None);
    }
    if reader.is_none() {
        *reader = open_read_only(db_path)
            .and_then(|conn| Queries::for_connection(&conn).map(|queries| Reader { conn, queries }))
            .ok();
    }
    let poll = reader
        .as_mut()
        .and_then(|reader| reader.read(now_ms()).ok());
    match poll {
        Some(poll) => (SourceMode::Live, Some(poll)),
        // A bad read is not fatal: the database is reopened on the next poll.
        None => {
            *reader = None;
            (SourceMode::Error, None)
        }
    }
}

fn publish_snooze(
    events: &Sender<StatusEvent>,
    watcher: &mut SnoozeWatcher,
    entries: &[SnoozeEntry],
    now: u64,
) {
    for change in watcher.observe(entries, now) {
        let _ = events.send(StatusEvent::Snooze(change));
    }
}

fn publish_runs(events: &Sender<StatusEvent>, known: &mut HashSet<String>, runs: &[CompletedRun]) {
    let previous = std::mem::replace(known, runs.iter().map(|r| r.run_id.clone()).collect());
    for run in runs.iter().rev() {
        if !previous.contains(&run.run_id) {
            let _ = events.send(StatusEvent::RunCompleted(run.clone()));
        }
    }
}

fn publish_activity(
    events: &Sender<StatusEvent>,
    last: &mut Option<Option<ActivityStatus>>,
    activity: Option<ActivityStatus>,
) {
    if last.as_ref() == Some(&activity) {
        return;
    }
    *last = Some(activity.clone());
    let _ = events.send(StatusEvent::Activity(activity));
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    use rusqlite::params;

    fn temp_db(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "t3pet-poller-{name}-{}-{nanos}.sqlite",
            std::process::id()
        ))
    }

    fn iso_ago(ms_ago: u64) -> String {
        crate::queries::format_iso(now_ms().saturating_sub(ms_ago))
    }

    /// A throwaway database with one thread and one finished run; never real T3 data.
    fn write_db(path: &Path) {
        let db = Connection::open(path).unwrap();
        db.execute_batch(
            "CREATE TABLE orchestration_v2_projection_threads
               (thread_id TEXT, title TEXT, archived_at TEXT, deleted_at TEXT);
             CREATE TABLE orchestration_v2_projection_runs
               (run_id TEXT, thread_id TEXT, status TEXT, requested_at TEXT, completed_at TEXT);
             CREATE TABLE orchestration_v2_projection_runtime_requests
               (thread_id TEXT, created_at TEXT, status TEXT);
             CREATE TABLE orchestration_v2_projection_messages
               (run_id TEXT, role TEXT, streaming INTEGER, created_at TEXT, payload_json TEXT);",
        )
        .unwrap();
        db.execute(
            "INSERT INTO orchestration_v2_projection_threads (thread_id, title) VALUES ('th-1', 'Fix login redirect')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO orchestration_v2_projection_runs VALUES ('r1', 'th-1', 'completed', ?1, ?2)",
            params![iso_ago(60_000), iso_ago(1000)],
        )
        .unwrap();
    }

    /// Drains until `done` holds or five seconds pass.
    fn collect_until(
        poller: &SqliteStatusPoller,
        mut done: impl FnMut(&[StatusEvent]) -> bool,
    ) -> Vec<StatusEvent> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut events = Vec::new();
        while Instant::now() < deadline {
            events.extend(poller.drain());
            if done(&events) {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        events
    }

    #[test]
    fn a_missing_database_is_demo_mode_with_no_activity() {
        let missing = temp_db("missing");
        let mut poller = SqliteStatusPoller::start(&missing, 20);
        let events = collect_until(&poller, |events| events.len() >= 2);
        assert!(events.contains(&StatusEvent::Mode(SourceMode::Demo)));
        assert!(events.contains(&StatusEvent::Activity(None)));
        assert!(!missing.exists(), "the poller must not create a database");
        poller.stop();
    }

    #[test]
    fn a_finished_run_is_reported_once_with_its_card_fields() {
        let path = temp_db("run");
        write_db(&path);
        let mut poller = SqliteStatusPoller::start(&path, 50);
        poller.set_poll_ms(20);
        let events = collect_until(&poller, |events| {
            events
                .iter()
                .any(|e| matches!(e, StatusEvent::RunCompleted(_)))
        });
        assert!(events.contains(&StatusEvent::Mode(SourceMode::Live)));
        let runs: Vec<CompletedRun> = events
            .into_iter()
            .filter_map(|e| match e {
                StatusEvent::RunCompleted(run) => Some(run),
                _ => None,
            })
            .collect();
        assert_eq!(runs.len(), 1, "each run is reported once");
        assert_eq!(runs[0].run_id, "r1");
        assert_eq!(runs[0].thread_id, "th-1");
        assert_eq!(runs[0].title, "Fix login redirect");
        assert_eq!(runs[0].snippet, "");
        assert_eq!(poller.latest_title(), "Fix login redirect");

        // A second poll reports nothing new.
        thread::sleep(Duration::from_millis(100));
        assert!(
            !poller
                .drain()
                .iter()
                .any(|e| matches!(e, StatusEvent::RunCompleted(_))),
            "the same run must not be reported twice"
        );
        poller.stop();
        let _ = std::fs::remove_file(path);
    }

    /// A database with a `payload_json` column and one asleep thread beside one live thread.
    fn write_snooze_db(path: &Path) {
        let db = Connection::open(path).unwrap();
        db.execute_batch(
            "CREATE TABLE orchestration_v2_projection_threads
               (thread_id TEXT, title TEXT, archived_at TEXT, deleted_at TEXT, payload_json TEXT);
             CREATE TABLE orchestration_v2_projection_runs
               (run_id TEXT, thread_id TEXT, status TEXT, requested_at TEXT, completed_at TEXT);
             CREATE TABLE orchestration_v2_projection_runtime_requests
               (thread_id TEXT, created_at TEXT, status TEXT, kind TEXT);
             CREATE TABLE orchestration_v2_projection_messages
               (run_id TEXT, role TEXT, streaming INTEGER, created_at TEXT, payload_json TEXT);",
        )
        .unwrap();
        db.execute(
            "INSERT INTO orchestration_v2_projection_threads VALUES ('th-sleep', 'Asleep', NULL, NULL, ?1)",
            params![
                serde_json::json!({
                    "snoozedUntil": crate::queries::format_iso(now_ms() + 3_600_000),
                    "snoozedAt": iso_ago(60_000),
                })
                .to_string()
            ],
        )
        .unwrap();
        db.execute(
            "INSERT INTO orchestration_v2_projection_threads VALUES ('th-live', 'Live', NULL, NULL, '{}')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO orchestration_v2_projection_runs VALUES ('r-live', 'th-live', 'completed', ?1, ?2)",
            params![iso_ago(60_000), iso_ago(1000)],
        )
        .unwrap();
        db.execute(
            "INSERT INTO orchestration_v2_projection_runs VALUES ('r-sleep', 'th-sleep', 'completed', ?1, ?2)",
            params![iso_ago(60_000), iso_ago(2000)],
        )
        .unwrap();
    }

    #[test]
    fn the_poller_reports_a_sleep_and_filters_the_asleep_thread_from_the_cards() {
        let path = temp_db("snooze");
        write_snooze_db(&path);
        let mut poller = SqliteStatusPoller::start(&path, 20);
        // One pass, so no event is consumed by a partial wait.
        let events = collect_until(&poller, |events| {
            events.iter().any(|e| matches!(e, StatusEvent::Snooze(_)))
                && events
                    .iter()
                    .any(|e| matches!(e, StatusEvent::RunCompleted(_)))
        });
        let changes: Vec<t3pet_core::snooze::SnoozeChange> = events
            .iter()
            .filter_map(|e| match e {
                StatusEvent::Snooze(change) => Some(change.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(changes.len(), 1, "the sleep is reported once");
        assert!(changes[0].asleep);
        assert_eq!(changes[0].thread_id, "th-sleep");

        // The asleep thread's run never became a card; the live one did.
        let runs: Vec<String> = events
            .into_iter()
            .filter_map(|e| match e {
                StatusEvent::RunCompleted(run) => Some(run.run_id),
                _ => None,
            })
            .collect();
        assert_eq!(runs, ["r-live"], "the asleep thread's card is left out");
        poller.stop();
        let _ = std::fs::remove_file(path);
    }
}
