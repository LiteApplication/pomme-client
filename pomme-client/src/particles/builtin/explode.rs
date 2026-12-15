//! Concrete Vanilla Explode behavior for POOF, with its own simulation state.

use std::rc::Rc;

use glam::DVec3;

use super::super::particle::{Particle, ParticleState, particle_impl};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::ParticleLayer;
use super::super::resources::sprite_set::SpriteSet;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::world::level::LevelContext;

pub struct ExplodeParticle {
    state: ParticleState,
    quad: QuadState,
    sprites: Rc<dyn SpriteSet>,
}

impl ExplodeParticle {
    fn new(position: DVec3, auxiliary: DVec3, sprites: Rc<dyn SpriteSet>) -> Self {
        let sprite = sprites.first();
        // Own stream: preserve Java draw purposes/order, not seeded bit
        // sequences.
        let mut random = fastrand::Rng::new();
        // Position-only base constructors consume these before Explode
        // overwrites them. No full-motion base constructor draws or
        // normalization.
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9 + 0.1)) as u32;
        let _base_quad_size = randomized_quad_size(&mut random);
        let velocity = DVec3::new(
            auxiliary.x + f64::from((random.f32() * 2.0 - 1.0) * 0.05),
            auxiliary.y + f64::from((random.f32() * 2.0 - 1.0) * 0.05),
            auxiliary.z + f64::from((random.f32() * 2.0 - 1.0) * 0.05),
        );
        let gray = random.f32() * 0.3 + 0.7;
        let quad_size = 0.1_f32 * (random.f32() * random.f32() * 6.0 + 1.0);
        let lifetime = (16.0_f64 / (f64::from(random.f32()) * 0.8 + 0.2)) as u32 + 2;
        let mut particle = Self {
            state: ParticleState {
                velocity,
                lifetime,
                gravity: -0.1,
                friction: 0.9,
                ..ParticleState::new(position)
            },
            quad: QuadState {
                color: [gray; 3],
                ..QuadState::new(sprite, quad_size)
            },
            sprites,
        };
        particle
            .quad
            .set_sprite_from_age(&particle.state, &*particle.sprites);
        particle
    }
}

impl Particle for ExplodeParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.super_tick(context);
        self.quad.set_sprite_from_age(&self.state, &*self.sprites);
    }
}

impl SingleQuadParticle for ExplodeParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) const EXPLODE: SpriteRegistration<SimpleParticleType, ExplodeParticle> =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, _| {
        ExplodeParticle::new(position, auxiliary, Rc::clone(sprites))
    });
