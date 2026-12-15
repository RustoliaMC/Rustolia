//! Explicit codecs for Bukkit's `==` discriminator and case-sensitive aliases.

use super::{InvalidConfigurationException, Value, ValueMap};
use std::any::{Any, TypeId};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub const SERIALIZED_TYPE_KEY: &str = "==";

pub trait ConfigurationSerializable: Any + Send + Sync {
    fn serialize(&self) -> ValueMap;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SerializableAs(pub &'static str);
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DelegateDeserialization(pub TypeId);

#[derive(Clone)]
pub struct SerializedValue {
    alias: String,
    fields: ValueMap,
    object: Arc<dyn Any + Send + Sync>,
}
impl SerializedValue {
    pub fn alias(&self) -> &str {
        &self.alias
    }
    pub fn fields(&self) -> &ValueMap {
        &self.fields
    }
    pub fn downcast_ref<T: 'static>(&self) -> Option<&T> {
        self.object.downcast_ref()
    }
    pub fn tagged_map(&self) -> ValueMap {
        let mut fields = vec![(SERIALIZED_TYPE_KEY.into(), Value::from(self.alias.as_str()))];
        fields.extend(
            self.fields
                .iter()
                .filter(|(key, _)| key != SERIALIZED_TYPE_KEY)
                .cloned(),
        );
        fields
    }
}
impl std::fmt::Debug for SerializedValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SerializedValue")
            .field("alias", &self.alias)
            .field("fields", &self.fields)
            .finish()
    }
}
impl PartialEq for SerializedValue {
    fn eq(&self, other: &Self) -> bool {
        self.alias == other.alias && self.fields == other.fields
    }
}

pub type Decoder<T> = fn(&ValueMap) -> Result<T, InvalidConfigurationException>;
type DecodeObject =
    dyn Fn(&ValueMap) -> Result<SerializedValue, InvalidConfigurationException> + Send + Sync;

struct RegisteredClass {
    class_name: String,
    annotated_alias: Option<SerializableAs>,
    delegate: Option<DelegateDeserialization>,
    decoders: Vec<Box<DecodeObject>>,
}

#[derive(Default)]
pub struct ConfigurationSerialization {
    aliases: HashMap<String, TypeId>,
    classes: HashMap<TypeId, RegisteredClass>,
    builtin_aliases: HashMap<String, &'static str>,
}

/// Portable representation for Bukkit-owned classes. A host can replace their
/// registered aliases with codecs that construct its own domain objects.
#[derive(Clone, Debug, PartialEq)]
pub struct BukkitSerializedObject {
    pub class_name: &'static str,
    pub fields: ValueMap,
}
impl ConfigurationSerializable for BukkitSerializedObject {
    fn serialize(&self) -> ValueMap {
        self.fields.clone()
    }
}

impl ConfigurationSerialization {
    pub fn with_bukkit_types() -> Self {
        let mut registry = Self::default();
        for (name, alias) in [
            ("org.bukkit.util.Vector", "Vector"),
            ("org.bukkit.util.BlockVector", "BlockVector"),
            (
                "org.bukkit.inventory.ItemStack",
                "org.bukkit.inventory.ItemStack",
            ),
            ("org.bukkit.Color", "Color"),
            ("org.bukkit.potion.PotionEffect", "PotionEffect"),
            ("org.bukkit.FireworkEffect", "Firework"),
            ("org.bukkit.block.banner.Pattern", "Pattern"),
            ("org.bukkit.Location", "org.bukkit.Location"),
            (
                "org.bukkit.attribute.AttributeModifier",
                "org.bukkit.attribute.AttributeModifier",
            ),
            ("org.bukkit.util.BoundingBox", "BoundingBox"),
            ("org.bukkit.block.spawner.SpawnRule", "SpawnRule"),
        ] {
            registry.builtin_aliases.insert(name.into(), name);
            registry.builtin_aliases.insert(alias.into(), name);
        }
        registry
    }
    /// Supply decoders in Bukkit's order: deserialize, valueOf, then constructor.
    pub fn register_class<T: ConfigurationSerializable>(
        &mut self,
        class_name: &str,
        alias: Option<SerializableAs>,
        delegate: Option<DelegateDeserialization>,
        decoders: &[Decoder<T>],
    ) {
        let class = TypeId::of::<T>();
        let decoders = decoders
            .iter()
            .map(|&decoder| {
                Box::new(move |arguments: &ValueMap| {
                    let value = decoder(arguments)?;
                    Ok(SerializedValue {
                        alias: String::new(),
                        fields: value.serialize(),
                        object: Arc::new(value),
                    })
                }) as Box<DecodeObject>
            })
            .collect();
        self.classes.insert(
            class,
            RegisteredClass {
                class_name: class_name.into(),
                annotated_alias: alias,
                delegate,
                decoders,
            },
        );
        if delegate.is_none() {
            self.register_alias::<T>(class_name);
            if let Some(SerializableAs(alias)) = alias {
                self.register_alias::<T>(alias);
            }
        }
    }
    pub fn register_alias<T: 'static>(&mut self, alias: &str) {
        self.builtin_aliases.remove(alias);
        self.aliases.insert(alias.into(), TypeId::of::<T>());
    }
    pub fn unregister_alias(&mut self, alias: &str) {
        self.aliases.remove(alias);
        self.builtin_aliases.remove(alias);
    }
    pub fn unregister_class<T: 'static>(&mut self) {
        self.aliases.retain(|_, class| *class != TypeId::of::<T>());
    }
    pub fn class_by_alias(&self, alias: &str) -> Option<TypeId> {
        self.aliases.get(alias).copied().or_else(|| {
            self.builtin_aliases
                .contains_key(alias)
                .then(TypeId::of::<BukkitSerializedObject>)
        })
    }
    pub fn alias<T: 'static>(&self) -> Result<&str, InvalidConfigurationException> {
        self.class_alias(TypeId::of::<T>())
    }
    fn class_alias(&self, mut class: TypeId) -> Result<&str, InvalidConfigurationException> {
        let mut visited = HashSet::new();
        while visited.insert(class) {
            let record = self.classes.get(&class).ok_or_else(|| {
                InvalidConfigurationException("Unknown serialization class".into())
            })?;
            if let Some(DelegateDeserialization(next)) = record.delegate
                && next != class
            {
                class = next;
                continue;
            }
            return Ok(record
                .annotated_alias
                .map_or(&record.class_name, |alias| alias.0));
        }
        Err(InvalidConfigurationException(
            "Cyclic serialization delegate".into(),
        ))
    }
    pub fn serialize<T: ConfigurationSerializable>(
        &self,
        value: T,
    ) -> Result<SerializedValue, InvalidConfigurationException> {
        Ok(SerializedValue {
            alias: self.alias::<T>()?.into(),
            fields: value.serialize(),
            object: Arc::new(value),
        })
    }
    pub fn deserialize_as<T: 'static>(
        &self,
        fields: &ValueMap,
    ) -> Result<SerializedValue, InvalidConfigurationException> {
        self.decode_class(TypeId::of::<T>(), fields)
    }
    fn decode_class(
        &self,
        class: TypeId,
        fields: &ValueMap,
    ) -> Result<SerializedValue, InvalidConfigurationException> {
        let alias = self.class_alias(class)?;
        let record = self
            .classes
            .get(&class)
            .ok_or_else(|| InvalidConfigurationException("Unknown serialization class".into()))?;
        let mut last_error = InvalidConfigurationException(format!("No decoder for {alias}"));
        for decoder in &record.decoders {
            match decoder(fields) {
                Ok(mut value) => {
                    value.alias = alias.into();
                    return Ok(value);
                }
                Err(error) => last_error = error,
            }
        }
        Err(last_error)
    }
    pub fn deserialize(
        &self,
        fields: &ValueMap,
    ) -> Result<SerializedValue, InvalidConfigurationException> {
        let alias = fields
            .iter()
            .find(|(key, _)| key == SERIALIZED_TYPE_KEY)
            .and_then(|(_, value)| value.as_str())
            .ok_or_else(|| {
                InvalidConfigurationException("Missing or invalid == serialization key".into())
            })?;
        if let Some(&class) = self.aliases.get(alias) {
            return self.decode_class(class, fields);
        }
        if let Some(&class_name) = self.builtin_aliases.get(alias) {
            let fields: ValueMap = fields
                .iter()
                .filter(|(key, _)| key != SERIALIZED_TYPE_KEY)
                .cloned()
                .collect();
            let alias = match class_name {
                "org.bukkit.FireworkEffect" => "Firework",
                "org.bukkit.inventory.ItemStack"
                | "org.bukkit.Location"
                | "org.bukkit.attribute.AttributeModifier" => class_name,
                _ => class_name.rsplit('.').next().unwrap_or(class_name),
            };
            return Ok(SerializedValue {
                alias: alias.into(),
                fields: fields.clone(),
                object: Arc::new(BukkitSerializedObject { class_name, fields }),
            });
        }
        Err(InvalidConfigurationException(format!(
            "Unknown serialization alias {alias:?}"
        )))
    }
}
