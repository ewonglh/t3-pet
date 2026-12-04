//! Builds the link that opens one thread in the T3 Code desktop app:
//!
//! ```text
//! t3code://threads/<environmentId>/<threadId>      (t3code-dev:// for dev builds)
//! ```
//!
//! Never an `https://` link: those open a browser landing page instead of the app. This module
//! knows nothing about T3's storage; callers pass the ids in.

/// The only schemes a thread link may use.
pub const SCHEMES: [&str; 2] = ["t3code", "t3code-dev"];

/// Longest id accepted, in characters.
pub const MAX_ID_CHARS: usize = 256;

/// An id is opaque, but empty, huge or control-character values are refused.
pub fn is_usable_id(value: &str) -> bool {
    !value.is_empty()
        && value.chars().count() <= MAX_ID_CHARS
        && !value.chars().any(|c| c <= '\u{1f}' || c == '\u{7f}')
}

/// `t3code://threads/<environment>/<thread>`, both ids percent-encoded, or `None` for an unknown
/// scheme or an unusable id.
pub fn build_thread_link(scheme: &str, environment_id: &str, thread_id: &str) -> Option<String> {
    if !SCHEMES.contains(&scheme) || !is_usable_id(environment_id) || !is_usable_id(thread_id) {
        return None;
    }
    Some(format!(
        "{scheme}://threads/{}/{}",
        percent_encode(environment_id),
        percent_encode(thread_id)
    ))
}

/// RFC 3986 percent-encoding, as JavaScript's `encodeURIComponent` does it: the unreserved set
/// plus `! ' ( ) *` stays as it is, everything else becomes `%XX` in upper-case hex.
pub fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        let keep = byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            );
        if keep {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push_str(&format!("{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_a_t3code_link() {
        assert_eq!(
            build_thread_link("t3code", "env-1", "thread-2").as_deref(),
            Some("t3code://threads/env-1/thread-2")
        );
    }

    #[test]
    fn uses_the_dev_scheme_when_asked() {
        assert_eq!(
            build_thread_link("t3code-dev", "e", "t").as_deref(),
            Some("t3code-dev://threads/e/t")
        );
    }

    #[test]
    fn percent_encodes_both_ids() {
        assert_eq!(
            build_thread_link("t3code", "a b", "x/y?z#1").as_deref(),
            Some("t3code://threads/a%20b/x%2Fy%3Fz%231")
        );
        assert_eq!(percent_encode("-_.!~*'()"), "-_.!~*'()");
        assert_eq!(percent_encode("a+b"), "a%2Bb");
    }

    #[test]
    fn refuses_unknown_schemes() {
        assert_eq!(build_thread_link("https", "e", "t"), None);
        assert_eq!(build_thread_link("file", "e", "t"), None);
    }

    #[test]
    fn refuses_missing_empty_oversized_or_control_ids() {
        assert_eq!(build_thread_link("t3code", "", "t"), None);
        assert_eq!(build_thread_link("t3code", "e", ""), None);
        assert_eq!(build_thread_link("t3code", "e", &"x".repeat(257)), None);
        assert_eq!(build_thread_link("t3code", "e", "a\nb"), None);
        assert_eq!(build_thread_link("t3code", "e", "a\u{7f}b"), None);
        assert!(is_usable_id(&"x".repeat(256)));
    }
}
