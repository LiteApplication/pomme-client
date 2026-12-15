//! Concrete Vanilla squid ink behavior and description-bound sprite providers.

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
use crate::position::BlockPos;
use crate::renderer::chunk::block_lighter::LightLevels;
use crate::world::level::LevelContext;

pub struct SquidInkParticle {
    state: ParticleState,
    quad: QuadState,
    sprites: Rc<dyn SpriteSet>,
}

impl SquidInkParticle {
    fn new(position: DVec3, auxiliary: DVec3, color: u32, sprites: Rc<dyn SpriteSet>) -> Self {
        let sprite = sprites.first();
        let mut random = fastrand::Rng::new();
        // Position-only superclass construction still draws its overwritten
        // lifetime.
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let quad_size = randomized_quad_size(&mut random);
        let mut particle = Self {
            state: ParticleState {
                friction: 0.92,
                velocity: auxiliary,
                has_physics: false,
                ..ParticleState::new(position)
            },
            quad: QuadState::new(sprite, quad_size),
            sprites,
        };
        particle.quad.quad_size = 0.5;
        particle.quad.color = [
            ((color >> 16) & 0xff) as f32 / 255.0,
            ((color >> 8) & 0xff) as f32 / 255.0,
            (color & 0xff) as f32 / 255.0,
        ];
        particle.state.lifetime =
            (particle.quad.quad_size * 12.0 / (random.f32() * 0.8 + 0.2)) as u32;
        particle.quad.sprite = particle
            .sprites
            .get(particle.state.age, particle.state.lifetime);
        particle
    }
}

impl Particle for SquidInkParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.super_tick(context);
        if self.state.removed {
            return;
        }
        self.quad.set_sprite_from_age(&self.state, &*self.sprites);
        if self.state.age > self.state.lifetime / 2 {
            self.quad.alpha = 1.0
                - (self.state.age as f32 - (self.state.lifetime / 2) as f32)
                    / self.state.lifetime as f32;
        }
        if context
            .block_state_table()
            .block_state_data(context.get_block_state(BlockPos::containing(self.state.position)))
            .is_air()
        {
            self.state.velocity.y -= f64::from(0.0074_f32);
        }
    }

    fn get_light_coords(&self, _world: &LevelContext<'_>, _partial_tick: f32) -> ParticleLight {
        ParticleLight {
            block: LightLevels::FULL_BRIGHT.block() * 16,
            sky: LightLevels::FULL_BRIGHT.sky() * 16,
        }
    }
}

impl SingleQuadParticle for SquidInkParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Translucent
    }
}

pub(in crate::particles) const SQUID_INK: SpriteRegistration<SimpleParticleType, SquidInkParticle> =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, _| {
        SquidInkParticle::new(position, auxiliary, 0xff00_0000, Rc::clone(sprites))
    });

pub(in crate::particles) const GLOW_SQUID_INK: SpriteRegistration<
    SimpleParticleType,
    SquidInkParticle,
> = SpriteRegistration::new(|sprites, _, _, position, auxiliary, _| {
    SquidInkParticle::new(position, auxiliary, 0xff33_cc99, Rc::clone(sprites))
});
