//! Pairing: a link carries a one-time bootstrap credential; a bare value is a bearer session token.
//!
//! A pairing link (what an older T3 Code prints with a `/pair#token=...` URL) is exchanged once at
//! `/oauth/token` (OAuth 2.0 token exchange) for an access token. T3 Code 0.1.14 and later no
//! longer offers that grant, so a link is then probed against the ticket endpoint as a fallback.
//!
//! A bare value is what `t3 auth session issue --token-only` prints: a bearer session token that
//! can mint a WebSocket ticket directly. It is probed first, and only if that is refused is it
//! tried as a bootstrap credential, which is what an older server still expects.
//!
//! Network failures and refusals stay distinct, and no error message, log line or [`LiveError`]
//! carries the token.

use serde_json::Value;

use super::source::{ErrorKind, LiveConfig};

/// Where a pairing token is exchanged for an access token.
pub const EXCHANGE_PATH: &str = "/oauth/token";
pub const GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:token-exchange";
pub const BOOTSTRAP_TOKEN_TYPE: &str = "urn:t3:params:oauth:token-type:environment-bootstrap";
pub const ACCESS_TOKEN_TYPE: &str = "urn:ietf:params:oauth:token-type:access_token";

/// The access token an exchange returns. Only the token and its lifetime are kept.
#[derive(Clone, Debug, PartialEq)]
pub struct AccessToken {
    pub token: String,
    pub expires_in: Option<f64>,
}

/// Why an exchange failed. Network means T3 Code could not be reached or did not answer
/// sensibly; auth means the credential was refused (wrong, used, expired, or not a credential).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExchangeErrorKind {
    Network,
    Auth,
}

/// A refused or unreachable exchange, as a message that never contains the token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExchangeError {
    pub kind: ExchangeErrorKind,
    /// T3 Code's short refusal code, such as `invalid_credential`, when it gave one.
    pub reason: String,
    pub message: String,
}

impl ExchangeError {
    pub fn new(kind: ExchangeErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            reason: String::new(),
            message: message.into(),
        }
    }
}

impl std::fmt::Display for ExchangeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ExchangeError {}

/// The HTTP side of pairing, injected so tests exchange without a server.
pub trait Exchanger: Send + Sync {
    /// POST a form body and return the status with its JSON body (or `Null` when it is not JSON).
    /// `Err` means the server could not be reached.
    fn exchange(&self, url: &str, body: &str) -> Result<(u16, Value), String>;

    /// Ask T3 Code for a WebSocket ticket, which says whether `token` is an access token.
    fn probe_ticket(&self, base_url: &str, token: &str) -> Result<(), ExchangeErrorKind>;
}

/// The real exchanger: a blocking POST with the system TLS, then T3 Code's ticket endpoint.
pub struct HttpExchanger;

impl Exchanger for HttpExchanger {
    fn exchange(&self, url: &str, body: &str) -> Result<(u16, Value), String> {
        let client = reqwest::blocking::Client::builder()
            .timeout(super::transport::HTTP_TIMEOUT)
            .build()
            .map_err(|error| format!("could not prepare the HTTP client: {error}"))?;
        let response = client
            .post(url)
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .header(reqwest::header::ACCEPT, "application/json")
            .body(body.to_owned())
            .send()
            .map_err(|_| "could not reach T3 Code".to_owned())?;
        let status = response.status().as_u16();
        let body = response.json::<Value>().unwrap_or(Value::Null);
        Ok((status, body))
    }

    fn probe_ticket(&self, base_url: &str, token: &str) -> Result<(), ExchangeErrorKind> {
        let config = LiveConfig {
            base_url: base_url.to_owned(),
            token: token.to_owned(),
            ..LiveConfig::default()
        };
        super::transport::fetch_ticket(&config)
            .map(|_| ())
            .map_err(|error| match error.kind {
                ErrorKind::Auth | ErrorKind::Protocol => ExchangeErrorKind::Auth,
                ErrorKind::Network => ExchangeErrorKind::Network,
            })
    }
}

/// The form body for the exchange. Pure.
pub fn exchange_body(pairing_token: &str) -> String {
    form_encode(&[
        ("grant_type", GRANT_TYPE),
        ("subject_token", pairing_token),
        ("subject_token_type", BOOTSTRAP_TOKEN_TYPE),
        ("requested_token_type", ACCESS_TOKEN_TYPE),
        ("client_label", "t3-pet"),
        ("client_device_type", "desktop"),
        ("client_os", std::env::consts::OS),
    ])
}

/// `URLSearchParams` encoding: everything except the unreserved set, with a space as `+`.
fn form_encode(pairs: &[(&str, &str)]) -> String {
    let mut out = String::new();
    for (index, (key, value)) in pairs.iter().enumerate() {
        if index > 0 {
            out.push('&');
        }
        out.push_str(&form_part(key));
        out.push('=');
        out.push_str(&form_part(value));
    }
    out
}

fn form_part(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// The access token from an exchange reply, or `None`. Only a Bearer token is usable: a DPoP
/// token needs a proof key this client does not have. Pure.
pub fn read_access_token(body: &Value) -> Option<AccessToken> {
    let token = body.get("access_token").and_then(Value::as_str)?;
    let token = token.trim();
    if token.is_empty() {
        return None;
    }
    if let Some(kind) = body.get("token_type").and_then(Value::as_str)
        && !kind.eq_ignore_ascii_case("bearer")
    {
        return None;
    }
    Some(AccessToken {
        token: token.to_owned(),
        expires_in: body.get("expires_in").and_then(Value::as_f64),
    })
}

/// T3 Code's reason for refusing, as a short code such as `invalid_credential` (never the token):
/// the OAuth `error` field, or the `reason` / `_tag` T3's error schemas use. Only word characters,
/// `.`, `:`, `-` are kept.
pub fn refusal_reason(body: &Value) -> String {
    let raw = body
        .get("error")
        .or_else(|| body.get("reason"))
        .or_else(|| body.get("_tag"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-'))
        .take(60)
        .collect()
}

/// Exchange a pairing token. The error's kind separates "could not reach T3 Code"
/// ([`ExchangeErrorKind::Network`]) from "the credential was refused"
/// ([`ExchangeErrorKind::Auth`]).
pub fn exchange_pairing_token<E: Exchanger + ?Sized>(
    exchanger: &E,
    base_url: &str,
    pairing_token: &str,
) -> Result<AccessToken, ExchangeError> {
    let base = base_url.trim().trim_end_matches('/');
    let url = format!("{base}{EXCHANGE_PATH}");
    let (status, body) = exchanger
        .exchange(&url, &exchange_body(pairing_token))
        .map_err(|_| {
            ExchangeError::new(
                ExchangeErrorKind::Network,
                format!("could not reach T3 Code at {base}"),
            )
        })?;
    if (400..500).contains(&status) {
        let reason = refusal_reason(&body);
        let mut error = ExchangeError::new(
            ExchangeErrorKind::Auth,
            if reason.is_empty() {
                format!("T3 Code refused the pairing token ({status})")
            } else {
                format!("T3 Code refused the pairing token ({status}, {reason})")
            },
        );
        error.reason = reason;
        return Err(error);
    }
    if !(200..300).contains(&status) {
        return Err(ExchangeError::new(
            ExchangeErrorKind::Network,
            format!("T3 Code answered the exchange with {status}"),
        ));
    }
    read_access_token(&body).ok_or_else(|| {
        ExchangeError::new(
            ExchangeErrorKind::Auth,
            "T3 Code sent no usable access token",
        )
    })
}

/// What the reader pasted, turned into an access token. A pairing link is exchanged and, if T3 Code
/// refuses that, probed as an access token. A bare token is probed first (current T3 Code hands out
/// a bearer session token) and only then exchanged (older T3 Code hands out a pairing token).
pub fn to_access_token<E: Exchanger + ?Sized>(
    exchanger: &E,
    base_url: &str,
    value: &str,
    link: bool,
) -> Result<String, ExchangeError> {
    let unreachable = || {
        ExchangeError::new(
            ExchangeErrorKind::Network,
            format!("could not reach T3 Code at {base_url}"),
        )
    };
    if link {
        return match exchange_pairing_token(exchanger, base_url, value) {
            Ok(access) => Ok(access.token),
            Err(error) if error.kind == ExchangeErrorKind::Auth => {
                match exchanger.probe_ticket(base_url, value) {
                    Ok(()) => Ok(value.to_owned()),
                    Err(ExchangeErrorKind::Network) => Err(unreachable()),
                    Err(_) => Err(error),
                }
            }
            Err(error) => Err(error),
        };
    }
    match exchanger.probe_ticket(base_url, value) {
        Ok(()) => Ok(value.to_owned()),
        Err(ExchangeErrorKind::Network) => Err(unreachable()),
        Err(ExchangeErrorKind::Auth) => {
            exchange_pairing_token(exchanger, base_url, value).map(|access| access.token)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use serde_json::json;

    use super::*;

    /// What the fake server answers and what it was asked, so no test touches the network.
    #[derive(Default)]
    struct Fake {
        exchange: Mutex<Option<Result<(u16, Value), String>>>,
        probe: Mutex<Option<Result<(), ExchangeErrorKind>>>,
        bodies: Mutex<Vec<String>>,
        probed: Mutex<Vec<String>>,
    }

    impl Fake {
        fn ok(body: Value) -> Self {
            Self {
                exchange: Mutex::new(Some(Ok((200, body)))),
                ..Self::default()
            }
        }

        fn status(status: u16, body: Value) -> Self {
            Self {
                exchange: Mutex::new(Some(Ok((status, body)))),
                ..Self::default()
            }
        }

        fn probe(mut self, result: Result<(), ExchangeErrorKind>) -> Self {
            *self.probe.get_mut().unwrap() = Some(result);
            self
        }
    }

    impl Exchanger for Fake {
        fn exchange(&self, _url: &str, body: &str) -> Result<(u16, Value), String> {
            self.bodies.lock().unwrap().push(body.to_owned());
            self.exchange
                .lock()
                .unwrap()
                .take()
                .unwrap_or_else(|| Err("no answer".to_owned()))
        }

        fn probe_ticket(&self, _base_url: &str, token: &str) -> Result<(), ExchangeErrorKind> {
            self.probed.lock().unwrap().push(token.to_owned());
            self.probe
                .lock()
                .unwrap()
                .take()
                .unwrap_or(Err(ExchangeErrorKind::Auth))
        }
    }

    #[test]
    fn the_body_is_the_oauth_token_exchange_form() {
        let body = exchange_body("a token&more");
        assert!(
            body.contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Atoken-exchange")
        );
        assert!(body.contains("subject_token=a+token%26more"));
        assert!(body.contains(
            "subject_token_type=urn%3At3%3Aparams%3Aoauth%3Atoken-type%3Aenvironment-bootstrap"
        ));
        assert!(body.contains(
            "requested_token_type=urn%3Aietf%3Aparams%3Aoauth%3Atoken-type%3Aaccess_token"
        ));
        assert!(body.contains("client_label=t3-pet"));
        assert!(body.contains("client_device_type=desktop"));
    }

    #[test]
    fn only_a_bearer_access_token_is_read() {
        assert_eq!(
            read_access_token(
                &json!({ "access_token": " tok ", "token_type": "Bearer", "expires_in": 60 })
            ),
            Some(AccessToken {
                token: "tok".to_owned(),
                expires_in: Some(60.0)
            })
        );
        assert!(
            read_access_token(&json!({ "access_token": "tok", "token_type": "DPoP" })).is_none()
        );
        assert!(read_access_token(&json!({ "access_token": "   " })).is_none());
        assert!(read_access_token(&json!({ "nothing": true })).is_none());
        assert!(read_access_token(&Value::Null).is_none());
    }

    #[test]
    fn a_refusal_reason_is_a_short_code_and_never_the_token() {
        assert_eq!(
            refusal_reason(
                &json!({ "_tag": "EnvironmentAuthInvalidError", "reason": "missing_credential" })
            ),
            "missing_credential"
        );
        assert_eq!(
            refusal_reason(&json!({ "error": "invalid_credential<script>" })),
            "invalid_credentialscript"
        );
        assert_eq!(refusal_reason(&json!({})), "");
        assert_eq!(
            read_access_token(&json!({ "access_token": "secret" }))
                .unwrap()
                .token,
            "secret"
        );
    }

    #[test]
    fn a_successful_exchange_returns_the_access_token() {
        let fake = Fake::ok(json!({ "access_token": "access-1", "token_type": "bearer" }));
        let access = exchange_pairing_token(&fake, "http://127.0.0.1:3773/", "pair-1").unwrap();
        assert_eq!(access.token, "access-1");
        assert_eq!(fake.bodies.lock().unwrap().len(), 1);
        assert!(fake.bodies.lock().unwrap()[0].contains("subject_token=pair-1"));
    }

    #[test]
    fn a_refused_pairing_is_auth_and_an_unreachable_server_is_network() {
        let refused = Fake::status(401, json!({ "reason": "invalid_credential" }));
        let error =
            exchange_pairing_token(&refused, "http://127.0.0.1:3773", "secret-pair").unwrap_err();
        assert_eq!(error.kind, ExchangeErrorKind::Auth);
        assert_eq!(error.reason, "invalid_credential");
        assert!(error.message.contains("401"));
        assert!(!error.message.contains("secret"));

        let unreachable = Fake::default();
        let error = exchange_pairing_token(&unreachable, "http://127.0.0.1:3773", "secret-pair")
            .unwrap_err();
        assert_eq!(error.kind, ExchangeErrorKind::Network);
        assert!(error.message.contains("could not reach"));
        assert!(!error.message.contains("secret"));
    }

    #[test]
    fn a_bearer_token_is_probed_first_and_skips_the_exchange() {
        let fake = Fake::default().probe(Ok(()));
        assert_eq!(
            to_access_token(&fake, "http://127.0.0.1:3773", "session-1", false).unwrap(),
            "session-1"
        );
        assert_eq!(fake.probed.lock().unwrap().as_slice(), ["session-1"]);
        assert!(
            fake.bodies.lock().unwrap().is_empty(),
            "a bearer token needs no exchange attempt"
        );
    }

    #[test]
    fn a_bare_token_is_still_exchanged_when_an_older_server_refuses_the_probe() {
        let fake = Fake::ok(json!({ "access_token": "access-1", "token_type": "bearer" }))
            .probe(Err(ExchangeErrorKind::Auth));
        assert_eq!(
            to_access_token(&fake, "http://127.0.0.1:3773", "pair-1", false).unwrap(),
            "access-1"
        );
        assert_eq!(fake.bodies.lock().unwrap().len(), 1);
        assert!(fake.bodies.lock().unwrap()[0].contains("subject_token=pair-1"));
    }

    #[test]
    fn a_pairing_link_is_exchanged_before_any_probe() {
        let fake = Fake::ok(json!({ "access_token": "access-1", "token_type": "bearer" }));
        assert_eq!(
            to_access_token(&fake, "http://127.0.0.1:3773", "pair-1", true).unwrap(),
            "access-1"
        );
        assert_eq!(fake.bodies.lock().unwrap().len(), 1);
        assert!(fake.probed.lock().unwrap().is_empty());
    }

    #[test]
    fn a_probe_network_failure_is_reported_as_network_and_a_refused_probe_as_auth() {
        let network = Fake::status(401, json!({ "error": "invalid_credential" }))
            .probe(Err(ExchangeErrorKind::Network));
        let error = to_access_token(&network, "http://127.0.0.1:3773", "x", false).unwrap_err();
        assert_eq!(error.kind, ExchangeErrorKind::Network);

        let auth = Fake::status(401, json!({ "error": "invalid_credential" }))
            .probe(Err(ExchangeErrorKind::Auth));
        let error = to_access_token(&auth, "http://127.0.0.1:3773", "x", false).unwrap_err();
        assert_eq!(error.kind, ExchangeErrorKind::Auth);
        assert_eq!(error.reason, "invalid_credential");
    }

    #[test]
    fn a_server_error_is_network_not_auth() {
        let fake = Fake::status(503, json!({ "error": "busy" }));
        let error = exchange_pairing_token(&fake, "http://127.0.0.1:3773", "pair").unwrap_err();
        assert_eq!(error.kind, ExchangeErrorKind::Network);
        assert!(error.message.contains("503"));
    }
}
