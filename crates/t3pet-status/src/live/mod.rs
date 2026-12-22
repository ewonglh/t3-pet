//! The optional live source: T3 Code's own orchestration WebSocket.
//!
//! Ported from the Electron app's `ws-frames.js` and `live-source.js`. Everything that speaks the
//! wire protocol lives here: frame shapes, the `one JSON object per WebSocket message` rule, the
//! `subscribeShell` thread-shell model, the ticket, and the reconnecting client.
//!
//! - [`frames`]: the wire format, the command builders and ticket reader.
//! - [`shell`]: the thread shell as the pet's status.
//! - [`source`]: the client, its transport trait, its commands and their backoff.
//! - [`transport`]: the real blocking socket.
//!
//! Stop, a settle, a snooze and a follow-up ride the same socket as `dispatchCommand` requests: [`source::LiveStatusSource`]
//! queues them, correlates the `Exit` by request id, and reports the answer as
//! [`StatusEvent::Command`](crate::StatusEvent::Command).

mod exchange;
mod frames;
mod shell;
mod source;
mod transport;

pub use exchange::{
    ACCESS_TOKEN_TYPE, AccessToken, BOOTSTRAP_TOKEN_TYPE, EXCHANGE_PATH, ExchangeError,
    ExchangeErrorKind, Exchanger, GRANT_TYPE, HttpExchanger, exchange_body, exchange_pairing_token,
    read_access_token, refusal_reason, to_access_token,
};
pub use frames::{
    CommandError, DISPATCH_COMMAND, DispatchMode, Frame, INTERRUPT_COMMAND, MESSAGE_DISPATCH,
    PROTOCOL, RpcExit, SETTLE_COMMAND, SNOOZE_COMMAND, SUBSCRIBE_SHELL, Ticket, ack_frame,
    dispatch_mode, dispatch_request_frame, eof_frame, interrupt_command, interrupt_frame,
    message_dispatch_command, ping_frame, pong_frame, read_ticket, request_frame, settle_command,
    snooze_command, subscribe_shell_input,
};
pub use shell::{
    LiveThread, ShellItem, ShellModel, ShellSnapshot, ThreadShell, ThreadStatus, is_settled,
};
pub use source::{
    Backoff, Connection, DEFAULT_BASE_URL, ErrorKind, FollowUp, Incoming, LiveConfig, LiveError,
    LiveStatusSource, Log, REQUEST_TIMEOUT_MS, Sleeper, TICKET_PATH, ThreadSleeper, Transport,
    WS_PATH, next_delay, socket_url,
};
pub use transport::{WebSocketTransport, fetch_ticket};
