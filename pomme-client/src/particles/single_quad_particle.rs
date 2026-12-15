//! Quad instance contracts and shared camera-facing extraction calculations.

use glam::Quat;

use super::particle::{Particle, ParticleState};
use super::render::{ParticleFacing, ParticleLayer, ParticleView, QuadParticleRenderState};
use super::resources::sprite_set::SpriteSet;
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::world::level::LevelContext;

/// Vanilla `SingleQuadParticle`'s own fields.
#[derive(Clone, Debug)]
pub struct QuadState {
    pub quad_size: f32,
    pub color: [f32; 3],
    pub alpha: f32,
    pub roll: f32,
    pub previous_roll: f32,
    pub sprite: AtlasRegion,
}

impl QuadState {
    /// The field initializers of `SingleQuadParticle`; the constructor's quad
    /// size draw stays with the caller, which owns the random stream.
    pub fn new(sprite: AtlasRegion, quad_size: f32) -> Self {
        Self {
            quad_size,
            color: [1.0; 3],
            alpha: 1.0,
            roll: 0.0,
            previous_roll: 0.0,
            sprite,
        }
    }

    /// The grow-in `getQuadSize` shared by the rising and animated particles.
    pub fn grown_quad_size(&self, state: &ParticleState, partial_tick: f32) -> f32 {
        self.quad_size
            * ((state.age as f32 + partial_tick) / state.lifetime as f32 * 32.0).clamp(0.0, 1.0)
    }

    pub fn set_sprite_from_age(&mut self, state: &ParticleState, sprites: &dyn SpriteSet) {
        if !state.removed {
            self.sprite = sprites.get(state.age, state.lifetime);
        }
    }
}

/// Only quad instances implement this; non-quad groups are not forced through
/// sprite rendering. Defaults mirror Vanilla `SingleQuadParticle`; implement
/// `quad`/`quad_mut` (see `quad_impl!`).
pub trait SingleQuadParticle: Particle {
    fn quad(&self) -> &QuadState;
    fn quad_mut(&mut self) -> &mut QuadState;
    fn get_sprite(&self) -> AtlasRegion {
        self.quad().sprite
    }
    fn set_sprite(&mut self, sprite: AtlasRegion) {
        self.quad_mut().sprite = sprite;
    }
    fn set_sprite_from_age(&mut self, sprites: &dyn SpriteSet) {
        let state = self.state().clone();
        self.quad_mut().set_sprite_from_age(&state, sprites);
    }
    fn get_uv(&self) -> [f32; 4] {
        let sprite = self.get_sprite();
        [sprite.u_min, sprite.u_max, sprite.v_min, sprite.v_max]
    }
    fn get_color(&self) -> [f32; 3] {
        self.quad().color
    }
    fn get_render_color(&self, _partial_tick: f32) -> [f32; 3] {
        self.get_color()
    }
    fn set_color(&mut self, color: [f32; 3]) {
        self.quad_mut().color = color;
    }
    fn get_alpha(&self, _partial_tick: f32) -> f32 {
        self.quad().alpha
    }
    fn set_alpha(&mut self, alpha: f32) {
        self.quad_mut().alpha = alpha;
    }
    fn get_roll(&self) -> f32 {
        self.quad().roll
    }
    fn set_roll(&mut self, roll: f32) {
        self.quad_mut().roll = roll;
    }
    fn get_facing(&self) -> ParticleFacing {
        ParticleFacing::Camera
    }
    fn get_quad_size(&self, _partial_tick: f32) -> f32 {
        self.quad().quad_size
    }
    fn get_layer(&self) -> ParticleLayer;
    /// Read-only simulation access; append zero or more owned quad entries to
    /// the group's frame output, preserving existing entries. A delayed Shriek
    /// emits none; an active Shriek or Vibration emits two. This is extraction,
    /// not render work, and does not split the simulated particle's identity.
    fn extract(
        &self,
        world: &LevelContext<'_>,
        view: &ParticleView<'_>,
        output: &mut Vec<QuadParticleRenderState>,
    ) {
        extract_camera_quad(self, world, view, output);
    }
}

/// Implements the storage-bound `SingleQuadParticle` methods for a struct
/// holding `quad: QuadState`.
macro_rules! quad_impl {
    () => {
        fn quad(&self) -> &$crate::particles::single_quad_particle::QuadState {
            &self.quad
        }

        fn quad_mut(&mut self) -> &mut $crate::particles::single_quad_particle::QuadState {
            &mut self.quad
        }
    };
}

pub(super) use quad_impl;

pub(super) fn randomized_quad_size(random: &mut fastrand::Rng) -> f32 {
    0.1 * (random.f32() * 0.5 + 0.5) * 2.0
}

pub(super) fn extract_camera_quad<P: SingleQuadParticle + ?Sized>(
    particle: &P,
    world: &LevelContext<'_>,
    view: &ParticleView<'_>,
    output: &mut Vec<QuadParticleRenderState>,
) {
    let mut rotation = view.rotation;
    let previous_roll = particle.quad().previous_roll;
    let roll = particle.get_roll();
    if roll != 0.0 {
        let roll = previous_roll + view.partial_tick * (roll - previous_roll);
        rotation *= Quat::from_rotation_z(roll);
    }
    extract_rotated_quad(particle, world, view, rotation, output);
}

/// `SingleQuadParticle.extractRotatedQuad`.
pub(super) fn extract_rotated_quad<P: SingleQuadParticle + ?Sized>(
    particle: &P,
    world: &LevelContext<'_>,
    view: &ParticleView<'_>,
    rotation: Quat,
    output: &mut Vec<QuadParticleRenderState>,
) {
    let previous_position = particle.get_previous_pos();
    let position = previous_position
        + (particle.get_pos() - previous_position) * f64::from(view.partial_tick)
        - view.position;
    output.push(QuadParticleRenderState {
        position: position.as_vec3(),
        rotation,
        size: particle.get_quad_size(view.partial_tick),
        uv: particle.get_uv(),
        color: {
            let color = particle.get_render_color(view.partial_tick);
            [
                color[0],
                color[1],
                color[2],
                particle.get_alpha(view.partial_tick),
            ]
            .map(as_8_bit_channel)
        },
        light: particle.get_light_coords(world, view.partial_tick),
        layer: particle.get_layer(),
    });
}

/// The u0, u1, v0, v1 of the quarter-sprite crop that terrain and item
/// particles draw, from their random offsets.
pub(super) fn quarter_crop_uv(sprite: AtlasRegion, uo: f32, vo: f32) -> [f32; 4] {
    let sprite_u = |f: f32| sprite.u_min + f * (sprite.u_max - sprite.u_min);
    let sprite_v = |f: f32| sprite.v_min + f * (sprite.v_max - sprite.v_min);
    [
        sprite_u((uo + 1.0) / 4.0),
        sprite_u(uo / 4.0),
        sprite_v(vo / 4.0),
        sprite_v((vo + 1.0) / 4.0),
    ]
}

fn as_8_bit_channel(value: f32) -> f32 {
    (value * 255.0_f32).floor() / 255.0_f32
}
