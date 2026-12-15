//! Particles as the server sends them: a registry id with decoded options, and
//! how `ClientPacketListener.handleParticleEvent` scatters a packet's burst.
//! Plain data, so it crosses the network thread; `ParticleTypes` turns it
//! into engine options.

use std::rc::Rc;

use glam::DVec3;
use pomme_block::BlockState;
use pomme_protocol::item::ItemStack;
use pomme_protocol::{ClientRegistry, RegistryTable};

use super::block_particle_option::BlockParticleOption;
use super::color_particle_option::ColorParticleOption;
use super::dust_color_transition_options::DustColorTransitionOptions;
use super::dust_particle_options::DustParticleOptions;
use super::geyser_base_particle_options::GeyserBaseParticleOptions;
use super::geyser_particle_options::GeyserParticleOptions;
use super::item_particle_option::ItemParticleOption;
use super::position_source::PositionSource;
use super::power_particle_option::PowerParticleOption;
use super::sculk_charge_particle_options::SculkChargeParticleOptions;
use super::shriek_particle_option::ShriekParticleOption;
use super::spell_particle_option::SpellParticleOption;
use super::trail_particle_option::TrailParticleOption;
use super::types::{ParticleType, SimpleParticleType, TypedParticleOptions};
use super::vibration_particle_option::VibrationParticleOption;

/// The options a `ParticleTypes.STREAM_CODEC` value carries after its type id,
/// one variant per option schema.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ParticleWireOptions {
    None,
    Block(BlockState),
    Color(u32),
    Dust {
        color: u32,
        scale: f32,
    },
    DustColorTransition {
        from_color: u32,
        to_color: u32,
        scale: f32,
    },
    Spell {
        color: u32,
        power: f32,
    },
    Power(f32),
    SculkCharge {
        roll: f32,
    },
    Shriek {
        delay: i32,
    },
    Geyser {
        water_blocks: i32,
    },
    GeyserBase {
        water_blocks: i32,
        burst_impulse_base: f32,
    },
    Item(ItemStack),
    Vibration {
        destination: PositionSource,
        arrival_in_ticks: i32,
    },
    Trail {
        target: DVec3,
        color: u32,
        duration: i32,
    },
}

/// A `particle_type` registry id (in the native numbering) with its options.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ServerParticle {
    pub(crate) id: u32,
    pub(crate) options: ParticleWireOptions,
}

impl ServerParticle {
    /// The registry path, without the `minecraft:` namespace.
    pub(crate) fn name(&self) -> Option<&'static str> {
        RegistryTable::native().name_of(ClientRegistry::ParticleType, self.id)
    }
}

/// An options schema that decodes from [`ParticleWireOptions`].
pub(crate) trait WireParticleOptions: TypedParticleOptions {
    /// The options of `particle_type`, or `None` for another schema's.
    fn from_wire(
        particle_type: Rc<ParticleType<Self>>,
        options: &ParticleWireOptions,
    ) -> Option<Self>;
}

impl WireParticleOptions for SimpleParticleType {
    fn from_wire(
        particle_type: Rc<ParticleType<Self>>,
        options: &ParticleWireOptions,
    ) -> Option<Self> {
        matches!(options, ParticleWireOptions::None).then(|| Self::new(particle_type))
    }
}

impl WireParticleOptions for BlockParticleOption {
    fn from_wire(
        particle_type: Rc<ParticleType<Self>>,
        options: &ParticleWireOptions,
    ) -> Option<Self> {
        let ParticleWireOptions::Block(state) = options else {
            return None;
        };
        Some(Self::new(particle_type, *state))
    }
}

impl WireParticleOptions for ColorParticleOption {
    fn from_wire(
        particle_type: Rc<ParticleType<Self>>,
        options: &ParticleWireOptions,
    ) -> Option<Self> {
        let ParticleWireOptions::Color(color) = options else {
            return None;
        };
        Some(Self::create(particle_type, *color))
    }
}

impl WireParticleOptions for DustParticleOptions {
    fn from_wire(
        particle_type: Rc<ParticleType<Self>>,
        options: &ParticleWireOptions,
    ) -> Option<Self> {
        let ParticleWireOptions::Dust { color, scale } = options else {
            return None;
        };
        Some(Self::new(particle_type, *color, *scale))
    }
}

impl WireParticleOptions for DustColorTransitionOptions {
    fn from_wire(
        particle_type: Rc<ParticleType<Self>>,
        options: &ParticleWireOptions,
    ) -> Option<Self> {
        let ParticleWireOptions::DustColorTransition {
            from_color,
            to_color,
            scale,
        } = options
        else {
            return None;
        };
        Some(Self::new(particle_type, *from_color, *to_color, *scale))
    }
}

impl WireParticleOptions for SpellParticleOption {
    fn from_wire(
        particle_type: Rc<ParticleType<Self>>,
        options: &ParticleWireOptions,
    ) -> Option<Self> {
        let ParticleWireOptions::Spell { color, power } = options else {
            return None;
        };
        Some(Self::create(particle_type, *color, *power))
    }
}

impl WireParticleOptions for PowerParticleOption {
    fn from_wire(
        particle_type: Rc<ParticleType<Self>>,
        options: &ParticleWireOptions,
    ) -> Option<Self> {
        let ParticleWireOptions::Power(power) = options else {
            return None;
        };
        Some(Self::create(particle_type, *power))
    }
}

impl WireParticleOptions for SculkChargeParticleOptions {
    fn from_wire(
        particle_type: Rc<ParticleType<Self>>,
        options: &ParticleWireOptions,
    ) -> Option<Self> {
        let ParticleWireOptions::SculkCharge { roll } = options else {
            return None;
        };
        Some(Self::new(particle_type, *roll))
    }
}

impl WireParticleOptions for ShriekParticleOption {
    fn from_wire(
        particle_type: Rc<ParticleType<Self>>,
        options: &ParticleWireOptions,
    ) -> Option<Self> {
        let ParticleWireOptions::Shriek { delay } = options else {
            return None;
        };
        Some(Self::new(particle_type, *delay))
    }
}

impl WireParticleOptions for GeyserParticleOptions {
    fn from_wire(
        particle_type: Rc<ParticleType<Self>>,
        options: &ParticleWireOptions,
    ) -> Option<Self> {
        let ParticleWireOptions::Geyser { water_blocks } = options else {
            return None;
        };
        Some(Self::new(particle_type, *water_blocks))
    }
}

impl WireParticleOptions for GeyserBaseParticleOptions {
    fn from_wire(
        particle_type: Rc<ParticleType<Self>>,
        options: &ParticleWireOptions,
    ) -> Option<Self> {
        let ParticleWireOptions::GeyserBase {
            water_blocks,
            burst_impulse_base,
        } = options
        else {
            return None;
        };
        Some(Self::new(particle_type, *water_blocks, *burst_impulse_base))
    }
}

impl WireParticleOptions for ItemParticleOption {
    fn from_wire(
        particle_type: Rc<ParticleType<Self>>,
        options: &ParticleWireOptions,
    ) -> Option<Self> {
        let ParticleWireOptions::Item(template) = options else {
            return None;
        };
        ItemParticleOption::from_wire(particle_type, template)
    }
}

impl WireParticleOptions for VibrationParticleOption {
    fn from_wire(
        particle_type: Rc<ParticleType<Self>>,
        options: &ParticleWireOptions,
    ) -> Option<Self> {
        let ParticleWireOptions::Vibration {
            destination,
            arrival_in_ticks,
        } = options
        else {
            return None;
        };
        Some(Self::new(
            particle_type,
            destination.clone(),
            *arrival_in_ticks,
        ))
    }
}

impl WireParticleOptions for TrailParticleOption {
    fn from_wire(
        particle_type: Rc<ParticleType<Self>>,
        options: &ParticleWireOptions,
    ) -> Option<Self> {
        let ParticleWireOptions::Trail {
            target,
            color,
            duration,
        } = options
        else {
            return None;
        };
        Some(Self::new(particle_type, *target, *color, *duration))
    }
}

/// `ClientboundLevelParticlesPacket.RandomizationType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ParticleRandomization {
    Default,
    Alternative,
    AlternativeWithSpeed,
}

impl ParticleRandomization {
    /// `ByIdMap.OutOfBoundsStrategy.ZERO`: an unknown id is `DEFAULT`.
    pub(crate) fn from_id(id: u32) -> Self {
        match id {
            1 => Self::Alternative,
            2 => Self::AlternativeWithSpeed,
            _ => Self::Default,
        }
    }
}

/// What a `ClientboundLevelParticlesPacket` spawns around `position`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ParticleBurst {
    pub(crate) position: DVec3,
    pub(crate) dist: [f32; 3],
    pub(crate) max_speed: [f32; 3],
    pub(crate) count: i32,
    pub(crate) randomization: ParticleRandomization,
}

impl ParticleBurst {
    /// `ClientPacketListener.handleParticleEvent`: hands each particle's
    /// position and velocity to `add`. Zero particles is one at `position`
    /// flying at `maxSpeed * dist`; otherwise `count` of them are scattered
    /// by `next_gaussian` or, for the alternative types, `next_double`.
    pub(crate) fn for_each(
        &self,
        mut next_double: impl FnMut() -> f64,
        mut next_gaussian: impl FnMut() -> f64,
        mut add: impl FnMut(DVec3, DVec3),
    ) {
        let [x_dist, y_dist, z_dist] = self.dist.map(f64::from);
        let [x_speed, y_speed, z_speed] = self.max_speed.map(f64::from);
        if self.count == 0 {
            let [x_max, y_max, z_max] = self.max_speed;
            let [x, y, z] = self.dist;
            add(
                self.position,
                DVec3::new(
                    f64::from(x_max * x),
                    f64::from(y_max * y),
                    f64::from(z_max * z),
                ),
            );
            return;
        }
        for _ in 0..self.count {
            let (variance, velocity) = match self.randomization {
                ParticleRandomization::Default => (
                    DVec3::new(
                        next_gaussian() * x_dist,
                        next_gaussian() * y_dist,
                        next_gaussian() * z_dist,
                    ),
                    DVec3::new(
                        next_gaussian() * x_speed,
                        next_gaussian() * y_speed,
                        next_gaussian() * z_speed,
                    ),
                ),
                randomization => {
                    let variance = DVec3::new(
                        next_double() * x_dist,
                        next_double() * y_dist,
                        next_double() * z_dist,
                    );
                    let velocity = if randomization == ParticleRandomization::AlternativeWithSpeed {
                        DVec3::new(
                            x_speed * next_double(),
                            y_speed * next_double(),
                            z_speed * next_double(),
                        )
                    } else {
                        DVec3::new(x_speed, y_speed, z_speed)
                    };
                    (variance, velocity)
                }
            };
            add(self.position + variance, velocity);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::particles::particle_types::ParticleTypes;
    use crate::resources::resource_id;

    fn burst(count: i32, randomization: ParticleRandomization) -> ParticleBurst {
        ParticleBurst {
            position: DVec3::new(10.0, 20.0, 30.0),
            dist: [1.0, 2.0, 3.0],
            max_speed: [0.5, 0.25, 0.125],
            count,
            randomization,
        }
    }

    fn spawned(burst: &ParticleBurst) -> Vec<(DVec3, DVec3)> {
        let mut draws = 0.0;
        let mut spawned = Vec::new();
        burst.for_each(
            || {
                draws += 1.0;
                draws / 10.0
            },
            || -1.0,
            |pos, vel| spawned.push((pos, vel)),
        );
        spawned
    }

    #[test]
    fn zero_count_flies_one_particle_at_speed_times_dist() {
        let burst = ParticleBurst {
            max_speed: [0.1, 0.5, 2.0],
            dist: [0.3, 4.0, 0.0],
            ..burst(0, ParticleRandomization::Default)
        };
        assert_eq!(
            spawned(&burst),
            [(
                burst.position,
                DVec3::new(f64::from(0.1f32 * 0.3f32), 2.0, 0.0)
            )]
        );
    }

    #[test]
    fn zero_count_ignores_the_randomization() {
        let burst = burst(0, ParticleRandomization::AlternativeWithSpeed);
        assert_eq!(
            spawned(&burst),
            [(burst.position, DVec3::new(0.5, 0.5, 0.375))]
        );
    }

    #[test]
    fn negative_count_spawns_nothing() {
        assert!(spawned(&burst(-1, ParticleRandomization::Default)).is_empty());
    }

    #[test]
    fn default_scatters_position_then_velocity_by_gaussian() {
        assert_eq!(
            spawned(&burst(2, ParticleRandomization::Default)),
            [(DVec3::new(9.0, 18.0, 27.0), DVec3::new(-0.5, -0.25, -0.125)); 2]
        );
    }

    #[test]
    fn alternative_scatters_by_uniform_draws_at_full_speed() {
        let spawned = spawned(&burst(2, ParticleRandomization::Alternative));
        assert_eq!(
            spawned[0],
            (
                DVec3::new(10.0 + 0.1, 20.0 + 0.2 * 2.0, 30.0 + 0.3 * 3.0),
                DVec3::new(0.5, 0.25, 0.125)
            )
        );
        assert_eq!(spawned[1].0.x, 10.0 + 0.4 * 1.0);
    }

    #[test]
    fn alternative_with_speed_scales_each_speed_by_a_draw() {
        let spawned = spawned(&burst(1, ParticleRandomization::AlternativeWithSpeed));
        assert_eq!(
            spawned[0].0,
            DVec3::new(10.0 + 0.1, 20.0 + 0.2 * 2.0, 30.0 + 0.3 * 3.0)
        );
        assert_eq!(spawned[0].1, DVec3::new(0.5 * 0.4, 0.25 * 0.5, 0.125 * 0.6));
    }

    #[test]
    fn unknown_randomization_is_default() {
        assert_eq!(
            ParticleRandomization::from_id(1),
            ParticleRandomization::Alternative
        );
        assert_eq!(
            ParticleRandomization::from_id(2),
            ParticleRandomization::AlternativeWithSpeed
        );
        assert_eq!(
            ParticleRandomization::from_id(9),
            ParticleRandomization::Default
        );
    }

    fn server_particle(name: &str, options: ParticleWireOptions) -> ServerParticle {
        ServerParticle {
            id: RegistryTable::native()
                .id_of(ClientRegistry::ParticleType, name)
                .unwrap(),
            options,
        }
    }

    #[test]
    fn options_build_for_the_type_named_by_the_id() {
        let types = ParticleTypes::new().unwrap();
        let sculk_charge = server_particle(
            "sculk_charge",
            ParticleWireOptions::SculkCharge { roll: 1.5 },
        );
        let options = types.create_options(&sculk_charge).unwrap();
        assert_eq!(
            options.get_type().name(),
            &resource_id!("minecraft:sculk_charge")
        );
        let smoke = server_particle("smoke", ParticleWireOptions::None);
        assert_eq!(
            types.create_options(&smoke).unwrap().get_type().name(),
            &resource_id!("minecraft:smoke")
        );
    }

    #[test]
    fn options_of_another_schema_build_nothing() {
        let types = ParticleTypes::new().unwrap();
        let dust = server_particle("dust", ParticleWireOptions::None);
        assert!(types.create_options(&dust).is_none());
        let smoke = server_particle("smoke", ParticleWireOptions::Power(1.0));
        assert!(types.create_options(&smoke).is_none());
    }

    #[test]
    fn dust_scale_is_clamped_as_vanilla_does() {
        let particle_type = Rc::new(ParticleType::new(resource_id!("minecraft:dust"), false));
        let options = DustParticleOptions::from_wire(
            particle_type,
            &ParticleWireOptions::Dust {
                color: 0xFF0000,
                scale: 9.0,
            },
        )
        .unwrap();
        assert_eq!(options.get_scale(), 4.0);
    }
}
