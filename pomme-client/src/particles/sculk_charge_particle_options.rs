use std::rc::Rc;

use super::types::{ParticleType, TypedParticleOptions};

pub(crate) struct SculkChargeParticleOptions {
    particle_type: Rc<ParticleType<Self>>,
    roll: f32,
}

impl SculkChargeParticleOptions {
    pub(crate) fn new(particle_type: Rc<ParticleType<Self>>, roll: f32) -> Self {
        Self {
            particle_type,
            roll,
        }
    }

    pub(crate) fn roll(&self) -> f32 {
        self.roll
    }
}

impl TypedParticleOptions for SculkChargeParticleOptions {
    fn particle_type(&self) -> &ParticleType<Self> {
        &self.particle_type
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resources::resource_id;

    #[test]
    fn option_keeps_its_roll_and_overrides_the_limiter() {
        let option = SculkChargeParticleOptions::new(
            Rc::new(ParticleType::new(
                resource_id!("minecraft:sculk_charge"),
                true,
            )),
            1.5,
        );
        assert_eq!(option.roll(), 1.5);
        assert!(option.particle_type().info().get_override_limiter());
    }
}
