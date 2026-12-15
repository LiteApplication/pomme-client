//! `ParticleTypes.STREAM_CODEC` values: a type id from the native registry,
//! then the options its type has. Translated frames already carry the native
//! layout; block state ids stay in the wire version's numbering.

use glam::DVec3;
use pomme_protocol::codec::{DecodeResult, Reader};
use pomme_protocol::item::ItemCodec;
use pomme_protocol::{ClientRegistry, RegistryTable};

use crate::particles::position_source::{EntityPositionSource, PositionSource};
use crate::particles::server_particle::{ParticleWireOptions, ServerParticle};
use crate::position::BlockPos;
use crate::world::block::BlockStateTable;

/// Reads one particle. `None` once it is read past when its options name a
/// block state this client lacks.
pub(super) fn read_particle(
    r: &mut Reader,
    block_state_table: BlockStateTable,
) -> DecodeResult<Option<ServerParticle>> {
    let id = r.varint()?;
    let registries = RegistryTable::native();
    let name = registries
        .name_of(ClientRegistry::ParticleType, id)
        .ok_or_else(|| r.error("unknown particle type"))?;
    let options = match name {
        "block" | "block_marker" | "falling_dust" | "dust_pillar" | "block_crumble" => {
            block_state_table
                .try_state(r.varint()?)
                .map(ParticleWireOptions::Block)
        }
        "geyser" | "geyser_plume" => Some(ParticleWireOptions::Geyser {
            water_blocks: r.i32()?,
        }),
        "geyser_base" | "geyser_poof" => Some(ParticleWireOptions::GeyserBase {
            water_blocks: r.i32()?,
            burst_impulse_base: r.f32()?,
        }),
        "dragon_breath" => Some(ParticleWireOptions::Power(r.f32()?)),
        "dust" => Some(ParticleWireOptions::Dust {
            color: r.i32()? as u32,
            scale: r.f32()?,
        }),
        "dust_color_transition" => Some(ParticleWireOptions::DustColorTransition {
            from_color: r.i32()? as u32,
            to_color: r.i32()? as u32,
            scale: r.f32()?,
        }),
        "effect" | "instant_effect" => Some(ParticleWireOptions::Spell {
            color: r.i32()? as u32,
            power: r.f32()?,
        }),
        "entity_effect" | "tinted_leaves" | "flash" => {
            Some(ParticleWireOptions::Color(r.i32()? as u32))
        }
        "sculk_charge" => Some(ParticleWireOptions::SculkCharge { roll: r.f32()? }),
        "shriek" => Some(ParticleWireOptions::Shriek {
            delay: r.var_i32()?,
        }),
        "item" => Some(ParticleWireOptions::Item(
            ItemCodec::native().read_template(r)?,
        )),
        "vibration" => {
            let destination = read_position_source(r, registries)?;
            Some(ParticleWireOptions::Vibration {
                destination,
                arrival_in_ticks: r.var_i32()?,
            })
        }
        "trail" => Some(ParticleWireOptions::Trail {
            target: DVec3::new(r.f64()?, r.f64()?, r.f64()?),
            color: r.i32()? as u32,
            duration: r.var_i32()?,
        }),
        _ => Some(ParticleWireOptions::None),
    };
    Ok(options.map(|options| ServerParticle { id, options }))
}

/// `PositionSource.STREAM_CODEC`: the source type, then its own fields.
fn read_position_source(
    r: &mut Reader,
    registries: &RegistryTable,
) -> DecodeResult<PositionSource> {
    let source_type = r.varint()?;
    match registries.name_of(ClientRegistry::PositionSourceType, source_type) {
        Some("block") => {
            let (x, y, z) = r.block_pos()?;
            Ok(PositionSource::Block(BlockPos::new(x, y, z)))
        }
        Some("entity") => Ok(PositionSource::Entity(EntityPositionSource::new(
            r.var_i32()?,
            r.f32()?,
        ))),
        _ => Err(r.error("unknown position source type")),
    }
}

#[cfg(test)]
mod tests {
    use pomme_protocol::item::{ComponentPatch, ItemStack};
    use pomme_protocol::wire;

    use super::*;

    fn particle_id(name: &str) -> u32 {
        RegistryTable::native()
            .id_of(ClientRegistry::ParticleType, name)
            .unwrap()
    }

    fn read(bytes: &[u8]) -> Option<ServerParticle> {
        let mut r = Reader::new(bytes);
        let particle = read_particle(&mut r, BlockStateTable::native()).unwrap();
        assert_eq!(r.remaining(), 0);
        particle
    }

    fn encoded(name: &str, options: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
        let mut bytes = Vec::new();
        wire::write_varint(&mut bytes, particle_id(name));
        options(&mut bytes);
        bytes
    }

    #[test]
    fn optionless_particles_carry_none() {
        assert_eq!(
            read(&encoded("smoke", |_| {})),
            Some(ServerParticle {
                id: particle_id("smoke"),
                options: ParticleWireOptions::None
            })
        );
    }

    #[test]
    fn dust_reads_its_color_and_scale() {
        let bytes = encoded("dust", |b| {
            b.extend(0x00FF_0000i32.to_be_bytes());
            b.extend(2f32.to_be_bytes());
        });
        assert_eq!(
            read(&bytes).unwrap().options,
            ParticleWireOptions::Dust {
                color: 0x00FF_0000,
                scale: 2.0
            }
        );
    }

    #[test]
    fn block_particles_read_a_state_of_the_wire_table() {
        let bytes = encoded("block_crumble", |b| wire::write_varint(b, 1));
        assert_eq!(
            read(&bytes).unwrap().options,
            ParticleWireOptions::Block(BlockStateTable::native().try_state(1).unwrap())
        );
    }

    #[test]
    fn unknown_block_state_is_read_past_and_dropped() {
        let bytes = encoded("block", |b| wire::write_varint(b, u32::MAX >> 4));
        assert_eq!(read(&bytes), None);
    }

    #[test]
    fn vibration_reads_both_position_sources() {
        let block = encoded("vibration", |b| {
            wire::write_varint(b, 0);
            b.extend(((3i64 & 0x3FF_FFFF) << 38 | (5i64 & 0x3FF_FFFF) << 12 | 4).to_be_bytes());
            wire::write_varint(b, 20);
        });
        assert_eq!(
            read(&block).unwrap().options,
            ParticleWireOptions::Vibration {
                destination: PositionSource::Block(BlockPos::new(3, 4, 5)),
                arrival_in_ticks: 20
            }
        );
        let entity = encoded("vibration", |b| {
            wire::write_varint(b, 1);
            wire::write_varint(b, 77);
            b.extend(0.5f32.to_be_bytes());
            wire::write_varint(b, 9);
        });
        assert_eq!(
            read(&entity).unwrap().options,
            ParticleWireOptions::Vibration {
                destination: PositionSource::Entity(EntityPositionSource::new(77, 0.5)),
                arrival_in_ticks: 9
            }
        );
    }

    #[test]
    fn item_reads_its_template() {
        let stick = RegistryTable::native()
            .id_of(ClientRegistry::Item, "stick")
            .unwrap();
        let bytes = encoded("item", |b| {
            wire::write_varint(b, stick);
            wire::write_varint(b, 3);
            wire::write_varint(b, 0);
            wire::write_varint(b, 0);
        });
        assert_eq!(
            read(&bytes).unwrap().options,
            ParticleWireOptions::Item(ItemStack {
                item: stick,
                count: 3,
                patch: ComponentPatch::default()
            })
        );
    }

    #[test]
    fn trail_reads_target_color_and_duration() {
        let bytes = encoded("trail", |b| {
            for c in [1.5f64, -2.0, 3.25] {
                b.extend(c.to_be_bytes());
            }
            b.extend(0x00AB_CDEFi32.to_be_bytes());
            wire::write_varint(b, 40);
        });
        assert_eq!(
            read(&bytes).unwrap().options,
            ParticleWireOptions::Trail {
                target: DVec3::new(1.5, -2.0, 3.25),
                color: 0x00AB_CDEF,
                duration: 40
            }
        );
    }

    #[test]
    fn every_particle_with_options_reads_like_the_protocol_skips_it() {
        let names = RegistryTable::native().names(ClientRegistry::ParticleType);
        for name in names {
            let mut bytes = encoded(name, |b| b.extend([0u8; 40]));
            bytes.extend([0xEE]);
            let mut skipped = Reader::new(&bytes);
            if ItemCodec::native()
                .skip(&mut skipped, &pomme_protocol::item::PARTICLE)
                .is_err()
            {
                continue;
            }
            let mut read = Reader::new(&bytes);
            if read_particle(&mut read, BlockStateTable::native()).is_ok() {
                assert_eq!(read.pos(), skipped.pos(), "{name}");
            }
        }
    }
}
