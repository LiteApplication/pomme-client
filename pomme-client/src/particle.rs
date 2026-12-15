//! Legacy item particles with their shared terrain-style initializer.

use glam::{DVec3, dvec3};

use crate::physics::aabb::Aabb;
use crate::physics::block_shape::CollisionContext;
use crate::physics::collision::resolve_collision;
use crate::position::ChunkPos;
use crate::renderer::ParticleQuad;
use crate::renderer::chunk::atlas::{AtlasRegion, AtlasUVMap};
use crate::renderer::chunk::block_lighter::{self, LightLevels, WorldLight};
use crate::renderer::pipelines::particle::MAX_PARTICLE_QUADS as MAX_PARTICLES;
use crate::world::block::BlockStateTable;
use crate::world::chunk::ChunkStore;

/// Vanilla `ParticleGroup.RESERVOIR_START` — above this, new particles are
/// probabilistically dropped.
const RESERVOIR_START: usize = 12288;
/// Vanilla `Particle.MAXIMUM_COLLISION_VELOCITY_SQUARED` (100²).
const MAX_COLLISION_VELOCITY_SQ: f64 = 10000.0;
/// Terrain particles use the default 0.2-wide, 0.2-tall bounding box.
const HALF_WIDTH: f64 = 0.1;

enum Kind {
    /// `TerrainParticle` / `BreakingItemParticle`: collision physics,
    /// world-lit, fixed sprite, opaque layer.
    Terrain,
    /// `SmokeParticle` (a `BaseAshSmokeParticle`): collision physics,
    /// world-lit, an 8-frame animation by age, opaque layer, and a quad that
    /// grows over its first 1/32 of life.
    Smoke,
    /// `FlameParticle` (a `RisingParticle`): no collision, a fixed sprite,
    /// a quad that shrinks over its life and block light that rises with it,
    /// opaque layer.
    Flame,
}

pub struct Particle {
    kind: Kind,
    /// Bounding-box bottom-center, like vanilla `Particle.setPos`.
    pos: DVec3,
    /// The bounding box's place while `pos` is off it: `RisingParticle`
    /// moves the position but not the box, and the first `move` goes on
    /// from the box.
    box_pos: Option<DVec3>,
    prev_pos: DVec3,
    vel: DVec3,
    age: i32,
    lifetime: i32,
    on_ground: bool,
    stopped_by_collision: bool,
    /// Vanilla `Particle.gravity` and `friction`.
    gravity: f64,
    friction: f64,
    /// Vanilla `Particle.speedUpWhenYMotionIsBlocked`.
    speed_up_when_y_blocked: bool,
    /// Vanilla `quadSize`; the billboard spans twice this.
    size: f32,
    u0: f32,
    u1: f32,
    v0: f32,
    v1: f32,
    color: [f32; 3],
    alpha: f32,
}

impl Particle {
    /// Vanilla `Particle`'s 4-argument constructor with `SingleQuadParticle`'s
    /// quad size, white and opaque; each kind's constructor sets the rest.
    fn base(kind: Kind, pos: DVec3, vel: DVec3) -> Self {
        Self {
            kind,
            pos,
            box_pos: None,
            prev_pos: pos,
            vel,
            age: 0,
            lifetime: (4.0 / (fastrand::f32() * 0.9 + 0.1)) as i32,
            on_ground: false,
            stopped_by_collision: false,
            gravity: 0.0,
            friction: 0.98,
            speed_up_when_y_blocked: false,
            size: 0.1 * (fastrand::f32() * 0.5 + 0.5) * 2.0,
            u0: 0.0,
            u1: 0.0,
            v0: 0.0,
            v1: 0.0,
            color: [1.0; 3],
            alpha: 1.0,
        }
    }

    /// The velocity of vanilla's 7-argument `Particle` constructor: `xa` plus
    /// up to 0.4 of jitter an axis, rescaled to a random speed, then 0.1 up.
    fn jittered_velocity(xa: DVec3) -> DVec3 {
        let jitter = || (fastrand::f64() * 2.0 - 1.0) * 0.4;
        let dir = xa + DVec3::new(jitter(), jitter(), jitter());
        let speed = (fastrand::f64() + fastrand::f64() + 1.0) * 0.15;
        let mut vel = dir / dir.length() * speed * 0.4;
        vel.y += 0.1;
        vel
    }

    /// Vanilla `FlameParticle` as `FlameParticle.Provider` makes it:
    /// `RisingParticle`'s constructor over the 7-argument `Particle` one,
    /// with the spawn velocity added to a hundredth of the jittered one.
    fn flame(pos: DVec3, velocity: DVec3, frame: &AtlasRegion) -> Self {
        let vel = Self::jittered_velocity(velocity) * 0.01 + velocity;
        let drift = || f64::from((fastrand::f32() - fastrand::f32()) * 0.05);
        let mut p = Self::base(Kind::Flame, pos, vel);
        p.box_pos = Some(pos);
        p.pos += DVec3::new(drift(), drift(), drift());
        p.friction = f64::from(0.96_f32);
        p.lifetime = (8.0 / (f64::from(fastrand::f32()) * 0.8 + 0.2)) as i32 + 4;
        p.set_sprite(frame);
        p
    }

    /// Vanilla `TerrainParticle` constructor chain: the 7-argument velocity,
    /// then the terrain gravity, halved quad size and random quarter sub-tile.
    fn terrain(pos: DVec3, velocity_arg: DVec3, region: AtlasRegion, color: [f32; 3]) -> Self {
        let mut p = Self::base(Kind::Terrain, pos, Self::jittered_velocity(velocity_arg));
        p.gravity = 1.0;
        p.size /= 2.0;
        p.color = color;
        // Random quarter sub-tile of the block sprite. The u0/u1 flip is
        // vanilla (`getU0` samples uo+1, `getU1` samples uo).
        let sprite_u = |f: f32| region.u_min + f * (region.u_max - region.u_min);
        let sprite_v = |f: f32| region.v_min + f * (region.v_max - region.v_min);
        let uo = fastrand::f32() * 3.0;
        let vo = fastrand::f32() * 3.0;
        p.u0 = sprite_u((uo + 1.0) / 4.0);
        p.u1 = sprite_u(uo / 4.0);
        p.v0 = sprite_v(vo / 4.0);
        p.v1 = sprite_v((vo + 1.0) / 4.0);
        p
    }

    /// Vanilla `SmokeParticle` as `SmokeParticle.Provider` makes it (scale
    /// 1, or 2.5 for `LargeSmokeParticle`): `BaseAshSmokeParticle` over the
    /// 7-argument `Particle`
    /// constructor, its velocity scaled to 10% plus the spawn velocity.
    fn smoke(pos: DVec3, velocity: DVec3, frames: &[AtlasRegion; 8], scale: f32) -> Self {
        let vel = Self::jittered_velocity(DVec3::ZERO) * 0.1 + velocity;
        let mut p = Self::base(Kind::Smoke, pos, vel);
        p.gravity = f64::from(-0.1f32);
        p.friction = f64::from(0.96f32);
        p.speed_up_when_y_blocked = true;
        let grey = fastrand::f32() * 0.3;
        p.color = [grey; 3];
        p.size *= 0.75 * scale;
        p.lifetime =
            ((8.0 / (f64::from(fastrand::f32()) * 0.8 + 0.2) * f64::from(scale)) as i32).max(1);
        p.set_sprite(&frames[p.sprite_index(frames.len())]);
        p
    }

    /// Vanilla `SpriteSet.get(age, lifetime)`: the frame `age` of `lifetime`
    /// falls on, out of `count`.
    fn sprite_index(&self, count: usize) -> usize {
        self.age as usize * (count - 1) / self.lifetime as usize
    }

    /// Vanilla `SingleQuadParticle.setSprite`.
    fn set_sprite(&mut self, frame: &AtlasRegion) {
        self.u0 = frame.u_min;
        self.u1 = frame.u_max;
        self.v0 = frame.v_min;
        self.v1 = frame.v_max;
    }

    /// Vanilla `getQuadSize(partialTick)`.
    fn quad_size(&self, partial_tick: f32) -> f32 {
        match self.kind {
            Kind::Smoke => {
                self.size
                    * ((self.age as f32 + partial_tick) / self.lifetime as f32 * 32.0)
                        .clamp(0.0, 1.0)
            }
            Kind::Flame => {
                let progress = (self.age as f32 + partial_tick) / self.lifetime as f32;
                self.size * (1.0 - progress * progress * 0.5)
            }
            Kind::Terrain => self.size,
        }
    }

    /// Vanilla `getLightCoords`, read each frame at the current position.
    fn light(&self, world: &WorldLight) -> LightLevels {
        // `Particle.getLightCoords`: sky light alone outside loaded chunks.
        let at = self.pos.floor().as_ivec3();
        let loaded = world
            .chunks
            .get_chunk(&ChunkPos::new(at.x.div_euclid(16), at.z.div_euclid(16)))
            .is_some();
        if loaded {
            block_lighter::light_coords(world, at.to_array())
        } else {
            LightLevels::new(15, 0)
        }
    }

    /// `getLightCoords` as the shaders read it: a flame adds block light as
    /// it ages (`LightCoordsUtil.addSmoothBlockEmission`).
    fn light_lane(&self, world: &WorldLight, partial_tick: f32) -> f32 {
        let levels = self.light(world);
        match self.kind {
            Kind::Flame => {
                let progress = (self.age as f32 + partial_tick) / self.lifetime as f32;
                let emitted = (progress.clamp(0.0, 1.0) * SMOOTH_LIGHT_MAX).trunc();
                let block = (f32::from(levels.block()) * 16.0 + emitted).min(SMOOTH_LIGHT_MAX);
                levels.lane() - f32::from(levels.block()) * 16.0 + block
            }
            _ => levels.lane(),
        }
    }

    /// Vanilla `BreakingItemParticle`: the base-constructor velocity (zero
    /// argument, jitter only) scaled to 10%, plus the spawn velocity. Shares
    /// the halved quad size and quarter sub-tile sampling with terrain.
    fn breaking_item(pos: DVec3, velocity: DVec3, region: AtlasRegion) -> Self {
        let mut p = Self::terrain(pos, DVec3::ZERO, region, [1.0; 3]);
        p.vel = p.vel * 0.1 + velocity;
        p
    }

    /// One particle of a thrown egg's or snowball's break.
    fn item_break(pos: DVec3, kind: ItemBreak, region: AtlasRegion) -> Self {
        match kind {
            ItemBreak::Item(spread) => {
                let jitter = || (f64::from(fastrand::f32()) - 0.5) * spread;
                Self::breaking_item(pos, dvec3(jitter(), jitter(), jitter()), region)
            }
            // `BreakingItemParticle`'s short constructor, without the 0.1.
            ItemBreak::Snowball => Self::terrain(pos, DVec3::ZERO, region, [1.0; 3]),
        }
    }

    /// Vanilla `Particle.tick`. Returns false when the particle expires.
    fn tick(
        &mut self,
        chunks: &ChunkStore,
        block_state_table: BlockStateTable,
        sprites: &ParticleSprites,
    ) -> bool {
        self.prev_pos = self.pos;
        if self.age >= self.lifetime {
            return false;
        }
        self.age += 1;
        self.vel.y -= 0.04 * self.gravity;
        match self.kind {
            Kind::Terrain | Kind::Smoke => self.move_with_collision(chunks, block_state_table),
            // `FlameParticle.move` skips collision entirely.
            Kind::Flame => {
                self.pos = self.box_pos.take().unwrap_or(self.pos) + self.vel;
            }
        }
        if self.speed_up_when_y_blocked && self.pos.y == self.prev_pos.y {
            self.vel.x *= 1.1;
            self.vel.z *= 1.1;
        }
        self.vel *= self.friction;
        if self.on_ground {
            self.vel.x *= 0.7;
            self.vel.z *= 0.7;
        }
        match self.kind {
            Kind::Terrain | Kind::Flame => {}
            // `BaseAshSmokeParticle.tick`: `setSpriteFromAge`.
            Kind::Smoke => {
                self.set_sprite(&sprites.generic[self.sprite_index(sprites.generic.len())])
            }
        }
        true
    }

    /// Vanilla `Particle.move`.
    fn move_with_collision(&mut self, chunks: &ChunkStore, block_state_table: BlockStateTable) {
        if self.stopped_by_collision {
            return;
        }
        let orig = self.vel;
        let mut delta = orig;
        if delta != DVec3::ZERO && delta.length_squared() < MAX_COLLISION_VELOCITY_SQ {
            let aabb = Aabb::from_center(self.pos, HALF_WIDTH, HALF_WIDTH);
            (delta, _) = resolve_collision(
                crate::physics::collision::CollisionWorld::new(chunks, block_state_table),
                aabb,
                orig.into(),
                0.0,
                false,
                &CollisionContext::position(self.pos.y),
            );
        }
        self.pos += delta;
        if orig.y.abs() >= 1e-5 && delta.y.abs() < 1e-5 {
            self.stopped_by_collision = true;
        }
        self.on_ground = orig.y != delta.y && orig.y < 0.0;
        if orig.x != delta.x {
            self.vel.x = 0.0;
        }
        if orig.z != delta.z {
            self.vel.z = 0.0;
        }
    }
}

/// The brightest smooth light coordinate of one channel.
const SMOOTH_LIGHT_MAX: f32 = 240.0;

/// Frame order from `assets/minecraft/particles/smoke.json`:
/// frame 0 is `generic_7` and the animation walks toward `generic_0`.
pub const GENERIC_SPRITES: [&str; 8] = [
    "particle/generic_7",
    "particle/generic_6",
    "particle/generic_5",
    "particle/generic_4",
    "particle/generic_3",
    "particle/generic_2",
    "particle/generic_1",
    "particle/generic_0",
];

/// `assets/minecraft/particles/flame.json`'s only texture.
pub const FLAME_SPRITE: &str = "particle/flame";

/// Every sprite a particle animation samples, for the atlas to pack: a set
/// missing here draws as nothing.
pub fn atlas_sprites<'a>() -> impl Iterator<Item = &'a str> {
    [GENERIC_SPRITES.as_slice(), &[FLAME_SPRITE]]
        .into_iter()
        .flatten()
        .copied()
}

/// The frames of each sprite set the particle kinds sample.
#[derive(Clone, Copy)]
struct ParticleSprites {
    generic: [AtlasRegion; 8],
    flame: AtlasRegion,
}

/// `LargeSmokeParticle`'s scale over `SmokeParticle.Provider`'s.
const LARGE_SMOKE_SCALE: f32 = 2.5;

/// Particle kinds the legacy store draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ServerParticleKind {
    /// `ParticleTypes.SMOKE`.
    Smoke,
    /// `ParticleTypes.LARGE_SMOKE`.
    LargeSmoke,
    /// `ParticleTypes.FLAME`.
    Flame,
}

/// The sprite an item particle of `kind` draws.
// TODO: vanilla picks the sprite from the stack's item model
// (`BreakingItemParticle.ItemParticleProvider.getSprite`).
pub fn item_particle_texture(kind: pomme_registry::builtin::ItemKind) -> String {
    format!(
        "item/{}",
        crate::player::inventory::item_resource_name(kind)
    )
}

/// `ThrownEgg.handleEntityEvent`'s per-axis velocity range.
pub const EGG_BREAK_SPREAD: f64 = 0.08;

/// What a thrown egg's or snowball's break (`handleEntityEvent(3)`) spawns.
#[derive(Clone, Copy, Debug)]
pub enum ItemBreak {
    /// `ParticleTypes.ITEM`, with up to this much random velocity per axis.
    Item(f64),
    /// `ParticleTypes.ITEM_SNOWBALL`, for a snowball without an item.
    Snowball,
}

pub struct ParticleStore {
    particles: Vec<Particle>,
    /// Spawned this tick; drained after live particles tick, so a particle's
    /// first physics tick is the tick after it spawns (vanilla
    /// `ParticleEngine.particlesToAdd`).
    pending: Vec<Particle>,
    uv_map: AtlasUVMap,
    sprites: ParticleSprites,
}

impl ParticleStore {
    pub fn new(uv_map: AtlasUVMap) -> Self {
        let sprites = ParticleSprites {
            generic: GENERIC_SPRITES.map(|k| uv_map.get_region(k)),
            flame: uv_map.get_region(FLAME_SPRITE),
        };
        Self {
            particles: Vec::new(),
            pending: Vec::new(),
            uv_map,
            sprites,
        }
    }

    /// `texture`'s atlas region, if the atlas has it.
    fn item_region(&self, texture: &str) -> Option<AtlasRegion> {
        self.uv_map
            .has_region(texture)
            .then(|| self.uv_map.get_region(texture))
    }

    /// Vanilla `LivingEntity.spawnItemParticles`: item crumbs thrown from the
    /// mouth along the look direction while eating.
    pub fn add_item_use_particles(
        &mut self,
        count: u32,
        texture: &str,
        eye_pos: DVec3,
        x_rot_deg: f32,
        y_rot_deg: f32,
    ) {
        let Some(region) = self.item_region(texture) else {
            return;
        };
        let x_rot = -(x_rot_deg as f64).to_radians();
        let y_rot = -(y_rot_deg as f64).to_radians();
        for _ in 0..count {
            let p = dvec3(
                (fastrand::f64() - 0.5) * 0.3,
                -fastrand::f64() * 0.6 - 0.3,
                0.6,
            );
            let p = rot_y(rot_x(p, x_rot), y_rot) + eye_pos;
            self.push(Particle::breaking_item(
                p,
                crumb_velocity(x_rot, y_rot),
                region,
            ));
        }
    }

    /// Vanilla `handleEntityEvent(3)` on a `ThrownEgg` or `Snowball`: eight
    /// particles of `texture` at the projectile.
    pub fn add_thrown_item_break_particles(
        &mut self,
        texture: &str,
        pos: DVec3,
        kind: ItemBreak,
        camera_pos: DVec3,
    ) {
        let Some(region) = self.item_region(texture) else {
            return;
        };
        if beyond_particle_range(camera_pos, pos) {
            return;
        }
        for _ in 0..8 {
            self.push(Particle::item_break(pos, kind, region));
        }
    }

    /// Vanilla `Fox.handleEntityEvent(45)`: eight crumbs of the food in its
    /// mouth, half its look vector ahead of its feet.
    pub fn add_fox_eating_particles(
        &mut self,
        texture: &str,
        pos: DVec3,
        look: crate::entity::components::LookDirection,
        camera_pos: DVec3,
    ) {
        let Some(region) = self.item_region(texture) else {
            return;
        };
        let x_rot = -f64::from(look.x_rot_rad());
        let y_rot = -f64::from(look.y_rot_rad());
        let ahead = look.as_vec().as_dvec3() / 2.0;
        let p = dvec3(pos.x + ahead.x, pos.y, pos.z + ahead.z);
        if beyond_particle_range(camera_pos, p) {
            return;
        }
        for _ in 0..8 {
            self.push(Particle::breaking_item(
                p,
                crumb_velocity(x_rot, y_rot),
                region,
            ));
        }
    }

    /// Vanilla `Panda.addEatingParticles`: six crumbs of the held item in
    /// front of the head. `ClientLevel.addParticle` culls each past 32 blocks.
    #[allow(clippy::too_many_arguments)]
    pub fn add_panda_eating_particles(
        &mut self,
        texture: &str,
        pos: DVec3,
        eye_y: f64,
        x_rot_deg: f32,
        y_rot_deg: f32,
        body_y_rot_deg: f32,
        camera_pos: DVec3,
    ) {
        let Some(region) = self.item_region(texture) else {
            return;
        };
        let rand = || f64::from(fastrand::f32());
        let x_rot = f64::from(-x_rot_deg.to_radians());
        let y_rot = f64::from(-y_rot_deg.to_radians());
        let body_rot = f64::from(-body_y_rot_deg.to_radians());
        for _ in 0..6 {
            let v = dvec3(
                (rand() - 0.5) * 0.1,
                rand() * 0.1 + 0.1,
                (rand() - 0.5) * 0.1,
            );
            let v = rot_y(rot_x(v, x_rot), y_rot);
            let p = dvec3(
                (rand() - 0.5) * 0.8,
                -rand() * 0.6 - 0.3,
                1.0 + (rand() - 0.5) * 0.4,
            );
            let p = rot_y(p, body_rot) + dvec3(pos.x, eye_y + 1.0, pos.z);
            if beyond_particle_range(camera_pos, p) {
                continue;
            }
            self.push(Particle::breaking_item(
                p,
                dvec3(v.x, v.y + 0.05, v.z),
                region,
            ));
        }
    }

    /// `BaseSpawner.clientTick`'s and `LevelEventHandler` case 2004's pair of
    /// smoke and flame at `pos`.
    pub fn add_spawner_particles(&mut self, pos: DVec3, camera_pos: DVec3) {
        for kind in [ServerParticleKind::Smoke, ServerParticleKind::Flame] {
            self.add_server_particle(kind, false, pos, DVec3::ZERO, camera_pos);
        }
    }

    /// Vanilla `ClientLevel.doAddParticle`. Pomme reports
    /// `ParticleStatus::All` in client information, so the MINIMAL/DECREASED
    /// branches are unreachable and only the 32-block camera cull applies.
    pub fn add_server_particle(
        &mut self,
        kind: ServerParticleKind,
        override_limiter: bool,
        pos: DVec3,
        vel: DVec3,
        camera_pos: DVec3,
    ) {
        if !override_limiter && beyond_particle_range(camera_pos, pos) {
            return;
        }
        match kind {
            ServerParticleKind::Smoke => {
                self.push(Particle::smoke(pos, vel, &self.sprites.generic, 1.0))
            }
            ServerParticleKind::LargeSmoke => self.push(Particle::smoke(
                pos,
                vel,
                &self.sprites.generic,
                LARGE_SMOKE_SCALE,
            )),
            ServerParticleKind::Flame => self.push(Particle::flame(pos, vel, &self.sprites.flame)),
        }
    }

    /// Vanilla `ParticleGroup` caps: hard limit plus probabilistic rejection
    /// once the reservoir fills.
    fn push(&mut self, particle: Particle) {
        let count = self.particles.len() + self.pending.len();
        if count >= MAX_PARTICLES {
            return;
        }
        if count >= RESERVOIR_START {
            let free = (MAX_PARTICLES - count) as f32 / 4096.0;
            if fastrand::f32() >= free * free {
                return;
            }
        }
        self.pending.push(particle);
    }

    pub fn clear(&mut self) {
        self.particles.clear();
        self.pending.clear();
    }

    pub fn tick(&mut self, chunks: &ChunkStore, block_state_table: BlockStateTable) {
        let sprites = &self.sprites;
        self.particles
            .retain_mut(|p| p.tick(chunks, block_state_table, sprites));
        self.particles.append(&mut self.pending);
    }

    /// Quad positions are anchor-relative, subtracted in f64 (see
    /// `Camera::anchor`).
    pub fn extract(
        &self,
        partial_tick: f32,
        anchor: DVec3,
        world: &WorldLight,
    ) -> Vec<ParticleQuad> {
        self.particles
            .iter()
            .map(|p| {
                let pos = (p.prev_pos.lerp(p.pos, partial_tick as f64) - anchor).as_vec3();
                let channel = |c: f32| (c * 255.0).round() as u8;
                ParticleQuad {
                    pos: pos.into(),
                    size: p.quad_size(partial_tick),
                    u0: p.u0,
                    u1: p.u1,
                    v0: p.v0,
                    v1: p.v1,
                    color: u32::from_le_bytes([
                        channel(p.color[0]),
                        channel(p.color[1]),
                        channel(p.color[2]),
                        (p.alpha * 255.0).round() as u8,
                    ]),
                    light: p.light_lane(world, partial_tick),
                    translucent: false,
                }
            })
            .collect()
    }
}

/// `LevelRenderer.addParticleInternal`'s 32-block camera cull.
fn beyond_particle_range(camera_pos: DVec3, pos: DVec3) -> bool {
    camera_pos.distance_squared(pos) > 1024.0
}

/// `java.util.Random.nextGaussian` from the global stream.
pub(crate) fn next_gaussian() -> f64 {
    crate::util::next_gaussian_from(fastrand::f64)
}

/// The velocity vanilla throws item crumbs with: a small random push up and
/// sideways, turned by the eater's `x_rot` and `y_rot` (radians, negated).
fn crumb_velocity(x_rot: f64, y_rot: f64) -> DVec3 {
    let d = dvec3(
        (fastrand::f64() - 0.5) * 0.1,
        fastrand::f64() * 0.1 + 0.1,
        0.0,
    );
    rot_y(rot_x(d, x_rot), y_rot) + dvec3(0.0, 0.05, 0.0)
}

/// Vanilla `Vec3.xRot`: rotation about the X axis.
fn rot_x(v: DVec3, angle: f64) -> DVec3 {
    let (sin, cos) = angle.sin_cos();
    dvec3(v.x, v.y * cos - v.z * sin, v.y * sin + v.z * cos)
}

/// Vanilla `Vec3.yRot`: rotation about the Y axis.
fn rot_y(v: DVec3, angle: f64) -> DVec3 {
    let (sin, cos) = angle.sin_cos();
    dvec3(v.x * cos + v.z * sin, v.y, -v.x * sin + v.z * cos)
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashMap, HashSet};
    use std::rc::Rc;
    use std::sync::Arc;

    use super::*;
    use crate::particles::{
        MappedParticleResources, ParticleAtlasSprites, ParticleDescription, ParticleEngine,
        ParticleLight, ParticleResources, ParticleTypes, PreparedParticleDescriptions,
        SimpleParticleType, register_builtin_providers,
    };
    use crate::renderer::chunk::atlas::{AtlasInputs, TextureAtlas};
    use crate::renderer::chunk::mesher::Colormap;
    use crate::resources::managers::ReloadableResourceManager;
    use crate::resources::pack_resources::PackType;
    use crate::resources::resource_id;
    use crate::util::random_source::RandomSource;
    use crate::world::block::block_colors::BlockColors;
    use crate::world::block::block_registry::BlockRegistry;
    use crate::world::block::particle_appearance::BlockParticleAppearance;
    use crate::world::level::{LevelContext, ParticleStatus};

    #[test]
    fn particles_take_vanilla_light_coords() {
        let chunks = ChunkStore::new(8);
        let world = WorldLight {
            chunks: &chunks,
            table: BlockStateTable::native(),
        };
        let region = AtlasRegion::UNIT;
        let terrain = Particle::terrain(DVec3::new(0.5, 64.0, 0.5), DVec3::ZERO, region, [1.0; 3]);
        // No chunk loaded: `Particle.getLightCoords`' sky-only fallback.
        assert_eq!(terrain.light(&world), LightLevels::new(15, 0));
        let smoke = Particle::smoke(DVec3::new(0.5, 64.0, 0.5), DVec3::ZERO, &[region; 8], 1.0);
        assert_eq!(smoke.light(&world), LightLevels::new(15, 0));
        let types = ParticleTypes::new().unwrap();
        let mut resources = MappedParticleResources::new();
        register_builtin_providers(&types, &mut resources);
        let resources = Rc::new(resources);
        let mut engine = ParticleEngine::new(Rc::clone(&resources));
        let sprite = resource_id!("minecraft:glitter_7");
        resources.apply(
            PreparedParticleDescriptions {
                descriptions: BTreeMap::from([(
                    types.end_rod.info().name().clone(),
                    ParticleDescription {
                        textures: vec![sprite.clone()],
                    },
                )]),
            },
            &ParticleAtlasSprites::new(BTreeMap::from([(sprite, region)]), region),
            &mut || engine.clear_particles(),
        );
        let random = RandomSource::new();
        let engine_access = engine.engine_access();
        let registry = BlockRegistry::native();
        let colors = BlockColors::new(
            Arc::new(Colormap::fallback()),
            Arc::new(Colormap::fallback()),
            Arc::new(Colormap::fallback()),
        );
        let biome_climate = HashMap::new();
        let manager = ReloadableResourceManager::new(PackType::ClientResources);
        let inputs = AtlasInputs::prepare(&manager).unwrap();
        let atlas = TextureAtlas::build_cpu(&inputs, &HashSet::new(), &HashSet::new(), None).uv_map;
        let appearance =
            BlockParticleAppearance::new(registry.render_view(), &atlas, &colors, &biome_climate);
        let mut level = LevelContext::new(
            &chunks,
            &appearance,
            registry.tags(),
            DVec3::ZERO,
            ParticleStatus::All,
            &random,
            engine_access.as_ref(),
        );
        let options = SimpleParticleType::new(Rc::clone(&types.end_rod));
        let end_rod = engine
            .create_particle(&mut level, &options, DVec3::ZERO, DVec3::ZERO)
            .unwrap();
        assert_eq!(
            end_rod.borrow().get_light_coords(&level, 0.0),
            ParticleLight {
                block: 240,
                sky: 240
            }
        );
    }

    /// `ParticleTypes.ITEM` scales the base velocity by 0.1 before adding the
    /// spread; `ITEM_SNOWBALL` keeps it whole.
    #[test]
    fn a_thrown_item_break_takes_its_providers_velocity() {
        // The base velocity's bounds (`Particle`'s constructor): 0.18 across,
        // -0.08 to 0.28 up.
        let within = |v: DVec3, scale: f64, spread: f64| {
            let reach = 0.18 * scale + spread / 2.0;
            v.x.abs() <= reach
                && v.z.abs() <= reach
                && (-0.08 * scale - spread / 2.0..=0.28 * scale + spread / 2.0).contains(&v.y)
        };
        let region = AtlasRegion::UNIT;
        let mut snowball_rose = false;
        for _ in 0..200 {
            let egg = Particle::item_break(DVec3::ZERO, ItemBreak::Item(EGG_BREAK_SPREAD), region);
            assert!(within(egg.vel, 0.1, EGG_BREAK_SPREAD), "{}", egg.vel);
            let item = Particle::item_break(DVec3::ZERO, ItemBreak::Item(0.0), region);
            assert!(within(item.vel, 0.1, 0.0), "{}", item.vel);
            let snowball = Particle::item_break(DVec3::ZERO, ItemBreak::Snowball, region);
            assert!(within(snowball.vel, 1.0, 0.0), "{}", snowball.vel);
            snowball_rose |= snowball.vel.y > 0.05;
        }
        assert!(snowball_rose);
    }

    /// Distinguishable frames, `u_min` being the frame's index.
    fn numbered_frames<const N: usize>() -> [AtlasRegion; N] {
        std::array::from_fn(|i| AtlasRegion {
            u_min: i as f32,
            ..AtlasRegion::UNIT
        })
    }

    fn sprites() -> ParticleSprites {
        ParticleSprites {
            generic: numbered_frames(),
            flame: AtlasRegion::UNIT,
        }
    }

    #[test]
    fn a_flame_rises_shrinking_and_brightening() {
        let chunks = ChunkStore::new(8);
        let world = WorldLight {
            chunks: &chunks,
            table: BlockStateTable::native(),
        };
        let sprites = sprites();
        let mut flame = Particle::flame(DVec3::new(0.5, 64.0, 0.5), DVec3::ZERO, &sprites.flame);
        assert!((4..=44).contains(&flame.lifetime));
        let young = (flame.quad_size(0.0), flame.light_lane(&world, 0.0));
        assert_eq!(young.0, flame.size);
        assert_eq!(young.1, LightLevels::new(15, 0).lane());
        flame.age = flame.lifetime;
        let old = (flame.quad_size(0.0), flame.light_lane(&world, 0.0));
        assert_eq!(old.0, flame.size * 0.5);
        assert_eq!(old.1, LightLevels::new(15, 0).lane() + SMOOTH_LIGHT_MAX);
    }

    #[test]
    fn a_flame_loses_its_spawn_nudge_on_its_first_move() {
        let chunks = ChunkStore::new(8);
        let sprites = sprites();
        let start = DVec3::new(0.5, 64.0, 0.5);
        let mut flame = Particle::flame(start, DVec3::ZERO, &sprites.flame);
        assert_eq!(flame.prev_pos, start);
        let vel = flame.vel;
        flame.tick(&chunks, BlockStateTable::native(), &sprites);
        assert_eq!(flame.pos, start + vel);
    }

    /// `LargeSmokeParticle`: the smoke at 2.5 times the size, living as
    /// much longer.
    #[test]
    fn large_smoke_is_smoke_two_and_a_half_times_over() {
        for _ in 0..200 {
            let p = Particle::smoke(
                DVec3::ZERO,
                DVec3::ZERO,
                &numbered_frames(),
                LARGE_SMOKE_SCALE,
            );
            assert!((20..=100).contains(&p.lifetime), "{}", p.lifetime);
            let size = 0.75 * LARGE_SMOKE_SCALE;
            assert!(p.size >= 0.1 * 0.5 * 2.0 * size && p.size <= 0.1 * 2.0 * size);
        }
    }

    /// `BaseAshSmokeParticle`'s constructor, as `SmokeParticle` calls it: a
    /// grey up to 0.3, a lifetime of `8 / (0.2..1.0)`, an upward drift from
    /// the -0.1 gravity and the 0.96 friction.
    #[test]
    fn smoke_takes_the_ash_constructor_values() {
        for _ in 0..200 {
            let p = Particle::smoke(DVec3::ZERO, DVec3::ZERO, &numbered_frames(), 1.0);
            assert!(p.color[0] <= 0.3 && p.color.iter().all(|&c| c == p.color[0]));
            assert!((8..=40).contains(&p.lifetime), "{}", p.lifetime);
            assert!(p.size >= 0.1 * 0.5 * 2.0 * 0.75 && p.size <= 0.1 * 2.0 * 0.75);
            assert_eq!(p.gravity, f64::from(-0.1f32));
            assert_eq!(p.friction, f64::from(0.96f32));
            assert!(p.speed_up_when_y_blocked);
            assert!(matches!(p.kind, Kind::Smoke));
            // The 7-argument constructor's jitter, scaled to 10%.
            // speed is at most (1 + 1 + 1) * 0.15, shrunk by the 0.4 factor.
            let reach = 0.45 * 0.4 * 0.1;
            assert!(p.vel.x.abs() <= reach && p.vel.z.abs() <= reach);
            assert!((p.vel.y - 0.01).abs() <= reach);
        }
    }

    /// `SpriteSet.get(age, lifetime)`: `age * (frames - 1) / lifetime`.
    #[test]
    fn smoke_walks_through_its_frames_by_age() {
        let sprites = sprites();
        let mut p = Particle::smoke(DVec3::ZERO, DVec3::ZERO, &sprites.generic, 1.0);
        p.lifetime = 16;
        let chunks = ChunkStore::new(8);
        let table = BlockStateTable::native();
        assert_eq!(p.u0, 0.0);
        for age in 1..=16 {
            assert!(p.tick(&chunks, table, &sprites));
            assert_eq!(p.age, age);
            assert_eq!(p.u0, (age as usize * 7 / 16) as f32, "age {age}");
        }
        assert!(!p.tick(&chunks, table, &sprites));
    }

    /// `BaseAshSmokeParticle.getQuadSize`: full size from 1/32 of its life.
    #[test]
    fn smoke_grows_in_over_its_first_thirty_second() {
        let mut p = Particle::smoke(DVec3::ZERO, DVec3::ZERO, &numbered_frames(), 1.0);
        (p.size, p.lifetime, p.age) = (0.2, 32, 0);
        assert_eq!(p.quad_size(0.0), 0.0);
        assert_eq!(p.quad_size(0.5), 0.1);
        assert_eq!(p.quad_size(1.0), 0.2);
        p.age = 10;
        assert_eq!(p.quad_size(0.0), 0.2);
    }

    /// `Particle.speedUpWhenYMotionIsBlocked`: smoke rising into a block
    /// above it, whose y doesn't change this tick, has its horizontal motion
    /// multiplied by 1.1 before the friction; in the open it rises instead.
    #[test]
    fn smoke_speeds_up_sideways_when_blocked_above() {
        let table = BlockStateTable::native();
        let sprites = sprites();
        let rise = |chunks: &ChunkStore| {
            let mut p = Particle::smoke(dvec3(0.5, 64.8, 0.5), DVec3::ZERO, &sprites.generic, 1.0);
            p.lifetime = 100;
            p.vel = dvec3(0.01, 0.0, 0.0);
            assert!(p.tick(chunks, table, &sprites));
            p
        };
        let open = rise(&ChunkStore::with_origin_chunk());
        assert!(open.pos.y > 64.8);
        assert!((open.vel.x - 0.01 * f64::from(0.96f32)).abs() < 1e-12);

        let chunks = ChunkStore::with_origin_chunk();
        chunks.set_block_state(0, 65, 0, table.find_state("stone", &[]), table);
        let blocked = rise(&chunks);
        assert_eq!(blocked.pos.y, 64.8);
        assert!((blocked.vel.x - 0.01 * 1.1 * f64::from(0.96f32)).abs() < 1e-12);
    }
}
