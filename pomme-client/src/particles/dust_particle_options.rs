use std::rc::Rc;

use glam::Vec3;

use super::argb;
use super::types::{ParticleType, TypedParticleOptions};

pub(crate) struct DustParticleOptions {
    particle_type: Rc<ParticleType<Self>>,
    color: u32,
    scale: f32,
}

impl DustParticleOptions {
    pub(crate) fn new(particle_type: Rc<ParticleType<Self>>, color: u32, scale: f32) -> Self {
        Self {
            particle_type,
            color,
            scale: scale.clamp(0.01, 4.0),
        }
    }

    pub(crate) fn redstone(particle_type: Rc<ParticleType<Self>>) -> Self {
        Self::new(particle_type, 0xFF0000, 1.0)
    }

    pub(crate) fn get_color(&self) -> Vec3 {
        Vec3::new(
            argb::red(self.color),
            argb::green(self.color),
            argb::blue(self.color),
        )
    }

    pub(crate) fn get_scale(&self) -> f32 {
        self.scale
    }
}

impl TypedParticleOptions for DustParticleOptions {
    fn particle_type(&self) -> &ParticleType<Self> {
        &self.particle_type
    }
}
