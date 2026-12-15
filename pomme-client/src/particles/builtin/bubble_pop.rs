//! Concrete Vanilla BubblePop behavior, with its own simulation state.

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

pub struct BubblePopParticle {
    state: ParticleState,
    quad: QuadState,
    sprites: Rc<dyn SpriteSet>,
}

impl BubblePopParticle {
    fn new(position: DVec3, auxiliary: DVec3, sprites: Rc<dyn SpriteSet>) -> Self {
        let sprite = sprites.first();
        // Own stream: preserve Java draw purposes/order, not seeded bit
        // sequences.
        let mut random = fastrand::Rng::new();
        // Position-only ancestry consumes base life even though Pop replaces
        // it.
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9 + 0.1)) as u32;
        let quad_size = randomized_quad_size(&mut random);
        let mut state = ParticleState::new(position);
        state.velocity = auxiliary;
        state.lifetime = 4;
        state.gravity = 0.008;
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

impl Particle for BubblePopParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        if !self.state.advance_age() {
            self.remove();
        } else {
            self.state.velocity.y -= f64::from(self.state.gravity);
            self.move_by(context, self.state.velocity);
            self.quad
                .set_sprite_from_age(&self.state, self.sprites.as_ref());
        }
    }
}

impl SingleQuadParticle for BubblePopParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) const BUBBLE_POP: SpriteRegistration<
    SimpleParticleType,
    BubblePopParticle,
> = SpriteRegistration::new(|sprites, _, _, position, auxiliary, _| {
    BubblePopParticle::new(position, auxiliary, Rc::clone(sprites))
});
