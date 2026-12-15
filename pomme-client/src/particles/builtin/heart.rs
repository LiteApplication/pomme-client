use glam::DVec3;

use super::super::particle::{Particle, ParticleState, particle_impl, randomized_motion};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::ParticleLayer;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::renderer::chunk::atlas::AtlasRegion;

pub struct HeartParticle {
    state: ParticleState,
    quad: QuadState,
}

impl HeartParticle {
    fn new(position: DVec3, sprite: AtlasRegion) -> Self {
        let mut random = fastrand::Rng::new();
        // The full-motion base constructor consumes these before Heart
        // overrides them.
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let mut velocity = randomized_motion(&mut random, DVec3::ZERO);
        let mut quad = QuadState::new(sprite, randomized_quad_size(&mut random));
        velocity *= f64::from(0.01_f32);
        velocity.y += 0.1;
        quad.quad_size *= 1.5;
        let mut state = ParticleState::new(position);
        state.velocity = velocity;
        state.friction = 0.86;
        state.speed_up_when_y_motion_is_blocked = true;
        state.lifetime = 16;
        state.has_physics = false;
        Self { state, quad }
    }
}

impl Particle for HeartParticle {
    particle_impl!(quad);
}

impl SingleQuadParticle for HeartParticle {
    quad_impl!();

    fn get_quad_size(&self, partial_tick: f32) -> f32 {
        self.quad.grown_quad_size(&self.state, partial_tick)
    }

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) const HEART: SpriteRegistration<SimpleParticleType, HeartParticle> =
    SpriteRegistration::new(|sprites, _, _, position, _, random| {
        HeartParticle::new(position, sprites.get_random(random))
    });

pub(in crate::particles) const ANGRY_VILLAGER: SpriteRegistration<
    SimpleParticleType,
    HeartParticle,
> = SpriteRegistration::new(|sprites, _, _, position, _, random| {
    let sprite = sprites.get_random(random);
    HeartParticle::new(DVec3::new(position.x, position.y + 0.5, position.z), sprite)
});
