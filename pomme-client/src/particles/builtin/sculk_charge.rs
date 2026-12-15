//! Vanilla `SculkChargeParticle` and its provider, which applies the option's
//! roll.

use std::rc::Rc;

use glam::DVec3;

use super::super::particle::{Particle, ParticleState, particle_impl, randomized_motion};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::{ParticleLayer, ParticleLight};
use super::super::resources::sprite_set::SpriteSet;
use super::super::sculk_charge_particle_options::SculkChargeParticleOptions;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use crate::world::level::LevelContext;

const SCALE: f32 = 1.5;
const FRICTION: f32 = 0.96;
const MAX_BLOCK_LIGHT: u8 = 240;

pub struct SculkChargeParticle {
    state: ParticleState,
    quad: QuadState,
    sprites: Rc<dyn SpriteSet>,
}

impl SculkChargeParticle {
    fn new(position: DVec3, auxiliary: DVec3, sprites: Rc<dyn SpriteSet>) -> Self {
        let mut random = fastrand::Rng::new();
        let mut state = ParticleState::new(position);
        state.lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        state.velocity = randomized_motion(&mut random, auxiliary);
        let quad = QuadState::new(sprites.first(), randomized_quad_size(&mut random));
        state.friction = FRICTION;
        let mut particle = Self {
            state,
            quad,
            sprites,
        };
        particle.scale(SCALE);
        particle.state.has_physics = false;
        particle
            .quad
            .set_sprite_from_age(&particle.state, &*particle.sprites);
        particle
    }
}

impl Particle for SculkChargeParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.super_tick(context);
        self.quad.set_sprite_from_age(&self.state, &*self.sprites);
    }

    fn get_light_coords(&self, world: &LevelContext<'_>, _partial_tick: f32) -> ParticleLight {
        let mut light = world.get_light_coords(self.state.position);
        light.block = MAX_BLOCK_LIGHT;
        light
    }
}

impl SingleQuadParticle for SculkChargeParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Translucent
    }
}

pub(in crate::particles) const SCULK_CHARGE: SpriteRegistration<
    SculkChargeParticleOptions,
    SculkChargeParticle,
> = SpriteRegistration::new(|sprites, options, _, position, auxiliary, random| {
    let mut particle = SculkChargeParticle::new(position, auxiliary, Rc::clone(sprites));
    particle.set_alpha(1.0);
    particle.set_velocity(auxiliary);
    particle.quad.previous_roll = options.roll();
    particle.quad.roll = options.roll();
    particle.set_lifetime(random.next_int(12) as u32 + 8);
    particle
});

#[cfg(test)]
mod tests {
    use super::super::test_support::fixed_sprites;
    use super::*;

    #[test]
    fn constructor_scales_the_quad_and_drops_physics() {
        let particle = SculkChargeParticle::new(DVec3::ZERO, DVec3::ZERO, fixed_sprites());
        assert!(particle.quad.quad_size >= 0.1 * SCALE);
        assert!(particle.quad.quad_size < 0.2 * SCALE);
        assert_eq!(particle.state.width, 0.2 * SCALE);
        assert_eq!(particle.state.friction, FRICTION);
        assert!(!particle.state.has_physics);
        assert_eq!(particle.get_layer(), ParticleLayer::Translucent);
    }
}
