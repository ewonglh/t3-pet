//! The optional live source: T3 Code's own orchestration WebSocket.
//!
//! Ported from the Electron app's `ws-frames.js` and `live-source.js`. Everything that speaks the
//! wire protocol lives here: frame shapes, the `one JSON object per WebSocket message` rule, the
//! `subscribeShell` thread-shell model, the ticket, and the reconnecting client.
//!
//! - [`frames`]: the wire format and ticket reader.
//! - [`shell`]: the thread shell as the pet's status.
//! - [`source`]: the client, its transport trait and its backoff.
//! - [`transport`]: the real blocking socket.
//!
//! Not here yet: the reply bar's `run.interrupt` / `message.dispatch` commands, which arrive in
//! the next phase.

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
    DISPATCH_COMMAND, Frame, PROTOCOL, RpcExit, SUBSCRIBE_SHELL, Ticket, ack_frame, eof_frame,
    interrupt_frame, ping_frame, pong_frame, read_ticket, request_frame, subscribe_shell_input,
};
pub use shell::{
    LiveThread, ShellItem, ShellModel, ShellSnapshot, ThreadShell, ThreadStatus, is_settled,
};
pub use source::{
    Backoff, Connection, DEFAULT_BASE_URL, ErrorKind, Incoming, LiveConfig, LiveError,
    LiveStatusSource, Log, Sleeper, TICKET_PATH, ThreadSleeper, Transport, WS_PATH, next_delay,
    socket_url,
};
pub use transport::{WebSocketTransport, fetch_ticket};
