//! Concrete Vanilla Gust particle and its two canonical sprite providers.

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

pub struct GustParticle {
    state: ParticleState,
    quad: QuadState,
    sprites: Rc<dyn SpriteSet>,
}

impl GustParticle {
    fn new(position: DVec3, sprites: Rc<dyn SpriteSet>) -> Self {
        let sprite = sprites.first();
        let mut random = fastrand::Rng::new();
        let mut particle = Self {
            state: ParticleState::new(position),
            quad: QuadState::new(sprite, 0.0),
            sprites: Rc::clone(&sprites),
        };
        // OWN position-only constructor draws; no motion or color draws.
        particle.state.lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        particle.quad.quad_size = randomized_quad_size(&mut random);
        // Source selects age zero using the base lifetime before replacing it.
        particle.set_sprite_from_age(sprites.as_ref());
        particle.state.lifetime = (12 + random.i32(0..4)) as u32;
        particle.quad.quad_size = 1.0;
        particle.set_size(1.0, 1.0);
        particle
    }
}

impl Particle for GustParticle {
    particle_impl!(quad);

    fn tick(&mut self, _context: &mut LevelContext<'_>) {
        let age = self.state.age;
        self.state.age += 1;
        if age >= self.state.lifetime {
            self.remove();
        } else if !self.state.removed {
            self.quad.sprite = self.sprites.get(self.state.age, self.state.lifetime);
        }
    }

    fn get_light_coords(&self, _world: &LevelContext<'_>, _partial_tick: f32) -> ParticleLight {
        ParticleLight {
            block: LightLevels::FULL_BRIGHT.block() * 16,
            sky: LightLevels::FULL_BRIGHT.sky() * 16,
        }
    }
}

impl SingleQuadParticle for GustParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) const GUST: SpriteRegistration<SimpleParticleType, GustParticle> =
    SpriteRegistration::new(|sprites, _, _, position, _, _| {
        GustParticle::new(position, Rc::clone(sprites))
    });

pub(in crate::particles) const SMALL_GUST: SpriteRegistration<SimpleParticleType, GustParticle> =
    SpriteRegistration::new(|sprites, _, _, position, _, _| {
        let mut particle = GustParticle::new(position, Rc::clone(sprites));
        particle.scale(0.15);
        particle
    });
