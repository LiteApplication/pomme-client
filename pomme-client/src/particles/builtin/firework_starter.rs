//! Vanilla `FireworkParticles.Starter`, which `ClientLevel.createFireworks`
//! adds: it spawns each explosion's sparks and flash, two ticks apart.

use std::cell::RefCell;
use std::rc::Rc;

use glam::DVec3;
use pomme_item::components::{FireworkExplosion, FireworkExplosionShape};

use super::super::color_particle_option::ColorParticleOption;
use super::super::particle::{Particle, ParticleState, particle_impl};
use super::super::particle_types::ParticleTypes;
use super::super::single_quad_particle::SingleQuadParticle;
use super::super::types::{ParticleType, SimpleParticleType};
use super::firework_spark::SparkParticle;
use crate::util::next_gaussian_from;
use crate::world::level::LevelContext;

/// `DyeColor.BLACK.getFireworkColor`.
const BLACK_FIREWORK_COLOR: i32 = 1_973_019;
const FAR_DISTANCE_SQUARED: f64 = 256.0;
const DELAYED_DISTANCE_SQUARED: f64 = 100.0;
const SOUND_SPEED_BLOCKS_PER_SECOND: f64 = 40.0;
const TICKS_PER_SECOND: f64 = 20.0;
const SOUND_VOLUME: f32 = 20.0;
const BURST_PARTICLES: usize = 70;
const SPARK_ALPHA: f32 = 0.99;
const CREEPER_PARTICLE_COORDS: [[f64; 2]; 12] = [
    [0.0, 0.2],
    [0.2, 0.2],
    [0.2, 0.6],
    [0.6, 0.6],
    [0.6, 0.2],
    [0.2, 0.2],
    [0.2, 0.0],
    [0.4, 0.0],
    [0.4, -0.6],
    [0.2, -0.6],
    [0.2, -0.4],
    [0.0, -0.4],
];
const STAR_PARTICLE_COORDS: [[f64; 2]; 6] = [
    [0.0, 1.0],
    [0.3455, 0.309],
    [0.9511, 0.309],
    [0.379_591_836_734_693_9, -0.126_530_612_244_897_6],
    [0.612_244_897_959_183_7, -0.804_081_632_653_061_2],
    [0.0, -0.359_183_673_469_387_73],
];

/// A `SoundSource.AMBIENT` sound the starter asked the level to play.
pub(crate) struct FireworkSound {
    pub event: &'static str,
    pub position: DVec3,
    pub volume: f32,
    pub pitch: f32,
    pub delay_ticks: u32,
}

/// What starters ask to play, for the app to drain after the particle tick.
pub(crate) type FireworkSounds = Rc<RefCell<Vec<FireworkSound>>>;

struct Burst {
    colors: Vec<i32>,
    fade_colors: Vec<i32>,
    trail: bool,
    twinkle: bool,
}

impl Burst {
    fn of(explosion: &FireworkExplosion) -> Self {
        let colors = if explosion.colors.is_empty() {
            vec![BLACK_FIREWORK_COLOR]
        } else {
            explosion.colors.clone()
        };
        Self {
            colors,
            fade_colors: explosion.fade_colors.clone(),
            trail: explosion.has_trail,
            twinkle: explosion.has_twinkle,
        }
    }
}

/// `ClientLevel.playSound`'s `distanceDelay`: sound takes 1/40 of a second a
/// block to arrive, past 10 blocks.
fn sound_delay_ticks(distance_squared: f64) -> u32 {
    if distance_squared > DELAYED_DISTANCE_SQUARED {
        (distance_squared.sqrt() / SOUND_SPEED_BLOCKS_PER_SECOND * TICKS_PER_SECOND) as u32
    } else {
        0
    }
}

/// The sounds due this tick (`SoundEngine.tick`'s `queuedSounds`); the others
/// count down.
pub(crate) fn take_due_sounds(sounds: &FireworkSounds) -> Vec<FireworkSound> {
    let (due, waiting): (Vec<_>, Vec<_>) = sounds
        .borrow_mut()
        .drain(..)
        .partition(|sound| sound.delay_ticks == 0);
    sounds
        .borrow_mut()
        .extend(waiting.into_iter().map(|sound| FireworkSound {
            delay_ticks: sound.delay_ticks - 1,
            ..sound
        }));
    due
}

type EmitVelocity<'a> = &'a mut dyn FnMut(&mut fastrand::Rng, DVec3);

fn gaussian(random: &mut fastrand::Rng) -> f64 {
    next_gaussian_from(|| random.f64())
}

/// `Mth.lerp(double, double, double)`.
fn lerp(alpha: f64, from: f64, to: f64) -> f64 {
    from + alpha * (to - from)
}

/// `createParticleBall`'s velocities, drawing from `random` as vanilla does
/// between each emission.
fn for_each_ball_velocity(
    random: &mut fastrand::Rng,
    base_speed: f64,
    steps: i32,
    emit: EmitVelocity<'_>,
) {
    let mut y_step = -steps;
    while y_step <= steps {
        let mut x_step = -steps;
        while x_step <= steps {
            let mut z_step = -steps;
            while z_step <= steps {
                let xa = f64::from(x_step) + (random.f64() - random.f64()) * 0.5;
                let ya = f64::from(y_step) + (random.f64() - random.f64()) * 0.5;
                let za = f64::from(z_step) + (random.f64() - random.f64()) * 0.5;
                let len =
                    (xa * xa + ya * ya + za * za).sqrt() / base_speed + gaussian(random) * 0.05;
                emit(random, DVec3::new(xa / len, ya / len, za / len));
                if y_step != -steps && y_step != steps && x_step != -steps && x_step != steps {
                    z_step += steps * 2 - 1;
                }
                z_step += 1;
            }
            x_step += 1;
        }
        y_step += 1;
    }
}

/// `createParticleShape`'s velocities.
fn for_each_shape_velocity(
    random: &mut fastrand::Rng,
    base_speed: f64,
    coords: &[[f64; 2]],
    flat: bool,
    emit: EmitVelocity<'_>,
) {
    let [sx, sy] = coords[0];
    emit(random, DVec3::new(sx * base_speed, sy * base_speed, 0.0));
    let base_angle = random.f32() * std::f32::consts::PI;
    let angle_mod = if flat { 0.034 } else { 0.34 };
    for angle_step in 0..3 {
        let angle =
            f64::from(base_angle) + f64::from(angle_step as f32 * std::f32::consts::PI) * angle_mod;
        let [mut ox, mut oy] = [sx, sy];
        for &[tx, ty] in &coords[1..] {
            let mut sub_step = 0.25;
            while sub_step <= 1.0 {
                let mut xa = lerp(sub_step, ox, tx) * base_speed;
                let ya = lerp(sub_step, oy, ty) * base_speed;
                let za = xa * angle.sin();
                xa *= angle.cos();
                let mut flip = -1.0;
                while flip <= 1.0 {
                    emit(random, DVec3::new(xa * flip, ya, za * flip));
                    flip += 2.0;
                }
                sub_step += 0.25;
            }
            [ox, oy] = [tx, ty];
        }
    }
}

/// `createParticleBurst`'s velocities, from the rocket's own `velocity`.
fn for_each_burst_velocity(random: &mut fastrand::Rng, velocity: DVec3, emit: EmitVelocity<'_>) {
    let base_off_x = gaussian(random) * 0.05;
    let base_off_z = gaussian(random) * 0.05;
    for _ in 0..BURST_PARTICLES {
        let xa = velocity.x * 0.5 + gaussian(random) * 0.15 + base_off_x;
        let za = velocity.z * 0.5 + gaussian(random) * 0.15 + base_off_z;
        let ya = velocity.y * 0.5 + random.f64() * 0.5;
        emit(random, DVec3::new(xa, ya, za));
    }
}

fn has_large_explosion(explosions: &[FireworkExplosion]) -> bool {
    explosions.len() >= 3
        || explosions
            .iter()
            .any(|explosion| matches!(explosion.shape, FireworkExplosionShape::LargeBall))
}

fn blast_sound(explosions: &[FireworkExplosion], far: bool) -> &'static str {
    match (has_large_explosion(explosions), far) {
        (true, true) => "entity.firework_rocket.large_blast_far",
        (true, false) => "entity.firework_rocket.large_blast",
        (false, true) => "entity.firework_rocket.blast_far",
        (false, false) => "entity.firework_rocket.blast",
    }
}

fn twinkle_sound(far: bool) -> &'static str {
    if far {
        "entity.firework_rocket.twinkle_far"
    } else {
        "entity.firework_rocket.twinkle"
    }
}

pub struct FireworkStarter {
    state: ParticleState,
    random: fastrand::Rng,
    life: u32,
    play_sound: bool,
    twinkle_delay: bool,
    explosions: Vec<FireworkExplosion>,
    firework: SimpleParticleType,
    flash: Rc<ParticleType<ColorParticleOption>>,
    sounds: FireworkSounds,
}

impl FireworkStarter {
    fn new(
        position: DVec3,
        velocity: DVec3,
        explosions: Vec<FireworkExplosion>,
        play_sound: bool,
        types: &ParticleTypes,
        sounds: FireworkSounds,
    ) -> Self {
        let mut state = ParticleState::new(position);
        state.velocity = velocity;
        let twinkle_delay = explosions.iter().any(|explosion| explosion.has_twinkle);
        state.lifetime = explosions.len() as u32 * 2 - 1 + if twinkle_delay { 15 } else { 0 };
        Self {
            state,
            random: fastrand::Rng::new(),
            life: 0,
            play_sound,
            twinkle_delay,
            explosions,
            firework: SimpleParticleType::new(Rc::clone(&types.firework)),
            flash: Rc::clone(&types.flash),
            sounds,
        }
    }

    fn distance_squared_to_camera(&self, context: &LevelContext<'_>) -> f64 {
        context
            .camera_render_position
            .distance_squared(self.state.position)
    }

    fn is_far_away_from_camera(&self, context: &LevelContext<'_>) -> bool {
        self.distance_squared_to_camera(context) >= FAR_DISTANCE_SQUARED
    }

    fn queue_sound(&self, context: &LevelContext<'_>, event: &'static str, pitch: f32) {
        self.sounds.borrow_mut().push(FireworkSound {
            event,
            position: self.state.position,
            volume: SOUND_VOLUME,
            pitch,
            delay_ticks: sound_delay_ticks(self.distance_squared_to_camera(context)),
        });
    }

    fn create_explosion(&mut self, context: &mut LevelContext<'_>, explosion: &FireworkExplosion) {
        let burst = Burst::of(explosion);
        let position = self.state.position;
        let velocity = self.state.velocity;
        let firework = &self.firework;
        let random = &mut self.random;
        let mut spawn = |random: &mut fastrand::Rng, direction: DVec3| {
            spawn_spark(context, firework, position, direction, &burst, random);
        };
        match explosion.shape {
            FireworkExplosionShape::SmallBall => {
                for_each_ball_velocity(random, 0.25, 2, &mut spawn);
            }
            FireworkExplosionShape::LargeBall => {
                for_each_ball_velocity(random, 0.5, 4, &mut spawn);
            }
            FireworkExplosionShape::Star => {
                for_each_shape_velocity(random, 0.5, &STAR_PARTICLE_COORDS, false, &mut spawn);
            }
            FireworkExplosionShape::Creeper => {
                for_each_shape_velocity(random, 0.5, &CREEPER_PARTICLE_COORDS, true, &mut spawn);
            }
            FireworkExplosionShape::Burst => {
                for_each_burst_velocity(random, velocity, &mut spawn);
            }
        }
        let flash = ColorParticleOption::create(Rc::clone(&self.flash), burst.colors[0] as u32);
        let engine = context.particle_engine();
        engine.create_particle(context, &flash, position, DVec3::ZERO);
    }
}

/// `Starter.createParticle`.
fn spawn_spark(
    context: &mut LevelContext<'_>,
    firework: &SimpleParticleType,
    position: DVec3,
    velocity: DVec3,
    burst: &Burst,
    random: &mut fastrand::Rng,
) {
    let engine = context.particle_engine();
    let Some(particle) = engine.create_particle(context, firework, position, velocity) else {
        return;
    };
    let mut particle = particle.borrow_mut();
    let Some(spark) = particle.as_any_mut().downcast_mut::<SparkParticle>() else {
        return;
    };
    spark.set_trail(burst.trail);
    spark.set_twinkle(burst.twinkle);
    spark.set_alpha(SPARK_ALPHA);
    spark.set_rgb(burst.colors[random.usize(..burst.colors.len())]);
    if !burst.fade_colors.is_empty() {
        spark.set_fade_color(burst.fade_colors[random.usize(..burst.fade_colors.len())]);
    }
}

impl Particle for FireworkStarter {
    particle_impl!(no_render);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        if self.life == 0 && self.play_sound {
            let far = self.is_far_away_from_camera(context);
            let pitch = 0.95 + self.random.f32() * 0.1;
            self.queue_sound(context, blast_sound(&self.explosions, far), pitch);
        }
        if self.life.is_multiple_of(2) && (self.life / 2) < self.explosions.len() as u32 {
            let explosion = self.explosions[(self.life / 2) as usize].clone();
            self.create_explosion(context, &explosion);
        }
        self.life += 1;
        if self.life > self.state.lifetime {
            if self.twinkle_delay && self.play_sound {
                let far = self.is_far_away_from_camera(context);
                let pitch = 0.9 + self.random.f32() * 0.15;
                self.queue_sound(context, twinkle_sound(far), pitch);
            }
            self.remove();
        }
    }
}

/// `ClientLevel.createFireworks`.
pub(crate) fn create_fireworks(
    level: &mut LevelContext<'_>,
    types: &ParticleTypes,
    sounds: &FireworkSounds,
    position: DVec3,
    velocity: DVec3,
    explosions: Vec<FireworkExplosion>,
    play_sound: bool,
) {
    if explosions.is_empty() {
        let random = level.get_random().clone();
        let poof = SimpleParticleType::new(Rc::clone(&types.poof));
        let mut count = 0;
        while count < random.next_int(3) + 2 {
            let xa = next_gaussian_from(|| random.next_double()) * 0.05;
            let za = next_gaussian_from(|| random.next_double()) * 0.05;
            level.add_particle(&poof, position, DVec3::new(xa, 0.005, za));
            count += 1;
        }
        return;
    }
    let starter = FireworkStarter::new(
        position,
        velocity,
        explosions,
        play_sound,
        types,
        Rc::clone(sounds),
    );
    level.particle_engine().add(Rc::new(RefCell::new(starter)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emitted(run: impl FnOnce(&mut fastrand::Rng, EmitVelocity<'_>)) -> Vec<DVec3> {
        let mut random = fastrand::Rng::with_seed(7);
        let mut velocities = Vec::new();
        run(&mut random, &mut |_, velocity| velocities.push(velocity));
        velocities
    }

    fn explosion(shape: FireworkExplosionShape, has_twinkle: bool) -> FireworkExplosion {
        FireworkExplosion {
            shape,
            colors: Vec::new(),
            fade_colors: Vec::new(),
            has_trail: false,
            has_twinkle,
        }
    }

    #[test]
    fn balls_skip_the_interior_of_their_cube() {
        assert_eq!(
            emitted(|r, e| for_each_ball_velocity(r, 0.25, 2, e)).len(),
            98
        );
        assert_eq!(
            emitted(|r, e| for_each_ball_velocity(r, 0.5, 4, e)).len(),
            386
        );
    }

    #[test]
    fn ball_speed_is_the_base_speed_give_or_take_the_noise() {
        let velocities = emitted(|r, e| for_each_ball_velocity(r, 0.5, 4, e));
        let mean = velocities.iter().map(|v| v.length()).sum::<f64>() / velocities.len() as f64;
        assert!((mean - 0.5).abs() < 0.1, "{mean}");
    }

    #[test]
    fn shapes_emit_their_outline_three_times_mirrored() {
        let star = emitted(|r, e| for_each_shape_velocity(r, 0.5, &STAR_PARTICLE_COORDS, false, e));
        assert_eq!(star.len(), 1 + 3 * 5 * 4 * 2);
        assert_eq!(star[0], DVec3::new(0.0, 0.5, 0.0));
        let creeper =
            emitted(|r, e| for_each_shape_velocity(r, 0.5, &CREEPER_PARTICLE_COORDS, true, e));
        assert_eq!(creeper.len(), 1 + 3 * 11 * 4 * 2);
        assert_eq!(creeper[1].x, -creeper[2].x);
        assert_eq!(creeper[1].y, creeper[2].y);
        assert_eq!(creeper[1].z, -creeper[2].z);
    }

    #[test]
    fn a_burst_throws_seventy_sparks_upwards_from_the_rocket_motion() {
        let velocity = DVec3::new(0.0, 1.0, 0.0);
        let burst = emitted(|r, e| for_each_burst_velocity(r, velocity, e));
        assert_eq!(burst.len(), 70);
        assert!(burst.iter().all(|v| (0.5..1.0).contains(&v.y)));
    }

    #[test]
    fn the_same_seed_gives_the_same_shape() {
        let run = || emitted(|r, e| for_each_ball_velocity(r, 0.25, 2, e));
        assert_eq!(run(), run());
    }

    #[test]
    fn three_explosions_or_a_large_ball_blast_loudly() {
        let small = explosion(FireworkExplosionShape::SmallBall, false);
        let large = explosion(FireworkExplosionShape::LargeBall, false);
        assert_eq!(
            blast_sound(std::slice::from_ref(&small), false),
            "entity.firework_rocket.blast"
        );
        assert_eq!(
            blast_sound(std::slice::from_ref(&small), true),
            "entity.firework_rocket.blast_far"
        );
        assert_eq!(
            blast_sound(&[small.clone(), large], false),
            "entity.firework_rocket.large_blast"
        );
        assert_eq!(
            blast_sound(&[small.clone(), small.clone(), small], true),
            "entity.firework_rocket.large_blast_far"
        );
    }

    #[test]
    fn a_twinkle_delays_the_end_by_fifteen_ticks() {
        let types = ParticleTypes::new().expect("particle types");
        let starter = |explosions| {
            FireworkStarter::new(
                DVec3::ZERO,
                DVec3::ZERO,
                explosions,
                true,
                &types,
                FireworkSounds::default(),
            )
        };
        let plain = explosion(FireworkExplosionShape::Star, false);
        let twinkling = explosion(FireworkExplosionShape::Star, true);
        assert_eq!(
            starter(vec![plain.clone(), plain.clone()]).state.lifetime,
            3
        );
        assert_eq!(starter(vec![plain, twinkling]).state.lifetime, 18);
    }

    #[test]
    fn far_sounds_arrive_late_and_queued_ones_count_down() {
        assert_eq!(sound_delay_ticks(100.0), 0);
        assert_eq!(sound_delay_ticks(400.0), 10);
        assert_eq!(sound_delay_ticks(10_000.0), 50);
        let sounds = FireworkSounds::default();
        for delay_ticks in [0, 2] {
            sounds.borrow_mut().push(FireworkSound {
                event: "entity.firework_rocket.blast",
                position: DVec3::ZERO,
                volume: SOUND_VOLUME,
                pitch: 1.0,
                delay_ticks,
            });
        }
        assert_eq!(take_due_sounds(&sounds).len(), 1);
        assert!(take_due_sounds(&sounds).is_empty());
        assert_eq!(take_due_sounds(&sounds).len(), 1);
        assert!(sounds.borrow().is_empty());
    }

    #[test]
    fn no_colors_means_black() {
        let burst = Burst::of(&explosion(FireworkExplosionShape::Star, false));
        assert_eq!(burst.colors, [BLACK_FIREWORK_COLOR]);
    }
}
