//! Item component values and component behavior.
use super::{HolderSet, Identifier, ItemStack, ItemTemplate, is_false, is_true, yes};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

mod attributes;
mod combat;
mod containers;
mod data;
pub use attributes::*;
pub use combat::*;
pub use containers::*;
pub use data::*;

macro_rules! validate_number {
    ($name:ident, $type:ty, $predicate:expr) => {
        pub(crate) fn $name<'de, D: Deserializer<'de>>(source: D) -> Result<$type, D::Error> {
            let value = <$type>::deserialize(source)?;
            if ($predicate)(value) {
                Ok(value)
            } else {
                Err(serde::de::Error::custom(concat!(
                    "invalid value for ",
                    stringify!($name)
                )))
            }
        }
    };
}

pub(crate) use validate_number;

validate_number!(nonnegative_int, i32, |n| n >= 0);
validate_number!(nonnegative_float, f32, |n: f32| n.is_finite() && n >= 0.0);
validate_number!(positive_float, f32, |n: f32| n.is_finite() && n > 0.0);
validate_number!(probability, f32, |n| (0.0..=1.0).contains(&n));
validate_number!(visibility, f32, |n| (0.0..=10.0).contains(&n));

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Resolvable<T> {
    Constant(T),
    Reference(Identifier),
}
pub type ResolvableInt = Resolvable<i32>;
pub type ResolvableFloat = Resolvable<f32>;
impl<T: Copy> Resolvable<T> {
    pub fn resolve(&self, fallback: T, lookup: impl FnOnce(&Identifier) -> Option<T>) -> T {
        match self {
            Self::Constant(value) => *value,
            Self::Reference(key) => lookup(key).unwrap_or(fallback),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrewingFuel {
    pub uses: ResolvableInt,
    pub speed_multiplier: ResolvableFloat,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookingFuel {
    pub burn_time: ResolvableInt,
    pub speed_multiplier: ResolvableFloat,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Compostable {
    pub layers: ResolvableInt,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MobVisibility {
    pub targeting_entity_types: HolderSet,
    #[serde(deserialize_with = "visibility")]
    pub visibility: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CustomModelData {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub floats: Vec<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strings: Vec<String>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "model_colors"
    )]
    pub colors: Vec<i32>,
}

fn model_colors<'de, D: Deserializer<'de>>(source: D) -> Result<Vec<i32>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Color {
        Packed(i32),
        Rgb([f32; 3]),
    }
    Vec::<Color>::deserialize(source)?
        .into_iter()
        .map(|color| match color {
            Color::Packed(value) => Ok(value),
            Color::Rgb(rgb) => {
                let [r, g, b] = rgb.map(|value| (value * 255.0).floor() as i32);
                Ok((255 << 24) | (r << 16) | (g << 8) | b)
            }
        })
        .collect()
}

impl CustomModelData {
    pub fn float(&self, index: usize) -> Option<f32> {
        self.floats.get(index).copied()
    }
    pub fn flag(&self, index: usize) -> Option<bool> {
        self.flags.get(index).copied()
    }
    pub fn string(&self, index: usize) -> Option<&str> {
        self.strings.get(index).map(String::as_str)
    }
    pub fn color(&self, index: usize) -> Option<i32> {
        self.colors.get(index).copied()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DebugStickState(pub BTreeMap<Identifier, String>);
impl DebugStickState {
    pub fn validate(
        &self,
        has_property: impl Fn(&Identifier, &str) -> bool,
    ) -> Result<(), super::CodecError> {
        if self
            .0
            .iter()
            .all(|(block, property)| has_property(block, property))
        {
            Ok(())
        } else {
            Err(super::CodecError("unknown property on debug stick block"))
        }
    }
    pub fn with_property(&self, block: Identifier, property: String) -> Self {
        let mut result = self.clone();
        result.0.insert(block, property);
        result
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RegistryValue<T> {
    Reference(Identifier),
    Direct(T),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct InstrumentComponent(pub RegistryValue<Instrument>);
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Instrument {
    pub sound_event: super::equipment::Sound,
    #[serde(deserialize_with = "nonnegative_float")]
    pub use_duration: f32,
    #[serde(deserialize_with = "positive_float")]
    pub range: f32,
    #[serde(
        default,
        deserialize_with = "nonnegative_int",
        skip_serializing_if = "is_zero_int"
    )]
    pub durability_damage: i32,
    pub description: Value,
}
fn is_zero_int(value: &i32) -> bool {
    *value == 0
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProvidesTrimMaterial(pub RegistryValue<super::equipment::trim::TrimMaterial>);
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SulfurCubeContent(pub ItemTemplate);
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeededContainerLoot {
    pub loot_table: Identifier,
    #[serde(default, skip_serializing_if = "is_zero_seed")]
    pub seed: i64,
}
fn is_zero_seed(value: &i64) -> bool {
    *value == 0
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlobalPos {
    pub dimension: Identifier,
    pub pos: [i32; 3],
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LodestoneTracker {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<GlobalPos>,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub tracked: bool,
}
impl Default for LodestoneTracker {
    fn default() -> Self {
        Self {
            target: None,
            tracked: true,
        }
    }
}
impl LodestoneTracker {
    pub fn tick(
        &mut self,
        dimension: &Identifier,
        in_bounds: impl FnOnce([i32; 3]) -> bool,
        loaded_lodestone: impl FnOnce([i32; 3]) -> Option<bool>,
    ) {
        if let Some(target) = &self.target
            && self.tracked
            && &target.dimension == dimension
            && (!in_bounds(target.pos) || loaded_lodestone(target.pos) == Some(false))
        {
            self.target = None;
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MapDecorations(pub BTreeMap<String, MapDecoration>);
impl MapDecorations {
    pub fn with_decoration(&self, id: String, entry: MapDecoration) -> Self {
        let mut result = self.clone();
        result.0.insert(id, entry);
        result
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MapDecoration {
    pub r#type: Identifier,
    pub x: f64,
    pub z: f64,
    pub rotation: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TooltipDisplay {
    #[serde(default, skip_serializing_if = "is_false")]
    pub hide_tooltip: bool,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "ordered_ids"
    )]
    pub hidden_components: Vec<Identifier>,
}
fn ordered_ids<'de, D: Deserializer<'de>>(source: D) -> Result<Vec<Identifier>, D::Error> {
    let mut seen = BTreeSet::new();
    Ok(Vec::<Identifier>::deserialize(source)?
        .into_iter()
        .filter(|id| seen.insert(id.clone()))
        .collect())
}
impl TooltipDisplay {
    pub fn shows(&self, component: &Identifier) -> bool {
        !self.hide_tooltip && !self.hidden_components.contains(component)
    }
    pub fn with_hidden(&self, component: Identifier, hidden: bool) -> Self {
        let mut result = self.clone();
        if hidden {
            if !result.hidden_components.contains(&component) {
                result.hidden_components.push(component);
            }
        } else {
            result.hidden_components.retain(|id| *id != component);
        }
        result
    }
}

pub trait ConsumableListener {
    fn on_consume(
        &self,
        context: &mut dyn super::consume_effects::ConsumeEffectContext,
        stack: &ItemTemplate,
        consumable: &Value,
    );
    fn cancel_using_item(&self, _stack: &ItemTemplate, _packets: &mut Vec<Vec<u8>>) {}
}
pub trait TooltipProvider {
    fn add_to_tooltip(&self, context: &dyn TooltipContext, output: &mut dyn FnMut(Value));
}
pub trait TooltipContext {
    fn hover_name(&self, stack: &ItemTemplate) -> Value;
    fn display_name(&self, stack: &ItemTemplate) -> Value {
        self.hover_name(stack)
    }
    fn item_details(&self, _stack: &ItemTemplate) -> Vec<Value> {
        Vec::new()
    }
    fn instrument_description(&self, instrument: &RegistryValue<Instrument>) -> Option<Value> {
        match instrument {
            RegistryValue::Direct(instrument) => Some(instrument.description.clone()),
            RegistryValue::Reference(_) => None,
        }
    }
    fn entity_is_disallowed_in_peaceful(&self, _entity_type: &Identifier) -> bool {
        false
    }
    fn is_peaceful(&self) -> bool {
        false
    }
}
impl TooltipProvider for SeededContainerLoot {
    fn add_to_tooltip(&self, _: &dyn TooltipContext, output: &mut dyn FnMut(Value)) {
        output(serde_json::json!({"translate":"item.container.loot_table.unknown"}))
    }
}
impl TooltipProvider for SulfurCubeContent {
    fn add_to_tooltip(&self, context: &dyn TooltipContext, output: &mut dyn FnMut(Value)) {
        output(
            serde_json::json!({"translate":"entity.minecraft.sulfur_cube.content", "with":[context.hover_name(&self.0)], "italic":true,"color":"gray"}),
        )
    }
}
impl TooltipProvider for InstrumentComponent {
    fn add_to_tooltip(&self, context: &dyn TooltipContext, output: &mut dyn FnMut(Value)) {
        if let Some(description) = context.instrument_description(&self.0) {
            output(serde_json::json!({"text":"","extra":[description],"color":"gray"}));
        }
    }
}
