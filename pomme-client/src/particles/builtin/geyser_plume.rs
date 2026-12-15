//! Vanilla `GeyserPlumeParticle`: a column of water that is thrown up, slows
//! under a gravity that grows with height and then falls for a few ticks.

use std::rc::Rc;

use glam::DVec3;

use super::super::geyser_particle_options::GeyserParticleOptions;
use super::super::particle::{
    Particle, ParticleState, centered_random, particle_impl, randomized_motion,
};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::ParticleLayer;
use super::super::resources::sprite_set::SpriteSet;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use crate::util::random_source::RandomSource;
use crate::world::level::LevelContext;

const INITIAL_PROPULSION_FACTOR: f32 = 1.45;
const GRAVITY_EXPONENT: f64 = 3.0;
const GRADUAL_GRAVITY_FACTOR: f32 = 0.12;
const INITIAL_SPRAY_SPREAD: f32 = 0.2;
const REMAINING_TICKS_AFTER_REACHING_MAX_HEIGHT: u32 = 5;
const MIN_SCALE_FACTOR: f32 = 2.0;
const MAX_SCALE_FACTOR: f32 = 3.0;
const PLUME_HEIGHT_PER_WATER_BLOCK: i32 = 5;
const LIFETIME_PER_PLUME_HEIGHT: i32 = 5;
const SINGLE_WATER_BLOCK_PROPULSION: f32 = 1.5;
const SPAWN_SPREAD: f32 = 0.2;

pub struct GeyserPlumeParticle {
    state: ParticleState,
    quad: QuadState,
    sprites: Rc<dyn SpriteSet>,
    start_y: f64,
    max_y: f64,
    initial_propulsion: f32,
    horizontal_spray_x: f32,
    horizontal_spray_z: f32,
    min_size: f32,
    max_size: f32,
    done: bool,
}

impl GeyserPlumeParticle {
    fn new(
        position: DVec3,
        auxiliary: DVec3,
        water_blocks: i32,
        sprites: &Rc<dyn SpriteSet>,
        level_random: &RandomSource,
    ) -> Self {
        let mut random = fastrand::Rng::new();
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let mut state = ParticleState::new(position);
        state.velocity = randomized_motion(&mut random, auxiliary);
        let quad_size = randomized_quad_size(&mut random);
        let plume_height = PLUME_HEIGHT_PER_WATER_BLOCK.wrapping_mul(water_blocks.max(1));
        state.speed_up_when_y_motion_is_blocked = true;
        state.lifetime = plume_height.wrapping_mul(LIFETIME_PER_PLUME_HEIGHT).max(0) as u32;
        state.velocity.y = 0.0;
        let max_y = position.y + f64::from(plume_height) - 1.0;
        let horizontal_spray_x = centered_random(level_random, INITIAL_SPRAY_SPREAD);
        let horizontal_spray_z = centered_random(level_random, INITIAL_SPRAY_SPREAD);
        state.friction = 1.0;
        let initial_propulsion = (if water_blocks == 1 {
            SINGLE_WATER_BLOCK_PROPULSION
        } else {
            1.0
        }) * plume_height as f32
            * INITIAL_PROPULSION_FACTOR;
        state.gravity = -initial_propulsion;
        let initially_randomized_size = quad_size * 0.75;
        let min_size = initially_randomized_size * (MIN_SCALE_FACTOR + plume_height as f32 / 8.0);
        let max_size = initially_randomized_size * (MAX_SCALE_FACTOR + plume_height as f32 / 8.0);
        let mut quad = QuadState::new(sprites.first(), min_size);
        quad.set_sprite_from_age(&state, &**sprites);
        Self {
            state,
            quad,
            sprites: Rc::clone(sprites),
            start_y: position.y,
            max_y,
            initial_propulsion,
            horizontal_spray_x,
            horizontal_spray_z,
            min_size,
            max_size,
            done: false,
        }
    }

    fn y_progress_linear(&self) -> f64 {
        ((self.state.position.y - self.start_y) / (self.max_y - self.start_y)).clamp(0.0, 1.0)
    }
}

impl Particle for GeyserPlumeParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.super_tick(context);
        if !self.done
            && (self.state.velocity.y < 0.0
                || self.state.position.y > self.max_y
                || self.state.position.y == self.state.previous_position.y)
        {
            self.state.lifetime = self
                .state
                .lifetime
                .min(self.state.age + REMAINING_TICKS_AFTER_REACHING_MAX_HEIGHT);
            self.state.friction = 0.0;
            self.done = true;
        }
        let y_progress_linear = self.y_progress_linear();
        let y_progress_exponential = y_progress_linear.powf(GRAVITY_EXPONENT);
        self.state.gravity =
            self.initial_propulsion * y_progress_exponential as f32 * GRADUAL_GRAVITY_FACTOR;
        self.state.velocity.x = y_progress_linear * f64::from(self.horizontal_spray_x);
        self.state.velocity.z = y_progress_linear * f64::from(self.horizontal_spray_z);
        self.quad.set_sprite_from_age(&self.state, &*self.sprites);
        self.quad.quad_size =
            self.min_size + (y_progress_linear * f64::from(self.max_size - self.min_size)) as f32;
    }
}

impl SingleQuadParticle for GeyserPlumeParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) const GEYSER_PLUME: SpriteRegistration<
    GeyserParticleOptions,
    GeyserPlumeParticle,
> = SpriteRegistration::new(|sprites, options, world, position, auxiliary, random| {
    let random_x = position.x + f64::from(centered_random(random, SPAWN_SPREAD));
    let random_y = position.y + f64::from(random.next_float());
    let random_z = position.z + f64::from(centered_random(random, SPAWN_SPREAD));
    GeyserPlumeParticle::new(
        DVec3::new(random_x, random_y, random_z),
        auxiliary,
        options.water_blocks(),
        sprites,
        world.get_random(),
    )
});

#[cfg(test)]
mod tests {
    use super::super::test_support::fixed_sprites;
    use super::*;

    fn plume(water_blocks: i32) -> GeyserPlumeParticle {
        GeyserPlumeParticle::new(
            DVec3::new(0.0, 64.0, 0.0),
            DVec3::ZERO,
            water_blocks,
            &fixed_sprites(),
            &RandomSource::new(),
        )
    }

    #[test]
    fn plume_height_scales_lifetime_and_ceiling() {
        let particle = plume(2);
        assert_eq!(particle.state.lifetime, 50);
        assert_eq!(particle.max_y, 64.0 + 10.0 - 1.0);
        assert_eq!(particle.start_y, 64.0);
        assert_eq!(particle.state.velocity.y, 0.0);
        assert_eq!(particle.state.friction, 1.0);
        assert!(particle.state.speed_up_when_y_motion_is_blocked);
    }

    #[test]
    fn non_positive_water_blocks_still_make_a_one_block_plume() {
        assert_eq!(plume(0).state.lifetime, 25);
        assert_eq!(plume(-4).max_y, 64.0 + 5.0 - 1.0);
    }

    #[test]
    fn a_single_water_block_gets_the_extra_propulsion() {
        let single = plume(1);
        assert_eq!(single.initial_propulsion, 1.5 * 5.0 * 1.45);
        assert_eq!(single.state.gravity, -single.initial_propulsion);
        assert_eq!(plume(2).initial_propulsion, 10.0 * 1.45);
    }

    #[test]
    fn size_grows_from_the_minimum_with_the_plume_height() {
        let particle = plume(1);
        assert_eq!(particle.quad.quad_size, particle.min_size);
        assert!(particle.max_size > particle.min_size);
        let ratio = (3.0 + 5.0 / 8.0) / (2.0 + 5.0 / 8.0);
        assert!((particle.max_size / particle.min_size - ratio).abs() < 1.0e-5);
    }

    #[test]
    fn progress_is_clamped_to_the_plume() {
        let mut particle = plume(1);
        assert_eq!(particle.y_progress_linear(), 0.0);
        particle.state.position.y = 66.0;
        assert_eq!(particle.y_progress_linear(), 0.5);
        particle.state.position.y = 100.0;
        assert_eq!(particle.y_progress_linear(), 1.0);
        particle.state.position.y = 0.0;
        assert_eq!(particle.y_progress_linear(), 0.0);
    }
}
