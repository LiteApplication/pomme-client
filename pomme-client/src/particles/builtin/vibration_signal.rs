//! Vanilla `VibrationSignalParticle`: two crossed quads that home in on a
//! position source.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use glam::{DVec3, Quat};

use super::super::particle::{Particle, ParticleState, particle_impl, randomized_motion};
use super::super::particle_provider::SpriteRegistration;
use super::super::position_source::PositionSource;
use super::super::render::{ParticleLayer, ParticleLight, ParticleView, QuadParticleRenderState};
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, extract_rotated_quad, quad_impl,
};
use super::super::vibration_particle_option::VibrationParticleOption;
use crate::physics::movement::mth_sin;
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::world::level::LevelContext;
use crate::world::waypoints::mth_atan2;

const QUAD_SIZE: f32 = 0.3;
const SWAY_PHASE: f32 = TAU;
const SWAY_SPEED: f32 = 0.05;
const SWAY_AMPLITUDE: f32 = 2.0;
const MAX_BLOCK_LIGHT: u8 = 240;

pub struct VibrationSignalParticle {
    state: ParticleState,
    quad: QuadState,
    target: PositionSource,
    rot: f32,
    rot_o: f32,
    pitch: f32,
    pitch_o: f32,
}

impl VibrationSignalParticle {
    fn new(
        position: DVec3,
        target: PositionSource,
        destination: Option<DVec3>,
        arrival_in_ticks: i32,
        sprite: AtlasRegion,
    ) -> Self {
        let mut random = fastrand::Rng::new();
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let mut state = ParticleState::new(position);
        state.velocity = randomized_motion(&mut random, DVec3::ZERO);
        state.lifetime = arrival_in_ticks.max(0) as u32;
        let (rot, pitch) =
            destination.map_or((0.0, 0.0), |destination| angles_to(position - destination));
        Self {
            state,
            quad: QuadState::new(sprite, QUAD_SIZE),
            target,
            rot,
            rot_o: rot,
            pitch,
            pitch_o: pitch,
        }
    }
}

fn angles_to(delta: DVec3) -> (f32, f32) {
    (
        mth_atan2(delta.x, delta.z) as f32,
        mth_atan2(delta.y, (delta.x * delta.x + delta.z * delta.z).sqrt()) as f32,
    )
}

fn lerp(alpha: f32, from: f32, to: f32) -> f32 {
    from + alpha * (to - from)
}

impl Particle for VibrationSignalParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        if !self.state.advance_age() {
            self.remove();
            return;
        }
        let Some(destination) = self.target.get_position(context) else {
            self.remove();
            return;
        };
        self.state.lerp_towards(destination);
        self.rot_o = self.rot;
        self.pitch_o = self.pitch;
        (self.rot, self.pitch) = angles_to(self.state.position - destination);
    }

    fn get_light_coords(&self, world: &LevelContext<'_>, _partial_tick: f32) -> ParticleLight {
        let mut light = world.get_light_coords(self.state.position);
        light.block = MAX_BLOCK_LIGHT;
        light
    }
}

impl SingleQuadParticle for VibrationSignalParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Translucent
    }

    fn extract(
        &self,
        world: &LevelContext<'_>,
        view: &ParticleView<'_>,
        output: &mut Vec<QuadParticleRenderState>,
    ) {
        let partial_tick = view.partial_tick;
        let random_sway = mth_sin((self.state.age as f32 + partial_tick - SWAY_PHASE) * SWAY_SPEED)
            * SWAY_AMPLITUDE;
        let lerped_rotation = lerp(partial_tick, self.rot_o, self.rot);
        let lerped_pitch = lerp(partial_tick, self.pitch_o, self.pitch) + FRAC_PI_2;
        let front = Quat::from_rotation_y(lerped_rotation)
            * Quat::from_rotation_x(-lerped_pitch)
            * Quat::from_rotation_y(random_sway);
        extract_rotated_quad(self, world, view, front, output);
        let back = Quat::from_rotation_y(-PI + lerped_rotation)
            * Quat::from_rotation_x(lerped_pitch)
            * Quat::from_rotation_y(random_sway);
        extract_rotated_quad(self, world, view, back, output);
    }
}

pub(in crate::particles) const VIBRATION: SpriteRegistration<
    VibrationParticleOption,
    VibrationSignalParticle,
> = SpriteRegistration::new(|sprites, options, world, position, _, random| {
    let mut target = options.get_destination().clone();
    let destination = target.get_position(world);
    VibrationSignalParticle::new(
        position,
        target,
        destination,
        options.get_arrival_in_ticks(),
        sprites.get_random(random),
    )
});

#[cfg(test)]
mod tests {
    use super::*;
    use crate::position::BlockPos;

    fn vibration(destination: Option<DVec3>, arrival_in_ticks: i32) -> VibrationSignalParticle {
        VibrationSignalParticle::new(
            DVec3::ZERO,
            PositionSource::Block(BlockPos::new(0, 0, 0)),
            destination,
            arrival_in_ticks,
            AtlasRegion::UNIT,
        )
    }

    #[test]
    fn constructor_takes_the_arrival_as_lifetime() {
        let particle = vibration(None, 20);
        assert_eq!(particle.state.lifetime, 20);
        assert_eq!(particle.quad.quad_size, QUAD_SIZE);
        assert_eq!(vibration(None, -3).state.lifetime, 0);
    }

    #[test]
    fn constructor_faces_away_from_the_destination() {
        let particle = vibration(Some(DVec3::new(1.0, 0.0, 0.0)), 20);
        assert!((particle.rot + FRAC_PI_2).abs() < 1.0e-4);
        assert!(particle.pitch.abs() < 1.0e-4);
        assert_eq!(particle.rot, particle.rot_o);
        assert_eq!(particle.pitch, particle.pitch_o);
    }

    #[test]
    fn constructor_without_a_destination_keeps_zero_angles() {
        let particle = vibration(None, 20);
        assert_eq!((particle.rot, particle.pitch), (0.0, 0.0));
    }

    #[test]
    fn pitch_rises_when_the_destination_is_below() {
        let (_, pitch) = angles_to(DVec3::new(0.0, 1.0, 1.0));
        assert!((pitch - std::f32::consts::FRAC_PI_4).abs() < 1.0e-4);
    }
}
