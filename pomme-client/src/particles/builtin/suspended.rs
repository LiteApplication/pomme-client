use glam::DVec3;

use super::super::particle::{Particle, ParticleState, particle_impl, randomized_motion};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::ParticleLayer;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::{ParticleLimit, SimpleParticleType};
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::util::random_source::RandomSource;

pub struct SuspendedParticle {
    state: ParticleState,
    quad: QuadState,
    limit: Option<ParticleLimit>,
}

impl SuspendedParticle {
    fn new(position: DVec3, sprite: AtlasRegion) -> Self {
        Self::with_auxiliary(position, sprite, None)
    }

    fn with_velocity(position: DVec3, sprite: AtlasRegion, auxiliary: DVec3) -> Self {
        Self::with_auxiliary(position, sprite, Some(auxiliary))
    }

    fn with_auxiliary(position: DVec3, sprite: AtlasRegion, auxiliary: Option<DVec3>) -> Self {
        let position = position - DVec3::new(0.0, 0.125, 0.0);
        let mut random = fastrand::Rng::new();
        // Preserve base lifetime before optional motion and the three quad/life
        // draws.
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let (velocity, quad_offset) = match auxiliary {
            Some(auxiliary) => (randomized_motion(&mut random, auxiliary), 0.6_f32),
            None => (DVec3::ZERO, 0.2_f32),
        };
        let mut quad_size = randomized_quad_size(&mut random);
        quad_size *= random.f32() * 0.6_f32 + quad_offset;
        let lifetime = (16.0_f64 / (f64::from(random.f32()) * 0.8_f64 + 0.2_f64)) as u32;
        let mut state = ParticleState::new(position);
        state.set_size(0.01, 0.01);
        state.velocity = velocity;
        state.has_physics = false;
        state.friction = 1.0;
        state.lifetime = lifetime;
        Self {
            state,
            quad: QuadState::new(sprite, quad_size),
            limit: None,
        }
    }
}

impl Particle for SuspendedParticle {
    particle_impl!(quad);

    fn get_particle_limit(&self) -> Option<ParticleLimit> {
        self.limit
    }
}

impl SingleQuadParticle for SuspendedParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) const UNDERWATER: SpriteRegistration<
    SimpleParticleType,
    SuspendedParticle,
> = SpriteRegistration::new(|sprites, _, _, position, _, random| {
    let sprite = sprites.get_random(random);
    let mut particle = SuspendedParticle::new(position, sprite);
    particle.set_color([0.4, 0.4, 0.7]);
    particle
});

pub(in crate::particles) const SPORE_BLOSSOM_AIR: SpriteRegistration<
    SimpleParticleType,
    SuspendedParticle,
> = SpriteRegistration::new(|sprites, _, _, position, _, random| {
    let sprite = sprites.get_random(random);
    let mut particle = SuspendedParticle::with_velocity(
        position,
        sprite,
        DVec3::new(0.0, f64::from(-0.8_f32), 0.0),
    );
    particle.state.lifetime = (random.next_int(501) + 500) as u32;
    particle.state.gravity = 0.01_f32;
    particle.set_color([0.32, 0.5, 0.22]);
    particle.limit = Some(ParticleLimit { limit: 1000 });
    particle
});

fn crimson_gaussian(random: &RandomSource) -> f64 {
    loop {
        let x = 2.0 * random.next_double() - 1.0;
        let y = 2.0 * random.next_double() - 1.0;
        let squared = x * x + y * y;
        if squared > 0.0 && squared < 1.0 {
            return x * (-2.0 * squared.ln() / squared).sqrt();
        }
    }
}

pub(in crate::particles) const CRIMSON_SPORE: SpriteRegistration<
    SimpleParticleType,
    SuspendedParticle,
> = SpriteRegistration::new(|sprites, _, _, position, _, random| {
    let x = crimson_gaussian(random) * f64::from(1.0e-6_f32);
    let y = crimson_gaussian(random) * f64::from(1.0e-4_f32);
    let z = crimson_gaussian(random) * f64::from(1.0e-6_f32);
    let sprite = sprites.get_random(random);
    let mut particle = SuspendedParticle::with_velocity(position, sprite, DVec3::new(x, y, z));
    particle.set_color([0.9, 0.4, 0.5]);
    particle
});

pub(in crate::particles) const WARPED_SPORE: SpriteRegistration<
    SimpleParticleType,
    SuspendedParticle,
> = SpriteRegistration::new(|sprites, _, _, position, _, random| {
    let y = f64::from(random.next_float()) * -1.9 * f64::from(random.next_float()) * 0.1;
    let sprite = sprites.get_random(random);
    let mut particle = SuspendedParticle::with_velocity(position, sprite, DVec3::new(0.0, y, 0.0));
    particle.set_color([0.1, 0.1, 0.3]);
    particle.set_size(0.001, 0.001);
    particle
});
