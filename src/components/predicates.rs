//! Component predicate dispatch and the shared collection and range codecs.

mod books;
pub(super) use books::normalize_text;
mod contents;
mod fireworks;
mod properties;

pub use books::{WritableBookPredicate, WrittenBookPredicate};
pub use contents::{BundlePredicate, ContainerPredicate, ItemPredicate};
pub use fireworks::{FireworkExplosionPredicate, FireworkShape, FireworksPredicate};
pub use properties::{
    AttributeEntryPredicate, AttributeModifiersPredicate, CustomDataPredicate, DamagePredicate,
    EffectPredicate, EnchantmentPredicate, EnchantmentsPredicate, JukeboxPlayablePredicate,
    MobEffectsPredicate, PotionsPredicate, TrimPredicate, VillagerTypePredicate,
};

use super::{
    ComponentValueCodec, DataComponentExactPredicate, DataComponentGetter, identifier, invalid,
};
use crate::{brewing, nbt::Tag, registry::RegistrySnapshot};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use std::{cmp::Ordering, io};

/// Registry data consulted when evaluating a predicate.
pub trait PredicateContext {
    fn in_tag(&self, _registry: &str, _tag: &str, _value: &str) -> bool {
        false
    }

    fn item_prototype(&self, _item: &str) -> Option<&dyn DataComponentGetter> {
        None
    }

    fn potion_effects(&self, _potion: &str) -> Option<&[brewing::Effect]> {
        None
    }
}

#[derive(Default)]
pub struct EmptyContext;
impl PredicateContext for EmptyContext {}

/// Registry snapshot adapter. The prototype callback returns the complete
/// default map, including item-specific components.
pub struct RegistryContext<'a> {
    pub registry: &'a RegistrySnapshot,
    pub brewing: Option<&'a brewing::Brewing>,
    pub prototypes: &'a dyn Fn(&str) -> Option<&'a dyn DataComponentGetter>,
}

impl PredicateContext for RegistryContext<'_> {
    fn in_tag(&self, registry: &str, tag: &str, value: &str) -> bool {
        self.registry.id(registry, value).is_some_and(|id| {
            self.registry
                .tag_ids(registry, tag)
                .ok()
                .flatten()
                .is_some_and(|members| members.contains(&id))
        })
    }

    fn item_prototype(&self, item: &str) -> Option<&dyn DataComponentGetter> {
        (self.prototypes)(item)
    }

    fn potion_effects(&self, potion: &str) -> Option<&[brewing::Effect]> {
        self.brewing?.effects(potion)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HolderSet {
    Direct(Vec<String>),
    Tag(String),
}

impl HolderSet {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        if let Some(tag) = value.as_str().and_then(|value| value.strip_prefix('#')) {
            return identifier(tag).map(Self::Tag);
        }
        let parse = |value| identifier(text(value)?);
        let entries = match value {
            Value::Array(values) => values.iter().map(parse).collect::<io::Result<_>>()?,
            _ => vec![parse(value)?],
        };
        Ok(Self::Direct(entries))
    }

    fn parse(value: &Value, registry: &str, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let set = Self::from_json(value)?;
        match &set {
            Self::Direct(entries) => {
                for id in entries {
                    codecs.validate_holder(registry, id, false)?;
                }
            }
            Self::Tag(id) => codecs.validate_holder(registry, id, true)?,
        }
        Ok(set)
    }

    pub fn contains(&self, context: &dyn PredicateContext, registry: &str, value: &str) -> bool {
        let Ok(value) = identifier(value) else {
            return false;
        };
        match self {
            Self::Direct(entries) => entries.contains(&value),
            Self::Tag(tag) => context.in_tag(registry, tag, &value),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds<T> {
    pub min: Option<T>,
    pub max: Option<T>,
}

impl<T> Default for Bounds<T> {
    fn default() -> Self {
        Self {
            min: None,
            max: None,
        }
    }
}

pub trait BoundNumber: Copy + PartialOrd {
    fn decode_bound(value: &Value) -> io::Result<Self>;
}

impl BoundNumber for i32 {
    fn decode_bound(value: &Value) -> io::Result<Self> {
        super::json_integer(value)
    }
}

impl BoundNumber for f64 {
    fn decode_bound(value: &Value) -> io::Result<Self> {
        let Value::Number(value) = value else {
            return Err(invalid("expected a number"));
        };
        value.to_string().parse().map_err(invalid)
    }
}

impl<T: BoundNumber> Bounds<T> {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        let bounds = if let Some(fields) = value.as_object() {
            Self {
                min: optional(fields, "min", T::decode_bound)?,
                max: optional(fields, "max", T::decode_bound)?,
            }
        } else {
            let point = Some(T::decode_bound(value)?);
            Self {
                min: point,
                max: point,
            }
        };
        if matches!((bounds.min, bounds.max), (Some(min), Some(max)) if min > max) {
            return Err(invalid("minimum exceeds maximum"));
        }
        Ok(bounds)
    }
}

impl<T: PartialOrd> Bounds<T> {
    pub fn matches(&self, value: T) -> bool {
        self.min
            .as_ref()
            .is_none_or(|min| min.partial_cmp(&value) != Some(Ordering::Greater))
            && self
                .max
                .as_ref()
                .is_none_or(|max| max.partial_cmp(&value) != Some(Ordering::Less))
    }
}

#[derive(Clone, Debug)]
pub struct CollectionPredicate<P> {
    pub contains: Vec<P>,
    pub count: Vec<(P, Bounds<i32>)>,
    pub size: Bounds<i32>,
}

impl<P> CollectionPredicate<P> {
    pub fn from_json(value: &Value, parse: impl Fn(&Value) -> io::Result<P>) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            contains: optional(fields, "contains", |value| {
                array(value)?.iter().map(&parse).collect()
            })?
            .unwrap_or_default(),
            count: optional(fields, "count", |value| {
                array(value)?
                    .iter()
                    .map(|entry| {
                        let entry = object(entry)?;
                        Ok((
                            parse(required(entry, "test")?)?,
                            Bounds::from_json(required(entry, "count")?)?,
                        ))
                    })
                    .collect()
            })?
            .unwrap_or_default(),
            size: optional(fields, "size", Bounds::from_json)?.unwrap_or_default(),
        })
    }

    pub fn matches<T>(&self, elements: &[T], test: impl Fn(&P, &T) -> bool) -> bool {
        self.contains
            .iter()
            .all(|predicate| elements.iter().any(|value| test(predicate, value)))
            && self.count.iter().all(|(predicate, range)| {
                range.matches(
                    elements
                        .iter()
                        .filter(|value| test(predicate, value))
                        .count() as i32,
                )
            })
            && self.size.matches(elements.len() as i32)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnyValue {
    pub component_type: String,
}

impl AnyValue {
    pub fn matches(&self, components: &dyn DataComponentGetter) -> bool {
        components.has(&self.component_type)
    }
}

macro_rules! predicate_types {
    ($($id:literal => $variant:ident($ty:ty)),+ $(,)?) => {
        pub const CONCRETE_TYPES: &[&str] = &[$(concat!("minecraft:", $id)),+];

        #[derive(Clone, Debug)]
        pub enum DataComponentPredicate {
            AnyValue(AnyValue),
            $($variant($ty)),+
        }

        impl DataComponentPredicate {
            pub fn from_json(id: &str, value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
                let id = identifier(id)?;
                Ok(match id.as_str() {
                    $(concat!("minecraft:", $id) => Self::$variant(<$ty>::parse(value, codecs)?),)+
                    _ if codecs.component_type(&id).is_some() => {
                        object(value)?;
                        Self::AnyValue(AnyValue { component_type: id })
                    }
                    _ => return Err(invalid(format!("unknown component predicate {id}"))),
                })
            }

            pub fn matches(&self, components: &dyn DataComponentGetter, context: &dyn PredicateContext) -> bool {
                match self {
                    Self::AnyValue(predicate) => predicate.matches(components),
                    $(Self::$variant(predicate) => predicate.matches(components, context)),+
                }
            }
        }
    };
}

predicate_types! {
    "damage" => Damage(DamagePredicate),
    "enchantments" => Enchantments(EnchantmentsPredicate<false>),
    "stored_enchantments" => StoredEnchantments(EnchantmentsPredicate<true>),
    "potion_contents" => Potions(PotionsPredicate),
    "custom_data" => CustomData(CustomDataPredicate),
    "container" => Container(ContainerPredicate),
    "bundle_contents" => Bundle(BundlePredicate),
    "firework_explosion" => FireworkExplosion(FireworkExplosionPredicate),
    "fireworks" => Fireworks(FireworksPredicate),
    "writable_book_content" => WritableBook(WritableBookPredicate),
    "written_book_content" => WrittenBook(WrittenBookPredicate),
    "attribute_modifiers" => AttributeModifiers(AttributeModifiersPredicate),
    "trim" => Trim(TrimPredicate),
    "jukebox_playable" => JukeboxPlayable(JukeboxPlayablePredicate),
    "villager/variant" => VillagerType(VillagerTypePredicate),
}

#[derive(Clone, Debug)]
pub struct SinglePredicate {
    pub id: String,
    pub predicate: DataComponentPredicate,
}

impl SinglePredicate {
    pub fn from_json(
        type_field: &str,
        value: &Value,
        codecs: &impl ComponentValueCodec,
    ) -> io::Result<Self> {
        let fields = object(value)?;
        let id = identifier(text(required(fields, type_field)?)?)?;
        let predicate = DataComponentPredicate::from_json(&id, required(fields, "value")?, codecs)?;
        Ok(Self { id, predicate })
    }
}

#[derive(Clone, Debug, Default)]
pub struct DataComponentMatchers {
    pub exact: DataComponentExactPredicate,
    pub partial: Vec<SinglePredicate>,
}

impl DataComponentMatchers {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        Self::parse(object(value)?, codecs)
    }

    fn parse(fields: &Map<String, Value>, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let exact = optional(fields, "components", |value| {
            DataComponentExactPredicate::from_json(value, codecs)
        })?
        .unwrap_or_default();
        let partial = optional(fields, "predicates", |value| {
            let mut decoded: Vec<SinglePredicate> = Vec::new();
            for (id, value) in object(value)? {
                let id = identifier(id)?;
                if decoded.iter().any(|entry| entry.id == id) {
                    return Err(invalid(format!("duplicate component predicate {id}")));
                }
                let predicate = DataComponentPredicate::from_json(&id, value, codecs)?;
                decoded.push(SinglePredicate { id, predicate });
            }
            Ok(decoded)
        })?
        .unwrap_or_default();
        Ok(Self { exact, partial })
    }

    pub fn matches(
        &self,
        components: &dyn DataComponentGetter,
        context: &dyn PredicateContext,
    ) -> bool {
        self.exact.matches(components)
            && self
                .partial
                .iter()
                .all(|entry| entry.predicate.matches(components, context))
    }
}

fn object(value: &Value) -> io::Result<&Map<String, Value>> {
    value
        .as_object()
        .ok_or_else(|| invalid("expected an object"))
}

fn array(value: &Value) -> io::Result<&[Value]> {
    value
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| invalid("expected a list"))
}

fn text(value: &Value) -> io::Result<&str> {
    value.as_str().ok_or_else(|| invalid("expected a string"))
}

fn decode<T: DeserializeOwned>(value: &Value) -> io::Result<T> {
    T::deserialize(value).map_err(invalid)
}

fn optional<T>(
    fields: &Map<String, Value>,
    name: &str,
    parse: impl FnOnce(&Value) -> io::Result<T>,
) -> io::Result<Option<T>> {
    fields
        .get(name)
        .filter(|value| !value.is_null())
        .map(parse)
        .transpose()
}

fn required<'a>(fields: &'a Map<String, Value>, name: &str) -> io::Result<&'a Value> {
    fields
        .get(name)
        .ok_or_else(|| invalid(format!("missing field {name}")))
}

fn component_matches(
    components: &dyn DataComponentGetter,
    id: &str,
    predicate: impl FnOnce(&Tag) -> bool,
) -> bool {
    components.get(id).is_some_and(predicate)
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AttributeOperation {
    AddValue,
    AddMultipliedBase,
    AddMultipliedTotal,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum EquipmentSlotGroup {
    Any,
    Mainhand,
    Offhand,
    Hand,
    Feet,
    Legs,
    Chest,
    Head,
    Armor,
    Body,
    Saddle,
}
