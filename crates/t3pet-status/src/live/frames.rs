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
/// The one mutating call the pet needs; sent by the reply bar (a later milestone).
pub const DISPATCH_COMMAND: &str = "orchestration.dispatchCommand";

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
}
