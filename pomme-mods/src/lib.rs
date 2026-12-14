//! Mods live in a profile's `mods/` folder as a folder or a zip with a
//! `pomme.mod.json`. The `host` feature adds the wasm runtime; without it the
//! crate only parses and discovers packages.

#[cfg(feature = "host")]
mod capabilities;
mod consent;
#[cfg(feature = "host")]
mod devices;
mod disabled;
mod discovery;
#[cfg(feature = "host")]
mod draw;
#[cfg(feature = "host")]
mod events;
#[cfg(feature = "host")]
mod gate;
mod grants;
#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod imports;
mod keys;
mod manifest;
mod order;
mod settings;
mod signature;
#[cfg(feature = "host")]
mod storage;
#[cfg(feature = "host")]
mod timing;
mod trusted;
#[cfg(feature = "host")]
mod wasi;

pub use consent::{ConsentPrompt, ConsentRequest, Severity, prompt as consent_prompt};
#[cfg(feature = "host")]
pub use devices::{
    AudioFormat, AudioInput, CaptureBackend, Devices, FilePicker, NoCapture, NoPicker, PickKind,
    PlaybackEvent, Unavailable, VideoFormat, VideoFrame, VideoInput,
};
pub use disabled::{DISABLED_FILE, DisabledError, DisabledMods};
pub use discovery::{Discovery, DiscoveryFailure, LoadError, ModPackage, ModSource, discover};
#[cfg(feature = "host")]
pub use draw::{
    Clip, DrawOp, DrawRect, DrawSprite, DrawText, EffectView, Food, FoodEffect, HudElement,
    HudFrame, HudLayer, ItemView, LayerBounds, Placement, PlayerView, TooltipBlock, TooltipLine,
    TooltipSpan,
};
#[cfg(feature = "host")]
pub use events::{BlockChange, ChatMessage, EntitySpawn, ModEvent, PlayerExperience, PlayerHealth};
#[cfg(feature = "host")]
pub use gate::ServerEndpoint;
pub use grants::{GRANTS_FILE, GrantState, GrantStore, GrantsError};
#[cfg(feature = "host")]
pub use host::{
    Access, CapabilityStatus, GrantError, InactiveEntry, Lifecycle, ModEntry, ModHost, ModInput,
    ModView, TrustError,
};
#[cfg(feature = "host")]
pub use imports::KeyState;
pub use keys::{KeyError, KeyFileError, PublicKey, SecretKey, read_secret_key};
pub use manifest::{
    Capability, Hook, KeybindDecl, Manifest, ManifestError, Priority, ServerRequirement,
    VersionRange,
};
pub use order::{
    API_VERSION, HOST_API_ID, LoadFailure, ModOrder, ORDER_FILE, OrderError, Resolution, resolve,
};
pub use settings::{ModSettings, SettingDecl, SettingError, SettingKind, SettingValue};
pub use signature::{
    FileHashes, InvalidSignature, PackageError, SIGNATURE_FILE, Verification, folder_files,
    hash_package, sign_package, verify, write_zip,
};
#[cfg(feature = "host")]
pub use storage::{DEFAULT_QUOTA_BYTES, ModStorage, WorldKey};
#[cfg(feature = "host")]
pub use timing::{CallKind, CallStats, ModTiming};
pub use trusted::{TRUSTED_KEYS_FILE, TrustedKey, TrustedKeys, TrustedKeysError};
