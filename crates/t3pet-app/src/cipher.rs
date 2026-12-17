//! The platform's pairing-token cipher: DPAPI on Windows, the login Keychain on macOS, and the
//! Secret Service over D-Bus on Linux (through Rune's credentials API). Linux keeps the token
//! in the Secret Service and writes only a marker to `t3-token.bin`; the other platforms keep
//! the existing `t3pet_platform::DpapiCipher`.

#[cfg(not(target_os = "linux"))]
pub fn pairing_cipher() -> t3pet_platform::DpapiCipher {
    t3pet_platform::DpapiCipher
}

#[cfg(target_os = "linux")]
mod linux {
    use rune::credentials::Credentials;
    use t3pet_core::Cipher;

    /// The Secret Service service and account naming this app's pairing token.
    const SERVICE: &str = "dev.t3.pet";
    const ACCOUNT: &str = "pairing-token";
    /// What `protect` writes to `t3-token.bin`; the token itself lives in the Secret Service.
    const MARKER: &[u8] = b"t3pet-secret-service-v1";

    /// The token store cipher on Linux. `Clone` is cheap: Rune's store handle is cloneable.
    #[derive(Clone)]
    pub struct PairingCipher {
        store: Credentials,
    }

    impl PairingCipher {
        fn system() -> Self {
            Self {
                store: Credentials::system(),
            }
        }

        #[cfg(test)]
        fn with_store(store: Credentials) -> Self {
            Self { store }
        }
    }

    pub fn pairing_cipher() -> PairingCipher {
        PairingCipher::system()
    }

    impl Cipher for PairingCipher {
        fn encrypt(&self, plain: &[u8]) -> Result<Vec<u8>, String> {
            self.store.write(SERVICE, ACCOUNT, plain).map_err(|error| {
                format!("could not save the pairing token in the Secret Service: {error}")
            })?;
            Ok(MARKER.to_vec())
        }

        fn decrypt(&self, sealed: &[u8]) -> Result<Vec<u8>, String> {
            if sealed != MARKER {
                return Err("the saved token file is not a Linux Secret Service marker".to_owned());
            }
            match self.store.read(SERVICE).map_err(|error| {
                format!("could not read the pairing token from the Secret Service: {error}")
            })? {
                Some(credential) => Ok(credential.secret().to_vec()),
                None => Err("no pairing token is stored in the Secret Service".to_owned()),
            }
        }

        fn forget(&self) -> Result<(), String> {
            self.store.delete(SERVICE).map_err(|error| {
                format!("could not remove the pairing token from the Secret Service: {error}")
            })
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_memory_store_round_trips_replaces_and_forgets() {
            let cipher = PairingCipher::with_store(Credentials::memory());
            let sealed = cipher.encrypt(b"a-token").expect("writing to memory");
            assert_eq!(sealed, MARKER);
            assert_eq!(cipher.decrypt(&sealed).unwrap(), b"a-token");

            // A foreign file is rejected without touching the stored credential.
            assert!(cipher.decrypt(b"not our marker").is_err());
            assert_eq!(cipher.decrypt(&sealed).unwrap(), b"a-token");

            // Re-pairing replaces the one item for the service.
            let second = cipher
                .encrypt(b"second-token")
                .expect("replacing in memory");
            assert_eq!(cipher.decrypt(&second).unwrap(), b"second-token");

            cipher.forget().expect("forgetting in memory");
            assert!(cipher.decrypt(&second).is_err());
            cipher
                .forget()
                .expect("forgetting a missing item is not an error");
        }

        #[test]
        fn a_missing_credential_is_an_error() {
            let cipher = PairingCipher::with_store(Credentials::memory());
            assert!(cipher.decrypt(MARKER).is_err());
        }
    }
}

#[cfg(target_os = "linux")]
pub use linux::pairing_cipher;
