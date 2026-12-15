//! Concrete Vanilla Crit behavior and its sprite registrations.

use glam::DVec3;

use super::super::particle::{Particle, ParticleState, particle_impl, randomized_motion};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::ParticleLayer;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::world::level::LevelContext;

pub struct CritParticle {
    state: ParticleState,
    quad: QuadState,
}

impl CritParticle {
    fn new(
        world: &mut LevelContext<'_>,
        position: DVec3,
        auxiliary: DVec3,
        sprite: AtlasRegion,
    ) -> Self {
        let mut random = fastrand::Rng::new();
        // Retain the full-motion superclass draws, including the overwritten
        // lifetime.
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let mut velocity = randomized_motion(&mut random, DVec3::ZERO);
        let mut quad = QuadState::new(sprite, randomized_quad_size(&mut random));
        velocity *= f64::from(0.1_f32);
        velocity += auxiliary * 0.4;
        let gray = random.f32() * 0.3 + 0.6;
        quad.quad_size *= 0.75;
        let lifetime = ((6.0 / (f64::from(random.f32()) * 0.8 + 0.6)) as u32).max(1);
        quad.color = [gray; 3];
        let mut state = ParticleState::new(position);
        state.velocity = velocity;
        state.has_physics = false;
        state.gravity = 0.5;
        state.friction = 0.7;
        state.lifetime = lifetime;
        let mut particle = Self { state, quad };
        // Source returns an already moved, damped and color-faded age-one
        // particle.
        particle.tick(world);
        particle
    }
}

impl Particle for CritParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.super_tick(context);
        self.quad.color[1] *= 0.96;
        self.quad.color[2] *= 0.9;
    }
}

impl SingleQuadParticle for CritParticle {
    quad_impl!();

    fn get_quad_size(&self, partial_tick: f32) -> f32 {
        self.quad.grown_quad_size(&self.state, partial_tick)
    }

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) const CRIT: SpriteRegistration<SimpleParticleType, CritParticle> =
    SpriteRegistration::new(|sprites, _, world, position, auxiliary, random| {
        let sprite = sprites.get_random(random);
        CritParticle::new(world, position, auxiliary, sprite)
    });

pub(in crate::particles) const ENCHANTED_HIT: SpriteRegistration<SimpleParticleType, CritParticle> =
    SpriteRegistration::new(|sprites, _, world, position, auxiliary, random| {
        let sprite = sprites.get_random(random);
        let mut particle = CritParticle::new(world, position, auxiliary, sprite);
        particle.quad.color[0] *= 0.3;
        particle.quad.color[1] *= 0.8;
        particle
    });

pub(in crate::particles) const DAMAGE_INDICATOR: SpriteRegistration<
    SimpleParticleType,
    CritParticle,
> = SpriteRegistration::new(|sprites, _, world, position, auxiliary, random| {
    let sprite = sprites.get_random(random);
    let mut particle = CritParticle::new(
        world,
        position,
        DVec3::new(auxiliary.x, auxiliary.y + 1.0, auxiliary.z),
        sprite,
    );
    particle.set_lifetime(20);
    particle
});
