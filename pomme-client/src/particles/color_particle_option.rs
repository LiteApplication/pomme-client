use std::rc::Rc;

use super::argb;
use super::types::{ParticleType, TypedParticleOptions};

pub(crate) struct ColorParticleOption {
    particle_type: Rc<ParticleType<Self>>,
    color: u32,
}

impl ColorParticleOption {
    pub(crate) fn create(particle_type: Rc<ParticleType<Self>>, color: u32) -> Self {
        Self {
            particle_type,
            color,
        }
    }

    pub(crate) fn create_rgb(
        particle_type: Rc<ParticleType<Self>>,
        red: f32,
        green: f32,
        blue: f32,
    ) -> Self {
        Self::create(particle_type, argb::color_from_float(1.0, red, green, blue))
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

    pub(crate) fn get_alpha(&self) -> f32 {
        argb::alpha(self.color)
    }

    pub(crate) fn rgb(&self) -> [f32; 3] {
        [self.get_red(), self.get_green(), self.get_blue()]
    }
}

impl TypedParticleOptions for ColorParticleOption {
    fn particle_type(&self) -> &ParticleType<Self> {
        &self.particle_type
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resources::resource_id;

    fn option(color: u32) -> ColorParticleOption {
        ColorParticleOption::create(
            Rc::new(ParticleType::new(
                resource_id!("minecraft:entity_effect"),
                false,
            )),
            color,
        )
    }

    #[test]
    fn channels_decode_the_packed_color() {
        let option = option(0x8000_FF40);
        assert_eq!(option.get_alpha(), 128.0 / 255.0);
        assert_eq!(option.get_red(), 0.0);
        assert_eq!(option.get_green(), 1.0);
        assert_eq!(option.get_blue(), 64.0 / 255.0);
        assert_eq!(option.rgb(), [0.0, 1.0, 64.0 / 255.0]);
    }

    #[test]
    fn float_channels_floor_to_eight_bits_with_full_alpha() {
        let option = ColorParticleOption::create_rgb(
            Rc::new(ParticleType::new(resource_id!("minecraft:flash"), false)),
            1.0,
            0.5,
            0.0,
        );
        assert_eq!(option.get_alpha(), 1.0);
        assert_eq!(option.get_green(), 127.0 / 255.0);
        assert_eq!(option.get_blue(), 0.0);
    }
}
