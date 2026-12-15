//! Typed particle construction contract.

use std::cell::RefCell;
use std::rc::Rc;

use glam::DVec3;

use super::particle::{Particle, ParticleRef};
use super::resources::particle_resources::SpriteParticleRegistration;
use super::resources::sprite_set::SpriteSet;
use super::types::TypedParticleOptions;
use crate::util::random_source::RandomSource;
use crate::world::level::LevelContext;

/// Typed options, nullable construction, explicit engine RNG. Auxiliary values
/// are provider-defined doubles, not universally a velocity. Instances may
/// own independent random streams; this argument is the engine creation stream.
/// The full context permits synchronous nested spawning. RandomSource borrows
/// only per draw, never across a provider callback.
pub trait ParticleProvider<O: TypedParticleOptions> {
    fn create_particle(
        &self,
        options: &O,
        world: &mut LevelContext<'_>,
        position: DVec3,
        auxiliary: DVec3,
        random: &RandomSource,
    ) -> Option<ParticleRef>;
}

/// Builds a particle from the shared sprite set, the options and the engine
/// creation stream.
pub type SpriteParticleFactory<O, P> =
    fn(&Rc<dyn SpriteSet>, &O, &mut LevelContext<'_>, DVec3, DVec3, &RandomSource) -> P;

type SharedSpriteParticleFactory<O, P> =
    Rc<dyn Fn(&Rc<dyn SpriteSet>, &O, &mut LevelContext<'_>, DVec3, DVec3, &RandomSource) -> P>;

enum Factory<O, P> {
    Plain(SpriteParticleFactory<O, P>),
    Shared(SharedSpriteParticleFactory<O, P>),
}

impl<O, P> Clone for Factory<O, P> {
    fn clone(&self) -> Self {
        match self {
            Self::Plain(factory) => Self::Plain(*factory),
            Self::Shared(factory) => Self::Shared(Rc::clone(factory)),
        }
    }
}

pub struct SpriteProvider<O, P> {
    sprites: Rc<dyn SpriteSet>,
    factory: Factory<O, P>,
}

impl<O: TypedParticleOptions, P: Particle> ParticleProvider<O> for SpriteProvider<O, P> {
    fn create_particle(
        &self,
        options: &O,
        world: &mut LevelContext<'_>,
        position: DVec3,
        auxiliary: DVec3,
        random: &RandomSource,
    ) -> Option<ParticleRef> {
        let particle = match &self.factory {
            Factory::Plain(factory) => {
                factory(&self.sprites, options, world, position, auxiliary, random)
            }
            Factory::Shared(factory) => {
                factory(&self.sprites, options, world, position, auxiliary, random)
            }
        };
        Some(Rc::new(RefCell::new(particle)))
    }
}

pub struct SpriteRegistration<O, P> {
    factory: Factory<O, P>,
}

impl<O, P> SpriteRegistration<O, P> {
    pub const fn new(factory: SpriteParticleFactory<O, P>) -> Self {
        Self {
            factory: Factory::Plain(factory),
        }
    }

    /// For factories that capture state, such as a child particle type.
    pub fn capturing(
        factory: impl Fn(
            &Rc<dyn SpriteSet>,
            &O,
            &mut LevelContext<'_>,
            DVec3,
            DVec3,
            &RandomSource,
        ) -> P
        + 'static,
    ) -> Self {
        Self {
            factory: Factory::Shared(Rc::new(factory)),
        }
    }
}

impl<O: TypedParticleOptions, P: Particle> SpriteParticleRegistration<O>
    for SpriteRegistration<O, P>
{
    fn create(&self, sprite_set: Rc<dyn SpriteSet>) -> Rc<dyn ParticleProvider<O>> {
        Rc::new(SpriteProvider {
            sprites: sprite_set,
            factory: self.factory.clone(),
        })
    }
}
