//! The optional live source, assembled in one place: the database poller with the live socket on
//! top, and the pairing the app was started with.
//!
//! The live source is rebuilt when the pairing changes (a new token, or unpairing), while the
//! database poller keeps running, so status events never stop. The token is held here only, never
//! sent to the overlay or the settings window and never logged.

use t3pet_status::{
    FallbackStatusSource, FollowUp, LiveConfig, LiveError, LiveInfo, LivePhase, LiveStatusSource,
    Pairing, SqliteStatusPoller, StatusEvent,
};
use t3pet_ui::settings::{ConnectionStatus, ConnectionView};

pub struct LiveService {
    source: FallbackStatusSource,
    base_url: String,
    pairing: Option<Pairing>,
    via_env: bool,
    message: Option<String>,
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
        }
    }

    pub fn drain(&mut self) -> Vec<StatusEvent> {
        self.source.drain()
    }

    pub fn set_poll_ms(&self, ms: u64) {
        self.source.set_poll_ms(ms);
    }

    pub fn info(&self) -> LiveInfo {
        self.source.live_info()
    }

    /// The live socket is up and has synchronised: Stop, Reply, Queue and Steer can be sent.
    pub fn can_command(&self) -> bool {
        self.source.is_connected()
    }

    /// Stops a run (`run.interrupt`). Refused when the live socket is not ready: the poller cannot
    /// write. The answer arrives as [`StatusEvent::Command`].
    pub fn interrupt(&self, thread_id: &str, run_id: &str) -> Result<(), LiveError> {
        self.source.interrupt(thread_id, run_id)
    }

    /// Sends a follow-up (`message.dispatch`), with the same refusal.
    pub fn dispatch(
        &self,
        thread_id: &str,
        text: &str,
        follow_up: FollowUp,
        target_run_id: Option<&str>,
    ) -> Result<(), LiveError> {
        self.source
            .dispatch(thread_id, text, follow_up, target_run_id)
    }

    /// The settings pane's view: a status chip, whether it lasts this run only, and a failure
    /// message. Never the token.
    pub fn view(&self) -> ConnectionView {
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
