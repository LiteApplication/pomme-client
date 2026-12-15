//! Concrete Vanilla SimpleVerticalParticle behavior and growth registrations.

use glam::DVec3;

use super::super::particle::{Particle, ParticleState, particle_impl, randomized_motion};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::ParticleLayer;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::renderer::chunk::atlas::AtlasRegion;

pub struct SimpleVerticalParticle {
    state: ParticleState,
    quad: QuadState,
}

impl SimpleVerticalParticle {
    fn new(position: DVec3, auxiliary: DVec3, sprite: AtlasRegion, upwards: bool) -> Self {
        // The provider picks its sprite before this independent OWN8 stream.
        let mut random = fastrand::Rng::new();
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9 + 0.1)) as u32;
        let _base_velocity = randomized_motion(&mut random, auxiliary);
        let mut quad_size = randomized_quad_size(&mut random);
        let mut velocity = auxiliary;
        velocity.y += if upwards { 0.03 } else { -0.03 };
        quad_size *= random.f32() * 0.6 + 0.5;
        let mut state = ParticleState::new(position);
        state.velocity = velocity;
        state.lifetime = 8;
        Self {
            state,
            quad: QuadState::new(sprite, quad_size),
        }
    }
}

impl Particle for SimpleVerticalParticle {
    particle_impl!(quad);
}

impl SingleQuadParticle for SimpleVerticalParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) const PAUSE_MOB_GROWTH: SpriteRegistration<
    SimpleParticleType,
    SimpleVerticalParticle,
> = SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
    SimpleVerticalParticle::new(position, auxiliary, sprites.get_random(random), false)
});

pub(in crate::particles) const RESET_MOB_GROWTH: SpriteRegistration<
    SimpleParticleType,
    SimpleVerticalParticle,
> = SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
    SimpleVerticalParticle::new(position, auxiliary, sprites.get_random(random), true)
});
