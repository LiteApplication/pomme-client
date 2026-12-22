//! Mods live in a profile's `mods/` folder as a folder or a zip with a
//! `pomme.mod.json`. The `host` feature adds the wasm runtime; without it the
//! crate only parses and discovers packages.

#[cfg(feature = "host")]
mod block_cache;
mod blocks;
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
#[cfg(feature = "host")]
mod payload;
#[cfg(feature = "host")]
mod registry;
#[cfg(feature = "host")]
mod screen_ui;
mod screens;
#[cfg(feature = "host")]
mod segments;
mod settings;
mod signature;
mod state;
#[cfg(feature = "host")]
mod storage;
#[cfg(feature = "host")]
mod timing;
mod trusted;
#[cfg(feature = "host")]
mod wasi;
#[cfg(feature = "host")]
mod watch;
#[cfg(feature = "host")]
mod workers;

#[cfg(feature = "host")]
pub use block_cache::{CacheQuery, Neighbour};
pub use blocks::{
    BLOCKS_DIR, BlockCache, BlockDef, BlockError, BlockProblem, BlockProperty, BlockSet, BlockTint,
    CacheError, CacheField, CacheType, CacheValue, Invalidation, MAX_CACHE_COMBINATIONS,
    MAX_CACHE_FIELDS, PushReaction, ShapeBox, StateShape,
};
pub use consent::{ConsentPrompt, ConsentRequest, Severity, prompt as consent_prompt};
#[cfg(feature = "host")]
pub use devices::{
    AudioFormat, AudioInput, CaptureBackend, Devices, FilePicker, NoCapture, NoPicker, PickKind,
    PlaybackEvent, Unavailable, VideoFormat, VideoFrame, VideoInput,
};
pub use disabled::{DISABLED_FILE, DisabledError, DisabledMods};
pub use discovery::{
    Discovery, DiscoveryFailure, LoadError, ModPackage, ModSource, discover, read_package,
};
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
    Access, Budgets, CapabilityStatus, GrantError, InactiveEntry, Lifecycle, ModEntry, ModHost,
    ModInput, ModView, ReloadError, ReloadJob, ReloadReport, StagedReload, TrustError,
};
#[cfg(feature = "host")]
pub use imports::KeyState;
pub use keys::{KeyError, KeyFileError, PublicKey, SecretKey, read_secret_key};
pub use manifest::{
    Capability, Hook, KeybindDecl, MAIN_INSTANCE, Manifest, ManifestError, Priority,
    ServerRequirement, VersionRange,
};
pub use order::{
    API_VERSION, HOST_API_ID, LoadFailure, ModOrder, ORDER_FILE, OrderError, Resolution, resolve,
};
#[cfg(feature = "host")]
pub use payload::{
    MAX_CLIENTBOUND_BYTES, MAX_SERVERBOUND_BYTES, OutgoingPayload, REGISTER_CHANNEL,
    UNREGISTER_CHANNEL, decode_channels, encode_channels,
};
#[cfg(feature = "host")]
pub use registry::{BlockBinding, MenuBinding, layout_difference};
#[cfg(feature = "host")]
pub use screen_ui::{ScreenButton, ScreenContribution, ScreenFrame, ScreenRequest, ScreenUi};
pub use screens::{
    BackgroundTexture, DEFAULT_SIZE, DEFAULT_TITLE, HOTBAR_OFFSET, InventoryGrid,
    MAX_CONTAINER_SLOTS, MAX_SCREEN_FILE_BYTES, MAX_SCREENS, SCREENS_DIR, SLOT_STRIDE,
    ScreenBackground, ScreenError, ScreenLayout, ScreenProblem, ScreenSet, SlotGroup, SlotRule,
};
#[cfg(feature = "host")]
pub use segments::SegmentChange;
pub use settings::{ModSettings, SettingDecl, SettingError, SettingKind, SettingValue};
pub use signature::{
    FileHashes, InvalidSignature, PackageError, SIGNATURE_FILE, Verification, folder_files,
    hash_package, sign_package, verify, write_zip,
};
pub use state::{BadData, Field, FieldType, MAX_BYTES_FIELD, MAX_SEGMENT_BYTES, StateDecl};
#[cfg(feature = "host")]
pub use storage::{DEFAULT_QUOTA_BYTES, ModStorage, WorldKey};
#[cfg(feature = "host")]
pub use timing::{CallKind, CallStats, ModTiming};
pub use trusted::{TRUSTED_KEYS_FILE, TrustedKey, TrustedKeys, TrustedKeysError};
#[cfg(feature = "host")]
pub use watch::{PackageWatcher, QUIET_PERIOD};
