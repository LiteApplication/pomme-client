//! Vanilla `ElderGuardianParticle`: the guardian model that flashes over the
//! screen when an elder guardian curses the player.

use std::cell::RefCell;
use std::rc::Rc;

use glam::DVec3;

use super::super::particle::{Particle, ParticleRef, ParticleState, particle_impl};
use super::super::particle_provider::ParticleProvider;
use super::super::types::SimpleParticleType;
use crate::util::random_source::RandomSource;
use crate::world::level::LevelContext;

const LIFETIME: u32 = 30;

pub struct ElderGuardianParticle {
    state: ParticleState,
}

impl ElderGuardianParticle {
    fn new(position: DVec3) -> Self {
        let mut state = ParticleState::new(position);
        state.gravity = 0.0;
        state.lifetime = LIFETIME;
        Self { state }
    }
}

impl Particle for ElderGuardianParticle {
    particle_impl!(elder_guardians);
}

pub(super) struct ElderGuardianProvider;

impl ParticleProvider<SimpleParticleType> for ElderGuardianProvider {
    fn create_particle(
        &self,
        _options: &SimpleParticleType,
        _world: &mut LevelContext<'_>,
        position: DVec3,
        _auxiliary: DVec3,
        _random: &RandomSource,
    ) -> Option<ParticleRef> {
        Some(Rc::new(RefCell::new(ElderGuardianParticle::new(position))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::particles::render::ParticleRenderType;

    #[test]
    fn particle_lives_thirty_ticks_in_the_elder_guardian_group() {
        let particle = ElderGuardianParticle::new(DVec3::ZERO);
        assert_eq!(particle.get_lifetime(), 30);
        assert_eq!(particle.state.gravity, 0.0);
        assert_eq!(particle.get_group(), ParticleRenderType::ElderGuardians);
        assert!(particle.as_single_quad().is_none());
    }
}
