//! Cached values of the mod's blocks. A block file declares `cache` fields,
//! `mod_main!` turns them into `blocks::<id>::State`, and a `#[block(<id>)]`
//! function computes that state for one position from what is around it. The
//! game calls it when the block is placed, loaded, or one of the things the
//! block file lists under `invalidate_on` changes, and draws the block with
//! the answer. Needs the `block_cache` hook.

use crate::bindings::exports::pomme::mods::block_handler::{CacheQuery, Neighbour};

mirror! {
    crate::bindings::exports::pomme::mods::block_handler::CacheValue =>
    #[derive(Debug, Clone, PartialEq)]
    pub enum CacheValue {
        Flag(value: bool),
        Number(value: u32),
        Choice(value: String),
    }
}

/// A side of a block, in the order the game lists a block's neighbours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

/// The offsets of the blocks that share an edge, then a corner, with the one
/// being computed, in the order `BlockQuery::diagonal` finds them.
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

impl Face {
    pub const ALL: [Self; 6] = [
        Self::Down,
        Self::Up,
        Self::North,
        Self::South,
        Self::West,
        Self::East,
    ];

    fn index(self) -> usize {
        self as usize
    }
}

/// The block next to the one being computed. Vanilla blocks are named without
/// a namespace (`stone`), a mod's blocks with it (`pipes:pipe`).
#[derive(Debug, Clone, Copy)]
pub struct NeighbourBlock<'a> {
    neighbour: &'a Neighbour,
}

impl<'a> NeighbourBlock<'a> {
    #[must_use]
    pub fn block(&self) -> &'a str {
        &self.neighbour.block
    }

    /// Whether it is the block named `name`, with or without `minecraft:`.
    #[must_use]
    pub fn is(&self, name: &str) -> bool {
        self.neighbour.block == name.strip_prefix("minecraft:").unwrap_or(name)
    }

    #[must_use]
    pub fn property(&self, name: &str) -> Option<&'a str> {
        property(&self.neighbour.properties, name)
    }
}

fn property<'a>(properties: &'a [(String, String)], name: &str) -> Option<&'a str> {
    properties
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// One block position to compute the cache of.
#[derive(Debug)]
pub struct BlockQuery {
    query: CacheQuery,
}

impl BlockQuery {
    pub(crate) fn new(query: CacheQuery) -> Self {
        Self { query }
    }

    /// The block's name, `<mod id>:<block id>`.
    #[must_use]
    pub fn block(&self) -> &str {
        &self.query.block
    }

    #[must_use]
    pub fn pos(&self) -> [i32; 3] {
        [self.query.x, self.query.y, self.query.z]
    }

    /// The value of one of the block's own properties.
    #[must_use]
    pub fn property(&self, name: &str) -> Option<&str> {
        property(&self.query.properties, name)
    }

    /// The block on a side; none when that column is not loaded.
    #[must_use]
    pub fn neighbour(&self, face: Face) -> Option<NeighbourBlock<'_>> {
        let neighbour = self.query.neighbours.get(face.index())?.as_ref()?;
        Some(NeighbourBlock { neighbour })
    }

    /// The block at an edge or corner offset (two or three of x, y and z
    /// are -1 or 1); none when that column is not loaded or the offset is not
    /// a diagonal.
    #[must_use]
    pub fn diagonal(&self, offset: [i32; 3]) -> Option<NeighbourBlock<'_>> {
        let index = DIAGONALS.iter().position(|known| *known == offset)?;
        let neighbour = self.query.diagonals.get(index)?.as_ref()?;
        Some(NeighbourBlock { neighbour })
    }

    /// The block entity's data as JSON, for blocks the server gives one.
    #[must_use]
    pub fn block_entity(&self) -> Option<&str> {
        self.query.block_entity.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query() -> BlockQuery {
        let at = |block: &str, key: &str, value: &str| Neighbour {
            block: block.to_owned(),
            properties: vec![(key.to_owned(), value.to_owned())],
        };
        BlockQuery::new(CacheQuery {
            block: "pipes:pipe".to_owned(),
            x: 1,
            y: -2,
            z: 3,
            properties: vec![("axis".to_owned(), "y".to_owned())],
            neighbours: vec![
                None,
                Some(at("stone", "k", "v")),
                Some(at("pipes:pipe", "axis", "x")),
                None,
                None,
                None,
            ],
            diagonals: vec![None, Some(at("stone", "k", "v"))]
                .into_iter()
                .chain(std::iter::repeat_n(None, 18))
                .collect(),
            block_entity: None,
        })
    }

    #[test]
    fn a_query_reads_its_position_properties_and_neighbours() {
        let query = query();
        assert_eq!(query.block(), "pipes:pipe");
        assert_eq!(query.pos(), [1, -2, 3]);
        assert_eq!(query.property("axis"), Some("y"));
        assert_eq!(query.property("none"), None);
        assert_eq!(
            query.diagonal([-1, 0, -1]).map(|block| block.block()),
            Some("stone")
        );
        assert!(query.diagonal([-1, -1, 0]).is_none());
        assert!(query.diagonal([1, 0, 0]).is_none());
        assert!(query.neighbour(Face::Down).is_none());
        let up = query.neighbour(Face::Up).unwrap();
        assert!(up.is("minecraft:stone") && up.is("stone"));
        assert_eq!(up.property("k"), Some("v"));
        let north = query.neighbour(Face::North).unwrap();
        assert!(north.is("pipes:pipe"));
        assert_eq!(north.property("axis"), Some("x"));
        assert!(query.block_entity().is_none());
    }
}
