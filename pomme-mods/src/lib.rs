//! Mods live in a profile's `mods/` folder as a folder or a zip with a
//! `pomme.mod.json`. The `host` feature adds the wasm runtime; without it the
//! crate only parses and discovers packages.

#[cfg(feature = "host")]
mod block_cache;
mod blocks;
#[cfg(feature = "host")]
mod cancel;
#[cfg(feature = "host")]
mod capabilities;
#[cfg(feature = "host")]
mod chat;
mod consent;
#[cfg(feature = "host")]
mod devices;
mod disabled;
mod discovery;
#[cfg(feature = "host")]
mod draw;
mod entity_model;
#[cfg(feature = "host")]
mod events;
#[cfg(feature = "host")]
mod frames;
#[cfg(feature = "host")]
mod gate;
mod grants;
#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod imports;
#[cfg(feature = "host")]
mod interaction;
mod items;
mod keys;
mod loot;
mod manifest;
mod order;
#[cfg(feature = "host")]
mod overlay_control;
#[cfg(feature = "host")]
mod payload;
#[cfg(feature = "host")]
mod player_control;
#[cfg(feature = "host")]
mod raw_input;
#[cfg(feature = "host")]
mod registry;
#[cfg(feature = "host")]
mod screen_ui;
mod screens;
#[cfg(feature = "host")]
mod segments;
mod settings;
mod signature;
#[cfg(feature = "host")]
mod sound;
mod state;
#[cfg(feature = "host")]
mod storage;
#[cfg(feature = "host")]
mod text;
#[cfg(feature = "host")]
mod timing;
mod trusted;
#[cfg(feature = "host")]
mod wasi;
#[cfg(all(feature = "host", not(any(target_os = "android", target_os = "ios"))))]
mod watch;
#[cfg(feature = "host")]
mod workers;

#[cfg(feature = "host")]
pub use block_cache::{CacheQuery, DIAGONALS, Neighbour};
pub use blocks::{
    BLOCKS_DIR, BlockCache, BlockDef, BlockDrop, BlockEntityModel, BlockError, BlockProblem,
    BlockProperty, BlockSet, BlockTint, CacheError, CacheField, CacheType, CacheValue,
    Invalidation, MAX_CACHE_COMBINATIONS, MAX_CACHE_FIELDS, ModelAnimation, ModelAxis, ModelMotion,
    PushReaction, ShapeBox, SoundEvents, StateShape,
};
#[cfg(feature = "host")]
pub use cancel::{ActionResult, Outcome};
#[cfg(feature = "host")]
pub use chat::{
    ChatKind, ChatOutcome, ClientCommand, CommandRun, MAX_COMMAND_NAME_BYTES, MAX_COMMANDS_PER_MOD,
    MAX_FEEDBACK_PER_CALL, ReceivedChat, SendKind, SentChat,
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
    Clip, DrawOp, DrawRect, DrawSprite, DrawText, EffectView, Food, FoodEffect, HudDrawn,
    HudElement, HudFrame, HudLayer, ItemView, LayerBounds, Placement, PlayerView, TooltipBlock,
    TooltipLine, TooltipSpan,
};
pub use entity_model::{
    ENTITY_MODELS_DIR, EntityModelDef, EntityModelError, ModelCubeDef, ModelPartDef,
};
#[cfg(feature = "host")]
pub use events::{
    BlockChange, ChatMessage, EntitySpawn, EventCall, ModEvent, PlayerExperience, PlayerHealth,
};
#[cfg(feature = "host")]
pub use frames::{FrameFilter, FrameOutcome, FramePhase};
#[cfg(feature = "host")]
pub use gate::ServerEndpoint;
pub use grants::{GRANTS_FILE, GrantState, GrantStore, GrantsError};
#[cfg(feature = "host")]
pub use host::{
    Access, Budgets, CapabilityStatus, GrantError, InactiveEntry, Lifecycle, ModEntry, ModHost,
    ModInput, ModView, RUNS_INTERPRETED, ReloadError, ReloadJob, ReloadReport, StagedReload,
    TrustError,
};
#[cfg(feature = "host")]
pub use imports::KeyState;
#[cfg(feature = "host")]
pub use interaction::{
    BlockTarget, EntityTarget, Hand, Interaction, PlaceBlockEvent, UseBlockEvent, UseEntityEvent,
    UseItemEvent,
};
pub use items::{ITEMS_DIR, ItemDef, ItemError, ItemProblem, ItemRarity, ItemSet, MAX_ITEMS};
pub use keys::{KeyError, KeyFileError, PublicKey, SecretKey, read_secret_key};
pub use loot::{DATA_PACK_FORMAT, LootError, PACK_META_FILE, loot_pack};
pub use manifest::{
    Capability, FRAMES_INSTANCE, Hook, KeybindDecl, MAIN_INSTANCE, Manifest, ManifestError,
    Priority, ServerRequirement, VersionRange,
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
pub use player_control::PlayerAction;
#[cfg(feature = "host")]
pub use raw_input::{
    CursorEvent, GamepadAxis, GamepadButton, GamepadEvent, GamepadKind, KeyEvent, LookDelta,
    MODIFIER_ALT, MODIFIER_CONTROL, MODIFIER_SHIFT, MODIFIER_SUPER, MouseButtonEvent, RawEvent,
    ScrollEvent, TouchEvent, TouchPhase,
};
#[cfg(feature = "host")]
pub use registry::{BlockBinding, ItemBinding, MenuBinding, layout_difference};
#[cfg(feature = "host")]
pub use screen_ui::{
    ContainerLayout, Rect, ScreenButton, ScreenContribution, ScreenFrame, ScreenRequest, ScreenUi,
    SlotPlace,
};
pub use screens::{
    BackgroundTexture, DEFAULT_SIZE, DEFAULT_TITLE, HOTBAR_OFFSET, INVENTORY_TARGET, InventoryGrid,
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
#[cfg(feature = "host")]
pub use sound::{MAX_PITCH, MAX_VOLUME, MIN_PITCH, SoundEvent, SoundOutcome};
pub use state::{BadData, Field, FieldType, MAX_BYTES_FIELD, MAX_SEGMENT_BYTES, StateDecl};
#[cfg(feature = "host")]
pub use storage::{DEFAULT_QUOTA_BYTES, ModStorage, WorldKey};
#[cfg(feature = "host")]
pub use timing::{CallKind, CallStats, ModTiming};
pub use trusted::{TRUSTED_KEYS_FILE, TrustedKey, TrustedKeys, TrustedKeysError};
#[cfg(feature = "host")]
#[cfg(all(feature = "host", not(any(target_os = "android", target_os = "ios"))))]
pub use watch::{PackageWatcher, QUIET_PERIOD};
