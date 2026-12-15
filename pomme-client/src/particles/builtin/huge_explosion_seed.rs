//! Concrete Vanilla HugeExplosionSeed behavior, using the existing NoRender
//! group.

use std::cell::RefCell;
use std::rc::Rc;

use glam::DVec3;

use super::super::particle::{
    Particle, ParticleRef, ParticleState, particle_impl, randomized_motion,
};
use super::super::particle_provider::ParticleProvider;
use super::super::types::{ParticleType, SimpleParticleType};
use crate::util::random_source::RandomSource;
use crate::world::level::LevelContext;

pub struct HugeExplosionSeedParticle {
    state: ParticleState,
    random: fastrand::Rng,
    explosion: SimpleParticleType,
}

impl HugeExplosionSeedParticle {
    fn new(position: DVec3, explosion: Rc<ParticleType<SimpleParticleType>>) -> Self {
        // NoRender's full-motion constructor consumes six OWN floats, no quad
        // draw. Keep that stream for child scatter, separate from LEVEL/ENGINE.
        let mut random = fastrand::Rng::new();
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let mut state = ParticleState::new(position);
        state.velocity = randomized_motion(&mut random, DVec3::ZERO);
        state.lifetime = 8;
        Self {
            state,
            random,
            explosion: SimpleParticleType::new(explosion),
        }
    }
}

impl Particle for HugeExplosionSeedParticle {
    particle_impl!(no_render);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        for _ in 0..6 {
            let x = self.state.position.x + (self.random.f64() - self.random.f64()) * 4.0;
            let y = self.state.position.y + (self.random.f64() - self.random.f64()) * 4.0;
            let z = self.state.position.z + (self.random.f64() - self.random.f64()) * 4.0;
            context.add_particle(
                &self.explosion,
                DVec3::new(x, y, z),
                DVec3::new(
                    f64::from(self.state.age as f32 / self.state.lifetime as f32),
                    0.0,
                    0.0,
                ),
            );
        }
        self.state.age += 1;
        if self.state.age == self.state.lifetime {
            self.remove();
        }
    }
}

pub struct HugeExplosionSeedProvider {
    explosion: Rc<ParticleType<SimpleParticleType>>,
}

impl HugeExplosionSeedProvider {
    pub fn new(explosion: Rc<ParticleType<SimpleParticleType>>) -> Self {
        Self { explosion }
    }
}

impl ParticleProvider<SimpleParticleType> for HugeExplosionSeedProvider {
    fn create_particle(
        &self,
        _options: &SimpleParticleType,
        _world: &mut LevelContext<'_>,
        position: DVec3,
        _auxiliary: DVec3,
        _random: &RandomSource,
    ) -> Option<ParticleRef> {
        Some(Rc::new(RefCell::new(HugeExplosionSeedParticle::new(
            position,
            Rc::clone(&self.explosion),
        ))))
    }
}
