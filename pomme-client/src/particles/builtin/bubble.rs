//! Vanilla `BubbleParticle`.

use glam::DVec3;

use super::super::particle::{Particle, ParticleState, particle_impl};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::ParticleLayer;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use super::bubble_column::is_water;
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::world::level::LevelContext;

pub struct BubbleParticle {
    state: ParticleState,
    quad: QuadState,
}

impl BubbleParticle {
    fn new(position: DVec3, auxiliary: DVec3, sprite: AtlasRegion) -> Self {
        let mut random = fastrand::Rng::new();
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let mut quad = QuadState::new(sprite, randomized_quad_size(&mut random));
        let mut state = ParticleState::new(position);
        state.set_size(0.02, 0.02);
        quad.quad_size *= random.f32() * 0.6_f32 + 0.2_f32;
        state.velocity = DVec3::new(
            auxiliary.x * f64::from(0.2_f32)
                + f64::from((random.f32() * 2.0_f32 - 1.0_f32) * 0.02_f32),
            auxiliary.y * f64::from(0.2_f32)
                + f64::from((random.f32() * 2.0_f32 - 1.0_f32) * 0.02_f32),
            auxiliary.z * f64::from(0.2_f32)
                + f64::from((random.f32() * 2.0_f32 - 1.0_f32) * 0.02_f32),
        );
        state.lifetime = (8.0_f64 / (f64::from(random.f32()) * 0.8 + 0.2)) as u32;
        Self { state, quad }
    }
}

impl Particle for BubbleParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.state.previous_position = self.state.position;
        // The unsigned counter keeps the post-decrement expiry check at zero.
        if self.state.lifetime == 0 {
            self.remove();
            return;
        }
        self.state.lifetime -= 1;
        self.state.velocity.y += 0.002;
        self.move_by(context, self.state.velocity);
        self.state.velocity *= f64::from(0.85_f32);
        if !is_water(context, self.state.position) {
            self.remove();
        }
    }
}

impl SingleQuadParticle for BubbleParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) const BUBBLE: SpriteRegistration<SimpleParticleType, BubbleParticle> =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
        BubbleParticle::new(position, auxiliary, sprites.get_random(random))
    });

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constructor_shrinks_the_box_and_scales_the_motion() {
        let aux = DVec3::new(1.0, 0.0, -1.0);
        let particle = BubbleParticle::new(DVec3::ZERO, aux, AtlasRegion::UNIT);
        assert_eq!(particle.state.width, 0.02);
        assert_eq!(particle.state.height, 0.02);
        assert!((8..=40).contains(&particle.state.lifetime));
        assert!((0.02..0.16).contains(&particle.quad.quad_size));
        assert!((particle.state.velocity.x - 0.2).abs() < 0.021);
        assert!((particle.state.velocity.z + 0.2).abs() < 0.021);
    }
}
