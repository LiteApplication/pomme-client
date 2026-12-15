//! Vanilla `ShriekParticle`: two crossed, camera-independent quads that rise
//! after a delay.

use std::f32::consts::{FRAC_PI_3, PI};

use glam::{DVec3, EulerRot, Quat};

use super::super::particle::{Particle, ParticleState, particle_impl};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::{ParticleLayer, ParticleLight, ParticleView, QuadParticleRenderState};
use super::super::shriek_particle_option::ShriekParticleOption;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, extract_rotated_quad, quad_impl,
};
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::world::level::LevelContext;

const MAGICAL_X_ROT: f32 = FRAC_PI_3;
const QUAD_SIZE: f32 = 0.85;
const LIFETIME: u32 = 30;
const SIZE_GROWTH: f32 = 0.75;
const MAX_BLOCK_LIGHT: u8 = 240;

pub struct ShriekParticle {
    state: ParticleState,
    quad: QuadState,
    delay: i32,
}

impl ShriekParticle {
    fn new(position: DVec3, delay: i32, sprite: AtlasRegion) -> Self {
        let mut state = ParticleState::new(position);
        state.gravity = 0.0;
        state.lifetime = LIFETIME;
        state.velocity = DVec3::new(0.0, 0.1, 0.0);
        Self {
            state,
            quad: QuadState::new(sprite, QUAD_SIZE),
            delay,
        }
    }

    fn age_fraction(&self, partial_tick: f32) -> f32 {
        (self.state.age as f32 + partial_tick) / self.state.lifetime as f32
    }
}

impl Particle for ShriekParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        if self.delay > 0 {
            self.delay -= 1;
        } else {
            self.super_tick(context);
        }
    }

    fn get_light_coords(&self, world: &LevelContext<'_>, _partial_tick: f32) -> ParticleLight {
        let mut light = world.get_light_coords(self.state.position);
        light.block = MAX_BLOCK_LIGHT;
        light
    }
}

impl SingleQuadParticle for ShriekParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Translucent
    }

    fn get_quad_size(&self, partial_tick: f32) -> f32 {
        self.quad.quad_size * (self.age_fraction(partial_tick) * SIZE_GROWTH).clamp(0.0, 1.0)
    }

    fn get_alpha(&self, partial_tick: f32) -> f32 {
        1.0 - self.age_fraction(partial_tick).clamp(0.0, 1.0)
    }

    fn extract(
        &self,
        world: &LevelContext<'_>,
        view: &ParticleView<'_>,
        output: &mut Vec<QuadParticleRenderState>,
    ) {
        if self.delay > 0 {
            return;
        }
        extract_rotated_quad(
            self,
            world,
            view,
            Quat::from_rotation_x(-MAGICAL_X_ROT),
            output,
        );
        extract_rotated_quad(
            self,
            world,
            view,
            Quat::from_euler(EulerRot::YXZ, -PI, MAGICAL_X_ROT, 0.0),
            output,
        );
    }
}

pub(in crate::particles) const SHRIEK: SpriteRegistration<ShriekParticleOption, ShriekParticle> =
    SpriteRegistration::new(|sprites, options, _, position, _, random| {
        let mut particle =
            ShriekParticle::new(position, options.get_delay(), sprites.get_random(random));
        particle.set_alpha(1.0);
        particle
    });

#[cfg(test)]
mod tests {
    use super::*;

    fn shriek(delay: i32) -> ShriekParticle {
        ShriekParticle::new(DVec3::ZERO, delay, AtlasRegion::UNIT)
    }

    #[test]
    fn constructor_overrides_the_inherited_motion_and_lifetime() {
        let particle = shriek(4);
        assert_eq!(particle.state.lifetime, 30);
        assert_eq!(particle.state.velocity, DVec3::new(0.0, 0.1, 0.0));
        assert_eq!(particle.state.gravity, 0.0);
        assert_eq!(particle.quad.quad_size, 0.85);
    }

    #[test]
    fn size_grows_to_three_quarters_of_the_quad_by_the_end_of_life() {
        let mut particle = shriek(0);
        assert_eq!(particle.get_quad_size(0.0), 0.0);
        particle.state.age = 30;
        assert_eq!(particle.get_quad_size(0.0), 0.85 * 0.75);
        particle.state.age = 6;
        assert_eq!(particle.get_quad_size(0.0), 0.85 * (6.0 / 30.0 * 0.75));
    }

    #[test]
    fn alpha_fades_linearly_to_zero() {
        let mut particle = shriek(0);
        assert_eq!(particle.get_alpha(0.0), 1.0);
        particle.state.age = 15;
        assert_eq!(particle.get_alpha(0.0), 0.5);
        particle.state.age = 30;
        assert_eq!(particle.get_alpha(5.0), 0.0);
    }
}
