use super::codec::*;
use super::context::{PlacementContext, PlacementGenerator, PlacementWorld};
use super::placement::PlacementModifier;
use crate::components::NbtValues;
use crate::phys::BlockPos;
use crate::random::RandomSource;
use serde_json::{Map, Value, json};
use std::io;

const FEATURE: &str = "minecraft:worldgen/feature";
const PLACED_FEATURE: &str = "minecraft:worldgen/placed_feature";
const FEATURE_TYPE: &str = "minecraft:worldgen/feature_type";

/// The feature registry's holder. An inline holder carries the selected
/// feature type and its codec fields for the feature implementation to decode.
#[derive(Clone, Debug, PartialEq)]
pub enum FeatureHolder {
    Reference(String),
    Inline {
        type_id: String,
        fields: Map<String, Value>,
    },
}

impl FeatureHolder {
    pub fn from_json_with(value: &Value, codecs: &impl PlacementValueCodec) -> io::Result<Self> {
        if value.is_string() {
            let id = identifier(value)?;
            codecs.validate_holder(FEATURE, &id, false)?;
            Ok(Self::Reference(id))
        } else {
            let mut fields = object(value)?.clone();
            let type_id = dispatch(&fields)?;
            codecs.validate_holder(FEATURE_TYPE, &type_id, false)?;
            fields.shift_remove("type");
            let fields = codecs.decode_feature_fields(&type_id, fields)?;
            Ok(Self::Inline { type_id, fields })
        }
    }

    pub fn to_json(&self) -> Value {
        match self {
            Self::Reference(id) => json!(id),
            Self::Inline { type_id, fields } => {
                let mut result = Map::new();
                result.insert("type".into(), json!(type_id));
                result.extend(fields.clone());
                Value::Object(result)
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacedFeature {
    pub feature: FeatureHolder,
    pub placement: Vec<PlacementModifier>,
}

impl PlacedFeature {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        Self::from_json_with(value, &NbtValues)
    }

    pub fn from_json_with(value: &Value, codecs: &impl PlacementValueCodec) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            feature: FeatureHolder::from_json_with(field(fields, "feature")?, codecs)?,
            placement: list(field(fields, "placement")?)?
                .iter()
                .map(|value| PlacementModifier::from_json_with(value, codecs))
                .collect::<io::Result<_>>()?,
        })
    }

    pub fn to_json(&self) -> Value {
        json!({
            "feature": self.feature.to_json(),
            "placement": self.placement.iter().map(PlacementModifier::to_json).collect::<Vec<_>>(),
        })
    }

    pub fn place<W: PlacementWorld, G: PlacementGenerator, R: RandomSource>(
        &self,
        world: &mut W,
        generator: &G,
        executor: &mut impl FeatureExecutor<W, G, R>,
        random: &mut R,
        origin: BlockPos,
    ) -> io::Result<bool> {
        FeaturePlacer::new(world, generator, executor).place(self, random, origin)
    }

    pub fn get_features<W, G, R>(
        &self,
        executor: &impl FeatureExecutor<W, G, R>,
    ) -> io::Result<Vec<FeatureHolder>> {
        let feature = executor.resolve(&self.feature)?;
        let mut result = vec![self.feature.clone()];
        executor.sub_features(&feature, &mut result);
        Ok(result)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlacedFeatureHolder {
    Reference(String),
    Inline(PlacedFeature),
}

impl PlacedFeatureHolder {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        Self::from_json_with(value, &NbtValues)
    }

    pub fn from_json_with(value: &Value, codecs: &impl PlacementValueCodec) -> io::Result<Self> {
        if value.is_string() {
            let id = identifier(value)?;
            codecs.validate_holder(PLACED_FEATURE, &id, false)?;
            Ok(Self::Reference(id))
        } else {
            PlacedFeature::from_json_with(value, codecs).map(Self::Inline)
        }
    }

    pub fn to_json(&self) -> Value {
        match self {
            Self::Reference(id) => json!(id),
            Self::Inline(feature) => feature.to_json(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlacedFeatureSet {
    Tag(String),
    Direct(Vec<PlacedFeatureHolder>),
}

impl PlacedFeatureSet {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        Self::from_json_with(value, &NbtValues)
    }

    pub fn from_json_with(value: &Value, codecs: &impl PlacementValueCodec) -> io::Result<Self> {
        Self::decode(value, codecs, false)
    }

    fn decode(
        value: &Value,
        codecs: &impl PlacementValueCodec,
        always_list: bool,
    ) -> io::Result<Self> {
        if let Some(tag) = value.as_str().and_then(|s| s.strip_prefix('#')) {
            let tag = identifier(&json!(tag))?;
            codecs.validate_holder(PLACED_FEATURE, &tag, true)?;
            return Ok(Self::Tag(tag));
        }
        let entries = if !always_list && !value.is_array() {
            std::slice::from_ref(value)
        } else {
            list(value)?
        };
        entries
            .iter()
            .map(|v| PlacedFeatureHolder::from_json_with(v, codecs))
            .collect::<io::Result<_>>()
            .map(Self::Direct)
    }

    pub fn to_json(&self) -> Value {
        self.encode(false)
    }

    fn encode(&self, always_list: bool) -> Value {
        match self {
            Self::Tag(tag) => json!(format!("#{tag}")),
            Self::Direct(entries) => {
                if let [only] = entries.as_slice()
                    && !always_list
                {
                    only.to_json()
                } else {
                    Value::Array(entries.iter().map(PlacedFeatureHolder::to_json).collect())
                }
            }
        }
    }

    pub fn list_of_lists_from_json(
        value: &Value,
        codecs: &impl PlacementValueCodec,
    ) -> io::Result<Vec<Self>> {
        list(value)?
            .iter()
            .map(|v| Self::decode(v, codecs, true))
            .collect()
    }

    pub fn list_of_lists_to_json(sets: &[Self]) -> Value {
        Value::Array(sets.iter().map(|set| set.encode(true)).collect())
    }
}

/// Adapter to the feature registry and its implementations. Subfeatures are
/// returned in the order used by the resolved feature's getSubFeatures.
pub trait FeatureExecutor<W, G, R> {
    type Feature;

    fn resolve(&self, holder: &FeatureHolder) -> io::Result<Self::Feature>;

    fn place(
        &mut self,
        feature: &Self::Feature,
        world: &mut W,
        generator: &G,
        random: &mut R,
        origin: BlockPos,
    ) -> io::Result<bool>;

    fn sub_features(&self, _feature: &Self::Feature, _output: &mut Vec<FeatureHolder>) {}
    fn track_attempt(
        &mut self,
        _world: &W,
        _feature: &Self::Feature,
        _top_feature: Option<&PlacedFeature>,
    ) {
    }
}

pub struct FeaturePlacer<'a, W, G, E> {
    world: &'a mut W,
    generator: &'a G,
    executor: &'a mut E,
}

impl<'a, W: PlacementWorld, G: PlacementGenerator, E> FeaturePlacer<'a, W, G, E> {
    pub fn new(world: &'a mut W, generator: &'a G, executor: &'a mut E) -> Self {
        Self {
            world,
            generator,
            executor,
        }
    }

    pub fn place<R: RandomSource>(
        &mut self,
        placed: &PlacedFeature,
        random: &mut R,
        origin: BlockPos,
    ) -> io::Result<bool>
    where
        E: FeatureExecutor<W, G, R>,
    {
        self.place_inner(placed, None, random, origin)
    }

    pub fn place_with_biome_check<R: RandomSource>(
        &mut self,
        placed: &PlacedFeature,
        random: &mut R,
        origin: BlockPos,
    ) -> io::Result<bool>
    where
        E: FeatureExecutor<W, G, R>,
    {
        self.place_inner(placed, Some(placed), random, origin)
    }

    fn place_inner<R: RandomSource>(
        &mut self,
        placed: &PlacedFeature,
        top_feature: Option<&PlacedFeature>,
        random: &mut R,
        origin: BlockPos,
    ) -> io::Result<bool>
    where
        E: FeatureExecutor<W, G, R>,
    {
        let generation_height =
            PlacementContext::new(self.world, self.generator, top_feature).generation_height();
        let feature = self.executor.resolve(&placed.feature)?;
        if placed.placement.is_empty() {
            self.executor
                .track_attempt(self.world, &feature, top_feature);
            return self
                .executor
                .place(&feature, self.world, self.generator, random, origin);
        }

        let mut placed_any = false;
        let mut pending = vec![(origin, 0)];
        let mut modified = Vec::new();
        while let Some((pos, index)) = pending.pop() {
            let context = PlacementContext {
                world: self.world,
                generator: self.generator,
                top_feature,
                generation_height,
            };
            placed.placement[index].modify(&context, random, pos, |pos| modified.push(pos))?;
            let next_index = index + 1;
            if next_index < placed.placement.len() {
                pending.extend(modified.drain(..).rev().map(|pos| (pos, next_index)));
            } else {
                for pos in modified.drain(..) {
                    placed_any |=
                        self.executor
                            .place(&feature, self.world, self.generator, random, pos)?;
                    self.executor
                        .track_attempt(self.world, &feature, top_feature);
                }
            }
        }
        Ok(placed_any)
    }
}
