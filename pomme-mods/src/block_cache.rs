use wasmtime::component::{ComponentType, Lift, Lower};

/// The offsets of `CacheQuery::diagonals`: edge neighbours, then corners.
pub const DIAGONALS: [[i32; 3]; 20] = diagonal_offsets();

const fn diagonal_offsets() -> [[i32; 3]; 20] {
    let mut offsets = [[0; 3]; 20];
    let mut count = 0;
    let mut nonzero = 2;
    while nonzero <= 3 {
        let mut cell = 0;
        while cell < 27 {
            let offset = [cell / 9 - 1, cell / 3 % 3 - 1, cell % 3 - 1];
            let touched =
                (offset[0] != 0) as i32 + (offset[1] != 0) as i32 + (offset[2] != 0) as i32;
            if touched == nonzero {
                offsets[count] = offset;
                count += 1;
            }
            cell += 1;
        }
        nonzero += 1;
    }
    offsets
}

/// A block next to the one whose cache is computed.
#[derive(Debug, Clone, PartialEq, Eq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct Neighbour {
    pub block: String,
    pub properties: Vec<(String, String)>,
}

/// What a mod sees of a position to compute the cache of the block there.
/// `neighbours` run down, up, north, south, west, east; `diagonals` are the 12
/// blocks that share an edge then the 8 that share a corner, each in order of
/// x, then y, then z offset from -1 to 1 (see `DIAGONALS`); `None` is a block
/// in a chunk that is not loaded.
#[derive(Debug, Clone, PartialEq, Eq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct CacheQuery {
    pub block: String,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub properties: Vec<(String, String)>,
    pub neighbours: Vec<Option<Neighbour>>,
    pub diagonals: Vec<Option<Neighbour>>,
    #[component(name = "block-entity")]
    pub block_entity: Option<String>,
}
