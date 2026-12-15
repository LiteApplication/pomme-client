use std::rc::Rc;

use super::argb;
use super::types::{ParticleType, TypedParticleOptions};

pub(crate) struct SpellParticleOption {
    particle_type: Rc<ParticleType<Self>>,
    color: u32,
    power: f32,
}

impl SpellParticleOption {
    pub(crate) fn create(particle_type: Rc<ParticleType<Self>>, color: u32, power: f32) -> Self {
        Self {
            particle_type,
            color,
            power,
        }
    }

    pub(crate) fn create_rgb(
        particle_type: Rc<ParticleType<Self>>,
        red: f32,
        green: f32,
        blue: f32,
        power: f32,
    ) -> Self {
        Self::create(
            particle_type,
            argb::color_from_float(1.0, red, green, blue),
            power,
        )
    }

    pub(crate) fn get_red(&self) -> f32 {
        argb::red(self.color)
    }

    pub(crate) fn get_green(&self) -> f32 {
        argb::green(self.color)
    }

    pub(crate) fn get_blue(&self) -> f32 {
        argb::blue(self.color)
    }

    pub(crate) fn get_power(&self) -> f32 {
        self.power
    }

    pub(crate) fn rgb(&self) -> [f32; 3] {
        [self.get_red(), self.get_green(), self.get_blue()]
    }
}

impl TypedParticleOptions for SpellParticleOption {
    fn particle_type(&self) -> &ParticleType<Self> {
        &self.particle_type
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resources::resource_id;

    fn effect_type() -> Rc<ParticleType<SpellParticleOption>> {
        Rc::new(ParticleType::new(resource_id!("minecraft:effect"), false))
    }

    #[test]
    fn channels_decode_the_packed_color_and_keep_the_power() {
        let option = SpellParticleOption::create(effect_type(), 0x00FF_8000, 0.5);
        assert_eq!(option.rgb(), [1.0, 128.0 / 255.0, 0.0]);
        assert_eq!(option.get_power(), 0.5);
    }

    #[test]
    fn float_channels_floor_to_eight_bits() {
        let option = SpellParticleOption::create_rgb(effect_type(), 1.0, 0.5, 0.0, 1.0);
        assert_eq!(option.rgb(), [1.0, 127.0 / 255.0, 0.0]);
    }
}
