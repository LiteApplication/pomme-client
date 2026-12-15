//! Vanilla `TrailParticle`: an opaque, always-lit quad that homes in on a
//! fixed position.

use glam::DVec3;

use super::super::argb;
use super::super::particle::{Particle, ParticleState, particle_impl, randomized_motion};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::{ParticleLayer, ParticleLight};
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::trail_particle_option::TrailParticleOption;
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::world::level::LevelContext;

const QUAD_SIZE: f32 = 0.26;
const COLOR_SCALE_BASE: f32 = 0.875;
const COLOR_SCALE_SPREAD: f32 = 0.25;

pub struct TrailParticle {
    state: ParticleState,
    quad: QuadState,
    target: DVec3,
}

impl TrailParticle {
    fn new(
        position: DVec3,
        auxiliary: DVec3,
        target: DVec3,
        color: u32,
        sprite: AtlasRegion,
    ) -> Self {
        let mut random = fastrand::Rng::new();
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let mut state = ParticleState::new(position);
        state.velocity = randomized_motion(&mut random, auxiliary);
        let _base_quad_size = randomized_quad_size(&mut random);
        let color = argb::scale_rgb(
            color,
            COLOR_SCALE_BASE + random.f32() * COLOR_SCALE_SPREAD,
            COLOR_SCALE_BASE + random.f32() * COLOR_SCALE_SPREAD,
            COLOR_SCALE_BASE + random.f32() * COLOR_SCALE_SPREAD,
        );
        let mut quad = QuadState::new(sprite, QUAD_SIZE);
        quad.color = [argb::red(color), argb::green(color), argb::blue(color)];
        Self {
            state,
            quad,
            target,
        }
    }
}

impl Particle for TrailParticle {
    particle_impl!(quad);

    fn tick(&mut self, _context: &mut LevelContext<'_>) {
        if !self.state.advance_age() {
            self.remove();
            return;
        }
        self.state.lerp_towards(self.target);
    }

    fn get_light_coords(&self, _world: &LevelContext<'_>, _partial_tick: f32) -> ParticleLight {
        ParticleLight::FULL_BRIGHT
    }
}

impl SingleQuadParticle for TrailParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) const TRAIL: SpriteRegistration<TrailParticleOption, TrailParticle> =
    SpriteRegistration::new(|sprites, options, _, position, auxiliary, random| {
        let mut particle = TrailParticle::new(
            position,
            auxiliary,
            options.target(),
            options.color(),
            sprites.get_random(random),
        );
        particle.set_lifetime(options.duration().max(0) as u32);
        particle
    });

#[cfg(test)]
mod tests {
    use super::*;

    fn trail(color: u32) -> TrailParticle {
        TrailParticle::new(
            DVec3::ZERO,
            DVec3::ZERO,
            DVec3::new(8.0, 0.0, 0.0),
            color,
            AtlasRegion::UNIT,
        )
    }

    #[test]
    fn color_is_the_option_color_scaled_within_an_eighth() {
        let particle = trail(0x00FF_8000);
        let [red, green, blue] = particle.quad.color;
        assert!((0.87..=1.0).contains(&red));
        assert!((0.43..=0.57).contains(&green));
        assert_eq!(blue, 0.0);
        assert_eq!(particle.quad.quad_size, QUAD_SIZE);
    }

    #[test]
    fn homing_covers_a_fraction_of_the_remaining_distance() {
        let mut particle = trail(0);
        particle.state.lifetime = 4;
        particle.state.age = 2;
        particle.state.lerp_towards(particle.target);
        assert_eq!(particle.state.position.x, 4.0);
        particle.state.age = 3;
        particle.state.lerp_towards(particle.target);
        assert_eq!(particle.state.position.x, 8.0);
    }

    #[test]
    fn homing_on_the_last_tick_is_not_finite() {
        let mut particle = trail(0);
        particle.state.lifetime = 4;
        particle.state.age = 4;
        particle.state.lerp_towards(particle.target);
        assert!(!particle.state.position.x.is_finite());
    }
}
