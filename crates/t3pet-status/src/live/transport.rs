//! The real blocking transport: a WebSocket ticket over HTTP, then the socket itself.
//!
//! Both calls are blocking and run on the live source's own thread, so no async runtime is needed.
//! `reqwest` and `tungstenite` use the system TLS (schannel on Windows), which covers `wss` without
//! pulling another TLS stack into the build.

use std::io::{self, Read};
use std::net::TcpStream;
use std::time::Duration;

use serde_json::Value;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

use super::frames::{Ticket, read_ticket};
use super::source::{
    Connection, ErrorKind, Incoming, LiveConfig, LiveError, TICKET_PATH, Transport, socket_url,
};

/// A ticket request must not hang a stop for long.
pub(crate) const HTTP_TIMEOUT: Duration = Duration::from_secs(10);
/// A reply body is read up to this many bytes; a longer body is not parsed as JSON.
const MAX_REPLY_BYTES: usize = 64 * 1024;
/// A short socket read timeout is what lets the source notice a stop while no frames arrive.
const READ_TIMEOUT: Duration = Duration::from_millis(200);

/// The real transport: one ticket, one socket.
pub struct WebSocketTransport;

impl Transport for WebSocketTransport {
    fn connect(&mut self, config: &LiveConfig) -> Result<Box<dyn Connection>, LiveError> {
        let ticket = fetch_ticket(config)?;
        let url = socket_url(&config.base_url, &ticket.ticket)?;
        let (mut socket, _) = tungstenite::connect(url.as_str()).map_err(|error| {
            LiveError::new(
                ErrorKind::Network,
                format!("could not open the socket at {}: {error}", config.base_url),
            )
        })?;
        set_read_timeout(socket.get_mut());
        Ok(Box::new(SocketConnection { socket }))
    }
}

/// A ticket over authenticated HTTP. A failure's kind decides whether the source retries slowly
/// (auth) or normally (network); the message never contains the token.
pub fn fetch_ticket(config: &LiveConfig) -> Result<Ticket, LiveError> {
    let base = config.base_url.trim().trim_end_matches('/');
    let client = reqwest::blocking::Client::builder()
        .timeout(HTTP_TIMEOUT)
        .build()
        .map_err(|error| {
            LiveError::new(
                ErrorKind::Network,
                format!("could not prepare the HTTP client: {error}"),
            )
        })?;
    let response = client
        .post(format!("{base}{TICKET_PATH}"))
        .bearer_auth(config.token.trim())
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body("{}")
        .send()
        .map_err(|_| {
            LiveError::new(
                ErrorKind::Network,
                format!("could not reach T3 Code at {base}"),
            )
        })?;
    let status = response.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(LiveError::new(
            ErrorKind::Auth,
            format!("T3 Code refused the pairing token ({})", status.as_u16()),
        ));
    }
    if !status.is_success() {
        return Err(LiveError::new(
            ErrorKind::Network,
            format!(
                "T3 Code answered the ticket request with {}",
                status.as_u16()
            ),
        ));
    }
    let body = read_json_capped(response);
    read_ticket(&body)
        .ok_or_else(|| LiveError::new(ErrorKind::Protocol, "T3 Code sent no WebSocket ticket"))
}

/// Read at most `MAX_REPLY_BYTES` of a reply and parse it; a longer or invalid one is `Null`.
pub(super) fn read_json_capped(mut reader: impl Read) -> Value {
    let mut body = Vec::new();
    if reader
        .by_ref()
        .take(MAX_REPLY_BYTES as u64)
        .read_to_end(&mut body)
        .is_err()
    {
        return Value::Null;
    }
    serde_json::from_slice(&body).unwrap_or(Value::Null)
}

fn set_read_timeout(stream: &mut MaybeTlsStream<TcpStream>) {
    let _ = match stream {
        MaybeTlsStream::Plain(tcp) => tcp.set_read_timeout(Some(READ_TIMEOUT)),
        MaybeTlsStream::NativeTls(tls) => tls.get_ref().set_read_timeout(Some(READ_TIMEOUT)),
        _ => Ok(()),
    };
}

struct SocketConnection {
    socket: WebSocket<MaybeTlsStream<TcpStream>>,
}

impl Connection for SocketConnection {
    fn send(&mut self, text: &str) -> Result<(), String> {
        self.socket
            .send(Message::Text(text.to_owned().into()))
            .map_err(|error| error.to_string())
    }

    fn recv(&mut self) -> Incoming {
        loop {
            match self.socket.read() {
                Ok(Message::Text(text)) => return Incoming::Frame(text.to_string()),
                // T3 Code speaks text; a binary frame is read as text rather than dropped.
                Ok(Message::Binary(bytes)) => {
                    return Incoming::Frame(String::from_utf8_lossy(&bytes).into_owned());
                }
                Ok(Message::Close(_)) => return Incoming::Closed("socket closed".to_owned()),
                // Ping and Pong are WebSocket-level keepalives tungstenite answers itself.
                Ok(_) => {}
                Err(tungstenite::Error::Io(error))
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    return Incoming::Idle;
                }
                Err(error) => return Incoming::Closed(error.to_string()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread;

    use super::*;

    /// A reader that yields JSON-looking bytes (an unclosed string) and counts what it served.
    struct Jsonish {
        served: usize,
        total: usize,
    }

    impl Read for Jsonish {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            const PREFIX: &[u8] = b"{\"pad\":\"";
            let left = self.total.saturating_sub(self.served);
            let count = left.min(out.len());
            for (offset, byte) in out[..count].iter_mut().enumerate() {
                let index = self.served + offset;
                *byte = PREFIX.get(index).copied().unwrap_or(b'a');
            }
            self.served += count;
            Ok(count)
        }
    }

    #[test]
    fn a_small_valid_json_body_parses() {
        let body = read_json_capped(&b"{\"ticket\":\"t1\"}"[..]);
        assert_eq!(body["ticket"], "t1");
    }

    #[test]
    fn an_over_long_reply_is_cut_at_the_cap_and_falls_back() {
        let mut reader = Jsonish {
            served: 0,
            total: 200 * 1024,
        };
        let body = read_json_capped(&mut reader);
        assert_eq!(body, Value::Null);
        assert!(reader.served <= MAX_REPLY_BYTES, "read {}", reader.served);
        assert_eq!(reader.served, MAX_REPLY_BYTES);
    }

    /// A one-request HTTP server, with the request it received for the assertions.
    fn serve_once(status: &str, body: &str) -> (String, Arc<Mutex<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
        let address = listener.local_addr().expect("an address");
        let request = Arc::new(Mutex::new(String::new()));
        let seen = Arc::clone(&request);
        let status = status.to_owned();
        let body = body.to_owned();
        thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let mut buffer = [0u8; 4096];
            let mut text = String::new();
            loop {
                match stream.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        text.push_str(&String::from_utf8_lossy(&buffer[..read]));
                        // The body is "{}": stop once the whole request is in.
                        if text.contains("\r\n\r\n{}") {
                            break;
                        }
                    }
                }
            }
            *seen.lock().unwrap() = text;
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
        });
        (format!("http://{address}"), request)
    }

    fn config(base_url: String) -> LiveConfig {
        LiveConfig {
            base_url,
            token: "a-token".to_owned(),
            ..LiveConfig::default()
        }
    }

    #[test]
    fn a_ticket_is_posted_with_the_bearer_token_and_an_empty_json_body() {
        let (base, request) = serve_once("200 OK", r#"{"ticket":"t1","expiresAt":"soon"}"#);
        let ticket = fetch_ticket(&config(base)).expect("a ticket");
        assert_eq!(ticket.ticket, "t1");
        assert_eq!(ticket.expires_at.as_deref(), Some("soon"));
        let request = request.lock().unwrap().clone();
        assert!(
            request.starts_with("POST /api/auth/websocket-ticket/rpc"),
            "{request}"
        );
        assert!(
            request.contains("authorization: Bearer a-token")
                || request.contains("Authorization: Bearer a-token"),
            "{request}"
        );
        assert!(request.ends_with("{}"), "{request}");
    }

    #[test]
    fn a_refused_token_is_an_auth_failure_not_a_network_one() {
        let (base, _) = serve_once(
            "401 Unauthorized",
            r#"{"_tag":"EnvironmentAuthInvalidError"}"#,
        );
        let error = fetch_ticket(&config(base)).expect_err("a refusal");
        assert_eq!(error.kind, ErrorKind::Auth);
        assert!(error.message.contains("401"));
        assert!(!error.message.contains("a-token"));
    }

    #[test]
    fn another_status_is_a_network_failure() {
        let (base, _) = serve_once("500 Internal Server Error", "{}");
        let error = fetch_ticket(&config(base)).expect_err("a failure");
        assert_eq!(error.kind, ErrorKind::Network);
        assert!(error.message.contains("500"));
    }

    #[test]
    fn a_success_with_no_ticket_is_a_protocol_failure() {
        let (base, _) = serve_once("200 OK", r#"{"nothing":true}"#);
        let error = fetch_ticket(&config(base)).expect_err("no ticket");
        assert_eq!(error.kind, ErrorKind::Protocol);
    }

    #[test]
    fn a_ticket_wrapped_in_an_exit_is_read() {
        let (base, _) = serve_once("200 OK", r#"{"_tag":"Success","value":{"ticket":"t2"}}"#);
        let ticket = fetch_ticket(&config(base)).expect("a ticket");
        assert_eq!(ticket.ticket, "t2");
        assert_eq!(ticket.expires_at, None);
    }
}
