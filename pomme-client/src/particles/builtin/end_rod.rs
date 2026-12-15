//! Concrete Vanilla EndRod behavior and description-bound sprite provider.

use std::rc::Rc;

use glam::DVec3;

use super::super::particle::{Particle, ParticleState, move_without_collision, particle_impl};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::{ParticleLayer, ParticleLight};
use super::super::resources::sprite_set::SpriteSet;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::world::level::LevelContext;

pub struct EndRodParticle {
    state: ParticleState,
    quad: QuadState,
    fade_color: [f32; 3],
    sprites: Rc<dyn SpriteSet>,
}

impl EndRodParticle {
    fn new(position: DVec3, auxiliary: DVec3, sprites: Rc<dyn SpriteSet>) -> Self {
        let sprite = sprites.first();
        // Vanilla owns an independent construction stream, not the engine RNG.
        let mut random = fastrand::Rng::new();
        // The overwritten base lifetime still consumes its float draw.
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let mut quad_size = randomized_quad_size(&mut random);
        quad_size *= 0.75;
        let lifetime = 60 + random.usize(..12) as u32;
        let mut state = ParticleState::new(position);
        state.velocity = auxiliary;
        state.lifetime = lifetime;
        state.gravity = 0.0125;
        state.friction = 0.91;
        let mut quad = QuadState::new(sprite, quad_size);
        quad.set_sprite_from_age(&state, &*sprites);
        Self {
            state,
            quad,
            fade_color: [242.0 / 255.0, 222.0 / 255.0, 201.0 / 255.0],
            sprites,
        }
    }
}

impl Particle for EndRodParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.super_tick(context);
        self.quad.set_sprite_from_age(&self.state, &*self.sprites);
        // SimpleAnimatedParticle fades even on the expiration tick.
        if self.state.age > self.state.lifetime / 2 {
            self.quad.alpha = 1.0
                - (self.state.age as f32 - (self.state.lifetime / 2) as f32)
                    / self.state.lifetime as f32;
            for (color, target) in self.quad.color.iter_mut().zip(self.fade_color) {
                *color += (target - *color) * 0.2;
            }
        }
    }

    fn move_by(&mut self, _world: &LevelContext<'_>, displacement: DVec3) {
        move_without_collision(
            &mut self.state.bounds,
            &mut self.state.position,
            displacement,
        );
    }

    fn get_light_coords(&self, _world: &LevelContext<'_>, _partial_tick: f32) -> ParticleLight {
        ParticleLight {
            block: 240,
            sky: 240,
        }
    }
}

impl SingleQuadParticle for EndRodParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Translucent
    }
}

pub(in crate::particles) const END_ROD: SpriteRegistration<SimpleParticleType, EndRodParticle> =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, _| {
        EndRodParticle::new(position, auxiliary, Rc::clone(sprites))
    });
