use super::EnvironmentAttribute;
use super::ambient::{AmbientSounds, BackgroundMusic, ParticleOptions};
use super::lerp::{argb_from_packed, rgb_from_packed};
use super::modifier::MobSpawnSettings;
use super::types::{
    AttributeRange as Range, AttributeType, AttributeValue as V, BedRule, MoonPhase, TriState,
};

macro_rules! attributes {
    ($($name:ident: $key:literal => $type:ident, $value:expr $(, $field:ident = $setting:expr)*;)+) => {
        $(
            pub static $name: EnvironmentAttribute = EnvironmentAttribute {
                $($field: $setting,)*
                ..EnvironmentAttribute::new(concat!("minecraft:", $key), AttributeType::$type, || $value)
            };
        )+

        pub struct EnvironmentAttributes;

        impl EnvironmentAttributes {
            pub const ALL: &[&EnvironmentAttribute] = &[$(&$name),+];

            pub fn get(key: &str) -> Option<&'static EnvironmentAttribute> {
                let key = key.strip_prefix("minecraft:").unwrap_or(key);
                match key {
                    $($key => Some(&$name),)+
                    _ => None,
                }
            }
        }
    };
}

attributes! {
    FOG_COLOR: "visual/fog_color" => Rgb, V::Rgb(rgb_from_packed(0)), syncable = true, spatially_interpolated = true;
    FOG_START_DISTANCE: "visual/fog_start_distance" => Float, V::Float(0.0), syncable = true, spatially_interpolated = true;
    FOG_END_DISTANCE: "visual/fog_end_distance" => Float, V::Float(1024.0), syncable = true, spatially_interpolated = true, range = Range::NON_NEGATIVE_FLOAT;
    SKY_FOG_END_DISTANCE: "visual/sky_fog_end_distance" => Float, V::Float(512.0), syncable = true, spatially_interpolated = true, range = Range::NON_NEGATIVE_FLOAT;
    CLOUD_FOG_END_DISTANCE: "visual/cloud_fog_end_distance" => Float, V::Float(2048.0), syncable = true, spatially_interpolated = true, range = Range::NON_NEGATIVE_FLOAT;
    WATER_FOG_COLOR: "visual/water_fog_color" => Rgb, V::Rgb(rgb_from_packed(0x50533)), syncable = true, spatially_interpolated = true;
    WATER_FOG_START_DISTANCE: "visual/water_fog_start_distance" => Float, V::Float(-8.0), syncable = true, spatially_interpolated = true;
    WATER_FOG_END_DISTANCE: "visual/water_fog_end_distance" => Float, V::Float(96.0), syncable = true, spatially_interpolated = true, range = Range::NON_NEGATIVE_FLOAT;
    SKY_COLOR: "visual/sky_color" => Rgb, V::Rgb(rgb_from_packed(0)), syncable = true, spatially_interpolated = true;
    SUNRISE_SUNSET_COLOR: "visual/sunrise_sunset_color" => Argb, V::Argb(argb_from_packed(0)), syncable = true, spatially_interpolated = true;
    CLOUD_COLOR: "visual/cloud_color" => Argb, V::Argb(argb_from_packed(0)), syncable = true, spatially_interpolated = true;
    CLOUD_HEIGHT: "visual/cloud_height" => Float, V::Float(192.33), syncable = true, spatially_interpolated = true;
    SUN_ANGLE: "visual/sun_angle" => AngleDegrees, V::Float(0.0), syncable = true, spatially_interpolated = true;
    MOON_ANGLE: "visual/moon_angle" => AngleDegrees, V::Float(0.0), syncable = true, spatially_interpolated = true;
    STAR_ANGLE: "visual/star_angle" => AngleDegrees, V::Float(0.0), syncable = true, spatially_interpolated = true;
    MOON_PHASE: "visual/moon_phase" => MoonPhase, V::MoonPhase(MoonPhase::FullMoon), syncable = true;
    STAR_BRIGHTNESS: "visual/star_brightness" => Float, V::Float(0.0), syncable = true, spatially_interpolated = true, range = Range::UNIT_FLOAT;
    BLOCK_LIGHT_TINT: "visual/block_light_tint" => Rgb, V::Rgb(rgb_from_packed(0xffd88c)), syncable = true, spatially_interpolated = true;
    SKY_LIGHT_COLOR: "visual/sky_light_color" => Rgb, V::Rgb(rgb_from_packed(0xffffff)), syncable = true, spatially_interpolated = true;
    SKY_LIGHT_FACTOR: "visual/sky_light_factor" => Float, V::Float(1.0), syncable = true, spatially_interpolated = true, range = Range::UNIT_FLOAT;
    NIGHT_VISION_COLOR: "visual/night_vision_color" => Rgb, V::Rgb(rgb_from_packed(0x999999)), syncable = true, spatially_interpolated = true;
    AMBIENT_LIGHT_COLOR: "visual/ambient_light_color" => Rgb, V::Rgb(rgb_from_packed(0)), syncable = true, spatially_interpolated = true;
    DEFAULT_DRIPSTONE_PARTICLE: "visual/default_dripstone_particle" => Particle, V::Particle(ParticleOptions::simple("minecraft:dripping_dripstone_water")), syncable = true;
    AMBIENT_PARTICLES: "visual/ambient_particles" => AmbientParticles, V::AmbientParticles(Vec::new()), syncable = true;
    BACKGROUND_MUSIC: "audio/background_music" => BackgroundMusic, V::BackgroundMusic(BackgroundMusic::EMPTY), syncable = true;
    MUSIC_VOLUME: "audio/music_volume" => Float, V::Float(1.0), syncable = true, range = Range::UNIT_FLOAT;
    AMBIENT_SOUNDS: "audio/ambient_sounds" => AmbientSounds, V::AmbientSounds(AmbientSounds::EMPTY), syncable = true;
    FIREFLY_BUSH_SOUNDS: "audio/firefly_bush_sounds" => Boolean, V::Boolean(false), syncable = true;
    SKY_LIGHT_LEVEL: "gameplay/sky_light_level" => Float, V::Float(15.0), syncable = true, positional = false, range = Range::of_float(0.0, 15.0);
    CAN_START_RAID: "gameplay/can_start_raid" => Boolean, V::Boolean(true);
    WATER_EVAPORATES: "gameplay/water_evaporates" => Boolean, V::Boolean(false), syncable = true;
    BED_RULE: "gameplay/bed_rule" => BedRule, V::BedRule(BedRule::can_sleep_when_dark());
    STRAW_BED_RULE: "gameplay/straw_bed_rule" => BedRule, V::BedRule(BedRule::destroy_on_leave());
    RESPAWN_ANCHOR_WORKS: "gameplay/respawn_anchor_works" => Boolean, V::Boolean(false);
    NETHER_PORTAL_SPAWNS_PIGLINS: "gameplay/nether_portal_spawns_piglin" => Boolean, V::Boolean(false);
    FAST_LAVA: "gameplay/fast_lava" => Boolean, V::Boolean(false), syncable = true, positional = false;
    INCREASED_FIRE_BURNOUT: "gameplay/increased_fire_burnout" => Boolean, V::Boolean(false);
    EYEBLOSSOM_OPEN: "gameplay/eyeblossom_open" => TriState, V::TriState(TriState::Default);
    TURTLE_EGG_HATCH_CHANCE: "gameplay/turtle_egg_hatch_chance" => Float, V::Float(0.002), range = Range::UNIT_FLOAT;
    PIGLINS_ZOMBIFY: "gameplay/piglins_zombify" => Boolean, V::Boolean(true), syncable = true;
    SNOW_GOLEM_MELTS: "gameplay/snow_golem_melts" => Boolean, V::Boolean(false);
    CREAKING_ACTIVE: "gameplay/creaking_active" => Boolean, V::Boolean(false), syncable = true;
    SURFACE_SLIME_SPAWN_CHANCE: "gameplay/surface_slime_spawn_chance" => Float, V::Float(0.0), range = Range::UNIT_FLOAT;
    CAT_WAKING_UP_GIFT_CHANCE: "gameplay/cat_waking_up_gift_chance" => Float, V::Float(0.0), range = Range::UNIT_FLOAT;
    BEES_STAY_IN_HIVE: "gameplay/bees_stay_in_hive" => Boolean, V::Boolean(false);
    MONSTERS_BURN: "gameplay/monsters_burn" => Boolean, V::Boolean(false);
    CAN_PILLAGER_PATROL_SPAWN: "gameplay/can_pillager_patrol_spawn" => Boolean, V::Boolean(true);
    NATURAL_MOB_SPAWNS: "gameplay/natural_mob_spawns" => MobSpawnSettings, V::MobSpawnSettings(MobSpawnSettings::default()), full_resolution_biomes = true;
    CREATURE_WORLD_GEN_SPAWN_PROBABILITY: "gameplay/creature_world_gen_spawn_probability" => Float, V::Float(0.1), range = Range::UNIT_FLOAT_EPSILON;
    VILLAGER_ACTIVITY: "gameplay/villager_activity" => Activity, V::Activity("minecraft:idle".into());
    BABY_VILLAGER_ACTIVITY: "gameplay/baby_villager_activity" => Activity, V::Activity("minecraft:idle".into());
}
