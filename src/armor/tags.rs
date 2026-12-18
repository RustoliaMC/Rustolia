//! Builtin memberships shared by mob damage and player damage sources.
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

pub(crate) fn bypasses_protection(cause: &str) -> bool {
    bypasses_invulnerability(cause)
        || cause.strip_prefix("minecraft:").unwrap_or(cause) == "sonic_boom"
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
