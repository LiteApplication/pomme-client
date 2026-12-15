//! The interactions an `interaction` mod may cancel before the client acts
//! on them.

use wasmtime::component::{ComponentType, Lift, Lower};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ComponentType, Lift, Lower)]
#[component(enum)]
#[repr(u8)]
pub enum Hand {
    #[component(name = "main-hand")]
    MainHand,
    #[component(name = "off-hand")]
    OffHand,
}

/// A block face, named `down`, `up`, `north`, `south`, `west` or `east`.
#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct BlockTarget {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub face: String,
    pub block: String,
    pub inside: bool,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct EntityTarget {
    pub id: i32,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct UseBlockEvent {
    pub target: BlockTarget,
    pub hand: Hand,
    pub item: Option<String>,
}

/// `x, y, z` is where the block would go.
#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct PlaceBlockEvent {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub face: String,
    pub hand: Hand,
    pub item: String,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct UseItemEvent {
    pub hand: Hand,
    pub item: Option<String>,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct UseEntityEvent {
    pub target: EntityTarget,
    pub hand: Hand,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(variant)]
pub enum Interaction {
    #[component(name = "attack-block")]
    AttackBlock(BlockTarget),
    #[component(name = "use-block")]
    UseBlock(UseBlockEvent),
    #[component(name = "place-block")]
    PlaceBlock(PlaceBlockEvent),
    #[component(name = "use-item")]
    UseItem(UseItemEvent),
    #[component(name = "attack-entity")]
    AttackEntity(EntityTarget),
    #[component(name = "use-entity")]
    UseEntity(UseEntityEvent),
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub(crate) struct InteractCall {
    pub interaction: Interaction,
    #[component(name = "cancelled-by")]
    pub cancelled_by: Option<String>,
}
