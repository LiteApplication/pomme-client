//! Vanilla `FireworkParticles.SparkParticle` with its provider, and the
//! `OverlayParticle` of `FlashProvider`. The `Starter` that configures sparks
//! is in `firework_starter`.

use std::cell::RefCell;
use std::rc::Rc;

use glam::DVec3;

use super::super::argb;
use super::super::color_particle_option::ColorParticleOption;
use super::super::particle::{Particle, ParticleState, particle_impl};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::{ParticleLayer, ParticleLight, ParticleView, QuadParticleRenderState};
use super::super::resources::sprite_set::SpriteSet;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, extract_camera_quad, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::physics::movement::mth_sin;
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::world::level::LevelContext;

const FADE_RATE: f32 = 0.2;

pub struct SparkParticle {
    state: ParticleState,
    quad: QuadState,
    sprites: Rc<dyn SpriteSet>,
    trail: bool,
    twinkle: bool,
    fade: Option<[f32; 3]>,
}

fn unpack_rgb(rgb: i32) -> [f32; 3] {
    let rgb = rgb as u32;
    [argb::red(rgb), argb::green(rgb), argb::blue(rgb)]
}

fn fade_towards(color: [f32; 3], fade: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|channel| color[channel] + (fade[channel] - color[channel]) * FADE_RATE)
}

impl SparkParticle {
    fn new(position: DVec3, auxiliary: DVec3, sprites: Rc<dyn SpriteSet>) -> Self {
        let sprite = sprites.first();
        let mut random = fastrand::Rng::new();
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as i32;
        let quad_size = randomized_quad_size(&mut random) * 0.75_f32;
        let lifetime = (48 + random.i32(0..12)) as u32;
        let mut state = ParticleState::new(position);
        state.velocity = auxiliary;
        state.lifetime = lifetime;
        state.gravity = 0.1;
        state.friction = 0.91;
        let mut particle = Self {
            state,
            quad: QuadState::new(sprite, quad_size),
            sprites: Rc::clone(&sprites),
            trail: false,
            twinkle: false,
            fade: None,
        };
        particle.set_sprite_from_age(sprites.as_ref());
        particle
    }

    pub(super) fn set_trail(&mut self, trail: bool) {
        self.trail = trail;
    }

    pub(super) fn set_twinkle(&mut self, twinkle: bool) {
        self.twinkle = twinkle;
    }

    /// `SimpleAnimatedParticle.setColor(int)`.
    pub(super) fn set_rgb(&mut self, rgb: i32) {
        self.quad.color = unpack_rgb(rgb);
    }

    /// `SimpleAnimatedParticle.setFadeColor`.
    pub(super) fn set_fade_color(&mut self, rgb: i32) {
        self.fade = Some(unpack_rgb(rgb));
    }

    fn drops_trail(&self) -> bool {
        self.trail
            && self.state.age < self.state.lifetime / 2
            && (self.state.age + self.state.lifetime).is_multiple_of(2)
    }

    fn trail_child(&self) -> Self {
        let mut child = Self::new(self.state.position, DVec3::ZERO, Rc::clone(&self.sprites));
        child.quad.alpha = 0.99_f32;
        child.quad.color = self.quad.color;
        child.state.age = child.state.lifetime / 2;
        child.fade = self.fade;
        child.twinkle = self.twinkle;
        child
    }

    fn twinkle_visible(&self) -> bool {
        let (age, lifetime) = (self.state.age, self.state.lifetime);
        !self.twinkle || age < lifetime / 3 || ((age + lifetime) / 3).is_multiple_of(2)
    }
}

impl Particle for SparkParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.super_tick(context);
        self.quad.set_sprite_from_age(&self.state, &*self.sprites);
        // SimpleAnimatedParticle continues even on the base removal tick.
        if self.state.age > self.state.lifetime / 2 {
            self.quad.alpha = 1.0_f32
                - (self.state.age as f32 - (self.state.lifetime / 2) as f32)
                    / self.state.lifetime as f32;
            if let Some(fade) = self.fade {
                self.quad.color = fade_towards(self.quad.color, fade);
            }
        }
        if self.drops_trail() {
            context
                .particle_engine()
                .add(Rc::new(RefCell::new(self.trail_child())));
        }
    }

    fn get_light_coords(&self, _world: &LevelContext<'_>, _partial_tick: f32) -> ParticleLight {
        ParticleLight {
            block: 240,
            sky: 240,
        }
    }
}

impl SingleQuadParticle for SparkParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Translucent
    }

    fn extract(
        &self,
        world: &LevelContext<'_>,
        view: &ParticleView<'_>,
        output: &mut Vec<QuadParticleRenderState>,
    ) {
        if self.twinkle_visible() {
            extract_camera_quad(self, world, view, output);
        }
    }
}

pub(in crate::particles) const SPARK: SpriteRegistration<SimpleParticleType, SparkParticle> =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, _| {
        let mut particle = SparkParticle::new(position, auxiliary, Rc::clone(sprites));
        particle.set_alpha(0.99_f32);
        particle
    });

const OVERLAY_LIFETIME: u32 = 4;
const OVERLAY_SIZE: f32 = 7.1;
const OVERLAY_BASE_ALPHA: f32 = 0.6;

pub struct OverlayParticle {
    state: ParticleState,
    quad: QuadState,
}

impl OverlayParticle {
    fn new(position: DVec3, sprite: AtlasRegion) -> Self {
        let mut random = fastrand::Rng::new();
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let mut state = ParticleState::new(position);
        state.lifetime = OVERLAY_LIFETIME;
        Self {
            state,
            quad: QuadState::new(sprite, randomized_quad_size(&mut random)),
        }
    }

    fn age_phase(&self, partial_tick: f32) -> f32 {
        self.state.age as f32 + partial_tick - 1.0
    }
}

impl Particle for OverlayParticle {
    particle_impl!(quad);
}

impl SingleQuadParticle for OverlayParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Translucent
    }

    fn get_quad_size(&self, partial_tick: f32) -> f32 {
        OVERLAY_SIZE * mth_sin(self.age_phase(partial_tick) * 0.25_f32 * std::f32::consts::PI)
    }

    fn get_alpha(&self, partial_tick: f32) -> f32 {
        OVERLAY_BASE_ALPHA - self.age_phase(partial_tick) * 0.25_f32 * 0.5_f32
    }
}

pub(in crate::particles) const FLASH: SpriteRegistration<ColorParticleOption, OverlayParticle> =
    SpriteRegistration::new(|sprites, options, _, position, _, random| {
        let mut particle = OverlayParticle::new(position, sprites.get_random(random));
        particle.set_color(options.rgb());
        particle
    });

#[cfg(test)]
mod tests {
    use super::super::test_support::fixed_sprites;
    use super::*;

    fn spark() -> SparkParticle {
        SparkParticle::new(DVec3::ZERO, DVec3::ZERO, fixed_sprites())
    }

    #[test]
    fn spark_lives_48_to_59_ticks_and_falls_slowly() {
        let spark = spark();
        assert!((48..60).contains(&spark.state.lifetime));
        assert_eq!(spark.state.gravity, 0.1);
        assert_eq!(spark.state.friction, 0.91);
    }

    #[test]
    fn rgb_unpacks_each_channel() {
        let mut spark = spark();
        spark.set_rgb(0xFF_80_00);
        assert_eq!(spark.quad.color, [1.0, 128.0 / 255.0, 0.0]);
        spark.set_fade_color(0x00_00_FF);
        assert_eq!(spark.fade, Some([0.0, 0.0, 1.0]));
    }

    #[test]
    fn fading_moves_a_fifth_of_the_way() {
        assert_eq!(
            fade_towards([1.0, 0.0, 0.5], [0.0, 1.0, 0.5]),
            [0.8, 0.2, 0.5]
        );
    }

    #[test]
    fn only_a_trailing_spark_in_its_first_half_drops_on_even_ticks() {
        let mut spark = spark();
        spark.state.lifetime = 50;
        spark.state.age = 10;
        assert!(!spark.drops_trail());
        spark.set_trail(true);
        assert!(spark.drops_trail());
        spark.state.age = 11;
        assert!(!spark.drops_trail());
        spark.state.age = 26;
        assert!(!spark.drops_trail());
    }

    #[test]
    fn trail_child_inherits_look_and_starts_half_aged() {
        let mut parent = spark();
        parent.set_trail(true);
        parent.set_twinkle(true);
        parent.set_rgb(0x10_20_30);
        parent.set_fade_color(0x40_50_60);
        parent.state.position = DVec3::new(1.0, 2.0, 3.0);
        parent.state.velocity = DVec3::ONE;
        let child = parent.trail_child();
        assert_eq!(child.state.position, parent.state.position);
        assert_eq!(child.state.velocity, DVec3::ZERO);
        assert_eq!(child.state.age, child.state.lifetime / 2);
        assert_eq!(child.quad.alpha, 0.99);
        assert_eq!(child.quad.color, parent.quad.color);
        assert_eq!(child.fade, parent.fade);
        assert!(child.twinkle);
        assert!(!child.trail);
    }

    #[test]
    fn twinkle_blinks_from_a_third_of_the_life() {
        let mut spark = spark();
        spark.state.lifetime = 60;
        spark.set_twinkle(true);
        spark.state.age = 19;
        assert!(spark.twinkle_visible());
        spark.state.age = 21;
        assert!(!spark.twinkle_visible());
        spark.state.age = 25;
        assert!(spark.twinkle_visible());
        spark.set_twinkle(false);
        spark.state.age = 20;
        assert!(spark.twinkle_visible());
    }

    #[test]
    fn overlay_lives_four_ticks_and_peaks_at_the_second() {
        let particle = OverlayParticle::new(DVec3::ZERO, AtlasRegion::UNIT);
        assert_eq!(particle.state.lifetime, 4);
        assert_eq!(particle.get_quad_size(1.0), 0.0);
        assert!(particle.get_quad_size(3.0) > 0.0);
    }

    #[test]
    fn overlay_alpha_fades_by_an_eighth_per_tick() {
        let mut particle = OverlayParticle::new(DVec3::ZERO, AtlasRegion::UNIT);
        particle.state.age = 1;
        assert_eq!(particle.get_alpha(0.0), 0.6);
        particle.state.age = 3;
        assert_eq!(particle.get_alpha(0.0), 0.6 - 2.0 * 0.25 * 0.5);
    }
}
