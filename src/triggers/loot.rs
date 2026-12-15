//! Loot condition holders used in advancement entity and block-use contexts.

use super::{
    id, invalid, list,
    simple::{Fields, TriggerContext},
};
use crate::{
    components::ComponentValueCodec,
    environment_attributes::{AttributeValue, EnvironmentAttribute, EnvironmentAttributes},
    nbt::Tag,
    predicates::{
        BlockPredicate, EntityPredicate, ItemPredicate, LocationPredicate,
        entity::{EntityContext, EntityView},
        item::ItemView,
        world::BlockEntityView,
    },
    registry::BlockState,
};
use serde_json::Value;
use std::io;

/// Advancement loot parameters. The origin is the player position for entity
/// events and the center of the affected block for block events.
pub struct LootContext<'a> {
    pub context: EntityContext<'a>,
    pub entity: Option<&'a dyn EntityView>,
    pub block: Option<&'a BlockState>,
    pub block_entity: Option<&'a dyn BlockEntityView>,
    pub tool: Option<ItemView<'a>>,
}

impl<'a> LootContext<'a> {
    pub fn for_entity(context: &'a TriggerContext<'_>, entity: Option<&'a dyn EntityView>) -> Self {
        Self {
            context: context.entity_context(),
            entity,
            block: None,
            block_entity: None,
            tool: None,
        }
    }
}

/// Services owned by the loot and world runtime. Named predicates and tags
/// come from the same data pack registry as the criterion being evaluated.
pub trait LootRuntime {
    fn condition(&self, id: &str) -> Option<&LootCondition>;
    fn condition_tag(&self, id: &str) -> Option<&[String]>;
    fn next_float(&self) -> f32;

    fn weather(&self) -> (bool, bool);
    fn clock_ticks(&self, clock: &str) -> Option<i64>;
    fn score(&self, entity: &dyn EntityView, objective: &str) -> Option<i32>;
    fn attribute(
        &self,
        attribute: &EnvironmentAttribute,
        context: &LootContext<'_>,
    ) -> AttributeValue;
    /// Evaluate a registered or nonconstant Canvas context number provider.
    fn int_provider(&self, definition: &Value, context: &LootContext<'_>) -> Option<i32>;
    fn float_provider(&self, definition: &Value, context: &LootContext<'_>) -> Option<f32>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityTarget {
    This,
    Attacker,
    DirectAttacker,
    AttackingPlayer,
    TargetEntity,
    InteractingEntity,
}

impl EntityTarget {
    fn from_json(value: &Value) -> io::Result<Self> {
        match value.as_str() {
            Some("this") => Ok(Self::This),
            Some("attacker") => Ok(Self::Attacker),
            Some("direct_attacker") => Ok(Self::DirectAttacker),
            Some("attacking_player") => Ok(Self::AttackingPlayer),
            Some("target_entity") => Ok(Self::TargetEntity),
            Some("interacting_entity") => Ok(Self::InteractingEntity),
            _ => Err(invalid("unknown loot entity target")),
        }
    }

    pub fn entity<'a>(self, context: &LootContext<'a>) -> Option<&'a dyn EntityView> {
        match self {
            Self::This => context.entity,
            // Both advancement loot context parameter sets omit these targets.
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub enum LootTerms {
    Direct(Vec<LootCondition>),
    Tag(String),
}

impl LootTerms {
    fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        if let Some(tag) = value.as_str().and_then(|value| value.strip_prefix('#')) {
            let tag = id(&Value::String(tag.to_owned()))?;
            codecs.validate_holder("minecraft:predicate", &tag, true)?;
            return Ok(Self::Tag(tag));
        }
        if let Some(entries) = value.as_array() {
            if let Some(first) = entries.first() {
                if entries
                    .iter()
                    .any(|entry| entry.is_string() != first.is_string())
                {
                    return Err(invalid("mixed inline and referenced loot conditions"));
                }
            }
            return list(value, |value| LootCondition::from_json(value, codecs)).map(Self::Direct);
        }
        Ok(Self::Direct(vec![LootCondition::from_json(value, codecs)?]))
    }

    fn matches<'a>(
        &'a self,
        all: bool,
        context: &LootContext<'_>,
        runtime: &'a dyn LootRuntime,
        active: &mut Vec<&'a str>,
    ) -> bool {
        match self {
            Self::Direct(terms) => combine(
                terms.iter().map(|term| term.test(context, runtime, active)),
                all,
            ),
            Self::Tag(tag) => runtime.condition_tag(tag).is_some_and(|ids| {
                combine(
                    ids.iter()
                        .map(|id| test_reference(id, context, runtime, active)),
                    all,
                )
            }),
        }
    }
}

fn combine(mut terms: impl Iterator<Item = bool>, all: bool) -> bool {
    if all {
        terms.all(|matched| matched)
    } else {
        terms.any(|matched| matched)
    }
}

fn test_reference<'a>(
    id: &'a str,
    context: &LootContext<'_>,
    runtime: &'a dyn LootRuntime,
    active: &mut Vec<&'a str>,
) -> bool {
    let Some(condition) = runtime.condition(id) else {
        return false;
    };
    if active.contains(&id) {
        return false;
    }
    active.push(id);
    let result = condition.test(context, runtime, active);
    active.pop();
    result
}

#[derive(Clone, Debug)]
pub enum LootCondition {
    Reference(String),
    Inverted(Box<Self>),
    AnyOf(LootTerms),
    AllOf(LootTerms),
    EntityProperties(EntityTarget, Option<EntityPredicate>),
    MatchBlock(Box<BlockPredicate>),
    MatchTool(Option<ItemPredicate>),
    LocationCheck {
        predicate: Option<Box<LocationPredicate>>,
        offset: [i32; 3],
    },
    RandomChance(LootNumber<f32>),
    EntityScores {
        target: EntityTarget,
        scores: Vec<(String, LootRange<i32>)>,
    },
    TableBonus {
        enchantment: String,
        chances: Vec<f32>,
    },
    Weather {
        raining: Option<bool>,
        thundering: Option<bool>,
    },
    Time {
        clock: String,
        period: Option<i64>,
        test: LootRange<i32>,
    },
    IntValue(LootNumber<i32>, LootRange<i32>),
    FloatValue(LootNumber<f32>, LootRange<f32>),
    EnvironmentAttribute {
        key: String,
        expected: Box<AttributeValue>,
    },
    KilledByPlayer,
    SurvivesExplosion,
    DamageSourceProperties,
    EnchantmentActiveCheck,
}

impl LootCondition {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        if value.is_string() {
            let key = id(value)?;
            codecs.validate_holder("minecraft:predicate", &key, false)?;
            return Ok(Self::Reference(key));
        }

        let fields = Fields::new(value, codecs)?;
        let kind = id(fields.required("type")?)?;
        Ok(match kind.as_str() {
            "minecraft:inverted" => {
                Self::Inverted(Box::new(Self::from_json(fields.required("term")?, codecs)?))
            }
            "minecraft:any_of" => {
                Self::AnyOf(LootTerms::from_json(fields.required("terms")?, codecs)?)
            }
            "minecraft:all_of" => {
                Self::AllOf(LootTerms::from_json(fields.required("terms")?, codecs)?)
            }
            "minecraft:entity_properties" => Self::EntityProperties(
                EntityTarget::from_json(fields.required("entity")?)?,
                fields.optional("predicate", |value| {
                    EntityPredicate::from_json(value, codecs)
                })?,
            ),
            "minecraft:match_block" => {
                Self::MatchBlock(Box::new(BlockPredicate::from_json(value, codecs)?))
            }
            "minecraft:match_tool" => Self::MatchTool(fields.item("predicate")?),
            "minecraft:location_check" => Self::LocationCheck {
                predicate: fields.optional("predicate", |value| {
                    LocationPredicate::from_json(value, codecs).map(Box::new)
                })?,
                offset: [
                    fields.decoded("offsetX")?.unwrap_or_default(),
                    fields.decoded("offsetY")?.unwrap_or_default(),
                    fields.decoded("offsetZ")?.unwrap_or_default(),
                ],
            },
            "minecraft:random_chance" => {
                Self::RandomChance(float_provider(fields.required("chance")?, codecs)?)
            }
            "minecraft:random_chance_with_enchanted_bonus" => {
                let chance = fields
                    .decoded::<f32>("unenchanted_chance")?
                    .filter(|chance| (0.0..=1.0).contains(chance))
                    .ok_or_else(|| invalid("expected unenchanted_chance in 0..=1"))?;
                level_based_value(fields.required("enchanted_chance")?, codecs)?;
                registered(&fields, "enchantment", "minecraft:enchantment")?;
                // Advancement loot contexts never carry a killer.
                Self::RandomChance(LootNumber::Constant(chance))
            }
            "minecraft:killed_by_player" => Self::KilledByPlayer,
            "minecraft:survives_explosion" => Self::SurvivesExplosion,
            "minecraft:damage_source_properties" => {
                fields.optional("predicate", |value| {
                    crate::predicates::DamageSourcePredicate::from_json(value, codecs)
                })?;
                Self::DamageSourceProperties
            }
            "minecraft:enchantment_active_check" => {
                fields
                    .decoded::<bool>("active")?
                    .ok_or_else(|| invalid("missing active"))?;
                Self::EnchantmentActiveCheck
            }
            "minecraft:entity_scores" => Self::EntityScores {
                target: EntityTarget::from_json(fields.required("entity")?)?,
                scores: super::object(fields.required("scores")?)?
                    .iter()
                    .map(|(name, range)| {
                        LootRange::from_json(range, |value| int_provider(value, codecs))
                            .map(|range| (name.clone(), range))
                    })
                    .collect::<io::Result<_>>()?,
            },
            "minecraft:table_bonus" => {
                let enchantment = registered(&fields, "enchantment", "minecraft:enchantment")?;
                let chances = list(fields.required("chances")?, float)?;
                if chances.is_empty() {
                    return Err(invalid("expected at least one chance"));
                }
                Self::TableBonus {
                    enchantment,
                    chances,
                }
            }
            "minecraft:weather_check" => Self::Weather {
                raining: fields.decoded("raining")?,
                thundering: fields.decoded("thundering")?,
            },
            "minecraft:time_check" => Self::Time {
                clock: registered(&fields, "clock", "minecraft:world_clock")?,
                period: fields.decoded("period")?,
                test: LootRange::from_json(fields.required("value")?, |value| {
                    int_provider(value, codecs)
                })?,
            },
            "minecraft:int_value_check" => Self::IntValue(
                int_provider(fields.required("value")?, codecs)?,
                LootRange::from_json(fields.required("test")?, |value| {
                    int_provider(value, codecs)
                })?,
            ),
            "minecraft:float_value_check" => Self::FloatValue(
                float_provider(fields.required("value")?, codecs)?,
                LootRange::from_json(fields.required("test")?, |value| {
                    float_provider(value, codecs)
                })?,
            ),
            "minecraft:environment_attribute_check" => {
                let key = id(fields.required("attribute")?)?;
                let attribute = EnvironmentAttributes::get(&key)
                    .ok_or_else(|| invalid(format!("unknown environment attribute {key}")))?;
                let expected = attribute
                    .attribute_type
                    .decode_value(fields.required("value")?)
                    .map_err(invalid)?;
                Self::EnvironmentAttribute {
                    key,
                    expected: Box::new(expected),
                }
            }
            _ => return Err(invalid(format!("unknown loot condition {kind}"))),
        })
    }

    pub fn matches(&self, context: &LootContext<'_>, runtime: &dyn LootRuntime) -> bool {
        self.test(context, runtime, &mut Vec::new())
    }

    fn test<'a>(
        &'a self,
        context: &LootContext<'_>,
        runtime: &'a dyn LootRuntime,
        active: &mut Vec<&'a str>,
    ) -> bool {
        match self {
            Self::Reference(id) => test_reference(id, context, runtime, active),
            Self::Inverted(term) => !term.test(context, runtime, active),
            Self::AnyOf(terms) => terms.matches(false, context, runtime, active),
            Self::AllOf(terms) => terms.matches(true, context, runtime, active),
            Self::EntityProperties(target, predicate) => {
                predicate.as_ref().is_none_or(|predicate| {
                    predicate.matches(&context.context, target.entity(context))
                })
            }
            Self::MatchBlock(predicate) => context.block.is_some_and(|block| {
                predicate.matches_state(block, context.context.world, context.context.components)
                    && predicate
                        .matches_block_entity(context.block_entity, context.context.components)
            }),
            Self::MatchTool(predicate) => context.tool.is_some_and(|tool| {
                predicate
                    .as_ref()
                    .is_none_or(|predicate| tool.matches(predicate, context.context.components))
            }),
            Self::LocationCheck { predicate, offset } => {
                context.context.origin.is_some_and(|origin| {
                    predicate.as_ref().is_none_or(|predicate| {
                        let pos = std::array::from_fn(|i| origin[i] + f64::from(offset[i]));
                        predicate.matches(context.context.world, pos, context.context.components)
                    })
                })
            }
            Self::RandomChance(chance) => chance
                .get(|value| runtime.float_provider(value, context))
                .is_some_and(|chance| runtime.next_float() < chance),
            Self::EntityScores { target, scores } => target.entity(context).is_some_and(|entity| {
                scores.iter().all(|(name, range)| {
                    range.matches(
                        || runtime.score(entity, name),
                        |definition| runtime.int_provider(definition, context),
                        false,
                    )
                })
            }),
            Self::TableBonus {
                enchantment,
                chances,
            } => {
                let level = context
                    .tool
                    .and_then(|tool| tool.components.get(crate::enchantments::ACTIVE))
                    .and_then(|levels| match levels {
                        Tag::Compound(levels) => levels.get(enchantment),
                        _ => None,
                    })
                    .and_then(|level| match level {
                        Tag::Int(level) => usize::try_from(*level).ok(),
                        _ => None,
                    })
                    .unwrap_or(0);
                let index = level.min(chances.len().saturating_sub(1));
                chances
                    .get(index)
                    .is_some_and(|&chance| runtime.next_float() < chance)
            }
            Self::Weather {
                raining,
                thundering,
            } => {
                let (rain, thunder) = runtime.weather();
                raining.is_none_or(|expected| expected == rain)
                    && thundering.is_none_or(|expected| expected == thunder)
            }
            Self::Time {
                clock,
                period,
                test,
            } => runtime.clock_ticks(clock).is_some_and(|ticks| {
                let ticks = match period {
                    Some(0) => return false,
                    Some(period) => ticks.wrapping_rem(*period),
                    None => ticks,
                };
                test.matches(
                    || Some(ticks as i32),
                    |definition| runtime.int_provider(definition, context),
                    false,
                )
            }),
            Self::IntValue(value, test) => {
                let sample = |definition: &Value| runtime.int_provider(definition, context);
                test.matches(|| value.get(sample), sample, true)
            }
            Self::FloatValue(value, test) => {
                let sample = |definition: &Value| runtime.float_provider(definition, context);
                test.matches(|| value.get(sample), sample, true)
            }
            Self::EnvironmentAttribute { key, expected } => EnvironmentAttributes::get(key)
                .is_some_and(|attribute| runtime.attribute(attribute, context) == **expected),
            Self::SurvivesExplosion => true,
            Self::KilledByPlayer | Self::DamageSourceProperties | Self::EnchantmentActiveCheck => {
                false
            }
        }
    }
}

fn registered(
    fields: &Fields<'_, impl ComponentValueCodec>,
    name: &str,
    registry: &str,
) -> io::Result<String> {
    let key = id(fields.required(name)?)?;
    fields.codecs.validate_holder(registry, &key, false)?;
    Ok(key)
}

fn float(value: &Value) -> io::Result<f32> {
    value
        .as_f64()
        .map(|value| value as f32)
        .ok_or_else(|| invalid("expected a float"))
}

fn int(value: &Value) -> io::Result<i32> {
    serde::Deserialize::deserialize(value).map_err(invalid)
}

#[derive(Clone, Debug)]
pub enum LootNumber<T> {
    Constant(T),
    Provider(Value),
}

impl<T: Copy> LootNumber<T> {
    fn from_json(
        value: &Value,
        registry: &str,
        codecs: &impl ComponentValueCodec,
        constant: impl Fn(&Value) -> io::Result<T>,
    ) -> io::Result<Self> {
        if value.is_number() {
            return constant(value).map(Self::Constant);
        }
        if value.is_string() {
            let name = id(value)?;
            codecs.validate_holder(registry, &name, false)?;
            return Ok(Self::Provider(Value::String(name)));
        }
        let fields = Fields::new(value, codecs)?;
        let kind = id(fields.required("type")?)?;
        if kind == "minecraft:constant" {
            return constant(fields.required("value")?).map(Self::Constant);
        }
        codecs.validate_holder(&format!("{registry}_type"), &kind, false)?;
        Ok(Self::Provider(value.clone()))
    }

    fn get(&self, evaluate: impl FnOnce(&Value) -> Option<T>) -> Option<T> {
        match self {
            Self::Constant(value) => Some(*value),
            Self::Provider(definition) => evaluate(definition),
        }
    }
}

fn int_provider(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<LootNumber<i32>> {
    LootNumber::from_json(value, "minecraft:context_int_provider", codecs, int)
}

fn float_provider(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<LootNumber<f32>> {
    LootNumber::from_json(value, "minecraft:context_float_provider", codecs, float)
}

#[derive(Clone, Debug)]
pub enum LootRange<T> {
    Point(LootNumber<T>),
    Line {
        min: Option<LootNumber<T>>,
        max: Option<LootNumber<T>>,
    },
}

impl<T: Copy + PartialOrd> LootRange<T> {
    fn from_json(
        value: &Value,
        number: impl Fn(&Value) -> io::Result<LootNumber<T>>,
    ) -> io::Result<Self> {
        // Canvas tries a point provider first, then a min/max map.
        number(value).map(Self::Point).or_else(|_| {
            let fields = super::object(value)?;
            let bound = |key| {
                fields
                    .get(key)
                    .filter(|value| !value.is_null())
                    .map(&number)
                    .transpose()
            };
            Ok(Self::Line {
                min: bound("min")?,
                max: bound("max")?,
            })
        })
    }

    fn matches(
        &self,
        input: impl FnOnce() -> Option<T>,
        evaluate: impl Fn(&Value) -> Option<T>,
        skip_unbounded: bool,
    ) -> bool {
        // The range's provider overload skips sampling an unbounded input.
        if skip_unbounded
            && matches!(
                self,
                Self::Line {
                    min: None,
                    max: None
                }
            )
        {
            return true;
        }
        let Some(value) = input() else {
            return false;
        };
        match self {
            Self::Point(expected) => expected
                .get(evaluate)
                .is_some_and(|expected| expected == value),
            Self::Line { min, max } => {
                min.as_ref()
                    .is_none_or(|min| min.get(&evaluate).is_some_and(|min| value >= min))
                    && max
                        .as_ref()
                        .is_none_or(|max| max.get(&evaluate).is_some_and(|max| value <= max))
            }
        }
    }
}

fn level_based_value(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<()> {
    if value.is_number() {
        return float(value).map(drop);
    }
    let fields = Fields::new(value, codecs)?;
    let base = |name| level_based_value(fields.required(name)?, codecs);
    let number = |name| float(fields.required(name)?);
    match id(fields.required("type")?)?.as_str() {
        "minecraft:constant" => number("value").map(drop),
        "minecraft:linear" => {
            number("base")?;
            number("per_level_above_first").map(drop)
        }
        "minecraft:clamped" => {
            base("value")?;
            if number("max")? <= number("min")? {
                return Err(invalid("level-based maximum must exceed minimum"));
            }
            Ok(())
        }
        "minecraft:fraction" => {
            base("numerator")?;
            base("denominator")
        }
        "minecraft:exponent" => {
            base("base")?;
            base("power")
        }
        "minecraft:levels_squared" => number("added").map(drop),
        "minecraft:lookup" => {
            list(fields.required("values")?, float)?;
            base("fallback")
        }
        kind => Err(invalid(format!("unknown level-based value {kind}"))),
    }
}
