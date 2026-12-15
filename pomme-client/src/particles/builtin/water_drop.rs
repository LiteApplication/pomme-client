use glam::DVec3;

use super::super::particle::{Particle, ParticleState, particle_impl, randomized_motion};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::ParticleLayer;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::position::BlockPos;
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::world::level::LevelContext;

pub struct WaterDropParticle {
    state: ParticleState,
    quad: QuadState,
    random: fastrand::Rng,
}

impl WaterDropParticle {
    fn new(position: DVec3, sprite: AtlasRegion) -> Self {
        let mut random = fastrand::Rng::new();
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let mut velocity = randomized_motion(&mut random, DVec3::ZERO);
        let quad_size = randomized_quad_size(&mut random);
        velocity.x *= f64::from(0.3_f32);
        velocity.y = f64::from(random.f32() * 0.2_f32 + 0.1_f32);
        velocity.z *= f64::from(0.3_f32);
        let lifetime = (8.0_f64 / (f64::from(random.f32()) * 0.8_f64 + 0.2_f64)) as u32;
        let mut state = ParticleState::new(position);
        state.set_size(0.01_f32, 0.01_f32);
        state.velocity = velocity;
        state.lifetime = lifetime;
        state.gravity = 0.06;
        Self {
            state,
            quad: QuadState::new(sprite, quad_size),
            random,
        }
    }
}

impl Particle for WaterDropParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.state.previous_position = self.state.position;
        if self.state.lifetime == 0 {
            self.remove();
            return;
        }
        self.state.lifetime -= 1;
        self.state.velocity.y -= f64::from(self.state.gravity);
        self.move_by(context, self.state.velocity);
        self.state.velocity *= f64::from(0.98_f32);
        if self.state.on_ground {
            if self.random.f32() < 0.5_f32 {
                self.remove();
            }
            self.state.velocity.x *= f64::from(0.7_f32);
            self.state.velocity.z *= f64::from(0.7_f32);
        }
        let pos = BlockPos::containing(self.state.position);
        // VoxelShape.max(Y, localX, localZ) probes Z then X in Vanilla 26.3.
        let column_x = f64::from(pos.x) + (self.state.position.z - f64::from(pos.z));
        let column_z = f64::from(pos.z) + (self.state.position.x - f64::from(pos.x));
        let shape_height = context
            .get_collision_shape(pos)
            .into_iter()
            .filter(|bounds| {
                column_x >= bounds.min.x
                    && column_x < bounds.max.x
                    && column_z >= bounds.min.z
                    && column_z < bounds.max.z
            })
            .map(|bounds| bounds.max.y - f64::from(pos.y))
            .fold(f64::NEG_INFINITY, f64::max);
        let offset = shape_height.max(context.get_fluid_height(pos));
        if offset > 0.0 && self.state.position.y < f64::from(pos.y) + offset {
            self.remove();
        }
    }
}

impl SingleQuadParticle for WaterDropParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) const SPLASH: SpriteRegistration<SimpleParticleType, WaterDropParticle> =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
        let sprite = sprites.get_random(random);
        let mut particle = WaterDropParticle::new(position, sprite);
        particle.state.gravity = 0.04_f32;
        if auxiliary.y == 0.0 && (auxiliary.x != 0.0 || auxiliary.z != 0.0) {
            particle.state.velocity = DVec3::new(auxiliary.x, 0.1_f64, auxiliary.z);
        }
        particle
    });

pub(in crate::particles) const RAIN: SpriteRegistration<SimpleParticleType, WaterDropParticle> =
    SpriteRegistration::new(|sprites, _, _, position, _, random| {
        let sprite = sprites.get_random(random);
        WaterDropParticle::new(position, sprite)
    });
