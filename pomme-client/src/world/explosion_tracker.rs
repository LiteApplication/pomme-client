//! Vanilla `ClientExplosionTracker`: the block particles of explosions the
//! server reported, spawned on the next level tick.

use glam::DVec3;

use super::level::{LevelContext, ParticleStatus};
use crate::particles::server_particle::ServerParticle;
use crate::particles::types::ParticleOptions;
use crate::position::BlockPos;
use crate::util::java_normalize;
use crate::util::random_source::RandomSource;

/// `ClientExplosionTracker.MAX_PARTICLES_PER_TICK`.
const MAX_PARTICLES_PER_TICK: i64 = 512;

/// A `WeightedList<ExplosionParticleInfo>` entry: the particle, how far out
/// it starts and how fast it flies, with its weight. `P` is the particle as
/// the wire carries it or as the engine takes it.
#[derive(Clone, Debug)]
pub(crate) struct ExplosionParticleInfo<P> {
    pub(crate) particle: P,
    pub(crate) scaling: f32,
    pub(crate) speed: f32,
    pub(crate) weight: i32,
}

/// `ClientExplosionTracker.ExplosionInfo`.
#[derive(Clone, Debug)]
pub(crate) struct ExplosionInfo<P> {
    pub(crate) center: DVec3,
    pub(crate) radius: f32,
    pub(crate) block_count: i32,
    pub(crate) block_particles: Vec<ExplosionParticleInfo<P>>,
}

impl<P> ExplosionInfo<P> {
    pub(crate) fn map_particles<Q>(self, mut map: impl FnMut(P) -> Q) -> ExplosionInfo<Q> {
        ExplosionInfo {
            center: self.center,
            radius: self.radius,
            block_count: self.block_count,
            block_particles: self
                .block_particles
                .into_iter()
                .map(|info| ExplosionParticleInfo {
                    particle: map(info.particle),
                    scaling: info.scaling,
                    speed: info.speed,
                    weight: info.weight,
                })
                .collect(),
        }
    }
}

/// An explosion as the network thread decodes it; `None` for a particle
/// whose options name a block state this client lacks.
pub(crate) type TrackedExplosion = ExplosionInfo<Option<ServerParticle>>;

/// A block particle ready to add; `None` for a type this client lacks, which
/// still takes its place in the weighted pick.
pub(crate) type BlockParticleOptions = Option<Box<dyn ParticleOptions>>;

#[derive(Default)]
pub(crate) struct ClientExplosionTracker {
    explosions: Vec<ExplosionInfo<BlockParticleOptions>>,
}

impl ClientExplosionTracker {
    pub(crate) fn track(&mut self, explosion: ExplosionInfo<BlockParticleOptions>) {
        if !explosion.block_particles.is_empty() {
            self.explosions.push(explosion);
        }
    }

    /// One block particle per block the tracked explosions destroyed, at most
    /// 512 a tick, each from an explosion picked by its block count.
    pub(crate) fn tick(&mut self, level: &mut LevelContext<'_>) {
        let explosions = std::mem::take(&mut self.explosions);
        if level.particle_status != ParticleStatus::All {
            return;
        }
        let random = level.random;
        let total_blocks = total_weight(&explosions, |explosion| explosion.block_count);
        for _ in 0..total_blocks.min(MAX_PARTICLES_PER_TICK) {
            let Some(explosion) = random_item(random, &explosions, total_blocks, |explosion| {
                explosion.block_count
            }) else {
                continue;
            };
            let is_air = |pos| {
                let state = level.get_block_state(pos);
                level.block_state_table().block_state_data(state).is_air()
            };
            if let Some((position, velocity, Some(options))) =
                roll_particle(random, explosion, is_air)
            {
                level.add_particle(&**options, position, velocity);
            }
        }
    }
}

/// `ClientExplosionTracker.addParticle`: a point in the blast sphere,
/// uniform by volume, that must be in air. The particle is one of the weighted
/// list, placed `scaling` of the way out and flying outward faster the nearer
/// the center it started. `None` when the point isn't air.
fn roll_particle<'a, P>(
    random: &RandomSource,
    explosion: &'a ExplosionInfo<P>,
    is_air: impl FnOnce(BlockPos) -> bool,
) -> Option<(DVec3, DVec3, &'a P)> {
    let unit = || f64::from(random.next_float() * 2.0 - 1.0);
    let direction = java_normalize(DVec3::new(unit(), unit(), unit()));
    let radius = (f64::from(random.next_float()).cbrt() as f32) * explosion.radius;
    let local_pos = direction * f64::from(radius);
    if !is_air(BlockPos::containing(explosion.center + local_pos)) {
        return None;
    }
    let speed =
        0.5 / (radius / explosion.radius + 0.1) * random.next_float() * random.next_float() + 0.3;
    let weight = |info: &ExplosionParticleInfo<P>| info.weight;
    let total = total_weight(&explosion.block_particles, weight);
    let info = random_item(random, &explosion.block_particles, total, weight)?;
    Some((
        explosion.center + local_pos * f64::from(info.scaling),
        direction * f64::from(speed * info.speed),
        &info.particle,
    ))
}

/// Vanilla `WeightedRandom.getTotalWeight`.
fn total_weight<T>(items: &[T], weight: impl Fn(&T) -> i32) -> i64 {
    items.iter().map(|item| i64::from(weight(item))).sum()
}

/// Vanilla `WeightedRandom.getRandomItem`: nothing for a total that isn't
/// positive, else one draw below it.
fn random_item<'a, T>(
    random: &RandomSource,
    items: &'a [T],
    total: i64,
    weight: impl Fn(&T) -> i32,
) -> Option<&'a T> {
    let bound = usize::try_from(total).ok().filter(|&bound| bound > 0)?;
    let mut selection = i64::try_from(random.next_int(bound)).ok()?;
    items.iter().find(|item| {
        selection -= i64::from(weight(item));
        selection < 0
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blast(weights: &[i32]) -> ExplosionInfo<usize> {
        ExplosionInfo {
            center: DVec3::new(10.0, 64.0, -10.0),
            radius: 4.0,
            block_count: 100,
            block_particles: weights
                .iter()
                .enumerate()
                .map(|(particle, &weight)| ExplosionParticleInfo {
                    particle,
                    scaling: 0.5,
                    speed: 2.0,
                    weight,
                })
                .collect(),
        }
    }

    #[test]
    fn block_particles_start_in_the_blast_and_fly_outward() {
        let random = RandomSource::new();
        let explosion = blast(&[1]);
        for _ in 0..500 {
            assert!(roll_particle(&random, &explosion, |_| false).is_none());
            let (pos, vel, _) = roll_particle(&random, &explosion, |_| true).unwrap();
            let out = pos - explosion.center;
            assert!(out.length() <= 4.0 * 0.5 + 1e-5, "{}", out.length());
            assert!((0.3 * 2.0 - 1e-5..=5.3 * 2.0 + 1e-5).contains(&vel.length()));
            if out.length() > 1e-6 {
                assert!(out.normalize().dot(vel.normalize()) > 0.999);
            }
        }
    }

    #[test]
    fn the_air_check_gets_the_block_containing_the_point() {
        let random = RandomSource::new();
        let explosion = blast(&[1]);
        let mut checked = None;
        roll_particle(&random, &explosion, |pos| {
            checked = Some(pos);
            false
        });
        let pos = checked.unwrap();
        assert!((pos.x - 10).abs() <= 4 && (pos.y - 64).abs() <= 4 && (pos.z + 10).abs() <= 4);
    }

    #[test]
    fn block_particles_pick_by_weight() {
        let random = RandomSource::new();
        let explosion = blast(&[0, 1]);
        for _ in 0..200 {
            let (.., particle) = roll_particle(&random, &explosion, |_| true).unwrap();
            assert_eq!(*particle, 1);
        }
        assert!(roll_particle(&random, &blast(&[0, 0]), |_| true).is_none());
    }

    #[test]
    fn a_zero_radius_blast_flies_at_nan_speed() {
        let random = RandomSource::new();
        let explosion = ExplosionInfo {
            radius: 0.0,
            ..blast(&[1])
        };
        let (pos, vel, _) = roll_particle(&random, &explosion, |_| true).unwrap();
        assert_eq!(pos, explosion.center);
        assert!(vel.is_nan());
    }

    #[test]
    fn explosions_are_picked_by_block_count() {
        let random = RandomSource::new();
        let blocks = [0, 3, 0, 5];
        let total = total_weight(&blocks, |&count| count);
        assert_eq!(total, 8);
        let mut picked = [0; 4];
        for _ in 0..400 {
            let item = random_item(&random, &blocks, total, |&count| count).unwrap();
            let index = blocks.iter().position(|count| std::ptr::eq(count, item));
            picked[index.unwrap()] += 1;
        }
        assert_eq!((picked[0], picked[2]), (0, 0));
        assert!(picked[1] > 0 && picked[3] > picked[1]);
        assert!(random_item(&random, &blocks, 0, |&count| count).is_none());
        assert!(random_item(&random, &blocks, -3, |&count| count).is_none());
    }

    #[test]
    fn tracking_ignores_an_explosion_without_block_particles() {
        let mut tracker = ClientExplosionTracker::default();
        tracker.track(blast(&[]).map_particles(|_| None));
        assert!(tracker.explosions.is_empty());
        tracker.track(blast(&[1]).map_particles(|_| None));
        assert_eq!(tracker.explosions.len(), 1);
    }
}
