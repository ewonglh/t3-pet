//! What the reader pastes, and what the encrypted file holds.
//!
//! A pairing link is a URL with `token=` in its query or fragment, or a `/pair` link. A bare token
//! is what `t3 auth session issue --token-only` prints: a bearer session token, which current T3
//! Code accepts directly. Older T3 Code instead prints a pairing token or link, which is exchanged
//! once for an access token. The server a link names is kept with the token, because a link from T3
//! Code names the server that minted it, which need not be the default local port.
//!
//! The stored value is the Electron app's packed JSON `{ token, server }`; an older file holds the
//! bare token, which reads as a token for the default server. The token is never logged, never
//! written to `settings.json`, and never given to the UI.

use std::path::Path;

use t3pet_core::Cipher;

use crate::live::{ExchangeErrorKind, Exchanger, to_access_token};
use crate::token::TokenStore;

/// The encrypted pairing: the access token and the T3 Code server it belongs to.
#[derive(Clone, PartialEq, Eq)]
pub struct Pairing {
    pub token: String,
    pub server: String,
}

impl std::fmt::Debug for Pairing {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Pairing")
            .field("token", &"***")
            .field("server", &self.server)
            .finish()
    }
}

impl Pairing {
    pub fn new(token: impl Into<String>, server: impl Into<String>) -> Self {
        Self {
            token: token.into(),
            server: server.into(),
        }
    }
}

/// A pairing attempt that did not produce a token, as a message for the settings pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairingError {
    pub message: String,
    pub kind: Option<ExchangeErrorKind>,
}

impl PairingError {
    pub fn input(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            kind: None,
        }
    }

    pub fn save() -> Self {
        Self::input("Could not save the token securely on this computer.")
    }
}

impl std::fmt::Display for PairingError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

/// The token in what the reader pasted: a bare token, or a link with `token=` in the query or the
/// fragment. An empty string when the link carries nothing usable.
pub fn token_from_input(raw: &str) -> String {
    let text = raw.trim();
    let bytes = text.as_bytes();
    let mut at = None;
    for index in 0..bytes.len() {
        if matches!(bytes[index], b'?' | b'#') && bytes[index + 1..].starts_with(b"token=") {
            at = Some(index + 7);
            break;
        }
    }
    let Some(start) = at else {
        return text.to_owned();
    };
    let end = text[start..]
        .find(|c: char| matches!(c, '&' | '#' | '?') || c.is_whitespace())
        .map_or(text.len(), |offset| start + offset);
    percent_decode(&text[start..end]).trim().to_owned()
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) = (hex(bytes[index + 1]), hex(bytes[index + 2]))
        {
            out.push(high << 4 | low);
            index += 3;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// True when what was pasted is a pairing link (`/pair` or a value carrying `token=`), not a bare
/// bearer session token.
pub fn is_pairing_link(raw: &str) -> bool {
    let text = raw.trim();
    text.contains("token=") || text.contains("/pair")
}

/// The `http(s)` origin a pasted pairing link points at, or an empty string for a bare token or a
/// `t3code://` link.
pub fn server_from_input(raw: &str) -> String {
    let text = raw.trim();
    let (scheme, rest) = text.split_once("://").unwrap_or_default();
    if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
        return String::new();
    }
    let authority = rest.find(['/', '?', '#']).map_or(rest, |end| &rest[..end]);
    if authority.is_empty() {
        return String::new();
    }
    format!("{}://{authority}", scheme.to_ascii_lowercase())
}

/// The refusal shown when a server is neither on this computer nor reachable over https.
const NOT_LOCAL: &str = "This server is not on this computer and does not use https.";

/// Accept any `https:` server, and `http:` only for a loopback host. Everything else is refused,
/// so a pairing cannot point the app at a plain-http server somewhere else on the network.
pub fn check_server(server: &str) -> Result<(), PairingError> {
    let text = server.trim();
    let (scheme, rest) = text.split_once("://").unwrap_or_default();
    match scheme.to_ascii_lowercase().as_str() {
        "https" => Ok(()),
        "http" => {
            let authority = rest.find(['/', '?', '#']).map_or(rest, |end| &rest[..end]);
            if is_loopback_authority(authority) {
                Ok(())
            } else {
                Err(PairingError::input(NOT_LOCAL))
            }
        }
        _ => Err(PairingError::input(NOT_LOCAL)),
    }
}

/// True for `localhost`, `127.0.0.1`, `[::1]` and any other literal loopback IP, with or without a
/// port or user info. A name other than `localhost` is not resolved.
fn is_loopback_authority(authority: &str) -> bool {
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let host = match host.strip_prefix('[') {
        Some(rest) => rest.split_once(']').map_or(rest, |(inside, _)| inside),
        None => host.split(':').next().unwrap_or(host),
    };
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.parse::<std::net::IpAddr>()
        .is_ok_and(|ip| ip.is_loopback())
}

/// What the encrypted file holds: the Electron-compatible packed JSON `{ token, server }`.
pub fn pack_pairing(token: &str, server: &str) -> String {
    serde_json::json!({ "token": token, "server": server }).to_string()
}

/// A packed pairing, an older bare token, or nothing. `fallback_server` is the configured T3 Code
/// server, used when the file does not name one.
pub fn unpack_pairing(text: &str, fallback_server: &str) -> Pairing {
    if text.is_empty() {
        return Pairing::new("", fallback_server);
    }
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(text)
        && let Some(token) = value.get("token").and_then(serde_json::Value::as_str)
    {
        let server = value
            .get("server")
            .and_then(serde_json::Value::as_str)
            .filter(|server| !server.is_empty())
            .unwrap_or(fallback_server);
        return Pairing::new(token, server);
    }
    Pairing::new(text, fallback_server)
}

/// The message the settings pane shows when pairing fails. Never contains the token.
pub fn pair_error(kind: ExchangeErrorKind) -> String {
    match kind {
        ExchangeErrorKind::Network => "Could not reach T3 Code. Make sure it runs.".to_owned(),
        ExchangeErrorKind::Auth => {
            "T3 Code refused this token. Issue a new bearer session token and paste it.".to_owned()
        }
    }
}

/// Exchange what the reader pasted, with input validation before any network call.
pub fn pair_with<E: Exchanger + ?Sized>(
    exchanger: &E,
    base_url: &str,
    raw: &str,
) -> Result<Pairing, PairingError> {
    let value = token_from_input(raw);
    if value.is_empty() {
        return Err(PairingError::input("Enter a token."));
    }
    if value.chars().count() > 4000 || value.chars().any(char::is_whitespace) {
        return Err(PairingError::input("That does not look like a token."));
    }
    let server = server_from_input(raw);
    let target = if server.is_empty() {
        base_url.trim().trim_end_matches('/').to_owned()
    } else {
        server
    };
    check_server(&target)?;
    to_access_token(exchanger, &target, &value, is_pairing_link(raw))
        .map(|token| Pairing::new(token, target))
        .map_err(|error| PairingError {
            message: pair_error(error.kind),
            kind: Some(error.kind),
        })
}

/// The encrypted pairing beside `settings.json`.
pub struct PairingStore<C: Cipher> {
    store: TokenStore<C>,
    base_url: String,
}

impl<C: Cipher> PairingStore<C> {
    pub fn new(store: TokenStore<C>, base_url: impl Into<String>) -> Self {
        Self {
            store,
            base_url: base_url.into(),
        }
    }

    pub fn in_dir(dir: impl AsRef<Path>, cipher: C, base_url: impl Into<String>) -> Self {
        Self::new(TokenStore::in_dir(dir, cipher), base_url)
    }

    /// The saved pairing, unless it is empty or names a server that is neither on this computer
    /// nor https: such a pairing is not used.
    pub fn load(&self) -> Option<Pairing> {
        let text = self.store.read();
        let pairing = unpack_pairing(&text, &self.base_url);
        let usable = !pairing.token.is_empty() && check_server(&pairing.server).is_ok();
        usable.then_some(pairing)
    }

    pub fn save(&self, pairing: &Pairing) -> bool {
        self.store
            .write(&pack_pairing(&pairing.token, &pairing.server))
    }

    pub fn remove(&self) -> bool {
        self.store.remove()
    }
}

impl<C: Cipher> PairingStore<C> {
    pub fn default_server(&self) -> &str {
        &self.base_url
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use serde_json::Value;

    use super::*;

    /// A fake exchange that records what was asked and answers with one token or a refusal.
    struct Fake {
        answer: Result<(u16, Value), String>,
        probe: Result<(), ExchangeErrorKind>,
        asked: Mutex<Vec<String>>,
    }

    impl Fake {
        fn access() -> Self {
            Self {
                answer: Ok((200, serde_json::json!({ "access_token": "access-1" }))),
                probe: Err(ExchangeErrorKind::Auth),
                asked: Mutex::new(Vec::new()),
            }
        }

        fn refused() -> Self {
            Self {
                answer: Ok((401, serde_json::json!({ "error": "invalid_credential" }))),
                probe: Err(ExchangeErrorKind::Auth),
                asked: Mutex::new(Vec::new()),
            }
        }
    }

    impl Exchanger for Fake {
        fn exchange(&self, url: &str, _body: &str) -> Result<(u16, Value), String> {
            self.asked.lock().unwrap().push(url.to_owned());
            self.answer.clone()
        }

        fn probe_ticket(&self, _base_url: &str, _token: &str) -> Result<(), ExchangeErrorKind> {
            self.probe
        }
    }

    #[test]
    fn a_bare_token_is_taken_as_is_and_a_link_gives_its_token_and_server() {
        assert_eq!(token_from_input("  bare-token \n"), "bare-token");
        assert_eq!(
            token_from_input("http://host:3773/pair#token=abc%2Fdef"),
            "abc/def"
        );
        assert_eq!(
            token_from_input("https://host:9000/pair?token=a&language=en"),
            "a"
        );
        assert_eq!(token_from_input("t3code://threads/x#token=a%26b"), "a&b");
        assert_eq!(
            token_from_input("http://host/pair#nothing"),
            "http://host/pair#nothing"
        );
        assert_eq!(
            server_from_input("http://127.0.0.1:3773/pair#token=a"),
            "http://127.0.0.1:3773"
        );
        assert_eq!(
            server_from_input("HTTPS://Host.Test:9/x"),
            "https://Host.Test:9"
        );
        assert_eq!(server_from_input("t3code://threads/x"), "");
        assert_eq!(server_from_input("bare-token"), "");
        assert_eq!(server_from_input("http://"), "");
    }

    #[test]
    fn only_a_pair_link_or_a_token_parameter_counts_as_a_link() {
        assert!(is_pairing_link("http://host:3773/pair#token=abc"));
        assert!(is_pairing_link("https://host/pair"));
        assert!(is_pairing_link("t3code://threads/x#token=a"));
        assert!(!is_pairing_link("  bare-token \n"));
        assert!(!is_pairing_link("session.token.with.dots"));
    }

    #[test]
    fn https_is_accepted_for_any_host_and_http_is_accepted_for_loopback() {
        assert!(check_server("https://example.com").is_ok());
        assert!(check_server("https://192.168.1.5:3773").is_ok());
        assert!(check_server("https://127.0.0.1:3773").is_ok());
        assert!(check_server("http://127.0.0.1:3773").is_ok());
        assert!(check_server("http://[::1]:3773").is_ok());
        assert!(check_server("http://localhost:3773").is_ok());
        assert!(check_server("HTTPS://Host.Test:9").is_ok());
    }

    #[test]
    fn a_plain_http_server_somewhere_else_is_refused() {
        assert_eq!(
            check_server("http://192.168.1.5:3773").unwrap_err().message,
            "This server is not on this computer and does not use https."
        );
        assert_eq!(
            check_server("http://example.com").unwrap_err().message,
            "This server is not on this computer and does not use https."
        );
        assert_eq!(
            check_server("not a url").unwrap_err().message,
            "This server is not on this computer and does not use https."
        );
    }

    #[test]
    fn a_pasted_link_to_a_plain_http_server_somewhere_else_is_refused_before_any_call() {
        let fake = Fake::access();
        let error = pair_with(
            &fake,
            "http://127.0.0.1:3773",
            "http://192.168.1.5:3773/pair#token=p1",
        )
        .unwrap_err();
        assert_eq!(
            error.message,
            "This server is not on this computer and does not use https."
        );
        assert!(fake.asked.lock().unwrap().is_empty());
        let error = pair_with(&fake, "http://10.0.0.2:3773", "access-3").unwrap_err();
        assert_eq!(
            error.message,
            "This server is not on this computer and does not use https."
        );
        assert!(fake.asked.lock().unwrap().is_empty());
    }

    #[test]
    fn the_stored_value_round_trips_and_an_older_bare_token_still_reads() {
        let packed = pack_pairing("tok", "https://host:3773");
        assert_eq!(
            unpack_pairing(&packed, "http://default"),
            Pairing::new("tok", "https://host:3773")
        );
        assert_eq!(
            unpack_pairing("bare", "http://default"),
            Pairing::new("bare", "http://default")
        );
        assert_eq!(
            unpack_pairing("{\"token\":\"tok\"}", "http://default"),
            Pairing::new("tok", "http://default")
        );
        assert_eq!(
            unpack_pairing("", "http://default"),
            Pairing::new("", "http://default")
        );
    }

    #[test]
    fn a_pairing_link_exchanges_and_keeps_the_server_it_names() {
        let fake = Fake::access();
        let pairing = pair_with(
            &fake,
            "http://127.0.0.1:3773",
            "https://host:9000/pair#token=p1",
        )
        .unwrap();
        assert_eq!(pairing, Pairing::new("access-1", "https://host:9000"));
        assert_eq!(
            fake.asked.lock().unwrap().as_slice(),
            ["https://host:9000/oauth/token"]
        );
    }

    #[test]
    fn a_bare_token_uses_the_configured_server_and_a_refusal_is_a_message_without_the_token() {
        let fake = Fake::refused();
        let error = pair_with(&fake, "http://127.0.0.1:3773", "secret-pair").unwrap_err();
        assert!(error.message.contains("refused"));
        assert!(!error.message.contains("secret"));
        assert_eq!(error.kind, Some(ExchangeErrorKind::Auth));
        assert_eq!(
            fake.asked.lock().unwrap().as_slice(),
            ["http://127.0.0.1:3773/oauth/token"]
        );
        assert!(pair_with(&fake, "http://127.0.0.1:3773", "   ").is_err());
        assert!(pair_with(&fake, "http://127.0.0.1:3773", "has space").is_err());
    }

    #[test]
    fn a_bearer_token_is_kept_without_trying_the_exchange() {
        let fake = Fake {
            answer: Ok((401, serde_json::json!({ "error": "invalid_credential" }))),
            probe: Ok(()),
            asked: Mutex::new(Vec::new()),
        };
        let pairing = pair_with(&fake, "http://127.0.0.1:3773", "access-2").unwrap();
        assert_eq!(pairing.token, "access-2");
        assert!(
            fake.asked.lock().unwrap().is_empty(),
            "a current bearer token never reaches the gone exchange grant"
        );
    }

    /// A stand-in cipher: reversible and not the plaintext on disk.
    struct Flip;

    impl Cipher for Flip {
        fn encrypt(&self, plain: &[u8]) -> Result<Vec<u8>, String> {
            Ok(plain.iter().rev().map(|byte| byte ^ 0x5A).collect())
        }

        fn decrypt(&self, sealed: &[u8]) -> Result<Vec<u8>, String> {
            Ok(sealed.iter().rev().map(|byte| byte ^ 0x5A).collect())
        }
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "t3pet-pairing-{name}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_store_keeps_the_pairing_encrypted_and_an_unpair_removes_it() {
        let dir = temp_dir("store");
        let store = PairingStore::in_dir(&dir, Flip, "http://127.0.0.1:3773");
        assert_eq!(store.load(), None);
        assert!(store.save(&Pairing::new("access-1", "https://host:9000")));
        assert_eq!(
            store.load(),
            Some(Pairing::new("access-1", "https://host:9000"))
        );
        let raw = std::fs::read(crate::token::token_file(&dir)).unwrap();
        assert!(!raw.windows(8).any(|window| window == b"access-1"));
        assert!(store.remove());
        assert_eq!(store.load(), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_saved_pairing_on_a_plain_http_server_somewhere_else_is_not_used() {
        let dir = temp_dir("refused");
        let store = PairingStore::in_dir(&dir, Flip, "http://127.0.0.1:3773");
        assert!(store.save(&Pairing::new("access-1", "http://192.168.1.5:3773")));
        assert_eq!(store.load(), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_debug_output_never_shows_the_token() {
        let pairing = Pairing::new("secret-token-123", "https://host:9000");
        let text = format!("{pairing:?}");
        assert!(text.contains("Pairing"));
        assert!(text.contains("***"));
        assert!(text.contains("https://host:9000"));
        assert!(!text.contains("secret-token-123"));
    }
}
