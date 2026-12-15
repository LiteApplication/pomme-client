use glam::DVec3;

use super::super::particle::{Particle, ParticleState, bounds_at, particle_impl};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::{ParticleLayer, ParticleLight};
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use super::portal::age_emission_light;
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::world::level::LevelContext;

#[derive(Clone, Copy)]
struct LifetimeAlpha {
    start_alpha: f32,
    end_alpha: f32,
    start_at_normalized_age: f32,
    end_at_normalized_age: f32,
}

impl LifetimeAlpha {
    const ALWAYS_OPAQUE: Self = Self::new(1.0, 1.0, 0.0, 1.0);

    const fn new(
        start_alpha: f32,
        end_alpha: f32,
        start_at_normalized_age: f32,
        end_at_normalized_age: f32,
    ) -> Self {
        Self {
            start_alpha,
            end_alpha,
            start_at_normalized_age,
            end_at_normalized_age,
        }
    }

    fn is_opaque(&self) -> bool {
        self.start_alpha >= 1.0 && self.end_alpha >= 1.0
    }

    fn current_alpha_for_age(&self, age: u32, lifetime: u32, partial_tick: f32) -> f32 {
        if (self.end_alpha - self.start_alpha).abs() < 1.0e-5_f32 {
            return self.start_alpha;
        }
        let time_normalized = ((age as f32 + partial_tick) / lifetime as f32
            - self.start_at_normalized_age)
            / (self.end_at_normalized_age - self.start_at_normalized_age);
        if time_normalized < 0.0 {
            self.start_alpha
        } else if time_normalized > 1.0 {
            self.end_alpha
        } else {
            self.start_alpha + time_normalized * (self.end_alpha - self.start_alpha)
        }
    }
}

pub struct FlyTowardsPositionParticle {
    state: ParticleState,
    quad: QuadState,
    anchor: DVec3,
    is_glowing: bool,
    lifetime_alpha: LifetimeAlpha,
}

impl FlyTowardsPositionParticle {
    fn new(
        anchor: DVec3,
        auxiliary: DVec3,
        sprite: AtlasRegion,
        is_glowing: bool,
        lifetime_alpha: LifetimeAlpha,
    ) -> Self {
        let mut random = fastrand::Rng::new();
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let _base_quad_size = randomized_quad_size(&mut random);
        let position = anchor + auxiliary;
        let quad_size = 0.1_f32 * (random.f32() * 0.5_f32 + 0.2_f32);
        let brightness = random.f32() * 0.6_f32 + 0.4_f32;
        let lifetime = (random.f32() * 10.0_f32) as u32 + 30;
        let mut state = ParticleState::new(position);
        state.bounds = bounds_at(anchor, 0.2, 0.2);
        state.velocity = auxiliary;
        state.has_physics = false;
        state.lifetime = lifetime;
        let mut quad = QuadState::new(sprite, quad_size);
        quad.color = [0.9 * brightness, 0.9 * brightness, brightness];
        Self {
            state,
            quad,
            anchor,
            is_glowing,
            lifetime_alpha,
        }
    }
}

impl Particle for FlyTowardsPositionParticle {
    particle_impl!(quad);

    fn tick(&mut self, _context: &mut LevelContext<'_>) {
        if !self.state.advance_age() {
            self.remove();
        } else {
            let mut pos = self.state.age as f32 / self.state.lifetime as f32;
            pos = 1.0 - pos;
            let mut pp = 1.0 - pos;
            pp *= pp;
            pp *= pp;
            self.state.position = DVec3::new(
                self.anchor.x + self.state.velocity.x * f64::from(pos),
                self.anchor.y + self.state.velocity.y * f64::from(pos) - f64::from(pp * 1.2_f32),
                self.anchor.z + self.state.velocity.z * f64::from(pos),
            );
        }
    }

    fn get_light_coords(&self, world: &LevelContext<'_>, _partial_tick: f32) -> ParticleLight {
        if self.is_glowing {
            ParticleLight {
                block: 240,
                ..world.get_light_coords(self.state.position)
            }
        } else {
            age_emission_light(&self.state, world)
        }
    }
}

impl SingleQuadParticle for FlyTowardsPositionParticle {
    quad_impl!();

    fn get_alpha(&self, partial_tick: f32) -> f32 {
        self.lifetime_alpha
            .current_alpha_for_age(self.state.age, self.state.lifetime, partial_tick)
    }

    fn get_layer(&self) -> ParticleLayer {
        if self.lifetime_alpha.is_opaque() {
            ParticleLayer::Opaque
        } else {
            ParticleLayer::Translucent
        }
    }
}

pub(in crate::particles) const ENCHANT: SpriteRegistration<
    SimpleParticleType,
    FlyTowardsPositionParticle,
> = SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
    FlyTowardsPositionParticle::new(
        position,
        auxiliary,
        sprites.get_random(random),
        false,
        LifetimeAlpha::ALWAYS_OPAQUE,
    )
});

// Vanilla has a separate NautilusProvider, but its body is identical to the
// enchant one.
pub(in crate::particles) const NAUTILUS: SpriteRegistration<
    SimpleParticleType,
    FlyTowardsPositionParticle,
> = ENCHANT;

pub(in crate::particles) const VAULT_CONNECTION: SpriteRegistration<
    SimpleParticleType,
    FlyTowardsPositionParticle,
> = SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
    let mut particle = FlyTowardsPositionParticle::new(
        position,
        auxiliary,
        sprites.get_random(random),
        true,
        LifetimeAlpha::new(0.0, 0.6, 0.25, 1.0),
    );
    particle.scale(1.5);
    particle
});
