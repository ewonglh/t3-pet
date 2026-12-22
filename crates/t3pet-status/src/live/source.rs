//! The optional live source: T3 Code's own orchestration WebSocket, so the pet follows runs as
//! they change instead of waiting for the next database poll.
//!
//! Authentication is a bearer token that mints a short-lived WebSocket ticket over HTTP; the
//! ticket goes in the `/ws` query string with `orchestrationProtocol=2`. The token is never sent to
//! the UI and this module never writes it.
//!
//! Everything that can fail is a normal path: no token, a refused ticket, a dropped socket. Each
//! leaves the source "not connected" and retries with backoff (1 s doubling to 30 s, with jitter; a
//! refused token backs off to 30 s at once) rather than spinning. Events come out as the poller's
//! [`StatusEvent`]s, so the app can swap this source in without learning a second interface.
//!
//! The transport is a trait so tests inject frames; [`crate::live::WebSocketTransport`] is the real
//! one, on a plain blocking thread (no async runtime).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use t3pet_core::snooze::{SnoozeWatcher, state_of};

use crate::poller::{CommandKind, CommandOutcome, SourceMode, StatusEvent};
use crate::queries::ActivityStatus;

use super::frames::{
    CommandError, DispatchMode, Frame, PROTOCOL, RpcExit, SUBSCRIBE_SHELL, ack_frame,
    dispatch_request_frame, interrupt_command, message_dispatch_command, pong_frame, request_frame,
    settle_command, snooze_command, subscribe_shell_input,
};
use super::shell::{ShellItem, ShellModel};

/// T3 Code's local server.
pub const DEFAULT_BASE_URL: &str = "http://127.0.0.1:3773";
/// Where a bearer token mints a WebSocket ticket.
pub const TICKET_PATH: &str = "/api/auth/websocket-ticket/rpc";
pub const WS_PATH: &str = "/ws";
/// How long a Stop or a sent message waits for its `Exit` before it is reported as unanswered.
pub const REQUEST_TIMEOUT_MS: u64 = 5_000;

/// Which way a message reaches a thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FollowUp {
    /// A Reply to a completed card: start a run now.
    Start,
    /// Queue: wait behind the run that is going.
    Queue,
    /// Steer: feed the run that is going.
    Steer,
}

impl FollowUp {
    pub fn mode(self) -> DispatchMode {
        match self {
            Self::Start => DispatchMode::StartImmediately,
            Self::Queue => DispatchMode::QueueAfterActive,
            Self::Steer => DispatchMode::SteerActive,
        }
    }
}

/// Backoff between attempts: 1 s, 2 s, 4 s … capped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Backoff {
    pub first_ms: u64,
    pub max_ms: u64,
}

impl Default for Backoff {
    fn default() -> Self {
        Self {
            first_ms: 1_000,
            max_ms: 30_000,
        }
    }
}

/// What the live source needs to connect.
#[derive(Clone, PartialEq, Eq)]
pub struct LiveConfig {
    /// T3 Code's HTTP base, such as `http://127.0.0.1:3773`.
    pub base_url: String,
    /// The pairing token, empty when the owner has not paired.
    pub token: String,
    /// One log line per frame (type, request id, item kinds only), never its values.
    pub debug: bool,
    /// How long a command waits for its answer before it is reported as unanswered.
    pub request_timeout_ms: u64,
    pub backoff: Backoff,
}

impl std::fmt::Debug for LiveConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LiveConfig")
            .field("base_url", &self.base_url)
            .field("token", &"***")
            .field("debug", &self.debug)
            .field("request_timeout_ms", &self.request_timeout_ms)
            .field("backoff", &self.backoff)
            .finish()
    }
}

impl Default for LiveConfig {
    fn default() -> Self {
        Self {
            base_url: DEFAULT_BASE_URL.to_owned(),
            token: String::new(),
            debug: false,
            request_timeout_ms: REQUEST_TIMEOUT_MS,
            backoff: Backoff::default(),
        }
    }
}

impl LiveConfig {
    /// The defaults, with `T3PET_T3_URL`, `T3PET_T3_TOKEN` and `T3PET_T3_DEBUG=1` overrides. The
    /// token override is for a test run; the app reads the saved token from its encrypted store.
    pub fn from_env() -> Self {
        let mut config = Self::default();
        if let Ok(value) = std::env::var("T3PET_T3_URL")
            && let Some(url) = checked_url(&value)
        {
            config.base_url = url;
        }
        if let Ok(token) = std::env::var("T3PET_T3_TOKEN") {
            config.token = token.trim().to_owned();
        }
        config.debug = std::env::var("T3PET_T3_DEBUG").is_ok_and(|value| value == "1");
        config
    }

    pub fn paired(&self) -> bool {
        !self.token.trim().is_empty()
    }
}

/// A `T3PET_T3_URL` value the app may use: any `https` server, or `http` on a loopback host. An
/// override that fails the rule is ignored, leaving the default local server in place.
fn checked_url(value: &str) -> Option<String> {
    let url = value.trim().trim_end_matches('/');
    (!url.is_empty() && crate::pairing::check_server(url).is_ok()).then(|| url.to_owned())
}

/// Why a connection attempt failed. An auth failure backs off to the maximum at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// T3 Code refused the token (401 or 403): retry slowly, the token will not change by itself.
    Auth,
    /// Unreachable, a non-success status, or a dropped socket.
    Network,
    /// A response or frame this client cannot use.
    Protocol,
}

/// A failed attempt, as a readable line that never contains the token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveError {
    pub kind: ErrorKind,
    pub message: String,
}

impl LiveError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    /// The socket is not up (or its shell has not synchronised): nothing can be sent.
    pub fn not_connected() -> Self {
        Self::new(ErrorKind::Network, "not connected")
    }
}

impl std::fmt::Display for LiveError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for LiveError {}

/// What one blocking read found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Incoming {
    /// One text frame.
    Frame(String),
    /// Nothing yet; read again. A real socket uses a short read timeout so a stop is noticed.
    Idle,
    /// The socket is gone, for this reason.
    Closed(String),
}

/// One open connection. Sends and reads happen on the source's thread.
pub trait Connection: Send {
    fn send(&mut self, text: &str) -> Result<(), String>;
    fn recv(&mut self) -> Incoming;
}

/// Opens a connection: fetches a ticket, then upgrades. Tests supply a fake.
pub trait Transport: Send {
    fn connect(&mut self, config: &LiveConfig) -> Result<Box<dyn Connection>, LiveError>;
}

/// A log sink. It is never given the token, a thread title or a message body.
pub type Log = Box<dyn Fn(&str) + Send>;

/// How the source waits between attempts; injected so tests do not spend real time.
pub trait Sleeper: Send {
    /// Waits `ms`, returning true when the source was stopped meanwhile.
    fn sleep(&mut self, ms: u64, stopped: &AtomicBool) -> bool;
}

/// The real sleeper, checking the stop flag every 50 ms.
pub struct ThreadSleeper;

impl Sleeper for ThreadSleeper {
    fn sleep(&mut self, ms: u64, stopped: &AtomicBool) -> bool {
        let deadline = Instant::now() + Duration::from_millis(ms);
        loop {
            if stopped.load(Ordering::SeqCst) {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return stopped.load(Ordering::SeqCst);
            }
            thread::sleep(Duration::from_millis(50).min(deadline - now));
        }
    }
}

/// One command the UI asked for, queued for the socket-owning thread.
enum Command {
    Stop {
        thread_id: String,
        run_id: String,
    },
    Settle {
        thread_id: String,
        expected_latest_run_id: Option<String>,
    },
    Snooze {
        thread_id: String,
        snoozed_until: String,
    },
    Send {
        thread_id: String,
        text: String,
        mode: FollowUp,
        target_run_id: Option<String>,
    },
}

impl Command {
    /// What to report if this command never reaches the socket.
    fn parts(&self) -> (CommandKind, &str) {
        match self {
            Self::Stop { thread_id, .. } => (CommandKind::Stop, thread_id),
            Self::Settle { thread_id, .. } => (CommandKind::Settle, thread_id),
            Self::Snooze { thread_id, .. } => (CommandKind::Snooze, thread_id),
            Self::Send { thread_id, .. } => (CommandKind::Send, thread_id),
        }
    }

    /// The run a settle is for, so its answer finds the right card.
    fn settle_run(&self) -> Option<String> {
        match self {
            Self::Settle {
                expected_latest_run_id,
                ..
            } => expected_latest_run_id.clone(),
            Self::Stop { .. } | Self::Snooze { .. } | Self::Send { .. } => None,
        }
    }

    /// The frame to send and what to report when it is answered.
    fn into_request(self, id: &str) -> Result<(Frame, CommandKind, String), CommandError> {
        let command_id = new_uuid();
        match self {
            Self::Stop { thread_id, run_id } => Ok((
                dispatch_request_frame(
                    id,
                    interrupt_command(&command_id, &thread_id, &run_id, None, None),
                ),
                CommandKind::Stop,
                thread_id,
            )),
            Self::Settle {
                thread_id,
                expected_latest_run_id,
            } => Ok((
                dispatch_request_frame(
                    id,
                    settle_command(&command_id, &thread_id, expected_latest_run_id.as_deref()),
                ),
                CommandKind::Settle,
                thread_id,
            )),
            Self::Snooze {
                thread_id,
                snoozed_until,
            } => Ok((
                dispatch_request_frame(id, snooze_command(&command_id, &thread_id, &snoozed_until)),
                CommandKind::Snooze,
                thread_id,
            )),
            Self::Send {
                thread_id,
                text,
                mode,
                target_run_id,
            } => {
                let command = message_dispatch_command(
                    &command_id,
                    &new_uuid(),
                    &thread_id,
                    &text,
                    mode.mode(),
                    target_run_id.as_deref(),
                )?;
                Ok((
                    dispatch_request_frame(id, command),
                    CommandKind::Send,
                    thread_id,
                ))
            }
        }
    }
}

/// A fresh command or message id: T3 refuses a command without one.
fn new_uuid() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// A request that was sent and is waiting for its `Exit`.
struct Pending {
    kind: CommandKind,
    thread_id: String,
    run_id: Option<String>,
    sent_at: Instant,
}

struct Shared {
    stopped: AtomicBool,
    connected: AtomicBool,
    ready: AtomicBool,
    latest_title: Mutex<String>,
}

/// Polls nothing: T3's shell pushes. The methods mirror [`crate::SqliteStatusPoller`] so the app can
/// swap one for the other while [`crate::live::Fallback`] is not built yet.
pub struct LiveStatusSource {
    events: Receiver<StatusEvent>,
    shared: Arc<Shared>,
    commands: Sender<Command>,
    worker: Option<JoinHandle<()>>,
    paired: bool,
}

impl LiveStatusSource {
    /// Connects to T3 Code with the real WebSocket transport.
    pub fn start(config: LiveConfig) -> Self {
        Self::start_with(
            config,
            Box::new(super::transport::WebSocketTransport),
            Box::new(|line| eprintln!("{line}")),
            Box::new(ThreadSleeper),
        )
    }

    /// The same, with a transport, logger and sleeper supplied (tests use all three).
    pub fn start_with(
        config: LiveConfig,
        transport: Box<dyn Transport>,
        log: Log,
        sleeper: Box<dyn Sleeper>,
    ) -> Self {
        let paired = config.paired();
        let shared = Arc::new(Shared {
            stopped: AtomicBool::new(false),
            connected: AtomicBool::new(false),
            ready: AtomicBool::new(false),
            latest_title: Mutex::new(String::new()),
        });
        let (events, receiver) = mpsc::channel();
        let (commands, command_rx) = mpsc::channel();
        let worker = {
            let shared = Arc::clone(&shared);
            let timeout = Duration::from_millis(config.request_timeout_ms);
            thread::Builder::new()
                .name("t3pet-live".to_owned())
                .spawn(move || {
                    Worker::new(shared, events, command_rx, timeout, log, config.debug)
                        .run(config, transport, sleeper)
                })
                .expect("to start the live status thread")
        };
        Self {
            events: receiver,
            shared,
            commands,
            worker: Some(worker),
            paired,
        }
    }

    /// Every event since the last call.
    pub fn drain(&self) -> Vec<StatusEvent> {
        self.events.try_iter().collect()
    }

    /// The socket is up. Status from here on may still be the poller's until the shell synchronises.
    pub fn is_connected(&self) -> bool {
        self.shared.connected.load(Ordering::SeqCst)
    }

    /// The socket is up and the shell snapshot has arrived: status from here on is live.
    pub fn is_ready(&self) -> bool {
        self.shared.ready.load(Ordering::SeqCst)
    }

    /// Whether a pairing token was supplied at start-up.
    pub fn is_paired(&self) -> bool {
        self.paired
    }

    /// The newest live thread title seen, for a bubble caption.
    pub fn latest_title(&self) -> String {
        self.shared
            .latest_title
            .lock()
            .map(|title| title.clone())
            .unwrap_or_default()
    }

    /// Stops a run (`run.interrupt`). `run_id` is the live card's active run. Queued for the
    /// socket thread; the answer arrives as [`StatusEvent::Command`]. Refused when the shell is
    /// not synchronised, or when there is no run to name.
    pub fn interrupt(&self, thread_id: &str, run_id: &str) -> Result<(), LiveError> {
        if !self.is_ready() {
            return Err(LiveError::not_connected());
        }
        if thread_id.is_empty() || run_id.is_empty() {
            return Err(LiveError::new(
                ErrorKind::Protocol,
                "nothing is running on that thread",
            ));
        }
        self.send_command(Command::Stop {
            thread_id: thread_id.to_owned(),
            run_id: run_id.to_owned(),
        })
    }

    /// Settles a thread (`thread.settle`). `expected_latest_run_id` is the live card's latest run,
    /// or `None` when it is unknown: it is then left out of the command. Queued for the socket
    /// thread; the answer arrives as [`StatusEvent::Command`]. Refused when the shell is not
    /// synchronised, or when there is no thread to settle.
    pub fn settle(
        &self,
        thread_id: &str,
        expected_latest_run_id: Option<&str>,
    ) -> Result<(), LiveError> {
        if !self.is_ready() {
            return Err(LiveError::not_connected());
        }
        if thread_id.is_empty() {
            return Err(LiveError::new(
                ErrorKind::Protocol,
                "nothing to settle on that thread",
            ));
        }
        self.send_command(Command::Settle {
            thread_id: thread_id.to_owned(),
            expected_latest_run_id: expected_latest_run_id
                .filter(|run_id| !run_id.is_empty())
                .map(str::to_owned),
        })
    }

    /// Snoozes a thread (`thread.snooze`) until `snoozed_until`, an ISO timestamp, or
    /// [`t3pet_core::INDEFINITE_SNOOZE_UNTIL`] for "until I wake it". Queued for the socket thread;
    /// the answer arrives as [`StatusEvent::Command`]. Refused when the shell is not synchronised,
    /// when there is no thread to snooze, or when the time is not a timestamp.
    pub fn snooze(&self, thread_id: &str, snoozed_until: &str) -> Result<(), LiveError> {
        if !self.is_ready() {
            return Err(LiveError::not_connected());
        }
        if thread_id.is_empty() {
            return Err(LiveError::new(
                ErrorKind::Protocol,
                "nothing to snooze on that thread",
            ));
        }
        if t3pet_core::snooze::parse_iso_ms(snoozed_until).is_none() {
            return Err(LiveError::new(
                ErrorKind::Protocol,
                "that is not a time to snooze until",
            ));
        }
        self.send_command(Command::Snooze {
            thread_id: thread_id.to_owned(),
            snoozed_until: snoozed_until.to_owned(),
        })
    }

    /// Sends a message (`message.dispatch`): a Reply, a Queue or a Steer. A Steer needs the run it
    /// steers. The outcome arrives as [`StatusEvent::Command`].
    pub fn dispatch(
        &self,
        thread_id: &str,
        text: &str,
        follow_up: FollowUp,
        target_run_id: Option<&str>,
    ) -> Result<(), LiveError> {
        if !self.is_ready() {
            return Err(LiveError::not_connected());
        }
        let text = text.trim();
        if text.is_empty() {
            return Err(LiveError::new(ErrorKind::Protocol, "the message is empty"));
        }
        if follow_up == FollowUp::Steer && target_run_id.is_none_or(str::is_empty) {
            return Err(LiveError::new(
                ErrorKind::Protocol,
                "that thread is not running any more",
            ));
        }
        self.send_command(Command::Send {
            thread_id: thread_id.to_owned(),
            text: text.to_owned(),
            mode: follow_up,
            target_run_id: target_run_id.map(str::to_owned),
        })
    }

    fn send_command(&self, command: Command) -> Result<(), LiveError> {
        self.commands
            .send(command)
            .map_err(|_| LiveError::not_connected())
    }

    /// Stops the thread and closes the socket.
    pub fn stop(&mut self) {
        self.shared.stopped.store(true, Ordering::SeqCst);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        self.shared.connected.store(false, Ordering::SeqCst);
        self.shared.ready.store(false, Ordering::SeqCst);
    }
}

impl Drop for LiveStatusSource {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A small xorshift generator for the backoff jitter: no dependency, and nothing depends on the
/// exact values, only that two clients do not retry in lockstep.
struct Jitter(u64);

impl Jitter {
    fn new() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos() as u64)
            .unwrap_or(0);
        Self(nanos | 1)
    }

    /// A value in `[0, 1)`.
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// The delay before attempt `attempts` (1-based), in milliseconds. `jitter` is in `[0, 1]`: the
/// delay is 80–120% of the doubling base, kept within `backoff`.
pub fn next_delay(attempts: u32, backoff: Backoff, jitter: f64) -> u64 {
    let shift = attempts.saturating_sub(1).min(20);
    let base = backoff
        .first_ms
        .saturating_mul(1u64 << shift)
        .min(backoff.max_ms);
    (base as f64 * (0.8 + jitter.clamp(0.0, 1.0) * 0.4)).round() as u64
}

/// `http(s)://host:port` to `ws(s)://host:port/ws?orchestrationProtocol=2&wsTicket=…`.
pub fn socket_url(base_url: &str, ticket: &str) -> Result<String, LiveError> {
    let base = base_url.trim().trim_end_matches('/');
    let (scheme, rest) = base
        .split_once("://")
        .ok_or_else(|| LiveError::new(ErrorKind::Protocol, "the T3 Code URL has no scheme"))?;
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.is_empty() {
        return Err(LiveError::new(
            ErrorKind::Protocol,
            "the T3 Code URL has no host",
        ));
    }
    let socket_scheme = match scheme.to_ascii_lowercase().as_str() {
        "http" | "ws" => "ws",
        "https" | "wss" => "wss",
        other => {
            return Err(LiveError::new(
                ErrorKind::Protocol,
                format!("unsupported T3 Code URL scheme: {other}"),
            ));
        }
    };
    Ok(format!(
        "{socket_scheme}://{authority}{WS_PATH}?orchestrationProtocol={PROTOCOL}&wsTicket={}",
        percent_encode(ticket)
    ))
}

/// `encodeURIComponent`: everything except RFC 3986's unreserved set becomes `%XX`.
fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            )
        {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

/// One line about a frame: its type, request id and item kinds. Never a title, a message or the
/// token.
fn describe_frame(frame: &Frame) -> String {
    let mut parts = vec![
        frame.tag().to_owned(),
        format!("id={}", frame.request_id().unwrap_or("-")),
    ];
    if let Frame::Chunk { values, .. } = frame {
        let kinds: Vec<&str> = values
            .iter()
            .map(|value| {
                value
                    .get("kind")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("-")
            })
            .collect();
        parts.push(format!(
            "items={}",
            if kinds.is_empty() {
                "none".to_owned()
            } else {
                kinds.join(",")
            }
        ));
    }
    if let Frame::Exit { exit, .. } = frame {
        let state = if exit.is_failure() {
            format!(
                "Failure:{}",
                exit.failure_tag().unwrap_or_else(|| "?".to_owned())
            )
        } else {
            "Success".to_owned()
        };
        parts.push(format!("exit={state}"));
    }
    parts.join(" ")
}

struct Worker {
    shared: Arc<Shared>,
    events: Sender<StatusEvent>,
    commands: Receiver<Command>,
    request_timeout: Duration,
    log: Log,
    debug: bool,
    model: ShellModel,
    last_activity: Option<ActivityStatus>,
    last_mode: Option<SourceMode>,
    last_error: String,
    next_id: u64,
    attempts: u32,
    jitter: Jitter,
    /// Requests sent and waiting for their `Exit`, by request id.
    pending: HashMap<String, Pending>,
    /// Snooze (#111): the last state seen per thread, so a wake is reported once, and when the
    /// next snooze timer passes. The shell sends nothing when a timer passes, so a short poll tick
    /// re-checks; only the earliest future timer is worth a closer look (`SnoozeWatcher`).
    snooze: SnoozeWatcher,
    /// When the next snooze timer passes (epoch ms), or `None` when nothing is waiting. Checked on
    /// every idle read, so a timed wake happens without waiting for another live frame; an
    /// indefinite snooze never sets it.
    next_wake_at: Option<u64>,
}

impl Worker {
    fn new(
        shared: Arc<Shared>,
        events: Sender<StatusEvent>,
        commands: Receiver<Command>,
        request_timeout: Duration,
        log: Log,
        debug: bool,
    ) -> Self {
        Self {
            shared,
            events,
            commands,
            request_timeout,
            log,
            debug,
            model: ShellModel::new(),
            last_activity: None,
            last_mode: None,
            last_error: String::new(),
            next_id: 1,
            attempts: 0,
            jitter: Jitter::new(),
            pending: HashMap::new(),
            snooze: SnoozeWatcher::new(),
            next_wake_at: None,
        }
    }

    fn stopped(&self) -> bool {
        self.shared.stopped.load(Ordering::SeqCst)
    }

    fn run(
        mut self,
        config: LiveConfig,
        mut transport: Box<dyn Transport>,
        mut sleeper: Box<dyn Sleeper>,
    ) {
        if !config.paired() {
            (self.log)("[t3-live] no pairing token: the database poller is the source");
            self.set_mode(SourceMode::Error);
            return;
        }
        (self.log)(&format!("[t3-live] connecting to {}", config.base_url));
        loop {
            if self.stopped() {
                return;
            }
            let mut connection = match transport.connect(&config) {
                Ok(connection) => connection,
                Err(error) => {
                    let delay = self.fail(&error, config.backoff);
                    if sleeper.sleep(delay, &self.shared.stopped) {
                        return;
                    }
                    continue;
                }
            };
            self.attempts = 0;
            self.shared.connected.store(true, Ordering::SeqCst);
            self.shared.ready.store(false, Ordering::SeqCst);
            let subscribe_id = self.next_id.to_string();
            self.next_id += 1;
            let subscribe = request_frame(
                subscribe_id.clone(),
                SUBSCRIBE_SHELL,
                subscribe_shell_input(),
            );
            let error = match connection.send(&subscribe.encode()) {
                Ok(()) => {
                    (self.log)("[t3-live] connected; subscribing to the thread shell");
                    self.session(&mut *connection, &subscribe_id)
                }
                Err(reason) => LiveError::new(ErrorKind::Network, reason),
            };
            self.shared.connected.store(false, Ordering::SeqCst);
            self.shared.ready.store(false, Ordering::SeqCst);
            if self.stopped() {
                return;
            }
            let delay = self.fail(&error, config.backoff);
            if sleeper.sleep(delay, &self.shared.stopped) {
                return;
            }
        }
    }

    /// Reads frames until the connection goes away, returning why it did.
    fn session(&mut self, connection: &mut dyn Connection, subscribe_id: &str) -> LiveError {
        loop {
            if self.stopped() {
                return LiveError::new(ErrorKind::Network, "stopped");
            }
            if let Some(error) = self.flush_commands(connection) {
                return error;
            }
            self.expire_commands();
            match connection.recv() {
                Incoming::Idle => self.due_wake(),
                Incoming::Closed(reason) => {
                    self.fail_pending("the connection dropped");
                    return LiveError::new(ErrorKind::Network, reason);
                }
                Incoming::Frame(text) => {
                    if let Some(error) = self.on_frame(&text, subscribe_id, connection) {
                        self.fail_pending("the connection dropped");
                        return error;
                    }
                }
            }
        }
    }

    /// Sends every queued command, in order. A send that fails ends the session; its command is
    /// reported as unanswered rather than left waiting.
    fn flush_commands(&mut self, connection: &mut dyn Connection) -> Option<LiveError> {
        while let Ok(command) = self.commands.try_recv() {
            let id = self.next_id.to_string();
            self.next_id += 1;
            let run_id = command.settle_run();
            let (frame, kind, thread_id) = match command.into_request(&id) {
                Ok(request) => request,
                Err(error) => {
                    // The UI already refused a bad mode; this is the last line of defence.
                    let _ = self
                        .events
                        .send(StatusEvent::Command(CommandOutcome::refused(
                            CommandKind::Send,
                            "",
                            error.to_string(),
                        )));
                    continue;
                }
            };
            self.pending.insert(
                id.clone(),
                Pending {
                    kind,
                    thread_id,
                    run_id,
                    sent_at: Instant::now(),
                },
            );
            if let Err(reason) = connection.send(&frame.encode()) {
                if let Some(pending) = self.pending.remove(&id) {
                    let _ = self.events.send(StatusEvent::Command(
                        CommandOutcome::refused(pending.kind, pending.thread_id, reason.clone())
                            .for_run(pending.run_id),
                    ));
                }
                return Some(LiveError::new(ErrorKind::Network, reason));
            }
        }
        None
    }

    /// Reports every request that waited longer than the timeout. T3 Code always answers, so a
    /// missing `Exit` is a broken connection or a restart; the card must stop saying "Stopping".
    fn expire_commands(&mut self) {
        let timeout = self.request_timeout;
        let now = Instant::now();
        let expired: Vec<String> = self
            .pending
            .iter()
            .filter(|(_, pending)| now.duration_since(pending.sent_at) >= timeout)
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            if let Some(pending) = self.pending.remove(&id) {
                let _ = self.events.send(StatusEvent::Command(
                    CommandOutcome::refused(
                        pending.kind,
                        pending.thread_id,
                        "T3 Code did not answer in time",
                    )
                    .for_run(pending.run_id),
                ));
            }
        }
    }

    /// Reports every request still waiting as unanswered, before a reconnect.
    fn fail_pending(&mut self, reason: &str) {
        for (_, pending) in self.pending.drain() {
            let _ = self.events.send(StatusEvent::Command(
                CommandOutcome::refused(pending.kind, pending.thread_id, reason)
                    .for_run(pending.run_id),
            ));
        }
        // A command queued just as the socket went is never sent: say so rather than leave the
        // card busy until a reconnect.
        while let Ok(command) = self.commands.try_recv() {
            let run_id = command.settle_run();
            let (kind, thread_id) = command.parts();
            let _ = self.events.send(StatusEvent::Command(
                CommandOutcome::refused(kind, thread_id, reason).for_run(run_id),
            ));
        }
    }

    fn settle(&mut self, request_id: &str, exit: &RpcExit) {
        let Some(pending) = self.pending.remove(request_id) else {
            return;
        };
        let outcome = if exit.is_failure() {
            CommandOutcome::refused(
                pending.kind,
                pending.thread_id,
                match exit.failure_tag() {
                    Some(tag) => format!("T3 Code refused it: {tag}"),
                    None => "T3 Code refused it".to_owned(),
                },
            )
            .for_run(pending.run_id)
        } else {
            CommandOutcome {
                kind: pending.kind,
                thread_id: pending.thread_id,
                run_id: pending.run_id,
                ok: true,
                error: None,
            }
        };
        let _ = self.events.send(StatusEvent::Command(outcome));
    }

    fn on_frame(
        &mut self,
        text: &str,
        subscribe_id: &str,
        connection: &mut dyn Connection,
    ) -> Option<LiveError> {
        let Some(frame) = Frame::parse(text) else {
            if self.debug {
                (self.log)(&format!(
                    "[t3-live] frame undecodable ({} chars)",
                    text.chars().count()
                ));
            }
            return None;
        };
        if self.debug {
            (self.log)(&format!("[t3-live] frame {}", describe_frame(&frame)));
        }
        match frame {
            Frame::Chunk {
                request_id: Some(request_id),
                values,
            } if request_id == subscribe_id => {
                for value in values {
                    let item = ShellItem::parse(&value);
                    if let Some(run) = self.model.apply(&item) {
                        // A run that finished while its thread was asleep is background work: a
                        // completed run never wakes a snoozed thread (#111), so its card stays
                        // hidden. The thread is not reported as a card until it wakes.
                        if !self
                            .model
                            .get(&run.thread_id)
                            .is_some_and(|thread| state_of(&thread.snooze, now_ms()).asleep)
                        {
                            let _ = self.events.send(StatusEvent::RunCompleted(run));
                        }
                    }
                }
                let _ = connection.send(&ack_frame(subscribe_id).encode());
                if self.model.synchronized() && !self.shared.ready.load(Ordering::SeqCst) {
                    self.shared.ready.store(true, Ordering::SeqCst);
                    self.set_mode(SourceMode::Live);
                    (self.log)("[t3-live] shell synchronised; status is live");
                }
                // Snooze before the activity (#111): an asleep thread is filtered out of it, and a
                // wake puts its card back, so the pet must see the snooze change first.
                self.publish_snooze();
                self.publish_activity();
                None
            }
            Frame::Exit { request_id, exit } => {
                // A request/response call's answer, addressed by its own id.
                if let Some(id) = request_id.as_deref()
                    && id != subscribe_id
                {
                    self.settle(id, &exit);
                    return None;
                }
                // The subscribe stream ended: either it failed (a bad token is the usual cause)
                // or the server closed it; either way, reconnect.
                if exit.is_failure() {
                    let tag = exit.failure_tag();
                    let message = match tag {
                        Some(tag) => format!("subscribeShell failed: {tag}"),
                        None => "subscribeShell failed".to_owned(),
                    };
                    return Some(LiveError::new(ErrorKind::Protocol, message));
                }
                Some(LiveError::new(ErrorKind::Network, "the shell stream ended"))
            }
            Frame::Defect { request_id, .. } => {
                if let Some(id) = request_id.as_deref()
                    && let Some(pending) = self.pending.remove(id)
                {
                    let _ = self.events.send(StatusEvent::Command(
                        CommandOutcome::refused(
                            pending.kind,
                            pending.thread_id,
                            "the server reported a defect",
                        )
                        .for_run(pending.run_id),
                    ));
                    return None;
                }
                Some(LiveError::new(
                    ErrorKind::Protocol,
                    "the server reported a defect",
                ))
            }
            Frame::Ping => {
                let _ = connection.send(&pong_frame().encode());
                None
            }
            _ => None,
        }
    }

    /// Counts the failure, announces the error, and returns the delay before the next attempt. An
    /// auth failure waits the maximum at once: retrying a refused token every second only fills
    /// the log.
    fn fail(&mut self, error: &LiveError, backoff: Backoff) -> u64 {
        self.attempts += 1;
        if error.message != self.last_error {
            self.last_error = error.message.clone();
            (self.log)(&format!("[t3-live] {}", error.message));
        }
        self.set_mode(SourceMode::Error);
        let delay = if error.kind == ErrorKind::Auth {
            backoff.max_ms
        } else {
            next_delay(self.attempts, backoff, self.jitter.next())
        };
        (self.log)(&format!(
            "[t3-live] retrying in {} s; the database poller covers meanwhile",
            (delay + 500) / 1000
        ));
        delay
    }

    fn set_mode(&mut self, mode: SourceMode) {
        if self.last_mode == Some(mode) {
            return;
        }
        self.last_mode = Some(mode);
        (self.log)(&format!("[t3-live] mode: {}", mode_name(mode)));
        let _ = self.events.send(StatusEvent::Mode(mode));
    }

    fn publish_activity(&mut self) {
        let now = now_ms();
        if let Some(latest) = self.model.live_threads_at(now).first()
            && !latest.title.is_empty()
            && let Ok(mut title) = self.shared.latest_title.lock()
        {
            *title = latest.title.clone();
        }
        let activity = self.model.activity(now);
        if self.last_activity.as_ref() == Some(&activity) {
            return;
        }
        self.last_activity = Some(activity.clone());
        let _ = self.events.send(StatusEvent::Activity(Some(activity)));
    }

    /// Snooze (#111): report each thread that went to sleep or woke, and note when the earliest
    /// future timer passes, because the shell sends nothing when one does. A wake seen here is
    /// news (the card stack may open for it); the ones the watcher reports on its first
    /// observation carry their own age, so the stack can tell a start-up replay from a live wake.
    fn publish_snooze(&mut self) {
        let now = now_ms();
        let entries = self.model.snoozed_threads(now);
        let mut next_wake: Option<u64> = None;
        for entry in &entries {
            if let Some(at) = entry.facts.future_wake_at(now) {
                next_wake = Some(next_wake.map_or(at, |soonest| soonest.min(at)));
            }
        }
        for change in self.snooze.observe(&entries, now) {
            let _ = self.events.send(StatusEvent::Snooze(change));
        }
        self.next_wake_at = next_wake;
    }

    /// A snooze timer passed while the socket was quiet: re-check now, so a timed wake happens
    /// without waiting for another frame. An indefinite snooze never sets `next_wake_at`, so the
    /// check is skipped and no timer overflows.
    fn due_wake(&mut self) {
        if self.next_wake_at.is_some_and(|at| at <= now_ms()) {
            self.publish_snooze();
            self.publish_activity();
        }
    }
}

fn mode_name(mode: SourceMode) -> &'static str {
    match mode {
        SourceMode::Live => "live",
        SourceMode::Demo => "demo",
        SourceMode::Error => "error",
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::atomic::AtomicUsize;

    use serde_json::json;

    use super::*;
    use crate::live::frames::DISPATCH_COMMAND;
    use crate::poller::StatusEvent;

    const NOW: u64 = 1_795_600_800_000;

    #[test]
    fn the_url_override_is_ignored_for_a_plain_http_server_somewhere_else() {
        assert_eq!(
            checked_url("  https://example.com:8443/  "),
            Some("https://example.com:8443".to_owned())
        );
        assert_eq!(
            checked_url(" http://127.0.0.1:3773/ "),
            Some("http://127.0.0.1:3773".to_owned())
        );
        assert_eq!(checked_url("http://192.168.1.5:3773"), None);
        assert_eq!(checked_url("http://example.com"), None);
        assert_eq!(checked_url("   "), None);
    }

    #[test]
    fn the_debug_output_never_shows_the_token() {
        let config = LiveConfig {
            base_url: "https://host:9000".to_owned(),
            token: "secret-token-123".to_owned(),
            ..LiveConfig::default()
        };
        let text = format!("{config:?}");
        assert!(text.contains("LiveConfig"));
        assert!(text.contains("***"));
        assert!(text.contains("https://host:9000"));
        assert!(text.contains("request_timeout_ms"));
        assert!(!text.contains("secret-token-123"));
    }

    /// What the fake transport hands the source: a queue the test pushes frames into.
    #[derive(Default)]
    struct Fake {
        connects: AtomicUsize,
        sent: Mutex<Vec<Frame>>,
        queue: Mutex<VecDeque<Incoming>>,
        wake: std::sync::Condvar,
        failures: Mutex<VecDeque<LiveError>>,
    }

    impl Fake {
        fn push(&self, incoming: Incoming) {
            self.queue.lock().unwrap().push_back(incoming);
            self.wake.notify_all();
        }

        fn push_frame(&self, value: serde_json::Value) {
            self.push(Incoming::Frame(value.to_string()));
        }

        fn failure(&self, error: LiveError) {
            self.failures.lock().unwrap().push_back(error);
        }

        fn sent(&self) -> Vec<Frame> {
            self.sent.lock().unwrap().clone()
        }

        fn connects(&self) -> usize {
            self.connects.load(Ordering::SeqCst)
        }

        fn wait_for(&self, mut done: impl FnMut(&[Frame]) -> bool) -> Vec<Frame> {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let sent = self.sent();
                if done(&sent) || Instant::now() >= deadline {
                    return sent;
                }
                thread::sleep(Duration::from_millis(5));
            }
        }
    }

    struct FakeConnection(Arc<Fake>);

    impl Connection for FakeConnection {
        fn send(&mut self, text: &str) -> Result<(), String> {
            let frame = Frame::parse(text).ok_or_else(|| "not a frame".to_owned())?;
            self.0.sent.lock().unwrap().push(frame);
            Ok(())
        }

        fn recv(&mut self) -> Incoming {
            let mut queue = self.0.queue.lock().unwrap();
            if let Some(incoming) = queue.pop_front() {
                return incoming;
            }
            let (mut queue, _) = self
                .0
                .wake
                .wait_timeout(queue, Duration::from_millis(20))
                .unwrap_or_else(|error| error.into_inner());
            queue.pop_front().unwrap_or(Incoming::Idle)
        }
    }

    impl Transport for Arc<Fake> {
        fn connect(&mut self, _config: &LiveConfig) -> Result<Box<dyn Connection>, LiveError> {
            self.connects.fetch_add(1, Ordering::SeqCst);
            if let Some(error) = self.failures.lock().unwrap().pop_front() {
                return Err(error);
            }
            Ok(Box::new(FakeConnection(Arc::clone(self))))
        }
    }

    /// A sleeper that records the delay and stops the source after `allowed` waits, so backoff is
    /// deterministic and tests never wait.
    #[derive(Clone, Default)]
    struct RecordSleep {
        waits: Arc<Mutex<Vec<u64>>>,
        allowed: usize,
    }

    impl RecordSleep {
        fn allowing(allowed: usize) -> Self {
            Self {
                waits: Arc::new(Mutex::new(Vec::new())),
                allowed,
            }
        }
    }

    impl Sleeper for RecordSleep {
        fn sleep(&mut self, ms: u64, stopped: &AtomicBool) -> bool {
            self.waits.lock().unwrap().push(ms);
            if self.waits.lock().unwrap().len() > self.allowed {
                stopped.store(true, Ordering::SeqCst);
                return true;
            }
            false
        }
    }

    fn config(token: &str) -> LiveConfig {
        LiveConfig {
            base_url: "http://127.0.0.1:3773".to_owned(),
            token: token.to_owned(),
            debug: false,
            request_timeout_ms: 500,
            backoff: Backoff::default(),
        }
    }

    /// A source whose shell has synchronised: commands may be sent.
    fn ready(token: &str, fake: &Arc<Fake>) -> LiveStatusSource {
        let (source, _) = start(config(token), fake, RecordSleep::allowing(5));
        fake.push_frame(snapshot_chunk(json!([
            { "kind": "snapshot", "snapshot": {
                "snapshotSequence": 1,
                "threads": [{ "threadId": "th-1", "title": "Work", "status": "running", "activeRunId": "r1" }],
                "archivedThreads": [],
            }},
            synchronized(),
        ])));
        collect_until(&source, |events| {
            events.contains(&StatusEvent::Mode(SourceMode::Live))
        });
        assert!(source.is_ready());
        source
    }

    fn outcomes(events: &[StatusEvent]) -> Vec<&CommandOutcome> {
        events
            .iter()
            .filter_map(|event| match event {
                StatusEvent::Command(outcome) => Some(outcome),
                _ => None,
            })
            .collect()
    }

    fn start(
        config: LiveConfig,
        fake: &Arc<Fake>,
        sleeper: RecordSleep,
    ) -> (LiveStatusSource, Arc<Mutex<Vec<String>>>) {
        let lines = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&lines);
        let source = LiveStatusSource::start_with(
            config,
            Box::new(Arc::clone(fake)),
            Box::new(move |line: &str| sink.lock().unwrap().push(line.to_owned())),
            Box::new(sleeper),
        );
        (source, lines)
    }

    fn collect_until(
        source: &LiveStatusSource,
        mut done: impl FnMut(&[StatusEvent]) -> bool,
    ) -> Vec<StatusEvent> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut events = Vec::new();
        while Instant::now() < deadline {
            events.extend(source.drain());
            if done(&events) {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        events
    }

    fn snapshot_chunk(values: serde_json::Value) -> serde_json::Value {
        json!({ "_tag": "Chunk", "requestId": "1", "values": values })
    }

    fn synchronized() -> serde_json::Value {
        json!({ "kind": "synchronized" })
    }

    fn states(events: &[StatusEvent]) -> Vec<&'static str> {
        events
            .iter()
            .filter_map(|event| match event {
                StatusEvent::Activity(Some(activity)) => Some(activity.state.key()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn socket_url_puts_the_ticket_and_protocol_on_the_ws_path_with_wss_for_https() {
        assert_eq!(
            socket_url("http://127.0.0.1:3773", "abc def").as_deref(),
            Ok("ws://127.0.0.1:3773/ws?orchestrationProtocol=2&wsTicket=abc%20def")
        );
        assert_eq!(
            socket_url("https://host.test:9000/", "t").as_deref(),
            Ok("wss://host.test:9000/ws?orchestrationProtocol=2&wsTicket=t")
        );
        assert_eq!(
            socket_url("http://host.test:3773/some/path?x=1", "a/b?c").as_deref(),
            Ok("ws://host.test:3773/ws?orchestrationProtocol=2&wsTicket=a%2Fb%3Fc")
        );
        assert!(socket_url("127.0.0.1:3773", "t").is_err());
        assert!(socket_url("ftp://host", "t").is_err());
    }

    #[test]
    fn backoff_doubles_from_a_second_and_is_bounded() {
        let backoff = Backoff::default();
        assert_eq!(next_delay(1, backoff, 0.5), 1_000);
        assert_eq!(next_delay(2, backoff, 0.5), 2_000);
        assert_eq!(next_delay(3, backoff, 0.5), 4_000);
        assert_eq!(next_delay(40, backoff, 0.5), 30_000);
        assert_eq!(next_delay(1, backoff, 0.0), 800);
        assert_eq!(next_delay(1, backoff, 1.0), 1_200);
    }

    #[test]
    fn no_token_leaves_the_source_off_and_never_connects() {
        let fake = Arc::new(Fake::default());
        let (mut source, _) = start(config(""), &fake, RecordSleep::allowing(0));
        let events = collect_until(&source, |events| !events.is_empty());
        assert!(matches!(
            events.last(),
            Some(StatusEvent::Mode(SourceMode::Error))
        ));
        assert!(!source.is_paired());
        assert!(!source.is_connected());
        assert_eq!(fake.connects(), 0);
        let stop_refusal = source
            .interrupt("th-1", "r1")
            .expect_err("an unpaired source cannot stop a run");
        for expected in [Some("r1"), None] {
            let settle_refusal = source
                .settle("th-1", expected)
                .expect_err("an unpaired source cannot settle a thread");
            assert_eq!(settle_refusal, stop_refusal, "the refusal matches stop");
        }
        let snooze_refusal = source
            .snooze("th-1", t3pet_core::INDEFINITE_SNOOZE_UNTIL)
            .expect_err("an unpaired source cannot snooze a thread");
        assert_eq!(snooze_refusal, stop_refusal, "the refusal matches stop");
        assert!(fake.sent().is_empty(), "nothing reached the transport");
        source.stop();
    }

    #[test]
    fn a_token_connects_subscribes_and_goes_live_once_the_shell_synchronises() {
        let fake = Arc::new(Fake::default());
        let (mut source, _) = start(config("a-token"), &fake, RecordSleep::allowing(1));
        let sent = fake.wait_for(|sent| {
            sent.iter()
                .any(|frame| matches!(frame, Frame::Request { tag, .. } if tag == SUBSCRIBE_SHELL))
        });
        let subscribe = sent
            .iter()
            .find_map(|frame| match frame {
                Frame::Request {
                    id, tag, payload, ..
                } if tag == SUBSCRIBE_SHELL => Some((id.clone(), payload.clone())),
                _ => None,
            })
            .expect("a subscribe request");
        assert_eq!(subscribe.0, "1");
        assert_eq!(
            subscribe.1,
            json!({ "requestCompletionMarker": true }),
            "without it T3 Code never sends synchronized"
        );
        assert!(source.is_connected());
        assert!(!source.is_ready());

        fake.push_frame(snapshot_chunk(json!([{
            "kind": "snapshot",
            "snapshot": {
                "snapshotSequence": 10,
                "threads": [{ "threadId": "a", "title": "Work", "status": "running", "activeRunId": "r1" }],
                "archivedThreads": [],
            },
        }])));
        fake.push_frame(json!({ "_tag": "Chunk", "requestId": "1", "values": [synchronized()] }));
        collect_until(&source, |events| {
            events.contains(&StatusEvent::Mode(SourceMode::Live))
        });
        assert!(source.is_ready());
        assert!(
            fake.sent()
                .iter()
                .any(|frame| matches!(frame, Frame::Ack { .. }))
        );
        source.stop();
    }

    #[test]
    fn activity_is_deduplicated_and_a_finished_run_is_reported_once() {
        let fake = Arc::new(Fake::default());
        let (mut source, _) = start(config("a-token"), &fake, RecordSleep::allowing(10));
        fake.push_frame(snapshot_chunk(json!([
            { "kind": "snapshot", "snapshot": {
                "snapshotSequence": 1,
                "threads": [{ "threadId": "a", "title": "Work", "status": "running", "activeRunId": "r1" }],
                "archivedThreads": [],
            }},
            synchronized(),
        ])));
        let finished_at = crate::queries::format_iso(now_ms().saturating_sub(100));
        fake.push_frame(snapshot_chunk(json!([
            { "kind": "thread.updated", "sequence": 2, "thread": { "threadId": "a", "title": "Work", "status": "running", "activeRunId": "r1" } },
        ])));
        fake.push_frame(snapshot_chunk(json!([
            { "kind": "thread.updated", "sequence": 3, "thread": { "threadId": "a", "title": "Work", "status": "completed", "latestRunId": "r1", "latestRunCompletedAt": finished_at } },
        ])));
        // A duplicate delta is not a second completion.
        fake.push_frame(snapshot_chunk(json!([
            { "kind": "thread.updated", "sequence": 4, "thread": { "threadId": "a", "title": "Work", "status": "completed", "latestRunId": "r1", "latestRunCompletedAt": finished_at } },
        ])));
        let events = collect_until(&source, |events| {
            events
                .iter()
                .any(|event| matches!(event, StatusEvent::RunCompleted(_)))
                && events.iter().any(|event| matches!(event, StatusEvent::Activity(Some(activity)) if activity.state.key() == "done"))
        });
        assert_eq!(states(&events).first().copied(), Some("working"));
        let done_at = states(&events).iter().position(|state| *state == "done");
        assert!(done_at.is_some(), "done is reported");
        assert_eq!(
            states(&events)
                .iter()
                .filter(|state| **state == "done")
                .count(),
            1,
            "a duplicate delta is not a second done"
        );
        let runs: Vec<String> = events
            .iter()
            .filter_map(|event| match event {
                StatusEvent::RunCompleted(run) => Some(run.run_id.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(runs, ["r1"]);
        source.stop();
    }

    #[test]
    fn a_ping_is_answered_with_a_pong() {
        let fake = Arc::new(Fake::default());
        let (mut source, _) = start(config("a-token"), &fake, RecordSleep::allowing(1));
        fake.push_frame(json!({ "_tag": "Ping" }));
        let sent = fake.wait_for(|sent| sent.iter().any(|frame| matches!(frame, Frame::Pong)));
        assert!(sent.iter().any(|frame| matches!(frame, Frame::Pong)));
        source.stop();
    }

    #[test]
    fn a_refused_ticket_counts_as_auth_and_backs_off_to_the_maximum() {
        let fake = Arc::new(Fake::default());
        fake.failure(LiveError::new(ErrorKind::Auth, "refused"));
        let sleeper = RecordSleep::allowing(0);
        let waits = Arc::clone(&sleeper.waits);
        let (mut source, _) = start(config("x"), &fake, sleeper);
        let events = collect_until(&source, |events| {
            events.contains(&StatusEvent::Mode(SourceMode::Error))
        });
        assert!(events.contains(&StatusEvent::Mode(SourceMode::Error)));
        let waits = waits.lock().unwrap().clone();
        assert_eq!(waits, [30_000]);
        assert!(!source.is_connected());
        source.stop();
    }

    #[test]
    fn an_ordinary_failure_backs_off_from_about_a_second_and_doubles() {
        let fake = Arc::new(Fake::default());
        for _ in 0..3 {
            fake.failure(LiveError::new(ErrorKind::Network, "nope"));
        }
        let sleeper = RecordSleep::allowing(2);
        let waits = Arc::clone(&sleeper.waits);
        let (mut source, _) = start(config("x"), &fake, sleeper);
        collect_until(&source, |events| {
            events.contains(&StatusEvent::Mode(SourceMode::Error))
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while waits.lock().unwrap().len() < 3 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        let waits = waits.lock().unwrap().clone();
        assert_eq!(waits.len(), 3);
        assert!((800..=1200).contains(&waits[0]), "first delay {}", waits[0]);
        assert!(
            (1600..=2400).contains(&waits[1]),
            "second delay {}",
            waits[1]
        );
        assert!(
            (3200..=4800).contains(&waits[2]),
            "third delay {}",
            waits[2]
        );
        source.stop();
    }

    #[test]
    fn a_dropped_socket_goes_not_ready_and_reconnects() {
        let fake = Arc::new(Fake::default());
        let (mut source, _) = start(config("a-token"), &fake, RecordSleep::allowing(1));
        fake.push_frame(snapshot_chunk(json!([
            { "kind": "snapshot", "snapshot": {
                "snapshotSequence": 1,
                "threads": [{ "threadId": "a", "title": "Work", "status": "running", "activeRunId": "r1" }],
                "archivedThreads": [],
            }},
            synchronized(),
        ])));
        collect_until(&source, |events| {
            events.contains(&StatusEvent::Mode(SourceMode::Live))
        });
        assert!(source.is_ready());
        fake.push(Incoming::Closed("went away".to_owned()));
        collect_until(&source, |events| {
            events.contains(&StatusEvent::Mode(SourceMode::Error))
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while fake.connects() < 2 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(fake.connects(), 2, "reconnects on a fresh socket");
        source.stop();
    }

    #[test]
    fn a_stream_that_ends_with_a_failure_names_it_and_reconnects() {
        let fake = Arc::new(Fake::default());
        let (mut source, lines) = start(config("a-token"), &fake, RecordSleep::allowing(0));
        fake.push_frame(json!({
            "_tag": "Exit", "requestId": "1",
            "exit": { "_tag": "Failure", "cause": [{ "_tag": "EnvironmentAuthInvalidError" }] },
        }));
        collect_until(&source, |events| {
            events.contains(&StatusEvent::Mode(SourceMode::Error))
        });
        let lines = lines.lock().unwrap().clone();
        assert!(
            lines
                .iter()
                .any(|line| line.contains("EnvironmentAuthInvalidError")),
            "{lines:?}"
        );
        assert!(!source.is_connected());
        source.stop();
    }

    #[test]
    fn a_defect_is_a_protocol_error_not_a_crash() {
        let fake = Arc::new(Fake::default());
        let (mut source, _) = start(config("a-token"), &fake, RecordSleep::allowing(0));
        fake.push_frame(json!({ "_tag": "Defect", "requestId": "1" }));
        let events = collect_until(&source, |events| {
            events.contains(&StatusEvent::Mode(SourceMode::Error))
        });
        assert!(events.contains(&StatusEvent::Mode(SourceMode::Error)));
        source.stop();
    }

    #[test]
    fn stop_closes_the_socket_and_joins_the_thread() {
        let fake = Arc::new(Fake::default());
        let (mut source, _) = start(config("a-token"), &fake, RecordSleep::allowing(1));
        fake.wait_for(|sent| !sent.is_empty());
        let connects = fake.connects();
        source.stop();
        thread::sleep(Duration::from_millis(100));
        assert_eq!(fake.connects(), connects, "no retry after stop");
        assert!(!source.is_connected());
        assert!(!source.is_ready());
    }

    #[test]
    fn the_debug_line_states_only_the_frame_type_id_and_item_kinds() {
        let frame = Frame::parse(
            r#"{"_tag":"Chunk","requestId":"2","values":[{"kind":"snapshot","snapshot":{"threads":[{"title":"Secret launch"}]}},{"kind":"synchronized"}]}"#,
        )
        .expect("a chunk");
        let line = describe_frame(&frame);
        assert_eq!(line, "Chunk id=2 items=snapshot,synchronized");
        assert!(!line.contains("Secret launch"));
    }

    #[test]
    fn a_command_queued_as_the_socket_dropped_is_reported_not_left_busy() {
        let (events, received) = mpsc::channel();
        let (commands, command_rx) = mpsc::channel();
        let shared = Arc::new(Shared {
            stopped: AtomicBool::new(false),
            connected: AtomicBool::new(false),
            ready: AtomicBool::new(false),
            latest_title: Mutex::new(String::new()),
        });
        let mut worker = Worker::new(
            shared,
            events,
            command_rx,
            Duration::from_secs(5),
            Box::new(|_: &str| {}),
            false,
        );
        commands
            .send(Command::Stop {
                thread_id: "th-1".to_owned(),
                run_id: "r1".to_owned(),
            })
            .expect("queued");
        worker.fail_pending("the connection dropped");
        let events: Vec<StatusEvent> = received.try_iter().collect();
        let reported = outcomes(&events);
        assert_eq!(reported.len(), 1);
        assert!(!reported[0].ok);
        assert_eq!(reported[0].kind, CommandKind::Stop);
        assert_eq!(reported[0].thread_id, "th-1");
    }

    #[test]
    fn the_activity_helper_matches_the_pet_states() {
        let model = ShellModel::new();
        let activity = model.activity(NOW);
        assert_eq!(activity.state.key(), "idle");
    }

    #[test]
    fn a_stop_is_sent_and_its_success_exit_is_reported_once() {
        let fake = Arc::new(Fake::default());
        let mut source = ready("a-token", &fake);
        source.interrupt("th-1", "r1").expect("queued while live");

        let sent = fake.wait_for(|sent| {
            sent.iter().any(|frame| {
                matches!(frame, Frame::Request { tag, payload, .. }
                    if tag == DISPATCH_COMMAND && payload["type"] == json!("run.interrupt"))
            })
        });
        let (id, payload) = sent
            .iter()
            .find_map(|frame| match frame {
                Frame::Request {
                    id, tag, payload, ..
                } if tag == DISPATCH_COMMAND && payload["type"] == json!("run.interrupt") => {
                    Some((id.clone(), payload.clone()))
                }
                _ => None,
            })
            .expect("an interrupt request");
        assert_eq!(payload["threadId"], "th-1");
        assert_eq!(payload["runId"], "r1");
        let command_id = payload["commandId"].as_str().expect("a command id");
        assert_eq!(
            command_id.len(),
            36,
            "a fresh UUID command id, not a reused one: {command_id}"
        );

        fake.push_frame(json!({
            "_tag": "Exit", "requestId": id,
            "exit": { "_tag": "Success", "value": { "sequence": 4 } },
        }));
        let events = collect_until(&source, |events| !outcomes(events).is_empty());
        let reported = outcomes(&events);
        assert_eq!(reported.len(), 1, "one answer per command");
        assert!(reported[0].ok);
        assert_eq!(reported[0].kind, CommandKind::Stop);
        assert_eq!(reported[0].thread_id, "th-1");
        assert_eq!(reported[0].error, None);
        assert!(
            source.is_ready(),
            "the stream survives a request/response call"
        );
        source.stop();
    }

    #[test]
    fn a_settle_is_sent_with_its_expected_run_and_a_success_exit_is_reported_once() {
        let fake = Arc::new(Fake::default());
        let mut source = ready("a-token", &fake);
        source
            .settle("th-1", Some("r1"))
            .expect("queued while live");

        let sent = fake.wait_for(|sent| {
            sent.iter().any(|frame| {
                matches!(frame, Frame::Request { tag, payload, .. }
                    if tag == DISPATCH_COMMAND && payload["type"] == json!("thread.settle"))
            })
        });
        let (id, payload) = sent
            .iter()
            .find_map(|frame| match frame {
                Frame::Request {
                    id, tag, payload, ..
                } if tag == DISPATCH_COMMAND && payload["type"] == json!("thread.settle") => {
                    Some((id.clone(), payload.clone()))
                }
                _ => None,
            })
            .expect("a settle request");
        assert_eq!(payload["threadId"], "th-1");
        assert_eq!(payload["expectedLatestRunId"], "r1");
        let mut keys: Vec<&str> = payload
            .as_object()
            .expect("a command object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            ["commandId", "expectedLatestRunId", "threadId", "type"],
            "exactly the contract fields, and no settledAt"
        );
        let command_id = payload["commandId"].as_str().expect("a command id");
        assert_eq!(
            command_id.len(),
            36,
            "a fresh UUID command id, not a reused one: {command_id}"
        );

        fake.push_frame(json!({
            "_tag": "Exit", "requestId": id,
            "exit": { "_tag": "Success", "value": { "sequence": 4 } },
        }));
        let events = collect_until(&source, |events| !outcomes(events).is_empty());
        let reported = outcomes(&events);
        assert_eq!(reported.len(), 1, "one answer per command");
        assert!(reported[0].ok);
        assert_eq!(reported[0].kind, CommandKind::Settle);
        assert_eq!(reported[0].run_id.as_deref(), Some("r1"));
        assert_eq!(reported[0].thread_id, "th-1");
        assert_eq!(reported[0].error, None);
        assert!(
            source.is_ready(),
            "the stream survives a request/response call"
        );
        source.stop();
    }

    #[test]
    fn a_settle_with_no_known_run_leaves_the_run_id_out_rather_than_null() {
        let fake = Arc::new(Fake::default());
        let mut source = ready("a-token", &fake);
        source.settle("th-1", None).expect("queued while live");
        let sent = fake.wait_for(|sent| {
            sent.iter().any(|frame| {
                matches!(frame, Frame::Request { tag, payload, .. }
                    if tag == DISPATCH_COMMAND && payload["type"] == json!("thread.settle"))
            })
        });
        let payload = sent
            .iter()
            .find_map(|frame| match frame {
                Frame::Request { tag, payload, .. }
                    if tag == DISPATCH_COMMAND && payload["type"] == json!("thread.settle") =>
                {
                    Some(payload.clone())
                }
                _ => None,
            })
            .expect("a settle request");
        assert_eq!(payload["threadId"], "th-1");
        assert!(
            payload.get("expectedLatestRunId").is_none(),
            "an unknown run is omitted, not null: {payload}"
        );
        assert_eq!(
            payload.as_object().map(|object| object.len()),
            Some(3),
            "type, commandId and threadId only: {payload}"
        );
        source.stop();
    }

    #[test]
    fn a_settle_refused_by_the_server_is_reported_as_a_failed_settle() {
        let fake = Arc::new(Fake::default());
        let mut source = ready("a-token", &fake);
        source
            .settle("th-1", Some("r1"))
            .expect("queued while live");
        let sent = fake.wait_for(|sent| {
            sent.iter().any(|frame| {
                matches!(frame, Frame::Request { tag, payload, .. }
                    if tag == DISPATCH_COMMAND && payload["type"] == json!("thread.settle"))
            })
        });
        let id = sent
            .iter()
            .find_map(|frame| match frame {
                Frame::Request {
                    id, tag, payload, ..
                } if tag == DISPATCH_COMMAND && payload["type"] == json!("thread.settle") => {
                    Some(id.clone())
                }
                _ => None,
            })
            .expect("a settle request id");
        fake.push_frame(json!({
            "_tag": "Exit", "requestId": id,
            "exit": { "_tag": "Failure", "cause": [{ "_tag": "ForbiddenError" }] },
        }));
        let events = collect_until(&source, |events| !outcomes(events).is_empty());
        let reported = outcomes(&events);
        assert_eq!(reported.len(), 1);
        assert!(!reported[0].ok, "a server error is not a successful settle");
        assert_eq!(reported[0].kind, CommandKind::Settle);
        assert_eq!(reported[0].run_id.as_deref(), Some("r1"));
        assert_eq!(reported[0].thread_id, "th-1");
        assert!(
            reported[0]
                .error
                .as_deref()
                .is_some_and(|error| error.contains("ForbiddenError")),
            "{:?}",
            reported[0].error
        );
        source.stop();
    }

    #[test]
    fn a_snooze_is_sent_with_its_end_and_both_answers_are_reported_as_a_snooze() {
        let fake = Arc::new(Fake::default());
        let mut source = ready("a-token", &fake);
        for (nth, until, ok) in [
            (0, "2026-12-23T01:00:00.000Z", true),
            (1, t3pet_core::INDEFINITE_SNOOZE_UNTIL, false),
        ] {
            source.snooze("th-1", until).expect("queued while live");
            let snoozes = |sent: &[Frame]| -> Vec<(String, serde_json::Value)> {
                sent.iter()
                    .filter_map(|frame| match frame {
                        Frame::Request {
                            id, tag, payload, ..
                        } if tag == DISPATCH_COMMAND
                            && payload["type"] == json!("thread.snooze") =>
                        {
                            Some((id.clone(), payload.clone()))
                        }
                        _ => None,
                    })
                    .collect()
            };
            let sent = fake.wait_for(|sent| snoozes(sent).len() > nth);
            let (id, payload) = snoozes(&sent)[nth].clone();
            assert_eq!(payload["threadId"], "th-1");
            assert_eq!(payload["snoozedUntil"], until);
            assert_eq!(
                payload["commandId"].as_str().map(str::len),
                Some(36),
                "a UUID command id: {payload}"
            );
            assert_eq!(payload.as_object().map(|object| object.len()), Some(4));
            let exit = if ok {
                json!({ "_tag": "Success", "value": { "sequence": 4 } })
            } else {
                json!({ "_tag": "Failure", "cause": [{ "_tag": "ForbiddenError" }] })
            };
            fake.push_frame(json!({ "_tag": "Exit", "requestId": id, "exit": exit }));
            let events = collect_until(&source, |events| !outcomes(events).is_empty());
            let reported = outcomes(&events);
            assert_eq!(reported.len(), 1, "one answer per command");
            assert_eq!(reported[0].kind, CommandKind::Snooze);
            assert_eq!(reported[0].thread_id, "th-1");
            assert_eq!(reported[0].ok, ok);
        }
        source.stop();
    }

    #[test]
    fn a_snooze_without_a_thread_or_a_real_time_is_refused_and_never_sent() {
        let fake = Arc::new(Fake::default());
        let mut source = ready("a-token", &fake);
        for (thread, until) in [
            ("", t3pet_core::INDEFINITE_SNOOZE_UNTIL),
            ("th-1", ""),
            ("th-1", "tomorrow"),
        ] {
            let refusal = source.snooze(thread, until).expect_err("refused");
            assert_eq!(refusal.kind, ErrorKind::Protocol, "{thread:?} {until:?}");
        }
        assert!(!fake.sent().iter().any(|frame| matches!(
            frame,
            Frame::Request { tag, .. } if tag == DISPATCH_COMMAND
        )));
        source.stop();
    }

    #[test]
    fn a_dispatch_sends_its_mode_and_a_refusal_is_reported() {
        let fake = Arc::new(Fake::default());
        let mut source = ready("a-token", &fake);
        source
            .dispatch("th-1", "  Hello  ", FollowUp::Queue, None)
            .expect("queued while live");
        let sent = fake.wait_for(|sent| {
            sent.iter().any(|frame| {
                matches!(frame, Frame::Request { tag, payload, .. }
                    if tag == DISPATCH_COMMAND && payload["type"] == json!("message.dispatch"))
            })
        });
        let (id, payload) = sent
            .iter()
            .find_map(|frame| match frame {
                Frame::Request {
                    id, tag, payload, ..
                } if tag == DISPATCH_COMMAND && payload["type"] == json!("message.dispatch") => {
                    Some((id.clone(), payload.clone()))
                }
                _ => None,
            })
            .expect("a dispatch request");
        assert_eq!(payload["threadId"], "th-1");
        assert_eq!(payload["text"], "Hello", "the text is trimmed, never blank");
        assert_eq!(payload["attachments"], json!([]));
        assert_eq!(payload["createdBy"], "user");
        assert_eq!(payload["creationSource"], "web");
        assert_eq!(
            payload["dispatchMode"],
            json!({ "type": "queue_after_active" })
        );

        fake.push_frame(json!({
            "_tag": "Exit", "requestId": id,
            "exit": { "_tag": "Failure", "cause": [{ "_tag": "ThreadBusyError" }] },
        }));
        let events = collect_until(&source, |events| !outcomes(events).is_empty());
        let reported = outcomes(&events);
        assert_eq!(reported.len(), 1);
        assert!(!reported[0].ok);
        assert_eq!(reported[0].kind, CommandKind::Send);
        assert!(
            reported[0]
                .error
                .as_deref()
                .is_some_and(|error| error.contains("ThreadBusyError")),
            "{:?}",
            reported[0].error
        );
        source.stop();
    }

    #[test]
    fn a_steer_names_the_run_it_steers() {
        let fake = Arc::new(Fake::default());
        let mut source = ready("a-token", &fake);
        source
            .dispatch("th-1", "go", FollowUp::Steer, Some("r1"))
            .expect("steered while live");
        let sent = fake.wait_for(|sent| {
            sent.iter().any(|frame| {
                matches!(frame, Frame::Request { tag, payload, .. }
                    if tag == DISPATCH_COMMAND && payload["type"] == json!("message.dispatch"))
            })
        });
        let payload = sent
            .iter()
            .find_map(|frame| match frame {
                Frame::Request { tag, payload, .. }
                    if tag == DISPATCH_COMMAND && payload["type"] == json!("message.dispatch") =>
                {
                    Some(payload.clone())
                }
                _ => None,
            })
            .expect("a dispatch request");
        assert_eq!(
            payload["dispatchMode"],
            json!({ "type": "steer_active", "targetRunId": "r1" })
        );
        source.stop();
    }

    #[test]
    fn a_command_with_no_answer_times_out() {
        let mut config = config("a-token");
        config.request_timeout_ms = 40;
        let fake = Arc::new(Fake::default());
        let (mut source, _) = start(config, &fake, RecordSleep::allowing(5));
        fake.push_frame(snapshot_chunk(json!([
            { "kind": "snapshot", "snapshot": {
                "snapshotSequence": 1,
                "threads": [{ "threadId": "th-1", "title": "Work", "status": "running", "activeRunId": "r1" }],
                "archivedThreads": [],
            }},
            synchronized(),
        ])));
        collect_until(&source, |events| {
            events.contains(&StatusEvent::Mode(SourceMode::Live))
        });
        source.interrupt("th-1", "r1").expect("queued");
        let events = collect_until(&source, |events| !outcomes(events).is_empty());
        let reported = outcomes(&events);
        assert_eq!(reported.len(), 1, "one answer, once the wait ends");
        assert!(!reported[0].ok);
        assert_eq!(reported[0].kind, CommandKind::Stop);
        assert!(
            reported[0]
                .error
                .as_deref()
                .is_some_and(|error| error.contains("did not answer")),
            "{:?}",
            reported[0].error
        );
        assert!(source.is_ready(), "a timeout does not drop the stream");
        source.stop();
    }

    #[test]
    fn commands_are_refused_before_the_shell_synchronises() {
        let fake = Arc::new(Fake::default());
        let (mut source, _) = start(config("a-token"), &fake, RecordSleep::allowing(5));
        fake.wait_for(|sent| !sent.is_empty());
        assert!(source.is_connected());
        assert!(!source.is_ready(), "no snapshot yet");
        let error = source
            .interrupt("th-1", "r1")
            .expect_err("nothing can be sent yet");
        assert_eq!(error.message, "not connected");
        for expected in [Some("r1"), None] {
            let refusal = source
                .settle("th-1", expected)
                .expect_err("nothing can be sent yet");
            assert_eq!(refusal, error, "a settle is refused like a stop");
        }
        let error = source
            .dispatch("th-1", "hi", FollowUp::Start, None)
            .expect_err("nothing can be sent yet");
        assert_eq!(error.message, "not connected");
        source.stop();
    }

    #[test]
    fn an_empty_message_and_a_steer_without_a_run_are_refused() {
        let fake = Arc::new(Fake::default());
        let mut source = ready("a-token", &fake);
        let error = source
            .dispatch("th-1", "   ", FollowUp::Start, None)
            .expect_err("no text");
        assert_eq!(error.message, "the message is empty");
        let error = source
            .dispatch("th-1", "go", FollowUp::Steer, None)
            .expect_err("no run");
        assert!(error.message.contains("not running"), "{}", error.message);
        let error = source.interrupt("th-1", "").expect_err("nothing to stop");
        assert!(
            error.message.contains("nothing is running"),
            "{}",
            error.message
        );
        source.stop();
    }

    #[test]
    fn the_shell_stream_keeps_flowing_while_a_command_waits() {
        let fake = Arc::new(Fake::default());
        let mut source = ready("a-token", &fake);
        source.interrupt("th-1", "r1").expect("queued");
        fake.wait_for(|sent| {
            sent.iter()
                .any(|frame| matches!(frame, Frame::Request { tag, .. } if tag == DISPATCH_COMMAND))
        });
        // A thread update while the command is unanswered still acks and still updates status.
        fake.push_frame(snapshot_chunk(json!([
            { "kind": "thread.updated", "sequence": 2, "thread": {
                "threadId": "th-1", "title": "Work", "status": "waiting", "activeRunId": "r1",
                "pendingRuntimeRequest": { "kind": "approval" },
            }},
        ])));
        fake.push_frame(json!({ "_tag": "Ping" }));
        let events = collect_until(&source, |events| {
            events
                .iter()
                .any(|event| matches!(event, StatusEvent::Activity(Some(activity)) if activity.state.key() == "waiting"))
        });
        assert!(events.iter().any(|event| matches!(
            event,
            StatusEvent::Activity(Some(activity)) if activity.state.key() == "waiting"
        )));
        assert!(outcomes(&events).is_empty(), "the command is still waiting");
        assert!(
            fake.wait_for(|sent| sent.iter().any(|frame| matches!(frame, Frame::Pong)))
                .iter()
                .any(|frame| matches!(frame, Frame::Pong))
        );
        assert!(
            fake.sent()
                .iter()
                .filter(|frame| matches!(frame, Frame::Ack { .. }))
                .count()
                >= 2,
            "the shell chunks are still acknowledged"
        );
        source.stop();
    }
}
