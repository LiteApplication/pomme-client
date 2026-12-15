use std::collections::HashMap;

use pomme_block::BlockState;
use pomme_item::ItemStackData;

use super::BlockStateTable;
use super::block_colors::BlockColors;
use super::item_model::{DisplayContext, ItemContext};
use super::render_assets::BlockRenderView;
use crate::position::BlockPos;
use crate::renderer::chunk::atlas::{AtlasRegion, AtlasUVMap};
use crate::renderer::chunk::mesher::BiomeClimate;
use crate::util::random_source::RandomSource;
use crate::world::chunk::ChunkStore;

const GROUND: ItemContext = ItemContext::new(DisplayContext::Ground, None);

/// Block particle sprite and tint queries over borrowed CPU resources.
pub(crate) struct BlockParticleAppearance<'a> {
    registry: BlockRenderView<'a>,
    atlas: &'a AtlasUVMap,
    colors: &'a BlockColors,
    biome_climate: &'a HashMap<u32, BiomeClimate>,
}

impl<'a> BlockParticleAppearance<'a> {
    pub(crate) fn new(
        registry: BlockRenderView<'a>,
        atlas: &'a AtlasUVMap,
        colors: &'a BlockColors,
        biome_climate: &'a HashMap<u32, BiomeClimate>,
    ) -> Self {
        Self {
            registry,
            atlas,
            colors,
            biome_climate,
        }
    }

    pub(crate) fn sprite(&self, state: BlockState) -> AtlasRegion {
        match self.registry.get_textures(state) {
            Some(faces) => self
                .atlas
                .get_region(faces.particle.as_deref().unwrap_or(&faces.top)),
            None => self.atlas.get_region(""),
        }
    }

    /// `BreakingItemParticle.ItemParticleProvider.getSprite`: the particle
    /// material of one of the layers `stack` draws on the ground, picked by
    /// `ItemStackRenderState.pickParticleMaterial`, else the missing sprite.
    pub(crate) fn item_particle_sprite(
        &self,
        stack: &ItemStackData,
        random: &RandomSource,
    ) -> AtlasRegion {
        let layers = self.registry.item_particle_textures(stack, &GROUND);
        if layers.is_empty() {
            return self.missing_sprite();
        }
        layers[random.next_int(layers.len())]
            .as_deref()
            .filter(|texture| self.atlas.has_region(texture))
            .map_or_else(
                || self.missing_sprite(),
                |texture| self.atlas.get_region(texture),
            )
    }

    pub(crate) fn missing_sprite(&self) -> AtlasRegion {
        self.atlas.missing_region()
    }

    pub(crate) fn tint(&self, state: BlockState, pos: BlockPos, chunks: &ChunkStore) -> [f32; 3] {
        self.colors
            .terrain_particle_color(state, pos, self.registry, chunks, self.biome_climate)
    }

    pub(crate) fn block_state_table(&self) -> BlockStateTable {
        self.registry.block_state_table()
    }
}
