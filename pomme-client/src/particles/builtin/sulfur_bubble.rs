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

pub struct SulfurBubbleParticle {
    state: ParticleState,
    quad: QuadState,
    random: fastrand::Rng,
    y_start: f64,
    y_end: f64,
    y_prev: f64,
    size_start: f32,
}

impl SulfurBubbleParticle {
    fn new(position: DVec3, xa: f64, za: f64, sprite: AtlasRegion) -> Self {
        // COMPAT: Own persistent stream and source draw order, not Java seed
        // parity.
        let mut random = fastrand::Rng::new();
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let _base_quad_size = randomized_quad_size(&mut random);
        let mut state = ParticleState::new(position);
        state.set_size(0.02, 0.02);
        state.velocity = DVec3::new(
            xa * f64::from(0.2_f32) + f64::from((random.f32() * 2.0_f32 - 1.0_f32) * 0.02_f32),
            0.0,
            za * f64::from(0.2_f32) + f64::from((random.f32() * 2.0_f32 - 1.0_f32) * 0.02_f32),
        );
        let size_start = 0.02_f32 + 0.02_f32 * random.f32();
        state.lifetime = i32::MAX as u32;
        state.gravity = -0.04;
        state.friction = 0.85;
        Self {
            state,
            quad: QuadState::new(sprite, size_start),
            random,
            y_start: position.y,
            y_end: position.y + 4.0 - 1.0,
            y_prev: position.y,
            size_start,
        }
    }

    fn random_horizontal_wiggling(&mut self) -> f64 {
        let magnitude = self.random.f32() * 0.003_f32;
        let sign = if self.random.bool() {
            1.0_f32
        } else {
            -1.0_f32
        };
        f64::from(magnitude * sign) * 0.5_f64
    }
}

impl Particle for SulfurBubbleParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.super_tick(context);
        if !self.state.removed {
            let fluid = context
                .block_state_table()
                .block_state_data(
                    context.get_block_state(BlockPos::containing(self.state.position)),
                )
                .fluid();
            if fluid.kind != FluidKind::Water
                || fluid.amount != 8
                || fluid.falling
                || self.state.position.y >= self.y_end
                || self.state.position.y <= self.y_prev
            {
                self.remove();
            }
        }
        self.state.velocity.x += self.random_horizontal_wiggling();
        self.state.velocity.z += self.random_horizontal_wiggling();
        self.move_by(
            context,
            DVec3::new(self.state.velocity.x, 0.0, self.state.velocity.z),
        );
        let travel_progress =
            ((self.state.position.y - self.y_start) / (self.y_end - self.y_start)) as f32;
        self.quad.quad_size = self.size_start + travel_progress * (0.15_f32 - self.size_start);
        self.y_prev = self.state.position.y;
    }
}

impl SingleQuadParticle for SulfurBubbleParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) const SULFUR_BUBBLE: SpriteRegistration<
    SimpleParticleType,
    SulfurBubbleParticle,
> = SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
    let sprite = sprites.get_random(random);
    // Vanilla passes yAux as za and ignores zAux.
    SulfurBubbleParticle::new(position, auxiliary.x, auxiliary.y, sprite)
});
