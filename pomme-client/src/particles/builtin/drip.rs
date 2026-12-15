use std::rc::Rc;

use glam::DVec3;

use super::super::particle::{Particle, ParticleState, particle_impl};
use super::super::particle_provider::SpriteRegistration;
use super::super::render::{ParticleLayer, ParticleLight};
use super::super::resources::sprite_set::SpriteSet;
use super::super::single_quad_particle::{
    QuadState, SingleQuadParticle, quad_impl, randomized_quad_size,
};
use super::super::types::{ParticleType, SimpleParticleType};
use crate::position::BlockPos;
use crate::renderer::chunk::atlas::AtlasRegion;
use crate::util::random_source::RandomSource;
use crate::world::block::FluidKind;
use crate::world::level::LevelContext;

enum DripKind {
    Hang {
        falling_particle: SimpleParticleType,
        cooling: bool,
    },
    Fall {
        land_particle: Option<SimpleParticleType>,
        dripstone_sound: bool,
    },
    Land,
}

pub struct DripParticle {
    state: ParticleState,
    quad: QuadState,
    kind: DripKind,
    fluid_kind: FluidKind,
    is_glowing: bool,
    random: fastrand::Rng,
}

#[derive(Clone, Copy)]
struct Look {
    fluid_kind: FluidKind,
    color: [f32; 3],
    is_glowing: bool,
}

const WATER: Look = Look {
    fluid_kind: FluidKind::Water,
    color: [0.2, 0.3, 1.0],
    is_glowing: false,
};
const LAVA: Look = Look {
    fluid_kind: FluidKind::Lava,
    color: [1.0, 0.2857143, 0.083333336],
    is_glowing: false,
};
const COOLING_LAVA: Look = Look {
    color: [1.0; 3],
    ..LAVA
};
const OBSIDIAN_TEAR: Look = Look {
    fluid_kind: FluidKind::Empty,
    color: [0.51171875, 0.03125, 0.890625],
    is_glowing: true,
};
const HONEY_HANG: Look = Look {
    fluid_kind: FluidKind::Empty,
    color: [0.622, 0.508, 0.082],
    is_glowing: false,
};
const HONEY_FALL: Look = Look {
    color: [0.582, 0.448, 0.082],
    ..HONEY_HANG
};
const HONEY_LAND: Look = Look {
    color: [0.522, 0.408, 0.082],
    ..HONEY_HANG
};
const SPORE_BLOSSOM: Look = Look {
    color: [0.32, 0.5, 0.22],
    ..HONEY_HANG
};
const NECTAR: Look = Look {
    color: [0.92, 0.782, 0.72],
    ..HONEY_HANG
};

impl DripParticle {
    fn new(position: DVec3, sprite: AtlasRegion, fluid_kind: FluidKind, kind: DripKind) -> Self {
        let mut random = fastrand::Rng::new();
        let mut state = ParticleState::new(position);
        state.lifetime = (4.0_f32 / (random.f32() * 0.9_f32 + 0.1_f32)) as u32;
        let quad = QuadState::new(sprite, randomized_quad_size(&mut random));
        state.set_size(0.01, 0.01);
        state.gravity = 0.06_f32;
        match &kind {
            DripKind::Hang { .. } => {
                state.gravity *= 0.02_f32;
                state.lifetime = 40;
            }
            DripKind::Fall {
                land_particle: Some(_),
                ..
            } => state.lifetime = lifetime_from(64.0, random.f32()),
            DripKind::Fall { .. } => {}
            DripKind::Land => state.lifetime = lifetime_from(16.0, random.f32()),
        }
        Self {
            state,
            quad,
            kind,
            fluid_kind,
            is_glowing: false,
            random,
        }
    }

    fn spawn(
        sprites: &Rc<dyn SpriteSet>,
        random: &RandomSource,
        position: DVec3,
        look: Look,
        kind: DripKind,
    ) -> Self {
        let sprite = sprites.get_random(random);
        let mut particle = Self::new(position, sprite, look.fluid_kind, kind);
        particle.quad.color = look.color;
        particle.is_glowing = look.is_glowing;
        particle
    }

    fn pre_move_update(&mut self, context: &mut LevelContext<'_>) {
        if matches!(self.kind, DripKind::Hang { cooling: true, .. }) {
            let elapsed = 40_i64 - i64::from(self.state.lifetime);
            self.quad.color = [
                1.0,
                16.0_f32 / (elapsed + 16) as f32,
                4.0_f32 / (elapsed + 8) as f32,
            ];
        }
        if self.state.lifetime == 0 {
            self.remove();
            if let DripKind::Hang {
                falling_particle, ..
            } = &self.kind
            {
                context.add_particle(falling_particle, self.state.position, self.state.velocity);
            }
        } else {
            self.state.lifetime -= 1;
        }
    }

    fn post_move_update(&mut self, context: &mut LevelContext<'_>) {
        match &self.kind {
            DripKind::Hang { .. } => self.state.velocity *= 0.02_f64,
            DripKind::Fall {
                land_particle,
                dripstone_sound,
            } if self.state.on_ground => {
                // Sets the flag directly to avoid a double borrow; remove() is
                // never overridden, so it is the same thing.
                self.state.removed = true;
                if let Some(land_particle) = land_particle {
                    context.add_particle(land_particle, self.state.position, DVec3::ZERO);
                }
                if *dripstone_sound {
                    // COMPAT: playback is deferred, but the OWN volume and
                    // LEVEL sound seed draws remain.
                    let _volume = self.random.f32() * (1.0_f32 - 0.3_f32) + 0.3_f32;
                    let _sound_seed = context.get_random().next_long();
                }
            }
            DripKind::Fall { .. } | DripKind::Land => {}
        }
    }

    fn touches_source_fluid(&self, context: &LevelContext<'_>) -> bool {
        let position = self.state.position;
        let pos = BlockPos::containing(position);
        let fluid = context
            .block_state_table()
            .block_state_data(context.get_block_state(pos))
            .fluid();
        self.fluid_kind != FluidKind::Empty
            && fluid.kind == self.fluid_kind
            && fluid.amount == 8
            && !fluid.falling
            && position.y < f64::from(pos.y as f32 + context.get_fluid_height(pos) as f32)
    }
}

fn lifetime_from(numerator: f64, draw: f32) -> u32 {
    (numerator / (f64::from(draw) * 0.8_f64 + 0.2_f64)) as u32
}

impl Particle for DripParticle {
    particle_impl!(quad);

    fn tick(&mut self, context: &mut LevelContext<'_>) {
        self.state.previous_position = self.state.position;
        self.pre_move_update(context);
        if self.state.removed {
            return;
        }
        self.state.velocity.y -= f64::from(self.state.gravity);
        self.move_by(context, self.state.velocity);
        self.post_move_update(context);
        if self.state.removed {
            return;
        }
        self.state.velocity *= f64::from(0.98_f32);
        if self.touches_source_fluid(context) {
            self.remove();
        }
    }

    fn get_light_coords(&self, world: &LevelContext<'_>, _partial_tick: f32) -> ParticleLight {
        let light = world.get_light_coords(self.state.position);
        if self.is_glowing {
            ParticleLight {
                block: 240,
                ..light
            }
        } else {
            light
        }
    }
}

impl SingleQuadParticle for DripParticle {
    quad_impl!();

    fn get_layer(&self) -> ParticleLayer {
        ParticleLayer::Opaque
    }
}

type DripRegistration = SpriteRegistration<SimpleParticleType, DripParticle>;

fn drip_hang(
    falling_particle: Rc<ParticleType<SimpleParticleType>>,
    look: Look,
    cooling: bool,
    slow: bool,
) -> DripRegistration {
    SpriteRegistration::capturing(move |sprites, _, _, position, _, random| {
        let kind = DripKind::Hang {
            falling_particle: SimpleParticleType::new(Rc::clone(&falling_particle)),
            cooling,
        };
        let mut particle = DripParticle::spawn(sprites, random, position, look, kind);
        if slow {
            particle.state.gravity *= 0.01_f32;
            particle.state.lifetime = 100;
        }
        particle
    })
}

fn drip_fall(
    land_particle: Rc<ParticleType<SimpleParticleType>>,
    look: Look,
    gravity: Option<f32>,
    dripstone_sound: bool,
) -> DripRegistration {
    SpriteRegistration::capturing(move |sprites, _, _, position, _, random| {
        let kind = DripKind::Fall {
            land_particle: Some(SimpleParticleType::new(Rc::clone(&land_particle))),
            dripstone_sound,
        };
        let mut particle = DripParticle::spawn(sprites, random, position, look, kind);
        if let Some(gravity) = gravity {
            particle.state.gravity = gravity;
        }
        particle
    })
}

fn drip_land(
    sprites: &Rc<dyn SpriteSet>,
    random: &RandomSource,
    position: DVec3,
    look: Look,
    lifetime_numerator: Option<f64>,
) -> DripParticle {
    let mut particle = DripParticle::spawn(sprites, random, position, look, DripKind::Land);
    if let Some(numerator) = lifetime_numerator {
        particle.state.lifetime = lifetime_from(numerator, random.next_float());
    }
    particle
}

fn falling(
    sprites: &Rc<dyn SpriteSet>,
    random: &RandomSource,
    position: DVec3,
    look: Look,
) -> DripParticle {
    let kind = DripKind::Fall {
        land_particle: None,
        dripstone_sound: false,
    };
    DripParticle::spawn(sprites, random, position, look, kind)
}

pub(in crate::particles) fn drip_hang_water(
    falling_particle: Rc<ParticleType<SimpleParticleType>>,
) -> DripRegistration {
    drip_hang(falling_particle, WATER, false, false)
}

pub(in crate::particles) fn drip_hang_lava(
    falling_particle: Rc<ParticleType<SimpleParticleType>>,
) -> DripRegistration {
    drip_hang(falling_particle, COOLING_LAVA, true, false)
}

pub(in crate::particles) fn drip_hang_obsidian_tear(
    falling_particle: Rc<ParticleType<SimpleParticleType>>,
) -> DripRegistration {
    drip_hang(falling_particle, OBSIDIAN_TEAR, false, true)
}

pub(in crate::particles) fn drip_hang_honey(
    falling_particle: Rc<ParticleType<SimpleParticleType>>,
) -> DripRegistration {
    drip_hang(falling_particle, HONEY_HANG, false, true)
}

pub(in crate::particles) fn drip_fall_water(
    land_particle: Rc<ParticleType<SimpleParticleType>>,
) -> DripRegistration {
    drip_fall(land_particle, WATER, None, false)
}

pub(in crate::particles) fn drip_fall_lava(
    land_particle: Rc<ParticleType<SimpleParticleType>>,
) -> DripRegistration {
    drip_fall(land_particle, LAVA, None, false)
}

pub(in crate::particles) fn drip_fall_obsidian_tear(
    land_particle: Rc<ParticleType<SimpleParticleType>>,
) -> DripRegistration {
    drip_fall(land_particle, OBSIDIAN_TEAR, Some(0.01_f32), false)
}

// COMPAT: Vanilla HoneyFallAndLandParticle's landing sound is deferred;
// ordinary FallAndLandParticle provides particle-only, not audiovisual parity.
pub(in crate::particles) fn drip_fall_honey(
    land_particle: Rc<ParticleType<SimpleParticleType>>,
) -> DripRegistration {
    drip_fall(land_particle, HONEY_FALL, Some(0.01_f32), false)
}

pub(in crate::particles) fn dripstone_fall_lava(
    land_particle: Rc<ParticleType<SimpleParticleType>>,
) -> DripRegistration {
    drip_fall(land_particle, LAVA, None, true)
}

pub(in crate::particles) fn dripstone_fall_water(
    land_particle: Rc<ParticleType<SimpleParticleType>>,
) -> DripRegistration {
    drip_fall(land_particle, WATER, None, true)
}

pub(in crate::particles) const DRIP_FALL_SPORE_BLOSSOM: DripRegistration =
    SpriteRegistration::new(|sprites, _, _, position, _, random| {
        let mut particle = falling(sprites, random, position, SPORE_BLOSSOM);
        let draw = particle.random.f32() * (0.9_f32 - 0.1_f32) + 0.1_f32;
        particle.state.lifetime = (64.0_f32 / draw) as u32;
        particle.state.gravity = 0.005_f32;
        particle
    });

pub(in crate::particles) const NECTAR_FALL: DripRegistration =
    SpriteRegistration::new(|sprites, _, _, position, _, random| {
        let mut particle = falling(sprites, random, position, NECTAR);
        particle.state.lifetime = lifetime_from(16.0, random.next_float());
        particle.state.gravity = 0.007_f32;
        particle
    });

pub(in crate::particles) const DRIP_LAND_LAVA: DripRegistration =
    SpriteRegistration::new(|sprites, _, _, position, _, random| {
        drip_land(sprites, random, position, LAVA, None)
    });

pub(in crate::particles) const DRIP_LAND_OBSIDIAN_TEAR: DripRegistration =
    SpriteRegistration::new(|sprites, _, _, position, _, random| {
        drip_land(sprites, random, position, OBSIDIAN_TEAR, Some(28.0))
    });

pub(in crate::particles) const DRIP_LAND_HONEY: DripRegistration =
    SpriteRegistration::new(|sprites, _, _, position, _, random| {
        drip_land(sprites, random, position, HONEY_LAND, Some(128.0))
    });
