//! The shapes on T3 Code's orchestration WebSocket, and the ticket that opens it.
//!
//! The connection speaks Effect RPC's JSON wire format: one JSON object per frame, discriminated
//! by `_tag`. A request/response call sends `Request` and gets one `Exit`; a streaming call sends
//! `Request` and gets `Chunk` frames followed by one `Exit`. The server may also send `Ping`, which
//! the client answers with `Pong`.
//!
//! Plain functions and data: no socket, no clock, no secrets, so the wire format is testable from
//! hand-written frames. Request ids are strings: Effect RPC encodes them as bigints on the server
//! and echoes them back as strings, so every id the client makes or compares is a string.
//!
//! The shapes and method names are T3 Code's private protocol (`ORCHESTRATION_PROTOCOL_VERSION` is
//! 2 today). A version bump changes or breaks the client; keep every name here.

use serde_json::{Value, json};

/// The protocol version in the `/ws` query string; without it the server answers 426.
pub const PROTOCOL: u32 = 2;

/// The streaming call the live source uses: the whole thread list, then deltas.
pub const SUBSCRIBE_SHELL: &str = "orchestration.subscribeShell";
/// The one mutating call the pet needs, for Stop and a follow-up.
pub const DISPATCH_COMMAND: &str = "orchestration.dispatchCommand";
/// The `dispatchCommand` command that stops a run.
pub const INTERRUPT_COMMAND: &str = "run.interrupt";
/// The `dispatchCommand` command that settles a thread (#252).
pub const SETTLE_COMMAND: &str = "thread.settle";
/// The `dispatchCommand` command that snoozes a thread (#253).
pub const SNOOZE_COMMAND: &str = "thread.snooze";
/// The `dispatchCommand` command that sends a message.
pub const MESSAGE_DISPATCH: &str = "message.dispatch";

/// A short-lived WebSocket ticket from `POST /api/auth/websocket-ticket/rpc`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ticket {
    pub ticket: String,
    pub expires_at: Option<String>,
}

/// What an `Exit` frame's `exit` field says: a success value or a failure cause.
#[derive(Clone, Debug, PartialEq)]
pub enum RpcExit {
    /// The value is whatever the method returned; `null` is a valid success.
    Success(Value),
    /// Effect's tagged cause, kept raw: only its first `_tag` is ever shown.
    Failure(Value),
}

impl RpcExit {
    /// Reads an `exit` object; anything that is not a tagged exit is `None`.
    pub fn parse(value: &Value) -> Option<Self> {
        match value.get("_tag").and_then(Value::as_str) {
            Some("Success") => Some(Self::Success(
                value.get("value").cloned().unwrap_or(Value::Null),
            )),
            Some("Failure") => Some(Self::Failure(
                value.get("cause").cloned().unwrap_or(Value::Null),
            )),
            _ => None,
        }
    }

    pub fn is_failure(&self) -> bool {
        matches!(self, Self::Failure(_))
    }

    /// The success value, or `None` for a failure.
    pub fn value(&self) -> Option<&Value> {
        match self {
            Self::Success(value) => Some(value),
            Self::Failure(_) => None,
        }
    }

    /// The first useful `_tag` in a failure's cause, for a log line that names the error without
    /// dumping it (which could hold a message).
    pub fn failure_tag(&self) -> Option<String> {
        match self {
            Self::Success(_) => None,
            Self::Failure(cause) => failure_tag(cause),
        }
    }
}

/// The first `_tag` in a cause tree, skipping the wrappers Effect adds around it.
fn failure_tag(cause: &Value) -> Option<String> {
    fn walk(node: &Value, depth: usize) -> Option<String> {
        if depth > 6 {
            return None;
        }
        match node {
            Value::Array(items) => items.iter().find_map(|item| walk(item, depth + 1)),
            Value::Object(map) => {
                if let Some(Value::String(tag)) = map.get("_tag")
                    && !matches!(tag.as_str(), "Failure" | "Sequential" | "Parallel")
                {
                    return Some(tag.clone());
                }
                map.values().find_map(|value| walk(value, depth + 1))
            }
            _ => None,
        }
    }
    walk(cause, 0)
}

/// One frame from either side of the socket.
#[derive(Clone, Debug, PartialEq)]
pub enum Frame {
    /// A call. `payload` is the method's input; `headers` is always an empty array.
    Request {
        id: String,
        tag: String,
        payload: Value,
        headers: Vec<Value>,
    },
    /// A stream message was received: the server may send the next one.
    Ack {
        request_id: String,
    },
    /// Cancel an in-flight request, including its stream.
    Interrupt {
        request_id: String,
    },
    Eof,
    Ping,
    Pong,
    /// Stream values (the answer to a streaming method).
    Chunk {
        request_id: Option<String>,
        values: Vec<Value>,
    },
    /// A call finished. A request/response call carries its result here.
    Exit {
        request_id: Option<String>,
        exit: RpcExit,
    },
    /// A server-side defect that fails in-flight requests.
    Defect {
        request_id: Option<String>,
        cause: Option<Value>,
    },
    /// A tag this client does not use; ignored, never fatal. Includes `Request` from the server,
    /// which the pet does not need.
    Other {
        tag: String,
    },
}

impl Frame {
    /// One frame from JSON text, or `None` for anything that is not a tagged object. A server
    /// that sends something unexpected must not take the connection down.
    pub fn parse(text: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(text).ok()?;
        Self::from_value(&value)
    }

    /// One frame from a parsed JSON value, or `None` for anything that is not a tagged object.
    pub fn from_value(value: &Value) -> Option<Self> {
        let tag = value.get("_tag").and_then(Value::as_str)?;
        if tag.is_empty() {
            return None;
        }
        Some(match tag {
            "Request" => Self::Request {
                id: request_id(value.get("id"))?,
                tag: value
                    .get("tag")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                payload: value.get("payload").cloned().unwrap_or(json!({})),
                headers: value
                    .get("headers")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
            },
            "Ack" => Self::Ack {
                request_id: request_id(value.get("requestId"))?,
            },
            "Interrupt" => Self::Interrupt {
                request_id: request_id(value.get("requestId"))?,
            },
            "Eof" => Self::Eof,
            "Ping" => Self::Ping,
            "Pong" => Self::Pong,
            "Chunk" => Self::Chunk {
                request_id: request_id(value.get("requestId")),
                values: value
                    .get("values")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
            },
            "Exit" => Self::Exit {
                request_id: request_id(value.get("requestId")),
                exit: value
                    .get("exit")
                    .and_then(RpcExit::parse)
                    .unwrap_or(RpcExit::Success(Value::Null)),
            },
            "Defect" => Self::Defect {
                request_id: request_id(value.get("requestId")),
                cause: value.get("cause").cloned(),
            },
            other => Self::Other {
                tag: other.to_owned(),
            },
        })
    }

    /// The wire shape as JSON.
    pub fn to_value(&self) -> Value {
        match self {
            Self::Request {
                id,
                tag,
                payload,
                headers,
            } => json!({
                "_tag": "Request",
                "id": id,
                "tag": tag,
                "payload": payload,
                "headers": headers,
            }),
            Self::Ack { request_id } => json!({ "_tag": "Ack", "requestId": request_id }),
            Self::Interrupt { request_id } => {
                json!({ "_tag": "Interrupt", "requestId": request_id })
            }
            Self::Eof => json!({ "_tag": "Eof" }),
            Self::Ping => json!({ "_tag": "Ping" }),
            Self::Pong => json!({ "_tag": "Pong" }),
            Self::Chunk { request_id, values } => {
                json!({ "_tag": "Chunk", "requestId": request_id, "values": values })
            }
            Self::Exit { request_id, exit } => {
                let exit = match exit {
                    RpcExit::Success(value) => json!({ "_tag": "Success", "value": value }),
                    RpcExit::Failure(cause) => json!({ "_tag": "Failure", "cause": cause }),
                };
                json!({ "_tag": "Exit", "requestId": request_id, "exit": exit })
            }
            Self::Defect { request_id, cause } => {
                json!({ "_tag": "Defect", "requestId": request_id, "cause": cause })
            }
            Self::Other { tag } => json!({ "_tag": tag }),
        }
    }

    /// The frame as the one JSON value a WebSocket message carries.
    pub fn encode(&self) -> String {
        self.to_value().to_string()
    }

    /// The `_tag`, for a debug log line.
    pub fn tag(&self) -> &str {
        match self {
            Self::Request { .. } => "Request",
            Self::Ack { .. } => "Ack",
            Self::Interrupt { .. } => "Interrupt",
            Self::Eof => "Eof",
            Self::Ping => "Ping",
            Self::Pong => "Pong",
            Self::Chunk { .. } => "Chunk",
            Self::Exit { .. } => "Exit",
            Self::Defect { .. } => "Defect",
            Self::Other { tag } => tag,
        }
    }

    /// The request this frame belongs to, when it names one.
    pub fn request_id(&self) -> Option<&str> {
        match self {
            Self::Request { id, .. } => Some(id),
            Self::Ack { request_id }
            | Self::Interrupt { request_id }
            | Self::Chunk {
                request_id: Some(request_id),
                ..
            }
            | Self::Exit {
                request_id: Some(request_id),
                ..
            }
            | Self::Defect {
                request_id: Some(request_id),
                ..
            } => Some(request_id),
            _ => None,
        }
    }
}

/// A request id as the string the wire format uses. Numbers are stringified the way Effect does.
fn request_id(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

/// A Request frame. `id` is stringified, so a counter can be passed straight in.
pub fn request_frame(id: impl ToString, tag: impl Into<String>, payload: Value) -> Frame {
    Frame::Request {
        id: id.to_string(),
        tag: tag.into(),
        payload,
        headers: Vec::new(),
    }
}

pub fn ack_frame(request_id: impl ToString) -> Frame {
    Frame::Ack {
        request_id: request_id.to_string(),
    }
}

pub fn interrupt_frame(request_id: impl ToString) -> Frame {
    Frame::Interrupt {
        request_id: request_id.to_string(),
    }
}

pub fn ping_frame() -> Frame {
    Frame::Ping
}

pub fn pong_frame() -> Frame {
    Frame::Pong
}

pub fn eof_frame() -> Frame {
    Frame::Eof
}

/// The `subscribeShell` payload. `requestCompletionMarker` asks the server to send
/// `{"kind": "synchronized"}` once the snapshot is out; without it the marker never comes and the
/// source would wait for it forever.
pub fn subscribe_shell_input() -> Value {
    json!({ "requestCompletionMarker": true })
}

// ---- commands -----------------------------------------------------------------------------
//
// The input to `orchestration.dispatchCommand` is T3's own command union. Both builders are pure:
// the caller supplies a fresh id per command, so there is no clock and no socket here. Optional
// fields are left out when unset, never sent as `null`.

/// How a message reaches a thread: immediately (an idle thread), queued behind the run that is
/// going, or fed into it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DispatchMode {
    /// Start a run now; what a Reply on a completed card sends.
    StartImmediately,
    /// Wait behind the run that is going (Queue).
    QueueAfterActive,
    /// Feed the run that is going (Steer); needs its run id.
    SteerActive,
}

impl DispatchMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::StartImmediately => "start_immediately",
            Self::QueueAfterActive => "queue_after_active",
            Self::SteerActive => "steer_active",
        }
    }

    /// A mode named by a settings value or a test; anything else is `None`.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "start_immediately" => Some(Self::StartImmediately),
            "queue_after_active" => Some(Self::QueueAfterActive),
            "steer_active" => Some(Self::SteerActive),
            _ => None,
        }
    }
}

/// A command the pet refuses to build. It never reaches the socket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandError {
    /// A dispatch mode the contract does not have.
    UnknownMode(String),
    /// `steer_active` needs the run it steers.
    SteerNeedsRun,
}

impl std::fmt::Display for CommandError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownMode(mode) => write!(formatter, "unsupported dispatch mode: {mode}"),
            Self::SteerNeedsRun => formatter.write_str("a steer needs the run it steers"),
        }
    }
}

impl std::error::Error for CommandError {}

/// A `run.interrupt` command. `reason` and `holdQueue` are optional and left out when unset.
pub fn interrupt_command(
    command_id: &str,
    thread_id: &str,
    run_id: &str,
    reason: Option<&str>,
    hold_queue: Option<bool>,
) -> Value {
    let mut command = json!({
        "type": INTERRUPT_COMMAND,
        "commandId": command_id,
        "threadId": thread_id,
        "runId": run_id,
    });
    if let Some(reason) = reason.filter(|reason| !reason.is_empty())
        && let Some(map) = command.as_object_mut()
    {
        map.insert("reason".to_owned(), Value::String(reason.to_owned()));
    }
    if let Some(hold_queue) = hold_queue
        && let Some(map) = command.as_object_mut()
    {
        map.insert("holdQueue".to_owned(), Value::Bool(hold_queue));
    }
    command
}

/// A `thread.settle` command. `expectedLatestRunId` is the run the card last saw; when the latest
/// run is unknown it is left out rather than sent as null. `settledAt` is the server's to set.
pub fn settle_command(
    command_id: &str,
    thread_id: &str,
    expected_latest_run_id: Option<&str>,
) -> Value {
    let mut command = json!({
        "type": SETTLE_COMMAND,
        "commandId": command_id,
        "threadId": thread_id,
    });
    if let Some(run_id) = expected_latest_run_id.filter(|run_id| !run_id.is_empty())
        && let Some(map) = command.as_object_mut()
    {
        map.insert(
            "expectedLatestRunId".to_owned(),
            Value::String(run_id.to_owned()),
        );
    }
    command
}

/// A `thread.snooze` command. `snoozed_until` is an ISO timestamp; "until I wake it" is
/// [`t3pet_core::INDEFINITE_SNOOZE_UNTIL`]. `snoozedAt` is the server's to set.
pub fn snooze_command(command_id: &str, thread_id: &str, snoozed_until: &str) -> Value {
    json!({
        "type": SNOOZE_COMMAND,
        "commandId": command_id,
        "threadId": thread_id,
        "snoozedUntil": snoozed_until,
    })
}

/// The `dispatchMode` object. `steer_active` without its target run is rejected rather than sent.
pub fn dispatch_mode(
    mode: DispatchMode,
    target_run_id: Option<&str>,
) -> Result<Value, CommandError> {
    Ok(match mode {
        DispatchMode::StartImmediately | DispatchMode::QueueAfterActive => {
            json!({ "type": mode.as_str() })
        }
        DispatchMode::SteerActive => {
            let target = target_run_id
                .filter(|run| !run.is_empty())
                .ok_or(CommandError::SteerNeedsRun)?;
            json!({ "type": mode.as_str(), "targetRunId": target })
        }
    })
}

/// A `message.dispatch` command, with the actor and source T3's own web client sends. The
/// attachments list is always sent, empty: the contract requires it.
pub fn message_dispatch_command(
    command_id: &str,
    message_id: &str,
    thread_id: &str,
    text: &str,
    mode: DispatchMode,
    target_run_id: Option<&str>,
) -> Result<Value, CommandError> {
    Ok(json!({
        "type": MESSAGE_DISPATCH,
        "commandId": command_id,
        "threadId": thread_id,
        "messageId": message_id,
        "text": text,
        "attachments": [],
        "createdBy": "user",
        "creationSource": "web",
        "dispatchMode": dispatch_mode(mode, target_run_id)?,
    }))
}

/// The Request that sends a built command.
pub fn dispatch_request_frame(id: impl ToString, command: Value) -> Frame {
    request_frame(id, DISPATCH_COMMAND, command)
}

/// `{ ticket, expiresAt }` from the websocket-ticket call, however the server wrapped it: a bare
/// object, an RPC `Exit` around one, or a success value holding another `value`. `None` when there
/// is no usable ticket.
pub fn read_ticket(body: &Value) -> Option<Ticket> {
    fn looks_right(value: &Value) -> Option<Ticket> {
        let ticket = value.get("ticket")?.as_str()?;
        if ticket.is_empty() {
            return None;
        }
        Some(Ticket {
            ticket: ticket.to_owned(),
            expires_at: value
                .get("expiresAt")
                .and_then(Value::as_str)
                .map(str::to_owned),
        })
    }
    if let Some(ticket) = looks_right(body) {
        return Some(ticket);
    }
    let exit = RpcExit::parse(body);
    let value = exit.as_ref().and_then(RpcExit::value)?;
    if let Some(ticket) = looks_right(value) {
        return Some(ticket);
    }
    value.get("value").and_then(looks_right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_frame_carries_the_tag_payload_empty_headers_and_a_string_id() {
        let frame = request_frame(7, SUBSCRIBE_SHELL, json!({}));
        assert_eq!(
            frame.to_value(),
            json!({
                "_tag": "Request",
                "id": "7",
                "tag": "orchestration.subscribeShell",
                "payload": {},
                "headers": [],
            })
        );
        assert_eq!(frame.encode(), frame.to_value().to_string());
    }

    #[test]
    fn keepalive_and_acknowledgement_frames_match_the_wire_shapes() {
        assert_eq!(ping_frame().to_value(), json!({ "_tag": "Ping" }));
        assert_eq!(pong_frame().to_value(), json!({ "_tag": "Pong" }));
        assert_eq!(
            ack_frame(3).to_value(),
            json!({ "_tag": "Ack", "requestId": "3" })
        );
        assert_eq!(
            interrupt_frame(3).to_value(),
            json!({ "_tag": "Interrupt", "requestId": "3" })
        );
        assert_eq!(eof_frame().to_value(), json!({ "_tag": "Eof" }));
    }

    #[test]
    fn parsing_ignores_anything_that_is_not_a_tagged_json_object() {
        assert_eq!(Frame::parse("not json"), None);
        assert_eq!(Frame::parse("[1,2]"), None);
        assert_eq!(Frame::parse("42"), None);
        assert_eq!(Frame::parse("{\"noTag\":true}"), None);
        assert_eq!(
            Frame::parse("{\"_tag\":\"Pong\"}"),
            Some(Frame::Pong),
            "a tagged object is a frame"
        );
    }

    #[test]
    fn chunks_exits_defects_and_pings_sort_into_their_frames() {
        let chunk =
            Frame::parse(r#"{"_tag":"Chunk","requestId":1,"values":[{"kind":"synchronized"}]}"#)
                .expect("a chunk");
        assert_eq!(
            chunk,
            Frame::Chunk {
                request_id: Some("1".to_owned()),
                values: vec![json!({ "kind": "synchronized" })],
            }
        );
        let exit = Frame::parse(
            r#"{"_tag":"Exit","requestId":1,"exit":{"_tag":"Success","value":{"sequence":3}}}"#,
        )
        .expect("an exit");
        assert!(matches!(
            exit,
            Frame::Exit {
                exit: RpcExit::Success(_),
                ..
            }
        ));
        assert!(matches!(
            Frame::parse(r#"{"_tag":"Defect","requestId":1}"#),
            Some(Frame::Defect { .. })
        ));
        assert_eq!(Frame::parse(r#"{"_tag":"Ping"}"#), Some(Frame::Ping));
        assert_eq!(
            Frame::parse(r#"{"_tag":"Request","id":9,"tag":"x"}"#),
            Some(Frame::Request {
                id: "9".to_owned(),
                tag: "x".to_owned(),
                payload: json!({}),
                headers: Vec::new(),
            }),
            "the server may call the client; the call is parsed and then ignored"
        );
    }

    #[test]
    fn an_unknown_tag_is_other_not_an_error() {
        assert_eq!(
            Frame::parse(r#"{"_tag":"SomethingNew","requestId":"4"}"#),
            Some(Frame::Other {
                tag: "SomethingNew".to_owned()
            })
        );
    }

    #[test]
    fn exits_read_their_success_value_and_failure_tag() {
        let success = RpcExit::parse(&json!({ "_tag": "Success", "value": { "sequence": 5 } }))
            .expect("a success");
        assert_eq!(success.value(), Some(&json!({ "sequence": 5 })));
        assert!(!success.is_failure());

        let failure = RpcExit::parse(&json!({
            "_tag": "Failure",
            "cause": [{ "_tag": "Sequential", "left": { "_tag": "EnvironmentAuthInvalidError" } }],
        }))
        .expect("a failure");
        assert!(failure.is_failure());
        assert_eq!(
            failure.failure_tag().as_deref(),
            Some("EnvironmentAuthInvalidError")
        );
        assert_eq!(failure.value(), None);
    }

    #[test]
    fn an_untagged_exit_is_read_as_an_empty_success() {
        let frame = Frame::parse(r#"{"_tag":"Exit","requestId":"2"}"#).expect("an exit");
        assert_eq!(
            frame,
            Frame::Exit {
                request_id: Some("2".to_owned()),
                exit: RpcExit::Success(Value::Null),
            }
        );
    }

    #[test]
    fn read_ticket_accepts_a_bare_an_exit_wrapped_and_a_doubly_wrapped_ticket() {
        assert_eq!(
            read_ticket(&json!({ "ticket": "t1", "expiresAt": "soon" })),
            Some(Ticket {
                ticket: "t1".to_owned(),
                expires_at: Some("soon".to_owned()),
            })
        );
        assert_eq!(
            read_ticket(&json!({ "_tag": "Success", "value": { "ticket": "t2" } })),
            Some(Ticket {
                ticket: "t2".to_owned(),
                expires_at: None,
            })
        );
        assert_eq!(
            read_ticket(&json!({ "_tag": "Success", "value": { "value": { "ticket": "t3" } } })),
            Some(Ticket {
                ticket: "t3".to_owned(),
                expires_at: None,
            })
        );
        assert_eq!(read_ticket(&json!({ "nothing": true })), None);
        assert_eq!(read_ticket(&Value::Null), None);
        assert_eq!(read_ticket(&json!({ "ticket": "" })), None);
    }

    #[test]
    fn a_request_id_reads_from_a_number_or_a_string() {
        let number = Frame::parse(r#"{"_tag":"Ack","requestId":12}"#).expect("an ack");
        assert_eq!(number.request_id(), Some("12"));
        let string = Frame::parse(r#"{"_tag":"Ack","requestId":"12"}"#).expect("an ack");
        assert_eq!(string.request_id(), Some("12"));
        assert_eq!(number, string);
    }

    #[test]
    fn an_interrupt_names_the_thread_and_run_and_omits_what_is_unset() {
        assert_eq!(
            interrupt_command("c1", "th-1", "r1", None, None),
            json!({
                "type": "run.interrupt",
                "commandId": "c1",
                "threadId": "th-1",
                "runId": "r1",
            })
        );
        let held = interrupt_command("c2", "th-1", "r1", Some("because"), Some(true));
        assert_eq!(held["reason"], "because");
        assert_eq!(held["holdQueue"], true);
        assert!(held.get("reason").is_some() && held.get("holdQueue").is_some());
    }

    #[test]
    fn a_settle_names_the_thread_and_the_run_it_expects_and_omits_an_unknown_run() {
        assert_eq!(
            settle_command("c1", "th-1", Some("r1")),
            json!({
                "type": "thread.settle",
                "commandId": "c1",
                "threadId": "th-1",
                "expectedLatestRunId": "r1",
            })
        );
        for unknown in [None, Some("")] {
            let command = settle_command("c2", "th-1", unknown);
            assert_eq!(
                command,
                json!({
                    "type": "thread.settle",
                    "commandId": "c2",
                    "threadId": "th-1",
                })
            );
            assert!(
                command.get("expectedLatestRunId").is_none(),
                "an unknown run is left out, not null: {command}"
            );
        }
        assert!(
            settle_command("c3", "th-1", Some("r1"))
                .get("settledAt")
                .is_none(),
            "settledAt is the server's, never the client's"
        );
    }

    #[test]
    fn a_snooze_names_the_thread_and_when_it_ends_and_nothing_else() {
        assert_eq!(
            snooze_command("c1", "th-1", t3pet_core::INDEFINITE_SNOOZE_UNTIL),
            json!({
                "type": "thread.snooze",
                "commandId": "c1",
                "threadId": "th-1",
                "snoozedUntil": "9999-12-31T23:59:59.000Z",
            })
        );
    }

    #[test]
    fn a_dispatch_mode_is_the_contract_shape_and_a_steer_needs_its_run() {
        assert_eq!(
            dispatch_mode(DispatchMode::StartImmediately, None),
            Ok(json!({ "type": "start_immediately" }))
        );
        assert_eq!(
            dispatch_mode(DispatchMode::QueueAfterActive, None),
            Ok(json!({ "type": "queue_after_active" }))
        );
        assert_eq!(
            dispatch_mode(DispatchMode::SteerActive, Some("r9")),
            Ok(json!({ "type": "steer_active", "targetRunId": "r9" }))
        );
        assert_eq!(
            dispatch_mode(DispatchMode::SteerActive, None),
            Err(CommandError::SteerNeedsRun)
        );
        assert_eq!(
            dispatch_mode(DispatchMode::SteerActive, Some("")),
            Err(CommandError::SteerNeedsRun)
        );
        assert_eq!(
            DispatchMode::parse("teleport").map(|_| ()),
            None,
            "an unknown mode parses to nothing"
        );
    }

    #[test]
    fn a_message_dispatch_carries_the_required_contract_fields() {
        let command = message_dispatch_command(
            "c1",
            "m1",
            "th-1",
            "Hello",
            DispatchMode::QueueAfterActive,
            None,
        )
        .expect("a command");
        assert_eq!(
            command,
            json!({
                "type": "message.dispatch",
                "commandId": "c1",
                "threadId": "th-1",
                "messageId": "m1",
                "text": "Hello",
                "attachments": [],
                "createdBy": "user",
                "creationSource": "web",
                "dispatchMode": { "type": "queue_after_active" },
            })
        );
        let steer = message_dispatch_command(
            "c2",
            "m2",
            "th-1",
            "Go",
            DispatchMode::SteerActive,
            Some("r1"),
        )
        .expect("a steer");
        assert_eq!(
            steer["dispatchMode"],
            json!({ "type": "steer_active", "targetRunId": "r1" })
        );
        assert_eq!(
            message_dispatch_command("c3", "m3", "th-1", "Go", DispatchMode::SteerActive, None),
            Err(CommandError::SteerNeedsRun)
        );
    }

    #[test]
    fn a_command_request_uses_the_dispatch_tag() {
        let frame = dispatch_request_frame("4", interrupt_command("c1", "t", "r", None, None));
        match &frame {
            Frame::Request {
                id, tag, payload, ..
            } => {
                assert_eq!(id, "4");
                assert_eq!(tag, DISPATCH_COMMAND);
                assert_eq!(payload["type"], INTERRUPT_COMMAND);
            }
            other => panic!("not a request: {other:?}"),
        }
        let settle = dispatch_request_frame("5", settle_command("c2", "t", None));
        assert!(
            matches!(
                &settle,
                Frame::Request { id, tag, payload, .. }
                    if id == "5" && tag == DISPATCH_COMMAND && payload["type"] == SETTLE_COMMAND
            ),
            "a settle rides dispatchCommand too: {settle:?}"
        );
    }
}
