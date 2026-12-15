use wasmtime::component::{ComponentType, Lift, Lower};

/// A chat line, as plain text.
#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct ChatMessage {
    pub text: String,
    pub sender: Option<String>,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct BlockChange {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub block: String,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct EntitySpawn {
    pub id: i32,
    pub kind: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct PlayerHealth {
    pub health: f32,
    pub food: u32,
    pub saturation: f32,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct PlayerExperience {
    pub progress: f32,
    pub level: i32,
}

/// What a `Hook::Events` mod is told. The events the client has not applied
/// yet (see `cancelable`) can be cancelled; the others are told after the
/// fact, or are applied whatever a mod answers, and are only observed.
#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(variant)]
pub enum ModEvent {
    #[component(name = "chat-message")]
    ChatMessage(ChatMessage),
    #[component(name = "block-changes")]
    BlockChanges(Vec<BlockChange>),
    #[component(name = "entity-spawned")]
    EntitySpawned(EntitySpawn),
    #[component(name = "entities-removed")]
    EntitiesRemoved(Vec<i32>),
    #[component(name = "player-health")]
    PlayerHealth(PlayerHealth),
    #[component(name = "player-experience")]
    PlayerExperience(PlayerExperience),
    #[component(name = "game-mode-changed")]
    GameModeChanged(u8),
    #[component(name = "dimension-changed")]
    DimensionChanged(String),
    #[component(name = "screen-opened")]
    ScreenOpened(String),
    #[component(name = "screen-closed")]
    ScreenClosed(String),
}

impl ModEvent {
    /// Whether a mod's `cancel` stops the client from applying the event,
    /// which it can do without leaving the client inconsistent: the update is
    /// never applied, so there is nothing to roll back.
    ///
    /// The others are only observed. `ChatMessage` is cancelled by the `chat`
    /// hook, which can also rewrite it. `EntitiesRemoved` would leave an entity
    /// the server removed in the world. `PlayerHealth` drives the death and
    /// respawn flow and the food rules, and `GameModeChanged` and
    /// `DimensionChanged` drive the abilities and the world swap. The screen
    /// events report what the player already did.
    #[must_use]
    pub const fn cancelable(&self) -> bool {
        matches!(
            self,
            Self::BlockChanges(_) | Self::EntitySpawned(_) | Self::PlayerExperience(_)
        )
    }
}

/// What `on-event` is called with: the event, and the mod that cancelled it
/// before this one, if one did.
#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct EventCall {
    pub event: ModEvent,
    #[component(name = "cancelled-by")]
    pub cancelled_by: Option<String>,
}
