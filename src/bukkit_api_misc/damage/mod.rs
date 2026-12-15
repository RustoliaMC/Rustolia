//! `org.bukkit.damage` damage-type contracts and their enumeration.

/// `DamageScaling`: how difficulty scales a damage type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DamageScaling {
    Never,
    WhenCausedByLivingNonPlayer,
    Always,
}

/// `DeathMessageType`: how a death is announced.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeathMessageType {
    Default,
    FallVariants,
    IntentionalGameDesign,
}

/// `DamageEffect`: the sound/particle effect for a damage type. In Paper the
/// concrete effects come from the registry; only the identity is modelled here.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DamageEffect {
    Hurt,
    Thorns,
    Drowning,
    Burning,
    Poking,
    Freezing,
}

impl DamageEffect {
    /// The registry key for this effect.
    pub const fn key(self) -> &'static str {
        match self {
            DamageEffect::Hurt => "hurt",
            DamageEffect::Thorns => "thorns",
            DamageEffect::Drowning => "drowning",
            DamageEffect::Burning => "burning",
            DamageEffect::Poking => "poking",
            DamageEffect::Freezing => "freezing",
        }
    }
}

/// A damage type (`org.bukkit.damage.DamageType`). The registry-provided
/// scaling, effect and death-message behaviour are pure data and carried here.
#[derive(Clone, Debug, PartialEq)]
pub struct DamageType {
    key: String,
    scaling: DamageScaling,
    effect: DamageEffect,
    death_message: DeathMessageType,
    exhaustion: f32,
}

impl DamageType {
    /// Construct a damage type with its key and observable attributes.
    pub fn new(
        key: &str,
        scaling: DamageScaling,
        effect: DamageEffect,
        death_message: DeathMessageType,
        exhaustion: f32,
    ) -> Self {
        DamageType {
            key: key.to_string(),
            scaling,
            effect,
            death_message,
            exhaustion,
        }
    }

    /// The namespaced key (without namespace) of this damage type.
    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn damage_scaling(&self) -> DamageScaling {
        self.scaling
    }

    pub fn damage_effect(&self) -> DamageEffect {
        self.effect
    }

    pub fn death_message_type(&self) -> DeathMessageType {
        self.death_message
    }

    pub fn exhaustion(&self) -> f32 {
        self.exhaustion
    }
}

/// The damage types enumerated as `public static final` fields on Paper's
/// `DamageType`, each keyed to the `minecraft:damage_type` registry.
pub mod types {
    /// `(variant_name, registry_key)` pairs in Java declaration order.
    pub const NAMES: &[(&str, &str)] = &[
        ("ARROW", "arrow"),
        ("BAD_RESPAWN_POINT", "bad_respawn_point"),
        ("CACTUS", "cactus"),
        ("CAMPFIRE", "campfire"),
        ("CRAMMING", "cramming"),
        ("DRAGON_BREATH", "dragon_breath"),
        ("DROWN", "drown"),
        ("DRY_OUT", "dry_out"),
        ("ENDER_PEARL", "ender_pearl"),
        ("EXPLOSION", "explosion"),
        ("FALL", "fall"),
        ("FALLING_ANVIL", "falling_anvil"),
        ("FALLING_BLOCK", "falling_block"),
        ("FALLING_STALACTITE", "falling_stalactite"),
        ("FIREBALL", "fireball"),
        ("FIREWORKS", "fireworks"),
        ("FLY_INTO_WALL", "fly_into_wall"),
        ("FREEZE", "freeze"),
        ("GENERIC", "generic"),
        ("GENERIC_KILL", "generic_kill"),
        ("HOT_FLOOR", "hot_floor"),
        ("IN_FIRE", "in_fire"),
        ("IN_WALL", "in_wall"),
        ("INDIRECT_MAGIC", "indirect_magic"),
        ("LAVA", "lava"),
        ("LIGHTNING_BOLT", "lightning_bolt"),
        ("MACE_SMASH", "mace_smash"),
        ("MAGIC", "magic"),
        ("MOB_ATTACK", "mob_attack"),
        ("MOB_ATTACK_NO_AGGRO", "mob_attack_no_aggro"),
        ("MOB_PROJECTILE", "mob_projectile"),
        ("ON_FIRE", "on_fire"),
        ("OUT_OF_WORLD", "out_of_world"),
        ("OUTSIDE_BORDER", "outside_border"),
        ("PLAYER_ATTACK", "player_attack"),
        ("PLAYER_EXPLOSION", "player_explosion"),
        ("SONIC_BOOM", "sonic_boom"),
        ("SPEAR", "spear"),
        ("SPIT", "spit"),
        ("STALAGMITE", "stalagmite"),
        ("STARVE", "starve"),
        ("STING", "sting"),
        ("SULFUR_CUBE_HOT", "sulfur_cube_hot"),
        ("SWEET_BERRY_BUSH", "sweet_berry_bush"),
        ("THORNS", "thorns"),
        ("THROWN", "thrown"),
        ("TRIDENT", "trident"),
        ("UNATTRIBUTED_FIREBALL", "unattributed_fireball"),
        ("WIND_CHARGE", "wind_charge"),
        ("WITHER", "wither"),
        ("WITHER_SKULL", "wither_skull"),
    ];
}
