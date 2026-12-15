//! Source WakeParticle and its Simple fishing provider, without bobber/fluid
//! producers.

use std::rc::Rc;

use glam::DVec3;

use super::super::particle::{Particle, ParticleState, particle_impl, randomized_motion};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::ParticleLayer;
use super::super::resources::sprite_set::SpriteSet;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::world::level::LevelContext;

pub struct WakeParticle {
    state: ParticleState,
    quad: QuadState,
    sprites: Rc<dyn SpriteSet>,
}

impl WakeParticle {
    fn new(position: DVec3, auxiliary: DVec3, sprites: Rc<dyn SpriteSet>) -> Self {
        let sprite = sprites.first();
        let mut random = fastrand::Rng::new();
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as i32;
        randomized_motion(&mut random, DVec3::ZERO);
        let quad_size = randomized_quad_size(&mut random);
        let _base_velocity_y = random.f32();
        let mut state = ParticleState::new(position);
        state.set_size(0.01_f32, 0.01_f32);
        state.lifetime = (8.0_f64 / (f64::from(random.f32()) * 0.8_f64 + 0.2_f64)) as u32;
        state.velocity = auxiliary;
        let mut particle = Self {
            state,
            quad: QuadState::new(sprite, quad_size),
            sprites,
        };
        particle
            .quad
            .set_sprite_from_age(&particle.state, particle.sprites.as_ref());
        particle
    }
}

impl Particle for WakeParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.state.previous_position = self.state.position;
        let lifetime = self.state.lifetime;
        let life = 60 - lifetime as i32;
        self.state.lifetime = lifetime.saturating_sub(1);
        if lifetime == 0 {
            self.remove();
        } else {
            self.move_by(context, self.state.velocity);
            self.state.velocity *= f64::from(0.98_f32);
            // setSize animates bounds only; SingleQuad's random quad size is
            // unchanged.
            let size = life as f32 * 0.001_f32;
            self.set_size(size, size);
            self.quad.sprite = self.sprites.get((life % 4) as u32, 4);
        }
    }
}

impl SingleQuadParticle for WakeParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) const WAKE: SpriteRegistration<SimpleParticleType, WakeParticle> =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, _| {
        WakeParticle::new(position, auxiliary, Rc::clone(sprites))
    });
