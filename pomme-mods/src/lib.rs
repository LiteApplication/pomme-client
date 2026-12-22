//! Mods live in a profile's `mods/` folder as a folder or a zip with a
//! `pomme.mod.json`. The `host` feature adds the wasm runtime; without it the
//! crate only parses and discovers packages.

mod discovery;
#[cfg(feature = "host")]
mod host;
mod manifest;
#[cfg(feature = "host")]
mod storage;
#[cfg(feature = "host")]
mod wasi;

pub use discovery::{Discovery, DiscoveryFailure, LoadError, ModPackage, ModSource, discover};
#[cfg(feature = "host")]
pub use host::{Lifecycle, ModHost, ModInput, ModView};
pub use manifest::{
    Capability, Hook, KeybindDecl, Manifest, ManifestError, ServerRequirement, VersionRange,
};
#[cfg(feature = "host")]
pub use storage::{DEFAULT_QUOTA_BYTES, ModStorage, WorldKey};
