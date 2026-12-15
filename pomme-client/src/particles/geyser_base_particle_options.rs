use std::rc::Rc;

use super::types::{ParticleType, TypedParticleOptions};

pub(crate) struct GeyserBaseParticleOptions {
    particle_type: Rc<ParticleType<Self>>,
    water_blocks: i32,
    burst_impulse_base: f32,
}

impl GeyserBaseParticleOptions {
    pub(crate) fn new(
        particle_type: Rc<ParticleType<Self>>,
        water_blocks: i32,
        burst_impulse_base: f32,
    ) -> Self {
        Self {
            particle_type,
            water_blocks,
            burst_impulse_base,
        }
    }

    pub(crate) fn water_blocks(&self) -> i32 {
        self.water_blocks
    }

    pub(crate) fn burst_impulse_base(&self) -> f32 {
        self.burst_impulse_base
    }
}

impl TypedParticleOptions for GeyserBaseParticleOptions {
    fn particle_type(&self) -> &ParticleType<Self> {
        &self.particle_type
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resources::resource_id;

    #[test]
    fn option_keeps_its_fields_and_overrides_the_limiter() {
        let option = GeyserBaseParticleOptions::new(
            Rc::new(ParticleType::new(
                resource_id!("minecraft:geyser_base"),
                true,
            )),
            2,
            1.5,
        );
        assert_eq!(option.water_blocks(), 2);
        assert_eq!(option.burst_impulse_base(), 1.5);
        assert!(option.particle_type().info().get_override_limiter());
    }
}
