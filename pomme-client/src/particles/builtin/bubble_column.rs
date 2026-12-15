use glam::DVec3;

use super::super::particle::{Particle, ParticleState, particle_impl};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::ParticleLayer;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::position::BlockPos;
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::world::block::FluidKind;
use crate::world::level::LevelContext;

pub struct BubbleColumnUpParticle {
    state: ParticleState,
    quad: QuadState,
}

impl BubbleColumnUpParticle {
    fn new(position: DVec3, auxiliary: DVec3, sprite: AtlasRegion) -> Self {
        // COMPAT: Own constructor stream and source draw order, not Java seed
        // parity.
        let mut random = fastrand::Rng::new();
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let mut quad = QuadState::new(sprite, randomized_quad_size(&mut random));
        quad.quad_size *= random.f32() * 0.6_f32 + 0.2_f32;
        let mut state = ParticleState::new(position);
        state.set_size(0.02, 0.02);
        state.velocity = DVec3::new(
            auxiliary.x * f64::from(0.2_f32)
                + f64::from((random.f32() * 2.0_f32 - 1.0_f32) * 0.02_f32),
            auxiliary.y * f64::from(0.2_f32)
                + f64::from((random.f32() * 2.0_f32 - 1.0_f32) * 0.02_f32),
            auxiliary.z * f64::from(0.2_f32)
                + f64::from((random.f32() * 2.0_f32 - 1.0_f32) * 0.02_f32),
        );
        state.lifetime = (40.0_f64 / (f64::from(random.f32()) * 0.8_f64 + 0.2_f64)) as u32;
        state.gravity = -0.125;
        state.friction = 0.85;
        Self { state, quad }
    }
}

impl Particle for BubbleColumnUpParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.super_tick(context);
        if self.is_alive() && !is_water(context, self.state.position) {
            self.remove();
        }
    }
}

impl SingleQuadParticle for BubbleColumnUpParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub struct WaterCurrentDownParticle {
    state: ParticleState,
    quad: QuadState,
    angle: f32,
}

impl WaterCurrentDownParticle {
    fn new(position: DVec3, sprite: AtlasRegion) -> Self {
        let mut random = fastrand::Rng::new();
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let mut quad = QuadState::new(sprite, randomized_quad_size(&mut random));
        let mut state = ParticleState::new(position);
        state.lifetime = (random.f32() * 60.0_f32) as u32 + 30;
        state.set_size(0.02, 0.02);
        quad.quad_size *= random.f32() * 0.6_f32 + 0.2_f32;
        state.velocity = DVec3::new(0.0, -0.05, 0.0);
        state.has_physics = false;
        state.gravity = 0.002;
        Self {
            state,
            quad,
            angle: 0.0,
        }
    }
}

impl Particle for WaterCurrentDownParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        if !self.state.advance_age() {
            self.remove();
        } else {
            let scaled_angle = f64::from(self.angle) * 10430.378350470453_f64;
            self.state.velocity.x += f64::from(0.6_f32 * mth_sample(scaled_angle + 16384.0_f64));
            self.state.velocity.z += f64::from(0.6_f32 * mth_sample(scaled_angle));
            self.state.velocity.x *= 0.07_f64;
            self.state.velocity.z *= 0.07_f64;
            self.move_by(context, self.state.velocity);
            if !is_water(context, self.state.position) || self.state.on_ground {
                self.remove();
            }
            self.angle += 0.08_f32;
        }
    }
}

impl SingleQuadParticle for WaterCurrentDownParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(super) fn is_water(world: &LevelContext<'_>, position: DVec3) -> bool {
    // COMPAT: Vanilla FluidTags.WATER equivalence; custom fluid tags are
    // unsupported.
    let pos = BlockPos::containing(position);
    world
        .block_state_table()
        .block_state_data(world.get_block_state(pos))
        .fluid()
        .kind
        == FluidKind::Water
}

fn mth_sample(scaled_index: f64) -> f32 {
    // COMPAT: 26.3 double/long index and divided table samples, without a
    // cache. Java Math.sin versus Rust platform sine has no bit-parity
    // guarantee.
    let index = (scaled_index as i64) & 65535;
    (index as f64 / 10430.378350470453_f64).sin() as f32
}

pub(in crate::particles) const BUBBLE_COLUMN_UP: SpriteRegistration<
    SimpleParticleType,
    BubbleColumnUpParticle,
> = SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
    BubbleColumnUpParticle::new(position, auxiliary, sprites.get_random(random))
});

pub(in crate::particles) const WATER_CURRENT_DOWN: SpriteRegistration<
    SimpleParticleType,
    WaterCurrentDownParticle,
> = SpriteRegistration::new(|sprites, _, _, position, _, random| {
    WaterCurrentDownParticle::new(position, sprites.get_random(random))
});
