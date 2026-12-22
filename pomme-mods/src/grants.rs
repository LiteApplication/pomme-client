use std::collections::BTreeMap;
use std::path::Path;
use std::{fs, io};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::manifest::Capability;
use crate::settings::write_atomic;

pub const GRANTS_FILE: &str = "mod-grants.json";

#[derive(Debug, Error)]
pub enum GrantsError {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unknown capability {0:?}")]
    UnknownCapability(String),
}

/// What the player decided for a capability or a host. No entry means the
/// player was not asked yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GrantState {
    Granted,
    Denied,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ModGrants {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    signer: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    capabilities: BTreeMap<String, GrantState>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    hosts: BTreeMap<String, GrantState>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileDoc {
    mods: BTreeMap<String, ModGrants>,
}

/// The player's capability decisions per mod, from
/// `<profile>/config/mod-grants.json`: `{"mods": {"<id>": {"signer": "<key
/// id>", "capabilities": {"audio.capture": "granted"}, "hosts": {"203.0.113.5":
/// "granted"}}}}`.
///
/// A decision belongs to the key that signed the mod when it was made: a mod
/// that is now signed by another key, or by none, has no decision, and the
/// next one replaces the old ones.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GrantStore {
    mods: BTreeMap<String, ModGrants>,
}

impl GrantStore {
    /// A malformed file grants nothing: one bad entry rejects the whole file.
    pub fn parse(json: &str) -> Result<Self, GrantsError> {
        let doc: FileDoc = serde_json::from_str(json)?;
        for grants in doc.mods.values() {
            if let Some(name) = grants
                .capabilities
                .keys()
                .find(|name| Capability::from_name(name).is_none())
            {
                return Err(GrantsError::UnknownCapability(name.clone()));
            }
        }
        Ok(Self { mods: doc.mods })
    }

    /// Reads the file in `config_dir`; a missing file holds no decision.
    pub fn load(config_dir: &Path) -> Result<Self, GrantsError> {
        match fs::read_to_string(config_dir.join(GRANTS_FILE)) {
            Ok(json) => Self::parse(&json),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn save(&self, config_dir: &Path) -> io::Result<()> {
        let doc = FileDoc {
            mods: self.mods.clone(),
        };
        write_atomic(
            &config_dir.join(GRANTS_FILE),
            &serde_json::to_string_pretty(&doc)?,
        )
    }

    fn of(&self, mod_id: &str, signer: Option<&str>) -> Option<&ModGrants> {
        self.mods
            .get(mod_id)
            .filter(|grants| grants.signer.as_deref() == signer)
    }

    fn of_mut(&mut self, mod_id: &str, signer: Option<&str>) -> &mut ModGrants {
        let grants = self.mods.entry(mod_id.to_owned()).or_default();
        if grants.signer.as_deref() != signer {
            *grants = ModGrants {
                signer: signer.map(str::to_owned),
                ..ModGrants::default()
            };
        }
        grants
    }

    #[must_use]
    pub fn capability(
        &self,
        mod_id: &str,
        signer: Option<&str>,
        capability: Capability,
    ) -> Option<GrantState> {
        self.of(mod_id, signer)?
            .capabilities
            .get(capability.name())
            .copied()
    }

    #[must_use]
    pub fn host(&self, mod_id: &str, signer: Option<&str>, host: &str) -> Option<GrantState> {
        self.of(mod_id, signer)?.hosts.get(host).copied()
    }

    /// The hosts the player decided on for a mod, in name order.
    pub fn hosts<'a>(
        &'a self,
        mod_id: &str,
        signer: Option<&str>,
    ) -> impl Iterator<Item = (&'a str, GrantState)> {
        self.of(mod_id, signer).into_iter().flat_map(|grants| {
            grants
                .hosts
                .iter()
                .map(|(host, state)| (host.as_str(), *state))
        })
    }

    /// Records a decision, or forgets it with `None` so the player is asked
    /// again.
    pub fn set_capability(
        &mut self,
        mod_id: &str,
        signer: Option<&str>,
        capability: Capability,
        state: Option<GrantState>,
    ) {
        let grants = self.of_mut(mod_id, signer);
        let name = capability.name().to_owned();
        match state {
            Some(state) => grants.capabilities.insert(name, state),
            None => grants.capabilities.remove(&name),
        };
    }

    pub fn set_host(
        &mut self,
        mod_id: &str,
        signer: Option<&str>,
        host: &str,
        state: Option<GrantState>,
    ) {
        let grants = self.of_mut(mod_id, signer);
        match state {
            Some(state) => grants.hosts.insert(host.to_owned(), state),
            None => grants.hosts.remove(host),
        };
    }

    /// Drops the decisions about capabilities a mod no longer declares, so
    /// that declaring one again later asks again. `true` when something went.
    pub fn retain_declared(&mut self, mod_id: &str, declared: &[Capability]) -> bool {
        let Some(grants) = self.mods.get_mut(mod_id) else {
            return false;
        };
        let before = grants.capabilities.len() + grants.hosts.len();
        grants.capabilities.retain(|name, _| {
            Capability::from_name(name).is_some_and(|capability| declared.contains(&capability))
        });
        if !declared.contains(&Capability::NetworkHost) {
            grants.hosts.clear();
        }
        before != grants.capabilities.len() + grants.hosts.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: Option<&str> = Some("key-a");

    #[test]
    fn decisions_survive_a_save_and_a_load() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = GrantStore::default();
        store.set_capability(
            "voice",
            KEY,
            Capability::AudioCapture,
            Some(GrantState::Granted),
        );
        store.set_capability(
            "voice",
            KEY,
            Capability::VideoCapture,
            Some(GrantState::Denied),
        );
        store.set_host("voice", KEY, "203.0.113.5", Some(GrantState::Granted));
        store.save(dir.path()).unwrap();

        let loaded = GrantStore::load(dir.path()).unwrap();
        assert_eq!(loaded, store);
        assert_eq!(
            loaded.capability("voice", KEY, Capability::AudioCapture),
            Some(GrantState::Granted)
        );
        assert_eq!(
            loaded.capability("voice", KEY, Capability::VideoCapture),
            Some(GrantState::Denied)
        );
        assert_eq!(
            loaded.capability("voice", KEY, Capability::NetworkServer),
            None
        );
    }

    #[test]
    fn revoking_forgets_the_decision() {
        let mut store = GrantStore::default();
        store.set_capability(
            "voice",
            KEY,
            Capability::AudioCapture,
            Some(GrantState::Granted),
        );
        store.set_capability("voice", KEY, Capability::AudioCapture, None);
        assert_eq!(
            store.capability("voice", KEY, Capability::AudioCapture),
            None
        );
    }

    #[test]
    fn hosts_are_remembered_one_by_one() {
        let mut store = GrantStore::default();
        store.set_host("voice", KEY, "203.0.113.5", Some(GrantState::Granted));
        store.set_host("voice", KEY, "198.51.100.7", Some(GrantState::Denied));
        assert_eq!(
            store.host("voice", KEY, "203.0.113.5"),
            Some(GrantState::Granted)
        );
        assert_eq!(
            store.host("voice", KEY, "198.51.100.7"),
            Some(GrantState::Denied)
        );
        assert_eq!(store.host("voice", KEY, "192.0.2.1"), None);
        assert_eq!(store.host("other", KEY, "203.0.113.5"), None);
        let hosts: Vec<_> = store.hosts("voice", KEY).collect();
        assert_eq!(
            hosts,
            [
                ("198.51.100.7", GrantState::Denied),
                ("203.0.113.5", GrantState::Granted)
            ]
        );
    }

    #[test]
    fn another_signer_has_no_decision_and_replaces_the_old_ones() {
        let mut store = GrantStore::default();
        store.set_capability(
            "voice",
            KEY,
            Capability::AudioCapture,
            Some(GrantState::Granted),
        );
        assert_eq!(
            store.capability("voice", Some("key-b"), Capability::AudioCapture),
            None
        );
        assert_eq!(
            store.capability("voice", None, Capability::AudioCapture),
            None
        );
        store.set_capability(
            "voice",
            None,
            Capability::NetworkServer,
            Some(GrantState::Granted),
        );
        assert_eq!(
            store.capability("voice", KEY, Capability::AudioCapture),
            None
        );
        assert_eq!(
            store.capability("voice", None, Capability::NetworkServer),
            Some(GrantState::Granted)
        );
    }

    #[test]
    fn dropping_a_declared_capability_forgets_it() {
        let mut store = GrantStore::default();
        store.set_capability(
            "voice",
            KEY,
            Capability::AudioCapture,
            Some(GrantState::Granted),
        );
        store.set_capability(
            "voice",
            KEY,
            Capability::NetworkHost,
            Some(GrantState::Granted),
        );
        store.set_host("voice", KEY, "203.0.113.5", Some(GrantState::Granted));
        assert!(!store.retain_declared("voice", &Capability::ALL));
        assert!(store.retain_declared("voice", &[Capability::NetworkHost]));
        assert_eq!(
            store.capability("voice", KEY, Capability::AudioCapture),
            None
        );
        assert_eq!(
            store.host("voice", KEY, "203.0.113.5"),
            Some(GrantState::Granted)
        );
        assert!(store.retain_declared("voice", &[]));
        assert_eq!(store.host("voice", KEY, "203.0.113.5"), None);
    }

    #[test]
    fn a_malformed_file_grants_nothing() {
        let dir = tempfile::tempdir().unwrap();
        for text in [
            r#"{"mods": 1}"#,
            r#"{"mods": {"a": {"capabilities": {"teleport": "granted"}}}}"#,
            r#"{"mods": {"a": {"capabilities": {"audio.capture": "maybe"}}}}"#,
        ] {
            fs::write(dir.path().join(GRANTS_FILE), text).unwrap();
            assert!(GrantStore::load(dir.path()).is_err(), "{text}");
        }
    }
}
