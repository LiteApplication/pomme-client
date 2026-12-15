//! Vanilla `BaseAshSmokeParticle` with its Ash, WhiteAsh, Smoke, DustPlume and
//! NoxiousGas variants.

use std::rc::Rc;

use glam::DVec3;

use super::super::geyser_base_particle_options::GeyserBaseParticleOptions;
use super::super::particle::{
    Particle, ParticleState, centered_random, particle_impl, randomized_motion,
};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::ParticleLayer;
use super::super::resources::sprite_set::SpriteSet;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::SimpleParticleType;
use crate::util::random_source::RandomSource;
use crate::world::level::LevelContext;

#[derive(Clone, Copy)]
enum AshSmokeVariant {
    Base,
    DustPlume,
    NoxiousGas { fade_out_starting_point: f32 },
}

pub struct BaseAshSmokeParticle {
    state: ParticleState,
    quad: QuadState,
    sprites: Rc<dyn SpriteSet>,
    variant: AshSmokeVariant,
}

struct AshSmokeSettings {
    direction: [f32; 3],
    color_random: f32,
    max_lifetime: u32,
    gravity: f32,
    has_physics: bool,
}

const ASH_SETTINGS: AshSmokeSettings = AshSmokeSettings {
    direction: [0.1, -0.1, 0.1],
    color_random: 0.5,
    max_lifetime: 20,
    gravity: 0.1,
    has_physics: false,
};

const WHITE_ASH_SETTINGS: AshSmokeSettings = AshSmokeSettings {
    color_random: 0.0,
    gravity: 0.0125,
    ..ASH_SETTINGS
};

const SMOKE_SETTINGS: AshSmokeSettings = AshSmokeSettings {
    direction: [0.1, 0.1, 0.1],
    color_random: 0.3,
    max_lifetime: 8,
    gravity: -0.1,
    has_physics: true,
};

const DUST_PLUME_SETTINGS: AshSmokeSettings = AshSmokeSettings {
    direction: [0.7, 0.6, 0.7],
    color_random: 0.5,
    max_lifetime: 7,
    gravity: 0.5,
    has_physics: false,
};

const NOXIOUS_GAS_SETTINGS: AshSmokeSettings = AshSmokeSettings {
    direction: [0.1, 0.1, 0.1],
    color_random: 0.3,
    max_lifetime: 5,
    gravity: -0.02,
    has_physics: true,
};

const GEYSER_BASE_BURST_IMPULSE_FACTOR: f32 = 0.25;
const GEYSER_BASE_SIZE: f32 = 3.0;
const GEYSER_BASE_SIZE_FACTOR: f32 = 0.125;
const GEYSER_BASE_SPAWN_OFFSET_Y: f32 = 0.2;
const GEYSER_BASE_SPAWN_SPREAD: f32 = 0.5;
const GEYSER_BASE_MAX_LIFETIME: f32 = 25.0;
const GEYSER_BASE_FRICTION: f32 = 0.725;

const WHITE_ASH_COLOR: [f32; 3] = [186.0 / 255.0, 177.0 / 255.0, 194.0 / 255.0];

impl BaseAshSmokeParticle {
    fn new(
        position: DVec3,
        auxiliary: DVec3,
        scale: f32,
        sprites: &Rc<dyn SpriteSet>,
        settings: &AshSmokeSettings,
        random: &mut fastrand::Rng,
    ) -> Self {
        let mut state = ParticleState::new(position);
        // The base lifetime is overwritten, but its draw still precedes motion.
        let _base_lifetime = (4.0 / (random.f32() * 0.9 + 0.1)) as u32;
        let mut velocity = randomized_motion(random, DVec3::ZERO);
        let mut quad = QuadState::new(sprites.first(), randomized_quad_size(random));
        let [x, y, z] = settings.direction.map(f64::from);
        velocity *= DVec3::new(x, y, z);
        state.velocity = velocity + auxiliary;
        quad.color = [random.f32() * settings.color_random; 3];
        quad.quad_size *= 0.75 * scale;
        // Java promotes the final float draw before the double denominator.
        state.lifetime = ((f64::from(settings.max_lifetime) / (f64::from(random.f32()) * 0.8 + 0.2)
            * f64::from(scale)) as u32)
            .max(1);
        state.friction = 0.96;
        state.gravity = settings.gravity;
        state.speed_up_when_y_motion_is_blocked = true;
        state.has_physics = settings.has_physics;
        quad.set_sprite_from_age(&state, &**sprites);
        Self {
            state,
            quad,
            sprites: Rc::clone(sprites),
            variant: AshSmokeVariant::Base,
        }
    }

    fn plain(
        position: DVec3,
        auxiliary: DVec3,
        scale: f32,
        sprites: &Rc<dyn SpriteSet>,
        settings: &AshSmokeSettings,
    ) -> Self {
        let mut random = fastrand::Rng::new();
        Self::new(position, auxiliary, scale, sprites, settings, &mut random)
    }

    fn dust_plume(position: DVec3, auxiliary: DVec3, sprites: &Rc<dyn SpriteSet>) -> Self {
        let mut random = fastrand::Rng::new();
        let auxiliary = DVec3::new(auxiliary.x, auxiliary.y + f64::from(0.15_f32), auxiliary.z);
        let mut particle = Self::new(
            position,
            auxiliary,
            1.0,
            sprites,
            &DUST_PLUME_SETTINGS,
            &mut random,
        );
        let color_shift = random.f32() * 0.2;
        particle.quad.color = WHITE_ASH_COLOR.map(|channel| channel - color_shift);
        particle.variant = AshSmokeVariant::DustPlume;
        particle
    }

    fn geyser_base(
        position: DVec3,
        auxiliary: DVec3,
        water_blocks: i32,
        burst_impulse_base: f32,
        sprites: &Rc<dyn SpriteSet>,
        level_random: &RandomSource,
    ) -> Self {
        let burst_impulse =
            burst_impulse_base + GEYSER_BASE_BURST_IMPULSE_FACTOR * water_blocks as f32;
        let size = GEYSER_BASE_SIZE + GEYSER_BASE_SIZE_FACTOR * water_blocks as f32;
        let settings = AshSmokeSettings {
            direction: [burst_impulse; 3],
            color_random: 0.0,
            max_lifetime: 0,
            gravity: 0.0,
            has_physics: true,
        };
        let mut random = fastrand::Rng::new();
        let mut particle = Self::new(position, auxiliary, size, sprites, &settings, &mut random);
        particle.state.friction = GEYSER_BASE_FRICTION;
        particle.quad.color = [1.0; 3];
        particle.state.velocity.y = particle.state.velocity.y.abs();
        let lifetime_factor = 0.8 + 0.2 * level_random.next_float();
        particle.state.lifetime = (GEYSER_BASE_MAX_LIFETIME * lifetime_factor) as u32;
        particle
    }

    fn noxious_gas(position: DVec3, auxiliary: DVec3, sprites: &Rc<dyn SpriteSet>) -> Self {
        const SCALE: f32 = 3.0;
        let mut random = fastrand::Rng::new();
        let mut particle = Self::new(
            position,
            auxiliary,
            SCALE,
            sprites,
            &NOXIOUS_GAS_SETTINGS,
            &mut random,
        );
        particle.quad.color = [1.0; 3];
        particle.state.lifetime =
            (6.0_f64 / (f64::from(random.f32()) * 0.5 + 0.5) * f64::from(SCALE)) as u32;
        particle.variant = AshSmokeVariant::NoxiousGas {
            fade_out_starting_point: particle.state.lifetime as f32 / 2.0,
        };
        particle
    }
}

impl Particle for BaseAshSmokeParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        if matches!(self.variant, AshSmokeVariant::DustPlume) {
            self.state.gravity *= 0.88_f32;
            self.state.friction *= 0.92_f32;
        }
        self.super_tick(context);
        self.quad.set_sprite_from_age(&self.state, &*self.sprites);
        match self.variant {
            AshSmokeVariant::NoxiousGas {
                fade_out_starting_point,
            } if self.state.age as f32 > fade_out_starting_point => {
                let frames_since_fade_out_start = self.state.age as f32 - fade_out_starting_point;
                self.quad.alpha = (self.state.lifetime as f32 - frames_since_fade_out_start)
                    / self.state.lifetime as f32;
            }
            _ => {}
        }
    }
}

impl SingleQuadParticle for BaseAshSmokeParticle {
    quad_impl!();

    fn get_quad_size(&self, partial_tick: f32) -> f32 {
        self.quad.grown_quad_size(&self.state, partial_tick)
    }

    fn get_layer(&self) -> ParticleLayer {
        match self.variant {
            AshSmokeVariant::NoxiousGas { .. } => ParticleLayer::Translucent,
            _ => ParticleLayer::Opaque,
        }
    }
}

type AshSmokeRegistration = SpriteRegistration<SimpleParticleType, BaseAshSmokeParticle>;

pub(in crate::particles) const ASH: AshSmokeRegistration =
    SpriteRegistration::new(|sprites, _, _, position, _, _| {
        BaseAshSmokeParticle::plain(position, DVec3::ZERO, 1.0, sprites, &ASH_SETTINGS)
    });

pub(in crate::particles) const WHITE_ASH: AshSmokeRegistration =
    SpriteRegistration::new(|sprites, _, _, position, _, random| {
        // Six ENGINE floats precede all OWN draws; each product stays double.
        let xa = f64::from(random.next_float()) * -1.9 * f64::from(random.next_float()) * 0.1;
        let ya = f64::from(random.next_float()) * -0.5 * f64::from(random.next_float()) * 0.1 * 5.0;
        let za = f64::from(random.next_float()) * -1.9 * f64::from(random.next_float()) * 0.1;
        let mut particle = BaseAshSmokeParticle::plain(
            position,
            DVec3::new(xa, ya, za),
            1.0,
            sprites,
            &WHITE_ASH_SETTINGS,
        );
        particle.quad.color = WHITE_ASH_COLOR;
        particle
    });

pub(in crate::particles) const SMOKE: AshSmokeRegistration =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, _| {
        BaseAshSmokeParticle::plain(position, auxiliary, 1.0, sprites, &SMOKE_SETTINGS)
    });

pub(in crate::particles) const LARGE_SMOKE: AshSmokeRegistration =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, _| {
        BaseAshSmokeParticle::plain(position, auxiliary, 2.5, sprites, &SMOKE_SETTINGS)
    });

pub(in crate::particles) const WHITE_SMOKE: AshSmokeRegistration =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, _| {
        let mut particle =
            BaseAshSmokeParticle::plain(position, auxiliary, 1.0, sprites, &SMOKE_SETTINGS);
        particle.set_color([0.7294118, 0.69411767, 0.7607843]);
        particle
    });

pub(in crate::particles) const DUST_PLUME: AshSmokeRegistration =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, _| {
        BaseAshSmokeParticle::dust_plume(position, auxiliary, sprites)
    });

pub(in crate::particles) const GEYSER_BASE: SpriteRegistration<
    GeyserBaseParticleOptions,
    BaseAshSmokeParticle,
> = SpriteRegistration::new(|sprites, options, world, position, auxiliary, random| {
    let random_x = position.x + f64::from(centered_random(random, GEYSER_BASE_SPAWN_SPREAD));
    let random_y = position.y
        + f64::from(centered_random(random, GEYSER_BASE_SPAWN_SPREAD))
        + f64::from(GEYSER_BASE_SPAWN_OFFSET_Y);
    let random_z = position.z + f64::from(centered_random(random, GEYSER_BASE_SPAWN_SPREAD));
    BaseAshSmokeParticle::geyser_base(
        DVec3::new(random_x, random_y, random_z),
        auxiliary,
        options.water_blocks(),
        options.burst_impulse_base(),
        sprites,
        world.get_random(),
    )
});

pub(in crate::particles) const NOXIOUS_GAS: AshSmokeRegistration =
    SpriteRegistration::new(|sprites, _, _, position, auxiliary, _| {
        BaseAshSmokeParticle::noxious_gas(position, auxiliary, sprites)
    });

#[cfg(test)]
mod tests {
    use super::super::test_support::fixed_sprites;
    use super::*;

    fn geyser_base(water_blocks: i32, burst_impulse_base: f32) -> BaseAshSmokeParticle {
        BaseAshSmokeParticle::geyser_base(
            DVec3::ZERO,
            DVec3::new(0.0, 0.5, 0.0),
            water_blocks,
            burst_impulse_base,
            &fixed_sprites(),
            &RandomSource::new(),
        )
    }

    #[test]
    fn geyser_base_overrides_the_ash_smoke_defaults() {
        let particle = geyser_base(2, 1.5);
        assert_eq!(particle.state.friction, 0.725);
        assert_eq!(particle.quad.color, [1.0; 3]);
        assert!(particle.state.has_physics);
        assert!(particle.state.speed_up_when_y_motion_is_blocked);
        assert_eq!(particle.state.gravity, 0.0);
        assert!(particle.state.velocity.y >= 0.0);
        assert!((20..=25).contains(&particle.state.lifetime));
    }

    #[test]
    fn geyser_base_grows_with_the_water_blocks() {
        let small = geyser_base(1, 1.5);
        let large = geyser_base(5, 1.5);
        assert!(small.quad.quad_size >= 0.1 * 0.75 * (3.0 + 0.125));
        assert!(small.quad.quad_size < 0.2 * 0.75 * (3.0 + 0.125));
        assert!(large.quad.quad_size >= 0.1 * 0.75 * (3.0 + 0.125 * 5.0));
        assert!(large.quad.quad_size < 0.2 * 0.75 * (3.0 + 0.125 * 5.0));
    }
}
