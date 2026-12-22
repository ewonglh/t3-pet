//! The optional live source, assembled in one place: the database poller with the live socket on
//! top, and the pairing the app was started with.
//!
//! The live source is rebuilt when the pairing changes (a new token, or unpairing), while the
//! database poller keeps running, so status events never stop. The token is held here only, never
//! sent to the overlay or the settings window and never logged.
//!
//! In preview mode there is no live source at all. The poller still reads the synthetic database
//! the launcher prepared, and Stop, Reply, Queue and Steer are answered here, in memory: a typed
//! reply is acknowledged with a simulated success and no transport is ever constructed.

use std::collections::VecDeque;
use std::sync::Mutex;

use t3pet_status::{
    CommandKind, CommandOutcome, FallbackStatusSource, FollowUp, LiveConfig, LiveError, LiveInfo,
    LivePhase, LiveStatusSource, Pairing, SqliteStatusPoller, StatusEvent,
};
use t3pet_ui::settings::{ConnectionStatus, ConnectionView};

use crate::preview;

pub struct LiveService {
    source: FallbackStatusSource,
    base_url: String,
    pairing: Option<Pairing>,
    via_env: bool,
    message: Option<String>,
    /// Preview only: the simulated command channel. `None` in production, where the socket is the
    /// only way to answer.
    simulation: Option<SimulatedCommands>,
}

impl LiveService {
    /// The poller starts at once. A saved pairing adds the live source; `via_env` says a test
    /// run's `T3PET_T3_TOKEN` is being exchanged, in memory only.
    pub fn new(
        db_path: impl Into<std::path::PathBuf>,
        poll_ms: u64,
        base_url: impl Into<String>,
        saved: Option<Pairing>,
        via_env: bool,
    ) -> Self {
        let base_url = base_url.into();
        let poller = SqliteStatusPoller::start(db_path, poll_ms);
        let live = saved.as_ref().map(|pairing| start_live(&base_url, pairing));
        Self {
            source: FallbackStatusSource::new(poller, live),
            base_url,
            pairing: saved,
            via_env,
            message: None,
            simulation: None,
        }
    }

    /// A preview: read-only polling of the synthetic database, plus an in-memory acknowledgement
    /// path for the reply bar. No socket is ever built, and any pairing this profile somehow
    /// contains is ignored rather than opened.
    pub fn preview(db_path: impl Into<std::path::PathBuf>, poll_ms: u64) -> Self {
        let poller = SqliteStatusPoller::start(db_path, poll_ms);
        Self {
            source: FallbackStatusSource::new(poller, None),
            base_url: String::new(),
            pairing: None,
            via_env: false,
            message: None,
            simulation: Some(SimulatedCommands::new()),
        }
    }

    pub fn drain(&mut self) -> Vec<StatusEvent> {
        let mut events = self.source.drain();
        if let Some(simulation) = &self.simulation {
            events.extend(simulation.take_answers());
        }
        events
    }

    pub fn set_poll_ms(&self, ms: u64) {
        self.source.set_poll_ms(ms);
    }

    pub fn info(&self) -> LiveInfo {
        self.source.live_info()
    }

    /// The live socket is up and has synchronised: Stop, Reply, Queue and Steer can be sent. In a
    /// preview the simulate path can always take them.
    pub fn can_command(&self) -> bool {
        self.simulation.is_some() || self.source.is_connected()
    }

    /// Stops a run (`run.interrupt`). Refused when the live socket is not ready: the poller cannot
    /// write. The answer arrives as [`StatusEvent::Command`].
    pub fn interrupt(&self, thread_id: &str, run_id: &str) -> Result<(), LiveError> {
        match &self.simulation {
            // Only the thread id is echoed back; no run is touched and nothing is sent.
            Some(simulation) => {
                simulation.answer(CommandKind::Stop, thread_id, None);
                Ok(())
            }
            None => self.source.interrupt(thread_id, run_id),
        }
    }

    /// Settles a thread (`thread.settle`), with the same refusal. `expected_latest_run_id` is the
    /// card's run, so T3 Code can refuse when the thread has moved on.
    pub fn settle(
        &self,
        thread_id: &str,
        expected_latest_run_id: Option<&str>,
    ) -> Result<(), LiveError> {
        match &self.simulation {
            Some(simulation) => {
                simulation.answer(CommandKind::Settle, thread_id, expected_latest_run_id);
                Ok(())
            }
            None => self.source.settle(thread_id, expected_latest_run_id),
        }
    }

    /// Snoozes a thread (`thread.snooze`) until an ISO time, with the same refusal.
    pub fn snooze(&self, thread_id: &str, until: &str) -> Result<(), LiveError> {
        match &self.simulation {
            Some(simulation) => {
                simulation.answer(CommandKind::Snooze, thread_id, None);
                Ok(())
            }
            None => self.source.snooze(thread_id, until),
        }
    }

    /// Sends a follow-up (`message.dispatch`), with the same refusal.
    pub fn dispatch(
        &self,
        thread_id: &str,
        text: &str,
        follow_up: FollowUp,
        target_run_id: Option<&str>,
    ) -> Result<(), LiveError> {
        match &self.simulation {
            // Nothing leaves this process: the text, its mode and the run id are not stored, sent
            // or logged. The card just needs the answer to clear its busy state.
            Some(simulation) => {
                simulation.answer(CommandKind::Send, thread_id, None);
                Ok(())
            }
            None => self
                .source
                .dispatch(thread_id, text, follow_up, target_run_id),
        }
    }

    /// The settings pane's view: a status chip, whether it lasts this run only, and a failure
    /// message. Never the token.
    pub fn view(&self) -> ConnectionView {
        if self.simulation.is_some() {
            // A preview reads sample data. It is never paired, and says so rather than showing a
            // connected chip that would imply a real T3 Code behind it. A refusal from Apply or
            // Retry replaces the standing sample note.
            let message = self
                .message
                .clone()
                .unwrap_or_else(|| preview::CONNECTION_SAMPLE.to_owned());
            return ConnectionView {
                status: ConnectionStatus::NotPaired,
                via_env: false,
                message: Some(message),
            };
        }
        let info = self.info();
        let status = match info.phase {
            LivePhase::Connected => ConnectionStatus::Connected,
            LivePhase::Connecting => ConnectionStatus::Connecting,
            LivePhase::Failed => ConnectionStatus::Failed,
            LivePhase::Off => ConnectionStatus::NotPaired,
        };
        ConnectionView {
            status,
            via_env: info.paired && self.via_env,
            message: self.message.clone(),
        }
    }

    /// Use a new pairing (already exchanged and saved by the caller), or none for the poller
    /// alone. Rebuilds only the live source; the poller and the runs already reported stay.
    pub fn apply_pairing(&mut self, pairing: Option<Pairing>, via_env: bool) {
        if self.simulation.is_some() {
            // A preview never pairs: it has no saved token to apply and no socket to rebuild.
            self.message = Some(preview::PAIRING_OFF.to_owned());
            return;
        }
        let live = pairing
            .as_ref()
            .map(|pairing| start_live(&self.base_url, pairing));
        self.source.set_live(live);
        self.pairing = pairing;
        self.via_env = via_env;
        self.message = None;
    }

    /// Rebuild the live source on the current pairing: what Settings > Connection's Retry does.
    pub fn retry(&mut self) {
        if self.simulation.is_some() {
            self.message = Some(preview::PAIRING_OFF.to_owned());
            return;
        }
        let live = self
            .pairing
            .as_ref()
            .map(|pairing| start_live(&self.base_url, pairing));
        self.source.set_live(live);
        self.message = None;
    }

    /// An exchange that failed, for the pane. Never the token.
    pub fn set_message(&mut self, message: impl Into<String>) {
        self.message = Some(message.into());
    }

    pub fn stop(&mut self) {
        self.source.stop();
    }
}

fn start_live(base_url: &str, pairing: &Pairing) -> LiveStatusSource {
    let mut config = LiveConfig::from_env();
    config.base_url = if pairing.server.is_empty() {
        base_url.to_owned()
    } else {
        pairing.server.clone()
    };
    config.token = pairing.token.clone();
    LiveStatusSource::start(config)
}

/// A preview's in-memory command answers. Nothing here reaches a socket, a thread or a file: a
/// Stop or a send gets a simulated success on the next drain, which is all the reply bar's typing
/// and focus checks need.
struct SimulatedCommands {
    answers: Mutex<VecDeque<StatusEvent>>,
}

impl SimulatedCommands {
    fn new() -> Self {
        Self {
            answers: Mutex::new(VecDeque::new()),
        }
    }

    fn answer(&self, kind: CommandKind, thread_id: &str, run_id: Option<&str>) {
        let outcome = CommandOutcome {
            kind,
            thread_id: thread_id.to_owned(),
            run_id: run_id.map(str::to_owned),
            ok: true,
            error: None,
        };
        if let Ok(mut answers) = self.answers.lock() {
            answers.push_back(StatusEvent::Command(outcome));
        }
    }

    fn take_answers(&self) -> Vec<StatusEvent> {
        match self.answers.lock() {
            Ok(mut answers) => answers.drain(..).collect(),
            Err(poisoned) => poisoned.into_inner().drain(..).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_answers_a_stop_and_a_send_without_a_transport() {
        let absent = std::env::temp_dir().join("t3pet-preview-absent.sqlite");
        let mut service = LiveService::preview(absent, 60);
        assert!(
            service.can_command(),
            "the simulate path can always take one"
        );

        service.interrupt("thread-1", "run-1").unwrap();
        service
            .dispatch("thread-1", "typed reply", FollowUp::Start, None)
            .unwrap();

        let answers: Vec<CommandOutcome> = service
            .drain()
            .into_iter()
            .filter_map(|event| match event {
                StatusEvent::Command(outcome) => Some(outcome),
                _ => None,
            })
            .collect();
        assert_eq!(answers.len(), 2);
        assert!(answers.iter().all(|answer| answer.ok));
        assert_eq!(answers[0].kind, CommandKind::Stop);
        assert_eq!(answers[1].kind, CommandKind::Send);
        assert_eq!(answers[1].thread_id, "thread-1");
        // Drained once, and never replayed.
        let replayed = service.drain();
        let replayed_any = replayed
            .iter()
            .any(|event| matches!(event, StatusEvent::Command(_)));
        assert!(!replayed_any, "an answer is reported once");
    }

    #[test]
    fn a_preview_never_claims_a_pairing() {
        let mut service = LiveService::preview(std::env::temp_dir().join("absent.sqlite"), 60);
        let view = service.view();
        assert_eq!(view.status, ConnectionStatus::NotPaired);
        assert!(!view.via_env);
        assert_eq!(view.message.as_deref(), Some(preview::CONNECTION_SAMPLE));
        assert!(!service.info().paired);

        // Applying or retrying a pairing explains the limit and opens nothing.
        service.apply_pairing(None, false);
        assert_eq!(
            service.view().message.as_deref(),
            Some(preview::PAIRING_OFF)
        );
        service.retry();
        assert_eq!(
            service.view().message.as_deref(),
            Some(preview::PAIRING_OFF)
        );
        assert!(!service.info().paired);
        assert!(!service.source.is_paired());
    }

    #[test]
    fn production_starts_unpaired_and_never_simulates() {
        let service = LiveService::new(
            std::env::temp_dir().join("t3pet-production-absent.sqlite"),
            250,
            "http://127.0.0.1:3773",
            None,
            false,
        );
        assert!(service.simulation.is_none());
        assert!(!service.can_command(), "no socket, so no command");
        // A live command is refused by the source rather than answered by a fake. The source
        // never constructs a socket without a token, so this checks the refusal path only.
        assert!(service.interrupt("thread", "run").is_err());
        assert!(service.settle("thread", Some("run")).is_err());
        assert!(
            service
                .snooze("thread", t3pet_core::INDEFINITE_SNOOZE_UNTIL)
                .is_err()
        );
        assert_eq!(service.view().status, ConnectionStatus::NotPaired);
    }
}
