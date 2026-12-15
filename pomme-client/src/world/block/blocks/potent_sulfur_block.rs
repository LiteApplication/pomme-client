use std::rc::Rc;

use glam::DVec3;
use pomme_block::BlockState;
use pomme_registry::builtin::BlockEntityKind;

use super::super::{Block, BlockData, FluidKind};
use crate::particles::geyser_particle_options::GeyserParticleOptions;
use crate::particles::types::{ParticleType, SimpleParticleType};
use crate::position::BlockPos;
use crate::world::geyser::find_noxious_gas_source_block;
use crate::world::level::LevelContext;

const POTENT_SULFUR_STATE: &str = "potent_sulfur_state";
const NOXIOUS_GAS_PARTICLE_TICKS: i64 = 20;
const GEYSER_PARTICLE_TICKS: i64 = 20;

#[derive(Clone, Copy, Debug, PartialEq)]
enum ClientTicker {
    NoxiousGas,
    GeyserPlume,
}

/// `PotentSulfurBlock.getTicker`'s client side.
fn client_ticker(state: &str) -> Option<ClientTicker> {
    match state {
        "wet" | "dormant" => Some(ClientTicker::NoxiousGas),
        "erupting" | "continuous" => Some(ClientTicker::GeyserPlume),
        _ => None,
    }
}

/// `Level.tickBlockEntities` for the potent sulfur blocks:
/// `CLIENT_NOXIOUS_GAS_TICKER` and `CLIENT_GEYSER_PLUME_TICKER`.
// TODO: `CLIENT_GEYSER_PLUME_TICKER` also plays the active eruption sound every
// 40 ticks, and `LAUNCH_ENTITY_TICKER` (also run by the client) pushes the
// entities above an erupting geyser upwards.
pub(crate) fn tick_potent_sulfur(
    level: &mut LevelContext<'_>,
    game_time: i64,
    noxious_gas_cloud: &SimpleParticleType,
    geyser: &Rc<ParticleType<GeyserParticleOptions>>,
) {
    let sulfurs: Vec<_> = level
        .chunks()
        .block_entities
        .iter()
        .filter(|(_, entity)| entity.kind == BlockEntityKind::PotentSulfur)
        .map(|(&pos, entity)| (pos, entity.eruption_tick.unwrap_or(game_time)))
        .collect();
    for (pos, eruption_tick) in sulfurs {
        let state = level.get_block_state(pos);
        let data = level.block_state_table().block_state_data(state);
        if data.id() != "potent_sulfur" {
            continue;
        }
        let Some(ticker) = data
            .properties()
            .get(POTENT_SULFUR_STATE)
            .and_then(client_ticker)
        else {
            continue;
        };
        let due = match ticker {
            ClientTicker::NoxiousGas => game_time % NOXIOUS_GAS_PARTICLE_TICKS == 0,
            ClientTicker::GeyserPlume => (game_time - eruption_tick) % GEYSER_PARTICLE_TICKS == 0,
        };
        if !due {
            continue;
        }
        let Some(source) = find_noxious_gas_source_block(level, pos) else {
            continue;
        };
        match ticker {
            ClientTicker::NoxiousGas => {
                level.add_particle(noxious_gas_cloud, source.center(), DVec3::ZERO);
            }
            ClientTicker::GeyserPlume => {
                let options =
                    GeyserParticleOptions::new(Rc::clone(geyser), water_blocks(pos, source));
                let position = DVec3::new(
                    f64::from(source.x) + 0.5,
                    f64::from(source.y),
                    f64::from(source.z) + 0.5,
                );
                level.add_particle(&options, position, DVec3::ZERO);
            }
        }
    }
}

fn water_blocks(sulfur: BlockPos, source: BlockPos) -> i32 {
    source.y - sulfur.y - 1
}

pub(in crate::world::block) struct PotentSulfurBlock {
    block_data: BlockData,
    sulfur_bubbles: SimpleParticleType,
}

impl PotentSulfurBlock {
    pub(in crate::world::block) fn new(
        block_data: BlockData,
        sulfur_bubbles: SimpleParticleType,
    ) -> Self {
        Self {
            block_data,
            sulfur_bubbles,
        }
    }
}

impl Block for PotentSulfurBlock {
    fn block_data(&self) -> &BlockData {
        &self.block_data
    }

    fn animate_tick(
        &self,
        state: BlockState,
        pos: BlockPos,
        level: &mut LevelContext<'_>,
        random: &mut fastrand::Rng,
    ) {
        let table = level.block_state_table();
        if !matches!(
            table
                .block_state_data(state)
                .properties()
                .get(POTENT_SULFUR_STATE),
            Some("wet" | "dormant" | "erupting" | "continuous")
        ) {
            return;
        }
        let above = BlockPos::new(pos.x, pos.y + 1, pos.z);
        let fluid = table.block_state_data(level.get_block_state(above)).fluid();
        if fluid.kind != FluidKind::Water || fluid.amount != 8 || fluid.falling {
            return;
        }
        for _ in 0..2 {
            let position = DVec3::new(
                f64::from(pos.x) + f64::from(random.f32()),
                f64::from(pos.y + 1) + f64::from(random.f32()),
                f64::from(pos.z) + f64::from(random.f32()),
            );
            level.add_always_visible_particle(&self.sulfur_bubbles, position, DVec3::ZERO);
        }
        // COMPAT: Preserve the callback's sound gate draw; ambient audio is
        // omitted.
        let _sound_gate = random.i32(0..10);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_wet_dormant_erupting_and_continuous_tick_on_the_client() {
        assert_eq!(client_ticker("dry"), None);
        assert_eq!(client_ticker("wet"), Some(ClientTicker::NoxiousGas));
        assert_eq!(client_ticker("dormant"), Some(ClientTicker::NoxiousGas));
        assert_eq!(client_ticker("erupting"), Some(ClientTicker::GeyserPlume));
        assert_eq!(client_ticker("continuous"), Some(ClientTicker::GeyserPlume));
    }

    #[test]
    fn water_blocks_exclude_the_sulfur_and_the_source_block() {
        assert_eq!(
            water_blocks(BlockPos::new(0, 60, 0), BlockPos::new(0, 64, 0)),
            3
        );
    }
}
