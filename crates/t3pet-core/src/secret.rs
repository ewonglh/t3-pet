//! Reversible encryption for a saved secret, through whatever the platform provides.
//!
//! The live source's pairing token is the only secret the app keeps, and it is stored as
//! ciphertext (DPAPI on Windows). The platform crate implements [`Cipher`]; the status crate's
//! token store takes one, so its file logic can be tested with a stand-in.

/// Encrypts and decrypts a saved secret. The encryption is tied to the machine and account; a
/// blob from another account is an error, not a wrong token.
pub trait Cipher {
    fn encrypt(&self, plain: &[u8]) -> Result<Vec<u8>, String>;
    fn decrypt(&self, sealed: &[u8]) -> Result<Vec<u8>, String>;
}
