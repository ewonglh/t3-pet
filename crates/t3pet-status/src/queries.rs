//! Turns T3's state database into one pet status, plus the finished runs that become cards.
//!
//! Every table and column name T3 owns lives here. The caller opens the database read-only (see
//! [`crate::open_read_only`]); this module only runs SELECTs.

use std::collections::{HashMap, HashSet, VecDeque};

use rusqlite::{Connection, OptionalExtension, params};

use t3pet_core::PetState;
use t3pet_core::cards::{CompletedRun, LiveCard, LiveState, RunOutcome};
use t3pet_core::snooze::{SnoozeEntry, SnoozeFacts, state_of};

/// How long "done" or "error" stays up after a run finishes.
pub const RECENT_MS: u64 = 6_000;
/// "running" rows left behind by a crash are ignored after this.
const STALE_RUN_MS: u64 = 6 * 60 * 60 * 1000;
/// A thought line that stopped changing this long ago reads as stuck (#195).
const THOUGHT_MAX_AGE_MS: u64 = 60 * 1000;
/// How far back completed runs are reported at start-up.
pub const LOOKBACK_MS: u64 = 24 * 60 * 60 * 1000;
/// Cards held; matches the card store's cap.
const MAX_CARD_RUNS: usize = 20;
const SNIPPET_MAX: usize = 160;
/// Finished answers are remembered per run, up to this many.
const SNIPPET_CACHE: usize = 200;

// Threads that still exist. A run whose thread is missing counts as live (older builds had none).
const LIVE: &str = "t.thread_id IS NULL OR (t.archived_at IS NULL AND t.deleted_at IS NULL)";

const SUBAGENTS: &str = "orchestration_v2_projection_subagents";
const SUB_DONE: &str = "('completed', 'failed', 'cancelled', 'interrupted', 'rolled_back')";

/// A thread T3 has settled: settled more recently than it was un-settled. Needs `payload_json`; a
/// build without it counts every thread as active, so this keeps working across versions.
fn settled_now(alias: &str) -> String {
    format!(
        "(json_extract({alias}.payload_json, '$.settledAt') IS NOT NULL \
         AND (json_extract({alias}.payload_json, '$.unsettledAt') IS NULL \
           OR json_extract({alias}.payload_json, '$.settledAt') \
             > json_extract({alias}.payload_json, '$.unsettledAt')))"
    )
}

fn not_settled(has_payload: bool) -> String {
    if has_payload {
        format!("AND NOT {}", settled_now("t"))
    } else {
        String::new()
    }
}

/// A subagent's runs belong to its parent: no card, no flash, not the live thread.
fn not_subagent(has_subagents: bool, column: &str) -> String {
    if has_subagents {
        format!("AND NOT EXISTS (SELECT 1 FROM {SUBAGENTS} c WHERE c.child_thread_id = {column})")
    } else {
        String::new()
    }
}

/// Every query, built for the schema this T3 build has.
struct Sql {
    running: String,
    busy: Option<String>,
    pending: String,
    finished: String,
    cards: String,
    answer: String,
    thought: String,
    latest_title: String,
    /// The snoozed threads and their facts (#111). `None` when the build has no `payload_json`.
    snoozes: Option<String>,
}

/// Snoozed ("asleep") threads (#111): T3 Code hides a thread until a timer (or a hand-raise) wakes
/// it. The pet treats one like a settled thread. SQL cannot express the rules (they compare
/// several timestamps and a request kind), so the few threads that have a snooze are read as facts
/// and filtered in Rust with [`t3pet_core::snooze`]. One query over the snoozed threads only, so a
/// database with no snoozes costs nothing extra. A build without the runtime-request kind column
/// reads a NULL there, which counts as no request, so older schemas keep working.
fn snooze_sql(has_kind: bool) -> String {
    let kind = if has_kind { "q.kind" } else { "NULL" };
    let live_request = "q.thread_id = t.thread_id AND q.status = 'pending'
        AND EXISTS (SELECT 1 FROM orchestration_v2_projection_runs rr
          WHERE rr.thread_id = q.thread_id AND rr.status = 'running')";
    format!(
        "SELECT t.thread_id, t.title,
           json_extract(t.payload_json, '$.snoozedUntil') AS snoozed_until,
           json_extract(t.payload_json, '$.snoozedAt') AS snoozed_at,
           json_extract(t.payload_json, '$.lastVisitedAt') AS last_visited_at,
           json_extract(t.payload_json, '$.updatedAt') AS updated_at,
           json_extract(t.payload_json, '$.latestRunCompletedAt') AS latest_run_completed_at,
           json_extract(t.payload_json, '$.pendingGuestMessageCount') AS guest_count,
           (SELECT {kind} FROM orchestration_v2_projection_runtime_requests q
             WHERE {live_request} ORDER BY q.created_at DESC LIMIT 1) AS request_kind,
           (SELECT q.created_at FROM orchestration_v2_projection_runtime_requests q
             WHERE {live_request} ORDER BY q.created_at DESC LIMIT 1) AS request_created_at,
           (SELECT r.run_id FROM orchestration_v2_projection_runs r
             WHERE r.thread_id = t.thread_id ORDER BY r.requested_at DESC LIMIT 1) AS run_id,
           (SELECT r.status FROM orchestration_v2_projection_runs r
             WHERE r.thread_id = t.thread_id ORDER BY r.requested_at DESC LIMIT 1) AS run_status,
           (SELECT r.completed_at FROM orchestration_v2_projection_runs r
             WHERE r.thread_id = t.thread_id ORDER BY r.requested_at DESC LIMIT 1) AS run_completed_at
         FROM orchestration_v2_projection_threads t
         WHERE json_extract(t.payload_json, '$.snoozedUntil') IS NOT NULL"
    )
}

impl Sql {
    fn new(has_subagents: bool, has_payload: bool, has_requests: bool, has_kind: bool) -> Self {
        let settled = not_settled(has_payload);
        let no_subagent = not_subagent(has_subagents, "r.thread_id");
        Self {
            running: format!(
                "SELECT r.run_id, r.thread_id, r.requested_at, t.title
                 FROM orchestration_v2_projection_runs r
                 LEFT JOIN orchestration_v2_projection_threads t ON t.thread_id = r.thread_id
                 WHERE r.status = 'running' AND ({LIVE}) {no_subagent} {settled}
                 ORDER BY r.requested_at DESC"
            ),
            // Parents whose subagents are still running, whether or not their own run has ended.
            busy: has_subagents.then(|| {
                let no_subagent = not_subagent(has_subagents, "s.thread_id");
                format!(
                    "SELECT s.thread_id, MAX(s.started_at) AS started_at, COUNT(*) AS n, t.title
                     FROM {SUBAGENTS} s
                     LEFT JOIN orchestration_v2_projection_threads t ON t.thread_id = s.thread_id
                     WHERE s.completed_at IS NULL AND s.status NOT IN {SUB_DONE} AND ({LIVE})
                       {no_subagent} {settled}
                     GROUP BY s.thread_id ORDER BY MAX(s.started_at) DESC"
                )
            }),
            pending: if has_requests {
                format!(
                    "SELECT q.thread_id, q.created_at, t.title
                 FROM orchestration_v2_projection_runtime_requests q
                 LEFT JOIN orchestration_v2_projection_threads t ON t.thread_id = q.thread_id
                 WHERE q.status = 'pending' AND ({LIVE}) {settled}
                   AND EXISTS (SELECT 1 FROM orchestration_v2_projection_runs r
                     WHERE r.thread_id = q.thread_id AND r.status = 'running')
                 ORDER BY q.created_at DESC"
                )
            } else {
                "SELECT NULL, NULL, NULL WHERE 0".to_owned()
            },
            finished: format!(
                "SELECT r.run_id, r.thread_id, r.status, r.completed_at, t.title
                 FROM orchestration_v2_projection_runs r
                 LEFT JOIN orchestration_v2_projection_threads t ON t.thread_id = r.thread_id
                 WHERE r.status IN ('completed', 'failed') AND r.completed_at IS NOT NULL
                   {no_subagent} {settled}
                 ORDER BY r.completed_at DESC LIMIT 5"
            ),
            // completed_at is an ISO string in UTC, so comparing it as text sorts correctly.
            cards: format!(
                "SELECT r.run_id, r.thread_id, r.status, r.completed_at, t.title
                 FROM orchestration_v2_projection_runs r
                 JOIN orchestration_v2_projection_threads t ON t.thread_id = r.thread_id
                 WHERE r.status IN ('completed', 'failed') AND r.completed_at >= ?1
                   AND t.archived_at IS NULL AND t.deleted_at IS NULL {no_subagent} {settled}
                 ORDER BY r.completed_at DESC LIMIT ?2"
            ),
            // A run has many assistant messages; the last finished one is the answer.
            answer: "SELECT json_extract(payload_json, '$.text') AS text
                 FROM orchestration_v2_projection_messages
                 WHERE run_id = ?1 AND role = 'assistant' AND streaming = 0
                   AND json_extract(payload_json, '$.text') IS NOT NULL
                 ORDER BY created_at DESC LIMIT 1"
                .to_owned(),
            // The first 200 characters only: the display cuts it to one line.
            thought:
                "SELECT substr(json_extract(payload_json, '$.text'), 1, 200) AS text, updated_at
                 FROM orchestration_v2_projection_turn_items
                 WHERE run_id = ?1 AND type = 'reasoning' ORDER BY ordinal DESC LIMIT 1"
                    .to_owned(),
            latest_title: format!(
                "SELECT t.title FROM orchestration_v2_projection_threads t
                 WHERE t.archived_at IS NULL AND t.deleted_at IS NULL
                   AND t.title IS NOT NULL AND t.title != '' {settled}
                 ORDER BY t.rowid DESC LIMIT 1"
            ),
            snoozes: (has_payload && has_requests).then(|| snooze_sql(has_kind)),
        }
    }
}

/// What the pet shows and, separately, the thread for its live card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityStatus {
    /// One of `Idle`, `Working`, `Waiting`, `Done` or `Error`.
    pub state: PetState,
    pub title: String,
    /// Threads in this state: pending requests, or running threads.
    pub count: usize,
    /// Changes when the visible status changes, so the UI can tell repeats apart.
    pub key: String,
    pub thread_id: Option<String>,
    pub live: Option<LiveCard>,
}

/// One thread with work in flight: its own running row, or a parent kept busy by its subagents.
struct LiveRow {
    run_id: Option<String>,
    thread_id: Option<String>,
    /// `requested_at` of the thread's own run, else the latest `started_at` of its subagents.
    at: Option<String>,
    title: Option<String>,
    /// Running subagents counted on the thread (0 on a thread's own row).
    subagents: u32,
}

struct PendingRow {
    thread_id: Option<String>,
    created_at: Option<String>,
    title: Option<String>,
}

struct FinishedRow {
    run_id: String,
    thread_id: Option<String>,
    status: String,
    completed_at: Option<String>,
    title: Option<String>,
}

/// One row of the snooze projection, before it becomes [`SnoozeFacts`].
struct SnoozeRow {
    thread_id: Option<String>,
    title: Option<String>,
    snoozed_until: Option<String>,
    snoozed_at: Option<String>,
    last_visited_at: Option<String>,
    updated_at: Option<String>,
    latest_run_completed_at: Option<String>,
    guest_count: i64,
    request_kind: Option<String>,
    request_created_at: Option<String>,
    run_id: Option<String>,
    run_status: Option<String>,
    run_completed_at: Option<String>,
}

/// The threads asleep right now, by the same rule the live path uses (#111): their ids. Made from
/// entries [`Queries::snooze_state`] already read at the same `now`, so one poll reads the snoozed
/// list once (#210).
pub fn asleep_set(entries: &[SnoozeEntry], now: u64) -> HashSet<String> {
    entries
        .iter()
        .filter(|entry| state_of(&entry.facts, now).asleep)
        .map(|entry| entry.thread_id.clone())
        .collect()
}

/// A finished run's answer, looked up once because it never changes.
#[derive(Default)]
struct SnippetCache {
    by_run: HashMap<String, String>,
    order: VecDeque<String>,
}

impl SnippetCache {
    fn get(&self, run_id: &str) -> Option<&str> {
        self.by_run.get(run_id).map(String::as_str)
    }

    fn insert(&mut self, run_id: &str, snippet: String) {
        if self.by_run.len() >= SNIPPET_CACHE
            && let Some(oldest) = self.order.pop_front()
        {
            self.by_run.remove(&oldest);
        }
        self.by_run.insert(run_id.to_owned(), snippet);
        self.order.push_back(run_id.to_owned());
    }
}

/// The queries one database connection needs. Prepared statements are cached by the connection;
/// this holds the schema decisions and the snippet cache.
pub struct Queries {
    sql: Sql,
    snippets: SnippetCache,
}

impl Queries {
    /// Picks the queries this T3 build supports: an older build has no subagents table and no
    /// `payload_json` column, and then every thread counts as a top-level active one.
    pub fn for_connection(conn: &Connection) -> rusqlite::Result<Self> {
        let has_subagents = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [SUBAGENTS],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        let has_payload = {
            let mut stmt =
                conn.prepare("PRAGMA table_info(orchestration_v2_projection_threads)")?;
            let mut rows = stmt.query([])?;
            let mut found = false;
            while let Some(row) = rows.next()? {
                if row.get::<_, String>(1)? == "payload_json" {
                    found = true;
                    break;
                }
            }
            found
        };
        // A build without the runtime-requests table, or without its `kind` column, reads no
        // request kind, which counts as no request (older schemas keep working).
        let has_requests = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
                ["orchestration_v2_projection_runtime_requests"],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        let has_kind = has_requests && {
            let mut found = false;
            if let Ok(mut stmt) =
                conn.prepare("PRAGMA table_info(orchestration_v2_projection_runtime_requests)")
                && let Ok(mut rows) = stmt.query([])
            {
                while let Ok(Some(row)) = rows.next() {
                    if row.get::<_, String>(1).is_ok_and(|name| name == "kind") {
                        found = true;
                        break;
                    }
                }
            }
            found
        };
        Ok(Self {
            sql: Sql::new(has_subagents, has_payload, has_requests, has_kind),
            snippets: SnippetCache::default(),
        })
    }

    /// The snoozed threads and their facts, with the state right now and the thread as a card
    /// when its latest run can supply one (for a wake to bring the card back). One query, over the
    /// snoozed threads only, so a database with no snoozes costs nothing extra. The caller makes
    /// the asleep set from these entries and passes it to [`Self::compute_status`] and
    /// [`Self::finished_runs`], so one poll scans the snoozed list once (#210).
    pub fn snooze_state(
        &mut self,
        conn: &Connection,
        _now: u64,
    ) -> rusqlite::Result<Vec<SnoozeEntry>> {
        let Some(sql) = self.sql.snoozes.clone() else {
            return Ok(Vec::new());
        };
        let rows: Vec<SnoozeRow> = {
            let mut stmt = conn.prepare_cached(&sql)?;
            let rows = stmt.query_map([], |row| {
                Ok(SnoozeRow {
                    thread_id: row.get(0)?,
                    title: row.get(1)?,
                    snoozed_until: row.get(2)?,
                    snoozed_at: row.get(3)?,
                    last_visited_at: row.get(4)?,
                    updated_at: row.get(5)?,
                    latest_run_completed_at: row.get(6)?,
                    guest_count: row.get::<_, Option<i64>>(7)?.unwrap_or(0),
                    request_kind: row.get(8)?,
                    request_created_at: row.get(9)?,
                    run_id: row.get(10)?,
                    run_status: row.get(11)?,
                    run_completed_at: row.get(12)?,
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        Ok(rows
            .into_iter()
            .filter_map(|row| {
                let thread_id = row.thread_id.clone()?;
                let facts = SnoozeFacts::from_row(
                    row.snoozed_until.as_deref(),
                    row.snoozed_at.as_deref(),
                    row.last_visited_at.as_deref(),
                    row.updated_at.as_deref(),
                    row.latest_run_completed_at.as_deref(),
                    row.request_kind.as_deref(),
                    row.request_created_at.as_deref(),
                    row.run_status.as_deref(),
                    row.run_completed_at.as_deref(),
                    row.guest_count.clamp(0, u32::MAX as i64) as u32,
                );
                let run = match (&row.run_id, parse_time(row.run_completed_at.as_deref())) {
                    (Some(run_id), Some(completed_at_ms)) => Some(CompletedRun {
                        run_id: run_id.clone(),
                        thread_id: thread_id.clone(),
                        title: row.title.clone().unwrap_or_default(),
                        status: if row.run_status.as_deref() == Some("failed") {
                            RunOutcome::Failed
                        } else {
                            RunOutcome::Completed
                        },
                        completed_at_ms,
                        snippet: String::new(),
                    }),
                    _ => None,
                };
                Some(SnoozeEntry {
                    thread_id,
                    title: row.title.unwrap_or_default(),
                    facts,
                    run,
                })
            })
            .collect())
    }

    /// The threads that are asleep right now, by the same rule the live path uses (#111).
    pub fn asleep_threads(
        &mut self,
        conn: &Connection,
        now: u64,
    ) -> rusqlite::Result<HashSet<String>> {
        Ok(asleep_set(&self.snooze_state(conn, now)?, now))
    }

    /// Priority: waiting on you > error > done > working > idle. `asleep` is the set from
    /// [`asleep_set`]; a caller that has already read the snoozed list passes it so the list is not
    /// scanned again (#210). Without one the list is read here.
    pub fn compute_status(
        &mut self,
        conn: &Connection,
        now: u64,
        asleep: Option<&HashSet<String>>,
    ) -> rusqlite::Result<ActivityStatus> {
        let owned;
        let asleep = match asleep {
            Some(set) => set,
            None => {
                owned = self.asleep_threads(conn, now)?;
                &owned
            }
        };
        let keep = |thread: &Option<String>| {
            asleep.is_empty() || !thread.as_deref().is_some_and(|id| asleep.contains(id))
        };
        let pending: Vec<PendingRow> = self
            .pending(conn)?
            .into_iter()
            .filter(|r| keep(&r.thread_id))
            .collect();
        let own: Vec<LiveRow> = self
            .running(conn)?
            .into_iter()
            .filter(|r| keep(&r.thread_id))
            .filter(|r| is_fresh(now, r.at.as_deref()))
            .collect();
        let busy: Vec<LiveRow> = self
            .busy(conn)?
            .into_iter()
            .filter(|r| keep(&r.thread_id))
            .filter(|r| is_fresh(now, r.at.as_deref()))
            .collect();
        let subagents: HashMap<String, u32> = busy
            .iter()
            .filter_map(|b| b.thread_id.clone().map(|id| (id, b.subagents)))
            .collect();
        // A parent whose own run has ended but whose subagents are still going is still working.
        let mut running = own;
        for row in busy {
            if !running.iter().any(|r| r.thread_id == row.thread_id) {
                running.push(row);
            }
        }
        running.sort_by_key(|r| std::cmp::Reverse(parse_time(r.at.as_deref()).unwrap_or(0)));

        let recent: Vec<FinishedRow> = self
            .finished(conn)?
            .into_iter()
            .filter(|r| keep(&r.thread_id))
            .filter(|r| is_recent(now, r.completed_at.as_deref()))
            .collect();
        let failed = recent.iter().find(|r| r.status == "failed");
        let completed = recent.iter().find(|r| r.status == "completed");

        let mut live = live_of(&pending, &running, &subagents);
        // The live card's thought (#195). A parent working only for a subagent has no run in
        // `running`, so it gets no thought rather than another thread's.
        if let Some(card) = live.as_mut()
            && card.state == LiveState::Working
            && let Some(run_id) = running
                .iter()
                .find(|r| r.thread_id == card.thread_id)
                .and_then(|r| r.run_id.as_deref())
        {
            card.thought = self.thought_of(conn, run_id, now);
        }

        if let Some(p) = pending.first() {
            return Ok(ActivityStatus {
                state: PetState::Waiting,
                title: p.title.clone().unwrap_or_default(),
                count: pending.len(),
                key: format!(
                    "waiting:{}:{}",
                    p.thread_id.as_deref().unwrap_or(""),
                    p.created_at.as_deref().unwrap_or("")
                ),
                thread_id: p.thread_id.clone().filter(|id| !id.is_empty()),
                live,
            });
        }
        if let Some(r) = failed {
            return Ok(ActivityStatus {
                state: PetState::Error,
                title: r.title.clone().unwrap_or_default(),
                count: 1,
                key: format!("error:{}", r.run_id),
                thread_id: r.thread_id.clone().filter(|id| !id.is_empty()),
                live,
            });
        }
        if let Some(r) = completed {
            return Ok(ActivityStatus {
                state: PetState::Done,
                title: r.title.clone().unwrap_or_default(),
                count: 1,
                key: format!("done:{}", r.run_id),
                thread_id: r.thread_id.clone().filter(|id| !id.is_empty()),
                live,
            });
        }
        if let Some(r) = running.first() {
            return Ok(ActivityStatus {
                state: PetState::Working,
                title: r.title.clone().unwrap_or_default(),
                count: running.len(),
                key: format!("working:{}", r.thread_id.as_deref().unwrap_or("")),
                thread_id: r.thread_id.clone().filter(|id| !id.is_empty()),
                live,
            });
        }
        Ok(ActivityStatus {
            state: PetState::Idle,
            title: String::new(),
            count: 0,
            key: "idle".to_owned(),
            thread_id: None,
            live: None,
        })
    }

    /// Finished runs for cards, newest first. Only runs on live threads, finished within the
    /// look-back window. An asleep thread is left out, as a settled one is (#111); a woken thread's
    /// card shows as usual. `asleep` is the same optional set [`Self::compute_status`] takes, so one
    /// poll reads the snoozed list once.
    pub fn finished_runs(
        &mut self,
        conn: &Connection,
        now: u64,
        asleep: Option<&HashSet<String>>,
    ) -> rusqlite::Result<Vec<CompletedRun>> {
        let owned;
        let asleep = match asleep {
            Some(set) => set,
            None => {
                owned = self.asleep_threads(conn, now)?;
                &owned
            }
        };
        let since = format_iso(now.saturating_sub(LOOKBACK_MS));
        let rows: Vec<FinishedRow> = {
            let mut stmt = conn.prepare_cached(&self.sql.cards)?;
            let rows = stmt.query_map(params![since, MAX_CARD_RUNS as i64], |row| {
                Ok(FinishedRow {
                    run_id: row.get(0)?,
                    thread_id: row.get(1)?,
                    status: row.get(2)?,
                    completed_at: row.get(3)?,
                    title: row.get(4)?,
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        let mut runs = Vec::with_capacity(rows.len());
        for row in rows {
            if asleep.contains(row.thread_id.as_deref().unwrap_or_default()) {
                continue;
            }
            let Some(completed_at_ms) = parse_time(row.completed_at.as_deref()) else {
                continue;
            };
            let snippet = answer_snippet(&mut self.snippets, conn, &self.sql.answer, &row.run_id);
            runs.push(CompletedRun {
                run_id: row.run_id,
                thread_id: row.thread_id.unwrap_or_default(),
                title: row.title.unwrap_or_default(),
                status: if row.status == "failed" {
                    RunOutcome::Failed
                } else {
                    RunOutcome::Completed
                },
                completed_at_ms,
                snippet,
            });
        }
        Ok(runs)
    }

    /// The most recent thread title, for the bubble caption of the demo hotkeys.
    pub fn latest_title(&self, conn: &Connection) -> String {
        conn.prepare_cached(&self.sql.latest_title)
            .and_then(|mut stmt| stmt.query_row([], |row| row.get::<_, Option<String>>(0)))
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    fn running(&self, conn: &Connection) -> rusqlite::Result<Vec<LiveRow>> {
        let mut stmt = conn.prepare_cached(&self.sql.running)?;
        let rows = stmt.query_map([], |row| {
            Ok(LiveRow {
                run_id: row.get(0)?,
                thread_id: row.get(1)?,
                at: row.get(2)?,
                title: row.get(3)?,
                subagents: 0,
            })
        })?;
        rows.collect()
    }

    fn busy(&self, conn: &Connection) -> rusqlite::Result<Vec<LiveRow>> {
        let Some(sql) = &self.sql.busy else {
            return Ok(Vec::new());
        };
        let mut stmt = conn.prepare_cached(sql)?;
        let rows = stmt.query_map([], |row| {
            Ok(LiveRow {
                run_id: None,
                thread_id: row.get(0)?,
                at: row.get(1)?,
                title: row.get(3)?,
                subagents: row.get::<_, i64>(2)?.clamp(0, u32::MAX as i64) as u32,
            })
        })?;
        rows.collect()
    }

    fn pending(&self, conn: &Connection) -> rusqlite::Result<Vec<PendingRow>> {
        let mut stmt = conn.prepare_cached(&self.sql.pending)?;
        let rows = stmt.query_map([], |row| {
            Ok(PendingRow {
                thread_id: row.get(0)?,
                created_at: row.get(1)?,
                title: row.get(2)?,
            })
        })?;
        rows.collect()
    }

    fn finished(&self, conn: &Connection) -> rusqlite::Result<Vec<FinishedRow>> {
        let mut stmt = conn.prepare_cached(&self.sql.finished)?;
        let rows = stmt.query_map([], |row| {
            Ok(FinishedRow {
                run_id: row.get(0)?,
                thread_id: row.get(1)?,
                status: row.get(2)?,
                completed_at: row.get(3)?,
                title: row.get(4)?,
            })
        })?;
        rows.collect()
    }

    /// The newest reasoning step of one run, if it was written in the last minute. A build without
    /// the turn-items table has no thought.
    fn thought_of(&self, conn: &Connection, run_id: &str, now: u64) -> Option<String> {
        let (text, updated_at) = conn
            .prepare_cached(&self.sql.thought)
            .ok()?
            .query_row([run_id], |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                ))
            })
            .ok()?;
        let text = text?;
        let at = parse_time(updated_at.as_deref())?;
        (now.saturating_sub(at) <= THOUGHT_MAX_AGE_MS).then_some(text)
    }
}

/// The thread to show on the live card: the latest one waiting on you, else the latest running.
/// `thread_ids` lists every running or waiting thread, the live one included, so their older cards
/// can be hidden; `more` counts the others.
fn live_of(
    pending: &[PendingRow],
    running: &[LiveRow],
    subagents: &HashMap<String, u32>,
) -> Option<LiveCard> {
    let waiting = !pending.is_empty();
    let (top_thread, top_title) = if let Some(p) = pending.first() {
        (&p.thread_id, &p.title)
    } else {
        let r = running.first()?;
        (&r.thread_id, &r.title)
    };
    // The run going on the card's thread, for Stop and a Steer; a parent busy only through its
    // subagents has no run of its own, so there is nothing to name.
    let top_run = running
        .iter()
        .find(|r| r.thread_id == *top_thread)
        .and_then(|r| r.run_id.clone());
    let mut threads: Vec<String> = Vec::new();
    for id in pending
        .iter()
        .map(|p| &p.thread_id)
        .chain(running.iter().map(|r| &r.thread_id))
        .flatten()
    {
        if !threads.contains(id) {
            threads.push(id.clone());
        }
    }
    Some(LiveCard {
        state: if waiting {
            LiveState::Waiting
        } else {
            LiveState::Working
        },
        title: top_title.clone().unwrap_or_default(),
        thread_id: top_thread.clone().filter(|id| !id.is_empty()),
        run_id: top_run,
        more: threads.len().saturating_sub(1) as u32,
        subagents: top_thread
            .as_ref()
            .and_then(|id| subagents.get(id))
            .copied()
            .unwrap_or(0),
        thread_ids: threads,
        thought: None,
    })
}

/// Whether a run row is recent enough to flash "done" or "error" (a small future tolerance allows
/// for T3 writing the row a moment ahead of our clock).
fn is_recent(now: u64, at: Option<&str>) -> bool {
    parse_time(at).is_some_and(|t| {
        let age = now as i64 - t as i64;
        age <= RECENT_MS as i64 && age > -60_000
    })
}

/// Whether a "running" row is young enough to believe; a missing time counts as fresh.
fn is_fresh(now: u64, at: Option<&str>) -> bool {
    parse_time(at).is_none_or(|t| now.saturating_sub(t) <= STALE_RUN_MS)
}

/// A finished run's answer, flattened to one line; cached because it never changes.
fn answer_snippet(cache: &mut SnippetCache, conn: &Connection, sql: &str, run_id: &str) -> String {
    if let Some(snippet) = cache.get(run_id) {
        return snippet.to_owned();
    }
    // A missing messages table or answer is an empty snippet, not a failed poll.
    let snippet = conn
        .prepare_cached(sql)
        .and_then(|mut stmt| stmt.query_row([run_id], |row| row.get::<_, Option<String>>(0)))
        .ok()
        .flatten()
        .map(|text| make_snippet(&text, SNIPPET_MAX))
        .unwrap_or_default();
    cache.insert(run_id, snippet.clone());
    snippet
}

/// One line of plain text from a message: code blocks, markdown marks and line breaks removed,
/// cut at `max` with `…`.
fn make_snippet(text: &str, max: usize) -> String {
    let text = drop_code_blocks(text);
    let mut joined = String::with_capacity(text.len());
    for line in text.split('\n') {
        joined.push_str(&strip_links(&strip_leading_mark(line)));
        joined.push(' ');
    }
    let flat: String = joined
        .chars()
        .filter(|c| !matches!(c, '*' | '_' | '`' | '~'))
        .collect();
    let flat = collapse_spaces(&flat);
    if flat.chars().count() > max {
        let kept: String = flat.chars().take(max.saturating_sub(1)).collect();
        return format!("{}…", kept.trim_end());
    }
    flat
}

/// Replaces each ```…``` block with a space; an unclosed fence is left as text.
fn drop_code_blocks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find("```") {
        let (before, after) = rest.split_at(open);
        out.push_str(before);
        let Some(close) = after[3..].find("```") else {
            out.push_str(after);
            return out;
        };
        out.push(' ');
        rest = &after[3 + close + 3..];
    }
    out.push_str(rest);
    out
}

/// Removes a heading, list, blockquote or numbered-list marker at the start of a line.
fn strip_leading_mark(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < 3 && chars.get(i).is_some_and(|c| c.is_whitespace()) {
        i += 1;
    }
    let mut end = i;
    if chars.get(i) == Some(&'#') {
        let mut n = 0;
        while chars.get(i + n) == Some(&'#') && n < 6 {
            n += 1;
        }
        if chars.get(i + n).is_some_and(|c| c.is_whitespace()) {
            end = i + n;
        }
    } else if chars
        .get(i)
        .is_some_and(|c| matches!(c, '-' | '*' | '+' | '>'))
    {
        if chars.get(i + 1).is_some_and(|c| c.is_whitespace()) {
            end = i + 1;
        }
    } else {
        let mut n = i;
        while chars.get(n).is_some_and(|c| c.is_ascii_digit()) {
            n += 1;
        }
        if n > i
            && chars.get(n).is_some_and(|c| matches!(c, '.' | ')'))
            && chars.get(n + 1).is_some_and(|c| c.is_whitespace())
        {
            end = n + 1;
        }
    }
    if end == i {
        return line.to_owned();
    }
    let mut start = end;
    while chars.get(start).is_some_and(|c| c.is_whitespace()) {
        start += 1;
    }
    chars[start..].iter().collect()
}

/// `[text](url)` and `![alt](url)` become `text`; anything else is kept.
fn strip_links(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < chars.len() {
        let open = if chars[i] == '!' && chars.get(i + 1) == Some(&'[') {
            i + 1
        } else {
            i
        };
        if chars.get(open) == Some(&'[')
            && let Some(close) = (open + 1..chars.len()).find(|&j| chars[j] == ']')
            && chars.get(close + 1) == Some(&'(')
            && let Some(end) = (close + 2..chars.len()).find(|&j| chars[j] == ')')
        {
            out.extend(&chars[open + 1..close]);
            i = end + 1;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// All whitespace runs to one space, with nothing at either end.
fn collapse_spaces(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            space = true;
            continue;
        }
        if space && !out.is_empty() {
            out.push(' ');
        }
        space = false;
        out.push(c);
    }
    out
}

/// Epoch milliseconds from an ISO-8601 timestamp; `None` when it cannot be read. T3 writes UTC
/// strings, with or without `Z` or milliseconds, and a space may stand in for `T`. A column that
/// holds epoch milliseconds or seconds instead is read too, as T3's text affinity would keep it.
pub(crate) fn parse_time(value: Option<&str>) -> Option<u64> {
    let value = value?.trim();
    let bytes = value.as_bytes();
    if !bytes.is_empty() && bytes.iter().all(u8::is_ascii_digit) {
        let number: u64 = value.parse().ok()?;
        return Some(if number > 1_000_000_000_000 {
            number
        } else {
            number * 1000
        });
    }
    let mut i = 0;
    let year = number(bytes, &mut i, 4)?;
    symbol(bytes, &mut i, b'-')?;
    let month = number(bytes, &mut i, 2)?;
    symbol(bytes, &mut i, b'-')?;
    let day = number(bytes, &mut i, 2)?;
    let (mut hour, mut minute, mut second, mut millis) = (0, 0, 0, 0);
    let mut offset_minutes = 0;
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

/// `n` ASCII digits at `i`.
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

/// The same instant as `2026-11-25T10:00:00.000Z`, so it can be compared with T3's text columns.
pub(crate) fn format_iso(ms: u64) -> String {
    let seconds = (ms / 1000) as i64;
    let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
    let rest = seconds.rem_euclid(86_400);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rest / 3600,
        (rest / 60) % 60,
        rest % 60,
        ms % 1000
    )
}

/// Days since 1970-01-01 (Howard Hinnant's civil calendar algorithm).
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

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (if month <= 2 { y + 1 } else { y }, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use serde_json::Value;

    const NOW: u64 = 1_795_600_800_000; // 2026-11-25T10:00:00Z

    fn iso(ms_ago: u64) -> String {
        format_iso(NOW - ms_ago)
    }

    const SCHEMA: &str = "
        CREATE TABLE orchestration_v2_projection_threads
          (thread_id TEXT, title TEXT, archived_at TEXT, deleted_at TEXT);
        CREATE TABLE orchestration_v2_projection_runs
          (run_id TEXT, thread_id TEXT, status TEXT, requested_at TEXT, completed_at TEXT);
        CREATE TABLE orchestration_v2_projection_runtime_requests
          (thread_id TEXT, created_at TEXT, status TEXT);
        CREATE TABLE orchestration_v2_projection_turn_items
          (turn_item_id TEXT PRIMARY KEY, thread_id TEXT, run_id TEXT, ordinal INTEGER,
           type TEXT, status TEXT, updated_at TEXT, payload_json TEXT);
    ";

    fn make_db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();
        db.execute(
            "INSERT INTO orchestration_v2_projection_threads (thread_id, title) VALUES ('th-1', 'Fix login redirect')",
            [],
        )
        .unwrap();
        db
    }

    fn add_thread(db: &Connection, id: &str, title: &str) {
        db.execute(
            "INSERT INTO orchestration_v2_projection_threads (thread_id, title) VALUES (?1, ?2)",
            params![id, title],
        )
        .unwrap();
    }

    fn add_run(
        db: &Connection,
        id: &str,
        thread: &str,
        status: &str,
        requested_ago: u64,
        completed_ago: Option<u64>,
    ) {
        db.execute(
            "INSERT INTO orchestration_v2_projection_runs VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                id,
                thread,
                status,
                iso(requested_ago),
                completed_ago.map(iso)
            ],
        )
        .unwrap();
    }

    fn add_pending(db: &Connection, thread: &str, created_ago: u64) {
        db.execute(
            "INSERT INTO orchestration_v2_projection_runtime_requests VALUES (?1, ?2, 'pending')",
            params![thread, iso(created_ago)],
        )
        .unwrap();
    }

    fn status(db: &Connection) -> ActivityStatus {
        let mut queries = Queries::for_connection(db).unwrap();
        queries.compute_status(db, NOW, None).unwrap()
    }

    fn runs(db: &Connection) -> Vec<CompletedRun> {
        let mut queries = Queries::for_connection(db).unwrap();
        queries.finished_runs(db, NOW, None).unwrap()
    }

    fn run_ids(db: &Connection) -> Vec<String> {
        runs(db).into_iter().map(|r| r.run_id).collect()
    }

    #[test]
    fn idle_has_no_thread_id() {
        let s = status(&make_db());
        assert_eq!(s.state, PetState::Idle);
        assert_eq!(s.thread_id, None);
        assert_eq!(s.live, None);
        assert_eq!(s.key, "idle");
    }

    #[test]
    fn working_carries_the_thread_id_and_title() {
        let db = make_db();
        add_run(&db, "r1", "th-1", "running", 5000, None);
        let s = status(&db);
        assert_eq!(s.state, PetState::Working);
        assert_eq!(s.thread_id.as_deref(), Some("th-1"));
        assert_eq!(s.title, "Fix login redirect");
        assert_eq!(s.count, 1);
        assert_eq!(s.key, "working:th-1");
    }

    #[test]
    fn a_run_that_just_completed_is_done() {
        let db = make_db();
        add_run(&db, "r1", "th-1", "completed", 60_000, Some(2000));
        let s = status(&db);
        assert_eq!(s.state, PetState::Done);
        assert_eq!(s.thread_id.as_deref(), Some("th-1"));
        assert_eq!(s.key, "done:r1");
    }

    #[test]
    fn a_run_that_just_failed_is_an_error() {
        let db = make_db();
        add_run(&db, "r1", "th-1", "failed", 60_000, Some(1000));
        let s = status(&db);
        assert_eq!(s.state, PetState::Error);
        assert_eq!(s.thread_id.as_deref(), Some("th-1"));
        assert_eq!(s.key, "error:r1");
    }

    #[test]
    fn waiting_needs_a_pending_request_on_a_thread_with_a_running_run() {
        let db = make_db();
        add_run(&db, "r1", "th-1", "running", 5000, None);
        add_pending(&db, "th-1", 1000);
        let s = status(&db);
        assert_eq!(s.state, PetState::Waiting);
        assert_eq!(s.thread_id.as_deref(), Some("th-1"));
        assert_eq!(s.count, 1);
        assert_eq!(s.key, format!("waiting:th-1:{}", iso(1000)));
    }

    #[test]
    fn an_orphaned_pending_request_is_not_waiting() {
        let db = make_db();
        // T3 leaves 'pending' rows on threads whose run already ended; only a live run waits on you.
        add_run(&db, "r1", "th-1", "completed", 60_000, Some(60_000));
        add_pending(&db, "th-1", 1000);
        assert_eq!(status(&db).state, PetState::Idle);
    }

    #[test]
    fn an_old_completed_run_is_idle_again() {
        let db = make_db();
        add_run(&db, "r1", "th-1", "completed", 600_000, Some(300_000));
        assert_eq!(status(&db).state, PetState::Idle);
    }

    #[test]
    fn a_crashed_running_row_is_ignored_after_six_hours() {
        let db = make_db();
        add_run(&db, "r1", "th-1", "running", 7 * 60 * 60 * 1000, None);
        assert_eq!(status(&db).state, PetState::Idle);
        assert_eq!(status(&db).live, None);
    }

    #[test]
    fn priority_waiting_beats_error() {
        let db = make_db();
        add_thread(&db, "th-2", "Write docs");
        add_run(&db, "r1", "th-1", "failed", 60_000, Some(1000));
        add_run(&db, "r2", "th-2", "running", 5000, None);
        add_pending(&db, "th-2", 500);
        assert_eq!(status(&db).state, PetState::Waiting);
    }

    #[test]
    fn priority_error_beats_done() {
        let db = make_db();
        add_run(&db, "r1", "th-1", "failed", 60_000, Some(1000));
        add_run(&db, "r2", "th-1", "completed", 60_000, Some(2000));
        assert_eq!(status(&db).state, PetState::Error);
    }

    #[test]
    fn live_keeps_the_running_thread_while_a_finished_run_flashes_done() {
        let db = make_db();
        add_thread(&db, "th-2", "Write docs");
        add_run(&db, "r1", "th-1", "completed", 60_000, Some(2000));
        add_run(&db, "r2", "th-2", "running", 5000, None);
        let s = status(&db);
        assert_eq!(s.state, PetState::Done);
        let live = s.live.unwrap();
        assert_eq!(live.state, LiveState::Working);
        assert_eq!(live.title, "Write docs");
        assert_eq!(live.thread_id.as_deref(), Some("th-2"));
        assert_eq!(live.more, 0);
        assert_eq!(live.thread_ids, ["th-2"]);
        assert_eq!(live.subagents, 0);
    }

    #[test]
    fn live_waits_on_you_first_and_counts_other_threads_once() {
        let db = make_db();
        add_thread(&db, "th-2", "Write docs");
        add_run(&db, "r1", "th-1", "running", 9000, None);
        add_run(&db, "r2", "th-2", "running", 5000, None);
        add_pending(&db, "th-1", 1000);
        let live = status(&db).live.unwrap();
        assert_eq!(live.state, LiveState::Waiting);
        assert_eq!(live.title, "Fix login redirect");
        assert_eq!(live.thread_id.as_deref(), Some("th-1"));
        assert_eq!(live.more, 1);
        assert_eq!(live.thread_ids, ["th-1", "th-2"]);
        assert_eq!(live.subagents, 0);
        assert_eq!(status(&make_db()).live, None);
    }

    // th-1 (the parent) started a subagent whose thread is sub-1.
    fn with_subagent(
        db: Connection,
        status: &str,
        started_ago: u64,
        completed_ago: Option<u64>,
    ) -> Connection {
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS orchestration_v2_projection_subagents
               (subagent_id TEXT, thread_id TEXT, child_thread_id TEXT, status TEXT,
                started_at TEXT, completed_at TEXT);
             CREATE TABLE IF NOT EXISTS orchestration_v2_projection_messages
               (run_id TEXT, role TEXT, streaming INTEGER, created_at TEXT, payload_json TEXT);",
        )
        .unwrap();
        db.execute(
            "INSERT INTO orchestration_v2_projection_threads (thread_id, title) VALUES ('sub-1', 'Subagent task')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO orchestration_v2_projection_subagents VALUES ('s1', 'th-1', 'sub-1', ?1, ?2, ?3)",
            params![status, iso(started_ago), completed_ago.map(iso)],
        )
        .unwrap();
        db
    }

    #[test]
    fn a_parent_stays_working_while_its_subagent_runs_and_the_subagent_is_not_live() {
        let db = with_subagent(make_db(), "running", 4000, None);
        add_run(&db, "r1", "th-1", "completed", 60_000, Some(50_000));
        add_run(&db, "r2", "sub-1", "running", 4000, None);
        let s = status(&db);
        assert_eq!(s.state, PetState::Working);
        assert_eq!(s.thread_id.as_deref(), Some("th-1"));
        let live = s.live.unwrap();
        assert_eq!(live.thread_id.as_deref(), Some("th-1"));
        assert_eq!(live.thread_ids, ["th-1"]);
        assert_eq!(live.subagents, 1);
    }

    #[test]
    fn a_finished_subagent_run_is_no_card_and_no_done_flash() {
        let db = with_subagent(make_db(), "completed", 4000, Some(2000));
        add_run(&db, "r1", "th-1", "completed", 60_000, Some(50_000));
        add_run(&db, "r2", "sub-1", "completed", 9000, Some(2000));
        assert_eq!(status(&db).state, PetState::Idle);
        assert_eq!(run_ids(&db), ["r1"]);
    }

    #[test]
    fn finished_failed_or_stale_subagents_do_not_keep_the_parent_working() {
        for (label, started_ago, completed_ago) in [
            ("completed", 4000, Some(1000)),
            ("interrupted", 4000, Some(1000)),
            ("stale", 7 * 60 * 60 * 1000, None),
        ] {
            let db = with_subagent(
                make_db(),
                if label == "stale" { "running" } else { label },
                started_ago,
                completed_ago,
            );
            add_run(&db, "r1", "th-1", "completed", 60_000, Some(50_000));
            assert_eq!(status(&db).state, PetState::Idle, "{label}");
        }
    }

    #[test]
    fn a_subagent_waiting_on_you_still_shows() {
        let db = with_subagent(make_db(), "running", 4000, None);
        add_run(&db, "r2", "sub-1", "running", 4000, None);
        add_pending(&db, "sub-1", 1000);
        let s = status(&db);
        assert_eq!(s.state, PetState::Waiting);
        let live = s.live.unwrap();
        assert_eq!(live.thread_id.as_deref(), Some("sub-1"));
        assert_eq!(live.thread_ids, ["sub-1", "th-1"]);
    }

    #[test]
    fn a_build_without_the_subagents_table_treats_every_thread_as_top_level() {
        let db = make_db();
        add_run(&db, "r1", "sub-1", "running", 5000, None);
        let s = status(&db);
        assert_eq!(s.state, PetState::Working);
        assert_eq!(s.thread_id.as_deref(), Some("sub-1"));
    }

    fn settled_db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE orchestration_v2_projection_threads
               (thread_id TEXT, title TEXT, archived_at TEXT, deleted_at TEXT, payload_json TEXT);
             CREATE TABLE orchestration_v2_projection_runs
               (run_id TEXT, thread_id TEXT, status TEXT, requested_at TEXT, completed_at TEXT);
             CREATE TABLE orchestration_v2_projection_runtime_requests
               (thread_id TEXT, created_at TEXT, status TEXT);
             CREATE TABLE orchestration_v2_projection_messages
               (run_id TEXT, role TEXT, streaming INTEGER, created_at TEXT, payload_json TEXT);",
        )
        .unwrap();
        db
    }

    fn add_settled_thread(
        db: &Connection,
        id: &str,
        title: &str,
        settled_ago: Option<u64>,
        unsettled_ago: Option<u64>,
    ) {
        let payload = format!(
            r#"{{"settledAt":{},"unsettledAt":{}}}"#,
            settled_ago.map_or("null".to_owned(), |ago| format!("\"{}\"", iso(ago))),
            unsettled_ago.map_or("null".to_owned(), |ago| format!("\"{}\"", iso(ago)))
        );
        db.execute(
            "INSERT INTO orchestration_v2_projection_threads (thread_id, title, payload_json) VALUES (?1, ?2, ?3)",
            params![id, title, payload],
        )
        .unwrap();
    }

    #[test]
    fn a_settled_threads_finished_run_is_no_card() {
        let db = settled_db();
        add_settled_thread(&db, "th-settled", "Old work", Some(1000), None);
        add_settled_thread(&db, "th-active", "Live work", None, None);
        add_run(&db, "r1", "th-settled", "completed", 60_000, Some(2000));
        add_run(&db, "r2", "th-active", "completed", 60_000, Some(3000));
        assert_eq!(run_ids(&db), ["r2"]);
    }

    #[test]
    fn a_thread_un_settled_after_settling_is_active_again() {
        let db = settled_db();
        add_settled_thread(&db, "th-1", "Fix login redirect", Some(90_000), Some(1000));
        add_run(&db, "r1", "th-1", "completed", 60_000, Some(2000));
        assert_eq!(run_ids(&db), ["r1"]);
    }

    #[test]
    fn a_settled_thread_with_a_running_row_is_not_the_live_card() {
        let db = settled_db();
        add_settled_thread(&db, "th-1", "Fix login redirect", Some(1000), None);
        add_run(&db, "r1", "th-1", "running", 5000, None);
        let s = status(&db);
        assert_eq!(s.state, PetState::Idle);
        assert_eq!(s.live, None);
    }

    #[test]
    fn latest_title_skips_settled_threads() {
        let db = settled_db();
        add_settled_thread(&db, "th-1", "Older active", None, None);
        add_settled_thread(&db, "th-2", "Newer but settled", Some(1000), None);
        let queries = Queries::for_connection(&db).unwrap();
        assert_eq!(queries.latest_title(&db), "Older active");
    }

    #[test]
    fn a_build_without_payload_json_treats_every_thread_as_active() {
        let db = make_db();
        add_run(&db, "r1", "th-1", "completed", 60_000, Some(2000));
        assert_eq!(run_ids(&db), ["r1"]);
    }

    #[test]
    fn a_build_without_the_messages_table_has_empty_snippets_not_a_failed_poll() {
        let db = make_db();
        add_run(&db, "r1", "th-1", "completed", 60_000, Some(2000));
        let runs = runs(&db);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].snippet, "");
    }

    #[test]
    fn cards_carry_the_last_finished_answer_as_a_snippet() {
        let db = with_subagent(make_db(), "running", 4000, None);
        add_run(&db, "r1", "th-1", "completed", 60_000, Some(2000));
        for (role, streaming, text, ago) in [
            ("user", 0, "please fix it", 5000),
            ("assistant", 0, "Looking at the code first.", 4000),
            (
                "assistant",
                0,
                "## Done\n\nFixed the **redirect** in `auth.js`.",
                1000,
            ),
            ("assistant", 1, "still streaming", 0),
        ] {
            db.execute(
                "INSERT INTO orchestration_v2_projection_messages VALUES ('r1', ?1, ?2, ?3, ?4)",
                params![
                    role,
                    streaming,
                    iso(ago),
                    format!(
                        r#"{{"text":"{}"}}"#,
                        text.replace('\n', "\\n").replace('"', "\\\"")
                    )
                ],
            )
            .unwrap();
        }
        let run = runs(&db).remove(0);
        assert_eq!(run.run_id, "r1");
        assert_eq!(run.thread_id, "th-1");
        assert_eq!(run.title, "Fix login redirect");
        assert_eq!(run.status, RunOutcome::Completed);
        assert_eq!(run.completed_at_ms, NOW - 2000);
        assert_eq!(run.snippet, "Done Fixed the redirect in auth.js.");
    }

    fn reasoning(db: &Connection, run_id: &str, ordinal: i64, text: &str, written_ago: u64) {
        db.execute(
            "INSERT INTO orchestration_v2_projection_turn_items VALUES (?1, 'th-1', ?2, ?3, 'reasoning', 'completed', ?4, ?5)",
            params![format!("i{ordinal}"), run_id, ordinal, iso(written_ago), format!(r#"{{"text":"{text}"}}"#)],
        )
        .unwrap();
    }

    #[test]
    fn a_working_run_carries_its_newest_reasoning_step() {
        let db = make_db();
        add_run(&db, "r1", "th-1", "running", 5000, None);
        reasoning(&db, "r1", 1, "First step.", 20_000);
        reasoning(&db, "r1", 3, "The newest step.", 3000);
        assert_eq!(
            status(&db).live.unwrap().thought.as_deref(),
            Some("The newest step.")
        );
    }

    #[test]
    fn a_thought_is_cut_to_200_characters_and_ignores_other_item_types() {
        let db = make_db();
        add_run(&db, "r1", "th-1", "running", 5000, None);
        db.execute(
            "INSERT INTO orchestration_v2_projection_turn_items VALUES ('i1', 'th-1', 'r1', 1, 'assistant_message', 'completed', ?1, ?2)",
            params![iso(4000), format!(r#"{{"text":"{}"}}"#, "n".repeat(40))],
        )
        .unwrap();
        reasoning(&db, "r1", 2, &"x".repeat(500), 3000);
        assert_eq!(
            status(&db).live.unwrap().thought.unwrap().chars().count(),
            200
        );
    }

    #[test]
    fn a_thought_older_than_sixty_seconds_is_not_shown() {
        let db = make_db();
        add_run(&db, "r1", "th-1", "running", 5000, None);
        reasoning(&db, "r1", 1, "Stale step.", 61_000);
        assert_eq!(status(&db).live.unwrap().thought, None);
    }

    #[test]
    fn another_runs_thought_is_never_shown() {
        let db = make_db();
        add_run(&db, "r1", "th-1", "running", 5000, None);
        reasoning(&db, "r0", 1, "An earlier run.", 3000);
        assert_eq!(status(&db).live.unwrap().thought, None);
    }

    #[test]
    fn a_waiting_card_has_no_thought() {
        let db = make_db();
        add_run(&db, "r1", "th-1", "running", 5000, None);
        add_pending(&db, "th-1", 1000);
        reasoning(&db, "r1", 1, "A fresh step.", 2000);
        let live = status(&db).live.unwrap();
        assert_eq!(live.state, LiveState::Waiting);
        assert_eq!(live.thought, None);
    }

    #[test]
    fn a_parent_working_only_for_a_subagent_gets_no_thought() {
        let db = with_subagent(make_db(), "running", 4000, None);
        add_run(&db, "r1", "th-1", "completed", 60_000, Some(50_000));
        add_run(&db, "r2", "sub-1", "running", 4000, None);
        reasoning(&db, "r1", 1, "The parent's last step.", 3000);
        let s = status(&db);
        assert_eq!(s.state, PetState::Working);
        assert_eq!(s.live.unwrap().thought, None);
    }

    #[test]
    fn a_missing_turn_items_table_is_no_thought_not_an_error() {
        let db = make_db();
        db.execute_batch("DROP TABLE orchestration_v2_projection_turn_items")
            .unwrap();
        add_run(&db, "r1", "th-1", "running", 5000, None);
        assert_eq!(status(&db).live.unwrap().thought, None);
    }

    #[test]
    fn snippets_strip_markdown_join_lines_and_truncate() {
        assert_eq!(
            make_snippet(
                "- one\n- two\n\n[link](http://x.test) and `code`",
                SNIPPET_MAX
            ),
            "one two link and code"
        );
        assert_eq!(
            make_snippet("before\n```js\nlet a = 1;\n```\nafter", SNIPPET_MAX),
            "before after"
        );
        assert_eq!(make_snippet("", SNIPPET_MAX), "");
        let long = make_snippet(&"word ".repeat(100), 40);
        assert_eq!(long.chars().count(), 40);
        assert!(long.ends_with('…'));
    }

    /// A database with a `payload_json` column and a snoozed (asleep) thread beside a live one.
    const SNOOZE_SCHEMA: &str = "
        CREATE TABLE orchestration_v2_projection_threads
          (thread_id TEXT, title TEXT, archived_at TEXT, deleted_at TEXT, payload_json TEXT);
        CREATE TABLE orchestration_v2_projection_runs
          (run_id TEXT, thread_id TEXT, status TEXT, requested_at TEXT, completed_at TEXT);
        CREATE TABLE orchestration_v2_projection_runtime_requests
          (thread_id TEXT, created_at TEXT, status TEXT, kind TEXT);
    ";

    fn snooze_db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SNOOZE_SCHEMA).unwrap();
        let insert = |id: &str, title: &str, payload: Value| {
            db.execute(
                "INSERT INTO orchestration_v2_projection_threads VALUES (?1, ?2, NULL, NULL, ?3)",
                params![id, title, payload.to_string()],
            )
            .unwrap();
        };
        insert(
            "th-sleep",
            "Asleep",
            serde_json::json!({ "snoozedUntil": format_iso(NOW + 3_600_000), "snoozedAt": iso(60_000) }),
        );
        insert("th-live", "Live work", serde_json::json!({}));
        db.execute(
            "INSERT INTO orchestration_v2_projection_runs VALUES ('r-live', 'th-live', 'completed', ?1, ?2)",
            params![iso(60_000), iso(2_000)],
        )
        .unwrap();
        db.execute(
            "INSERT INTO orchestration_v2_projection_runs VALUES ('r-sleep', 'th-sleep', 'completed', ?1, ?2)",
            params![iso(60_000), iso(2_000)],
        )
        .unwrap();
        db
    }

    #[test]
    fn a_poll_reads_the_snoozed_list_once_and_filters_asleep_threads_from_status_and_cards() {
        let db = snooze_db();
        let mut queries = Queries::for_connection(&db).unwrap();
        let snoozes = queries.snooze_state(&db, NOW).unwrap();
        assert_eq!(snoozes.len(), 1, "only the snoozed thread is read");
        assert_eq!(snoozes[0].thread_id, "th-sleep");
        assert!(snoozes[0].run.is_some(), "a wake has a card to bring back");
        let asleep = asleep_set(&snoozes, NOW);
        assert!(asleep.contains("th-sleep"));

        // A past timer is awake, so nothing is filtered.
        let db = snooze_db();
        db.execute(
            "UPDATE orchestration_v2_projection_threads SET payload_json = ?1 WHERE thread_id = 'th-sleep'",
            params![serde_json::json!({ "snoozedUntil": format_iso(NOW - 3_600_000), "snoozedAt": iso(60_000) }).to_string()],
        )
        .unwrap();
        let mut queries = Queries::for_connection(&db).unwrap();
        let snoozes = queries.snooze_state(&db, NOW).unwrap();
        assert!(
            !asleep_set(&snoozes, NOW).contains("th-sleep"),
            "a past timer is awake"
        );

        // With the future timer, the asleep thread is out of the status and the cards.
        let db = snooze_db();
        let mut queries = Queries::for_connection(&db).unwrap();
        let snoozes = queries.snooze_state(&db, NOW).unwrap();
        let asleep = asleep_set(&snoozes, NOW);
        let status = queries.compute_status(&db, NOW, Some(&asleep)).unwrap();
        assert_eq!(status.thread_id.as_deref(), Some("th-live"));
        let runs = queries.finished_runs(&db, NOW, Some(&asleep)).unwrap();
        assert_eq!(
            runs.iter().map(|r| r.run_id.as_str()).collect::<Vec<_>>(),
            ["r-live"]
        );
    }

    #[test]
    fn a_build_without_the_request_kind_column_still_reads_snoozes() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE orchestration_v2_projection_threads
               (thread_id TEXT, title TEXT, archived_at TEXT, deleted_at TEXT, payload_json TEXT);
             CREATE TABLE orchestration_v2_projection_runs
               (run_id TEXT, thread_id TEXT, status TEXT, requested_at TEXT, completed_at TEXT);
             CREATE TABLE orchestration_v2_projection_runtime_requests
               (thread_id TEXT, created_at TEXT, status TEXT);",
        )
        .unwrap();
        db.execute(
            "INSERT INTO orchestration_v2_projection_threads VALUES ('th-1', 'Old build', NULL, NULL, ?1)",
            params![serde_json::json!({ "snoozedUntil": format_iso(NOW + 3_600_000) }).to_string()],
        )
        .unwrap();
        let mut queries = Queries::for_connection(&db).unwrap();
        let snoozes = queries.snooze_state(&db, NOW).unwrap();
        assert_eq!(snoozes.len(), 1);
        assert_eq!(snoozes[0].facts.request_kind, None);
        assert!(asleep_set(&snoozes, NOW).contains("th-1"));
    }

    #[test]
    fn a_missing_requests_table_disables_snoozes_without_breaking_status() {
        let db = snooze_db();
        db.execute_batch("DROP TABLE orchestration_v2_projection_runtime_requests;")
            .unwrap();
        let mut queries = Queries::for_connection(&db).unwrap();
        assert!(queries.snooze_state(&db, NOW).unwrap().is_empty());
        assert!(queries.compute_status(&db, NOW, None).is_ok());
        assert_eq!(queries.finished_runs(&db, NOW, None).unwrap().len(), 2);
    }

    #[test]
    fn times_parse_and_format_as_iso() {
        assert_eq!(parse_time(Some("2026-11-25T10:00:00Z")), Some(NOW));
        assert_eq!(parse_time(Some("2026-11-25 10:00:00.000Z")), Some(NOW));
        assert_eq!(parse_time(Some("2026-11-25T12:00:00+02:00")), Some(NOW));
        assert_eq!(parse_time(Some("2026-11-25T10:00:00")), Some(NOW));
        assert_eq!(parse_time(None), None);
        assert_eq!(parse_time(Some("")), None);
        assert_eq!(parse_time(Some("not a time")), None);
        assert_eq!(format_iso(NOW), "2026-11-25T10:00:00.000Z");
        assert_eq!(format_iso(NOW + 999), "2026-11-25T10:00:00.999Z");
    }
}
