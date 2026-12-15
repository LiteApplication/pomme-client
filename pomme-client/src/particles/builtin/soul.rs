//! Concrete Vanilla EmissiveRisingParticle behavior with owned simulation
//! state.

use std::rc::Rc;

use glam::DVec3;

use super::super::particle::{Particle, ParticleState, particle_impl, randomized_motion};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::{ParticleLayer, ParticleLight};
use super::super::resources::sprite_set::SpriteSet;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::world::level::LevelContext;

pub struct EmissiveRisingParticle {
    state: ParticleState,
    quad: QuadState,
    sprites: Rc<dyn SpriteSet>,
    is_glowing: bool,
}

impl EmissiveRisingParticle {
    fn new(position: DVec3, auxiliary: DVec3, sprites: Rc<dyn SpriteSet>) -> Self {
        let sprite = sprites.first();
        // Own stream: preserve Java draw purposes/order, not seeded bit
        // sequences.
        let mut random = fastrand::Rng::new();
        // The overwritten base lifetime still precedes the five full-motion
        // draws.
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9 + 0.1)) as u32;
        let velocity = randomized_motion(&mut random, auxiliary);
        let quad_size = randomized_quad_size(&mut random);
        let velocity = velocity * f64::from(0.01_f32) + auxiliary;
        let mut state = ParticleState::new(position);
        // Rising jitters only current coordinates; history and bounds stay at
        // spawn.
        state.position += DVec3::new(
            f64::from((random.f32() - random.f32()) * 0.05),
            f64::from((random.f32() - random.f32()) * 0.05),
            f64::from((random.f32() - random.f32()) * 0.05),
        );
        state.velocity = velocity;
        state.lifetime = (8.0_f64 / (f64::from(random.f32()) * 0.8 + 0.2)) as u32 + 4;
        state.friction = 0.96;
        let mut particle = Self {
            state,
            quad: QuadState::new(sprite, quad_size),
            sprites,
            is_glowing: false,
        };
        particle.scale(1.5);
        particle.quad.sprite = particle
            .sprites
            .get(particle.state.age, particle.state.lifetime);
        particle
    }
}

impl Particle for EmissiveRisingParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.super_tick(context);
        self.quad.set_sprite_from_age(&self.state, &*self.sprites);
    }

    fn get_light_coords(&self, world: &LevelContext<'_>, _partial_tick: f32) -> ParticleLight {
        let mut light = world.get_light_coords(self.state.position);
        if self.is_glowing {
            light.block = 240;
        }
        light
    }
}

impl SingleQuadParticle for EmissiveRisingParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Translucent
    }
}

pub(in crate::particles) const SOUL: SpriteRegistration<
    SimpleParticleType,
    EmissiveRisingParticle,
> = SpriteRegistration::new(|sprites, _, _, position, auxiliary, _| {
    let mut particle = EmissiveRisingParticle::new(position, auxiliary, Rc::clone(sprites));
    particle.set_alpha(1.0);
    particle
});

pub(in crate::particles) const SCULK_SOUL: SpriteRegistration<
    SimpleParticleType,
    EmissiveRisingParticle,
> = SpriteRegistration::new(|sprites, _, _, position, auxiliary, _| {
    let mut particle = EmissiveRisingParticle::new(position, auxiliary, Rc::clone(sprites));
    particle.set_alpha(1.0);
    particle.is_glowing = true;
    particle
});
