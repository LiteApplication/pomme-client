use wasmtime::component::{ComponentType, Lift, Lower};

/// A block next to the one whose cache is computed.
#[derive(Debug, Clone, PartialEq, Eq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct Neighbour {
    pub block: String,
    pub properties: Vec<(String, String)>,
}

/// What a mod sees of a position to compute the cache of the block there.
/// `neighbours` run down, up, north, south, west, east; `None` is a block in a
/// chunk that is not loaded.
#[derive(Debug, Clone, PartialEq, Eq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct CacheQuery {
    pub block: String,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub properties: Vec<(String, String)>,
    pub neighbours: Vec<Option<Neighbour>>,
    #[component(name = "block-entity")]
    pub block_entity: Option<String>,
}
