//! Loot condition holders, composition, and full loot-context evaluation.

use super::{
    codec::{Fields, RegistrySet, decode, holder, invalid},
    params::{LootContextArg, LootContextParams, LootParam, LootParams},
    validation::{Validatable, ValidationContext},
};
pub use crate::triggers::loot::LootCondition as LootItemCondition;
use crate::{
    components::{ComponentValueCodec, NbtValues},
    environment_attributes::{AttributeValue, EnvironmentAttribute},
    loot_providers::{Evaluation, Holder, floats::LevelBasedValue, number::ProviderCondition},
    nbt::Tag,
    predicates::{DamageSourcePredicate, entity::EntityView},
    random::RandomSource,
    triggers::loot::{EntityTarget, LootContext, LootNumber, LootRange, LootRuntime},
};
use serde_json::{Value, json};
use std::{cell::RefCell, io};

type ConditionSet = RegistrySet<Condition>;
pub type LootItemEntityPropertyCondition =
    (EntityTarget, Option<crate::predicates::EntityPredicate>);

#[derive(Clone, Debug)]
pub struct Condition {
    kind: Kind,
    definition: Value,
    trigger: std::sync::OnceLock<Option<LootItemCondition>>,
}

#[derive(Clone, Debug)]
enum Kind {
    Shared(LootItemCondition),
    EntityProperties(LootItemEntityPropertyCondition),
    Reference(String),
    Inverted(Box<Condition>),
    Composite(CompositeLootItemCondition),
    Damage(Option<Box<DamageSourcePredicate>>),
    EnchantmentActive(bool),
    EnchantedChance {
        base: f32,
        value: LevelBasedValue,
        enchantment: String,
    },
}

#[derive(Clone, Debug)]
pub struct CompositeLootItemCondition {
    all: bool,
    terms: ConditionSet,
}

pub struct LootItemConditionTypes;

impl LootItemConditionTypes {
    pub const IDS: &[&str] = &[
        "inverted",
        "any_of",
        "all_of",
        "random_chance",
        "random_chance_with_enchanted_bonus",
        "entity_properties",
        "killed_by_player",
        "entity_scores",
        "match_block",
        "match_tool",
        "table_bonus",
        "survives_explosion",
        "damage_source_properties",
        "location_check",
        "weather_check",
        "time_check",
        "int_value_check",
        "float_value_check",
        "enchantment_active_check",
        "environment_attribute_check",
    ];
}

pub trait ConditionUserBuilder: Sized {
    fn when(self, condition: Condition) -> Self;
}

impl Condition {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let registry = "minecraft:predicate";
        let kind = if let Some(terms) = value.as_array() {
            Kind::Composite(CompositeLootItemCondition {
                all: true,
                terms: RegistrySet::Direct(
                    terms
                        .iter()
                        .map(|term| Self::from_json(term, codecs))
                        .collect::<io::Result<_>>()?,
                ),
            })
        } else if value.is_string() {
            Kind::Reference(holder(value, registry, codecs)?)
        } else {
            let legacy;
            let value = if value.get("type").is_none()
                && value.get("condition").is_some_and(Value::is_string)
            {
                let mut fields = value
                    .as_object()
                    .expect("condition field requires an object")
                    .clone();
                let kind = fields.remove("condition").expect("condition field exists");
                fields.insert("type".into(), kind);
                legacy = Value::Object(fields);
                &legacy
            } else {
                value
            };
            let fields = Fields::new(value)?;
            match fields.kind()?.as_str() {
                "minecraft:reference" => {
                    Kind::Reference(holder(fields.required("name")?, registry, codecs)?)
                }
                "minecraft:value_check" => {
                    let mut normalized = value.clone();
                    normalized["type"] = json!("minecraft:int_value_check");
                    Kind::Shared(LootItemCondition::from_json(&normalized, codecs)?)
                }
                "minecraft:inverted" => {
                    Kind::Inverted(Box::new(Self::from_json(fields.required("term")?, codecs)?))
                }
                kind @ ("minecraft:all_of" | "minecraft:any_of") => {
                    Kind::Composite(CompositeLootItemCondition {
                        all: kind == "minecraft:all_of",
                        terms: Self::terms(fields.required("terms")?, codecs)?,
                    })
                }
                "minecraft:damage_source_properties" => {
                    Kind::Damage(fields.optional("predicate", |v| {
                        DamageSourcePredicate::from_json(v, codecs).map(Box::new)
                    })?)
                }
                "minecraft:enchantment_active_check" => {
                    Kind::EnchantmentActive(decode(fields.required("active")?)?)
                }
                "minecraft:random_chance_with_enchanted_bonus" => {
                    let base: f32 = decode(fields.required("unenchanted_chance")?)?;
                    if !(0.0..=1.0).contains(&base) {
                        return Err(invalid("chance must be in 0..=1"));
                    }
                    Kind::EnchantedChance {
                        base,
                        value: LevelBasedValue::from_json(fields.required("enchanted_chance")?)?,
                        enchantment: holder(
                            fields.required("enchantment")?,
                            "minecraft:enchantment",
                            codecs,
                        )?,
                    }
                }
                _ => match LootItemCondition::from_json(value, codecs)? {
                    LootItemCondition::EntityProperties(target, predicate) => {
                        Kind::EntityProperties((target, predicate))
                    }
                    condition => Kind::Shared(condition),
                },
            }
        };
        Ok(Self {
            kind,
            definition: value.clone(),
            trigger: Default::default(),
        })
    }

    pub(super) fn all(first: Self, second: Self) -> Self {
        Self {
            definition: json!({"type":"minecraft:all_of","terms":[first.to_json(),second.to_json()]}),
            kind: Kind::Composite(CompositeLootItemCondition {
                all: true,
                terms: RegistrySet::Direct(vec![first, second]),
            }),
            trigger: Default::default(),
        }
    }

    fn terms(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<ConditionSet> {
        RegistrySet::from_json(value, "minecraft:predicate", codecs, |value| {
            if value.is_array() {
                return Err(invalid("expected a typed loot predicate"));
            }
            Self::from_json(value, codecs)
        })
    }

    pub fn to_json(&self) -> &Value {
        &self.definition
    }

    pub fn matches<R: RandomSource>(
        &self,
        evaluation: &mut Evaluation<'_, R, LootParams<'_>>,
    ) -> bool {
        let params = evaluation.context;
        let entity_context = || params.world.entity_context(params.origin());
        match &self.kind {
            Kind::Reference(id) => Self::reference(id, evaluation),
            Kind::Inverted(term) => !term.matches(evaluation),
            Kind::Composite(terms) => match &terms.terms {
                RegistrySet::Direct(terms_list) => combine(
                    terms.all,
                    terms_list.iter().map(|term| term.matches(evaluation)),
                ),
                RegistrySet::Tag(tag) => params
                    .registry
                    .tag("minecraft:predicate", tag)
                    .is_some_and(|ids| {
                        combine(
                            terms.all,
                            ids.iter().map(|id| Self::reference(id, evaluation)),
                        )
                    }),
            },
            Kind::EntityProperties((target, predicate)) => {
                predicate.as_ref().is_none_or(|predicate| {
                    predicate.matches(&entity_context(), params.entity(*target))
                })
            }
            Kind::Damage(predicate) => {
                match (params.origin(), params.get(LootContextParams::DamageSource)) {
                    (Some(_), Some(LootParam::DamageSource(damage))) => predicate
                        .as_ref()
                        .is_none_or(|predicate| predicate.matches(&entity_context(), damage)),
                    _ => false,
                }
            }
            Kind::EnchantmentActive(expected) => {
                matches!(params.get(LootContextParams::EnchantmentActive), Some(LootParam::EnchantmentActive(active)) if active == expected)
            }
            Kind::EnchantedChance {
                base,
                value,
                enchantment,
            } => {
                let level = killer_enchantment(params, enchantment);
                let chance = if level > 0 {
                    value.calculate(level).unwrap_or_default()
                } else {
                    *base
                };
                evaluation.random.next_float() < chance
            }
            Kind::Shared(condition) => match condition {
                LootItemCondition::KilledByPlayer => {
                    params.entity(EntityTarget::AttackingPlayer).is_some()
                }
                LootItemCondition::SurvivesExplosion => {
                    match params.get(LootContextParams::ExplosionRadius) {
                        Some(LootParam::ExplosionRadius(radius)) => {
                            evaluation.random.next_float() < 1.0 / radius
                        }
                        _ => true,
                    }
                }
                LootItemCondition::EntityScores { target, scores } => {
                    params.entity(*target).is_some_and(|entity| {
                        params.world.score_holder(entity).is_some_and(|holder| {
                            scores.iter().all(|(name, range)| {
                                params
                                    .world
                                    .score(holder, name)
                                    .is_some_and(|score| int_range(range, score, evaluation))
                            })
                        })
                    })
                }
                _ => {
                    let context = LootContext {
                        context: entity_context(),
                        entity: params.entity(EntityTarget::This),
                        block: params.block(),
                        block_entity: params.block_entity(),
                        tool: params.tool(),
                    };
                    condition.matches(&context, &Runtime::new(evaluation))
                }
            },
        }
    }

    pub(crate) fn reference<R: RandomSource>(
        id: &str,
        evaluation: &mut Evaluation<'_, R, LootParams<'_>>,
    ) -> bool {
        let params = evaluation.context;
        let Some(condition) = params.registry.predicates.get(id) else {
            return false;
        };
        {
            let mut active = params.active_predicates.borrow_mut();
            // Bound long chains as well as repeated references.
            if active.len() >= 128 || !active.insert(id.to_owned()) {
                return false;
            }
        }
        struct Guard<'a, 'p>(&'a LootParams<'p>, &'a str);
        impl Drop for Guard<'_, '_> {
            fn drop(&mut self) {
                self.0.active_predicates.borrow_mut().remove(self.1);
            }
        }
        let _guard = Guard(params, id);
        condition.matches(evaluation)
    }
}

fn combine(all: bool, mut terms: impl Iterator<Item = bool>) -> bool {
    if all {
        terms.all(|term| term)
    } else {
        terms.any(|term| term)
    }
}

pub(crate) fn killer_enchantment(params: &LootParams<'_>, name: &str) -> i32 {
    use crate::predicates::entity::EquipmentSlot::*;
    params
        .entity(EntityTarget::Attacker)
        .and_then(EntityView::living)
        .map_or(0, |entity| {
            [Mainhand, Offhand, Head, Chest, Legs, Feet, Body]
                .into_iter()
                .filter(|slot| {
                    if name == "minecraft:looting" {
                        return matches!(slot, Mainhand);
                    }
                    params
                        .registry
                        .enchantments
                        .get(name)
                        .is_none_or(|rule| rule.allows_slot(*slot))
                })
                .map(|slot| {
                    match entity
                        .equipment(slot)
                        .components
                        .get("minecraft:enchantments")
                    {
                        Some(Tag::Compound(levels)) => {
                            super::table::tag_int(levels.get(name)).unwrap_or_default()
                        }
                        _ => 0,
                    }
                })
                .max()
                .unwrap_or_default()
        })
}

fn int_range<R: RandomSource>(
    range: &LootRange<i32>,
    score: i32,
    evaluation: &mut Evaluation<'_, R, LootParams<'_>>,
) -> bool {
    let mut get = |number: &LootNumber<i32>| match number {
        LootNumber::Constant(value) => Some(*value),
        LootNumber::Provider(value) => super::IntProvider::from_json(value, &NbtValues)
            .ok()?
            .get(evaluation)
            .ok(),
    };
    match range {
        LootRange::Point(point) => get(point) == Some(score),
        LootRange::Line { min, max } => {
            min.as_ref()
                .is_none_or(|min| get(min).is_some_and(|min| score >= min))
                && max
                    .as_ref()
                    .is_none_or(|max| get(max).is_some_and(|max| score <= max))
        }
    }
}

pub(crate) struct Runtime<'a, 'b, 'p, R>(
    RefCell<&'a mut Evaluation<'b, R, LootParams<'p>>>,
    &'p super::LootRegistry,
);

impl<'a, 'b, 'p, R> Runtime<'a, 'b, 'p, R> {
    pub(crate) fn new(evaluation: &'a mut Evaluation<'b, R, LootParams<'p>>) -> Self {
        let registry = evaluation.context.registry;
        Self(RefCell::new(evaluation), registry)
    }
}

impl<R: RandomSource> LootRuntime for Runtime<'_, '_, '_, R> {
    fn condition(&self, id: &str) -> Option<&LootItemCondition> {
        let condition = self.1.predicates.get(id)?;
        condition
            .trigger
            .get_or_init(|| LootItemCondition::from_json(condition.to_json(), &NbtValues).ok())
            .as_ref()
    }
    fn condition_tag(&self, id: &str) -> Option<&[String]> {
        self.1.tag("minecraft:predicate", id)
    }
    fn next_float(&self) -> f32 {
        self.0.borrow_mut().random.next_float()
    }
    fn weather(&self) -> (bool, bool) {
        self.0.borrow().context.world.weather()
    }
    fn clock_ticks(&self, clock: &str) -> Option<i64> {
        self.0.borrow().context.world.clock_ticks(clock)
    }
    fn score(&self, entity: &dyn EntityView, objective: &str) -> Option<i32> {
        let world = self.0.borrow().context.world;
        world.score(world.score_holder(entity)?, objective)
    }
    fn attribute(
        &self,
        attribute: &EnvironmentAttribute,
        context: &LootContext<'_>,
    ) -> AttributeValue {
        self.0
            .borrow()
            .context
            .world
            .attribute(attribute, context.context.origin)
    }
    fn int_provider(&self, definition: &Value, _: &LootContext<'_>) -> Option<i32> {
        super::IntProvider::from_json(definition, &NbtValues)
            .ok()?
            .get(&mut self.0.borrow_mut())
            .ok()
    }
    fn float_provider(&self, definition: &Value, _: &LootContext<'_>) -> Option<f32> {
        super::FloatProvider::from_json(definition, &NbtValues)
            .ok()?
            .get(&mut self.0.borrow_mut())
            .ok()
    }
}

pub(super) fn matches_provider_condition<R: RandomSource>(
    condition: &ProviderCondition,
    evaluation: &mut Evaluation<'_, R, LootParams<'_>>,
) -> bool {
    Condition::from_json(condition.to_json(), &NbtValues)
        .is_ok_and(|condition| condition.matches(evaluation))
}

impl Validatable for Condition {
    fn validate(&self, ctx: &mut ValidationContext<'_>) {
        match &self.kind {
            Kind::Reference(id) => ctx.predicate(id),
            Kind::Inverted(term) => ctx.field("term", |ctx| term.validate(ctx)),
            Kind::Composite(terms) => ctx.field("terms", |ctx| match &terms.terms {
                RegistrySet::Direct(terms) => ctx.list(terms),
                RegistrySet::Tag(tag) => {
                    ctx.tag("minecraft:predicate", tag, |ctx, id| ctx.predicate(id))
                }
            }),
            Kind::EntityProperties((target, _)) => {
                ctx.require(LootContextArg::Entity(*target).parameter());
                ctx.require(LootContextParams::Origin);
            }
            Kind::Damage(_) => {
                ctx.require(LootContextParams::DamageSource);
                ctx.require(LootContextParams::Origin);
            }
            Kind::EnchantmentActive(_) => ctx.require(LootContextParams::EnchantmentActive),
            Kind::EnchantedChance { .. } => ctx.require(LootContextParams::AttackingEntity),
            Kind::Shared(condition) => {
                use LootContextParams::*;
                match condition {
                    LootItemCondition::KilledByPlayer => ctx.require(LastDamagePlayer),
                    LootItemCondition::SurvivesExplosion => ctx.require(ExplosionRadius),
                    LootItemCondition::MatchBlock(block) => {
                        ctx.require(BlockState);
                        if block.will_match_block_entity() {
                            ctx.require(BlockEntity);
                        }
                    }
                    LootItemCondition::MatchTool(_) | LootItemCondition::TableBonus { .. } => {
                        ctx.require(Tool)
                    }
                    LootItemCondition::LocationCheck { .. } => ctx.require(Origin),
                    LootItemCondition::EntityScores { target, .. } => {
                        ctx.require(LootContextArg::Entity(*target).parameter())
                    }
                    _ => {}
                }
                validate_numbers(condition, ctx);
            }
        }
    }
}

#[test]
fn predicate_codec_loads_arrays_and_legacy_condition_names() -> io::Result<()> {
    let condition = Condition::from_json(
        &json!([
            {"condition":"minecraft:reference","name":"example:condition"},
            {"type":"minecraft:value_check","value":4,"test":{"min":3}},
            {"type":"minecraft:inverted","term":{"type":"minecraft:random_chance","chance":0}},
        ]),
        &NbtValues,
    )?;
    let Kind::Composite(composite) = condition.kind else {
        panic!("expected all_of");
    };
    let RegistrySet::Direct(terms) = composite.terms else {
        panic!("expected inline terms");
    };
    assert!(composite.all);
    assert!(matches!(&terms[0].kind, Kind::Reference(id) if id == "example:condition"));
    assert!(matches!(
        terms[1].kind,
        Kind::Shared(LootItemCondition::IntValue(_, _))
    ));
    assert!(matches!(terms[2].kind, Kind::Inverted(_)));
    Ok(())
}

fn validate_numbers(condition: &LootItemCondition, ctx: &mut ValidationContext<'_>) {
    fn number<P: crate::loot_providers::NumberProvider>(
        number: &LootNumber<P::Output>,
        ctx: &mut ValidationContext<'_>,
    ) {
        if let LootNumber::Provider(value) = number {
            match Holder::<P>::from_json(value, &NbtValues) {
                Ok(provider) => ctx.provider(&provider),
                Err(error) => ctx.report(error),
            }
        }
    }
    fn range<P: crate::loot_providers::NumberProvider>(
        range: &LootRange<P::Output>,
        ctx: &mut ValidationContext<'_>,
    ) {
        match range {
            LootRange::Point(v) => number::<P>(v, ctx),
            LootRange::Line { min, max } => {
                ctx.field("min", |ctx| min.as_ref().map(|min| number::<P>(min, ctx)));
                ctx.field("max", |ctx| max.as_ref().map(|max| number::<P>(max, ctx)));
            }
        }
    }
    use crate::loot_providers::{ContextFloatProvider as Float, ContextIntProvider as Int};
    match condition {
        LootItemCondition::RandomChance(chance) => {
            ctx.field("chance", |ctx| number::<Float>(chance, ctx))
        }
        LootItemCondition::Time { test, .. } => ctx.field("value", |ctx| range::<Int>(test, ctx)),
        LootItemCondition::IntValue(value, test) => {
            ctx.field("value", |ctx| number::<Int>(value, ctx));
            ctx.field("test", |ctx| range::<Int>(test, ctx));
        }
        LootItemCondition::FloatValue(value, test) => {
            ctx.field("value", |ctx| number::<Float>(value, ctx));
            ctx.field("test", |ctx| range::<Float>(test, ctx));
        }
        LootItemCondition::EntityScores { scores, .. } => {
            for (name, score) in scores {
                ctx.field(name, |ctx| range::<Int>(score, ctx));
            }
        }
        _ => {}
    }
}

pub struct LootPredicates;

impl LootPredicates {
    pub const TOOL_CAN_SILK_TOUCH: &str = "minecraft:tool/can_silk_touch";
    pub const TOOL_CAN_SHEAR: &str = "minecraft:tool/can_shear";
    pub const FAST_FURNACE: &str = "minecraft:block/fast_cooking";

    pub fn bootstrap(registry: &mut super::LootRegistry) -> io::Result<()> {
        for (key, value) in [
            (
                Self::TOOL_CAN_SILK_TOUCH,
                json!({"type":"minecraft:match_tool","predicate":{"predicates":{"minecraft:enchantments":[{"enchantments":"minecraft:silk_touch","levels":{"min":1}}]}}}),
            ),
            (
                Self::TOOL_CAN_SHEAR,
                json!({"type":"minecraft:match_tool","predicate":{"items":"minecraft:shears"}}),
            ),
            (
                Self::FAST_FURNACE,
                json!({"type":"minecraft:match_block","blocks":["minecraft:smoker","minecraft:blast_furnace"]}),
            ),
        ] {
            registry
                .predicates
                .insert(key.to_owned(), Condition::from_json(&value, &NbtValues)?);
        }
        Ok(())
    }
}

pub(super) fn validate_provider_condition(
    condition: &ProviderCondition,
    allowed: Option<&[&str]>,
) -> io::Result<()> {
    let Some(allowed) = allowed else {
        return Ok(());
    };
    let condition = Condition::from_json(condition.to_json(), &NbtValues)?;
    fn check(condition: &Condition, allowed: &[&str]) -> io::Result<()> {
        use LootContextParams::*;
        let keys: &[LootContextParams] = match &condition.kind {
            Kind::Inverted(term) => return check(term, allowed),
            Kind::Composite(composite) => {
                if let RegistrySet::Direct(terms) = &composite.terms {
                    for term in terms {
                        check(term, allowed)?;
                    }
                }
                return Ok(());
            }
            Kind::EntityProperties((target, _)) => {
                &[LootContextArg::Entity(*target).parameter(), Origin]
            }
            Kind::Damage(_) => &[DamageSource, Origin],
            Kind::EnchantmentActive(_) => &[EnchantmentActive],
            Kind::EnchantedChance { .. } => &[AttackingEntity],
            Kind::Shared(LootItemCondition::KilledByPlayer) => &[LastDamagePlayer],
            Kind::Shared(LootItemCondition::SurvivesExplosion) => &[ExplosionRadius],
            Kind::Shared(LootItemCondition::MatchBlock(block))
                if block.will_match_block_entity() =>
            {
                &[BlockState, BlockEntity]
            }
            Kind::Shared(LootItemCondition::MatchBlock(_)) => &[BlockState],
            Kind::Shared(
                LootItemCondition::MatchTool(_) | LootItemCondition::TableBonus { .. },
            ) => &[Tool],
            Kind::Shared(LootItemCondition::LocationCheck { .. }) => &[Origin],
            Kind::Shared(LootItemCondition::EntityScores { target, .. }) => {
                &[LootContextArg::Entity(*target).parameter()]
            }
            _ => &[],
        };
        for key in keys {
            if !key
                .id()
                .strip_prefix("minecraft:")
                .is_some_and(|name| allowed.contains(&name))
            {
                return Err(invalid(format!(
                    "missing loot context parameter {}",
                    key.id()
                )));
            }
        }
        Ok(())
    }
    check(&condition, allowed)
}
