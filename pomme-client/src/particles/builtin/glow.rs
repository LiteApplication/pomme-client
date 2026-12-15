use std::rc::Rc;

use glam::DVec3;

use super::super::particle::{Particle, ParticleState, particle_impl, randomized_motion};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::{ParticleLayer, ParticleLight};
use super::super::resources::sprite_set::SpriteSet;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::world::level::LevelContext;

pub struct GlowParticle {
    state: ParticleState,
    quad: QuadState,
    sprites: Rc<dyn SpriteSet>,
}

impl GlowParticle {
    fn new(position: DVec3, auxiliary: DVec3, sprites: Rc<dyn SpriteSet>) -> Self {
        let sprite = sprites.first();
        // Retain all seven superclass draws, even motion/lifetime overwritten
        // by providers. This independent stream preserves purposes, not Java
        // seeds.
        let mut random = fastrand::Rng::new();
        let lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let velocity = randomized_motion(&mut random, auxiliary);
        let mut quad_size = randomized_quad_size(&mut random);
        quad_size *= 0.75_f32;
        let mut state = ParticleState::new(position);
        state.velocity = velocity;
        state.lifetime = lifetime;
        state.friction = 0.96;
        state.speed_up_when_y_motion_is_blocked = true;
        state.has_physics = false;
        let mut particle = Self {
            state,
            quad: QuadState::new(sprite, quad_size),
            sprites,
        };
        particle
            .quad
            .set_sprite_from_age(&particle.state, &*particle.sprites);
        particle
    }
}

impl Particle for GlowParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.super_tick(context);
        self.quad.set_sprite_from_age(&self.state, &*self.sprites);
    }

    fn get_light_coords(&self, world: &LevelContext<'_>, partial_tick: f32) -> ParticleLight {
        let base = world.get_light_coords(self.state.position);
        let brightness = (self.state.age as f32 + partial_tick) / self.state.lifetime as f32;
        let emitted = (brightness.clamp(0.0, 1.0) * 240.0) as u32;
        ParticleLight {
            block: (u32::from(base.block) + emitted).min(240) as u8,
            sky: base.sky,
        }
    }
}

impl SingleQuadParticle for GlowParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) const WAX_ON: SpriteRegistration<SimpleParticleType, GlowParticle> =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
        let mut particle = GlowParticle::new(position, DVec3::ZERO, Rc::clone(sprites));
        particle.set_color([0.91, 0.55, 0.08]);
        particle.set_velocity(DVec3::new(
            auxiliary.x * 0.01 / 2.0,
            auxiliary.y * 0.01,
            auxiliary.z * 0.01 / 2.0,
        ));
        particle.set_lifetime(random.next_int(30) as u32 + 10);
        particle
    });

pub(in crate::particles) const WAX_OFF: SpriteRegistration<SimpleParticleType, GlowParticle> =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
        let mut particle = GlowParticle::new(position, DVec3::ZERO, Rc::clone(sprites));
        particle.set_color([1.0, 0.9, 1.0]);
        particle.set_velocity(DVec3::new(
            auxiliary.x * 0.01 / 2.0,
            auxiliary.y * 0.01,
            auxiliary.z * 0.01 / 2.0,
        ));
        particle.set_lifetime(random.next_int(30) as u32 + 10);
        particle
    });

pub(in crate::particles) const SCRAPE: SpriteRegistration<SimpleParticleType, GlowParticle> =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
        let mut particle = GlowParticle::new(position, DVec3::ZERO, Rc::clone(sprites));
        particle.set_color(if random.next_boolean() {
            [0.29, 0.58, 0.51]
        } else {
            [0.43, 0.77, 0.62]
        });
        particle.set_velocity(auxiliary * 0.01);
        particle.set_lifetime(random.next_int(30) as u32 + 10);
        particle
    });

pub(in crate::particles) const ELECTRIC_SPARK: SpriteRegistration<
    SimpleParticleType,
    GlowParticle,
> = SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
    let mut particle = GlowParticle::new(position, DVec3::ZERO, Rc::clone(sprites));
    particle.set_color([1.0, 0.9, 1.0]);
    particle.set_velocity(DVec3::new(
        auxiliary.x * 0.25,
        auxiliary.y * 0.25,
        auxiliary.z * 0.25,
    ));
    particle.set_lifetime(random.next_int(2) as u32 + 2);
    particle
});

pub(in crate::particles) const GLOW: SpriteRegistration<SimpleParticleType, GlowParticle> =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, random| {
        let x = 0.5 - random.next_double();
        let z = 0.5 - random.next_double();
        let mut particle =
            GlowParticle::new(position, DVec3::new(x, auxiliary.y, z), Rc::clone(sprites));
        particle.set_color(if random.next_boolean() {
            [0.6, 1.0, 0.8]
        } else {
            [0.08, 0.4, 0.4]
        });
        particle.state.velocity.y *= f64::from(0.2_f32);
        if auxiliary.x == 0.0 && auxiliary.z == 0.0 {
            particle.state.velocity.x *= f64::from(0.1_f32);
            particle.state.velocity.z *= f64::from(0.1_f32);
        }
        particle.set_lifetime((8.0 / (random.next_double() * 0.8 + 0.2)) as u32);
        particle
    });
