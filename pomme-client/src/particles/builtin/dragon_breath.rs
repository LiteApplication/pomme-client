use std::rc::Rc;

use glam::DVec3;

use super::super::particle::{Particle, ParticleState, particle_impl};
use super::super::particle_provider::SpriteRegistration;
use super::super::power_particle_option::PowerParticleOption;
use super::super::render::ParticleLayer;
use super::super::resources::sprite_set::SpriteSet;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use crate::world::level::LevelContext;

pub(crate) struct DragonBreathParticle {
    state: ParticleState,
    quad: QuadState,
    has_hit_ground: bool,
    sprites: Rc<dyn SpriteSet>,
}

impl DragonBreathParticle {
    fn new(position: DVec3, auxiliary: DVec3, sprites: Rc<dyn SpriteSet>) -> Self {
        let sprite = sprites.first();
        let mut random = fastrand::Rng::new();
        // Position-only super: retain its overwritten lifetime draw, not motion
        // noise.
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9 + 0.1)) as u32;
        let mut quad_size = randomized_quad_size(&mut random);
        let red = random.f32() * (0.8745098_f32 - 0.7176471_f32) + 0.7176471_f32;
        // Mth.nextFloat's equal green endpoints consume no draw.
        let blue = random.f32() * (0.9764706_f32 - 0.8235294_f32) + 0.8235294_f32;
        quad_size *= 0.75;
        let lifetime = (20.0 / (f64::from(random.f32()) * 0.8 + 0.2)) as u32;
        let mut particle = Self {
            state: ParticleState {
                velocity: auxiliary,
                friction: 0.96,
                lifetime,
                has_physics: false,
                ..ParticleState::new(position)
            },
            quad: QuadState {
                color: [red, 0.0, blue],
                ..QuadState::new(sprite, quad_size)
            },
            has_hit_ground: false,
            sprites,
        };
        particle
            .quad
            .set_sprite_from_age(&particle.state, &*particle.sprites);
        particle
    }

    fn set_power(&mut self, power: f32) {
        let power = f64::from(power);
        self.state.velocity.x *= power;
        self.state.velocity.y =
            (self.state.velocity.y - f64::from(0.1_f32)) * power + f64::from(0.1_f32);
        self.state.velocity.z *= power;
    }
}

impl Particle for DragonBreathParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        if !self.state.advance_age() {
            self.remove();
        } else {
            self.quad.set_sprite_from_age(&self.state, &*self.sprites);
            if self.state.on_ground {
                self.state.velocity.y = 0.0;
                self.has_hit_ground = true;
            }
            if self.has_hit_ground {
                self.state.velocity.y += 0.002;
            }
            self.move_by(context, self.state.velocity);
            if self.state.position.y == self.state.previous_position.y {
                self.state.velocity.x *= 1.1;
                self.state.velocity.z *= 1.1;
            }
            self.state.velocity.x *= f64::from(self.state.friction);
            self.state.velocity.z *= f64::from(self.state.friction);
            if self.has_hit_ground {
                self.state.velocity.y *= f64::from(self.state.friction);
            }
        }
    }
}

impl SingleQuadParticle for DragonBreathParticle {
    quad_impl!();

    fn get_quad_size(&self, partial_tick: f32) -> f32 {
        self.quad.grown_quad_size(&self.state, partial_tick)
    }

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) const DRAGON_BREATH: SpriteRegistration<
    PowerParticleOption,
    DragonBreathParticle,
> = SpriteRegistration::new(|sprites, options, _, position, auxiliary, _| {
    let mut particle = DragonBreathParticle::new(position, auxiliary, Rc::clone(sprites));
    particle.set_power(options.get_power());
    particle
});
