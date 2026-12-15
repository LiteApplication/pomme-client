use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use semver::{Version, VersionReq};
use serde::{Deserialize, Deserializer};
use thiserror::Error;

use crate::settings::{MAX_SETTINGS, SettingDecl};
use crate::state::{MAX_FIELDS, MAX_SEGMENT_BYTES, MAX_SEGMENTS, StateDecl};

pub const MAX_CHANNELS: usize = 32;
pub const MAX_WORKERS: usize = 8;
pub const DEFAULT_FRAME_TIMEOUT: Duration = Duration::from_secs(2);
pub const MAX_FRAME_TIMEOUT_MS: u32 = 30_000;
/// The name of the instance that runs on the game thread, for the messages
/// between a mod's instances.
pub const MAIN_INSTANCE: &str = "main";

/// The instance that serves the frames hooks, started for a mod that
/// declares one; a mod may not name a worker so.
pub const FRAMES_INSTANCE: &str = "frames";

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hook {
    FramesIn,
    Events,
    BuildView,
    #[serde(rename = "draw_hud")]
    Hud,
    RawInput,
    FilterInput,
    LocalPlayer,
    FramesOut,
    BlockCache,
    ItemTooltip,
    Screens,
    Interaction,
    Chat,
    Sound,
}

impl Hook {
    pub const ALL: [Self; 14] = [
        Self::FramesIn,
        Self::Events,
        Self::BuildView,
        Self::Hud,
        Self::RawInput,
        Self::FilterInput,
        Self::LocalPlayer,
        Self::FramesOut,
        Self::BlockCache,
        Self::ItemTooltip,
        Self::Screens,
        Self::Interaction,
        Self::Chat,
        Self::Sound,
    ];

    /// The name the manifest's `hooks` list uses.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::FramesIn => "frames_in",
            Self::Events => "events",
            Self::BuildView => "build_view",
            Self::Hud => "draw_hud",
            Self::RawInput => "raw_input",
            Self::FilterInput => "filter_input",
            Self::LocalPlayer => "local_player",
            Self::FramesOut => "frames_out",
            Self::BlockCache => "block_cache",
            Self::ItemTooltip => "item_tooltip",
            Self::Screens => "screens",
            Self::Interaction => "interaction",
            Self::Chat => "chat",
            Self::Sound => "sound",
        }
    }
}

impl FromStr for Hook {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|hook| hook.name() == name)
            .ok_or_else(|| format!("unknown hook {name:?}"))
    }
}

/// The key of a `priority` entry that applies to every hook without its own.
pub const DEFAULT_PRIORITY_KEY: &str = "default";

/// How early a mod runs in a hook's chain: higher runs first. The manifest
/// sets `default` and an entry per hook; the player's `mod-order.json` uses
/// the same shape.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Priority {
    pub default: Option<i32>,
    pub hooks: HashMap<Hook, i32>,
}

impl Priority {
    #[must_use]
    pub fn hook(&self, hook: Hook) -> Option<i32> {
        self.hooks.get(&hook).copied()
    }
}

impl<'de> Deserialize<'de> for Priority {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut priority = Self::default();
        for (key, value) in BTreeMap::<String, i32>::deserialize(deserializer)? {
            if key == DEFAULT_PRIORITY_KEY {
                priority.default = Some(value);
            } else {
                let hook = key
                    .parse()
                    .map_err(|e: String| serde::de::Error::custom(format!("priority: {e}")))?;
                priority.hooks.insert(hook, value);
            }
        }
        Ok(priority)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
pub enum Capability {
    #[serde(rename = "audio.capture")]
    AudioCapture,
    #[serde(rename = "video.capture")]
    VideoCapture,
    #[serde(rename = "audio.playback")]
    AudioPlayback,
    #[serde(rename = "network.server")]
    NetworkServer,
    #[serde(rename = "network.host")]
    NetworkHost,
    #[serde(rename = "files.pick")]
    FilesPick,
}

impl Capability {
    pub const ALL: [Self; 6] = [
        Self::AudioCapture,
        Self::VideoCapture,
        Self::AudioPlayback,
        Self::NetworkServer,
        Self::NetworkHost,
        Self::FilesPick,
    ];

    /// The name a manifest and `mod-grants.json` use.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::AudioCapture => "audio.capture",
            Self::VideoCapture => "video.capture",
            Self::AudioPlayback => "audio.playback",
            Self::NetworkServer => "network.server",
            Self::NetworkHost => "network.host",
            Self::FilesPick => "files.pick",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|capability| capability.name() == name)
    }

    /// Whether the player is asked before the mod first gets it. Playback and
    /// the file picker need no prompt: the game's volume applies, and the
    /// system dialog is the player's choice.
    #[must_use]
    pub const fn asks_consent(self) -> bool {
        !matches!(self, Self::AudioPlayback | Self::FilesPick)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionRange(VersionReq);

impl VersionRange {
    #[must_use]
    pub fn matches(&self, version: &Version) -> bool {
        self.0.matches(version)
    }
}

impl fmt::Display for VersionRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for VersionRange {
    type Err = semver::Error;

    /// Comparators may be separated by spaces (`>=1.0 <2`) as well as commas.
    fn from_str(range: &str) -> Result<Self, Self::Err> {
        if range.contains(',') {
            VersionReq::parse(range)
        } else {
            VersionReq::parse(&range.split_whitespace().collect::<Vec<_>>().join(", "))
        }
        .map(Self)
    }
}

impl<'de> Deserialize<'de> for VersionRange {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let range = String::deserialize(deserializer)?;
        range
            .parse()
            .map_err(|e| serde::de::Error::custom(format!("invalid version range {range:?}: {e}")))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct KeybindDecl {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub default: Option<String>,
    pub category: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerRequirement {
    pub requires: bool,
    pub namespace: String,
    /// The custom payload channels the mod uses, by path under `namespace`.
    #[serde(default)]
    pub channels: Vec<String>,
}

impl ServerRequirement {
    /// The full id of one of the channels, `copperworks:pipes`.
    #[must_use]
    pub fn channel_id(&self, path: &str) -> String {
        format!("{}:{path}", self.namespace)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub schema_version: u32,
    pub id: String,
    pub version: Version,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub depends: BTreeMap<String, VersionRange>,
    #[serde(default)]
    pub suggests: BTreeMap<String, VersionRange>,
    #[serde(default)]
    pub wasm: Option<String>,
    #[serde(default)]
    pub hooks: Vec<Hook>,
    #[serde(default)]
    pub keybinds: Vec<KeybindDecl>,
    #[serde(default)]
    pub server: Option<ServerRequirement>,
    #[serde(default)]
    pub capabilities: Vec<Capability>,
    #[serde(default)]
    pub settings: Vec<SettingDecl>,
    #[serde(default)]
    pub priority: Priority,
    #[serde(default)]
    pub state: Vec<StateDecl>,
    /// Extra instances of the mod, each on a thread of its own.
    #[serde(default)]
    pub workers: Vec<String>,
    /// The mod may bind the blocks of other mods to a server's state ids.
    #[serde(default)]
    pub bridge: bool,
    /// How long the connection waits for the mod's verdict on a frame, in
    /// milliseconds, when the mod has a frames hook.
    #[serde(default)]
    pub frame_timeout_ms: Option<u32>,
}

#[derive(Debug, Error)]
pub enum ManifestError {
    #[error("invalid manifest: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported schemaVersion {0}")]
    UnsupportedSchema(u32),
    #[error("invalid id {0:?}")]
    InvalidId(String),
    #[error("{0:?} is both required and suggested")]
    DependencyConflict(String),
    #[error("invalid wasm path {0:?}")]
    InvalidWasmPath(String),
    #[error("hooks are declared without a wasm entry")]
    HooksWithoutWasm,
    #[error("a bridge needs a wasm entry")]
    BridgeWithoutWasm,
    #[error("frameTimeoutMs must be 1 to {MAX_FRAME_TIMEOUT_MS} and needs a frames hook")]
    InvalidFrameTimeout,
    #[error("duplicate hook {0:?}")]
    DuplicateHook(Hook),
    #[error("priority for hook {0:?} which the mod does not declare")]
    PriorityForUndeclaredHook(Hook),
    #[error("duplicate capability {0:?}")]
    DuplicateCapability(Capability),
    #[error("duplicate keybind {0:?}")]
    DuplicateKeybind(String),
    #[error("duplicate setting {0:?}")]
    DuplicateSetting(String),
    #[error("more than {MAX_SETTINGS} settings")]
    TooManySettings,
    #[error("setting {id:?} {reason}")]
    InvalidSetting { id: String, reason: String },
    #[error("duplicate server channel {0:?}")]
    DuplicateChannel(String),
    #[error("more than {MAX_CHANNELS} server channels")]
    TooManyChannels,
    #[error("duplicate worker {0:?}")]
    DuplicateWorker(String),
    #[error("more than {MAX_WORKERS} workers")]
    TooManyWorkers,
    #[error("workers need a wasm entry")]
    WorkersWithoutWasm,
    #[error("duplicate state segment {0:?}")]
    DuplicateState(String),
    #[error("more than {MAX_SEGMENTS} state segments")]
    TooManySegments,
    #[error("state segment {segment:?} {reason}")]
    InvalidState { segment: String, reason: String },
    #[error("state segments need a wasm entry")]
    StateWithoutWasm,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SchemaProbe {
    schema_version: u32,
}

impl Manifest {
    pub fn parse(json: &str) -> Result<Self, ManifestError> {
        let probe: SchemaProbe = serde_json::from_str(json)?;
        if probe.schema_version != SCHEMA_VERSION {
            return Err(ManifestError::UnsupportedSchema(probe.schema_version));
        }
        let manifest: Self = serde_json::from_str(json)?;
        manifest.validate()?;
        Ok(manifest)
    }

    #[must_use]
    pub fn declares(&self, hook: Hook) -> bool {
        self.hooks.contains(&hook)
    }

    #[must_use]
    pub fn has_frames_hook(&self) -> bool {
        self.declares(Hook::FramesIn) || self.declares(Hook::FramesOut)
    }

    /// How long the connection waits for this mod's verdict on a frame.
    #[must_use]
    pub fn frame_timeout(&self) -> Duration {
        self.frame_timeout_ms.map_or(DEFAULT_FRAME_TIMEOUT, |ms| {
            Duration::from_millis(u64::from(ms))
        })
    }

    /// The worker instances to start: the declared ones, and the `frames`
    /// instance for a mod with a frames hook.
    #[must_use]
    pub fn worker_instances(&self) -> Vec<String> {
        let frames = self.has_frames_hook();
        self.workers
            .iter()
            .cloned()
            .chain(frames.then(|| FRAMES_INSTANCE.to_owned()))
            .collect()
    }

    #[must_use]
    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }

    fn validate(&self) -> Result<(), ManifestError> {
        check_id(&self.id, false)?;
        for dependency in self.depends.keys().chain(self.suggests.keys()) {
            check_id(dependency, true)?;
        }
        if let Some(both) = self.depends.keys().find(|d| self.suggests.contains_key(*d)) {
            return Err(ManifestError::DependencyConflict(both.clone()));
        }
        match &self.wasm {
            Some(path) if !is_relative_path(path) => {
                return Err(ManifestError::InvalidWasmPath(path.clone()));
            }
            None if !self.hooks.is_empty() => return Err(ManifestError::HooksWithoutWasm),
            _ => {}
        }
        let mut hooks = HashSet::new();
        if let Some(hook) = self.hooks.iter().find(|h| !hooks.insert(**h)) {
            return Err(ManifestError::DuplicateHook(*hook));
        }
        if let Some(hook) = Hook::ALL
            .into_iter()
            .find(|hook| self.priority.hook(*hook).is_some() && !self.declares(*hook))
        {
            return Err(ManifestError::PriorityForUndeclaredHook(hook));
        }
        if let Some(timeout) = self.frame_timeout_ms
            && !((1..=MAX_FRAME_TIMEOUT_MS).contains(&timeout) && self.has_frames_hook())
        {
            return Err(ManifestError::InvalidFrameTimeout);
        }
        let mut capabilities = HashSet::new();
        if let Some(capability) = self.capabilities.iter().find(|c| !capabilities.insert(**c)) {
            return Err(ManifestError::DuplicateCapability(*capability));
        }
        let mut keybinds = HashSet::new();
        for keybind in &self.keybinds {
            check_id(&keybind.id, false)?;
            if !keybinds.insert(keybind.id.as_str()) {
                return Err(ManifestError::DuplicateKeybind(keybind.id.clone()));
            }
        }
        if self.settings.len() > MAX_SETTINGS {
            return Err(ManifestError::TooManySettings);
        }
        let mut settings = HashSet::new();
        for setting in &self.settings {
            check_id(&setting.id, false)?;
            if !settings.insert(setting.id.as_str()) {
                return Err(ManifestError::DuplicateSetting(setting.id.clone()));
            }
            setting
                .validate()
                .map_err(|reason| ManifestError::InvalidSetting {
                    id: setting.id.clone(),
                    reason,
                })?;
        }
        if let Some(server) = &self.server {
            check_id(&server.namespace, false)?;
            if server.channels.len() > MAX_CHANNELS {
                return Err(ManifestError::TooManyChannels);
            }
            let mut channels = HashSet::new();
            for channel in &server.channels {
                check_channel(channel)?;
                if !channels.insert(channel.as_str()) {
                    return Err(ManifestError::DuplicateChannel(channel.clone()));
                }
            }
        }
        self.validate_instances()
    }

    fn validate_instances(&self) -> Result<(), ManifestError> {
        if self.wasm.is_none() {
            if self.bridge {
                return Err(ManifestError::BridgeWithoutWasm);
            }
            if !self.workers.is_empty() {
                return Err(ManifestError::WorkersWithoutWasm);
            }
            if !self.state.is_empty() {
                return Err(ManifestError::StateWithoutWasm);
            }
        }
        if self.workers.len() > MAX_WORKERS {
            return Err(ManifestError::TooManyWorkers);
        }
        let mut workers = HashSet::new();
        for worker in &self.workers {
            check_id(worker, false)?;
            if worker == MAIN_INSTANCE
                || worker == FRAMES_INSTANCE
                || !workers.insert(worker.as_str())
            {
                return Err(ManifestError::DuplicateWorker(worker.clone()));
            }
        }
        if self.state.len() > MAX_SEGMENTS {
            return Err(ManifestError::TooManySegments);
        }
        let mut segments = HashSet::new();
        for segment in &self.state {
            check_id(&segment.name, false)?;
            if !segments.insert(segment.name.as_str()) {
                return Err(ManifestError::DuplicateState(segment.name.clone()));
            }
            let invalid = |reason: &str| ManifestError::InvalidState {
                segment: segment.name.clone(),
                reason: reason.to_owned(),
            };
            if segment.layout.is_empty() {
                return Err(invalid("has no fields"));
            }
            if segment.layout.len() > MAX_FIELDS {
                return Err(invalid("has too many fields"));
            }
            let mut fields = HashSet::new();
            for field in &segment.layout {
                if !is_field_name(&field.name) {
                    return Err(invalid(&format!(
                        "has the invalid field name {:?}",
                        field.name
                    )));
                }
                if !fields.insert(field.name.as_str()) {
                    return Err(invalid(&format!("has the field {:?} twice", field.name)));
                }
            }
            if segment.max_size() > MAX_SEGMENT_BYTES {
                return Err(invalid("can hold more than 256 KiB"));
            }
        }
        Ok(())
    }
}

fn check_id(id: &str, allow_hyphen: bool) -> Result<(), ManifestError> {
    let mut chars = id.chars();
    let valid = (2..=64).contains(&id.len())
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || (allow_hyphen && c == '-')
        });
    if valid {
        Ok(())
    } else {
        Err(ManifestError::InvalidId(id.to_owned()))
    }
}

/// A channel path is an identifier path: slash separated ids, such as
/// `registry/sync/direct`.
fn check_channel(channel: &str) -> Result<(), ManifestError> {
    if channel.split('/').all(is_channel_segment) {
        check_id(&channel.replace('/', "_"), false)
    } else {
        Err(ManifestError::InvalidId(channel.to_owned()))
    }
}

fn is_channel_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn is_field_name(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= 64
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn is_relative_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with(['/', '\\'])
        && !path.contains(':')
        && path
            .split(['/', '\\'])
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hook_names_match_the_manifest_spelling() {
        for hook in Hook::ALL {
            let parsed: Hook = serde_json::from_str(&format!("\"{}\"", hook.name())).unwrap();
            assert_eq!(parsed, hook);
            assert_eq!(hook.name().parse(), Ok(hook));
        }
        assert!("build_viw".parse::<Hook>().is_err());
    }

    const FREECAM: &str = r#"{
        "schemaVersion": 1,
        "id": "freecam",
        "version": "1.0.0",
        "name": "Freecam",
        "depends": { "pomme-api": "1.*" },
        "wasm": "mod.wasm",
        "hooks": ["build_view", "filter_input"],
        "keybinds": [{ "id": "toggle", "default": "F6", "category": "freecam" }]
    }"#;

    const COPPERWORKS: &str = r#"{
        "schemaVersion": 1,
        "id": "copperworks",
        "version": "0.3.0",
        "depends": { "pomme-api": "1.*", "fabric-bridge": ">=1.0" },
        "suggests": { "other_mod": ">=0.3 <1" },
        "wasm": "mod.wasm",
        "hooks": ["draw_hud", "block_cache"],
        "server": { "requires": true, "namespace": "copperworks" },
        "capabilities": ["audio.capture", "network.server"]
    }"#;

    fn with(json: &str, from: &str, to: &str) -> Result<Manifest, ManifestError> {
        Manifest::parse(&json.replace(from, to))
    }

    #[test]
    fn parses_a_qol_manifest() {
        let manifest = Manifest::parse(FREECAM).unwrap();
        assert_eq!(manifest.id, "freecam");
        assert_eq!(manifest.display_name(), "Freecam");
        assert_eq!(manifest.hooks, [Hook::BuildView, Hook::FilterInput]);
        assert!(manifest.declares(Hook::BuildView));
        assert!(!manifest.declares(Hook::Events));
        assert_eq!(manifest.keybinds[0].default.as_deref(), Some("F6"));
        assert!(manifest.depends["pomme-api"].matches(&Version::new(1, 4, 0)));
        assert!(!manifest.depends["pomme-api"].matches(&Version::new(2, 0, 0)));
    }

    #[test]
    fn parses_a_content_manifest() {
        let manifest = Manifest::parse(COPPERWORKS).unwrap();
        assert_eq!(manifest.display_name(), "copperworks");
        assert_eq!(manifest.hooks, [Hook::Hud, Hook::BlockCache]);
        assert_eq!(
            manifest.capabilities,
            [Capability::AudioCapture, Capability::NetworkServer]
        );
        let server = manifest.server.as_ref().unwrap();
        assert!(server.requires);
        assert_eq!(server.namespace, "copperworks");
    }

    #[test]
    fn space_separated_ranges_are_conjunctions() {
        let suggested = &Manifest::parse(COPPERWORKS).unwrap().suggests["other_mod"];
        assert!(suggested.matches(&Version::new(0, 5, 0)));
        assert!(!suggested.matches(&Version::new(0, 2, 0)));
        assert!(!suggested.matches(&Version::new(1, 0, 0)));
        assert!("".parse::<VersionRange>().is_err());
    }

    #[test]
    fn rejects_unknown_schema_before_other_fields() {
        let err = Manifest::parse(r#"{"schemaVersion": 2, "unknown": 1}"#).unwrap_err();
        assert!(matches!(err, ManifestError::UnsupportedSchema(2)));
    }

    #[test]
    fn rejects_unknown_hook_and_capability() {
        assert!(matches!(
            with(FREECAM, "filter_input", "teleport").unwrap_err(),
            ManifestError::Json(_)
        ));
        assert!(matches!(
            with(COPPERWORKS, "audio.capture", "root").unwrap_err(),
            ManifestError::Json(_)
        ));
    }

    #[test]
    fn rejects_invalid_ids_versions_and_ranges() {
        for id in ["Freecam", "f", "free cam", "1cam", "free-cam"] {
            let err = with(FREECAM, r#""id": "freecam""#, &format!(r#""id": "{id}""#));
            assert!(
                matches!(err.unwrap_err(), ManifestError::InvalidId(_)),
                "{id}"
            );
        }
        assert!(with(FREECAM, "1.0.0", "one").is_err());
        assert!(with(FREECAM, "1.*", "nonsense").is_err());
        let bad_dependency = with(FREECAM, "pomme-api", "Pomme Api");
        assert!(matches!(
            bad_dependency.unwrap_err(),
            ManifestError::InvalidId(_)
        ));
    }

    #[test]
    fn rejects_bad_wasm_paths_and_hooks_without_wasm() {
        for path in ["/mod.wasm", "../mod.wasm", "a//b.wasm", "C:\\mod.wasm", ""] {
            let err = with(FREECAM, r#""mod.wasm""#, &format!("{path:?}"));
            assert!(
                matches!(err.unwrap_err(), ManifestError::InvalidWasmPath(_)),
                "{path}"
            );
        }
        let err = with(FREECAM, r#""wasm": "mod.wasm","#, "");
        assert!(matches!(err.unwrap_err(), ManifestError::HooksWithoutWasm));
    }

    #[test]
    fn rejects_duplicates_and_conflicts() {
        let err = with(FREECAM, r#""filter_input""#, r#""build_view""#);
        assert!(matches!(
            err.unwrap_err(),
            ManifestError::DuplicateHook(Hook::BuildView)
        ));
        let err = with(COPPERWORKS, r#""network.server""#, r#""audio.capture""#);
        assert!(matches!(
            err.unwrap_err(),
            ManifestError::DuplicateCapability(Capability::AudioCapture)
        ));
        let err = with(
            FREECAM,
            r#"[{ "id": "toggle""#,
            r#"[{ "id": "toggle", "category": "x" }, { "id": "toggle""#,
        );
        assert!(matches!(
            err.unwrap_err(),
            ManifestError::DuplicateKeybind(_)
        ));
        let err = with(COPPERWORKS, "other_mod", "fabric-bridge");
        assert!(matches!(
            err.unwrap_err(),
            ManifestError::DependencyConflict(_)
        ));
    }

    const WITH_SETTINGS: &str = r#"{
        "schemaVersion": 1,
        "id": "tuner",
        "version": "1.0.0",
        "settings": [
            {"id": "speed", "type": "float", "default": 0.5, "min": 0.1, "max": 4, "label": "Speed", "category": "Camera"},
            {"id": "mode", "type": "enum", "default": "a", "values": ["a", "b"]}
        ],
        "keybinds": [{ "id": "toggle", "name": "Toggle tuner", "default": "F6", "category": "tuner" }]
    }"#;

    #[test]
    fn settings_and_keybind_names_are_read_without_wasm() {
        let manifest = Manifest::parse(WITH_SETTINGS).unwrap();
        assert_eq!(manifest.settings.len(), 2);
        assert_eq!(manifest.settings[0].label(), "Speed");
        assert_eq!(manifest.keybinds[0].name.as_deref(), Some("Toggle tuner"));
    }

    #[test]
    fn rejects_bad_settings() {
        let err = with(WITH_SETTINGS, r#""id": "mode""#, r#""id": "speed""#);
        assert!(matches!(
            err.unwrap_err(),
            ManifestError::DuplicateSetting(_)
        ));
        let err = with(WITH_SETTINGS, r#""id": "mode""#, r#""id": "Mode""#);
        assert!(matches!(err.unwrap_err(), ManifestError::InvalidId(_)));
        let err = with(WITH_SETTINGS, r#""default": 0.5"#, r#""default": 9"#);
        assert!(matches!(
            err.unwrap_err(),
            ManifestError::InvalidSetting { .. }
        ));
        let err = with(WITH_SETTINGS, r#""type": "enum""#, r#""type": "color""#);
        assert!(matches!(err.unwrap_err(), ManifestError::Json(_)));
    }

    fn frames_manifest(extra: &str) -> Result<Manifest, ManifestError> {
        Manifest::parse(&format!(
            r#"{{"schemaVersion": 1, "id": "tap", "version": "1.0.0", "wasm": "tap.wasm",
            "hooks": ["frames_in"] {extra}}}"#
        ))
    }

    #[test]
    fn the_frame_timeout_defaults_and_is_bounded() {
        assert_eq!(
            frames_manifest("").unwrap().frame_timeout(),
            DEFAULT_FRAME_TIMEOUT
        );
        let slow = frames_manifest(r#", "frameTimeoutMs": 250"#).unwrap();
        assert_eq!(slow.frame_timeout(), Duration::from_millis(250));
        for bad in ["0", "30001"] {
            let err = frames_manifest(&format!(r#", "frameTimeoutMs": {bad}"#));
            assert!(matches!(err, Err(ManifestError::InvalidFrameTimeout)));
        }
        let err = Manifest::parse(
            r#"{"schemaVersion": 1, "id": "tap", "version": "1.0.0", "frameTimeoutMs": 5}"#,
        );
        assert!(matches!(err, Err(ManifestError::InvalidFrameTimeout)));
    }

    #[test]
    fn rejects_invalid_server_namespace() {
        let err = with(
            COPPERWORKS,
            r#""namespace": "copperworks""#,
            r#""namespace": "Bad""#,
        );
        assert!(matches!(err.unwrap_err(), ManifestError::InvalidId(_)));
    }

    #[test]
    fn priority_has_a_default_and_an_entry_per_hook() {
        let manifest = with(
            FREECAM,
            r#""hooks": ["build_view", "filter_input"],"#,
            r#""hooks": ["build_view", "filter_input"], "priority": {"default": -5, "build_view": 100},"#,
        )
        .unwrap();
        assert_eq!(manifest.priority.default, Some(-5));
        assert_eq!(manifest.priority.hook(Hook::BuildView), Some(100));
        assert_eq!(manifest.priority.hook(Hook::FilterInput), None);
        assert_eq!(
            Manifest::parse(FREECAM).unwrap().priority,
            Priority::default()
        );
    }

    #[test]
    fn bad_priorities_are_rejected() {
        let hooks = r#""hooks": ["build_view", "filter_input"],"#;
        for priority in [
            r#"{"build_viw": 1}"#,
            r#"{"events": 1}"#,
            r#"{"default": 1.5}"#,
            r#"{"default": "high"}"#,
            r#"{"default": 2147483648}"#,
            r#"{"build_view": null}"#,
            "3",
        ] {
            let json = format!(r#"{hooks} "priority": {priority},"#);
            assert!(with(FREECAM, hooks, &json).is_err(), "{priority}");
        }
        assert!(matches!(
            with(
                FREECAM,
                hooks,
                r#""hooks": ["build_view"], "priority": {"filter_input": 1},"#
            ),
            Err(ManifestError::PriorityForUndeclaredHook(Hook::FilterInput))
        ));
        let extreme =
            format!(r#"{hooks} "priority": {{"default": -2147483648, "build_view": 2147483647}},"#);
        assert!(with(FREECAM, hooks, &extreme).is_ok());
    }

    fn with_extra(extra: &str) -> Result<Manifest, ManifestError> {
        Manifest::parse(&format!(
            r#"{{"schemaVersion":1,"id":"mm","version":"1.0.0","wasm":"mod.wasm"{extra}}}"#
        ))
    }

    #[test]
    fn server_channels_are_paths_under_the_namespace() {
        let manifest = with_extra(
            r#","server":{"requires":true,"namespace":"copperworks","channels":["pipes","ping"]}"#,
        )
        .unwrap();
        let server = manifest.server.unwrap();
        assert_eq!(server.channel_id("pipes"), "copperworks:pipes");
        let dup =
            with_extra(r#","server":{"requires":false,"namespace":"cw","channels":["a_b","a_b"]}"#);
        assert!(matches!(dup, Err(ManifestError::DuplicateChannel(_))));
        let bad = with_extra(r#","server":{"requires":false,"namespace":"cw","channels":["A"]}"#);
        assert!(matches!(bad, Err(ManifestError::InvalidId(_))));
        let nested = with_extra(
            r#","server":{"requires":false,"namespace":"fabric","channels":["registry/sync/direct"]}"#,
        )
        .unwrap();
        assert_eq!(
            nested.server.unwrap().channel_id("registry/sync/direct"),
            "fabric:registry/sync/direct"
        );
        for path in ["/sync", "sync/", "a//b", "a/B", "a b"] {
            let json = format!(
                r#","server":{{"requires":false,"namespace":"cw","channels":["{path}"]}}"#
            );
            assert!(with_extra(&json).is_err(), "{path}");
        }
        let many: Vec<String> = (0..=MAX_CHANNELS).map(|n| format!("\"c{n}\"")).collect();
        let too_many = with_extra(&format!(
            r#","server":{{"requires":false,"namespace":"cw","channels":[{}]}}"#,
            many.join(",")
        ));
        assert!(matches!(too_many, Err(ManifestError::TooManyChannels)));
        assert!(
            with_extra(r#","server":{"requires":true,"namespace":"cw","channel":[]}"#).is_err()
        );
    }

    #[test]
    fn workers_and_state_need_valid_unique_names() {
        let ok = with_extra(
            r#","workers":["voice"],"state":[{"name":"camera","persist":true,"layout":[["x","f64"],["on","bool"]]}]"#,
        )
        .unwrap();
        assert_eq!(ok.workers, ["voice"]);
        assert!(ok.state[0].persist);
        for (extra, check) in [
            (r#","workers":["voice","voice"]"#, "duplicate worker"),
            (r#","workers":["main"]"#, "duplicate worker"),
            (r#","workers":["Bad"]"#, "invalid id"),
            (r#","state":[{"name":"seg","layout":[]}]"#, "has no fields"),
            (
                r#","state":[{"name":"seg","layout":[["x","u8"],["x","u8"]]}]"#,
                "twice",
            ),
            (
                r#","state":[{"name":"seg","layout":[["X","u8"]]}]"#,
                "invalid field name",
            ),
            (
                r#","state":[{"name":"seg","layout":[["x","u8"]]},{"name":"seg","layout":[["x","u8"]]}]"#,
                "duplicate state",
            ),
            (
                r#","state":[{"name":"seg","layout":[["a","bytes"],["b","bytes"],["c","bytes"],["d","bytes"],["e","bytes"]]}]"#,
                "256 KiB",
            ),
        ] {
            let error = with_extra(extra).unwrap_err().to_string();
            assert!(error.contains(check), "{extra}: {error}");
        }
        let without_wasm =
            Manifest::parse(r#"{"schemaVersion":1,"id":"mm","version":"1.0.0","workers":["w"]}"#);
        assert!(matches!(
            without_wasm,
            Err(ManifestError::WorkersWithoutWasm)
        ));
    }
}
