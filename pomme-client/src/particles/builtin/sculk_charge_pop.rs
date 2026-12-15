//! Source SculkChargePopParticle and its Simple provider (not sculk_charge's
//! roll payload).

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

pub struct SculkChargePopParticle {
    state: ParticleState,
    quad: QuadState,
    sprites: Rc<dyn SpriteSet>,
}

impl SculkChargePopParticle {
    fn new(position: DVec3, auxiliary: DVec3, sprites: Rc<dyn SpriteSet>) -> Self {
        let sprite = sprites.first();
        let mut random = fastrand::Rng::new();
        let mut state = ParticleState::new(position);
        state.lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        // Keep all five full-motion parent draws/calculations, despite provider
        // overwrite.
        state.velocity = randomized_motion(&mut random, auxiliary);
        let quad = QuadState::new(sprite, randomized_quad_size(&mut random));
        // Vanilla also calls scale(1.0) here, which multiplies by one and
        // changes nothing, so we skip it.
        state.friction = 0.96_f32;
        let mut particle = Self {
            state,
            quad,
            sprites,
        };
        particle.state.has_physics = false;
        particle
            .quad
            .set_sprite_from_age(&particle.state, &*particle.sprites);
        particle
    }
}

impl Particle for SculkChargePopParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.super_tick(context);
        self.quad.set_sprite_from_age(&self.state, &*self.sprites);
    }

    fn get_light_coords(&self, world: &LevelContext<'_>, _partial_tick: f32) -> ParticleLight {
        let mut light = world.get_light_coords(self.state.position);
        light.block = 240;
        light
    }
}

impl SingleQuadParticle for SculkChargePopParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Translucent
    }
}

pub(in crate::particles) const SCULK_CHARGE_POP: SpriteRegistration<
    SimpleParticleType,
    SculkChargePopParticle,
> = SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
    let mut particle = SculkChargePopParticle::new(position, auxiliary, Rc::clone(sprites));
    particle.set_velocity(auxiliary);
    particle.set_lifetime(random.next_int(4) as u32 + 6);
    particle
});
