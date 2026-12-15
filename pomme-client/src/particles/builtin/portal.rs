use glam::DVec3;

use super::super::particle::{Particle, ParticleState, particle_impl};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::{ParticleLayer, ParticleLight};
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::world::level::LevelContext;

pub struct PortalParticle {
    state: ParticleState,
    quad: QuadState,
    anchor: DVec3,
    reverse: bool,
}

pub(super) fn age_emission_light(state: &ParticleState, world: &LevelContext<'_>) -> ParticleLight {
    let base = world.get_light_coords(state.position);
    let mut brightness = state.age as f32 / state.lifetime as f32;
    brightness *= brightness;
    brightness *= brightness;
    let emitted = (brightness.clamp(0.0, 1.0) * 240.0) as u16;
    ParticleLight {
        block: (u16::from(base.block) + emitted).min(240) as u8,
        sky: base.sky,
    }
}

impl PortalParticle {
    fn new(position: DVec3, auxiliary: DVec3, sprite: AtlasRegion, reverse: bool) -> Self {
        let mut random = fastrand::Rng::new();
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let _base_quad_size = randomized_quad_size(&mut random);
        let mut quad_size = 0.1_f32 * (random.f32() * 0.2_f32 + 0.5_f32);
        let brightness = random.f32() * 0.6_f32 + 0.4_f32;
        let mut state = ParticleState::new(position);
        state.velocity = auxiliary;
        state.lifetime = (random.f32() * 10.0_f32) as u32 + 40;
        if reverse {
            quad_size *= 1.5_f32;
            state.lifetime = (random.f32() * 2.0_f32) as u32 + 60;
        }
        let mut quad = QuadState::new(sprite, quad_size);
        quad.color = [brightness * 0.9, brightness * 0.3, brightness];
        Self {
            state,
            quad,
            anchor: position,
            reverse,
        }
    }
}

impl Particle for PortalParticle {
    particle_impl!(quad);

    fn tick(&mut self, _context: &mut LevelContext<'_>) {
        if !self.state.advance_age() {
            self.remove();
            return;
        }
        let progress = self.state.age as f32 / self.state.lifetime as f32;
        if self.reverse {
            self.state.position += self.state.velocity * f64::from(progress);
        } else {
            let pos = 1.0 - (-progress + progress * progress * 2.0);
            self.state.position = DVec3::new(
                self.anchor.x + self.state.velocity.x * f64::from(pos),
                self.anchor.y + self.state.velocity.y * f64::from(pos) + f64::from(1.0 - progress),
                self.anchor.z + self.state.velocity.z * f64::from(pos),
            );
        }
    }

    fn get_light_coords(&self, world: &LevelContext<'_>, _partial_tick: f32) -> ParticleLight {
        age_emission_light(&self.state, world)
    }
}

impl SingleQuadParticle for PortalParticle {
    quad_impl!();

    fn get_quad_size(&self, partial_tick: f32) -> f32 {
        let age = self.state.age as f32 + partial_tick;
        let lifetime = self.state.lifetime as f32;
        let s = if self.reverse {
            1.0 - age / (lifetime * 1.5_f32)
        } else {
            let remaining = 1.0 - age / lifetime;
            1.0 - remaining * remaining
        };
        self.quad.quad_size * s
    }

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) const PORTAL: SpriteRegistration<SimpleParticleType, PortalParticle> =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
        PortalParticle::new(position, auxiliary, sprites.get_random(random), false)
    });

pub(in crate::particles) const REVERSE_PORTAL: SpriteRegistration<
    SimpleParticleType,
    PortalParticle,
> = SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
    PortalParticle::new(position, auxiliary, sprites.get_random(random), true)
});
