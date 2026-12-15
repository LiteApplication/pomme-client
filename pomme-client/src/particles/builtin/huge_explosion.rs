//! Concrete Vanilla HugeExplosion particle and sprite provider.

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
use crate::renderer::chunk::block_lighter::LightLevels;
use crate::world::level::LevelContext;

pub struct HugeExplosionParticle {
    state: ParticleState,
    quad: QuadState,
    sprites: Rc<dyn SpriteSet>,
}

impl HugeExplosionParticle {
    fn new(position: DVec3, size: f64, sprites: Rc<dyn SpriteSet>) -> Self {
        let sprite = sprites.first();
        // OWN stream: preserve full-motion base constructor draws even though
        // this stationary tick replaces base physics. Not Java seeded parity.
        let mut random = fastrand::Rng::new();
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let velocity = randomized_motion(&mut random, DVec3::ZERO);
        let _base_quad_size = randomized_quad_size(&mut random);
        let lifetime = 6 + random.u32(0..4);
        let color = [random.f32() * 0.6_f32 + 0.4_f32; 3];
        let quad_size = 2.0_f32 * (1.0_f32 - (size as f32) * 0.5_f32);
        let mut state = ParticleState::new(position);
        state.velocity = velocity;
        state.lifetime = lifetime;
        let mut quad = QuadState::new(sprite, quad_size);
        quad.color = color;
        quad.set_sprite_from_age(&state, &*sprites);
        Self {
            state,
            quad,
            sprites,
        }
    }
}

impl Particle for HugeExplosionParticle {
    particle_impl!(quad);

    fn tick(&mut self, _context: &mut LevelContext<'_>) {
        if !self.state.advance_age() {
            self.remove();
        } else {
            self.quad.set_sprite_from_age(&self.state, &*self.sprites);
        }
    }

    fn get_light_coords(&self, _world: &LevelContext<'_>, _partial_tick: f32) -> ParticleLight {
        ParticleLight {
            block: LightLevels::FULL_BRIGHT.block() * 16,
            sky: LightLevels::FULL_BRIGHT.sky() * 16,
        }
    }
}

impl SingleQuadParticle for HugeExplosionParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) const HUGE_EXPLOSION: SpriteRegistration<
    SimpleParticleType,
    HugeExplosionParticle,
> = SpriteRegistration::new(|sprites, _, _, position, auxiliary, _| {
    HugeExplosionParticle::new(position, auxiliary.x, Rc::clone(sprites))
});

pub(in crate::particles) const SONIC_BOOM: SpriteRegistration<
    SimpleParticleType,
    HugeExplosionParticle,
> = SpriteRegistration::new(|sprites, _, _, position, auxiliary, _| {
    // COMPAT: Source's constructor-only SonicBoom subclass reuses Huge's
    // simulation through its canonical provider, like the WhiteSmoke/Town
    // constructor variants.
    let mut particle = HugeExplosionParticle::new(position, auxiliary.x, Rc::clone(sprites));
    particle.state.lifetime = 16;
    particle.quad.quad_size = 1.5_f32;
    particle
        .quad
        .set_sprite_from_age(&particle.state, &*particle.sprites);
    particle
});
