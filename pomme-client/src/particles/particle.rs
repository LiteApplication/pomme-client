//! Instance contracts and their mutually recursive, scoped spawn/world bridge.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use glam::DVec3;

use super::render::{ParticleLight, ParticleRenderType};
use super::single_quad_particle::SingleQuadParticle;
use super::types::ParticleLimit;
use crate::physics::aabb::Aabb;
use crate::util::random_source::RandomSource;
use crate::world::level::LevelContext;

/// Proposed Java-reference bridge, not a final storage/performance framework.
/// Clones retain the SAME mutable allocation after enqueue, quota rejection or
/// removal. Removal detaches simulation; it does not invalidate caller
/// identity. Downcast through a held Ref/RefMut guard using as_any/as_any_mut;
/// references must not escape that guard. No Send/Sync requirement or permanent
/// arena key. Callers must release guards before invoking engine operations
/// that may borrow the instance. Resource reload invalidates cached atlas
/// regions even here.
pub type ParticleRef = Rc<RefCell<dyn Particle>>;

/// Vanilla `Particle`'s own fields, with the defaults its constructor and
/// field initializers give.
#[derive(Clone, Debug)]
pub struct ParticleState {
    pub position: DVec3,
    pub previous_position: DVec3,
    pub velocity: DVec3,
    pub bounds: Aabb,
    pub width: f32,
    pub height: f32,
    pub removed: bool,
    pub on_ground: bool,
    pub stopped_by_collision: bool,
    pub has_physics: bool,
    pub gravity: f32,
    pub friction: f32,
    pub speed_up_when_y_motion_is_blocked: bool,
    // Vanilla uses int for age and lifetime; neither goes negative or near
    // i32::MAX here, so u32 behaves the same.
    pub age: u32,
    pub lifetime: u32,
}

impl ParticleState {
    /// `Particle(level, x, y, z)` without its random lifetime draw.
    pub fn new(position: DVec3) -> Self {
        Self {
            position,
            previous_position: position,
            velocity: DVec3::ZERO,
            bounds: bounds_at(position, PARTICLE_SIZE, PARTICLE_SIZE),
            width: PARTICLE_SIZE,
            height: PARTICLE_SIZE,
            removed: false,
            on_ground: false,
            stopped_by_collision: false,
            has_physics: true,
            gravity: 0.0,
            friction: 0.98,
            speed_up_when_y_motion_is_blocked: false,
            age: 0,
            lifetime: 0,
        }
    }

    pub fn set_pos(&mut self, position: DVec3) {
        self.position = position;
        self.bounds = bounds_at(position, self.width, self.height);
    }

    pub fn set_size(&mut self, width: f32, height: f32) {
        if width != self.width || height != self.height {
            self.width = width;
            self.height = height;
            self.bounds = resized_bounds(self.bounds, width, height);
        }
    }

    fn set_location_from_bounds(&mut self) {
        self.position = DVec3::new(
            (self.bounds.min.x + self.bounds.max.x) / 2.0,
            self.bounds.min.y,
            (self.bounds.min.z + self.bounds.max.z) / 2.0,
        );
    }

    /// The age step shared by `Particle.tick` overrides; false once expired.
    pub fn advance_age(&mut self) -> bool {
        self.previous_position = self.position;
        let age = self.age;
        self.age += 1;
        age < self.lifetime
    }

    /// The homing step of `VibrationSignalParticle` and `TrailParticle`: each
    /// tick moves the particle `1 / ticksRemaining` of the way to the target,
    /// which is infinite on the last tick as in vanilla.
    pub fn lerp_towards(&mut self, target: DVec3) {
        let ticks_remaining = i64::from(self.lifetime) - i64::from(self.age);
        let alpha = 1.0 / ticks_remaining as f64;
        self.position += (target - self.position) * alpha;
    }

    /// `Particle.move`.
    pub fn move_by(&mut self, world: &LevelContext<'_>, displacement: DVec3) {
        if self.stopped_by_collision {
            return;
        }
        let allowed = if self.has_physics
            && displacement != DVec3::ZERO
            && displacement.length_squared() < MAXIMUM_COLLISION_VELOCITY_SQUARED
        {
            world.collide(&self.bounds, displacement, self.position.y)
        } else {
            displacement
        };
        if allowed != DVec3::ZERO {
            self.bounds = self.bounds.offset(allowed);
            self.set_location_from_bounds();
        }
        if displacement.y.abs() >= f64::from(1.0e-5_f32) && allowed.y.abs() < f64::from(1.0e-5_f32)
        {
            self.stopped_by_collision = true;
        }
        self.on_ground = displacement.y != allowed.y && displacement.y < 0.0;
        if displacement.x != allowed.x {
            self.velocity.x = 0.0;
        }
        if displacement.z != allowed.z {
            self.velocity.z = 0.0;
        }
    }
}

const PARTICLE_SIZE: f32 = 0.2;
const MAXIMUM_COLLISION_VELOCITY_SQUARED: f64 = 10000.0;

/// Construction belongs to a provider, not a Sized-only trait constructor.
/// Routing (group and optional quota key value) must stay fixed while
/// enqueued/live; other instance state remains customizable through the
/// retained reference.
///
/// Defaults mirror Vanilla `Particle`; implement `state`/`state_mut` (see
/// `particle_impl!`) and override only what the Vanilla subclass overrides.
pub trait Particle: Any {
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn state(&self) -> &ParticleState;
    fn state_mut(&mut self) -> &mut ParticleState;
    /// Rust trait-object bridge for the quad group; Some for SingleQuads,
    /// None for other groups. Does not require every Particle to be a quad.
    fn as_single_quad(&self) -> Option<&dyn SingleQuadParticle>;
    fn get_group(&self) -> ParticleRenderType;

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.super_tick(context);
    }
    /// `Particle.tick`, for overrides that call `super.tick()`.
    fn super_tick(&mut self, context: &mut LevelContext<'_>) {
        if !self.state_mut().advance_age() {
            self.remove();
            return;
        }
        let state = self.state_mut();
        state.velocity.y -= 0.04 * f64::from(state.gravity);
        let velocity = state.velocity;
        self.move_by(context, velocity);
        let state = self.state_mut();
        if state.speed_up_when_y_motion_is_blocked && state.position.y == state.previous_position.y
        {
            state.velocity.x *= 1.1;
            state.velocity.z *= 1.1;
        }
        state.velocity *= f64::from(state.friction);
        if state.on_ground {
            state.velocity.x *= f64::from(0.7_f32);
            state.velocity.z *= f64::from(0.7_f32);
        }
    }
    /// Rust spelling of `move`; applies this instance's collision/physics
    /// rules.
    fn move_by(&mut self, world: &LevelContext<'_>, displacement: DVec3) {
        self.state_mut().move_by(world, displacement);
    }
    fn remove(&mut self) {
        self.state_mut().removed = true;
    }
    fn is_alive(&self) -> bool {
        !self.state().removed
    }
    fn get_particle_limit(&self) -> Option<ParticleLimit> {
        None
    }
    fn get_pos(&self) -> DVec3 {
        self.state().position
    }
    fn set_pos(&mut self, position: DVec3) {
        self.state_mut().set_pos(position);
    }
    fn get_previous_pos(&self) -> DVec3 {
        self.state().previous_position
    }
    fn get_velocity(&self) -> DVec3 {
        self.state().velocity
    }
    fn set_velocity(&mut self, velocity: DVec3) {
        self.state_mut().velocity = velocity;
    }
    /// `Particle.setPower`.
    fn set_power(&mut self, power: f32) {
        let base_y = f64::from(0.1_f32);
        let power = f64::from(power);
        let velocity = &mut self.state_mut().velocity;
        velocity.x *= power;
        velocity.y = (velocity.y - base_y) * power + base_y;
        velocity.z *= power;
    }
    fn get_age(&self) -> u32 {
        self.state().age
    }
    fn get_lifetime(&self) -> u32 {
        self.state().lifetime
    }
    fn set_lifetime(&mut self, lifetime: u32) {
        self.state_mut().lifetime = lifetime;
    }
    fn get_bounding_box(&self) -> Aabb {
        self.state().bounds
    }
    fn set_bounding_box(&mut self, bounds: Aabb) {
        self.state_mut().bounds = bounds;
    }
    fn set_size(&mut self, width: f32, height: f32) {
        self.state_mut().set_size(width, height);
    }
    fn scale(&mut self, factor: f32) {
        self.set_size(PARTICLE_SIZE * factor, PARTICLE_SIZE * factor);
    }
    fn has_physics(&self) -> bool {
        self.state().has_physics
    }
    fn set_has_physics(&mut self, enabled: bool) {
        self.state_mut().has_physics = enabled;
    }
    fn get_light_coords(&self, world: &LevelContext<'_>, _partial_tick: f32) -> ParticleLight {
        world.get_light_coords(self.get_pos())
    }
}

/// Implements the storage-bound `Particle` methods for a struct holding
/// `state: ParticleState` (and `quad: QuadState` for quads).
macro_rules! particle_impl {
    (@common) => {
        fn as_any(&self) -> &dyn ::std::any::Any {
            self
        }

        fn as_any_mut(&mut self) -> &mut dyn ::std::any::Any {
            self
        }

        fn state(&self) -> &$crate::particles::particle::ParticleState {
            &self.state
        }

        fn state_mut(&mut self) -> &mut $crate::particles::particle::ParticleState {
            &mut self.state
        }
    };
    (@quad) => {
        $crate::particles::particle::particle_impl!(@common);

        fn as_single_quad(
            &self,
        ) -> Option<&dyn $crate::particles::single_quad_particle::SingleQuadParticle> {
            Some(self)
        }

        fn get_group(&self) -> $crate::particles::render::ParticleRenderType {
            $crate::particles::render::ParticleRenderType::SingleQuads
        }
    };
    (quad) => {
        $crate::particles::particle::particle_impl!(@quad);

        fn scale(&mut self, factor: f32) {
            self.quad.quad_size *= factor;
            self.state.set_size(0.2 * factor, 0.2 * factor);
        }
    };
    (quad_without_scale) => {
        $crate::particles::particle::particle_impl!(@quad);
    };
    (elder_guardians) => {
        $crate::particles::particle::particle_impl!(@common);

        fn as_single_quad(
            &self,
        ) -> Option<&dyn $crate::particles::single_quad_particle::SingleQuadParticle> {
            None
        }

        fn get_group(&self) -> $crate::particles::render::ParticleRenderType {
            $crate::particles::render::ParticleRenderType::ElderGuardians
        }
    };
    (no_render) => {
        $crate::particles::particle::particle_impl!(@common);

        fn as_single_quad(
            &self,
        ) -> Option<&dyn $crate::particles::single_quad_particle::SingleQuadParticle> {
            None
        }

        fn get_group(&self) -> $crate::particles::render::ParticleRenderType {
            $crate::particles::render::ParticleRenderType::NoRender
        }
    };
}

pub(super) use particle_impl;

pub(super) fn bounds_at(position: DVec3, width: f32, height: f32) -> Aabb {
    let half_width = f64::from(width / 2.0);
    Aabb::new(
        DVec3::new(position.x - half_width, position.y, position.z - half_width),
        DVec3::new(
            position.x + half_width,
            position.y + f64::from(height),
            position.z + half_width,
        ),
    )
}

pub(super) fn resized_bounds(bounds: Aabb, width: f32, height: f32) -> Aabb {
    let min = DVec3::new(
        (bounds.min.x + bounds.max.x - f64::from(width)) / 2.0,
        bounds.min.y,
        (bounds.min.z + bounds.max.z - f64::from(width)) / 2.0,
    );
    Aabb::new(
        min,
        min + DVec3::new(f64::from(width), f64::from(height), f64::from(width)),
    )
}

pub(super) fn move_without_collision(bounds: &mut Aabb, position: &mut DVec3, displacement: DVec3) {
    *bounds = bounds.offset(displacement);
    *position = DVec3::new(
        (bounds.min.x + bounds.max.x) / 2.0,
        bounds.min.y,
        (bounds.min.z + bounds.max.z) / 2.0,
    );
}

/// `(random.nextFloat() - 0.5F) * spread`, the centered jitter the geyser
/// providers and plume spray draw.
pub(super) fn centered_random(random: &RandomSource, spread: f32) -> f32 {
    (random.next_float() - 0.5) * spread
}

pub(super) fn randomized_motion(random: &mut fastrand::Rng, auxiliary: DVec3) -> DVec3 {
    let mut velocity = DVec3::new(
        auxiliary.x + f64::from((random.f32() * 2.0 - 1.0) * 0.4),
        auxiliary.y + f64::from((random.f32() * 2.0 - 1.0) * 0.4),
        auxiliary.z + f64::from((random.f32() * 2.0 - 1.0) * 0.4),
    );
    let speed = f64::from((random.f32() + random.f32() + 1.0) * 0.15);
    // Java promotes these float constants after the f32 random arithmetic.
    velocity = velocity / velocity.length() * speed * f64::from(0.4_f32);
    velocity.y += f64::from(0.1_f32);
    velocity
}
