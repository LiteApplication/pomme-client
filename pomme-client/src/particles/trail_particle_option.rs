use std::rc::Rc;

use glam::DVec3;

use super::types::{ParticleType, TypedParticleOptions};

pub(crate) struct TrailParticleOption {
    particle_type: Rc<ParticleType<Self>>,
    target: DVec3,
    color: u32,
    duration: i32,
}

impl TrailParticleOption {
    pub(crate) fn new(
        particle_type: Rc<ParticleType<Self>>,
        target: DVec3,
        color: u32,
        duration: i32,
    ) -> Self {
        Self {
            particle_type,
            target,
            color,
            duration,
        }
    }

    pub(crate) fn target(&self) -> DVec3 {
        self.target
    }

    pub(crate) fn color(&self) -> u32 {
        self.color
    }

    pub(crate) fn duration(&self) -> i32 {
        self.duration
    }
}

impl TypedParticleOptions for TrailParticleOption {
    fn particle_type(&self) -> &ParticleType<Self> {
        &self.particle_type
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resources::resource_id;

    #[test]
    fn option_keeps_its_fields() {
        let option = TrailParticleOption::new(
            Rc::new(ParticleType::new(resource_id!("minecraft:trail"), false)),
            DVec3::new(1.0, 2.0, 3.0),
            0x00AB_CDEF,
            40,
        );
        assert_eq!(option.target(), DVec3::new(1.0, 2.0, 3.0));
        assert_eq!(option.color(), 0x00AB_CDEF);
        assert_eq!(option.duration(), 40);
        assert!(!option.particle_type().info().get_override_limiter());
    }
}
