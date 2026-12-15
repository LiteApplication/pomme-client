use glam::DVec3;

use super::super::particle::{Particle, ParticleState, bounds_at, particle_impl};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::{ParticleLayer, ParticleLight};
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::world::level::LevelContext;

pub struct FlyStraightTowardsParticle {
    state: ParticleState,
    quad: QuadState,
    anchor: DVec3,
    start_color: u32,
    end_color: u32,
}

impl FlyStraightTowardsParticle {
    fn new(anchor: DVec3, auxiliary: DVec3, sprite: AtlasRegion) -> Self {
        let mut random = fastrand::Rng::new();
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let _base_quad_size = randomized_quad_size(&mut random);
        let position = anchor + auxiliary;
        let quad_size = 0.1_f32 * (random.f32() * 0.5_f32 + 0.2_f32);
        let lifetime = (random.f32() * 5.0_f32) as u32 + 25;
        let mut state = ParticleState::new(position);
        state.bounds = bounds_at(anchor, 0.2, 0.2);
        state.velocity = auxiliary;
        state.has_physics = false;
        state.lifetime = lifetime;
        Self {
            state,
            quad: QuadState::new(sprite, quad_size),
            anchor,
            start_color: 0xff45aefe,
            end_color: 0xffffffff,
        }
    }
}

impl Particle for FlyStraightTowardsParticle {
    particle_impl!(quad);

    fn tick(&mut self, _context: &mut LevelContext<'_>) {
        if !self.state.advance_age() {
            self.remove();
        } else {
            let progress = self.state.age as f32 / self.state.lifetime as f32;
            let pos = 1.0_f32 - progress;
            self.state.position = self.anchor + self.state.velocity * f64::from(pos);
            let channel = |shift: u32| {
                let start = ((self.start_color >> shift) & 255) as i32;
                let end = ((self.end_color >> shift) & 255) as i32;
                (start + (progress * (end - start) as f32).floor() as i32) as f32 / 255.0_f32
            };
            self.quad.color = [channel(16), channel(8), channel(0)];
            self.quad.alpha = channel(24);
        }
    }

    fn get_light_coords(&self, world: &LevelContext<'_>, _partial_tick: f32) -> ParticleLight {
        let base = world.get_light_coords(self.state.position);
        ParticleLight {
            block: 240,
            sky: base.sky,
        }
    }
}

impl SingleQuadParticle for FlyStraightTowardsParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) const OMINOUS_SPAWNING: SpriteRegistration<
    SimpleParticleType,
    FlyStraightTowardsParticle,
> = SpriteRegistration::new(|sprites, _, world, position, auxiliary, random| {
    let mut particle =
        FlyStraightTowardsParticle::new(position, auxiliary, sprites.get_random(random));
    particle.scale(world.get_random().next_float() * (5.0_f32 - 3.0_f32) + 3.0_f32);
    particle
});
