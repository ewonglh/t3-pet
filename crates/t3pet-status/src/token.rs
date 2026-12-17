//! The pairing token for the live source, encrypted on disk.
//!
//! The token is saved as `<app data>/t3-token.bin`, beside `settings.json`, never in it and never
//! under `~/.t3`. The file holds ciphertext from the platform's DPAPI, entered through the
//! [`Cipher`] trait so the file logic is testable without the real cipher.
//!
//! A token is never logged. An unreadable file is treated as no token without changing its bytes:
//! another account or reader format must not erase a pairing during migration. An explicit unpair
//! or saving an empty token removes the file.

use std::fs;
use std::path::{Path, PathBuf};

/// The token file's name beside `settings.json`.
pub const TOKEN_FILE: &str = "t3-token.bin";
/// The largest token file read; anything larger is corrupt, not a token.
pub const MAX_BYTES: usize = 4096;

pub use t3pet_core::Cipher;

/// `<dir>/t3-token.bin`.
pub fn token_file(dir: impl AsRef<Path>) -> PathBuf {
    dir.as_ref().join(TOKEN_FILE)
}

/// The saved token, read and written through a [`Cipher`].
pub struct TokenStore<C: Cipher> {
    file: PathBuf,
    cipher: C,
}

impl<C: Cipher> TokenStore<C> {
    pub fn new(file: impl Into<PathBuf>, cipher: C) -> Self {
        Self {
            file: file.into(),
            cipher,
        }
    }

    /// A store beside `settings.json` in the app's data folder.
    pub fn in_dir(dir: impl AsRef<Path>, cipher: C) -> Self {
        Self::new(token_file(dir), cipher)
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    /// The saved token, or `""`. Failed reads leave the saved ciphertext unchanged.
    pub fn read(&self) -> String {
        let Ok(metadata) = fs::metadata(&self.file) else {
            return String::new();
        };
        if metadata.len() > MAX_BYTES as u64 {
            return String::new();
        }
        let Ok(sealed) = fs::read(&self.file) else {
            return String::new();
        };
        if sealed.len() > MAX_BYTES {
            return String::new();
        }
        let Ok(plain) = self.cipher.decrypt(&sealed) else {
            return String::new();
        };
        let Ok(text) = String::from_utf8(plain) else {
            return String::new();
        };
        text.trim().to_owned()
    }

    /// Saves a token. An empty token removes the file. Returns false when it could not be saved,
    /// which the settings window shows as a failure rather than pretending it worked.
    pub fn write(&self, token: &str) -> bool {
        let text = token.trim();
        if text.is_empty() {
            return self.remove();
        }
        let Ok(sealed) = self.cipher.encrypt(text.as_bytes()) else {
            return false;
        };
        if sealed.len() > MAX_BYTES {
            return false;
        }
        let mut tmp = self.file.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        if fs::write(&tmp, &sealed).is_err() {
            return false;
        }
        if fs::rename(&tmp, &self.file).is_err() {
            let _ = fs::remove_file(&tmp);
            return false;
        }
        true
    }

    /// Removes the saved token; true when no file is left.
    ///
    /// The cipher first forgets whatever it keeps outside the file (the macOS Keychain item).
    /// When that fails the file is left in place and this returns false, so the user can retry.
    pub fn remove(&self) -> bool {
        if self.cipher.forget().is_err() {
            return false;
        }
        match fs::remove_file(&self.file) {
            Ok(()) => true,
            Err(error) => error.kind() == std::io::ErrorKind::NotFound,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;

    /// A stand-in for DPAPI: reversible, and detectable if the file is not what was written.
    struct Flip;

    impl Cipher for Flip {
        fn encrypt(&self, plain: &[u8]) -> Result<Vec<u8>, String> {
            Ok(plain.iter().rev().map(|byte| byte ^ 0x5A).collect())
        }

        fn decrypt(&self, sealed: &[u8]) -> Result<Vec<u8>, String> {
            Ok(sealed.iter().rev().map(|byte| byte ^ 0x5A).collect())
        }
    }

    struct Broken;

    impl Cipher for Broken {
        fn encrypt(&self, _plain: &[u8]) -> Result<Vec<u8>, String> {
            Err("no encryption".to_owned())
        }

        fn decrypt(&self, _sealed: &[u8]) -> Result<Vec<u8>, String> {
            Err("not mine".to_owned())
        }
    }

    /// Shared record of what a [`Forgetful`] cipher was asked to forget, and whether it could.
    #[derive(Default)]
    struct ForgetState {
        fails: Cell<bool>,
        calls: Cell<u32>,
    }

    /// A stand-in for the macOS Keychain cipher: the file holds a sealed value, and the cipher
    /// also keeps state that `forget` must remove.
    #[derive(Clone)]
    struct Forgetful(Rc<ForgetState>);

    impl Cipher for Forgetful {
        fn encrypt(&self, plain: &[u8]) -> Result<Vec<u8>, String> {
            Flip.encrypt(plain)
        }

        fn decrypt(&self, sealed: &[u8]) -> Result<Vec<u8>, String> {
            Flip.decrypt(sealed)
        }

        fn forget(&self) -> Result<(), String> {
            self.0.calls.set(self.0.calls.get() + 1);
            if self.0.fails.get() {
                Err("the Keychain item could not be removed".to_owned())
            } else {
                Ok(())
            }
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("t3pet-token-{name}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_token_lives_beside_settings_json_and_nowhere_else() {
        let path = token_file(Path::new("C:/data/t3-pet"));
        assert_eq!(path.file_name().and_then(|n| n.to_str()), Some(TOKEN_FILE));
        assert_eq!(path.parent(), Some(Path::new("C:/data/t3-pet")));
        assert_eq!(TOKEN_FILE, "t3-token.bin");
    }

    #[test]
    fn a_token_round_trips_and_is_trimmed() {
        let dir = temp_dir("roundtrip");
        let store = TokenStore::in_dir(&dir, Flip);
        assert_eq!(store.read(), "");
        assert!(store.write("  a-secret-token\n"));
        assert_eq!(store.read(), "a-secret-token");
        let raw = fs::read(store.file()).unwrap();
        assert_ne!(raw, b"a-secret-token", "the file is ciphertext");
        assert!(
            !dir.join("t3-token.bin.tmp").exists(),
            "the temp file is gone"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn an_empty_token_removes_the_file() {
        let dir = temp_dir("empty");
        let store = TokenStore::in_dir(&dir, Flip);
        assert!(store.write("a-token"));
        assert!(store.file().is_file());
        assert!(store.write("   "));
        assert!(!store.file().exists());
        assert_eq!(store.read(), "");
        assert!(store.remove(), "removing a missing file is not a failure");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn an_unreadable_file_is_no_token_and_is_preserved() {
        let dir = temp_dir("corrupt");
        let store = TokenStore::in_dir(&dir, Broken);
        fs::write(store.file(), b"something else").unwrap();
        assert_eq!(store.read(), "");
        assert_eq!(fs::read(store.file()).unwrap(), b"something else");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_over_the_maximum_is_no_token_and_is_preserved() {
        let dir = temp_dir("large");
        let store = TokenStore::in_dir(&dir, Flip);
        fs::write(store.file(), vec![0u8; MAX_BYTES + 1]).unwrap();
        assert_eq!(store.read(), "");
        assert_eq!(fs::read(store.file()).unwrap(), vec![0u8; MAX_BYTES + 1]);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn invalid_utf8_after_decryption_is_no_token_and_is_preserved() {
        let dir = temp_dir("utf8");
        struct Garbage;
        impl Cipher for Garbage {
            fn encrypt(&self, plain: &[u8]) -> Result<Vec<u8>, String> {
                Ok(plain.to_vec())
            }
            fn decrypt(&self, _sealed: &[u8]) -> Result<Vec<u8>, String> {
                Ok(vec![0xFF, 0xFE])
            }
        }
        let store = TokenStore::in_dir(&dir, Garbage);
        fs::write(store.file(), b"x").unwrap();
        assert_eq!(store.read(), "");
        assert_eq!(fs::read(store.file()).unwrap(), b"x");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_different_reader_keeps_the_original_pairing_usable() {
        let dir = temp_dir("reader-migration");
        let original = TokenStore::in_dir(&dir, Flip);
        assert!(original.write("kept"));
        let saved = fs::read(original.file()).unwrap();

        let incompatible = TokenStore::in_dir(&dir, Broken);
        assert_eq!(incompatible.read(), "");
        assert_eq!(fs::read(original.file()).unwrap(), saved);
        assert_eq!(original.read(), "kept");
        assert!(incompatible.remove());
        assert!(!original.file().exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_write_that_cannot_be_encrypted_fails_and_keeps_the_old_token() {
        let dir = temp_dir("broken");
        let good = TokenStore::in_dir(&dir, Flip);
        assert!(good.write("kept"));
        let broken = TokenStore::in_dir(&dir, Broken);
        assert!(!broken.write("new"));
        assert_eq!(good.read(), "kept");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn removing_a_token_forgets_the_cipher_and_deletes_the_file() {
        let dir = temp_dir("forget");
        let state = Rc::new(ForgetState::default());
        let store = TokenStore::in_dir(&dir, Forgetful(Rc::clone(&state)));
        assert!(store.write("a-token"));
        assert!(store.remove());
        assert_eq!(state.calls.get(), 1, "removal asks the cipher to forget");
        assert!(!store.file().exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_cipher_that_cannot_forget_keeps_the_file_for_a_retry() {
        let dir = temp_dir("forget-fails");
        let state = Rc::new(ForgetState::default());
        state.fails.set(true);
        let store = TokenStore::in_dir(&dir, Forgetful(Rc::clone(&state)));
        assert!(store.write("a-token"));
        assert!(!store.remove(), "a failed forget is reported as a failure");
        assert_eq!(state.calls.get(), 1);
        assert!(
            store.file().is_file(),
            "the file stays until the cipher has forgotten the secret"
        );
        assert_eq!(store.read(), "a-token");
        state.fails.set(false);
        assert!(
            store.remove(),
            "a retry succeeds once the cipher can forget"
        );
        assert!(!store.file().exists());
        let _ = fs::remove_dir_all(dir);
    }
}
