//! Concrete Vanilla Flame behavior, independent of engine/runtime adoption.

use glam::DVec3;

use super::super::particle::{
    Particle, ParticleState, move_without_collision, particle_impl, randomized_motion,
};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::{ParticleLayer, ParticleLight};
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::world::level::LevelContext;

pub struct FlameParticle {
    state: ParticleState,
    quad: QuadState,
}

impl FlameParticle {
    fn new(position: DVec3, auxiliary: DVec3, sprite: AtlasRegion) -> Self {
        // Sprite selection already used the engine RNG. This independent stream
        // preserves Vanilla's instance draw purposes, not Java seed sequences.
        let mut random = fastrand::Rng::new();
        let mut state = ParticleState::new(position);
        // The base lifetime is overwritten, but its draw still precedes motion.
        let _base_lifetime = (4.0 / (random.f32() * 0.9 + 0.1)) as u32;
        let velocity = randomized_motion(&mut random, auxiliary);
        let quad = QuadState::new(sprite, randomized_quad_size(&mut random));
        state.velocity = velocity * f64::from(0.01_f32) + auxiliary;
        state.friction = 0.96;
        // Rising jitters only current coordinates, leaving bounds and history
        // at the requested spawn until movement synchronizes from the bounds.
        state.position += DVec3::new(
            f64::from((random.f32() - random.f32()) * 0.05),
            f64::from((random.f32() - random.f32()) * 0.05),
            f64::from((random.f32() - random.f32()) * 0.05),
        );
        state.lifetime = (8.0_f64 / (f64::from(random.f32()) * 0.8 + 0.2)) as u32 + 4;
        Self { state, quad }
    }
}

impl Particle for FlameParticle {
    particle_impl!(quad);

    fn move_by(&mut self, _world: &LevelContext<'_>, displacement: DVec3) {
        move_without_collision(
            &mut self.state.bounds,
            &mut self.state.position,
            displacement,
        );
    }

    fn get_light_coords(&self, world: &LevelContext<'_>, partial_tick: f32) -> ParticleLight {
        let base = world.get_light_coords(self.state.position);
        let s = (self.state.age as f32 + partial_tick) / self.state.lifetime as f32;
        let emitted = (s.clamp(0.0, 1.0) * 240.0) as u16;
        ParticleLight {
            block: (u16::from(base.block) + emitted).min(240) as u8,
            sky: base.sky,
        }
    }
}

impl SingleQuadParticle for FlameParticle {
    quad_impl!();

    fn get_quad_size(&self, partial_tick: f32) -> f32 {
        let s = (self.state.age as f32 + partial_tick) / self.state.lifetime as f32;
        self.quad.quad_size * (1.0 - s * s * 0.5)
    }

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) const FLAME: SpriteRegistration<SimpleParticleType, FlameParticle> =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
        FlameParticle::new(position, auxiliary, sprites.get_random(random))
    });

pub(in crate::particles) const SMALL_FLAME: SpriteRegistration<SimpleParticleType, FlameParticle> =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
        let mut particle = FlameParticle::new(position, auxiliary, sprites.get_random(random));
        particle.scale(0.5);
        particle
    });
