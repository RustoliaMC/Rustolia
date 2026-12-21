//! Damage tag lookups shared by combat and loot. An explicitly empty tag
//! overrides the built-in membership just like a nonempty replacement.
use crate::registry::RegistrySnapshot;

#[derive(Clone, Copy)]
pub(crate) struct DamageTags<'a> {
    registry: &'a RegistrySnapshot,
    cause: &'a str,
    pub id: Option<u32>,
}

impl<'a> DamageTags<'a> {
    pub fn new(registry: &'a RegistrySnapshot, cause: &'a str) -> Self {
        let name;
        let key = if cause.contains(':') {
            cause
        } else {
            name = format!("minecraft:{cause}");
            &name
        };
        Self {
            registry,
            cause,
            id: registry.id("minecraft:damage_type", key),
        }
    }

    pub fn has(self, tag: &str) -> bool {
        if let Some(ids) = self.registry.damage_tag(tag) {
            return self.id.is_some_and(|id| ids.contains(&id));
        }
        let cause = self.cause;
        let path = cause.strip_prefix("minecraft:").unwrap_or(cause);
        match tag {
            "minecraft:bypasses_armor" => bypasses_armor(cause),
            "minecraft:bypasses_shield" => bypasses_shield(cause),
            "minecraft:bypasses_invulnerability" | "minecraft:bypasses_resistance" => {
                bypasses_invulnerability(cause)
            }
            "minecraft:bypasses_cooldown" => bypasses_cooldown(cause),
            "minecraft:bypasses_effects" => path == "starve",
            "minecraft:bypasses_enchantments" => path == "sonic_boom",
            "minecraft:is_fire" => is_fire(cause),
            "minecraft:is_projectile" => is_projectile(cause),
            "minecraft:is_fall" => is_fall(cause),
            "minecraft:is_explosion" | "minecraft:always_hurts_ender_dragons" => {
                is_explosion(cause)
            }
            "minecraft:is_drowning" | "minecraft:wither_immune_to" => path == "drown",
            "minecraft:always_most_significant_fall" => path == "out_of_world",
            "minecraft:is_freezing" => path == "freeze",
            "minecraft:is_lightning" => path == "lightning_bolt",
            "minecraft:no_knockback" => no_knockback(cause),
            "minecraft:witch_resistant_to" => {
                matches!(path, "magic" | "indirect_magic" | "sonic_boom" | "thorns")
            }
            "minecraft:damages_helmet" => matches!(
                path,
                "falling_block" | "falling_anvil" | "falling_stalactite"
            ),
            "minecraft:burn_from_stepping" => {
                matches!(path, "campfire" | "hot_floor" | "sulfur_cube_hot")
            }
            "minecraft:bypasses_wolf_armor" => matches!(
                path,
                "out_of_world"
                    | "generic_kill"
                    | "cramming"
                    | "drown"
                    | "dry_out"
                    | "freeze"
                    | "in_wall"
                    | "indirect_magic"
                    | "magic"
                    | "outside_border"
                    | "starve"
                    | "thorns"
                    | "wither"
            ),
            "minecraft:always_triggers_silverfish" => path == "magic",
            "minecraft:always_kills_armor_stands" => always_kills_armor_stands(cause),
            "minecraft:is_player_attack" => is_player_attack(cause),
            _ => false,
        }
    }

    pub fn bypasses_protection(self) -> bool {
        self.has("minecraft:bypasses_effects")
            || self.has("minecraft:bypasses_enchantments")
            || self.has("minecraft:bypasses_invulnerability")
    }
}

pub(crate) fn bypasses_armor(cause: &str) -> bool {
    matches!(
        cause.strip_prefix("minecraft:").unwrap_or(cause),
        "on_fire"
            | "in_wall"
            | "cramming"
            | "drown"
            | "fly_into_wall"
            | "generic"
            | "wither"
            | "dragon_breath"
            | "starve"
            | "fall"
            | "ender_pearl"
            | "freeze"
            | "stalagmite"
            | "magic"
            | "indirect_magic"
            | "out_of_world"
            | "generic_kill"
            | "sonic_boom"
            | "outside_border"
    )
}

pub(crate) fn bypasses_shield(cause: &str) -> bool {
    bypasses_armor(cause)
        || matches!(
            cause.strip_prefix("minecraft:").unwrap_or(cause),
            "cactus"
                | "campfire"
                | "dry_out"
                | "falling_anvil"
                | "falling_stalactite"
                | "hot_floor"
                | "sulfur_cube_hot"
                | "in_fire"
                | "lava"
                | "lightning_bolt"
                | "sweet_berry_bush"
        )
}

pub(crate) fn bypasses_invulnerability(cause: &str) -> bool {
    matches!(
        cause.strip_prefix("minecraft:").unwrap_or(cause),
        "out_of_world" | "generic_kill"
    )
}

pub(crate) fn bypasses_cooldown(cause: &str) -> bool {
    cause.strip_prefix("minecraft:").unwrap_or(cause) == "generic_kill"
}

pub(crate) fn is_projectile(cause: &str) -> bool {
    matches!(
        cause.strip_prefix("minecraft:").unwrap_or(cause),
        "arrow"
            | "trident"
            | "mob_projectile"
            | "fireball"
            | "unattributed_fireball"
            | "wither_skull"
            | "thrown"
            | "wind_charge"
    )
}

pub(crate) fn no_knockback(cause: &str) -> bool {
    matches!(
        cause.strip_prefix("minecraft:").unwrap_or(cause),
        "explosion"
            | "player_explosion"
            | "bad_respawn_point"
            | "in_fire"
            | "lightning_bolt"
            | "on_fire"
            | "lava"
            | "hot_floor"
            | "sulfur_cube_hot"
            | "in_wall"
            | "cramming"
            | "drown"
            | "starve"
            | "cactus"
            | "fall"
            | "ender_pearl"
            | "fly_into_wall"
            | "out_of_world"
            | "generic"
            | "magic"
            | "wither"
            | "dragon_breath"
            | "dry_out"
            | "sweet_berry_bush"
            | "freeze"
            | "stalagmite"
            | "outside_border"
            | "generic_kill"
            | "campfire"
            | "spear"
    )
}

pub(crate) fn is_fire(cause: &str) -> bool {
    matches!(
        cause.strip_prefix("minecraft:").unwrap_or(cause),
        "in_fire"
            | "campfire"
            | "on_fire"
            | "lava"
            | "hot_floor"
            | "sulfur_cube_hot"
            | "unattributed_fireball"
            | "fireball"
    )
}

pub(crate) fn is_fall(cause: &str) -> bool {
    matches!(
        cause.strip_prefix("minecraft:").unwrap_or(cause),
        "fall" | "ender_pearl" | "stalagmite"
    )
}

pub(crate) fn is_explosion(cause: &str) -> bool {
    matches!(
        cause.strip_prefix("minecraft:").unwrap_or(cause),
        "fireworks" | "explosion" | "player_explosion" | "bad_respawn_point"
    )
}

pub(crate) fn always_kills_armor_stands(cause: &str) -> bool {
    matches!(
        cause.strip_prefix("minecraft:").unwrap_or(cause),
        "arrow" | "trident" | "fireball" | "wither_skull" | "wind_charge"
    )
}

pub(crate) fn is_player_attack(cause: &str) -> bool {
    matches!(
        cause.strip_prefix("minecraft:").unwrap_or(cause),
        "player_attack" | "spear" | "mace_smash"
    )
}
