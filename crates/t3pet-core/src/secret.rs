//! Reversible encryption for a saved secret, through whatever the platform provides.
//!
//! The live source's pairing token is the only secret the app keeps, and it is stored through
//! the platform's secure store (DPAPI on Windows, the login Keychain on macOS). The platform
//! crate implements [`Cipher`]; the status crate's token store takes one, so its file logic can
//! be tested with a stand-in.

/// Encrypts and decrypts a saved secret. The encryption is tied to the machine and account; a
/// blob from another account is an error, not a wrong token.
pub trait Cipher {
    fn encrypt(&self, plain: &[u8]) -> Result<Vec<u8>, String>;
    fn decrypt(&self, sealed: &[u8]) -> Result<Vec<u8>, String>;

    /// Discards whatever the cipher keeps outside the sealed bytes for this secret.
    ///
    /// A cipher that keeps the secret inside the sealed bytes has nothing to discard and keeps
    /// the default. The macOS Keychain cipher removes its item here; an error tells the token
    /// store to keep the file so the user can retry.
    fn forget(&self) -> Result<(), String> {
        Ok(())
    }
}
