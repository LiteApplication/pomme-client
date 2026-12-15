//! 26.3 FallingDustParticle, with its own position-only Particle simulation.

use std::cell::RefCell;
use std::rc::Rc;

use glam::DVec3;

use super::super::block_particle_option::BlockParticleOption;
use super::super::particle::{Particle, ParticleRef, ParticleState, particle_impl};
use super::super::particle_provider::ParticleProvider;
use super::super::render::ParticleLayer;
use super::super::resources::particle_resources::SpriteParticleRegistration;
use super::super::resources::sprite_set::SpriteSet;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use crate::util::random_source::RandomSource;
use crate::world::level::LevelContext;

pub struct FallingDustParticle {
    state: ParticleState,
    quad: QuadState,
    rot_speed: f32,
    sprites: Rc<dyn SpriteSet>,
}

impl FallingDustParticle {
    fn new(position: DVec3, color: [f32; 3], sprites: Rc<dyn SpriteSet>) -> Self {
        let sprite = sprites.first();
        // COMPAT: Instance fastrand preserves five OWN draw purposes/order,
        // not Java seeded sequences. No motion-constructor or ENGINE draws.
        let mut random = fastrand::Rng::new();
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let quad_size = randomized_quad_size(&mut random) * 0.67499995_f32;
        let base_lifetime = (32.0_f64 / (f64::from(random.f32()) * 0.8_f64 + 0.2_f64)) as u32;
        let lifetime = (base_lifetime as f32 * 0.9_f32).max(1.0_f32) as u32;
        let mut state = ParticleState::new(position);
        state.lifetime = lifetime;
        let mut quad = QuadState::new(sprite, quad_size);
        quad.color = color;
        let mut particle = Self {
            state,
            quad,
            rot_speed: 0.0,
            sprites: Rc::clone(&sprites),
        };
        particle.set_sprite_from_age(sprites.as_ref());
        particle.rot_speed = (random.f32() - 0.5_f32) * 0.1_f32;
        particle.quad.roll = random.f32() * (std::f64::consts::PI * 2.0) as f32;
        particle
    }
}

impl Particle for FallingDustParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        if !self.state.advance_age() {
            self.remove();
        } else {
            let sprites = Rc::clone(&self.sprites);
            self.set_sprite_from_age(sprites.as_ref());
            self.quad.previous_roll = self.quad.roll;
            self.quad.roll += std::f32::consts::PI * self.rot_speed * 2.0_f32;
            if self.state.on_ground {
                self.quad.previous_roll = 0.0;
                self.quad.roll = 0.0;
            }
            self.move_by(context, self.state.velocity);
            self.state.velocity.y -= f64::from(0.003_f32);
            self.state.velocity.y = self.state.velocity.y.max(f64::from(-0.14_f32));
        }
    }
}

impl SingleQuadParticle for FallingDustParticle {
    quad_impl!();

    fn get_quad_size(&self, partial_tick: f32) -> f32 {
        self.quad.quad_size
            * ((self.state.age as f32 + partial_tick) / self.state.lifetime as f32 * 32.0_f32)
                .clamp(0.0, 1.0)
    }
    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub struct FallingDustProvider {
    sprites: Rc<dyn SpriteSet>,
}

impl ParticleProvider<BlockParticleOption> for FallingDustProvider {
    fn create_particle(
        &self,
        options: &BlockParticleOption,
        world: &mut LevelContext<'_>,
        position: DVec3,
        _auxiliary: DVec3,
        _random: &RandomSource,
    ) -> Option<ParticleRef> {
        let state = world
            .block_state_table()
            .block_state_data(options.get_state());
        if !state.is_air() && state.is_invisible() {
            return None;
        }
        // The source color boundary uses BlockPos::containing(position),
        // flooring even negative coordinates. This temporary palette is
        // position-independent; a real getDustColor/tint/map lookup must
        // receive that floored position.
        let color = falling_dust_color(state.id());
        Some(Rc::new(RefCell::new(FallingDustParticle::new(
            position,
            color,
            Rc::clone(&self.sprites),
        ))))
    }
}

// COMPAT: Approved temporary 26.3 constants by selected-table name, not general
// tint/map-color parity or a verified all-version palette. Fixed getDustColor
// overrides win; powders use DyeColor -> MapColor, not dye texture RGB.
fn falling_dust_color(name: &str) -> [f32; 3] {
    let color: i32 = match name {
        "sand" => 14406560,
        "red_sand" => 11098145,
        "gravel" => -8356741,
        "dragon_egg" => -16777216,
        "anvil" | "chipped_anvil" | "damaged_anvil" => 10987431,
        "suspicious_sand" => 16247203,
        "suspicious_gravel" => 7368816,
        "white_concrete_powder" => 16777215,
        "orange_concrete_powder" => 14188339,
        "magenta_concrete_powder" => 11685080,
        "light_blue_concrete_powder" => 6724056,
        "yellow_concrete_powder" => 15066419,
        "lime_concrete_powder" => 8375321,
        "pink_concrete_powder" => 15892389,
        "gray_concrete_powder" => 5000268,
        "light_gray_concrete_powder" => 10066329,
        "cyan_concrete_powder" => 5013401,
        "purple_concrete_powder" => 8339378,
        "blue_concrete_powder" => 3361970,
        "brown_concrete_powder" => 6704179,
        "green_concrete_powder" => 6717235,
        "red_concrete_powder" => 10040115,
        "black_concrete_powder" => 1644825,
        _ => return [1.0; 3],
    };
    let rgb = color as u32;
    [
        ((rgb >> 16) & 0xff) as f32 / 255.0,
        ((rgb >> 8) & 0xff) as f32 / 255.0,
        (rgb & 0xff) as f32 / 255.0,
    ]
}

pub(in crate::particles) struct FallingDustParticleRegistration;

impl SpriteParticleRegistration<BlockParticleOption> for FallingDustParticleRegistration {
    fn create(
        &self,
        sprite_set: Rc<dyn SpriteSet>,
    ) -> Rc<dyn ParticleProvider<BlockParticleOption>> {
        Rc::new(FallingDustProvider {
            sprites: sprite_set,
        })
    }
}
