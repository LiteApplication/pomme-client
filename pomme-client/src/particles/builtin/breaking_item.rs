//! Vanilla `BreakingItemParticle` with its item, slime, cobweb, snowball and
//! sulfur cube providers.

use std::cell::RefCell;
use std::rc::Rc;

use glam::DVec3;
use pomme_item::ItemStackData;
use pomme_registry::builtin::ItemKind;

use super::super::item_particle_option::ItemParticleOption;
use super::super::particle::{
    Particle, ParticleRef, ParticleState, particle_impl, randomized_motion,
};
use super::super::particle_provider::{ParticleProvider, SpriteRegistration};
use super::super::render::ParticleLayer;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, quarter_crop_uv, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::util::random_source::RandomSource;
use crate::world::level::LevelContext;

const INHERITED_VELOCITY_SCALE: f32 = 0.1;

pub struct BreakingItemParticle {
    state: ParticleState,
    quad: QuadState,
    uo: f32,
    vo: f32,
    layer: ParticleLayer,
}

impl BreakingItemParticle {
    fn new(position: DVec3, sprite: AtlasRegion, layer: ParticleLayer) -> Self {
        let mut random = fastrand::Rng::new();
        let mut state = ParticleState::new(position);
        state.lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        state.velocity = randomized_motion(&mut random, DVec3::ZERO);
        let mut quad = QuadState::new(sprite, randomized_quad_size(&mut random));
        state.gravity = 1.0;
        quad.quad_size /= 2.0;
        let uo = random.f32() * 3.0;
        let vo = random.f32() * 3.0;
        Self {
            state,
            quad,
            uo,
            vo,
            layer,
        }
    }

    fn with_velocity(
        position: DVec3,
        auxiliary: DVec3,
        sprite: AtlasRegion,
        layer: ParticleLayer,
    ) -> Self {
        let mut particle = Self::new(position, sprite, layer);
        particle.state.velocity =
            particle.state.velocity * f64::from(INHERITED_VELOCITY_SCALE) + auxiliary;
        particle
    }
}

impl Particle for BreakingItemParticle {
    particle_impl!(quad);
}

impl SingleQuadParticle for BreakingItemParticle {
    quad_impl!();

    fn get_uv(&self) -> [f32; 4] {
        quarter_crop_uv(self.quad.sprite, self.uo, self.vo)
    }

    fn get_layer(&self) -> ParticleLayer {
        self.layer
    }
}

fn new_item_particle(
    world: &LevelContext<'_>,
    item: &ItemStackData,
    position: DVec3,
    auxiliary: Option<DVec3>,
    random: &RandomSource,
) -> ParticleRef {
    let sprite = world
        .block_particle_appearance()
        .item_particle_sprite(item, random);
    let layer = ParticleLayer::by_item_sprite(sprite.translucent);
    let particle = match auxiliary {
        Some(auxiliary) => BreakingItemParticle::with_velocity(position, auxiliary, sprite, layer),
        None => BreakingItemParticle::new(position, sprite, layer),
    };
    Rc::new(RefCell::new(particle))
}

pub(super) struct ItemProvider;

impl ParticleProvider<ItemParticleOption> for ItemProvider {
    fn create_particle(
        &self,
        options: &ItemParticleOption,
        world: &mut LevelContext<'_>,
        position: DVec3,
        auxiliary: DVec3,
        random: &RandomSource,
    ) -> Option<ParticleRef> {
        Some(new_item_particle(
            world,
            options.get_item(),
            position,
            Some(auxiliary),
            random,
        ))
    }
}

/// Slime, cobweb and snowball providers: a fixed item and no inherited
/// velocity.
pub(super) struct FixedItemProvider {
    item: ItemKind,
}

impl FixedItemProvider {
    pub(super) const SLIME: Self = Self {
        item: ItemKind::SlimeBall,
    };
    pub(super) const COBWEB: Self = Self {
        item: ItemKind::Cobweb,
    };
    pub(super) const SNOWBALL: Self = Self {
        item: ItemKind::Snowball,
    };

    fn stack(&self) -> ItemStackData {
        ItemStackData::new(self.item, 1)
    }
}

impl ParticleProvider<SimpleParticleType> for FixedItemProvider {
    fn create_particle(
        &self,
        _options: &SimpleParticleType,
        world: &mut LevelContext<'_>,
        position: DVec3,
        _auxiliary: DVec3,
        random: &RandomSource,
    ) -> Option<ParticleRef> {
        Some(new_item_particle(
            world,
            &self.stack(),
            position,
            None,
            random,
        ))
    }
}

pub(in crate::particles) const SULFUR_CUBE: SpriteRegistration<
    SimpleParticleType,
    BreakingItemParticle,
> = SpriteRegistration::new(|sprites, _, _, position, _, _| {
    let sprite = sprites.first();
    BreakingItemParticle::new(
        position,
        sprite,
        ParticleLayer::by_particle_sprite(sprite.translucent),
    )
});

#[cfg(test)]
mod tests {
    use super::*;

    fn particle(auxiliary: DVec3) -> BreakingItemParticle {
        BreakingItemParticle::with_velocity(
            DVec3::ZERO,
            auxiliary,
            AtlasRegion::UNIT,
            ParticleLayer::ItemOpaque,
        )
    }

    #[test]
    fn constructor_sets_gravity_and_halves_the_quad() {
        let particle = particle(DVec3::ZERO);
        assert_eq!(particle.state.gravity, 1.0);
        assert!(particle.quad.quad_size <= 0.1);
        assert!(particle.quad.quad_size >= 0.05);
        assert!((0.0..3.0).contains(&particle.uo));
        assert!((0.0..3.0).contains(&particle.vo));
        assert!(particle.state.lifetime >= 4);
    }

    #[test]
    fn auxiliary_velocity_is_added_after_the_scaled_random_motion() {
        let offset = particle(DVec3::new(10.0, 10.0, 10.0));
        assert!(offset.state.velocity.x > 9.0);
        assert!(offset.state.velocity.y > 9.0);
    }

    #[test]
    fn fixed_providers_use_their_items() {
        assert_eq!(FixedItemProvider::SLIME.stack().kind, ItemKind::SlimeBall);
        assert_eq!(FixedItemProvider::COBWEB.stack().kind, ItemKind::Cobweb);
        assert_eq!(FixedItemProvider::SNOWBALL.stack().kind, ItemKind::Snowball);
    }
}
