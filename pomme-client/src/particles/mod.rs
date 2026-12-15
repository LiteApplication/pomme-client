//! Vanilla 26.3 particle layer, separate from legacy `crate::particle`.
//! Type/provider storage and CPU description/sprite binding are implemented.
//! World LevelContext owns queries/policy and narrow engine access. Concrete
//! Smoke, Flame, EndRod and Terrain simulations and providers accompany a CPU
//! engine for SingleQuads and NoRender. AppCore owns and ticks the canonical
//! engine with a fully bound context.
//! Sprite providers share the independent particle atlas lifecycle; Terrain
//! resolves its appearance from the block atlas and block colors.
//! Server EndRod packets use the canonical engine and dedicated atlas draws;
//! ordinary Sniffer terrain uses typed BLOCK requests. World-owned block
//! destruction directly adds Terrain instances; item effects use the legacy
//! store. Leaf values, typed
//! tokens and sealed options erasure are real data/bridges, not placeholder
//! behavior.
//!
//! Root contracts describe identity, instances and extraction values. Resources
//! own provider bindings, descriptions and sprites; runtime owns engine/groups;
//! builtin owns concrete simulations and providers. Lower layers import owners
//! directly, not this facade. No public plug-in registration API.
#![allow(
    dead_code,
    reason = "Particle contracts beyond root ownership/ticking await producer and renderer adoption"
)]

mod argb;
pub(crate) mod block_particle_option;
mod builtin;
pub(crate) mod color_particle_option;
pub(crate) mod dust_color_transition_options;
pub(crate) mod dust_particle_options;
pub(crate) mod geyser_base_particle_options;
pub(crate) mod geyser_particle_options;
pub(crate) mod item_particle_option;
mod particle;
pub(crate) mod particle_engine_access;
mod particle_provider;
mod particle_types;
pub(crate) mod position_source;
pub(crate) mod power_particle_option;
mod registry;
pub(crate) mod render;
mod resources;
mod runtime;
pub(crate) mod sculk_charge_particle_options;
pub(crate) mod server_particle;
pub(crate) mod shriek_particle_option;
mod single_quad_particle;
pub(crate) mod spell_particle_option;
pub(crate) mod trail_particle_option;
pub(crate) mod types;
pub(crate) mod vibration_particle_option;

pub(crate) use self::builtin::{
    FireworkSounds, TerrainParticle, create_fireworks, register_builtin_providers, take_due_sounds,
};
pub(crate) use self::particle_types::ParticleTypes;
#[allow(
    unused_imports,
    reason = "Some contract exports await producer and renderer adoption"
)]
pub use self::{
    builtin::FlameParticle,
    particle::{Particle, ParticleRef},
    particle_provider::ParticleProvider,
    registry::{MappedParticleRegistry, ParticleRegistry, ParticleTypeRegistrationError},
    render::{
        ElderGuardianParticleRenderState, ParticleFacing, ParticleLayer, ParticleLight,
        ParticleRenderType, ParticleView, ParticlesRenderState, QuadParticleRenderState,
    },
    resources::{
        MappedParticleResources, ParticleAtlasSprites, ParticleDescription, ParticleResources,
        PreparedParticleDescriptions, SpriteParticleRegistration, SpriteSet,
    },
    runtime::{
        ElderGuardianParticleGroup, NoRenderParticleGroup, ParticleEngine, ParticleGroup,
        QuadParticleGroup,
    },
    single_quad_particle::SingleQuadParticle,
    types::{
        ParticleLimit, ParticleOptions, ParticleType, ParticleTypeInfo, SimpleParticleType,
        TypedParticleOptions,
    },
};
