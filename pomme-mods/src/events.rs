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

/// What a `Hook::Events` mod is told, observed only: the mod cannot change
/// or cancel it.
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
