//! Concrete Vanilla Note behavior and its description-bound provider.

use glam::DVec3;

use super::super::particle::{Particle, ParticleState, particle_impl, randomized_motion};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::ParticleLayer;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::renderer::chunk::atlas::AtlasRegion;

pub struct NoteParticle {
    state: ParticleState,
    quad: QuadState,
}

impl NoteParticle {
    fn new(position: DVec3, color: f64, sprite: AtlasRegion) -> Self {
        let mut random = fastrand::Rng::new();
        // Preserve the full-motion base constructor's overwritten lifetime
        // draw.
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let mut velocity = randomized_motion(&mut random, DVec3::ZERO);
        let mut quad_size = randomized_quad_size(&mut random);
        velocity *= f64::from(0.01_f32);
        velocity.y += 0.2;
        quad_size *= 1.5;
        let mut state = ParticleState::new(position);
        state.velocity = velocity;
        state.friction = 0.66;
        state.speed_up_when_y_motion_is_blocked = true;
        state.lifetime = 6;
        let mut quad = QuadState::new(sprite, quad_size);
        quad.color = note_color(color);
        Self { state, quad }
    }
}

fn note_color(color: f64) -> [f32; 3] {
    [0.0_f32, 0.33333334_f32, 0.6666667_f32].map(|offset| {
        let angle = (color as f32 + offset) * std::f32::consts::TAU;
        // Evaluate the selected Source Mth table entry, not sin(angle).
        let index = ((f64::from(angle) * 10430.378350470453) as i64) & 65535;
        let sine = (index as f64 / 10430.378350470453).sin() as f32;
        (sine * 0.65 + 0.35).max(0.0)
    })
}

impl Particle for NoteParticle {
    particle_impl!(quad);
}

impl SingleQuadParticle for NoteParticle {
    quad_impl!();

    fn get_quad_size(&self, partial_tick: f32) -> f32 {
        self.quad.grown_quad_size(&self.state, partial_tick)
    }

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) const NOTE: SpriteRegistration<SimpleParticleType, NoteParticle> =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
        NoteParticle::new(position, auxiliary.x, sprites.get_random(random))
    });
