use std::rc::Rc;

use glam::DVec3;

use super::super::particle::{Particle, ParticleState, particle_impl};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::ParticleLayer;
use super::super::resources::sprite_set::SpriteSet;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::world::level::LevelContext;

pub struct SnowflakeParticle {
    state: ParticleState,
    quad: QuadState,
    sprites: Rc<dyn SpriteSet>,
}

impl SnowflakeParticle {
    fn new(position: DVec3, auxiliary: DVec3, sprites: Rc<dyn SpriteSet>) -> Self {
        let sprite = sprites.first();
        // Own stream: preserve Java draw purposes/order, not seeded bit
        // sequences.
        let mut random = fastrand::Rng::new();
        // Position-only base constructors consume these before Snowflake
        // overwrites them.
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9 + 0.1)) as u32;
        let _base_quad_size = randomized_quad_size(&mut random);
        let velocity = DVec3::new(
            auxiliary.x + f64::from((random.f32() * 2.0 - 1.0) * 0.05),
            auxiliary.y + f64::from((random.f32() * 2.0 - 1.0) * 0.05),
            auxiliary.z + f64::from((random.f32() * 2.0 - 1.0) * 0.05),
        );
        let quad_size = 0.1_f32 * (random.f32() * random.f32() * 1.0 + 1.0);
        let lifetime = (16.0_f64 / (f64::from(random.f32()) * 0.8 + 0.2)) as u32 + 2;
        let mut state = ParticleState::new(position);
        state.gravity = 0.225;
        state.friction = 1.0;
        state.velocity = velocity;
        state.lifetime = lifetime;
        let mut quad = QuadState::new(sprite, quad_size);
        quad.set_sprite_from_age(&state, &*sprites);
        Self {
            state,
            quad,
            sprites,
        }
    }
}

impl Particle for SnowflakeParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.super_tick(context);
        self.quad.set_sprite_from_age(&self.state, &*self.sprites);
        // Snowflake applies its damping even on the base tick that removes it.
        self.state.velocity.x *= f64::from(0.95_f32);
        self.state.velocity.y *= f64::from(0.9_f32);
        self.state.velocity.z *= f64::from(0.95_f32);
    }
}

impl SingleQuadParticle for SnowflakeParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) const SNOWFLAKE: SpriteRegistration<
    SimpleParticleType,
    SnowflakeParticle,
> = SpriteRegistration::new(|sprites, _, _, position, auxiliary, _| {
    let mut particle = SnowflakeParticle::new(position, auxiliary, Rc::clone(sprites));
    particle.set_color([0.923_f32, 0.964_f32, 0.999_f32]);
    particle
});
