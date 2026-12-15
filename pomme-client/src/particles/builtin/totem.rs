use std::rc::Rc;

use glam::DVec3;

use super::super::particle::{Particle, ParticleState, particle_impl};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::{ParticleLayer, ParticleLight};
use super::super::resources::sprite_set::SpriteSet;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::renderer::chunk::block_lighter::LightLevels;
use crate::world::level::LevelContext;

pub struct TotemParticle {
    state: ParticleState,
    quad: QuadState,
    sprites: Rc<dyn SpriteSet>,
}

impl TotemParticle {
    fn new(position: DVec3, auxiliary: DVec3, sprites: Rc<dyn SpriteSet>) -> Self {
        let sprite = sprites.first();
        let mut random = fastrand::Rng::new();
        // Position-only superclass construction still draws its overwritten
        // lifetime.
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let mut quad_size = randomized_quad_size(&mut random);
        let mut state = ParticleState::new(position);
        state.gravity = 1.25;
        state.friction = 0.6;
        state.velocity = auxiliary;
        state.lifetime = 60 + random.u32(0..12);
        quad_size *= 0.75;
        let mut particle = Self {
            state,
            quad: QuadState::new(sprite, quad_size),
            sprites,
        };
        particle.quad.sprite = particle
            .sprites
            .get(particle.state.age, particle.state.lifetime);
        particle.quad.color = if random.u32(0..4) == 0 {
            [
                0.6 + random.f32() * 0.2,
                0.6 + random.f32() * 0.3,
                random.f32() * 0.2,
            ]
        } else {
            [
                0.1 + random.f32() * 0.2,
                0.4 + random.f32() * 0.3,
                random.f32() * 0.2,
            ]
        };
        particle
    }
}

impl Particle for TotemParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.super_tick(context);
        self.quad.set_sprite_from_age(&self.state, &*self.sprites);
        // SimpleAnimatedParticle updates alpha even on the expiration tick.
        if self.state.age > self.state.lifetime / 2 {
            self.quad.alpha = 1.0
                - (self.state.age as f32 - (self.state.lifetime / 2) as f32)
                    / self.state.lifetime as f32;
        }
    }

    fn get_light_coords(&self, _world: &LevelContext<'_>, _partial_tick: f32) -> ParticleLight {
        ParticleLight {
            block: LightLevels::FULL_BRIGHT.block() * 16,
            sky: LightLevels::FULL_BRIGHT.sky() * 16,
        }
    }
}

impl SingleQuadParticle for TotemParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Translucent
    }
}

pub(in crate::particles) const TOTEM: SpriteRegistration<SimpleParticleType, TotemParticle> =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, _| {
        TotemParticle::new(position, auxiliary, Rc::clone(sprites))
    });
