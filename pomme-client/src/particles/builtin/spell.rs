//! Vanilla `SpellParticle` with its instant, mob effect, plain and witch
//! providers.

use std::rc::Rc;

use glam::DVec3;

use super::super::color_particle_option::ColorParticleOption;
use super::super::particle::{Particle, ParticleState, particle_impl, randomized_motion};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::ParticleLayer;
use super::super::resources::sprite_set::SpriteSet;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::spell_particle_option::SpellParticleOption;
use super::super::types::SimpleParticleType;
use crate::world::level::LevelContext;

const ALPHA_EASING: f32 = 0.05;

pub struct SpellParticle {
    state: ParticleState,
    quad: QuadState,
    sprites: Rc<dyn SpriteSet>,
    original_alpha: f32,
}

impl SpellParticle {
    fn new(
        position: DVec3,
        auxiliary: DVec3,
        sprites: &Rc<dyn SpriteSet>,
        close_to_scoping_player: bool,
    ) -> Self {
        // Vanilla draws the horizontal spread from a static stream shared by
        // every spell particle; an own stream has the same distribution.
        let mut random = fastrand::Rng::new();
        let spread = DVec3::new(0.5 - random.f64(), auxiliary.y, 0.5 - random.f64());
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let mut velocity = randomized_motion(&mut random, spread);
        let mut quad = QuadState::new(sprites.first(), randomized_quad_size(&mut random));
        velocity.y *= f64::from(0.2_f32);
        if auxiliary.x == 0.0 && auxiliary.z == 0.0 {
            velocity.x *= f64::from(0.1_f32);
            velocity.z *= f64::from(0.1_f32);
        }
        quad.quad_size *= 0.75;
        let mut state = ParticleState::new(position);
        state.velocity = velocity;
        state.friction = 0.96;
        state.gravity = -0.1;
        state.speed_up_when_y_motion_is_blocked = true;
        state.has_physics = false;
        state.lifetime = (8.0_f64 / (f64::from(random.f32()) * 0.8 + 0.2)) as u32;
        quad.set_sprite_from_age(&state, &**sprites);
        let mut particle = Self {
            state,
            quad,
            sprites: Rc::clone(sprites),
            original_alpha: 1.0,
        };
        if close_to_scoping_player {
            particle.set_alpha(0.0);
        }
        particle
    }

    fn ease_alpha(&mut self, close_to_scoping_player: bool) {
        if close_to_scoping_player {
            self.quad.alpha = 0.0;
        } else {
            self.quad.alpha += ALPHA_EASING * (self.original_alpha - self.quad.alpha);
        }
    }
}

impl Particle for SpellParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.super_tick(context);
        self.quad.set_sprite_from_age(&self.state, &*self.sprites);
        let close = context.is_close_to_scoping_player(self.state.position);
        self.ease_alpha(close);
    }
}

impl SingleQuadParticle for SpellParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Translucent
    }

    fn set_alpha(&mut self, alpha: f32) {
        self.quad.alpha = alpha;
        self.original_alpha = alpha;
    }
}

pub(in crate::particles) const INSTANT_EFFECT: SpriteRegistration<
    SpellParticleOption,
    SpellParticle,
> = SpriteRegistration::new(|sprites, options, world, position, auxiliary, _| {
    let mut particle = SpellParticle::new(
        position,
        auxiliary,
        sprites,
        world.is_close_to_scoping_player(position),
    );
    particle.set_color(options.rgb());
    particle.set_power(options.get_power());
    particle
});

pub(in crate::particles) const MOB_EFFECT: SpriteRegistration<ColorParticleOption, SpellParticle> =
    SpriteRegistration::new(|sprites, options, world, position, auxiliary, _| {
        let mut particle = SpellParticle::new(
            position,
            auxiliary,
            sprites,
            world.is_close_to_scoping_player(position),
        );
        particle.set_color(options.rgb());
        particle.set_alpha(options.get_alpha());
        particle
    });

pub(in crate::particles) const SPELL: SpriteRegistration<SimpleParticleType, SpellParticle> =
    SpriteRegistration::new(|sprites, _, world, position, auxiliary, _| {
        SpellParticle::new(
            position,
            auxiliary,
            sprites,
            world.is_close_to_scoping_player(position),
        )
    });

pub(in crate::particles) const WITCH: SpriteRegistration<SimpleParticleType, SpellParticle> =
    SpriteRegistration::new(|sprites, _, world, position, auxiliary, random| {
        let mut particle = SpellParticle::new(
            position,
            auxiliary,
            sprites,
            world.is_close_to_scoping_player(position),
        );
        let brightness = random.next_float() * 0.5 + 0.35;
        particle.set_color([brightness, 0.0, brightness]);
        particle
    });

#[cfg(test)]
mod tests {
    use super::super::test_support::fixed_sprites;
    use super::*;

    fn spell(auxiliary: DVec3) -> SpellParticle {
        SpellParticle::new(
            DVec3::new(1.0, 2.0, 3.0),
            auxiliary,
            &fixed_sprites(),
            false,
        )
    }

    #[test]
    fn a_particle_made_near_a_scoping_player_starts_invisible() {
        let particle = SpellParticle::new(DVec3::ZERO, DVec3::ZERO, &fixed_sprites(), true);
        assert_eq!(particle.quad.alpha, 0.0);
        assert_eq!(particle.original_alpha, 0.0);
    }

    #[test]
    fn alpha_hides_near_a_scoping_player_and_eases_back_otherwise() {
        let mut particle = spell(DVec3::ZERO);
        particle.ease_alpha(true);
        assert_eq!(particle.quad.alpha, 0.0);
        particle.ease_alpha(false);
        assert!((particle.quad.alpha - 0.05).abs() < 1.0e-6);
    }

    #[test]
    fn constructor_applies_the_spell_constants() {
        let particle = spell(DVec3::new(0.0, 0.5, 0.0));
        assert_eq!(particle.state.friction, 0.96);
        assert_eq!(particle.state.gravity, -0.1);
        assert!(particle.state.speed_up_when_y_motion_is_blocked);
        assert!(!particle.state.has_physics);
        assert!((8..=40).contains(&particle.state.lifetime));
        assert_eq!(particle.original_alpha, 1.0);
    }

    #[test]
    fn set_alpha_also_sets_the_alpha_it_eases_back_to() {
        let mut particle = spell(DVec3::ZERO);
        particle.set_alpha(0.4);
        assert_eq!(particle.quad.alpha, 0.4);
        assert_eq!(particle.original_alpha, 0.4);
    }

    #[test]
    fn power_scales_the_motion_around_the_upward_bias() {
        let mut particle = spell(DVec3::ZERO);
        let before = particle.state.velocity;
        particle.set_power(0.5);
        let after = particle.state.velocity;
        assert_eq!(after.x, before.x * 0.5);
        assert_eq!(after.z, before.z * 0.5);
        let base_y = f64::from(0.1_f32);
        assert_eq!(after.y, (before.y - base_y) * 0.5 + base_y);
    }
}
