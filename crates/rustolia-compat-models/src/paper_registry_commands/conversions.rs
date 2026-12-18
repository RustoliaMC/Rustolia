//! Registry-aware codec conversions and per-type converter collection.

use super::catalog::{RegistryId, SerializationUpdate};
use super::data::Value;
use super::registry::{EntryHandle, PaperRegistryAccess, RegistryError};
use super::sets::{Key, TypedKey, check_registry};
use std::collections::BTreeMap;

pub struct Conversions<'a> {
    pub registry_access: &'a PaperRegistryAccess,
}

pub trait RegistryCodec<T> {
    fn encode(&self, value: &T, lookup: &Conversions<'_>) -> Result<Value, RegistryError>;
    fn decode(&self, value: Value, lookup: &Conversions<'_>) -> Result<T, RegistryError>;
}

impl Conversions<'_> {
    pub fn convert<I, O>(
        &self,
        value: &I,
        input: &impl RegistryCodec<I>,
        output: &impl RegistryCodec<O>,
    ) -> Result<O, RegistryError> {
        output.decode(input.encode(value, self)?, self)
    }

    pub fn reference_holder(&self, key: &TypedKey) -> Result<EntryHandle, RegistryError> {
        Ok(self.registry_access.get(key)?.handle)
    }
}

type Convert<M, A> = dyn Fn(&M, &Conversions<'_>) -> Result<A, RegistryError> + Send + Sync;

pub struct Converter<M, A> {
    to_api: Box<Convert<M, A>>,
    to_game: Box<Convert<A, M>>,
}

impl<M, A> Converter<M, A> {
    pub fn new(
        to_api: impl Fn(&M, &Conversions<'_>) -> Result<A, RegistryError> + Send + Sync + 'static,
        to_game: impl Fn(&A, &Conversions<'_>) -> Result<M, RegistryError> + Send + Sync + 'static,
    ) -> Self {
        Self {
            to_api: Box::new(to_api),
            to_game: Box::new(to_game),
        }
    }
    pub fn to_api(&self, value: &M, lookup: &Conversions<'_>) -> Result<A, RegistryError> {
        (self.to_api)(value, lookup)
    }
    pub fn to_game(&self, value: &A, lookup: &Conversions<'_>) -> Result<M, RegistryError> {
        (self.to_game)(value, lookup)
    }
}

pub struct PaperTypedDataAdapters<M, A> {
    registry: RegistryId,
    converters: BTreeMap<Key, Converter<M, A>>,
}

impl<M, A> PaperTypedDataAdapters<M, A> {
    pub fn collect(
        registry: RegistryId,
        register: impl FnOnce(&mut TypedDataCollector<'_, M, A>) -> Result<(), RegistryError>,
    ) -> Result<Self, RegistryError> {
        let mut adapters = Self {
            registry,
            converters: BTreeMap::new(),
        };
        register(&mut TypedDataCollector {
            adapters: &mut adapters,
        })?;
        Ok(adapters)
    }

    pub fn get(&self, key: &TypedKey) -> Result<&Converter<M, A>, RegistryError> {
        check_registry(self.registry, key.registry)?;
        self.converters
            .get(&key.key)
            .ok_or_else(|| RegistryError::MissingKey(key.clone()))
    }
}

pub struct TypedDataCollector<'a, M, A> {
    adapters: &'a mut PaperTypedDataAdapters<M, A>,
}

impl<M, A> TypedDataCollector<'_, M, A> {
    pub fn register(
        &mut self,
        key: TypedKey,
        converter: Converter<M, A>,
    ) -> Result<(), RegistryError> {
        check_registry(self.adapters.registry, key.registry)?;
        match self.adapters.converters.entry(key.key.clone()) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(converter);
                Ok(())
            }
            std::collections::btree_map::Entry::Occupied(_) => {
                Err(RegistryError::DuplicateKey(key))
            }
        }
    }

    pub fn register_handle(
        &mut self,
        handle: EntryHandle,
        lookup: &Conversions<'_>,
        converter: Converter<M, A>,
    ) -> Result<(), RegistryError> {
        self.register(
            lookup.registry_access.by_handle(handle)?.key.clone(),
            converter,
        )
    }

    /// A Rust inventory supplies the typed entries which Java discovers by reflection.
    pub fn dispatch<T>(
        &mut self,
        entries: impl IntoIterator<Item = (TypedKey, T)>,
        converter: impl Fn(T) -> Option<Converter<M, A>>,
    ) -> Result<(), RegistryError> {
        for (key, entry) in entries {
            if let Some(adapter) = converter(entry) {
                self.register(key, adapter)?;
            }
        }
        Ok(())
    }
}

pub fn update_serialized_key(key: &TypedKey) -> Result<TypedKey, RegistryError> {
    let updated = match key.registry.entry().meta.serialization_update {
        SerializationUpdate::Attribute => ATTRIBUTE_RENAMES
            .iter()
            .find(|(old, _)| key.key.as_str() == *old)
            .map(|(_, new)| *new),
        SerializationUpdate::Enchantment if key.key.as_str() == "minecraft:sweeping" => {
            Some("minecraft:sweeping_edge")
        }
        _ => None,
    };
    updated.map_or_else(
        || Ok(key.clone()),
        |key_name| TypedKey::new(key.registry, key_name),
    )
}

const ATTRIBUTE_RENAMES: &[(&str, &str)] = &[
    ("minecraft:horse.jump_strength", "minecraft:jump_strength"),
    ("minecraft:generic.max_health", "minecraft:max_health"),
    ("minecraft:generic.follow_range", "minecraft:follow_range"),
    (
        "minecraft:generic.knockback_resistance",
        "minecraft:knockback_resistance",
    ),
    (
        "minecraft:generic.movement_speed",
        "minecraft:movement_speed",
    ),
    ("minecraft:generic.flying_speed", "minecraft:flying_speed"),
    ("minecraft:generic.attack_damage", "minecraft:attack_damage"),
    (
        "minecraft:generic.attack_knockback",
        "minecraft:attack_knockback",
    ),
    ("minecraft:generic.attack_speed", "minecraft:attack_speed"),
    ("minecraft:generic.armor", "minecraft:armor"),
    (
        "minecraft:generic.armor_toughness",
        "minecraft:armor_toughness",
    ),
    (
        "minecraft:generic.fall_damage_multiplier",
        "minecraft:fall_damage_multiplier",
    ),
    ("minecraft:generic.luck", "minecraft:luck"),
    (
        "minecraft:generic.max_absorption",
        "minecraft:max_absorption",
    ),
    (
        "minecraft:generic.safe_fall_distance",
        "minecraft:safe_fall_distance",
    ),
    ("minecraft:generic.scale", "minecraft:scale"),
    ("minecraft:generic.step_height", "minecraft:step_height"),
    ("minecraft:generic.gravity", "minecraft:gravity"),
    ("minecraft:generic.jump_strength", "minecraft:jump_strength"),
    ("minecraft:generic.burning_time", "minecraft:burning_time"),
    (
        "minecraft:generic.explosion_knockback_resistance",
        "minecraft:explosion_knockback_resistance",
    ),
    (
        "minecraft:generic.movement_efficiency",
        "minecraft:movement_efficiency",
    ),
    ("minecraft:generic.oxygen_bonus", "minecraft:oxygen_bonus"),
    (
        "minecraft:generic.water_movement_efficiency",
        "minecraft:water_movement_efficiency",
    ),
    ("minecraft:generic.tempt_range", "minecraft:tempt_range"),
    (
        "minecraft:player.block_interaction_range",
        "minecraft:block_interaction_range",
    ),
    (
        "minecraft:player.entity_interaction_range",
        "minecraft:entity_interaction_range",
    ),
    (
        "minecraft:player.block_break_speed",
        "minecraft:block_break_speed",
    ),
    (
        "minecraft:player.mining_efficiency",
        "minecraft:mining_efficiency",
    ),
    (
        "minecraft:player.sneaking_speed",
        "minecraft:sneaking_speed",
    ),
    (
        "minecraft:player.submerged_mining_speed",
        "minecraft:submerged_mining_speed",
    ),
    (
        "minecraft:player.sweeping_damage_ratio",
        "minecraft:sweeping_damage_ratio",
    ),
    (
        "minecraft:zombie.spawn_reinforcements",
        "minecraft:spawn_reinforcements",
    ),
];
