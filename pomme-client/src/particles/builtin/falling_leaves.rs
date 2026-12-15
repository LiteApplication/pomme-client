//! Source FallingLeavesParticle / FallingParticle with its Cherry, Pale Oak,
//! Poplar and Tinted providers.

use glam::DVec3;

use super::super::color_particle_option::ColorParticleOption;
use super::super::particle::{Particle, ParticleState, particle_impl};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::ParticleLayer;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::world::level::LevelContext;

pub struct FallingLeavesParticle {
    state: ParticleState,
    quad: QuadState,
    rot_speed: f32,
    spin_acceleration: f32,
    wind_big: f32,
    swirl: bool,
    flow_away: bool,
    xa_flow_scale: f64,
    za_flow_scale: f64,
    swirl_period: f64,
}

impl FallingLeavesParticle {
    #[allow(
        clippy::too_many_arguments,
        reason = "keep Vanilla's distinct Cherry and Pale Oak constructor parameters"
    )]
    fn new(
        position: DVec3,
        sprite: AtlasRegion,
        fall_acceleration: f32,
        side_acceleration: f32,
        swirl: bool,
        flow_away: bool,
        scale: f32,
        start_velocity: f32,
    ) -> Self {
        let mut random = fastrand::Rng::new();
        // Retain both overwritten parent draws before FallingParticle's fields.
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as i32;
        let _base_quad_size = randomized_quad_size(&mut random);
        let rot_speed = (if random.bool() { -30.0_f64 } else { 30.0_f64 }).to_radians() as f32;
        let spin_acceleration =
            (if random.bool() { -5.0_f64 } else { 5.0_f64 }).to_radians() as f32;
        let size = scale * if random.bool() { 0.05_f32 } else { 0.075_f32 };
        let particle_random = random.f32();
        let flow_angle = f64::from(particle_random * 60.0_f32).to_radians();
        let mut state = ParticleState {
            lifetime: 300,
            velocity: DVec3::new(0.0, f64::from(-start_velocity), 0.0),
            gravity: fall_acceleration * 1.2_f32 * 0.0025_f32,
            friction: 1.0,
            ..ParticleState::new(position)
        };
        state.set_size(size, size);
        Self {
            state,
            quad: QuadState::new(sprite, size),
            rot_speed,
            spin_acceleration,
            wind_big: side_acceleration,
            swirl,
            flow_away,
            xa_flow_scale: flow_angle.cos() * f64::from(side_acceleration),
            za_flow_scale: flow_angle.sin() * f64::from(side_acceleration),
            swirl_period: f64::from(1000.0_f32 + particle_random * 3000.0_f32).to_radians(),
        }
    }
}

impl FallingLeavesParticle {
    fn swirling(position: DVec3, sprite: AtlasRegion) -> Self {
        Self::new(position, sprite, 0.07, 10.0, true, false, 2.0, 0.021)
    }
}

impl Particle for FallingLeavesParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.state.previous_position = self.state.position;
        // Vanilla lets lifetime reach -1 once removed; we stop at 0 since
        // nothing reads it after that.
        let lifetime = self.state.lifetime;
        self.state.lifetime = lifetime.saturating_sub(1);
        if lifetime == 0 {
            self.remove();
        }
        if self.state.removed {
            return;
        }
        let alive_ticks = (300 - self.state.lifetime) as f32;
        let relative_age = (alive_ticks / 300.0_f32).min(1.0_f32);
        let mut xa = 0.0;
        let mut za = 0.0;
        if self.flow_away {
            xa += self.xa_flow_scale * f64::from(relative_age).powf(1.25);
            za += self.za_flow_scale * f64::from(relative_age).powf(1.25);
        }
        if self.swirl {
            xa += f64::from(relative_age)
                * (f64::from(relative_age) * self.swirl_period).cos()
                * f64::from(self.wind_big);
            za += f64::from(relative_age)
                * (f64::from(relative_age) * self.swirl_period).sin()
                * f64::from(self.wind_big);
        }
        self.state.velocity.x += xa * f64::from(0.0025_f32);
        self.state.velocity.z += za * f64::from(0.0025_f32);
        self.state.velocity.y -= f64::from(self.state.gravity);
        self.rot_speed += self.spin_acceleration / 20.0_f32;
        self.quad.previous_roll = self.quad.roll;
        self.quad.roll += self.rot_speed / 20.0_f32;
        self.move_by(context, self.state.velocity);
        if self.state.on_ground
            || (self.state.lifetime < 299
                && (self.state.velocity.x == 0.0 || self.state.velocity.z == 0.0))
        {
            self.remove();
        }
        if !self.state.removed {
            self.state.velocity *= f64::from(self.state.friction);
        }
    }
}

impl SingleQuadParticle for FallingLeavesParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

type FallingLeavesRegistration = SpriteRegistration<SimpleParticleType, FallingLeavesParticle>;

pub(in crate::particles) const CHERRY: FallingLeavesRegistration =
    SpriteRegistration::new(|sprites, _, _, position, _, random| {
        let sprite = sprites.get_random(random);
        FallingLeavesParticle::new(position, sprite, 0.25, 2.0, false, true, 1.0, 0.0)
    });

pub(in crate::particles) const PALE_OAK: FallingLeavesRegistration =
    SpriteRegistration::new(|sprites, _, _, position, _, random| {
        FallingLeavesParticle::swirling(position, sprites.get_random(random))
    });

pub(in crate::particles) const POPLAR: FallingLeavesRegistration = PALE_OAK;

pub(in crate::particles) const TINTED: SpriteRegistration<
    ColorParticleOption,
    FallingLeavesParticle,
> = SpriteRegistration::new(|sprites, options, _, position, _, random| {
    let mut particle = FallingLeavesParticle::swirling(position, sprites.get_random(random));
    particle.set_color(options.rgb());
    particle
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swirling_leaves_use_the_pale_oak_constants() {
        let particle = FallingLeavesParticle::swirling(DVec3::ZERO, AtlasRegion::UNIT);
        assert_eq!(particle.state.lifetime, 300);
        assert_eq!(particle.state.velocity.y, -f64::from(0.021_f32));
        assert!(particle.swirl && !particle.flow_away);
        assert!([0.1_f32, 0.15_f32].contains(&particle.state.width));
        assert_eq!(particle.quad.quad_size, particle.state.width);
    }
}
