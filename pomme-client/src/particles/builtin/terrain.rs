use std::cell::RefCell;
use std::rc::Rc;

use glam::DVec3;

use super::super::block_particle_option::BlockParticleOption;
use super::super::particle::{
    Particle, ParticleRef, ParticleState, particle_impl, randomized_motion,
};
use super::super::particle_provider::ParticleProvider;
use super::super::render::ParticleLayer;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, quarter_crop_uv, randomized_quad_size,
};
use crate::position::BlockPos;
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::util::random_source::RandomSource;
use crate::world::level::LevelContext;

pub(crate) struct TerrainParticle {
    state: ParticleState,
    quad: QuadState,
    uo: f32,
    vo: f32,
    layer: ParticleLayer,
}

impl TerrainParticle {
    pub(crate) fn new(
        position: DVec3,
        auxiliary: DVec3,
        sprite: AtlasRegion,
        tint: [f32; 3],
    ) -> Self {
        let mut random = fastrand::Rng::new();
        let mut state = ParticleState::new(position);
        let lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let velocity = randomized_motion(&mut random, auxiliary);
        let mut quad_size = randomized_quad_size(&mut random);
        let mut color = [0.6_f32; 3];
        for (c, t) in color.iter_mut().zip(tint) {
            *c *= t;
        }
        quad_size *= 0.5;
        let uo = random.f32() * 3.0;
        let vo = random.f32() * 3.0;
        let layer = ParticleLayer::by_block_sprite(sprite.translucent);
        state.velocity = velocity;
        state.lifetime = lifetime;
        state.gravity = 1.0;
        let mut quad = QuadState::new(sprite, quad_size);
        quad.color = color;
        Self {
            state,
            quad,
            uo,
            vo,
            layer,
        }
    }
}

impl Particle for TerrainParticle {
    particle_impl!(quad);
}

impl SingleQuadParticle for TerrainParticle {
    quad_impl!();

    fn get_uv(&self) -> [f32; 4] {
        quarter_crop_uv(self.quad.sprite, self.uo, self.vo)
    }

    fn get_layer(&self) -> ParticleLayer {
        self.layer
    }
}

fn create_terrain_particle(
    options: &BlockParticleOption,
    world: &mut LevelContext<'_>,
    position: DVec3,
    auxiliary: DVec3,
) -> Option<TerrainParticle> {
    let state = options.get_state();
    let data = world.block_state_table().block_state_data(state);
    if data.is_air() || matches!(data.id(), "moving_piston" | "barrier" | "structure_void") {
        return None;
    }
    let appearance = world.block_particle_appearance();
    let sprite = appearance.sprite(state);
    let tint = appearance.tint(state, BlockPos::containing(position), world.chunks());
    Some(TerrainParticle::new(position, auxiliary, sprite, tint))
}

pub(super) struct TerrainProvider;

impl ParticleProvider<BlockParticleOption> for TerrainProvider {
    fn create_particle(
        &self,
        options: &BlockParticleOption,
        world: &mut LevelContext<'_>,
        position: DVec3,
        auxiliary: DVec3,
        _random: &RandomSource,
    ) -> Option<ParticleRef> {
        let particle = create_terrain_particle(options, world, position, auxiliary)?;
        Some(Rc::new(RefCell::new(particle)))
    }
}

pub(super) struct CrumblingProvider;

impl ParticleProvider<BlockParticleOption> for CrumblingProvider {
    fn create_particle(
        &self,
        options: &BlockParticleOption,
        world: &mut LevelContext<'_>,
        position: DVec3,
        auxiliary: DVec3,
        random: &RandomSource,
    ) -> Option<ParticleRef> {
        let mut particle = create_terrain_particle(options, world, position, auxiliary)?;
        particle.set_velocity(DVec3::ZERO);
        particle.set_lifetime((random.next_int(10) + 1) as u32);
        Some(Rc::new(RefCell::new(particle)))
    }
}

pub(super) struct DustPillarProvider;

impl ParticleProvider<BlockParticleOption> for DustPillarProvider {
    fn create_particle(
        &self,
        options: &BlockParticleOption,
        world: &mut LevelContext<'_>,
        position: DVec3,
        auxiliary: DVec3,
        random: &RandomSource,
    ) -> Option<ParticleRef> {
        let mut particle = create_terrain_particle(options, world, position, auxiliary)?;
        particle.set_velocity(DVec3::new(
            dust_pillar_gaussian(random) / 30.0,
            auxiliary.y + dust_pillar_gaussian(random) / 2.0,
            dust_pillar_gaussian(random) / 30.0,
        ));
        particle.set_lifetime((random.next_int(20) + 20) as u32);
        Some(Rc::new(RefCell::new(particle)))
    }
}

// COMPAT: uncached polar sampling on ENGINE preserves distribution and draw
// purposes, not Java's Gaussian cache, raw uniform count or seeded sequence.
fn dust_pillar_gaussian(random: &RandomSource) -> f64 {
    loop {
        let v1 = 2.0 * random.next_double() - 1.0;
        let v2 = 2.0 * random.next_double() - 1.0;
        let s = v1 * v1 + v2 * v2;
        if s > 0.0 && s < 1.0 {
            return v1 * (-2.0 * s.ln() / s).sqrt();
        }
    }
}
