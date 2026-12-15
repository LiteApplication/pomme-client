//! Builtin particle simulations, providers and sprite-provider factories.

use std::rc::Rc;

use super::particle_types::ParticleTypes;
use super::resources::{MappedParticleResources, ParticleResources};

mod ash_smoke;
mod attack_sweep;
mod block_marker;
mod breaking_item;
mod bubble;
mod bubble_column;
mod bubble_pop;
mod campfire_smoke;
mod crit;
mod dragon_breath;
mod drip;
mod dust;
mod elder_guardian;
mod end_rod;
mod explode;
mod falling_dust;
mod falling_leaves;
mod firefly;
mod firework_spark;
mod firework_starter;
mod flame;
mod fly_straight_towards;
mod fly_towards_position;
mod geyser_eruption;
mod geyser_plume;
mod glow;
mod gust;
mod gust_seed;
mod heart;
mod huge_explosion;
mod huge_explosion_seed;
mod lava;
mod note;
mod noxious_gas_cloud;
mod player_cloud;
mod portal;
mod sculk_charge;
mod sculk_charge_pop;
mod shriek;
mod simple_vertical;
mod snowflake;
mod soul;
mod spell;
mod spit;
mod squid_ink;
mod sulfur_bubble;
mod suspended;
mod suspended_town;
mod terrain;
#[cfg(test)]
mod test_support;
mod totem;
mod trail;
mod trial_spawner_detection;
mod vibration_signal;
mod wake;
mod water_drop;

pub(super) use self::ash_smoke::SMOKE;
use self::ash_smoke::{
    ASH, DUST_PLUME, GEYSER_BASE, LARGE_SMOKE, NOXIOUS_GAS, WHITE_ASH, WHITE_SMOKE,
};
use self::attack_sweep::ATTACK_SWEEP;
use self::block_marker::BlockMarkerProvider;
use self::breaking_item::{FixedItemProvider, ItemProvider, SULFUR_CUBE};
use self::bubble::BUBBLE;
use self::bubble_column::{BUBBLE_COLUMN_UP, WATER_CURRENT_DOWN};
use self::bubble_pop::BUBBLE_POP;
use self::campfire_smoke::{COSY, SIGNAL};
use self::crit::{CRIT, DAMAGE_INDICATOR, ENCHANTED_HIT};
use self::dragon_breath::DRAGON_BREATH;
use self::drip::{
    DRIP_FALL_SPORE_BLOSSOM, DRIP_LAND_HONEY, DRIP_LAND_LAVA, DRIP_LAND_OBSIDIAN_TEAR, NECTAR_FALL,
    drip_fall_honey, drip_fall_lava, drip_fall_obsidian_tear, drip_fall_water, drip_hang_honey,
    drip_hang_lava, drip_hang_obsidian_tear, drip_hang_water, dripstone_fall_lava,
    dripstone_fall_water,
};
use self::dust::{DUST, DUST_COLOR_TRANSITION};
use self::elder_guardian::ElderGuardianProvider;
pub(super) use self::end_rod::END_ROD;
use self::explode::EXPLODE;
use self::falling_dust::FallingDustParticleRegistration;
use self::falling_leaves::{CHERRY, PALE_OAK, POPLAR, TINTED};
use self::firefly::FIREFLY;
use self::firework_spark::{FLASH, SPARK};
pub(crate) use self::firework_starter::{FireworkSounds, create_fireworks, take_due_sounds};
pub use self::flame::FlameParticle;
pub(super) use self::flame::{FLAME, SMALL_FLAME};
use self::fly_straight_towards::OMINOUS_SPAWNING;
use self::fly_towards_position::{ENCHANT, NAUTILUS, VAULT_CONNECTION};
use self::geyser_eruption::GeyserEruptionProvider;
use self::geyser_plume::GEYSER_PLUME;
use self::glow::{GLOW, SCRAPE, WAX_OFF, WAX_ON};
use self::gust::{GUST, SMALL_GUST};
use self::gust_seed::GustSeedProvider;
use self::heart::{ANGRY_VILLAGER, HEART};
use self::huge_explosion::HUGE_EXPLOSION;
use self::huge_explosion_seed::HugeExplosionSeedProvider;
use self::lava::lava_particle;
use self::note::NOTE;
use self::noxious_gas_cloud::NoxiousGasCloudProvider;
use self::player_cloud::{CLOUD, SNEEZE};
use self::portal::{PORTAL, REVERSE_PORTAL};
use self::sculk_charge::SCULK_CHARGE;
use self::sculk_charge_pop::SCULK_CHARGE_POP;
use self::shriek::SHRIEK;
use self::simple_vertical::{PAUSE_MOB_GROWTH, RESET_MOB_GROWTH};
use self::spell::{INSTANT_EFFECT, MOB_EFFECT, SPELL, WITCH};
use self::spit::SPIT;
use self::squid_ink::{GLOW_SQUID_INK, SQUID_INK};
use self::sulfur_bubble::SULFUR_BUBBLE;
use self::suspended::{CRIMSON_SPORE, SPORE_BLOSSOM_AIR, UNDERWATER, WARPED_SPORE};
use self::suspended_town::{DOLPHIN, HAPPY_VILLAGER, SUSPENDED_TOWN};
pub(crate) use self::terrain::TerrainParticle;
use self::terrain::{CrumblingProvider, DustPillarProvider, TerrainProvider};
use self::totem::TOTEM;
use self::trail::TRAIL;
use self::trial_spawner_detection::TRIAL_SPAWNER_DETECTION;
use self::vibration_signal::VIBRATION;
use self::wake::WAKE;
use self::water_drop::SPLASH;

pub(crate) fn register_builtin_providers(
    types: &ParticleTypes,
    resources: &mut MappedParticleResources,
) {
    macro_rules! sprites {
        ($($field:ident => $registration:expr),* $(,)?) => {
            $(resources.register_sprite_provider(Rc::clone(&types.$field), &$registration);)*
        };
    }

    sprites! {
        cherry_leaves => CHERRY,
        pale_oak_leaves => PALE_OAK,
        red_poplar_leaves => POPLAR,
        orange_poplar_leaves => POPLAR,
        yellow_poplar_leaves => POPLAR,
        tinted_leaves => TINTED,
        firework => SPARK,
        flash => FLASH,
        shriek => SHRIEK,
        sculk_charge => SCULK_CHARGE,
        sculk_charge_pop => SCULK_CHARGE_POP,
        sulfur_cube_goo => SULFUR_CUBE,
        fishing => WAKE,
        totem_of_undying => TOTEM,
        squid_ink => SQUID_INK,
        glow_squid_ink => GLOW_SQUID_INK,
        dust => DUST,
        smoke => SMOKE,
        flame => FLAME,
        soul_fire_flame => FLAME,
        copper_fire_flame => FLAME,
        end_rod => END_ROD,
        cloud => CLOUD,
        sneeze => SNEEZE,
        entity_effect => MOB_EFFECT,
        effect => INSTANT_EFFECT,
        instant_effect => INSTANT_EFFECT,
        infested => SPELL,
        raid_omen => SPELL,
        trial_omen => SPELL,
        witch => WITCH,
        bubble => BUBBLE,
    }
    resources.register(Rc::clone(&types.block), Rc::new(TerrainProvider));
    resources.register(Rc::clone(&types.block_marker), Rc::new(BlockMarkerProvider));
    resources.register(Rc::clone(&types.block_crumble), Rc::new(CrumblingProvider));
    resources.register(Rc::clone(&types.item), Rc::new(ItemProvider));
    resources.register(
        Rc::clone(&types.item_slime),
        Rc::new(FixedItemProvider::SLIME),
    );
    resources.register(
        Rc::clone(&types.item_cobweb),
        Rc::new(FixedItemProvider::COBWEB),
    );
    resources.register(
        Rc::clone(&types.item_snowball),
        Rc::new(FixedItemProvider::SNOWBALL),
    );
    sprites! {
        small_flame => SMALL_FLAME,
        large_smoke => LARGE_SMOKE,
        campfire_cosy_smoke => COSY,
        campfire_signal_smoke => SIGNAL,
        lava => lava_particle(Rc::clone(&types.smoke)),
        underwater => UNDERWATER,
        dripping_water => drip_hang_water(Rc::clone(&types.falling_water)),
        falling_water => drip_fall_water(Rc::clone(&types.splash)),
        splash => SPLASH,
        dripping_lava => drip_hang_lava(Rc::clone(&types.falling_lava)),
        falling_lava => drip_fall_lava(Rc::clone(&types.landing_lava)),
        landing_lava => DRIP_LAND_LAVA,
        dripping_obsidian_tear => drip_hang_obsidian_tear(Rc::clone(&types.falling_obsidian_tear)),
        falling_obsidian_tear => drip_fall_obsidian_tear(Rc::clone(&types.landing_obsidian_tear)),
        landing_obsidian_tear => DRIP_LAND_OBSIDIAN_TEAR,
        dripping_honey => drip_hang_honey(Rc::clone(&types.falling_honey)),
        falling_honey => drip_fall_honey(Rc::clone(&types.landing_honey)),
        landing_honey => DRIP_LAND_HONEY,
        portal => PORTAL,
        enchant => ENCHANT,
        reverse_portal => REVERSE_PORTAL,
        bubble_column_up => BUBBLE_COLUMN_UP,
        current_down => WATER_CURRENT_DOWN,
        mycelium => SUSPENDED_TOWN,
        falling_spore_blossom => DRIP_FALL_SPORE_BLOSSOM,
        spore_blossom_air => SPORE_BLOSSOM_AIR,
        white_smoke => WHITE_SMOKE,
        happy_villager => HAPPY_VILLAGER,
        dust_color_transition => DUST_COLOR_TRANSITION,
        sulfur_bubbles => SULFUR_BUBBLE,
        falling_dust => FallingDustParticleRegistration,
        composter => suspended_town::COMPOSTER_FILL,
        wax_on => WAX_ON,
        wax_off => WAX_OFF,
        scrape => SCRAPE,
        electric_spark => glow::ELECTRIC_SPARK,
    }
    resources.register(Rc::clone(&types.dust_pillar), Rc::new(DustPillarProvider));
    sprites! {
        egg_crack => suspended_town::EGG_CRACK,
        explosion => HUGE_EXPLOSION,
    }
    resources.register(
        Rc::clone(&types.noxious_gas_cloud),
        Rc::new(NoxiousGasCloudProvider::new(Rc::clone(&types.noxious_gas))),
    );
    resources.register(
        Rc::clone(&types.explosion_emitter),
        Rc::new(HugeExplosionSeedProvider::new(Rc::clone(&types.explosion))),
    );
    sprites! {
        dragon_breath => DRAGON_BREATH,
        heart => HEART,
        note => NOTE,
        crit => CRIT,
        enchanted_hit => ENCHANTED_HIT,
        damage_indicator => DAMAGE_INDICATOR,
        sweep_attack => ATTACK_SWEEP,
        angry_villager => ANGRY_VILLAGER,
        sonic_boom => huge_explosion::SONIC_BOOM,
        snowflake => snowflake::SNOWFLAKE,
        soul => soul::SOUL,
        sculk_soul => soul::SCULK_SOUL,
        gust => GUST,
        small_gust => SMALL_GUST,
    }
    resources.register(
        Rc::clone(&types.gust_emitter_large),
        Rc::new(GustSeedProvider::new(3.0, 7, 0, Rc::clone(&types.gust))),
    );
    resources.register(
        Rc::clone(&types.gust_emitter_small),
        Rc::new(GustSeedProvider::new(1.0, 3, 2, Rc::clone(&types.gust))),
    );
    sprites! {
        poof => EXPLODE,
        rain => water_drop::RAIN,
        ash => ASH,
        white_ash => WHITE_ASH,
        spit => SPIT,
        bubble_pop => BUBBLE_POP,
        crimson_spore => CRIMSON_SPORE,
        warped_spore => WARPED_SPORE,
        dolphin => DOLPHIN,
        glow => GLOW,
        firefly => FIREFLY,
        nautilus => NAUTILUS,
        vault_connection => VAULT_CONNECTION,
        ominous_spawning => OMINOUS_SPAWNING,
        dripping_dripstone_lava => drip_hang_lava(Rc::clone(&types.falling_dripstone_lava)),
        dripping_dripstone_water => drip_hang_water(Rc::clone(&types.falling_dripstone_water)),
        falling_dripstone_lava => dripstone_fall_lava(Rc::clone(&types.landing_lava)),
        falling_dripstone_water => dripstone_fall_water(Rc::clone(&types.splash)),
        falling_nectar => NECTAR_FALL,
        pause_mob_growth => PAUSE_MOB_GROWTH,
        reset_mob_growth => RESET_MOB_GROWTH,
        dust_plume => DUST_PLUME,
        noxious_gas => NOXIOUS_GAS,
        trial_spawner_detection => TRIAL_SPAWNER_DETECTION,
        trial_spawner_detection_ominous => TRIAL_SPAWNER_DETECTION,
        geyser_base => GEYSER_BASE,
        geyser_poof => GEYSER_BASE,
        geyser_plume => GEYSER_PLUME,
        vibration => VIBRATION,
        trail => TRAIL,
    }
    resources.register(
        Rc::clone(&types.geyser),
        Rc::new(GeyserEruptionProvider::new(
            Rc::clone(&types.geyser_plume),
            Rc::clone(&types.geyser_base),
            Rc::clone(&types.geyser_poof),
        )),
    );
    resources.register(
        Rc::clone(&types.elder_guardian),
        Rc::new(ElderGuardianProvider),
    );
}
