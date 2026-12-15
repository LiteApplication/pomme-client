use std::rc::Rc;

use super::types::{ParticleType, TypedParticleOptions};

pub(crate) struct ShriekParticleOption {
    particle_type: Rc<ParticleType<Self>>,
    delay: i32,
}

impl ShriekParticleOption {
    pub(crate) fn new(particle_type: Rc<ParticleType<Self>>, delay: i32) -> Self {
        Self {
            particle_type,
            delay,
        }
    }

    pub(crate) fn get_delay(&self) -> i32 {
        self.delay
    }
}

impl TypedParticleOptions for ShriekParticleOption {
    fn particle_type(&self) -> &ParticleType<Self> {
        &self.particle_type
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resources::resource_id;

    #[test]
    fn option_keeps_its_delay() {
        let option = ShriekParticleOption::new(
            Rc::new(ParticleType::new(resource_id!("minecraft:shriek"), false)),
            5,
        );
        assert_eq!(option.get_delay(), 5);
    }
}
