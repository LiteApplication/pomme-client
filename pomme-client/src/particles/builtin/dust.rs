use std::rc::Rc;

use glam::{DVec3, Vec3};

use super::super::dust_color_transition_options::DustColorTransitionOptions;
use super::super::dust_particle_options::DustParticleOptions;
use super::super::particle::{Particle, ParticleState, particle_impl, randomized_motion};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::ParticleLayer;
use super::super::resources::sprite_set::SpriteSet;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use crate::world::level::LevelContext;

pub(crate) struct DustParticle {
    state: ParticleState,
    quad: QuadState,
    sprites: Rc<dyn SpriteSet>,
    color_transition: Option<(Vec3, Vec3)>,
}

impl DustParticle {
    fn new(
        position: DVec3,
        auxiliary: DVec3,
        scale: f32,
        sprites: &Rc<dyn SpriteSet>,
        random: &mut fastrand::Rng,
    ) -> Self {
        // The overwritten base lifetime still consumes the first constructor
        // draw.
        let _base_lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let mut velocity = randomized_motion(random, auxiliary);
        let mut quad = QuadState::new(sprites.first(), randomized_quad_size(random));
        velocity *= f64::from(0.1_f32);
        quad.quad_size *= 0.75_f32 * scale;
        let base_lifetime = (8.0_f64 / (random.f64() * 0.8_f64 + 0.2_f64)) as u32;
        let mut state = ParticleState::new(position);
        state.velocity = velocity;
        state.lifetime = (base_lifetime as f32 * scale).max(1.0_f32) as u32;
        state.friction = 0.96_f32;
        state.speed_up_when_y_motion_is_blocked = true;
        quad.set_sprite_from_age(&state, &**sprites);
        Self {
            state,
            quad,
            sprites: Rc::clone(sprites),
            color_transition: None,
        }
    }

    fn randomize_color(random: &mut fastrand::Rng, color: Vec3, base_factor: f32) -> Vec3 {
        let mut channel = |value: f32| (random.f32() * 0.2_f32 + 0.8_f32) * value * base_factor;
        Vec3::new(channel(color.x), channel(color.y), channel(color.z))
    }
}

impl Particle for DustParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.super_tick(context);
        self.quad.set_sprite_from_age(&self.state, &*self.sprites);
    }
}

impl SingleQuadParticle for DustParticle {
    quad_impl!();

    fn get_render_color(&self, partial_tick: f32) -> [f32; 3] {
        let Some((from, to)) = self.color_transition else {
            return self.quad.color;
        };
        let amount =
            (self.state.age as f32 + partial_tick) / (self.state.lifetime as f32 + 1.0_f32);
        std::array::from_fn(|i| (to[i] - from[i]).mul_add(amount, from[i]))
    }

    fn get_quad_size(&self, partial_tick: f32) -> f32 {
        self.quad.grown_quad_size(&self.state, partial_tick)
    }

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

pub(in crate::particles) const DUST: SpriteRegistration<DustParticleOptions, DustParticle> =
    SpriteRegistration::new(|sprites, options, _, position, auxiliary, _| {
        let mut random = fastrand::Rng::new();
        let mut particle = DustParticle::new(
            position,
            auxiliary,
            options.get_scale(),
            sprites,
            &mut random,
        );
        let base_factor = random.f32() * 0.4_f32 + 0.6_f32;
        let color = DustParticle::randomize_color(&mut random, options.get_color(), base_factor);
        particle.quad.color = color.to_array();
        particle
    });

pub(in crate::particles) const DUST_COLOR_TRANSITION: SpriteRegistration<
    DustColorTransitionOptions,
    DustParticle,
> = SpriteRegistration::new(|sprites, options, _, position, auxiliary, _| {
    let mut random = fastrand::Rng::new();
    let mut particle = DustParticle::new(
        position,
        auxiliary,
        options.get_scale(),
        sprites,
        &mut random,
    );
    let base_factor = random.f32() * 0.4_f32 + 0.6_f32;
    let from = DustParticle::randomize_color(&mut random, options.get_from_color(), base_factor);
    let to = DustParticle::randomize_color(&mut random, options.get_to_color(), base_factor);
    particle.color_transition = Some((from, to));
    particle
});
