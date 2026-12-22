use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use ed25519_dalek::{SigningKey, VerifyingKey};
use rand::Rng;
use sha2::{Digest, Sha256};
use thiserror::Error;

const KEY_ID_BYTES: usize = 16;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum KeyError {
    #[error("not valid hex")]
    Hex,
    #[error("a key is 32 bytes")]
    Length,
    #[error("not a valid Ed25519 public key")]
    Point,
}

pub(crate) fn encode_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn decode_hex(text: &str) -> Result<Vec<u8>, KeyError> {
    if !text.is_ascii() || text.len() % 2 != 0 {
        return Err(KeyError::Hex);
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).map_err(|_| KeyError::Hex))
        .collect()
}

fn decode_key_bytes(text: &str) -> Result<[u8; 32], KeyError> {
    decode_hex(text.trim())?
        .try_into()
        .map_err(|_| KeyError::Length)
}

/// An Ed25519 public key. Its id is the first 16 bytes of the SHA-256 of the
/// key, in lowercase hex.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PublicKey(pub(crate) VerifyingKey);

impl PublicKey {
    pub fn from_hex(text: &str) -> Result<Self, KeyError> {
        VerifyingKey::from_bytes(&decode_key_bytes(text)?)
            .map(Self)
            .map_err(|_| KeyError::Point)
    }

    #[must_use]
    pub fn to_hex(&self) -> String {
        encode_hex(self.0.as_bytes())
    }

    #[must_use]
    pub fn id(&self) -> String {
        let digest = Sha256::digest(self.0.as_bytes());
        encode_hex(&digest[..KEY_ID_BYTES])
    }
}

impl fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PublicKey({})", self.id())
    }
}

/// An Ed25519 secret key, stored as the hex of its 32-byte seed.
pub struct SecretKey(pub(crate) SigningKey);

impl SecretKey {
    #[must_use]
    pub fn generate() -> Self {
        let mut seed = [0u8; 32];
        rand::rng().fill_bytes(&mut seed);
        Self(SigningKey::from_bytes(&seed))
    }

    pub fn from_hex(text: &str) -> Result<Self, KeyError> {
        Ok(Self(SigningKey::from_bytes(&decode_key_bytes(text)?)))
    }

    #[must_use]
    pub fn public(&self) -> PublicKey {
        PublicKey(self.0.verifying_key())
    }

    /// Creates the key file for the owner only, and fails if it exists.
    pub fn write_file(&self, path: &Path) -> io::Result<()> {
        let mut file = create_private(path)?;
        writeln!(file, "{}", encode_hex(&self.0.to_bytes()))
    }
}

impl fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SecretKey({})", self.public().id())
    }
}

#[cfg(unix)]
fn create_private(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn create_private(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).open(path)
}

#[derive(Debug, Error)]
pub enum KeyFileError {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error(transparent)]
    Key(#[from] KeyError),
}

pub fn read_secret_key(path: &Path) -> Result<SecretKey, KeyFileError> {
    Ok(SecretKey::from_hex(&std::fs::read_to_string(path)?)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: &str = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";

    #[test]
    fn key_id_is_stable() {
        let key = SecretKey::from_hex(SEED).unwrap().public();
        assert_eq!(
            key.to_hex(),
            "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"
        );
        assert_eq!(key.id(), "21fe31dfa154a261626bf854046fd227");
        assert_eq!(PublicKey::from_hex(&key.to_hex()).unwrap().id(), key.id());
    }

    #[test]
    fn rejects_bad_keys() {
        assert_eq!(SecretKey::from_hex("zz").unwrap_err(), KeyError::Hex);
        assert_eq!(SecretKey::from_hex("abcd").unwrap_err(), KeyError::Length);
        assert_eq!(
            PublicKey::from_hex(&format!("02{}", "00".repeat(31))).unwrap_err(),
            KeyError::Point
        );
    }

    #[test]
    fn generated_keys_differ_and_round_trip_through_a_private_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mod.key");
        let key = SecretKey::generate();
        key.write_file(&path).unwrap();
        assert!(key.write_file(&path).is_err());
        assert_eq!(read_secret_key(&path).unwrap().public(), key.public());
        assert_ne!(SecretKey::generate().public(), key.public());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0);
        }
    }
}
