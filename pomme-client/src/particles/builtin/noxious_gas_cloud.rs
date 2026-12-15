//! Vanilla `NoxiousGasCloudParticle`, a no-render emitter of noxious gas.

use std::cell::RefCell;
use std::rc::Rc;

use glam::DVec3;

use super::super::particle::{Particle, ParticleRef, ParticleState, particle_impl};
use super::super::particle_provider::ParticleProvider;
use super::super::types::{ParticleType, SimpleParticleType};
use crate::position::BlockPos;
use crate::util::random_source::RandomSource;
use crate::world::geyser::can_be_reached_by_noxious_gas;
use crate::world::level::LevelContext;

const PARTICLE_TICKS: u32 = 2;
const MAX_SPAWN_DISTANCE: f32 = 3.0;
const SPAWN_Y_OFFSET: f64 = 0.25;

pub struct NoxiousGasCloudParticle {
    state: ParticleState,
    noxious_gas: SimpleParticleType,
}

impl NoxiousGasCloudParticle {
    fn new(position: DVec3, noxious_gas: Rc<ParticleType<SimpleParticleType>>) -> Self {
        let mut state = ParticleState::new(position);
        state.lifetime = 20;
        Self {
            state,
            noxious_gas: SimpleParticleType::new(noxious_gas),
        }
    }
}

impl Particle for NoxiousGasCloudParticle {
    particle_impl!(no_render);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.super_tick(context);
        if self.state.age.is_multiple_of(PARTICLE_TICKS) {
            let source_block = BlockPos::containing(self.state.position);
            let position = pick_random_particle_spawn_point(context.get_random(), source_block);
            if can_be_reached_by_noxious_gas(context, source_block, position) {
                context.add_always_visible_particle(&self.noxious_gas, position, DVec3::ZERO);
            }
        }
    }
}

fn pick_random_particle_spawn_point(random: &RandomSource, center_block: BlockPos) -> DVec3 {
    let x = f64::from(random.next_float() - 0.5);
    let z = f64::from(random.next_float() - 0.5);
    let horizontal_direction = normalize(DVec3::new(x, 0.0, z));
    let distance = f64::from(random.next_float() * MAX_SPAWN_DISTANCE);
    center_block.center() + horizontal_direction * distance - DVec3::new(0.0, SPAWN_Y_OFFSET, 0.0)
}

/// `Vec3.normalize`.
fn normalize(vector: DVec3) -> DVec3 {
    let length = vector.length();
    if length < f64::from(1.0e-5_f32) {
        DVec3::ZERO
    } else {
        vector / length
    }
}

pub struct NoxiousGasCloudProvider {
    noxious_gas: Rc<ParticleType<SimpleParticleType>>,
}

impl NoxiousGasCloudProvider {
    pub fn new(noxious_gas: Rc<ParticleType<SimpleParticleType>>) -> Self {
        Self { noxious_gas }
    }
}

impl ParticleProvider<SimpleParticleType> for NoxiousGasCloudProvider {
    fn create_particle(
        &self,
        _options: &SimpleParticleType,
        _world: &mut LevelContext<'_>,
        position: DVec3,
        _auxiliary: DVec3,
        _random: &RandomSource,
    ) -> Option<ParticleRef> {
        Some(Rc::new(RefCell::new(NoxiousGasCloudParticle::new(
            position,
            Rc::clone(&self.noxious_gas),
        ))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawn_point_is_within_three_blocks_and_a_quarter_below_the_block_center() {
        let random = RandomSource::new();
        let block = BlockPos::new(4, 70, -2);
        for _ in 0..64 {
            let point = pick_random_particle_spawn_point(&random, block);
            let offset = point - block.center();
            assert_eq!(offset.y, -SPAWN_Y_OFFSET);
            assert!(offset.x.hypot(offset.z) <= f64::from(MAX_SPAWN_DISTANCE));
        }
    }

    #[test]
    fn normalizing_a_tiny_vector_gives_zero() {
        assert_eq!(normalize(DVec3::new(1.0e-6, 0.0, 0.0)), DVec3::ZERO);
        assert_eq!(
            normalize(DVec3::new(0.0, 0.0, 2.0)),
            DVec3::new(0.0, 0.0, 1.0)
        );
    }
}
