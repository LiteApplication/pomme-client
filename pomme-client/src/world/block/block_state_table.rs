//! Immutable, version-selected state-ID table, independent of the active
//! session. Each entry is one state's `BlockStateData`; this handle selects the
//! whole table.

use std::collections::HashMap;

use pomme_block::BlockState;
use pomme_mods::BlockCache;

use super::dynamic_blocks::{DynamicStates, EntityModelBlock, SoundOverrides};
use super::render_assets::StateRender;
use super::{
    BEDROCK_LIGHT, BLOCK_DATA, BLOCK_TABLES, BlockStateData, FIRST_STATES, Fluid, FluidKind,
    NATIVE_SLOT, NO_FLUID, PLACEABLE_BLOCKS, PropMap, PushReaction, SpecialCollision,
    block_data_slot, build_table, find_sibling,
};
use crate::app::mod_host::namespaced;

/// A cheap, immutable handle to one cached version-selected state-ID table.
/// Aliases share data; unsupported protocols use the native table.
#[derive(Clone, Copy)]
pub(crate) struct BlockStateTable {
    slot: usize,
    table: &'static [BlockStateData],
    dynamic: Option<&'static DynamicStates>,
}

impl BlockStateTable {
    /// Builds only the explicitly selected table, without reading or changing
    /// the active protocol. The cache owns the data for the process lifetime.
    pub(crate) fn for_protocol(protocol: i32) -> Self {
        let slot = block_data_slot(protocol).unwrap_or(NATIVE_SLOT);
        let table = BLOCK_TABLES[slot].get_or_init(|| build_table(&BLOCK_DATA[slot]));
        Self {
            slot,
            table,
            dynamic: None,
        }
    }

    pub(super) fn with_dynamic(self, dynamic: &'static DynamicStates) -> Self {
        Self {
            dynamic: Some(dynamic),
            ..self
        }
    }

    pub(super) fn dynamic_entry(self, state: BlockState) -> Option<usize> {
        self.dynamic?.entry(state)
    }

    pub(super) fn dynamic_render(self, state: BlockState) -> Option<&'static StateRender> {
        self.dynamic?.render(state)
    }

    /// The state that draws `state` with the cache combination `combination`.
    pub(crate) fn cache_variant(self, state: BlockState, combination: u32) -> BlockState {
        self.dynamic
            .map_or(state, |dynamic| dynamic.variant(state, combination))
    }

    pub(crate) fn has_cache(self) -> bool {
        self.dynamic.is_some_and(DynamicStates::any_cache)
    }

    /// Whether `state` is one a mod block holds, past the table's own states.
    pub(crate) fn is_dynamic(self, state: BlockState) -> bool {
        u32::from(state) as usize >= self.table.len()
            && self
                .dynamic
                .is_some_and(|dynamic| dynamic.data(state).is_some())
    }

    /// The cache declaration of a dynamic block's state, and the block's
    /// registry entry.
    pub(crate) fn block_cache(self, state: BlockState) -> Option<(&'static BlockCache, usize)> {
        self.dynamic?.cache_of(state)
    }

    /// The animated model of a dynamic block's state.
    pub(crate) fn entity_model(self, state: BlockState) -> Option<EntityModelBlock> {
        self.dynamic?.entity_model(state)
    }

    pub(super) fn dynamic_sound_overrides(self, name: &str) -> Option<&'static SoundOverrides> {
        self.dynamic?.sound_overrides(name)
    }

    pub(super) fn dynamic_sound_source(self, name: &str) -> Option<&'static str> {
        self.dynamic?.sound_source(name)
    }

    #[cfg(test)]
    pub(crate) fn native() -> Self {
        Self::for_protocol(pomme_protocol::version::NATIVE.protocol)
    }

    pub(crate) fn table_slot(self) -> usize {
        self.slot
    }

    /// The version whose data files this table was built from.
    pub(crate) fn version(self) -> &'static str {
        BLOCK_DATA[self.slot].version
    }

    /// Validates a wire-side state id in this selected table.
    pub(crate) fn try_state(self, id: u32) -> Option<BlockState> {
        let state = BlockState::try_from(id).ok()?;
        ((id as usize) < self.table.len() || self.dynamic?.data(state).is_some()).then_some(state)
    }

    pub(crate) fn registry_name(self, registry_id: u32) -> Option<&'static str> {
        super::registry_names(self.table).nth(registry_id as usize)
    }

    pub(crate) fn first_state_of(self, name: &str) -> Option<BlockState> {
        let map = FIRST_STATES[self.slot].get_or_init(|| {
            let mut first = HashMap::new();
            for (id, data) in self.table.iter().enumerate() {
                first.entry(data.id).or_insert_with(|| state_at(id));
            }
            first
        });
        map.get(name)
            .copied()
            .or_else(|| self.dynamic?.first_state_of(name))
    }

    /// How many block states the table holds (vanilla
    /// `Block.BLOCK_STATE_REGISTRY.size()`).
    pub(crate) fn state_count(self) -> usize {
        self.table.len()
    }

    /// How many states each vanilla block has, in registry order, for the
    /// loaders' registry sync (a block's first state is the number of states
    /// before it).
    pub(crate) fn vanilla_state_counts(self) -> Vec<(String, u32)> {
        self.table
            .chunk_by(|a, b| a.id == b.id)
            .map(|states| (namespaced(states[0].id), states.len() as u32))
            .collect()
    }

    /// Vanilla `setValue`: `state` with property `key` set to `value`, searched
    /// within the block's own states. `None` when the block has no such
    /// property or value.
    pub(crate) fn with_property(
        self,
        state: BlockState,
        key: &str,
        value: &str,
    ) -> Option<BlockState> {
        let table = self.table;
        let id = u32::from(state) as usize;
        let Some(data) = table.get(id) else {
            return self.dynamic?.with_property(state, key, value);
        };
        let current = data.properties.get(key)?;
        if current == value {
            return Some(state);
        }
        // A block's states are contiguous and share one interned id.
        let same_block = |d: &BlockStateData| std::ptr::eq(d.id, data.id);
        let start = table[..id]
            .iter()
            .rposition(|d| !same_block(d))
            .map_or(0, |i| i + 1);
        let end = table[id..]
            .iter()
            .position(|d| !same_block(d))
            .map_or(table.len(), |i| id + i);
        find_sibling(&table[start..end], data, key, value).map(|i| state_at(start + i))
    }

    /// The first state of block `name` with the given property values set.
    pub(crate) fn state_with(self, name: &str, props: &[(&str, &str)]) -> Option<BlockState> {
        props
            .iter()
            .try_fold(self.first_state_of(name)?, |s, &(k, v)| {
                self.with_property(s, k, v)
            })
    }

    /// The block's state matching the given property values (unlisted
    /// properties take the block's first state's values).
    #[cfg(any(test, feature = "cpu-bench"))]
    pub(crate) fn find_state(self, name: &str, props: &[(&str, &str)]) -> BlockState {
        self.state_with(name, props)
            .unwrap_or_else(|| panic!("no state {name} {props:?}"))
    }

    /// Vanilla `FluidState.createLegacyBlock`: the block a lone fluid is.
    pub(crate) fn fluid_block(self, fluid: Fluid) -> BlockState {
        let name = match fluid.kind {
            FluidKind::Empty => return BlockState::AIR,
            FluidKind::Water => "water",
            FluidKind::Lava => "lava",
        };
        // `FlowingFluid.getLegacyLevel`.
        let level = if fluid.amount == 8 && !fluid.falling {
            0
        } else {
            8 - fluid.amount.min(8) + if fluid.falling { 8 } else { 0 }
        };
        self.state_with(name, &[("level", &level.to_string())])
            .unwrap_or(BlockState::AIR)
    }

    /// State metadata in wire-id order for binding the selected definitions.
    pub(super) fn table(self) -> &'static [BlockStateData] {
        self.table
    }

    /// Only single-state blocks support placement prediction by item name.
    /// Names are unprefixed, matching the item registry.
    pub(crate) fn placeable_block_for_item(self, item_name: &str) -> Option<BlockState> {
        let map = PLACEABLE_BLOCKS[self.slot].get_or_init(|| {
            let mut seen: HashMap<&'static str, Option<BlockState>> = HashMap::new();
            for (id, data) in self.table.iter().enumerate() {
                seen.entry(data.id)
                    .and_modify(|v| *v = None)
                    .or_insert(Some(state_at(id)));
            }
            seen.into_iter()
                .filter_map(|(name, state)| state.map(|s| (name, s)))
                .collect()
        });
        map.get(item_name).copied()
    }

    /// Unknown state ids use a solid, unlit fallback.
    pub(crate) fn block_state_data(self, state: BlockState) -> &'static BlockStateData {
        static UNKNOWN: std::sync::LazyLock<BlockStateData> = std::sync::LazyLock::new(|| {
            BlockStateData {
                id: "unknown",
                properties: PropMap::from_pairs(Vec::new()),
                shape: None,
                outline: None,
                is_air: false,
                collides: true,
                special_collision: SpecialCollision::None,
                blocks_motion: None,
                legacy_solid: None,
                replaceable: None,
                full_face_sturdy: None,
                large_collision_shape: false,
                collision_shape_uses_offset: false,
                outline_shape_uses_offset: false,
                position_offset: None,
                fluid: NO_FLUID,
                light: BEDROCK_LIGHT,
                push_reaction: PushReaction::Normal,
                has_block_entity: false,
                render: super::RenderProps::UNSET,
            }
            .with_render_props()
        });
        self.table
            .get(u32::from(state) as usize)
            .or_else(|| self.dynamic?.data_or_variant(state))
            .unwrap_or(&UNKNOWN)
    }
}

fn state_at(id: usize) -> BlockState {
    BlockState::try_from(id as u32).expect("table indices fit the id repr")
}
