use std::collections::BTreeMap;
use std::path::Path;
use std::{fs, io};

use serde::Deserialize;
use serde_json::{Map, Value, json};
use thiserror::Error;

use crate::keys::{KeyError, PublicKey};
use crate::settings::write_atomic;

pub const TRUSTED_KEYS_FILE: &str = "trusted-keys.json";

#[derive(Debug, Error)]
pub enum TrustedKeysError {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("key {id:?}: {error}")]
    Key { id: String, error: KeyError },
    #[error("key {0:?} is not the id of its public key")]
    IdMismatch(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustedKey {
    pub public_key: PublicKey,
    pub label: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct KeyDoc {
    public_key: String,
    label: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FileDoc {
    keys: BTreeMap<String, KeyDoc>,
}

/// The keys the player trusts, by key id, read from `trusted-keys.json` in
/// the profile's config folder:
/// `{"keys": {"<key id>": {"publicKey": "<hex>", "label": "Alice"}}}`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrustedKeys {
    keys: BTreeMap<String, TrustedKey>,
}

impl TrustedKeys {
    /// A malformed file trusts nothing: one bad entry rejects the whole file.
    pub fn parse(json: &str) -> Result<Self, TrustedKeysError> {
        let doc: FileDoc = serde_json::from_str(json)?;
        let mut keys = BTreeMap::new();
        for (id, entry) in doc.keys {
            let public_key =
                PublicKey::from_hex(&entry.public_key).map_err(|error| TrustedKeysError::Key {
                    id: id.clone(),
                    error,
                })?;
            if public_key.id() != id {
                return Err(TrustedKeysError::IdMismatch(id));
            }
            keys.insert(
                id,
                TrustedKey {
                    public_key,
                    label: entry.label,
                },
            );
        }
        Ok(Self { keys })
    }

    /// Reads the file in `config_dir`; a missing file trusts no key.
    pub fn load(config_dir: &Path) -> Result<Self, TrustedKeysError> {
        match fs::read_to_string(config_dir.join(TRUSTED_KEYS_FILE)) {
            Ok(json) => Self::parse(&json),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    #[must_use]
    pub fn get(&self, key_id: &str) -> Option<&TrustedKey> {
        self.keys.get(key_id)
    }

    /// The trusted keys by key id.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &TrustedKey)> {
        self.keys.iter().map(|(id, key)| (id.as_str(), key))
    }

    /// Trusts `public_key`, replacing its label when it was trusted already.
    pub fn trust(&mut self, public_key: PublicKey, label: Option<String>) {
        self.keys
            .insert(public_key.id(), TrustedKey { public_key, label });
    }

    /// Stops trusting the key; `false` when it was not trusted.
    pub fn revoke(&mut self, key_id: &str) -> bool {
        self.keys.remove(key_id).is_some()
    }

    /// Writes the file in `config_dir`.
    pub fn save(&self, config_dir: &Path) -> io::Result<()> {
        let keys: Map<String, Value> = self
            .keys
            .iter()
            .map(|(id, key)| {
                let mut entry = json!({ "publicKey": key.public_key.to_hex() });
                if let Some(label) = &key.label {
                    entry["label"] = Value::String(label.clone());
                }
                (id.clone(), entry)
            })
            .collect();
        let text = serde_json::to_string_pretty(&json!({ "keys": keys }))?;
        write_atomic(&config_dir.join(TRUSTED_KEYS_FILE), &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::SecretKey;

    const SEED: &str = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";

    fn entry(label: &str) -> (String, String) {
        let public = SecretKey::from_hex(SEED).unwrap().public();
        (
            public.id(),
            format!(r#"{{"publicKey":"{}"{label}}}"#, public.to_hex()),
        )
    }

    #[test]
    fn parses_keys_with_and_without_labels() {
        let (id, plain) = entry("");
        let keys = TrustedKeys::parse(&format!(r#"{{"keys":{{"{id}":{plain}}}}}"#)).unwrap();
        assert_eq!(keys.get(&id).unwrap().label, None);
        let (id, labelled) = entry(r#","label":"Alice""#);
        let keys = TrustedKeys::parse(&format!(r#"{{"keys":{{"{id}":{labelled}}}}}"#)).unwrap();
        assert_eq!(keys.get(&id).unwrap().label.as_deref(), Some("Alice"));
        assert!(keys.get("other").is_none());
        assert_eq!(
            TrustedKeys::parse(r#"{"keys":{}}"#).unwrap(),
            TrustedKeys::default()
        );
    }

    #[test]
    fn rejects_bad_files() {
        let (_, body) = entry("");
        assert!(matches!(
            TrustedKeys::parse(&format!(r#"{{"keys":{{"{}":{body}}}}}"#, "00".repeat(16))),
            Err(TrustedKeysError::IdMismatch(_))
        ));
        assert!(matches!(
            TrustedKeys::parse(r#"{"keys":{"a":{"publicKey":"zz"}}}"#),
            Err(TrustedKeysError::Key { .. })
        ));
        assert!(matches!(
            TrustedKeys::parse(r#"{"keys":{},"extra":1}"#),
            Err(TrustedKeysError::Json(_))
        ));
        assert!(TrustedKeys::parse("[]").is_err());
    }

    #[test]
    fn trusting_and_revoking_round_trip_through_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let public = SecretKey::from_hex(SEED).unwrap().public();
        let mut keys = TrustedKeys::default();
        keys.trust(public, Some("Alice".to_owned()));
        keys.save(dir.path()).unwrap();
        let loaded = TrustedKeys::load(dir.path()).unwrap();
        assert_eq!(loaded, keys);
        assert_eq!(loaded.iter().count(), 1);
        let mut loaded = loaded;
        assert!(loaded.revoke(&public.id()));
        assert!(!loaded.revoke(&public.id()));
        loaded.save(dir.path()).unwrap();
        assert_eq!(
            TrustedKeys::load(dir.path()).unwrap(),
            TrustedKeys::default()
        );
    }

    #[test]
    fn a_missing_file_trusts_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            TrustedKeys::load(dir.path()).unwrap(),
            TrustedKeys::default()
        );
        fs::write(dir.path().join(TRUSTED_KEYS_FILE), "{").unwrap();
        assert!(TrustedKeys::load(dir.path()).is_err());
    }
}
