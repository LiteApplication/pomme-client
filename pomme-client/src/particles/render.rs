//! Owned extraction values, not GPU pipelines or simulation storage.

use glam::{DVec3, Mat4, Quat, Vec3};

use super::argb;
use crate::renderer::camera::CameraFrustum;

/// Engine grouping, unrelated to atlas selection or a provider's Rust type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParticleRenderType {
    SingleQuads,
    ItemPickup,
    ElderGuardians,
    NoRender,
}

/// Rust spelling of Vanilla `SingleQuadParticle.Layer` (traits cannot contain
/// nested enum declarations). Opaque includes cutout pixels. The existing
/// combined GPU atlas is a backend adaptation, not six physical atlas promises.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParticleLayer {
    Opaque,
    Translucent,
    BlockOpaque,
    BlockTranslucent,
    ItemOpaque,
    ItemTranslucent,
}

impl ParticleLayer {
    /// `SingleQuadParticle.Layer.bySprite` for a sprite of the particle atlas.
    pub(super) fn by_particle_sprite(translucent: bool) -> Self {
        if translucent {
            Self::Translucent
        } else {
            Self::Opaque
        }
    }

    /// `SingleQuadParticle.Layer.bySprite` for a sprite of the block atlas.
    pub(super) fn by_block_sprite(translucent: bool) -> Self {
        if translucent {
            Self::BlockTranslucent
        } else {
            Self::BlockOpaque
        }
    }

    /// `SingleQuadParticle.Layer.bySprite` for a sprite of the item atlas.
    pub(super) fn by_item_sprite(translucent: bool) -> Self {
        if translucent {
            Self::ItemTranslucent
        } else {
            Self::ItemOpaque
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticleFacing {
    Camera,
    CameraY,
}

/// Smooth lightmap coordinates, each 0..=240. Not scalar brightness or RGB
/// multiplication. The backend converts these to its existing packed light
/// lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParticleLight {
    pub block: u8,
    pub sky: u8,
}

impl ParticleLight {
    pub const FULL_BRIGHT: Self = Self {
        block: 240,
        sky: 240,
    };
}

pub struct ParticleView<'a> {
    pub position: DVec3,
    pub rotation: Quat,
    pub partial_tick: f32,
    pub frustum: &'a CameraFrustum,
}

/// One owned quad entry, not the group's accumulator or a mandatory
/// per-particle result. SingleQuadParticle extraction appends zero or more
/// entries to a Vec. Interpolate/subtract the view position in f64 before
/// casting to f32. Size is half-width; rotation includes facing and
/// interpolated roll.
pub struct QuadParticleRenderState {
    pub position: Vec3,
    pub rotation: Quat,
    pub size: f32,
    /// u0, u1, v0, v1; may describe a cropped or reversed sprite region.
    pub uv: [f32; 4],
    pub color: [f32; 4],
    pub light: ParticleLight,
    pub layer: ParticleLayer,
}

/// One `ElderGuardianParticleGroup.ElderGuardianParticleRenderState`: the
/// model's pose from the camera and the packed ARGB tint.
pub struct ElderGuardianParticleRenderState {
    pub pose: Mat4,
    pub color: u32,
}

impl ElderGuardianParticleRenderState {
    /// The packed ARGB colour as straight RGBA.
    pub fn tint(&self) -> [f32; 4] {
        [
            argb::red(self.color),
            argb::green(self.color),
            argb::blue(self.color),
            argb::alpha(self.color),
        ]
    }
}

/// Owned CPU frame. Item pickup states and GPU submission are deferred; this
/// is not an empty stand-in for those unsupported routes.
#[derive(Default)]
pub struct ParticlesRenderState {
    pub quads: Vec<QuadParticleRenderState>,
    pub elder_guardians: Vec<ElderGuardianParticleRenderState>,
}
