//! Blocks registered at runtime by name. Ids are stable by name, a block is
//! unavailable until the server's state id is bound, and the published states
//! are an immutable snapshot the mesher reads without a lock.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use pomme_block::BlockState;

use super::render_assets::StateRender;
use super::{
    BEDROCK_LIGHT, BlockData, BlockStateData, LightProps, NO_FLUID, PropMap, PushReaction,
    SpecialCollision, is_full_cube_shape,
};
use crate::physics::block_shape::LocalBox;

const OPAQUE_DAMPENING: u8 = 15;
const CLEAR_DAMPENING: u8 = 0;
const FULL_SHAPE_DAMPENING: u8 = 1;

/// What a block's data gives its states. `None` shapes are a full cube, as
/// in the vanilla table, and an empty slice is no shape at all.
#[derive(Clone, Copy, Debug)]
pub struct DynamicBlockData {
    pub block: BlockData,
    pub light_emission: u8,
    pub light_dampening: Option<u8>,
    pub can_occlude: bool,
    pub collision: Option<&'static [LocalBox]>,
    pub outline: Option<&'static [LocalBox]>,
    pub push_reaction: PushReaction,
    /// The vanilla block whose sounds the block makes.
    pub sounds: Option<&'static str>,
}

impl Default for DynamicBlockData {
    fn default() -> Self {
        Self {
            block: BlockData::default(),
            light_emission: 0,
            light_dampening: None,
            can_occlude: true,
            collision: None,
            outline: None,
            push_reaction: PushReaction::Normal,
            sounds: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DynamicBlockId(usize);

impl DynamicBlockId {
    pub fn index(self) -> usize {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockRegistrationError {
    EmptyName,
    EmptyProperty,
    DuplicateProperty,
    DuplicateValue,
    TooManyStates,
    LayoutChanged,
    UnknownBlock,
    StateOutOfRange,
    StateOverlap,
}

type Layout = Vec<(&'static str, Vec<&'static str>)>;

pub struct BlockDefinition<'a> {
    pub name: &'a str,
    pub properties: &'a [(&'a str, &'a [&'a str])],
    pub data: DynamicBlockData,
}

/// What reloading the blocks of a mod did. A block whose properties changed
/// keeps the old layout, since the world's states were numbered with it, until
/// the player rejoins.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlockReload {
    pub reloaded: Vec<String>,
    pub unloaded: Vec<String>,
    pub rejoin: Vec<String>,
    pub rejected: Vec<(String, BlockRegistrationError)>,
}

impl BlockReload {
    #[must_use]
    pub fn needs_rejoin(&self) -> Option<String> {
        (!self.rejoin.is_empty()).then(|| {
            format!(
                "Rejoin the world to use the new properties of {}: they keep the old ones until then.",
                self.rejoin.join(", ")
            )
        })
    }
}

#[derive(Clone)]
struct Entry {
    name: &'static str,
    properties: Layout,
    data: Option<DynamicBlockData>,
    first_state: Option<u32>,
}

impl Entry {
    fn state_count(&self) -> u32 {
        layout_state_count(&self.properties)
    }

    fn state_range(&self) -> Option<std::ops::Range<u32>> {
        let first = self.first_state?;
        Some(first..first + self.state_count())
    }
}

fn layout_state_count(layout: &Layout) -> u32 {
    layout
        .iter()
        .map(|(_, values)| values.len() as u32)
        .product()
}

#[derive(Clone, Default)]
pub struct DynamicBlocks {
    entries: Vec<Entry>,
    ids: HashMap<&'static str, usize>,
    interned: HashSet<&'static str>,
    generation: u64,
}

impl DynamicBlocks {
    pub fn add_block(
        &mut self,
        name: &str,
        properties: &[(&str, &[&str])],
        data: DynamicBlockData,
    ) -> Result<DynamicBlockId, BlockRegistrationError> {
        if name.is_empty() {
            return Err(BlockRegistrationError::EmptyName);
        }
        let layout = self.validated_layout(properties)?;
        if let Some(&id) = self.ids.get(name) {
            let entry = &mut self.entries[id];
            if entry.properties != layout {
                return Err(BlockRegistrationError::LayoutChanged);
            }
            entry.data = Some(data);
            self.generation += 1;
            return Ok(DynamicBlockId(id));
        }
        let name = self.intern(name);
        let id = self.entries.len();
        self.entries.push(Entry {
            name,
            properties: layout,
            data: Some(data),
            first_state: None,
        });
        self.ids.insert(name, id);
        self.generation += 1;
        Ok(DynamicBlockId(id))
    }

    pub fn bind_block(&mut self, name: &str, state_id: u32) -> Result<(), BlockRegistrationError> {
        let &id = self
            .ids
            .get(name)
            .ok_or(BlockRegistrationError::UnknownBlock)?;
        let end = state_id
            .checked_add(self.entries[id].state_count())
            .ok_or(BlockRegistrationError::StateOutOfRange)?;
        if end - 1 > u32::from(u16::MAX) {
            return Err(BlockRegistrationError::StateOutOfRange);
        }
        let overlaps = self.entries.iter().enumerate().any(|(other, entry)| {
            other != id
                && entry
                    .state_range()
                    .is_some_and(|range| range.start < end && state_id < range.end)
        });
        if overlaps {
            return Err(BlockRegistrationError::StateOverlap);
        }
        self.entries[id].first_state = Some(state_id);
        self.generation += 1;
        Ok(())
    }

    pub fn unload_block(&mut self, name: &str) -> bool {
        let Some(&id) = self.ids.get(name) else {
            return false;
        };
        self.generation += 1;
        self.entries[id].data.take().is_some()
    }

    /// Swaps a mod's blocks for the ones its new version declares: a name it
    /// still declares keeps its id, with the new data when its properties are
    /// the same, a name it dropped is unloaded.
    pub fn reload_blocks(&mut self, previous: &[&str], next: &[BlockDefinition]) -> BlockReload {
        let mut reload = BlockReload::default();
        for name in previous {
            if !next.iter().any(|block| block.name == *name) && self.unload_block(name) {
                reload.unloaded.push((*name).to_owned());
            }
        }
        for block in next {
            match self.add_block(block.name, block.properties, block.data) {
                Ok(_) => reload.reloaded.push(block.name.to_owned()),
                Err(BlockRegistrationError::LayoutChanged) => {
                    reload.rejoin.push(block.name.to_owned());
                }
                Err(error) => reload.rejected.push((block.name.to_owned(), error)),
            }
        }
        reload
    }

    pub fn clear_bindings(&mut self) {
        for entry in &mut self.entries {
            entry.first_state = None;
        }
        self.generation += 1;
    }

    pub fn clear(&mut self) {
        let generation = self.generation + 1;
        *self = Self::default();
        self.generation = generation;
    }

    pub fn id_of(&self, name: &str) -> Option<DynamicBlockId> {
        self.ids.get(name).copied().map(DynamicBlockId)
    }

    pub fn is_available(&self, name: &str) -> bool {
        self.ids.get(name).is_some_and(|&id| {
            self.entries[id].data.is_some() && self.entries[id].first_state.is_some()
        })
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn data(&self, id: usize) -> Option<(&'static str, DynamicBlockData)> {
        let entry = &self.entries[id];
        entry.data.map(|data| (entry.name, data))
    }

    /// Snapshot of the available blocks whose states sit past the first
    /// `vanilla_len` ids of the selected table.
    pub(crate) fn publish(&self, vanilla_len: usize) -> DynamicStates {
        let mut blocks: Vec<DynamicBlockStates> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(id, entry)| {
                let data = entry.data?;
                let first = entry.first_state.filter(|&f| f as usize >= vanilla_len)?;
                Some(DynamicBlockStates {
                    first,
                    entry: id,
                    states: build_states(entry, data),
                    sounds: data.sounds,
                    render: OnceLock::new(),
                })
            })
            .collect();
        blocks.sort_unstable_by_key(|block| block.first);
        DynamicStates { blocks }
    }

    fn validated_layout(
        &mut self,
        properties: &[(&str, &[&str])],
    ) -> Result<Layout, BlockRegistrationError> {
        let mut seen = HashSet::new();
        let mut layout = Layout::with_capacity(properties.len());
        let mut count = 1u32;
        for &(key, values) in properties {
            if key.is_empty() || values.is_empty() {
                return Err(BlockRegistrationError::EmptyProperty);
            }
            if !seen.insert(key) {
                return Err(BlockRegistrationError::DuplicateProperty);
            }
            if values.iter().collect::<HashSet<_>>().len() != values.len() {
                return Err(BlockRegistrationError::DuplicateValue);
            }
            count = count
                .checked_mul(values.len() as u32)
                .filter(|&c| c <= u32::from(u16::MAX) + 1)
                .ok_or(BlockRegistrationError::TooManyStates)?;
            let values = values.iter().map(|v| self.intern(v)).collect();
            layout.push((self.intern(key), values));
        }
        Ok(layout)
    }

    fn intern(&mut self, s: &str) -> &'static str {
        if let Some(&interned) = self.interned.get(s) {
            return interned;
        }
        let leaked: &'static str = Box::leak(s.to_string().into_boxed_str());
        self.interned.insert(leaked);
        leaked
    }
}

fn build_states(entry: &Entry, data: DynamicBlockData) -> Box<[BlockStateData]> {
    let count = entry.state_count();
    (0..count)
        .map(|offset| {
            let mut stride = count;
            let pairs = entry
                .properties
                .iter()
                .map(|(key, values)| {
                    stride /= values.len() as u32;
                    (*key, values[(offset / stride) as usize % values.len()])
                })
                .collect();
            BlockStateData {
                id: entry.name,
                properties: PropMap::from_pairs(pairs),
                shape: data.collision,
                outline: data.outline,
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
                light: light_props(data),
                push_reaction: data.push_reaction,
                has_block_entity: false,
                render: super::RenderProps::UNSET,
            }
            .with_render_props()
        })
        .collect()
}

/// Vanilla `BlockBehaviour.getLightDampening` and `propagatesSkylightDown`
/// for a block that has no fluid and no custom shape for light.
fn light_props(data: DynamicBlockData) -> LightProps {
    let outline = data.outline.or(data.collision);
    let full_shape = outline.is_none_or(is_full_cube_shape);
    let solid_render = data.can_occlude && full_shape;
    let dampening = data.light_dampening.unwrap_or(if solid_render {
        OPAQUE_DAMPENING
    } else if full_shape {
        FULL_SHAPE_DAMPENING
    } else {
        CLEAR_DAMPENING
    });
    LightProps {
        emission: data.light_emission,
        dampening,
        propagates_skylight_down: !full_shape,
        can_occlude: data.can_occlude,
        ..BEDROCK_LIGHT
    }
}

struct DynamicBlockStates {
    first: u32,
    entry: usize,
    states: Box<[BlockStateData]>,
    sounds: Option<&'static str>,
    render: OnceLock<Box<[StateRender]>>,
}

impl DynamicBlockStates {
    fn end(&self) -> u32 {
        self.first + self.states.len() as u32
    }
}

/// Immutable, published states of the bound dynamic blocks, in state-id order.
pub(crate) struct DynamicStates {
    blocks: Vec<DynamicBlockStates>,
}

impl DynamicStates {
    fn locate(&self, state: BlockState) -> Option<(&DynamicBlockStates, usize)> {
        let id = u32::from(state);
        let index = self.blocks.partition_point(|block| block.first <= id);
        let block = &self.blocks[index.checked_sub(1)?];
        (id < block.end()).then(|| (block, (id - block.first) as usize))
    }

    pub(crate) fn data(&self, state: BlockState) -> Option<&BlockStateData> {
        let (block, offset) = self.locate(state)?;
        Some(&block.states[offset])
    }

    pub(crate) fn entry(&self, state: BlockState) -> Option<usize> {
        self.locate(state).map(|(block, _)| block.entry)
    }

    /// Resolves every published state's model lookups once, with the render
    /// assets the snapshot is paired with.
    pub(crate) fn attach_render(&self, render: impl Fn(&BlockStateData) -> StateRender) {
        for block in &self.blocks {
            block
                .render
                .get_or_init(|| block.states.iter().map(&render).collect());
        }
    }

    pub(crate) fn render(&self, state: BlockState) -> Option<&StateRender> {
        let (block, offset) = self.locate(state)?;
        block.render.get()?.get(offset)
    }

    /// The vanilla block whose sounds the block named `name` makes.
    pub(crate) fn sound_source(&self, name: &str) -> Option<&'static str> {
        self.blocks
            .iter()
            .find(|block| block.states[0].id == name)?
            .sounds
    }

    pub(crate) fn first_state_of(&self, name: &str) -> Option<BlockState> {
        let block = self
            .blocks
            .iter()
            .find(|block| block.states[0].id == name)?;
        BlockState::try_from(block.first).ok()
    }

    pub(crate) fn with_property(
        &self,
        state: BlockState,
        key: &str,
        value: &str,
    ) -> Option<BlockState> {
        let (block, offset) = self.locate(state)?;
        let found = super::find_sibling(&block.states, &block.states[offset], key, value)?;
        BlockState::try_from(block.first + found as u32).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FACING: [&str; 2] = ["north", "south"];
    const LIT: [&str; 2] = ["false", "true"];

    fn machine() -> [(&'static str, &'static [&'static str]); 2] {
        [("facing", &FACING), ("lit", &LIT)]
    }

    fn blocks_with_machine(first_state: u32) -> DynamicBlocks {
        let mut blocks = DynamicBlocks::default();
        blocks
            .add_block("mod:machine", &machine(), DynamicBlockData::default())
            .unwrap();
        blocks.bind_block("mod:machine", first_state).unwrap();
        blocks
    }

    #[test]
    fn a_block_is_unavailable_until_bound() {
        let mut blocks = DynamicBlocks::default();
        blocks
            .add_block("mod:machine", &machine(), DynamicBlockData::default())
            .unwrap();
        assert!(!blocks.is_available("mod:machine"));
        assert!(blocks.publish(100).data(state(100)).is_none());
        blocks.bind_block("mod:machine", 100).unwrap();
        assert!(blocks.is_available("mod:machine"));
        assert!(blocks.publish(100).data(state(100)).is_some());
    }

    fn state(id: u32) -> BlockState {
        BlockState::try_from(id).unwrap()
    }

    #[test]
    fn states_follow_the_property_order() {
        let states = blocks_with_machine(100).publish(100);
        let props = |id| {
            let data = states.data(state(id)).unwrap();
            (
                data.properties().get("facing").unwrap(),
                data.properties().get("lit").unwrap(),
            )
        };
        assert_eq!(props(100), ("north", "false"));
        assert_eq!(props(101), ("north", "true"));
        assert_eq!(props(102), ("south", "false"));
        assert_eq!(props(103), ("south", "true"));
        assert!(states.data(state(104)).is_none());
        assert!(states.data(state(99)).is_none());
    }

    const WIDE: [&str; 3] = ["north", "south", "east"];

    fn definition<'a>(
        name: &'a str,
        properties: &'a [(&'a str, &'a [&'a str])],
    ) -> BlockDefinition<'a> {
        BlockDefinition {
            name,
            properties,
            data: DynamicBlockData::default(),
        }
    }

    #[test]
    fn a_reload_keeps_the_ids_of_blocks_with_the_same_properties_and_unloads_dropped_ones() {
        let mut blocks = blocks_with_machine(100);
        blocks
            .add_block("mod:other", &[], DynamicBlockData::default())
            .unwrap();
        let machine_id = blocks.id_of("mod:machine").unwrap();
        let before = blocks.generation();
        let machine = machine();
        let reload = blocks.reload_blocks(
            &["mod:machine", "mod:other"],
            &[definition("mod:machine", &machine)],
        );
        assert_eq!(reload.reloaded, ["mod:machine"]);
        assert_eq!(reload.unloaded, ["mod:other"]);
        assert!(reload.rejoin.is_empty() && reload.rejected.is_empty());
        assert_eq!(reload.needs_rejoin(), None);
        assert_eq!(blocks.id_of("mod:machine"), Some(machine_id));
        assert!(blocks.is_available("mod:machine"));
        assert!(!blocks.is_available("mod:other"));
        assert!(blocks.generation() > before);
    }

    #[test]
    fn a_reload_that_changes_properties_keeps_the_old_ones_and_asks_for_a_rejoin() {
        let mut blocks = blocks_with_machine(100);
        let wide: [(&str, &[&str]); 1] = [("facing", &WIDE)];
        let reload = blocks.reload_blocks(&["mod:machine"], &[definition("mod:machine", &wide)]);
        assert_eq!(reload.rejoin, ["mod:machine"]);
        assert!(reload.reloaded.is_empty());
        assert_eq!(
            reload.needs_rejoin().as_deref(),
            Some(
                "Rejoin the world to use the new properties of mod:machine: they keep the old ones until then."
            )
        );
        assert!(blocks.is_available("mod:machine"));
        assert_eq!(
            blocks.publish(100).data(state(103)).map(|s| s.id),
            Some("mod:machine")
        );
    }

    #[test]
    fn a_reload_reports_a_block_that_cannot_be_registered() {
        let mut blocks = DynamicBlocks::default();
        let reload = blocks.reload_blocks(&[], &[definition("", &[])]);
        assert_eq!(
            reload.rejected,
            [(String::new(), BlockRegistrationError::EmptyName)]
        );
    }

    #[test]
    fn ids_stay_stable_by_name_across_unload_and_re_registration() {
        let mut blocks = blocks_with_machine(100);
        let other = blocks
            .add_block("mod:other", &[], DynamicBlockData::default())
            .unwrap();
        let machine_id = blocks.id_of("mod:machine").unwrap();
        assert!(blocks.unload_block("mod:machine"));
        assert!(!blocks.is_available("mod:machine"));
        let again = blocks
            .add_block("mod:machine", &machine(), DynamicBlockData::default())
            .unwrap();
        assert_eq!(again, machine_id);
        assert_ne!(again, other);
        assert!(blocks.is_available("mod:machine"));
        assert_eq!(blocks.id_of("mod:other"), Some(other));
    }

    #[test]
    fn a_changed_layout_is_refused_until_cleared() {
        let mut blocks = blocks_with_machine(100);
        let reordered = [("lit", &LIT[..]), ("facing", &FACING[..])];
        assert_eq!(
            blocks.add_block("mod:machine", &reordered, DynamicBlockData::default()),
            Err(BlockRegistrationError::LayoutChanged)
        );
        blocks.clear();
        assert!(
            blocks
                .add_block("mod:machine", &reordered, DynamicBlockData::default())
                .is_ok()
        );
    }

    #[test]
    fn binding_rejects_unknown_overlapping_and_out_of_range_ids() {
        let mut blocks = blocks_with_machine(100);
        blocks
            .add_block("mod:other", &[], DynamicBlockData::default())
            .unwrap();
        assert_eq!(
            blocks.bind_block("mod:missing", 200),
            Err(BlockRegistrationError::UnknownBlock)
        );
        assert_eq!(
            blocks.bind_block("mod:other", 103),
            Err(BlockRegistrationError::StateOverlap)
        );
        assert!(blocks.bind_block("mod:other", 104).is_ok());
        assert_eq!(
            blocks.bind_block("mod:machine", u32::from(u16::MAX) - 2),
            Err(BlockRegistrationError::StateOutOfRange)
        );
    }

    #[test]
    fn registration_validates_names_and_properties() {
        let mut blocks = DynamicBlocks::default();
        let data = DynamicBlockData::default();
        assert_eq!(
            blocks.add_block("", &[], data),
            Err(BlockRegistrationError::EmptyName)
        );
        assert_eq!(
            blocks.add_block("a", &[("p", &[])], data),
            Err(BlockRegistrationError::EmptyProperty)
        );
        assert_eq!(
            blocks.add_block("a", &[("p", &["x"]), ("p", &["y"])], data),
            Err(BlockRegistrationError::DuplicateProperty)
        );
        assert_eq!(
            blocks.add_block("a", &[("p", &["x", "x"])], data),
            Err(BlockRegistrationError::DuplicateValue)
        );
    }

    #[test]
    fn publishing_skips_blocks_inside_the_vanilla_table() {
        let blocks = blocks_with_machine(100);
        assert!(blocks.publish(101).data(state(100)).is_none());
    }

    #[test]
    fn with_property_stays_within_the_block() {
        let states = blocks_with_machine(100).publish(100);
        assert_eq!(
            states.with_property(state(100), "lit", "true"),
            Some(state(101))
        );
        assert_eq!(
            states.with_property(state(101), "facing", "south"),
            Some(state(103))
        );
        assert_eq!(states.with_property(state(100), "lit", "maybe"), None);
        assert_eq!(states.first_state_of("mod:machine"), Some(state(100)));
    }

    const PIPE: &[LocalBox] = &[[0.25, 0.25, 0.0, 0.75, 0.75, 1.0]];

    fn lit(data: DynamicBlockData) -> (u8, bool) {
        let props = light_props(data);
        (props.dampening, props.propagates_skylight_down)
    }

    #[test]
    fn light_follows_the_shape_as_vanilla_derives_it() {
        assert_eq!(lit(DynamicBlockData::default()), (15, false));
        let pipe = DynamicBlockData {
            collision: Some(PIPE),
            ..Default::default()
        };
        assert_eq!(lit(pipe), (0, true));
        let no_shape = DynamicBlockData {
            collision: Some(&[]),
            ..Default::default()
        };
        assert_eq!(lit(no_shape), (0, true));
        let clear_cube = DynamicBlockData {
            can_occlude: false,
            ..Default::default()
        };
        assert_eq!(lit(clear_cube), (1, false));
        let dampened = DynamicBlockData {
            light_dampening: Some(4),
            ..pipe
        };
        assert_eq!(lit(dampened), (4, true));
    }

    #[test]
    fn the_outline_decides_the_light_shape_over_the_collision() {
        let data = DynamicBlockData {
            collision: Some(PIPE),
            outline: Some(&[[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]]),
            ..Default::default()
        };
        assert_eq!(lit(data), (15, false));
    }
}
