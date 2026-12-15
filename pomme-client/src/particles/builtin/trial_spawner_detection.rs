//! Concrete Vanilla TrialSpawnerDetectionParticle shared by both detection
//! sprite sets.

use std::rc::Rc;

use glam::{DVec3, Quat};

use super::super::particle::{Particle, ParticleState, particle_impl, randomized_motion};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::{
    ParticleFacing, ParticleLayer, ParticleLight, ParticleView, QuadParticleRenderState,
};
use super::super::resources::sprite_set::SpriteSet;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, extract_camera_quad, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::world::level::LevelContext;

pub struct TrialSpawnerDetectionParticle {
    state: ParticleState,
    quad: QuadState,
    sprites: Rc<dyn SpriteSet>,
}

impl TrialSpawnerDetectionParticle {
    fn new(position: DVec3, auxiliary: DVec3, scale: f32, sprites: Rc<dyn SpriteSet>) -> Self {
        let sprite = sprites.first();
        // OWN8: full-motion parent7 (including overwritten lifetime/XYZ), then
        // lifetime.
        let mut random = fastrand::Rng::new();
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9 + 0.1)) as u32;
        let mut velocity = randomized_motion(&mut random, DVec3::ZERO);
        let mut quad_size = randomized_quad_size(&mut random);
        velocity.x *= 0.0;
        velocity.y *= 0.9;
        velocity.z *= 0.0;
        velocity += auxiliary;
        quad_size *= 0.75_f32 * scale;
        let lifetime = ((8.0_f32 / (random.f32() * 0.5 + 0.5) * scale) as u32).max(1);
        let mut state = ParticleState::new(position);
        state.velocity = velocity;
        state.lifetime = lifetime;
        state.gravity = -0.1;
        state.friction = 0.96;
        state.speed_up_when_y_motion_is_blocked = true;
        let mut quad = QuadState::new(sprite, quad_size);
        quad.sprite = sprites.get(state.age, state.lifetime);
        Self {
            state,
            quad,
            sprites,
        }
    }
}

// JOML 1.10.9 transform divides its quadratic rotation by N(q). Represent that
// geometry in the existing unit-quaternion quad field as q*sqrt(1/N), not a
// yaw reconstructed from Euler angles. Java/glam f32 rounding is not
// bit-identical.
// Vanilla also applies the particle roll here, but nothing ever sets roll on
// this particle, so that branch is gone.
fn detection_quad_rotation(view: &ParticleView<'_>) -> Option<Quat> {
    let (y, w) = (view.rotation.y, view.rotation.w);
    let norm_squared = y * y + w * w;
    if !norm_squared.is_finite() || norm_squared == 0.0 {
        // Source produces non-visible NaN vertices for singular/nonfinite q;
        // omit that quad rather than inventing an identity-facing fallback.
        return None;
    }
    let factor = (1.0_f32 / norm_squared).sqrt();
    Some(Quat::from_xyzw(0.0, y * factor, 0.0, w * factor))
}

impl Particle for TrialSpawnerDetectionParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.super_tick(context);
        self.quad.set_sprite_from_age(&self.state, &*self.sprites);
    }

    fn get_light_coords(&self, world: &LevelContext<'_>, _partial_tick: f32) -> ParticleLight {
        let mut light = world.get_light_coords(self.state.position);
        light.block = 240;
        light
    }
}

impl SingleQuadParticle for TrialSpawnerDetectionParticle {
    quad_impl!();

    fn get_facing(&self) -> ParticleFacing {
        ParticleFacing::CameraY
    }

    fn get_quad_size(&self, partial_tick: f32) -> f32 {
        self.quad.grown_quad_size(&self.state, partial_tick)
    }

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }

    fn extract(
        &self,
        world: &LevelContext<'_>,
        view: &ParticleView<'_>,
        output: &mut Vec<QuadParticleRenderState>,
    ) {
        let Some(rotation) = detection_quad_rotation(view) else {
            return;
        };
        let index = output.len();
        extract_camera_quad(self, world, view, output);
        if let Some(quad) = output.get_mut(index) {
            quad.rotation = rotation;
        }
    }
}

pub(in crate::particles) const TRIAL_SPAWNER_DETECTION: SpriteRegistration<
    SimpleParticleType,
    TrialSpawnerDetectionParticle,
> = SpriteRegistration::new(|sprites, _, _, position, auxiliary, _| {
    TrialSpawnerDetectionParticle::new(position, auxiliary, 1.5, Rc::clone(sprites))
});
