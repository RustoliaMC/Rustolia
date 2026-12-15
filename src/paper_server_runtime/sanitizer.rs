use super::Key;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum ObfuscationLevel {
    None,
    Oversized,
    All,
}

#[derive(Debug, Copy, Clone)]
pub struct ItemObfuscationSession<'a> {
    pub level: ObfuscationLevel,
    pub item_model: Option<&'a Key>,
}

impl ItemObfuscationSession<'_> {
    pub fn for_item<'a>(self, item_model: Option<&'a Key>) -> ItemObfuscationSession<'a> {
        ItemObfuscationSession { item_model, ..self }
    }
    pub fn oversized(self) -> Self {
        Self {
            level: ObfuscationLevel::Oversized,
            ..self
        }
    }
}

type Override<T> = fn(T) -> T;
#[derive(Debug, Clone)]
pub struct AssetConfiguration {
    pub sanitize_count: bool,
    pub dont_obfuscate: BTreeSet<Key>,
    pub also_obfuscate: BTreeSet<Key>,
}

#[derive(Debug, Clone)]
pub struct BoundConfiguration<T> {
    sanitize_count: bool,
    mutations: BTreeMap<Key, Option<Override<T>>>,
}

const BASE: &[&str] = &[
    "max_stack_size",
    "max_damage",
    "damage",
    "unbreakable",
    "custom_name",
    "item_name",
    "lore",
    "rarity",
    "enchantments",
    "can_place_on",
    "can_break",
    "attribute_modifiers",
    "tooltip_display",
    "repair_cost",
    "use_remainder",
    "food",
    "damage_resistant",
    "tool",
    "enchantable",
    "repairable",
    "glider",
    "tooltip_style",
    "death_protection",
    "stored_enchantments",
    "map_id",
    "potion_contents",
    "suspicious_stew_effects",
    "writable_book_content",
    "written_book_content",
    "custom_data",
    "entity_data",
    "bucket_entity_data",
    "block_entity_data",
    "instrument",
    "ominous_bottle_amplifier",
    "jukebox_playable",
    "lodestone_tracker",
    "fireworks",
    "note_block_sound",
    "bees",
    "lock",
    "container_loot",
];

impl<T> BoundConfiguration<T> {
    pub fn bind(config: &AssetConfiguration, overrides: &BTreeMap<Key, Override<T>>) -> Self {
        let mut keys: BTreeSet<_> = BASE
            .iter()
            .filter_map(|name| Key::parse(name).ok())
            .collect();
        keys.extend(config.also_obfuscate.iter().cloned());
        Self {
            sanitize_count: config.sanitize_count,
            mutations: keys
                .difference(&config.dont_obfuscate)
                .map(|key| (key.clone(), overrides.get(key).copied()))
                .collect(),
        }
    }
}

pub struct ItemObfuscationBinding<T> {
    pub base: BoundConfiguration<T>,
    pub overrides: BTreeMap<Key, BoundConfiguration<T>>,
}

impl<T> ItemObfuscationBinding<T> {
    fn asset(&self, session: ItemObfuscationSession<'_>) -> &BoundConfiguration<T> {
        session
            .item_model
            .and_then(|id| self.overrides.get(id))
            .unwrap_or(&self.base)
    }

    pub fn sanitize_count(&self, session: ItemObfuscationSession<'_>, count: u32) -> u32 {
        if session.level == ObfuscationLevel::All && self.asset(session).sanitize_count {
            1
        } else {
            count
        }
    }

    pub fn should_drop(&self, session: ItemObfuscationSession<'_>, component: &Key) -> bool {
        session.level == ObfuscationLevel::All
            && self
                .asset(session)
                .mutations
                .get(component)
                .is_some_and(Option::is_none)
    }

    pub fn sanitize(
        &self,
        session: ItemObfuscationSession<'_>,
        component: &Key,
        value: Option<T>,
    ) -> Option<T> {
        if session.level != ObfuscationLevel::All {
            return value;
        }
        match self.asset(session).mutations.get(component) {
            Some(Some(transform)) => value.map(transform),
            Some(None) => None,
            None => value,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Projectile {
    Arrow,
    Firework,
}

pub struct OversizedSanitizer {
    pub dont_sanitize: BTreeSet<Key>,
}

impl OversizedSanitizer {
    fn enabled(&self, level: ObfuscationLevel, component: &str) -> bool {
        level != ObfuscationLevel::None
            && !self
                .dont_sanitize
                .iter()
                .any(|key| key.parts() == ("minecraft", component))
    }

    pub fn projectiles(
        &self,
        level: ObfuscationLevel,
        charged: &[Projectile],
    ) -> Option<Projectile> {
        if charged.is_empty() || !self.enabled(level, "charged_projectiles") {
            return None;
        }
        Some(if charged.contains(&Projectile::Firework) {
            Projectile::Firework
        } else {
            Projectile::Arrow
        })
    }

    pub fn container<'a, T>(&self, level: ObfuscationLevel, items: &'a [T]) -> &'a [T] {
        if self.enabled(level, "container") {
            &[]
        } else {
            items
        }
    }

    /// Each emitted count represents a stack of paper in the encoded bundle.
    pub fn bundle(
        &self,
        level: ObfuscationLevel,
        nonempty: bool,
        used_sixty_fourths: i32,
    ) -> Option<impl Iterator<Item = u8>> {
        if !nonempty || !self.enabled(level, "bundle_contents") {
            return None;
        }
        let used = used_sixty_fourths.max(1) as u32;
        let full = used / 64;
        let remainder = (used % 64) as u8;
        Some(std::iter::repeat_n(64, full as usize).chain((remainder != 0).then_some(remainder)))
    }
}
