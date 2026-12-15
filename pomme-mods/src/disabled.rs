use std::collections::BTreeSet;
use std::path::Path;
use std::{fs, io};

use serde::Deserialize;
use serde_json::json;
use thiserror::Error;

use crate::settings::write_atomic;

pub const DISABLED_FILE: &str = "disabled-mods.json";

#[derive(Debug, Error)]
pub enum DisabledError {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DisabledFile {
    disabled: BTreeSet<String>,
}

/// The mods the player turned off, from `<profile>/config/disabled-mods.json`:
/// `{"disabled": ["<mod id>"]}`. They stay installed but do not load.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DisabledMods {
    ids: BTreeSet<String>,
}

impl DisabledMods {
    /// Reads the file in `config_dir`; a missing file turns nothing off.
    pub fn load(config_dir: &Path) -> Result<Self, DisabledError> {
        match fs::read_to_string(config_dir.join(DISABLED_FILE)) {
            Ok(json) => Ok(Self {
                ids: serde_json::from_str::<DisabledFile>(&json)?.disabled,
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    #[must_use]
    pub fn contains(&self, id: &str) -> bool {
        self.ids.contains(id)
    }

    /// Turns `id` off or on; `false` when it already was.
    pub fn set(&mut self, id: &str, disabled: bool) -> bool {
        if disabled {
            self.ids.insert(id.to_owned())
        } else {
            self.ids.remove(id)
        }
    }

    pub fn save(&self, config_dir: &Path) -> io::Result<()> {
        let text = serde_json::to_string_pretty(&json!({ "disabled": self.ids }))?;
        write_atomic(&config_dir.join(DISABLED_FILE), &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_set_round_trips_through_the_file() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            DisabledMods::load(dir.path()).unwrap(),
            DisabledMods::default()
        );
        let mut disabled = DisabledMods::default();
        assert!(disabled.set("a", true));
        assert!(!disabled.set("a", true));
        assert!(disabled.set("b", true));
        disabled.save(dir.path()).unwrap();
        let mut loaded = DisabledMods::load(dir.path()).unwrap();
        assert_eq!(loaded, disabled);
        assert!(loaded.contains("a"));
        assert!(loaded.set("a", false));
        assert!(!loaded.set("a", false));
        assert!(!loaded.contains("a"));
    }

    #[test]
    fn a_malformed_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(DISABLED_FILE), r#"{"disabled":1}"#).unwrap();
        assert!(DisabledMods::load(dir.path()).is_err());
    }
}
