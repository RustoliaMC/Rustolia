use super::*;
use crate::item_components_crafting::{ComponentPatch, component::InstrumentComponent};
use serde::de::DeserializeOwned;
use std::{collections::BTreeMap, marker::PhantomData};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComponentKind {
    Valued,
    Flag,
    Unimplemented,
}

#[derive(Clone, Copy, Debug)]
pub struct PaperDataComponentType {
    pub id: u16,
    pub key: &'static str,
    pub persistent: bool,
    pub kind: ComponentKind,
    pub value_registry: Option<&'static str>,
    canonicalize: Option<fn(Value) -> Result<Value, ComponentError>>,
}

impl PartialEq for PaperDataComponentType {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl Eq for PaperDataComponentType {}

impl PaperDataComponentType {
    pub fn by_id(id: u16) -> Option<&'static Self> {
        TYPES.get(usize::from(id))
    }

    pub fn by_key(key: &str) -> Option<&'static Self> {
        let normalized = Key::parse(key).ok()?;
        TYPES
            .iter()
            .find(|component| component.key == normalized.as_str())
    }

    pub fn canonicalize(&self, value: Value) -> Result<Value, ComponentError> {
        match (self.kind, self.canonicalize) {
            (ComponentKind::Valued, Some(convert)) => convert(value),
            (ComponentKind::Flag, _) if value.is_object() => Ok(Value::Object(Default::default())),
            (ComponentKind::Flag, _) => Err(ComponentError(format!(
                "{} requires a unit object",
                self.key
            ))),
            _ => Err(ComponentError(format!(
                "{} has no Paper value adapter",
                self.key
            ))),
        }
    }

    pub fn check_registry(
        &self,
        key: &Key,
        registry: &crate::registry::RegistrySnapshot,
    ) -> Result<(), ComponentError> {
        if let Some(table) = self.value_registry
            && (registry.entries(table).is_some() && registry.id(table, key.as_str()).is_none())
        {
            return Err(ComponentError(format!("unknown {table} entry {key}")));
        }
        Ok(())
    }
}

pub struct TypedComponent<T> {
    id: u16,
    validate: fn(&T) -> Result<(), ComponentError>,
    marker: PhantomData<fn() -> T>,
}

impl<T> Clone for TypedComponent<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for TypedComponent<T> {}

impl<T: Serialize + DeserializeOwned> TypedComponent<T> {
    pub fn component_type(self) -> &'static PaperDataComponentType {
        &TYPES[usize::from(self.id)]
    }

    pub fn decode(self, value: Value) -> Result<PaperValue<T>, ComponentError> {
        let value = serde_json::from_value(value)?;
        (self.validate)(&value)?;
        Ok(PaperValue(value))
    }

    pub fn encode(self, value: &T) -> Result<Value, ComponentError> {
        (self.validate)(value)?;
        let encoded = serde_json::to_value(value)?;
        let round_trip = self.decode(encoded)?;
        Ok(serde_json::to_value(round_trip.value())?)
    }

    pub fn get(self, patch: &ComponentPatch) -> Result<Option<PaperValue<T>>, ComponentError> {
        let key = self.component_type().key;
        if patch.contains_key(&format!("!{key}")) {
            return Ok(None);
        }
        patch
            .get(key)
            .cloned()
            .map(|value| self.decode(value))
            .transpose()
    }

    pub fn set(self, patch: &mut ComponentPatch, value: &T) -> Result<(), ComponentError> {
        let value = self.encode(value)?;
        let key = self.component_type().key;
        patch.remove(&format!("!{key}"));
        patch.insert(key.into(), value);
        Ok(())
    }
}

macro_rules! component_entry {
    ($id:literal, $key:literal, $persistent:literal, Valued($ty:ty, $registry:literal, $validation:ident)) => {
        PaperDataComponentType {
            id: $id,
            key: concat!("minecraft:", $key),
            persistent: $persistent,
            kind: ComponentKind::Valued,
            value_registry: if $registry.is_empty() {
                None
            } else {
                Some($registry)
            },
            canonicalize: Some(|value| {
                let value = serde_json::from_value::<$ty>(value)?;
                $validation(&value)?;
                Ok(serde_json::to_value(&value)?)
            }),
        }
    };
    ($id:literal, $key:literal, $persistent:literal, $kind:ident) => {
        PaperDataComponentType {
            id: $id,
            key: concat!("minecraft:", $key),
            persistent: $persistent,
            kind: ComponentKind::$kind,
            value_registry: None,
            canonicalize: None,
        }
    };
}

macro_rules! typed_component {
    ($name:ident, $id:literal, Valued($ty:ty, $registry:literal, $validation:ident)) => {
        pub const $name: TypedComponent<$ty> = TypedComponent {
            id: $id,
            validate: $validation,
            marker: PhantomData,
        };
    };
    ($name:ident, $id:literal, $kind:ident) => {
        pub const $name: &PaperDataComponentType = &TYPES[$id];
    };
}

macro_rules! data_component_types {
    ($( $name:ident ($id:literal, $key:literal, $persistent:literal) $kind:ident $(($ty:ty, $registry:literal, $validation:ident))?; )*) => {
        pub static TYPES: &[PaperDataComponentType] = &[
            $(component_entry!($id, $key, $persistent, $kind $(($ty, $registry, $validation))?)),*
        ];
        $(typed_component!($name, $id, $kind $(($ty, $registry, $validation))?);)*
    };
}

include!("types.rs");

#[derive(Clone, Debug, PartialEq)]
pub enum DataComponentValue {
    Removed,
    Value(Value),
}

pub struct DataComponentAdapters;

impl DataComponentAdapters {
    /// Set a presence-only component or remove it explicitly from the item patch.
    pub fn set_flag(
        patch: &mut ComponentPatch,
        ty: &PaperDataComponentType,
        enabled: bool,
    ) -> Result<(), ComponentError> {
        check(ty.kind == ComponentKind::Flag, "component is not a flag")?;
        if enabled {
            patch.remove(&format!("!{}", ty.key));
            patch.insert(ty.key.into(), Value::Object(Default::default()));
        } else {
            Self::remove(patch, ty);
        }
        Ok(())
    }

    pub fn remove(patch: &mut ComponentPatch, ty: &PaperDataComponentType) {
        patch.remove(ty.key);
        patch.insert(format!("!{}", ty.key), Value::Object(Default::default()));
    }

    /// Transient data is omitted when adapting a native patch for Adventure.
    pub fn to_adventure(
        patch: &ComponentPatch,
    ) -> Result<BTreeMap<Key, DataComponentValue>, ComponentError> {
        let mut result = BTreeMap::new();
        for (name, value) in patch {
            let (removed, key) = name
                .strip_prefix('!')
                .map_or((false, name.as_str()), |key| (true, key));
            let ty = PaperDataComponentType::by_key(key)
                .ok_or_else(|| ComponentError(format!("unknown component {key}")))?;
            if ty.persistent {
                let key = Key::parse(ty.key).map_err(|error| ComponentError(error.to_string()))?;
                result.insert(
                    key,
                    if removed {
                        DataComponentValue::Removed
                    } else {
                        DataComponentValue::Value(value.clone())
                    },
                );
            }
        }
        Ok(result)
    }

    pub fn from_adventure(
        values: BTreeMap<Key, DataComponentValue>,
    ) -> Result<ComponentPatch, ComponentError> {
        let mut patch = ComponentPatch::new();
        for (key, value) in values {
            let ty = PaperDataComponentType::by_key(key.as_str())
                .ok_or_else(|| ComponentError(format!("unknown component {key}")))?;
            match value {
                DataComponentValue::Removed => Self::remove(&mut patch, ty),
                DataComponentValue::Value(value) => {
                    check(ty.persistent, "transient component has no persistent codec")?;
                    let value = if ty.kind == ComponentKind::Unimplemented {
                        value
                    } else {
                        ty.canonicalize(value)?
                    };
                    patch.insert(ty.key.into(), value);
                }
            }
        }
        Ok(patch)
    }
}

macro_rules! variants {
    ($($name:ident { $($variant:ident),+ });+ $(;)?) => {$(
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant),+ }
    )+};
}
variants! {
    ItemRarity { Common, Uncommon, Rare, Epic };
    MapPostProcessing { Lock, Scale };
    FoxVariant { Red, Snow };
    SalmonVariant { Small, Medium, Large };
    ParrotVariant { RedBlue, Blue, Green, YellowBlue, Gray };
    TropicalFishPattern { Kob, Sunstreak, Snooper, Dasher, Brinely, Spotty, Flopper, Stripey, Glitter, Blockfish, Betty, Clayfish };
    MooshroomVariant { Red, Brown };
    RabbitVariant { Brown, White, Black, WhiteSplotched, Gold, Salt, Evil };
    HorseVariant { White, Creamy, Chestnut, Brown, Black, Gray, DarkBrown };
    LlamaVariant { Creamy, White, Brown, Gray };
    AxolotlVariant { Lucy, Wild, Gold, Cyan, Blue };
}

fn valid<T>(_: &T) -> Result<(), ComponentError> {
    Ok(())
}

fn stack_size(value: &i32) -> Result<(), ComponentError> {
    check((1..=99).contains(value), "stack size must be in 1..=99")
}
fn positive_int(value: &i32) -> Result<(), ComponentError> {
    check(*value > 0, "value must be positive")
}
fn nonnegative_int(value: &i32) -> Result<(), ComponentError> {
    check(*value >= 0, "value must be nonnegative")
}
fn nonnegative_float(value: &f32) -> Result<(), ComponentError> {
    check(
        value.is_finite() && *value >= 0.0,
        "value must be finite and nonnegative",
    )
}
fn unit_float(value: &f32) -> Result<(), ComponentError> {
    check((0.0..=1.0).contains(value), "value must be in 0..=1")
}
fn use_effects(value: &PaperUseEffects) -> Result<(), ComponentError> {
    unit_float(&value.speed_multiplier)
}
fn lore(value: &PaperItemLore) -> Result<(), ComponentError> {
    check(value.0.len() <= 256, "lore exceeds 256 lines")
}
fn enchantments(value: &PaperItemEnchantments) -> Result<(), ComponentError> {
    check(
        value.0.values().all(|level| *level != 0),
        "enchantment level must be in 1..=255",
    )
}
fn custom_model(value: &PaperCustomModelData) -> Result<(), ComponentError> {
    check(
        value.floats.iter().all(|value| value.is_finite()),
        "model data requires finite floats",
    )
}
fn food(value: &PaperFoodProperties) -> Result<(), ComponentError> {
    nonnegative_int(&value.nutrition)?;
    check(value.saturation.is_finite(), "saturation must be finite")
}
fn consumable(value: &PaperConsumable) -> Result<(), ComponentError> {
    nonnegative_float(&value.consume_seconds)
}
fn cooldown(value: &PaperUseCooldown) -> Result<(), ComponentError> {
    check(
        value.seconds.is_finite() && value.seconds > 0.0,
        "cooldown must be positive and finite",
    )
}
fn tool(value: &PaperItemTool) -> Result<(), ComponentError> {
    nonnegative_int(&value.damage_per_block)?;
    check(
        value.default_mining_speed.is_finite(),
        "mining speed must be finite",
    )?;
    check(
        value.rules.iter().all(|rule| {
            rule.speed
                .is_none_or(|speed| speed.is_finite() && speed > 0.0)
        }),
        "rule speed must be positive and finite",
    )
}
fn enchantable(value: &PaperEnchantable) -> Result<(), ComponentError> {
    positive_int(&value.value)
}
fn villager_food(value: &PaperVillagerFood) -> Result<(), ComponentError> {
    positive_int(&value.nutrition)
}
fn ominous(value: &PaperOminousBottleAmplifier) -> Result<(), ComponentError> {
    check(
        (0..=4).contains(&value.0),
        "ominous amplifier must be in 0..=4",
    )
}
fn fireworks(value: &PaperFireworks) -> Result<(), ComponentError> {
    check(
        value.explosions.len() <= 256,
        "fireworks exceed 256 explosions",
    )
}
fn valid_stack(stack: &ItemTemplate) -> bool {
    !stack.is_empty() && stack.count <= 99
}
fn bundle(value: &PaperBundleContents) -> Result<(), ComponentError> {
    check(value.0.len() <= 256, "bundle exceeds 256 stacks")?;
    check(
        value.0.iter().all(valid_stack),
        "bundle accepts only nonempty stacks",
    )
}
fn charged(value: &PaperChargedProjectiles) -> Result<(), ComponentError> {
    check(
        value.0.len() <= 1024,
        "charged projectiles exceed 1024 stacks",
    )?;
    check(
        value.0.iter().all(valid_stack),
        "charged projectiles must be nonempty",
    )
}
fn remainder(value: &PaperUseRemainder) -> Result<(), ComponentError> {
    check(valid_stack(&value.0), "use remainder must be nonempty")
}
fn sulfur(value: &PaperSulfurCubeContent) -> Result<(), ComponentError> {
    check(
        valid_stack(&value.0),
        "sulfur cube content must be nonempty",
    )
}
fn pot(value: &PaperPotDecorations) -> Result<(), ComponentError> {
    check(
        [&value.back, &value.left, &value.right, &value.front]
            .into_iter()
            .flatten()
            .all(valid_stack),
        "pot decorations must be nonempty stacks",
    )
}
fn container(value: &PaperItemContainerContents) -> Result<(), ComponentError> {
    check(value.0.len() <= 256, "container exceeds 256 slots")?;
    check(
        value.0.iter().flatten().all(valid_stack),
        "use None for an empty container slot",
    )
}
fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}
fn filtered_strings(value: &Filtered<String>) -> impl Iterator<Item = &str> {
    std::iter::once(value.raw.as_str()).chain(value.filtered.as_deref())
}
fn writable_book(value: &PaperWritableBookContent) -> Result<(), ComponentError> {
    check(value.pages.len() <= 100, "writable book exceeds 100 pages")?;
    check(
        value
            .pages
            .iter()
            .flat_map(filtered_strings)
            .all(|page| utf16_len(page) <= 1024),
        "writable page exceeds 1024 UTF-16 units",
    )
}
fn written_book(value: &PaperWrittenBookContent) -> Result<(), ComponentError> {
    check(
        (0..=3).contains(&value.generation),
        "generation must be in 0..=3",
    )?;
    check(
        filtered_strings(&value.title).all(|title| utf16_len(title) <= 32),
        "book title exceeds 32 UTF-16 units",
    )?;
    for text in value
        .pages
        .iter()
        .flat_map(|page| std::iter::once(&page.raw).chain(page.filtered.as_ref()))
    {
        let json = super::super::adventure::GsonComponentSerializer::serialize(&text.0)
            .map_err(|err| ComponentError(err.to_string()))?;
        check(
            utf16_len(&json) <= 32_767,
            "written page exceeds 32767 UTF-16 units",
        )?;
    }
    Ok(())
}
fn profile(value: &PaperResolvableProfile) -> Result<(), ComponentError> {
    check(
        value.name.as_ref().is_none_or(|name| {
            name.len() <= 16 && name.bytes().all(|byte| (33..127).contains(&byte))
        }),
        "invalid profile name",
    )?;
    check(
        value.properties.len() <= 16,
        "profile exceeds sixteen properties",
    )?;
    check(
        value.properties.iter().all(|property| {
            utf16_len(&property.name) <= 64
                && utf16_len(&property.value) <= 32_767
                && property
                    .signature
                    .as_ref()
                    .is_none_or(|signature| utf16_len(signature) <= 1024)
        }),
        "profile property exceeds codec bounds",
    )
}
fn potion(value: &PaperPotionContents) -> Result<(), ComponentError> {
    check(
        value
            .custom_name
            .as_ref()
            .is_none_or(|name| utf16_len(name) <= 32_767),
        "custom potion name exceeds 32767 UTF-16 units",
    )
}
