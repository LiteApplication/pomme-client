//! Concrete Vanilla GustSeed behavior, using the existing NoRender group.

use std::cell::RefCell;
use std::rc::Rc;

use glam::DVec3;

use super::super::particle::{Particle, ParticleRef, ParticleState, particle_impl};
use super::super::particle_provider::ParticleProvider;
use super::super::types::{ParticleType, SimpleParticleType};
use crate::util::random_source::RandomSource;
use crate::world::level::LevelContext;

pub struct GustSeedParticle {
    state: ParticleState,
    random: fastrand::Rng,
    scatter_scale: f64,
    tick_delay: usize,
    gust: SimpleParticleType,
}

impl GustSeedParticle {
    fn new(
        position: DVec3,
        scatter_scale: f64,
        lifetime: usize,
        tick_delay: usize,
        gust: Rc<ParticleType<SimpleParticleType>>,
    ) -> Self {
        // Vanilla also burns a few unused random draws here; the stream is
        // unseeded, so skipping them changes nothing.
        let random = fastrand::Rng::new();
        let mut state = ParticleState::new(position);
        state.lifetime = lifetime as u32;
        Self {
            state,
            random,
            scatter_scale,
            tick_delay,
            gust: SimpleParticleType::new(gust),
        }
    }
}

impl Particle for GustSeedParticle {
    particle_impl!(no_render);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        if (self.state.age as usize).is_multiple_of(self.tick_delay + 1) {
            for _ in 0..3 {
                let x = self.state.position.x
                    + (self.random.f64() - self.random.f64()) * self.scatter_scale;
                let y = self.state.position.y
                    + (self.random.f64() - self.random.f64()) * self.scatter_scale;
                let z = self.state.position.z
                    + (self.random.f64() - self.random.f64()) * self.scatter_scale;
                context.add_particle(
                    &self.gust,
                    DVec3::new(x, y, z),
                    DVec3::new(
                        f64::from(self.state.age as f32 / self.state.lifetime as f32),
                        0.0,
                        0.0,
                    ),
                );
            }
        }
        let expired = self.state.age == self.state.lifetime;
        self.state.age += 1;
        if expired {
            self.remove();
        }
    }
}

pub struct GustSeedProvider {
    scatter_scale: f64,
    lifetime: usize,
    tick_delay: usize,
    gust: Rc<ParticleType<SimpleParticleType>>,
}

impl GustSeedProvider {
    pub fn new(
        scatter_scale: f64,
        lifetime: usize,
        tick_delay: usize,
        gust: Rc<ParticleType<SimpleParticleType>>,
    ) -> Self {
        Self {
            scatter_scale,
            lifetime,
            tick_delay,
            gust,
        }
    }
}

impl ParticleProvider<SimpleParticleType> for GustSeedProvider {
    fn create_particle(
        &self,
        _options: &SimpleParticleType,
        _world: &mut LevelContext<'_>,
        position: DVec3,
        _auxiliary: DVec3,
        _random: &RandomSource,
    ) -> Option<ParticleRef> {
        Some(Rc::new(RefCell::new(GustSeedParticle::new(
            position,
            self.scatter_scale,
            self.lifetime,
            self.tick_delay,
            Rc::clone(&self.gust),
        ))))
    }
}
