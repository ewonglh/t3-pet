//! Both status sources behind one stream: the database poller (always) and the optional live
//! WebSocket source.
//!
//! The poller runs the pet on its own. When a pairing is stored, the live source is tried too;
//! while it is connected and has synchronised its shell, its status wins, and whenever it is not
//! (not connected, refused, dropped, reconnecting) the poller's status is what the pet shows. A
//! live "idle" never overrides a polled run, because a socket that has not caught up is a gap, not
//! the truth. The live card's thought can only come from the database, so it is copied onto a live
//! working card for the same thread.
//!
//! A live connection failure never reaches the pet as an error: [`SourceMode`] is the poller's
//! while the socket is not connected. `LivePhase` and [`LiveInfo`] are for the settings pane.

use std::collections::HashSet;

use t3pet_core::cards::{CompletedRun, LiveState};
use t3pet_core::snooze::SnoozeChange;

use crate::live::{FollowUp, LiveError, LiveStatusSource};
use crate::poller::{SourceMode, SqliteStatusPoller, StatusEvent};
use crate::queries::ActivityStatus;

/// What the live connection is doing, for Settings > Connection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LivePhase {
    /// No pairing token: the database poller is the only source.
    #[default]
    Off,
    /// A token exists; the socket is opening or waiting for the shell.
    Connecting,
    /// The shell has synchronised and status is live.
    Connected,
    /// The socket was refused or dropped and is backing off.
    Failed,
}

/// The pairing view the settings pane may show. It never carries the token or its characters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LiveInfo {
    pub paired: bool,
    pub phase: LivePhase,
    pub connected: bool,
}

/// A live status is used rather than the polled one when it exists and is not idle: a live
/// "idle" while the poller still sees a run is a gap in the socket's state, not the truth.
pub fn prefer_live(
    live: Option<&ActivityStatus>,
    polled: Option<&ActivityStatus>,
) -> Option<ActivityStatus> {
    let Some(live) = live else {
        return polled.cloned();
    };
    if live.state == t3pet_core::PetState::Idle
        && polled.is_some_and(|polled| polled.state != t3pet_core::PetState::Idle)
    {
        return polled.cloned();
    }
    Some(with_thought(live, polled))
}

/// Copy the polled thought onto a live working card for the same thread, and leave everything else
/// alone. The socket carries no reasoning and the poll is up to one interval behind.
pub fn with_thought(live: &ActivityStatus, polled: Option<&ActivityStatus>) -> ActivityStatus {
    let mut status = live.clone();
    if status.state != t3pet_core::PetState::Working {
        return status;
    }
    let (Some(card), Some(polled)) = (status.live.as_mut(), polled) else {
        return status;
    };
    if card.state != LiveState::Working {
        return status;
    }
    let Some(polled_card) = polled.live.as_ref() else {
        return status;
    };
    let Some(thought) = polled_card.thought.clone() else {
        return status;
    };
    if card.thread_id.is_some()
        && card.thread_id == polled_card.thread_id
        && polled.state == t3pet_core::PetState::Working
    {
        card.thought = Some(thought);
    }
    status
}

/// Records run ids already handed to the card store, so a run both sources report (or the same
/// source twice) becomes one card.
#[derive(Default)]
pub struct RunDeduper {
    seen: HashSet<String>,
}

impl RunDeduper {
    /// True the first time this run id is seen.
    pub fn accept(&mut self, run: &CompletedRun) -> bool {
        self.seen.insert(run.run_id.clone())
    }
}

/// One status stream over the poller and an optional live source, owned beside it.
pub struct FallbackStatusSource {
    poller: SqliteStatusPoller,
    live: Option<LiveStatusSource>,
    poll_activity: Option<ActivityStatus>,
    live_activity: Option<ActivityStatus>,
    poll_mode: Option<SourceMode>,
    live_failed: bool,
    emitted_activity: Option<Option<ActivityStatus>>,
    emitted_mode: Option<SourceMode>,
    runs: RunDeduper,
}

impl FallbackStatusSource {
    /// Wraps a started poller. `live` may be replaced later with [`Self::set_live`]; both source
    /// constructors start their own threads.
    pub fn new(poller: SqliteStatusPoller, live: Option<LiveStatusSource>) -> Self {
        Self {
            poller,
            live,
            poll_activity: None,
            live_activity: None,
            poll_mode: None,
            live_failed: false,
            emitted_activity: None,
            emitted_mode: None,
            runs: RunDeduper::default(),
        }
    }

    /// Replaces the live source (a new pairing, an unpair, or a retry), keeping the database poller
    /// and the runs already reported. The old socket is stopped on its own thread: closing a
    /// connection can wait on a ticket request, which must not stall the 100 ms status loop.
    pub fn set_live(&mut self, live: Option<LiveStatusSource>) {
        if let Some(mut old) = self.live.take() {
            let _ = std::thread::Builder::new()
                .name("t3pet-live-stop".to_owned())
                .spawn(move || old.stop());
        }
        self.live = live;
        self.live_activity = None;
        self.live_failed = false;
        self.emitted_activity = None;
        self.emitted_mode = None;
    }

    pub fn is_paired(&self) -> bool {
        self.live.is_some()
    }

    /// The socket is up and its shell has synchronised: status from it is live.
    pub fn is_connected(&self) -> bool {
        self.live.as_ref().is_some_and(LiveStatusSource::is_ready)
    }

    /// What Settings > Connection shows.
    pub fn live_info(&self) -> LiveInfo {
        let Some(live) = self.live.as_ref() else {
            return LiveInfo::default();
        };
        let connected = live.is_ready();
        let phase = if connected {
            LivePhase::Connected
        } else if self.live_failed {
            LivePhase::Failed
        } else {
            LivePhase::Connecting
        };
        LiveInfo {
            paired: true,
            phase,
            connected,
        }
    }

    /// The poller's title, unless the live source has a fresher one.
    pub fn latest_title(&self) -> String {
        let live = self
            .live
            .as_ref()
            .map(LiveStatusSource::latest_title)
            .unwrap_or_default();
        if live.is_empty() {
            self.poller.latest_title()
        } else {
            live
        }
    }

    /// Stops a run on the live socket. Refused when the socket is not live: the poller cannot
    /// write, so a click with no live connection has nothing behind it.
    pub fn interrupt(&self, thread_id: &str, run_id: &str) -> Result<(), LiveError> {
        let live = self
            .live
            .as_ref()
            .filter(|live| live.is_ready())
            .ok_or_else(LiveError::not_connected)?;
        live.interrupt(thread_id, run_id)
    }

    /// Settles a thread on the live socket (`thread.settle`). `expected_latest_run_id` is the live
    /// card's latest run, or `None` when it is unknown. Refused like Stop when the socket is not
    /// live: the poller cannot write.
    pub fn settle(
        &self,
        thread_id: &str,
        expected_latest_run_id: Option<&str>,
    ) -> Result<(), LiveError> {
        let live = self
            .live
            .as_ref()
            .filter(|live| live.is_ready())
            .ok_or_else(LiveError::not_connected)?;
        live.settle(thread_id, expected_latest_run_id)
    }

    /// Snoozes a thread on the live socket (`thread.snooze`) until `snoozed_until`, an ISO
    /// timestamp. Refused like Stop when the socket is not live.
    pub fn snooze(&self, thread_id: &str, snoozed_until: &str) -> Result<(), LiveError> {
        let live = self
            .live
            .as_ref()
            .filter(|live| live.is_ready())
            .ok_or_else(LiveError::not_connected)?;
        live.snooze(thread_id, snoozed_until)
    }

    /// Sends a message over the live socket (Reply, Queue or Steer), with the same refusal.
    pub fn dispatch(
        &self,
        thread_id: &str,
        text: &str,
        follow_up: FollowUp,
        target_run_id: Option<&str>,
    ) -> Result<(), LiveError> {
        let live = self
            .live
            .as_ref()
            .filter(|live| live.is_ready())
            .ok_or_else(LiveError::not_connected)?;
        live.dispatch(thread_id, text, follow_up, target_run_id)
    }

    pub fn set_poll_ms(&self, ms: u64) {
        self.poller.set_poll_ms(ms);
    }

    /// Every merged event since the last call, in the order the pet should see them.
    pub fn drain(&mut self) -> Vec<StatusEvent> {
        let mut completed = Vec::new();
        let mut snoozes: Vec<SnoozeChange> = Vec::new();
        for event in self.poller.drain() {
            match event {
                StatusEvent::Activity(activity) => self.poll_activity = activity,
                StatusEvent::RunCompleted(run) => completed.push(run),
                StatusEvent::Mode(mode) => self.poll_mode = Some(mode),
                StatusEvent::Snooze(change) => snoozes.push(change),
                StatusEvent::Command(_) => {} // the poller has no socket to answer on
            }
        }
        let mut commands = Vec::new();
        if let Some(live) = self.live.as_ref() {
            for event in live.drain() {
                match event {
                    StatusEvent::Activity(activity) => self.live_activity = activity,
                    StatusEvent::RunCompleted(run) => completed.push(run),
                    StatusEvent::Snooze(change) => snoozes.push(change),
                    StatusEvent::Command(outcome) => commands.push(outcome),
                    StatusEvent::Mode(mode) => match mode {
                        SourceMode::Live => self.live_failed = false,
                        SourceMode::Error => {
                            self.live_failed = true;
                            self.live_activity = None;
                        }
                        SourceMode::Demo => {}
                    },
                }
            }
        }

        let mut events = Vec::new();
        for outcome in commands {
            events.push(StatusEvent::Command(outcome));
        }
        let mode = if self.is_connected() {
            Some(SourceMode::Live)
        } else {
            self.poll_mode
        };
        if let Some(mode) = mode
            && self.emitted_mode != Some(mode)
        {
            self.emitted_mode = Some(mode);
            events.push(StatusEvent::Mode(mode));
        }

        // Each source watches its own snooze changes. Keep both: the live event may supply a
        // completed card that was missing from the poller's earlier wake event.
        for change in snoozes {
            events.push(StatusEvent::Snooze(change));
        }

        for run in completed {
            if self.runs.accept(&run) {
                events.push(StatusEvent::RunCompleted(run));
            }
        }

        let activity = if self.is_connected() {
            prefer_live(self.live_activity.as_ref(), self.poll_activity.as_ref())
        } else {
            self.poll_activity.clone()
        };
        if self.emitted_activity != Some(activity.clone()) {
            self.emitted_activity = Some(activity.clone());
            events.push(StatusEvent::Activity(activity));
        }

        events
    }

    pub fn stop(&mut self) {
        self.poller.stop();
        if let Some(mut live) = self.live.take() {
            live.stop();
        }
    }
}

impl Drop for FallbackStatusSource {
    fn drop(&mut self) {
        if let Some(mut live) = self.live.take() {
            live.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use t3pet_core::PetState;
    use t3pet_core::cards::{CompletedRun, LiveCard, LiveState, RunOutcome};

    use super::*;

    fn status(state: PetState, thread: &str, live: Option<LiveCard>) -> ActivityStatus {
        ActivityStatus {
            state,
            title: thread.to_owned(),
            count: 1,
            key: format!("{state:?}:{thread}"),
            thread_id: (!thread.is_empty()).then(|| thread.to_owned()),
            live,
        }
    }

    fn card(thread: &str, state: LiveState, thought: Option<&str>) -> LiveCard {
        LiveCard {
            state,
            title: thread.to_owned(),
            thread_id: Some(thread.to_owned()),
            run_id: None,
            more: 0,
            subagents: 0,
            thread_ids: vec![thread.to_owned()],
            thought: thought.map(str::to_owned),
        }
    }

    #[test]
    fn a_live_idle_never_overrides_a_polled_run() {
        let idle = status(PetState::Idle, "", None);
        let working = status(
            PetState::Working,
            "th-1",
            Some(card("th-1", LiveState::Working, None)),
        );
        assert_eq!(
            prefer_live(Some(&idle), Some(&working)),
            Some(working.clone()),
            "the poller still sees a run"
        );
        assert_eq!(prefer_live(None, Some(&working)), Some(working.clone()));
        assert_eq!(prefer_live(Some(&idle), None), Some(idle));
    }

    #[test]
    fn a_live_status_wins_and_the_polled_thought_rides_along_on_the_same_working_thread() {
        let live = status(
            PetState::Working,
            "th-1",
            Some(card("th-1", LiveState::Working, None)),
        );
        let polled = status(
            PetState::Working,
            "th-1",
            Some(card("th-1", LiveState::Working, Some("Reading the parser"))),
        );
        let preferred = prefer_live(Some(&live), Some(&polled)).expect("a status");
        assert_eq!(preferred.state, PetState::Working);
        assert_eq!(
            preferred.live.expect("a live card").thought.as_deref(),
            Some("Reading the parser")
        );

        // Another thread's thought, a waiting card, or no thought leaves the live status alone.
        let other = status(
            PetState::Working,
            "th-2",
            Some(card("th-2", LiveState::Working, Some("Elsewhere"))),
        );
        assert_eq!(
            prefer_live(Some(&live), Some(&other))
                .and_then(|status| status.live)
                .and_then(|card| card.thought),
            None
        );
        let waiting = status(
            PetState::Waiting,
            "th-1",
            Some(card("th-1", LiveState::Waiting, None)),
        );
        let polled_waiting = status(
            PetState::Waiting,
            "th-1",
            Some(card("th-1", LiveState::Waiting, Some("x"))),
        );
        assert_eq!(
            prefer_live(Some(&waiting), Some(&polled_waiting)),
            Some(waiting)
        );
    }

    #[test]
    fn a_run_reported_by_both_sources_becomes_one_card() {
        let mut runs = RunDeduper::default();
        let run = |id: &str| {
            CompletedRun::new(
                id,
                "th-1",
                "Fix login",
                RunOutcome::Completed,
                1_700_000_000_000,
                "",
            )
        };
        assert!(runs.accept(&run("r1")));
        assert!(
            !runs.accept(&run("r1")),
            "the poller and the socket replay r1"
        );
        assert!(runs.accept(&run("r2")));
    }

    #[test]
    fn an_unpaired_fallback_refuses_a_settle_and_a_snooze_exactly_like_a_stop() {
        let absent = std::env::temp_dir().join("t3pet-fallback-absent.sqlite");
        let source = FallbackStatusSource::new(SqliteStatusPoller::start(absent, 60), None);
        let stop_refusal = source
            .interrupt("th-1", "r1")
            .expect_err("no live socket, so no stop");
        assert_eq!(stop_refusal.message, "not connected");
        for expected in [Some("r1"), None] {
            let settle_refusal = source
                .settle("th-1", expected)
                .expect_err("no live socket, so no settle");
            assert_eq!(settle_refusal, stop_refusal, "the refusal matches stop");
        }
        let snooze_refusal = source
            .snooze("th-1", t3pet_core::INDEFINITE_SNOOZE_UNTIL)
            .expect_err("no live socket, so no snooze");
        assert_eq!(snooze_refusal, stop_refusal, "the refusal matches stop");
    }
}
