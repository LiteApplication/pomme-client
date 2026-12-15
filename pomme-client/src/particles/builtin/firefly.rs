use glam::DVec3;

use super::super::particle::{Particle, ParticleState, particle_impl, randomized_motion};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::{ParticleLayer, ParticleLight};
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::position::BlockPos;
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::world::level::LevelContext;

pub struct FireflyParticle {
    state: ParticleState,
    quad: QuadState,
    random: fastrand::Rng,
}

impl FireflyParticle {
    fn new(position: DVec3, auxiliary: DVec3, sprite: AtlasRegion) -> Self {
        let mut random = fastrand::Rng::new();
        let lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let mut velocity = randomized_motion(&mut random, auxiliary);
        let mut quad_size = randomized_quad_size(&mut random);
        quad_size *= 0.75_f32;
        velocity.y *= f64::from(0.8_f32);
        velocity.x *= f64::from(0.8_f32);
        velocity.z *= f64::from(0.8_f32);
        let mut state = ParticleState::new(position);
        state.velocity = velocity;
        state.lifetime = lifetime;
        state.friction = 0.96;
        state.speed_up_when_y_motion_is_blocked = true;
        Self {
            state,
            quad: QuadState::new(sprite, quad_size),
            random,
        }
    }

    fn lifetime_progress(&self, current_age: f32) -> f32 {
        (current_age / self.state.lifetime as f32).clamp(0.0, 1.0)
    }

    fn fade_amount(progress: f32, fade_in_time: f32, fade_out_time: f32) -> f32 {
        if progress >= 1.0_f32 - fade_in_time {
            (1.0_f32 - progress) / fade_in_time
        } else if progress <= fade_out_time {
            progress / fade_out_time
        } else {
            1.0
        }
    }
}

impl Particle for FireflyParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.super_tick(context);
        let state = context.get_block_state(BlockPos::containing(self.state.position));
        if !context.block_state_table().block_state_data(state).is_air() {
            self.remove();
        } else {
            self.set_alpha(Self::fade_amount(
                self.lifetime_progress(self.state.age as f32),
                0.3,
                0.5,
            ));
            if self.random.f32() > 0.95_f32 || self.state.age == 1 {
                let x = -0.05_f32 + 0.1_f32 * self.random.f32();
                let y = -0.05_f32 + 0.1_f32 * self.random.f32();
                let z = -0.05_f32 + 0.1_f32 * self.random.f32();
                self.set_velocity(DVec3::new(f64::from(x), f64::from(y), f64::from(z)));
            }
        }
    }

    fn get_light_coords(&self, _world: &LevelContext<'_>, partial_tick: f32) -> ParticleLight {
        let progress = self.lifetime_progress(self.state.age as f32 + partial_tick);
        ParticleLight {
            block: (255.0_f32 * Self::fade_amount(progress, 0.1, 0.3)) as u8,
            sky: 0,
        }
    }
}

impl SingleQuadParticle for FireflyParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Translucent
    }
}

pub(in crate::particles) const FIREFLY: SpriteRegistration<SimpleParticleType, FireflyParticle> =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
        let x = 0.5 - random.next_double();
        let y = if random.next_boolean() {
            auxiliary.y
        } else {
            -auxiliary.y
        };
        let z = 0.5 - random.next_double();
        let sprite = sprites.get_random(random);
        let mut particle = FireflyParticle::new(position, DVec3::new(x, y, z), sprite);
        particle.set_lifetime(random.next_int(101) as u32 + 200);
        particle.scale(1.5);
        particle.set_alpha(0.0);
        particle
    });
