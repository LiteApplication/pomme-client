//! Mods live in a profile's `mods/` folder as a folder or a zip with a
//! `pomme.mod.json`.

mod discovery;
mod host;
mod manifest;

pub use discovery::{Discovery, DiscoveryFailure, LoadError, ModPackage, ModSource, discover};
pub use host::{Lifecycle, ModHost, ModInput, ModView};
pub use manifest::{
    Capability, Hook, KeybindDecl, Manifest, ManifestError, ServerRequirement, VersionRange,
};
