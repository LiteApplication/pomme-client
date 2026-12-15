use glam::DVec3;

use super::super::particle::{
    Particle, ParticleState, move_without_collision, particle_impl, randomized_motion,
};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::ParticleLayer;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::world::level::LevelContext;

pub struct SuspendedTownParticle {
    state: ParticleState,
    quad: QuadState,
}

impl SuspendedTownParticle {
    fn new(position: DVec3, auxiliary: DVec3, sprite: AtlasRegion) -> Self {
        let mut random = fastrand::Rng::new();
        let mut state = ParticleState::new(position);
        // Preserve the overwritten base lifetime in the constructor's own RNG
        // stream.
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let mut velocity = randomized_motion(&mut random, auxiliary);
        let mut quad_size = randomized_quad_size(&mut random);
        let brightness = random.f32() * 0.1_f32 + 0.2_f32;
        state.set_size(0.02, 0.02);
        quad_size *= random.f32() * 0.6_f32 + 0.5_f32;
        velocity *= f64::from(0.02_f32);
        state.lifetime = (20.0_f64 / (f64::from(random.f32()) * 0.8_f64 + 0.2_f64)) as u32;
        state.velocity = velocity;
        let mut quad = QuadState::new(sprite, quad_size);
        quad.color = [brightness; 3];
        Self { state, quad }
    }
}

impl Particle for SuspendedTownParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.state.previous_position = self.state.position;
        // The unsigned remaining counter preserves post-decrement expiry at
        // zero.
        if self.state.lifetime == 0 {
            self.remove();
        } else {
            self.state.lifetime -= 1;
            self.move_by(context, self.state.velocity);
            self.state.velocity *= 0.99_f64;
        }
    }

    fn move_by(&mut self, _world: &LevelContext<'_>, displacement: DVec3) {
        move_without_collision(
            &mut self.state.bounds,
            &mut self.state.position,
            displacement,
        );
    }
}

impl SingleQuadParticle for SuspendedTownParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) const SUSPENDED_TOWN: SpriteRegistration<
    SimpleParticleType,
    SuspendedTownParticle,
> = SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
    SuspendedTownParticle::new(position, auxiliary, sprites.get_random(random))
});

pub(in crate::particles) const HAPPY_VILLAGER: SpriteRegistration<
    SimpleParticleType,
    SuspendedTownParticle,
> = SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
    let sprite = sprites.get_random(random);
    let mut particle = SuspendedTownParticle::new(position, auxiliary, sprite);
    particle.set_color([1.0_f32; 3]);
    particle
});

pub(in crate::particles) const COMPOSTER_FILL: SpriteRegistration<
    SimpleParticleType,
    SuspendedTownParticle,
> = SpriteRegistration::new(|sprites, _, world, position, auxiliary, random| {
    let sprite = sprites.get_random(random);
    let mut particle = SuspendedTownParticle::new(position, auxiliary, sprite);
    particle.set_color([1.0_f32; 3]);
    particle.set_lifetime(3 + world.get_random().next_int(5) as u32);
    particle
});

pub(in crate::particles) const EGG_CRACK: SpriteRegistration<
    SimpleParticleType,
    SuspendedTownParticle,
> = SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
    let sprite = sprites.get_random(random);
    let mut particle = SuspendedTownParticle::new(position, auxiliary, sprite);
    particle.set_color([1.0_f32; 3]);
    particle
});

pub(in crate::particles) const DOLPHIN: SpriteRegistration<
    SimpleParticleType,
    SuspendedTownParticle,
> = SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
    let sprite = sprites.get_random(random);
    let mut particle = SuspendedTownParticle::new(position, auxiliary, sprite);
    particle.set_color([0.3, 0.5, 1.0]);
    particle.set_alpha(1.0_f32 - random.next_float() * 0.7_f32);
    particle.set_lifetime(particle.get_lifetime() / 2);
    particle
});
