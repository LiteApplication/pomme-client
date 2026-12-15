//! Computes the cache values of the mods' blocks on the game thread: a mod
//! sees a block and its neighbours and answers with the values its block
//! declares, which the mesher reads from the column.

use std::collections::{HashSet, VecDeque};
use std::time::{Duration, Instant};

use pomme_block::BlockState;
use pomme_mods::{CacheQuery, DIAGONALS, Invalidation, ModHost, Neighbour};

use crate::app::core::dirty_sections_for_block;
use crate::app::phases::in_game::GameState;
use crate::position::{BlockPos, ChunkPos};
use crate::world::block::BlockStateTable;
use crate::world::block_entity::compound_json;
use crate::world::chunk::SectionBlocks;

const FRAME_BUDGET: Duration = Duration::from_millis(2);
const SCANS_PER_FRAME: usize = 2;
const CELLS_PER_SECTION: u32 = 16 * 16 * 16;

/// Down, up, north, south, west, east.
const NEIGHBOURS: [[i32; 3]; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];

/// A column to look through for the blocks to compute, or only its edge
/// facing the column next to it that just loaded.
struct Scan {
    chunk: ChunkPos,
    edge: Option<[i32; 2]>,
    relight: bool,
}

impl Scan {
    fn covers(&self, x: u32, z: u32) -> bool {
        let on_edge = |toward: i32, local: u32| match toward {
            1 => local == 15,
            -1 => local == 0,
            _ => true,
        };
        self.edge
            .is_none_or(|[toward_x, toward_z]| on_edge(toward_x, x) && on_edge(toward_z, z))
    }
}

#[derive(Default)]
pub(crate) struct BlockCacheQueue {
    positions: VecDeque<BlockPos>,
    queued: HashSet<BlockPos>,
    scans: VecDeque<Scan>,
}

impl BlockCacheQueue {
    pub(crate) fn clear(&mut self) {
        self.positions.clear();
        self.queued.clear();
        self.scans.clear();
    }
}

fn request(game: &mut GameState, pos: BlockPos, cause: Option<Invalidation>) {
    let state = game.chunk_store.get_block_state(pos.x, pos.y, pos.z);
    let Some((cache, _)) = game.block_registry.cached_block(state) else {
        return;
    };
    if cause.is_some_and(|cause| !cache.invalidates_on(cause)) {
        return;
    }
    if game.mod_block_cache.queued.insert(pos) {
        game.mod_block_cache.positions.push_back(pos);
    }
}

fn watching(game: &GameState) -> bool {
    game.block_registry.block_state_table().has_cache()
}

/// A block was written: it and the blocks next to it may need new values.
pub(crate) fn block_changed(game: &mut GameState, pos: BlockPos) {
    if !watching(game) {
        return;
    }
    request(game, pos, None);
    for [dx, dy, dz] in NEIGHBOURS.into_iter().chain(DIAGONALS) {
        let next = BlockPos::new(pos.x + dx, pos.y + dy, pos.z + dz);
        request(game, next, Some(Invalidation::Neighbour));
    }
}

pub(crate) fn block_entity_changed(game: &mut GameState, pos: BlockPos) {
    if watching(game) {
        request(game, pos, Some(Invalidation::BlockEntity));
    }
}

/// A column loaded: its blocks, and the edges of the loaded columns around
/// it, which now have a neighbour.
pub(crate) fn column_loaded(game: &mut GameState, chunk: ChunkPos) {
    if !watching(game) {
        return;
    }
    let scans = &mut game.mod_block_cache.scans;
    scans.push_back(Scan {
        chunk,
        edge: None,
        relight: false,
    });
    for [dx, dz] in [
        [-1, 0],
        [1, 0],
        [0, -1],
        [0, 1],
        [-1, -1],
        [-1, 1],
        [1, -1],
        [1, 1],
    ] {
        let next = ChunkPos::new(chunk.x + dx, chunk.z + dz);
        if game.chunk_store.get_chunk(&next).is_some() {
            game.mod_block_cache.scans.push_back(Scan {
                chunk: next,
                edge: Some([-dx, -dz]),
                relight: false,
            });
        }
    }
}

/// The blocks the mods declare changed: every stored value goes, every
/// column is looked through again, and the blocks the light read as unknown
/// before relight.
pub(crate) fn blocks_changed(game: &mut GameState) {
    game.mod_block_cache.clear();
    game.chunk_store.clear_block_caches();
    let loaded: Vec<ChunkPos> = game.chunk_store.loaded_positions().collect();
    for chunk in loaded {
        game.mod_block_cache.scans.push_back(Scan {
            chunk,
            edge: None,
            relight: true,
        });
    }
}

fn scan_column(game: &mut GameState, scan: &Scan) {
    let Some(chunk) = game.chunk_store.get_chunk(&scan.chunk) else {
        return;
    };
    let table = game.block_registry.block_state_table();
    let min_y = game.chunk_store.min_y();
    let mut found = Vec::new();
    {
        let chunk = chunk.read();
        for (index, section) in chunk.sections.iter().enumerate() {
            if section.block_count == 0 {
                continue;
            }
            let base_y = min_y + index as i32 * 16;
            for cell in 0..CELLS_PER_SECTION {
                let (x, y, z) = (cell & 15, (cell >> 8) & 15, (cell >> 4) & 15);
                if !scan.covers(x, z) {
                    continue;
                }
                let state = section.get_block_state(x, y, z);
                if table.is_dynamic(state) {
                    found.push(BlockPos::new(
                        scan.chunk.x * 16 + x as i32,
                        base_y + y as i32,
                        scan.chunk.z * 16 + z as i32,
                    ));
                }
            }
        }
    }
    for pos in found {
        if scan.relight {
            game.light_engine.block_dirty(pos.x, pos.y, pos.z);
        }
        request(game, pos, None);
    }
}

fn properties_of(table: BlockStateTable, state: BlockState) -> Vec<(String, String)> {
    let hidden = table.block_cache(state).map(|(cache, _)| cache);
    table
        .block_state_data(state)
        .properties()
        .entries()
        .filter(|(key, _)| {
            hidden.is_none_or(|cache| cache.fields.iter().all(|field| field.name != *key))
        })
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect()
}

fn neighbour(game: &GameState, pos: BlockPos) -> Option<Neighbour> {
    game.chunk_store.get_chunk(&ChunkPos::containing(pos))?;
    let table = game.block_registry.block_state_table();
    let state = game.chunk_store.get_block_state(pos.x, pos.y, pos.z);
    Some(Neighbour {
        block: table.block_state_data(state).id().to_owned(),
        properties: properties_of(table, state),
    })
}

fn compute(
    mods: &mut ModHost,
    game: &mut GameState,
    remesh: &mut Vec<(ChunkPos, i32)>,
    pos: BlockPos,
) {
    let table = game.block_registry.block_state_table();
    let state = game.chunk_store.get_block_state(pos.x, pos.y, pos.z);
    let Some((cache, name)) = game.block_registry.cached_block(state) else {
        return;
    };
    let Some((mod_id, _)) = name.split_once(':') else {
        return;
    };
    let query = CacheQuery {
        block: name.to_owned(),
        x: pos.x,
        y: pos.y,
        z: pos.z,
        properties: properties_of(table, state),
        neighbours: NEIGHBOURS
            .iter()
            .map(|[dx, dy, dz]| neighbour(game, BlockPos::new(pos.x + dx, pos.y + dy, pos.z + dz)))
            .collect(),
        diagonals: DIAGONALS
            .iter()
            .map(|[dx, dy, dz]| neighbour(game, BlockPos::new(pos.x + dx, pos.y + dy, pos.z + dz)))
            .collect(),
        block_entity: game
            .chunk_store
            .block_entities
            .get(&pos)
            .map(|entity| compound_json(&entity.nbt).to_string()),
    };
    let default = cache.default_combination();
    let combination = match mods.compute_block_cache(mod_id, &query) {
        Some(Ok(values)) => cache.encode(&values).unwrap_or_else(|error| {
            tracing::warn!("Block {name} at {pos:?} gave an invalid cache: {error}");
            default
        }),
        Some(Err(message)) => {
            tracing::warn!("Block {name} at {pos:?} failed to compute its cache: {message}");
            default
        }
        None => return,
    };
    store(game, remesh, pos, combination, default);
}

/// Whether the cache variants of `state` for two combinations give off or let
/// through different light.
fn light_differs(table: BlockStateTable, state: BlockState, before: u32, after: u32) -> bool {
    let light = |combination| {
        let props = table
            .block_state_data(table.cache_variant(state, combination))
            .light_props();
        (props.emission, props.dampening)
    };
    light(before) != light(after)
}

/// Keeps the combination at `pos` unless it is the default, which a position
/// without an entry already has, except for a block drawn by an animated model,
/// which is only drawn where it has an entry, and marks the sections it draws
/// in for a remesh when that changed what is stored.
pub(crate) fn store(
    game: &mut GameState,
    remesh: &mut Vec<(ChunkPos, i32)>,
    pos: BlockPos,
    combination: u32,
    default: u32,
) {
    let table = game.block_registry.block_state_table();
    let state = game.chunk_store.get_block_state(pos.x, pos.y, pos.z);
    let stored =
        (combination != default || table.entity_model(state).is_some()).then_some(combination);
    let before = game
        .chunk_store
        .block_cache_combination(pos.x, pos.y, pos.z)
        .unwrap_or(default);
    if game
        .chunk_store
        .set_block_cache(pos.x, pos.y, pos.z, stored)
    {
        if light_differs(table, state, before, combination) {
            game.light_engine.block_dirty(pos.x, pos.y, pos.z);
        }
        dirty_sections_for_block(
            remesh,
            pos.x,
            pos.y,
            pos.z,
            game.chunk_store.min_y(),
            game.chunk_store.section_count(),
        );
    }
}

/// Looks through the columns that asked for it, then computes the queued
/// blocks until the frame's budget is spent.
pub(crate) fn run(mods: &mut ModHost, game: &mut GameState, remesh: &mut Vec<(ChunkPos, i32)>) {
    for _ in 0..SCANS_PER_FRAME {
        let Some(scan) = game.mod_block_cache.scans.pop_front() else {
            break;
        };
        scan_column(game, &scan);
    }
    let started = Instant::now();
    while let Some(pos) = game.mod_block_cache.positions.pop_front() {
        game.mod_block_cache.queued.remove(&pos);
        compute(mods, game, remesh, pos);
        if started.elapsed() >= FRAME_BUDGET {
            break;
        }
    }
}
