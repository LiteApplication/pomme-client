//! Vanilla `BlockMarker`: a fixed-size block sprite shown for 80 ticks.

use std::cell::RefCell;
use std::rc::Rc;

use glam::DVec3;

use super::super::block_particle_option::BlockParticleOption;
use super::super::particle::{Particle, ParticleRef, ParticleState, particle_impl};
use super::super::particle_provider::ParticleProvider;
use super::super::render::ParticleLayer;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::util::random_source::RandomSource;
use crate::world::level::LevelContext;

const LIFETIME: u32 = 80;
const QUAD_SIZE: f32 = 0.5;

pub struct BlockMarker {
    state: ParticleState,
    quad: QuadState,
    layer: ParticleLayer,
}

impl BlockMarker {
    fn new(position: DVec3, sprite: AtlasRegion) -> Self {
        let mut random = fastrand::Rng::new();
        let mut state = ParticleState::new(position);
        state.gravity = 0.0;
        state.lifetime = LIFETIME;
        state.has_physics = false;
        Self {
            state,
            quad: QuadState::new(sprite, randomized_quad_size(&mut random)),
            layer: ParticleLayer::by_block_sprite(sprite.translucent),
        }
    }
}

impl Particle for BlockMarker {
    particle_impl!(quad);
}

impl SingleQuadParticle for BlockMarker {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        self.layer
    }

    fn get_quad_size(&self, _partial_tick: f32) -> f32 {
        QUAD_SIZE
    }
}

pub(super) struct BlockMarkerProvider;

impl ParticleProvider<BlockParticleOption> for BlockMarkerProvider {
    fn create_particle(
        &self,
        options: &BlockParticleOption,
        world: &mut LevelContext<'_>,
        position: DVec3,
        _auxiliary: DVec3,
        _random: &RandomSource,
    ) -> Option<ParticleRef> {
        let sprite = world
            .block_particle_appearance()
            .sprite(options.get_state());
        Some(Rc::new(RefCell::new(BlockMarker::new(position, sprite))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_is_a_still_half_block_quad_living_eighty_ticks() {
        let marker = BlockMarker::new(DVec3::ZERO, AtlasRegion::UNIT);
        assert_eq!(marker.state.lifetime, 80);
        assert_eq!(marker.state.gravity, 0.0);
        assert!(!marker.state.has_physics);
        assert_eq!(marker.get_quad_size(0.7), 0.5);
        assert_eq!(marker.get_layer(), ParticleLayer::BlockOpaque);
    }
}
