use std::rc::Rc;

use glam::DVec3;

use super::super::particle::{Particle, ParticleState, particle_impl, randomized_motion};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::{ParticleLayer, ParticleLight};
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::{ParticleType, SimpleParticleType};
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::world::level::LevelContext;

pub struct LavaParticle {
    state: ParticleState,
    quad: QuadState,
    random: fastrand::Rng,
    smoke: SimpleParticleType,
}

impl LavaParticle {
    fn new(position: DVec3, sprite: AtlasRegion, smoke: SimpleParticleType) -> Self {
        let mut random = fastrand::Rng::new();
        // The overwritten base lifetime still precedes randomized motion.
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let mut velocity = randomized_motion(&mut random, DVec3::ZERO);
        let mut quad_size = randomized_quad_size(&mut random);
        velocity *= f64::from(0.8_f32);
        velocity.y = f64::from(random.f32() * 0.4_f32 + 0.05_f32);
        quad_size *= random.f32() * 2.0_f32 + 0.2_f32;
        let lifetime = (16.0_f64 / (f64::from(random.f32()) * 0.8_f64 + 0.2_f64)) as u32;
        let mut state = ParticleState::new(position);
        state.velocity = velocity;
        state.lifetime = lifetime;
        state.gravity = 0.75;
        state.friction = 0.999;
        Self {
            state,
            quad: QuadState::new(sprite, quad_size),
            random,
            smoke,
        }
    }
}

impl Particle for LavaParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.super_tick(context);
        if !self.state.removed
            && self.random.f32() > self.state.age as f32 / self.state.lifetime as f32
        {
            context.add_particle(&self.smoke, self.state.position, self.state.velocity);
        }
    }

    fn get_light_coords(&self, world: &LevelContext<'_>, _partial_tick: f32) -> ParticleLight {
        let mut light = world.get_light_coords(self.state.position);
        light.block = 240;
        light
    }
}

impl SingleQuadParticle for LavaParticle {
    quad_impl!();

    fn get_quad_size(&self, partial_tick: f32) -> f32 {
        let s = (self.state.age as f32 + partial_tick) / self.state.lifetime as f32;
        self.quad.quad_size * (1.0_f32 - s * s)
    }

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) fn lava_particle(
    smoke: Rc<ParticleType<SimpleParticleType>>,
) -> SpriteRegistration<SimpleParticleType, LavaParticle> {
    SpriteRegistration::capturing(move |sprites, _, _, position, _, random| {
        let sprite = sprites.get_random(random);
        LavaParticle::new(position, sprite, SimpleParticleType::new(Rc::clone(&smoke)))
    })
}
