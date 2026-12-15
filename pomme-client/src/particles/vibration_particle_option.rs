use std::rc::Rc;

use super::position_source::PositionSource;
use super::types::{ParticleType, TypedParticleOptions};

pub(crate) struct VibrationParticleOption {
    particle_type: Rc<ParticleType<Self>>,
    destination: PositionSource,
    arrival_in_ticks: i32,
}

impl VibrationParticleOption {
    pub(crate) fn new(
        particle_type: Rc<ParticleType<Self>>,
        destination: PositionSource,
        arrival_in_ticks: i32,
    ) -> Self {
        Self {
            particle_type,
            destination,
            arrival_in_ticks,
        }
    }

    pub(crate) fn get_destination(&self) -> &PositionSource {
        &self.destination
    }

    pub(crate) fn get_arrival_in_ticks(&self) -> i32 {
        self.arrival_in_ticks
    }
}

impl TypedParticleOptions for VibrationParticleOption {
    fn particle_type(&self) -> &ParticleType<Self> {
        &self.particle_type
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::position::BlockPos;
    use crate::resources::resource_id;

    #[test]
    fn option_keeps_its_destination_and_arrival() {
        let option = VibrationParticleOption::new(
            Rc::new(ParticleType::new(resource_id!("minecraft:vibration"), true)),
            PositionSource::Block(BlockPos::new(1, 2, 3)),
            20,
        );
        assert_eq!(
            option.get_destination(),
            &PositionSource::Block(BlockPos::new(1, 2, 3))
        );
        assert_eq!(option.get_arrival_in_ticks(), 20);
        assert!(option.particle_type().info().get_override_limiter());
    }
}
