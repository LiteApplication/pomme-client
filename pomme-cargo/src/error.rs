use std::io;

use pomme_mods::{KeyFileError, LoadError, LootError, ManifestError, PackageError};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CliError {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error(transparent)]
    Manifest(#[from] ManifestError),
    #[error(transparent)]
    Package(#[from] PackageError),
    #[error(transparent)]
    Load(#[from] LoadError),
    #[error(transparent)]
    Loot(#[from] LootError),
    #[error("key file: {0}")]
    Key(#[from] KeyFileError),
    #[error("{0}")]
    Watch(#[from] notify::Error),
    #[error("{0}")]
    Message(String),
}

impl CliError {
    pub fn message(message: impl Into<String>) -> Self {
        Self::Message(message.into())
    }
}
