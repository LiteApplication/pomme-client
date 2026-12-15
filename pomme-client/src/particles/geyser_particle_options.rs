use std::rc::Rc;

use super::types::{ParticleType, TypedParticleOptions};

pub(crate) struct GeyserParticleOptions {
    particle_type: Rc<ParticleType<Self>>,
    water_blocks: i32,
}

impl GeyserParticleOptions {
    pub(crate) fn new(particle_type: Rc<ParticleType<Self>>, water_blocks: i32) -> Self {
        Self {
            particle_type,
            water_blocks,
        }
    }

    pub(crate) fn water_blocks(&self) -> i32 {
        self.water_blocks
    }
}

impl TypedParticleOptions for GeyserParticleOptions {
    fn particle_type(&self) -> &ParticleType<Self> {
        &self.particle_type
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resources::resource_id;

    #[test]
    fn option_keeps_its_water_blocks_and_overrides_the_limiter() {
        let option = GeyserParticleOptions::new(
            Rc::new(ParticleType::new(resource_id!("minecraft:geyser"), true)),
            3,
        );
        assert_eq!(option.water_blocks(), 3);
        assert!(option.particle_type().info().get_override_limiter());
    }
}
