use std::io;
use std::rc::Rc;

use super::block_particle_option::BlockParticleOption;
use super::color_particle_option::ColorParticleOption;
use super::dust_color_transition_options::DustColorTransitionOptions;
use super::dust_particle_options::DustParticleOptions;
use super::geyser_base_particle_options::GeyserBaseParticleOptions;
use super::geyser_particle_options::GeyserParticleOptions;
use super::item_particle_option::ItemParticleOption;
use super::power_particle_option::PowerParticleOption;
use super::registry::{MappedParticleRegistry, ParticleRegistry, ParticleTypeRegistrationError};
use super::sculk_charge_particle_options::SculkChargeParticleOptions;
use super::server_particle::{ServerParticle, WireParticleOptions};
use super::shriek_particle_option::ShriekParticleOption;
use super::spell_particle_option::SpellParticleOption;
use super::trail_particle_option::TrailParticleOption;
use super::types::{ParticleOptions, ParticleType, SimpleParticleType};
use super::vibration_particle_option::VibrationParticleOption;
use crate::resources::resource_id;

macro_rules! particle_types {
    ($($name:ident: $options:ty = $id:literal, $override_limiter:literal;)*) => {
        pub(crate) struct ParticleTypes {
            registry: MappedParticleRegistry,
            $(pub(crate) $name: Rc<ParticleType<$options>>,)*
        }

        impl ParticleTypes {
            pub(crate) fn new() -> io::Result<Self> {
                let mut registry = MappedParticleRegistry::new();
                let registration_error = |error| match error {
                    ParticleTypeRegistrationError::DuplicateName(name) => {
                        io::Error::other(format!("Duplicate builtin particle type: {name}"))
                    }
                    ParticleTypeRegistrationError::Frozen => {
                        io::Error::other("Builtin particle registry was already frozen")
                    }
                };
                $(
                    let $name = registry
                        .register(resource_id!($id), $override_limiter)
                        .map_err(registration_error)?;
                )*
                registry.freeze();
                Ok(Self { registry, $($name,)* })
            }

            /// The options of a server-sent particle, or `None` for a type
            /// this client doesn't register or options its schema rejects.
            pub(crate) fn create_options(
                &self,
                particle: &ServerParticle,
            ) -> Option<Box<dyn ParticleOptions>> {
                let name = particle.name()?;
                $(
                    if $id.strip_prefix("minecraft:") == Some(name) {
                        return <$options as WireParticleOptions>::from_wire(
                            Rc::clone(&self.$name),
                            &particle.options,
                        )
                        .map(|options| Box::new(options) as Box<dyn ParticleOptions>);
                    }
                )*
                None
            }
        }
    };
}

particle_types! {
    smoke: SimpleParticleType = "minecraft:smoke", false;
    flame: SimpleParticleType = "minecraft:flame", false;
    infested: SimpleParticleType = "minecraft:infested", false;
    soul_fire_flame: SimpleParticleType = "minecraft:soul_fire_flame", false;
    cloud: SimpleParticleType = "minecraft:cloud", false;
    copper_fire_flame: SimpleParticleType = "minecraft:copper_fire_flame", false;
    end_rod: SimpleParticleType = "minecraft:end_rod", false;
    entity_effect: ColorParticleOption = "minecraft:entity_effect", false;
    block: BlockParticleOption = "minecraft:block", false;
    block_marker: BlockParticleOption = "minecraft:block_marker", true;
    dust: DustParticleOptions = "minecraft:dust", false;
    small_flame: SimpleParticleType = "minecraft:small_flame", false;
    large_smoke: SimpleParticleType = "minecraft:large_smoke", false;
    campfire_cosy_smoke: SimpleParticleType = "minecraft:campfire_cosy_smoke", true;
    campfire_signal_smoke: SimpleParticleType = "minecraft:campfire_signal_smoke", true;
    lava: SimpleParticleType = "minecraft:lava", false;
    underwater: SimpleParticleType = "minecraft:underwater", false;
    dripping_water: SimpleParticleType = "minecraft:dripping_water", false;
    falling_water: SimpleParticleType = "minecraft:falling_water", false;
    splash: SimpleParticleType = "minecraft:splash", false;
    witch: SimpleParticleType = "minecraft:witch", false;
    dripping_lava: SimpleParticleType = "minecraft:dripping_lava", false;
    falling_lava: SimpleParticleType = "minecraft:falling_lava", false;
    landing_lava: SimpleParticleType = "minecraft:landing_lava", false;
    dripping_obsidian_tear: SimpleParticleType = "minecraft:dripping_obsidian_tear", false;
    falling_obsidian_tear: SimpleParticleType = "minecraft:falling_obsidian_tear", false;
    landing_obsidian_tear: SimpleParticleType = "minecraft:landing_obsidian_tear", false;
    dripping_honey: SimpleParticleType = "minecraft:dripping_honey", false;
    falling_honey: SimpleParticleType = "minecraft:falling_honey", false;
    landing_honey: SimpleParticleType = "minecraft:landing_honey", false;
    portal: SimpleParticleType = "minecraft:portal", false;
    enchant: SimpleParticleType = "minecraft:enchant", false;
    reverse_portal: SimpleParticleType = "minecraft:reverse_portal", false;
    bubble_column_up: SimpleParticleType = "minecraft:bubble_column_up", false;
    current_down: SimpleParticleType = "minecraft:current_down", false;
    mycelium: SimpleParticleType = "minecraft:mycelium", false;
    falling_spore_blossom: SimpleParticleType = "minecraft:falling_spore_blossom", false;
    spore_blossom_air: SimpleParticleType = "minecraft:spore_blossom_air", false;
    white_smoke: SimpleParticleType = "minecraft:white_smoke", false;
    sneeze: SimpleParticleType = "minecraft:sneeze", false;
    happy_villager: SimpleParticleType = "minecraft:happy_villager", false;
    dust_color_transition: DustColorTransitionOptions = "minecraft:dust_color_transition", false;
    effect: SpellParticleOption = "minecraft:effect", false;
    bubble: SimpleParticleType = "minecraft:bubble", false;
    sulfur_bubbles: SimpleParticleType = "minecraft:sulfur_bubbles", false;
    falling_dust: BlockParticleOption = "minecraft:falling_dust", false;
    composter: SimpleParticleType = "minecraft:composter", false;
    wax_on: SimpleParticleType = "minecraft:wax_on", true;
    wax_off: SimpleParticleType = "minecraft:wax_off", true;
    scrape: SimpleParticleType = "minecraft:scrape", true;
    shriek: ShriekParticleOption = "minecraft:shriek", false;
    electric_spark: SimpleParticleType = "minecraft:electric_spark", true;
    dust_pillar: BlockParticleOption = "minecraft:dust_pillar", false;
    egg_crack: SimpleParticleType = "minecraft:egg_crack", false;
    explosion: SimpleParticleType = "minecraft:explosion", true;
    explosion_emitter: SimpleParticleType = "minecraft:explosion_emitter", true;
    dragon_breath: PowerParticleOption = "minecraft:dragon_breath", false;
    heart: SimpleParticleType = "minecraft:heart", false;
    instant_effect: SpellParticleOption = "minecraft:instant_effect", false;
    item: ItemParticleOption = "minecraft:item", false;
    angry_villager: SimpleParticleType = "minecraft:angry_villager", false;
    note: SimpleParticleType = "minecraft:note", false;
    sweep_attack: SimpleParticleType = "minecraft:sweep_attack", true;
    crit: SimpleParticleType = "minecraft:crit", false;
    enchanted_hit: SimpleParticleType = "minecraft:enchanted_hit", false;
    damage_indicator: SimpleParticleType = "minecraft:damage_indicator", true;
    totem_of_undying: SimpleParticleType = "minecraft:totem_of_undying", false;
    squid_ink: SimpleParticleType = "minecraft:squid_ink", true;
    glow_squid_ink: SimpleParticleType = "minecraft:glow_squid_ink", true;
    sonic_boom: SimpleParticleType = "minecraft:sonic_boom", true;
    snowflake: SimpleParticleType = "minecraft:snowflake", false;
    soul: SimpleParticleType = "minecraft:soul", false;
    flash: ColorParticleOption = "minecraft:flash", false;
    sculk_soul: SimpleParticleType = "minecraft:sculk_soul", false;
    gust: SimpleParticleType = "minecraft:gust", true;
    small_gust: SimpleParticleType = "minecraft:small_gust", false;
    gust_emitter_large: SimpleParticleType = "minecraft:gust_emitter_large", true;
    gust_emitter_small: SimpleParticleType = "minecraft:gust_emitter_small", true;
    poof: SimpleParticleType = "minecraft:poof", true;
    rain: SimpleParticleType = "minecraft:rain", false;
    ash: SimpleParticleType = "minecraft:ash", false;
    white_ash: SimpleParticleType = "minecraft:white_ash", false;
    spit: SimpleParticleType = "minecraft:spit", true;
    bubble_pop: SimpleParticleType = "minecraft:bubble_pop", false;
    crimson_spore: SimpleParticleType = "minecraft:crimson_spore", false;
    warped_spore: SimpleParticleType = "minecraft:warped_spore", false;
    dolphin: SimpleParticleType = "minecraft:dolphin", false;
    glow: SimpleParticleType = "minecraft:glow", true;
    firefly: SimpleParticleType = "minecraft:firefly", false;
    nautilus: SimpleParticleType = "minecraft:nautilus", false;
    vault_connection: SimpleParticleType = "minecraft:vault_connection", true;
    ominous_spawning: SimpleParticleType = "minecraft:ominous_spawning", true;
    raid_omen: SimpleParticleType = "minecraft:raid_omen", false;
    trial_omen: SimpleParticleType = "minecraft:trial_omen", false;
    block_crumble: BlockParticleOption = "minecraft:block_crumble", false;
    sulfur_cube_goo: SimpleParticleType = "minecraft:sulfur_cube_goo", false;
    dripping_dripstone_lava: SimpleParticleType = "minecraft:dripping_dripstone_lava", false;
    dripping_dripstone_water: SimpleParticleType = "minecraft:dripping_dripstone_water", false;
    falling_dripstone_lava: SimpleParticleType = "minecraft:falling_dripstone_lava", false;
    falling_dripstone_water: SimpleParticleType = "minecraft:falling_dripstone_water", false;
    falling_nectar: SimpleParticleType = "minecraft:falling_nectar", false;
    pause_mob_growth: SimpleParticleType = "minecraft:pause_mob_growth", false;
    reset_mob_growth: SimpleParticleType = "minecraft:reset_mob_growth", false;
    item_slime: SimpleParticleType = "minecraft:item_slime", false;
    item_cobweb: SimpleParticleType = "minecraft:item_cobweb", false;
    item_snowball: SimpleParticleType = "minecraft:item_snowball", false;
    dust_plume: SimpleParticleType = "minecraft:dust_plume", false;
    noxious_gas: SimpleParticleType = "minecraft:noxious_gas", false;
    noxious_gas_cloud: SimpleParticleType = "minecraft:noxious_gas_cloud", false;
    cherry_leaves: SimpleParticleType = "minecraft:cherry_leaves", false;
    pale_oak_leaves: SimpleParticleType = "minecraft:pale_oak_leaves", false;
    red_poplar_leaves: SimpleParticleType = "minecraft:red_poplar_leaves", false;
    orange_poplar_leaves: SimpleParticleType = "minecraft:orange_poplar_leaves", false;
    yellow_poplar_leaves: SimpleParticleType = "minecraft:yellow_poplar_leaves", false;
    tinted_leaves: ColorParticleOption = "minecraft:tinted_leaves", false;
    firework: SimpleParticleType = "minecraft:firework", false;
    sculk_charge: SculkChargeParticleOptions = "minecraft:sculk_charge", true;
    sculk_charge_pop: SimpleParticleType = "minecraft:sculk_charge_pop", true;
    fishing: SimpleParticleType = "minecraft:fishing", false;
    trial_spawner_detection: SimpleParticleType = "minecraft:trial_spawner_detection", true;
    trial_spawner_detection_ominous: SimpleParticleType = "minecraft:trial_spawner_detection_ominous", true;
    geyser: GeyserParticleOptions = "minecraft:geyser", true;
    geyser_base: GeyserBaseParticleOptions = "minecraft:geyser_base", true;
    geyser_poof: GeyserBaseParticleOptions = "minecraft:geyser_poof", true;
    geyser_plume: GeyserParticleOptions = "minecraft:geyser_plume", true;
    elder_guardian: SimpleParticleType = "minecraft:elder_guardian", true;
    vibration: VibrationParticleOption = "minecraft:vibration", true;
    trail: TrailParticleOption = "minecraft:trail", false;
}
