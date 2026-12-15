//! Vanilla `ElderGuardianParticleGroup`: ticks the elder guardian particles
//! and extracts one model pose per particle, without frustum culling.

use std::f32::consts::PI;

use glam::{Mat4, Quat, Vec3};

use super::super::argb;
use super::super::particle::ParticleRef;
use super::super::render::{ElderGuardianParticleRenderState, ParticleRenderType, ParticleView};
use super::particle_group::{self, ParticleGroup};
use crate::physics::movement::mth_sin;
use crate::util::random_source::RandomSource;
use crate::world::level::LevelContext;

const MIN_ALPHA: f32 = 0.05;
const ALPHA_AMPLITUDE: f32 = 0.5;
const START_PITCH_DEGREES: f32 = 60.0;
const PITCH_SWEEP_DEGREES: f32 = 150.0;
const SCALE: f32 = 0.42553192;
const MODEL_OFFSET: Vec3 = Vec3::new(0.0, -0.56, 3.5);

#[derive(Default)]
pub struct ElderGuardianParticleGroup {
    particles: Vec<ParticleRef>,
}

impl ParticleGroup for ElderGuardianParticleGroup {
    type RenderState = Vec<ElderGuardianParticleRenderState>;

    fn get_render_type(&self) -> ParticleRenderType {
        ParticleRenderType::ElderGuardians
    }

    fn tick_particles(
        &mut self,
        context: &mut LevelContext<'_>,
        on_removed: &mut dyn FnMut(&ParticleRef),
    ) {
        particle_group::tick_particles(&mut self.particles, context, on_removed);
    }

    fn add(&mut self, particle: ParticleRef, random: &RandomSource) -> bool {
        particle_group::add(&mut self.particles, particle, random)
    }

    fn len(&self) -> usize {
        self.particles.len()
    }

    fn extract_render_state(
        &self,
        _world: &LevelContext<'_>,
        view: &ParticleView<'_>,
    ) -> Self::RenderState {
        self.particles
            .iter()
            .map(|particle| {
                let particle = particle.borrow();
                render_state(
                    particle.get_age(),
                    particle.get_lifetime(),
                    view.rotation,
                    view.partial_tick,
                )
            })
            .collect()
    }
}

fn render_state(
    age: u32,
    lifetime: u32,
    camera_rotation: Quat,
    partial_tick: f32,
) -> ElderGuardianParticleRenderState {
    let age_scale = (age as f32 + partial_tick) / lifetime as f32;
    let alpha = MIN_ALPHA + ALPHA_AMPLITUDE * mth_sin(age_scale * PI);
    let pose = Mat4::from_quat(camera_rotation)
        * Mat4::from_rotation_x(
            (START_PITCH_DEGREES - PITCH_SWEEP_DEGREES * age_scale).to_radians(),
        )
        * Mat4::from_scale(Vec3::new(SCALE, -SCALE, -SCALE))
        * Mat4::from_translation(MODEL_OFFSET);
    ElderGuardianParticleRenderState {
        pose,
        color: argb::color_from_float(alpha, 1.0, 1.0, 1.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpha_peaks_halfway_through_the_lifetime() {
        let alpha_at = |age| {
            let state = render_state(age, 30, Quat::IDENTITY, 0.0);
            (state.color >> 24) as f32 / 255.0
        };
        assert!((alpha_at(0) - 0.05).abs() < 0.01);
        assert!((alpha_at(15) - 0.55).abs() < 0.01);
        assert!(alpha_at(30) < 0.1);
    }

    #[test]
    fn model_color_is_white_below_the_alpha() {
        let state = render_state(15, 30, Quat::IDENTITY, 0.0);
        assert_eq!(state.color & 0x00FF_FFFF, 0x00FF_FFFF);
    }

    #[test]
    fn model_is_scaled_flipped_and_pushed_in_front_of_the_camera() {
        let state = render_state(12, 30, Quat::IDENTITY, 0.0);
        let origin = state.pose.transform_point3(Vec3::ZERO);
        assert!((origin - Vec3::new(0.0, 0.56 * SCALE, -3.5 * SCALE)).length() < 1.0e-4);
        let up = state.pose.transform_vector3(Vec3::Y);
        assert!((up - Vec3::new(0.0, -SCALE, 0.0)).length() < 1.0e-4);
    }
}
