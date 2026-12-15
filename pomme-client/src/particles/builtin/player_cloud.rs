//! Vanilla `PlayerCloudParticle` with its cloud and sneeze providers.

use std::rc::Rc;

use glam::DVec3;

use super::super::particle::{Particle, ParticleState, particle_impl, randomized_motion};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::ParticleLayer;
use super::super::resources::sprite_set::SpriteSet;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::world::level::{LevelContext, NearbyPlayer};

const PLAYER_RANGE: f64 = 2.0;
const PLAYER_PULL: f64 = 0.2;

pub struct PlayerCloudParticle {
    state: ParticleState,
    quad: QuadState,
    sprites: Rc<dyn SpriteSet>,
}

impl PlayerCloudParticle {
    fn new(position: DVec3, auxiliary: DVec3, sprites: &Rc<dyn SpriteSet>) -> Self {
        let mut random = fastrand::Rng::new();
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let velocity = randomized_motion(&mut random, DVec3::ZERO);
        let mut quad = QuadState::new(sprites.first(), randomized_quad_size(&mut random));
        let mut state = ParticleState::new(position);
        state.friction = 0.96;
        state.velocity = velocity * f64::from(0.1_f32) + auxiliary;
        let brightness = 1.0 - random.f32() * 0.3;
        quad.color = [brightness; 3];
        quad.quad_size *= 1.875;
        let base_lifetime = (8.0_f64 / (f64::from(random.f32()) * 0.8 + 0.3)) as i32;
        state.lifetime = (base_lifetime as f32 * 2.5).max(1.0) as u32;
        state.has_physics = false;
        quad.set_sprite_from_age(&state, &**sprites);
        Self {
            state,
            quad,
            sprites: Rc::clone(sprites),
        }
    }
}

impl Particle for PlayerCloudParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.super_tick(context);
        if self.state.removed {
            return;
        }
        self.quad.set_sprite_from_age(&self.state, &*self.sprites);
        if let Some(player) = context.get_nearest_player(self.state.position, PLAYER_RANGE) {
            self.follow_player(player);
        }
    }
}

impl PlayerCloudParticle {
    fn follow_player(&mut self, player: NearbyPlayer) {
        let position = self.state.position;
        if position.y > player.y {
            let y = position.y + (player.y - position.y) * PLAYER_PULL;
            self.state.velocity.y +=
                (player.delta_movement_y - self.state.velocity.y) * PLAYER_PULL;
            self.state.set_pos(position.with_y(y));
        }
    }
}

impl SingleQuadParticle for PlayerCloudParticle {
    quad_impl!();

    fn get_quad_size(&self, partial_tick: f32) -> f32 {
        self.quad.grown_quad_size(&self.state, partial_tick)
    }

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Translucent
    }
}

type PlayerCloudRegistration = SpriteRegistration<SimpleParticleType, PlayerCloudParticle>;

pub(in crate::particles) const CLOUD: PlayerCloudRegistration =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, _| {
        PlayerCloudParticle::new(position, auxiliary, sprites)
    });

pub(in crate::particles) const SNEEZE: PlayerCloudRegistration =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, _| {
        let mut particle = PlayerCloudParticle::new(position, auxiliary, sprites);
        particle.set_color([0.22, 1.0, 0.53]);
        particle.set_alpha(0.4);
        particle
    });

#[cfg(test)]
mod tests {
    use super::super::test_support::fixed_sprites;
    use super::*;

    #[test]
    fn constructor_applies_the_cloud_constants() {
        let aux = DVec3::new(0.0, 0.25, 0.0);
        let particle = PlayerCloudParticle::new(DVec3::ZERO, aux, &fixed_sprites());
        assert_eq!(particle.state.friction, 0.96);
        assert!(!particle.state.has_physics);
        assert!((17..=65).contains(&particle.state.lifetime));
        let brightness = particle.quad.color[0];
        assert!(brightness > 0.7 && brightness <= 1.0);
        assert_eq!(particle.quad.color, [brightness; 3]);
    }

    #[test]
    fn follows_a_player_below_it() {
        let mut particle =
            PlayerCloudParticle::new(DVec3::new(0.0, 5.0, 0.0), DVec3::ZERO, &fixed_sprites());
        particle.state.velocity.y = 1.0;
        particle.follow_player(NearbyPlayer {
            y: 4.0,
            delta_movement_y: -1.0,
        });
        assert!((particle.state.position.y - 4.8).abs() < 1.0e-12);
        assert!((particle.state.velocity.y - 0.6).abs() < 1.0e-12);
        assert_eq!(particle.state.bounds.min.y, particle.state.position.y);
    }

    #[test]
    fn ignores_a_player_above_it() {
        let mut particle =
            PlayerCloudParticle::new(DVec3::new(0.0, 5.0, 0.0), DVec3::ZERO, &fixed_sprites());
        let velocity = particle.state.velocity;
        particle.follow_player(NearbyPlayer {
            y: 6.0,
            delta_movement_y: 1.0,
        });
        assert_eq!(particle.state.position.y, 5.0);
        assert_eq!(particle.state.velocity, velocity);
    }

    #[test]
    fn size_grows_in_over_the_first_thirty_second_of_life() {
        let mut particle = PlayerCloudParticle::new(DVec3::ZERO, DVec3::ZERO, &fixed_sprites());
        particle.state.lifetime = 64;
        particle.quad.quad_size = 1.0;
        assert_eq!(particle.get_quad_size(1.0), 0.5);
        particle.state.age = 2;
        assert_eq!(particle.get_quad_size(0.0), 1.0);
    }
}
