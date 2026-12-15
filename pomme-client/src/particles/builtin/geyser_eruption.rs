//! Vanilla `GeyserEruptionParticle`, a no-render emitter of geyser base, plume
//! and poof particles.

use std::cell::RefCell;
use std::rc::Rc;

use glam::DVec3;

use super::super::geyser_base_particle_options::GeyserBaseParticleOptions;
use super::super::geyser_particle_options::GeyserParticleOptions;
use super::super::particle::{Particle, ParticleRef, ParticleState, particle_impl};
use super::super::particle_provider::ParticleProvider;
use super::super::types::ParticleType;
use crate::util::random_source::RandomSource;
use crate::world::level::LevelContext;

const BASE_PARTICLE_FREQUENCY: u32 = 2;
const BASE_PARTICLE_AMOUNT: u32 = 2;
const POOF_PARTICLE_FREQUENCY: u32 = 10;
const POOF_PARTICLE_AMOUNT: u32 = 20;
const BASE_BURST_IMPULSE: f32 = 1.5;
const POOF_BURST_IMPULSE: f32 = 2.0;
const LIFETIME: u32 = 20;
const PLUME_PARTICLES_BASE: i32 = 2;

pub struct GeyserEruptionParticle {
    state: ParticleState,
    water_blocks: i32,
    auxiliary: DVec3,
    plume: GeyserParticleOptions,
    base: GeyserBaseParticleOptions,
    poof: GeyserBaseParticleOptions,
}

impl GeyserEruptionParticle {
    fn new(
        position: DVec3,
        auxiliary: DVec3,
        options: &GeyserParticleOptions,
        provider: &GeyserEruptionProvider,
    ) -> Self {
        let water_blocks = options.water_blocks();
        let mut state = ParticleState::new(position);
        state.lifetime = LIFETIME;
        Self {
            state,
            water_blocks,
            auxiliary,
            plume: GeyserParticleOptions::new(Rc::clone(&provider.plume), water_blocks),
            base: GeyserBaseParticleOptions::new(
                Rc::clone(&provider.base),
                water_blocks,
                BASE_BURST_IMPULSE,
            ),
            poof: GeyserBaseParticleOptions::new(
                Rc::clone(&provider.poof),
                water_blocks,
                POOF_BURST_IMPULSE,
            ),
        }
    }
}

impl Particle for GeyserEruptionParticle {
    particle_impl!(no_render);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.super_tick(context);
        let position = self.state.position;
        if self.state.age.is_multiple_of(BASE_PARTICLE_FREQUENCY) {
            for _ in 0..BASE_PARTICLE_AMOUNT {
                context.add_particle(&self.base, position, self.auxiliary);
            }
        }
        for _ in 0..self.water_blocks.wrapping_add(PLUME_PARTICLES_BASE) {
            context.add_particle(&self.plume, position, self.auxiliary);
        }
        if self.state.age.is_multiple_of(POOF_PARTICLE_FREQUENCY) {
            for _ in 0..POOF_PARTICLE_AMOUNT {
                context.add_particle(&self.poof, position, self.auxiliary);
            }
        }
    }
}

pub struct GeyserEruptionProvider {
    plume: Rc<ParticleType<GeyserParticleOptions>>,
    base: Rc<ParticleType<GeyserBaseParticleOptions>>,
    poof: Rc<ParticleType<GeyserBaseParticleOptions>>,
}

impl GeyserEruptionProvider {
    pub fn new(
        plume: Rc<ParticleType<GeyserParticleOptions>>,
        base: Rc<ParticleType<GeyserBaseParticleOptions>>,
        poof: Rc<ParticleType<GeyserBaseParticleOptions>>,
    ) -> Self {
        Self { plume, base, poof }
    }
}

impl ParticleProvider<GeyserParticleOptions> for GeyserEruptionProvider {
    fn create_particle(
        &self,
        options: &GeyserParticleOptions,
        _world: &mut LevelContext<'_>,
        position: DVec3,
        auxiliary: DVec3,
        _random: &RandomSource,
    ) -> Option<ParticleRef> {
        Some(Rc::new(RefCell::new(GeyserEruptionParticle::new(
            position, auxiliary, options, self,
        ))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resources::resource_id;

    fn provider() -> GeyserEruptionProvider {
        GeyserEruptionProvider::new(
            Rc::new(ParticleType::new(
                resource_id!("minecraft:geyser_plume"),
                true,
            )),
            Rc::new(ParticleType::new(
                resource_id!("minecraft:geyser_base"),
                true,
            )),
            Rc::new(ParticleType::new(
                resource_id!("minecraft:geyser_poof"),
                true,
            )),
        )
    }

    #[test]
    fn eruption_lasts_twenty_ticks_and_forwards_its_water_blocks() {
        let provider = provider();
        let options = GeyserParticleOptions::new(
            Rc::new(ParticleType::new(resource_id!("minecraft:geyser"), true)),
            3,
        );
        let particle = GeyserEruptionParticle::new(
            DVec3::new(1.0, 2.0, 3.0),
            DVec3::new(0.0, 1.0, 0.0),
            &options,
            &provider,
        );
        assert_eq!(particle.state.lifetime, 20);
        assert_eq!(particle.state.velocity, DVec3::ZERO);
        assert_eq!(particle.plume.water_blocks(), 3);
        assert_eq!(particle.base.water_blocks(), 3);
        assert_eq!(particle.base.burst_impulse_base(), 1.5);
        assert_eq!(particle.poof.burst_impulse_base(), 2.0);
    }
}
