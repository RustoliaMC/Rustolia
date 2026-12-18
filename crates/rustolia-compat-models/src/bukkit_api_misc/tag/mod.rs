//! `org.bukkit.tag` registry tags.

/// A registry tag: a named set of registry entries (`org.bukkit.Tag`).
///
/// The API exposes tag membership through generated constants; the members are
/// registry data supplied by the host, so [`Tag::is_tagged`] is delegated.
pub trait Tag<T> {
    /// The namespaced key of this tag, e.g. `minecraft:is_fire`.
    fn key(&self) -> &str;
    /// Whether `entry` belongs to the tag.
    fn is_tagged(&self, entry: &T) -> bool;
}

/// `DamageTypeTags`: the `minecraft:damage_type` tags used by damage logic.
pub mod damage_type_tags {
    use super::super::damage::DamageType;
    use super::Tag;

    /// The damage-type tag keys enumerated by `org.bukkit.tag.DamageTypeTags`.
    pub const TAGS: &[&str] = &[
        "always_hurts_ender_dragons",
        "always_kills_armor_stands",
        "always_most_significant_fall",
        "always_triggers_silverfish",
        "avoids_guardian_thorns",
        "burn_from_stepping",
        "burns_armor_stands",
        "bypasses_armor",
        "bypasses_cooldown",
        "bypasses_effects",
        "bypasses_enchantments",
        "bypasses_invulnerability",
        "bypasses_resistance",
        "bypasses_shield",
        "bypasses_wolf_armor",
        "can_break_armor_stand",
        "damages_helmet",
        "ignites_armor_stands",
        "is_drowning",
        "is_explosion",
        "is_fall",
        "is_fire",
        "is_freezing",
        "is_lightning",
        "is_player_attack",
        "is_projectile",
        "mace_smash",
        "no_anger",
        "no_impact",
        "no_knockback",
        "no_wolf_retaliation",
        "panic_causes",
        "panic_environmental_causes",
        "sulfur_cube_with_block_immune_to",
        "witch_resistant_to",
        "wither_immune_to",
    ];

    /// A `Tag<DamageType>` identified by its key with host-supplied membership.
    #[derive(Clone, Debug, Eq, PartialEq)]
    pub struct DamageTypeTag {
        key: String,
        members: Vec<String>,
    }

    impl DamageTypeTag {
        /// Build a tag with the given key and member damage-type ids.
        pub fn new(key: &str, members: Vec<String>) -> Self {
            DamageTypeTag {
                key: key.to_string(),
                members,
            }
        }
    }

    impl Tag<DamageType> for DamageTypeTag {
        fn key(&self) -> &str {
            &self.key
        }

        fn is_tagged(&self, entry: &DamageType) -> bool {
            self.members.iter().any(|member| member == entry.key())
        }
    }
}

pub use damage_type_tags::DamageTypeTag;
