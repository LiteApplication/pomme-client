use glam::DVec3;

use super::super::particle::{Particle, ParticleState, particle_impl};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::ParticleLayer;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::world::level::LevelContext;

pub struct CampfireSmokeParticle {
    state: ParticleState,
    quad: QuadState,
    random: fastrand::Rng,
}

impl CampfireSmokeParticle {
    fn new(position: DVec3, auxiliary: DVec3, signal: bool, sprite: AtlasRegion) -> Self {
        let mut random = fastrand::Rng::new();
        // The overwritten base lifetime still consumes its construction draw.
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let quad_size = randomized_quad_size(&mut random) * 3.0_f32;
        let lifetime = random.usize(..50) as u32 + if signal { 280 } else { 80 };
        let velocity = DVec3::new(
            auxiliary.x,
            auxiliary.y + f64::from(random.f32() / 500.0_f32),
            auxiliary.z,
        );
        let mut state = ParticleState {
            velocity,
            lifetime,
            gravity: 3.0e-6,
            ..ParticleState::new(position)
        };
        state.set_size(0.25, 0.25);
        Self {
            state,
            quad: QuadState {
                alpha: if signal { 0.95 } else { 0.9 },
                ..QuadState::new(sprite, quad_size)
            },
            random,
        }
    }
}

impl Particle for CampfireSmokeParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        if self.state.advance_age() && (self.quad.alpha > 0.0 || self.quad.alpha.is_nan()) {
            self.state.velocity.x += f64::from(
                self.random.f32() / 5000.0_f32
                    * if self.random.bool() {
                        1.0_f32
                    } else {
                        -1.0_f32
                    },
            );
            self.state.velocity.z += f64::from(
                self.random.f32() / 5000.0_f32
                    * if self.random.bool() {
                        1.0_f32
                    } else {
                        -1.0_f32
                    },
            );
            self.state.velocity.y -= f64::from(self.state.gravity);
            self.move_by(context, self.state.velocity);
            if self.state.age >= self.state.lifetime - 60 && self.quad.alpha > 0.01_f32 {
                self.quad.alpha -= 0.015_f32;
            }
        } else {
            self.remove();
        }
    }
}

impl SingleQuadParticle for CampfireSmokeParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Translucent
    }
}

pub(in crate::particles) const COSY: SpriteRegistration<SimpleParticleType, CampfireSmokeParticle> =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
        let sprite = sprites.get_random(random);
        CampfireSmokeParticle::new(position, auxiliary, false, sprite)
    });

pub(in crate::particles) const SIGNAL: SpriteRegistration<
    SimpleParticleType,
    CampfireSmokeParticle,
> = SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
    let sprite = sprites.get_random(random);
    CampfireSmokeParticle::new(position, auxiliary, true, sprite)
});
