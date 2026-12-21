use super::{LevelBasedValue, codec};
use crate::{
    components::ComponentValueCodec,
    predicates::{DamageSourcePredicate, damage::DamageSourceView, entity::EntityView},
    triggers::loot::{
        EntityTarget, LootCondition, LootContext, LootNumber, LootRuntime, LootTerms,
    },
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::io;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnchantmentTarget {
    Attacker,
    DamagingEntity,
    Victim,
}

/// Context extensions used by enchantments over the shared loot predicate view.
pub struct EnchantmentLootContext<'a> {
    pub loot: LootContext<'a>,
    pub runtime: &'a dyn EnchantmentLootRuntime,
    pub level: i32,
    pub damage: Option<DamageSourceView<'a>>,
    pub active: Option<bool>,
}

/// Extra predicate data supplied by the datapack and entity runtime.
pub trait EnchantmentLootRuntime: LootRuntime {
    fn enchantment_requirement(&self, _id: &str) -> Option<&EffectRequirements> {
        None
    }

    fn equipped_enchantment_level(&self, _entity: &dyn EntityView, _id: &str) -> i32 {
        0
    }
}

impl EnchantmentLootContext<'_> {
    pub fn target(&self, target: EnchantmentTarget) -> Option<&dyn EntityView> {
        match target {
            EnchantmentTarget::Victim => self.loot.entity,
            EnchantmentTarget::Attacker => self.damage.as_ref()?.source_entity,
            EnchantmentTarget::DamagingEntity => self.damage.as_ref()?.direct_entity,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum ParameterSet {
    Damage,
    Item,
    Location,
    Entity,
    HitBlock,
}

#[derive(Clone, Debug)]
pub struct EffectRequirements {
    json: Value,
    condition: Condition,
}

#[derive(Clone, Debug)]
enum Condition {
    Loot(Box<LootCondition>),
    Reference(String),
    GroupTag {
        all: bool,
        tag: String,
    },
    Inverted(Box<Self>),
    Group {
        all: bool,
        terms: Vec<Self>,
    },
    Damage(Option<DamageSourcePredicate>),
    Active(bool),
    LevelChance(LevelBasedValue),
    EnchantedChance {
        enchantment: String,
        unenchanted: f32,
        enchanted: LevelBasedValue,
    },
}

impl EffectRequirements {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        Self::decode(value, codecs, None)
    }

    fn decode(
        value: &Value,
        codecs: &impl ComponentValueCodec,
        params: Option<ParameterSet>,
    ) -> io::Result<Self> {
        Ok(Self {
            condition: Condition::decode(value, codecs, params)?,
            json: value.clone(),
        })
    }

    pub fn to_json(&self) -> &Value {
        &self.json
    }

    pub fn matches(&self, context: &EnchantmentLootContext<'_>) -> bool {
        self.condition.matches(context, &mut Vec::new())
    }
}

impl Condition {
    fn decode(
        value: &Value,
        codecs: &impl ComponentValueCodec,
        params: Option<ParameterSet>,
    ) -> io::Result<Self> {
        if let Some(terms) = value.as_array() {
            return Ok(Self::Group {
                all: true,
                terms: terms
                    .iter()
                    .map(|term| Self::decode(term, codecs, params))
                    .collect::<io::Result<_>>()?,
            });
        }
        if value.is_string() {
            let id = codec::id(value)?;
            codecs.validate_holder("minecraft:predicate", &id, false)?;
            return Ok(Self::Reference(id));
        }
        let id = codec::kind(value)?;
        let require = |allowed: fn(ParameterSet) -> bool| -> io::Result<()> {
            if params.is_some_and(|params| !allowed(params)) {
                return Err(codec::invalid(format!(
                    "{id} uses unavailable enchantment context parameters"
                )));
            }
            Ok(())
        };
        let nested = |name| codec::required(value, name);
        Ok(match id.as_str() {
            "minecraft:reference" => {
                let id = codec::id(nested("name")?)?;
                codecs.validate_holder("minecraft:predicate", &id, false)?;
                Self::Reference(id)
            }
            "minecraft:inverted" => {
                Self::Inverted(Box::new(Self::decode(nested("term")?, codecs, params)?))
            }
            "minecraft:all_of" | "minecraft:any_of" => {
                let all = id == "minecraft:all_of";
                let terms = nested("terms")?;
                if let Some(tag) = terms.as_str().and_then(|id| id.strip_prefix('#')) {
                    let tag = codec::identifier(tag)?;
                    codecs.validate_holder("minecraft:predicate", &tag, true)?;
                    Self::GroupTag { all, tag }
                } else if let Some(terms) = terms.as_array() {
                    if let Some(first) = terms.first()
                        && terms
                            .iter()
                            .any(|term| term.is_string() != first.is_string())
                    {
                        return Err(codec::invalid(
                            "mixed inline and referenced loot conditions",
                        ));
                    }
                    Self::Group {
                        all,
                        terms: terms
                            .iter()
                            .map(|term| Self::decode(term, codecs, params))
                            .collect::<io::Result<_>>()?,
                    }
                } else {
                    Self::Group {
                        all,
                        terms: vec![Self::decode(terms, codecs, params)?],
                    }
                }
            }
            "minecraft:damage_source_properties" => {
                require(|p| matches!(p, ParameterSet::Damage))?;
                Self::Damage(
                    value
                        .get("predicate")
                        .map(|v| DamageSourcePredicate::from_json(v, codecs))
                        .transpose()?,
                )
            }
            "minecraft:enchantment_active_check" => {
                require(|p| matches!(p, ParameterSet::Location))?;
                Self::Active(codec::decode(nested("active")?)?)
            }
            "minecraft:random_chance"
                if nested("chance")?.is_object()
                    && codec::kind(nested("chance")?)? == "minecraft:enchantment_level" =>
            {
                Self::LevelChance(LevelBasedValue::from_json(codec::required(
                    nested("chance")?,
                    "amount",
                )?)?)
            }
            "minecraft:random_chance_with_enchanted_bonus" => {
                require(|p| matches!(p, ParameterSet::Damage))?;
                let enchantment = codec::id(nested("enchantment")?)?;
                codecs.validate_holder(crate::enchantments::REGISTRY, &enchantment, false)?;
                let unenchanted = codec::decode(nested("unenchanted_chance")?)?;
                if !(0.0..=1.0).contains(&unenchanted) {
                    return Err(codec::invalid("unenchanted chance must be between 0 and 1"));
                }
                Self::EnchantedChance {
                    enchantment,
                    unenchanted,
                    enchanted: LevelBasedValue::from_json(nested("enchanted_chance")?)?,
                }
            }
            _ => {
                match id.as_str() {
                    "minecraft:match_tool" | "minecraft:table_bonus" => {
                        require(|p| matches!(p, ParameterSet::Item))?
                    }
                    "minecraft:match_block" => require(|p| matches!(p, ParameterSet::HitBlock))?,
                    "minecraft:location_check" => require(|p| !matches!(p, ParameterSet::Item))?,
                    "minecraft:entity_properties" | "minecraft:entity_scores" => {
                        match nested("entity")?.as_str() {
                            Some("this") => require(|p| !matches!(p, ParameterSet::Item))?,
                            Some("attacker" | "direct_attacker") => {
                                require(|p| matches!(p, ParameterSet::Damage))?
                            }
                            _ => require(|_| false)?,
                        }
                    }
                    "minecraft:killed_by_player" | "minecraft:survives_explosion" => {
                        require(|_| false)?
                    }
                    _ => {}
                }
                Self::Loot(Box::new(LootCondition::from_json(value, codecs)?))
            }
        })
    }

    fn matches<'a>(
        &'a self,
        context: &'a EnchantmentLootContext<'_>,
        active: &mut Vec<&'a str>,
    ) -> bool {
        match self {
            Self::Loot(loot) => matches_loot(loot, context, active),
            Self::Reference(id) => matches_reference(id, context, active),
            Self::GroupTag { all, tag } => context.runtime.condition_tag(tag).is_some_and(|ids| {
                combine(
                    *all,
                    ids.iter().map(|id| matches_reference(id, context, active)),
                )
            }),
            Self::Inverted(term) => !term.matches(context, active),
            Self::Group { all: true, terms } => {
                terms.iter().all(|term| term.matches(context, active))
            }
            Self::Group { all: false, terms } => {
                terms.iter().any(|term| term.matches(context, active))
            }
            Self::Damage(predicate) => {
                context.loot.context.origin.is_some()
                    && context.damage.as_ref().is_some_and(|source| {
                        predicate
                            .as_ref()
                            .is_none_or(|p| p.matches(&context.loot.context, source))
                    })
            }
            Self::Active(expected) => context.active == Some(*expected),
            Self::LevelChance(chance) => {
                context.runtime.next_float() < chance.calculate(context.level)
            }
            Self::EnchantedChance {
                enchantment,
                unenchanted,
                enchanted,
            } => {
                let level = context
                    .target(EnchantmentTarget::Attacker)
                    .map_or(0, |attacker| {
                        context
                            .runtime
                            .equipped_enchantment_level(attacker, enchantment)
                    });
                let chance = if level > 0 {
                    enchanted.calculate(level)
                } else {
                    *unenchanted
                };
                context.runtime.next_float() < chance
            }
        }
    }
}

fn combine(all: bool, mut terms: impl Iterator<Item = bool>) -> bool {
    if all {
        terms.all(|matched| matched)
    } else {
        terms.any(|matched| matched)
    }
}

fn matches_reference<'a>(
    id: &'a str,
    context: &'a EnchantmentLootContext<'_>,
    active: &mut Vec<&'a str>,
) -> bool {
    if active.len() >= 128 || active.contains(&id) {
        return false;
    }
    active.push(id);
    let matched = if let Some(requirements) = context.runtime.enchantment_requirement(id) {
        requirements.condition.matches(context, active)
    } else {
        context
            .runtime
            .condition(id)
            .is_some_and(|loot| matches_loot(loot, context, active))
    };
    active.pop();
    matched
}

fn matches_loot<'a>(
    loot: &'a LootCondition,
    context: &'a EnchantmentLootContext<'_>,
    active: &mut Vec<&'a str>,
) -> bool {
    match loot {
        LootCondition::Reference(id) => matches_reference(id, context, active),
        LootCondition::Inverted(term) => !matches_loot(term, context, active),
        LootCondition::AllOf(terms) | LootCondition::AnyOf(terms) => {
            let all = matches!(loot, LootCondition::AllOf(_));
            match terms {
                LootTerms::Direct(terms) => combine(
                    all,
                    terms.iter().map(|term| matches_loot(term, context, active)),
                ),
                LootTerms::Tag(tag) => context.runtime.condition_tag(tag).is_some_and(|ids| {
                    combine(
                        all,
                        ids.iter().map(|id| matches_reference(id, context, active)),
                    )
                }),
            }
        }
        LootCondition::EntityProperties(target, predicate) => {
            let entity = match target {
                EntityTarget::This => context.loot.entity,
                EntityTarget::Attacker => context
                    .damage
                    .as_ref()
                    .and_then(|source| source.source_entity),
                EntityTarget::DirectAttacker => context
                    .damage
                    .as_ref()
                    .and_then(|source| source.direct_entity),
                _ => None,
            };
            predicate
                .as_ref()
                .is_none_or(|p| p.matches(&context.loot.context, entity))
        }
        LootCondition::RandomChance(LootNumber::Provider(value))
            if codec::kind(value).is_ok_and(|id| id == "minecraft:enchantment_level") =>
        {
            value
                .get("amount")
                .and_then(|amount| LevelBasedValue::from_json(amount).ok())
                .is_some_and(|amount| {
                    context.runtime.next_float() < amount.calculate(context.level)
                })
        }
        _ => loot.matches(&context.loot, context.runtime),
    }
}

#[derive(Clone, Debug)]
pub struct ConditionalEffect<T> {
    pub effect: T,
    pub requirements: Option<EffectRequirements>,
}

impl<T: DeserializeOwned + Serialize> ConditionalEffect<T> {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        Self::decode(value, codecs, None)
    }

    pub(super) fn decode(
        value: &Value,
        codecs: &impl ComponentValueCodec,
        parameters: Option<ParameterSet>,
    ) -> io::Result<Self> {
        Ok(Self {
            effect: codec::decode(codec::required(value, "effect")?)?,
            requirements: value
                .get("requirements")
                .map(|v| EffectRequirements::decode(v, codecs, parameters))
                .transpose()?,
        })
    }

    pub fn to_json(&self) -> Value {
        let mut value = json!({"effect": self.effect});
        if let Some(requirements) = &self.requirements {
            value["requirements"] = requirements.to_json().clone();
        }
        value
    }

    pub fn matches(&self, context: &EnchantmentLootContext<'_>) -> bool {
        self.requirements
            .as_ref()
            .is_none_or(|requirements| requirements.matches(context))
    }
}

#[derive(Clone, Debug)]
pub struct TargetedConditionalEffect<T> {
    pub enchanted: EnchantmentTarget,
    pub affected: EnchantmentTarget,
    pub conditional: ConditionalEffect<T>,
}

impl<T: DeserializeOwned + Serialize> TargetedConditionalEffect<T> {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        Self::decode(value, codecs, false)
    }

    pub fn equipment_drops_from_json(
        value: &Value,
        codecs: &impl ComponentValueCodec,
    ) -> io::Result<Self> {
        Self::decode(value, codecs, true)
    }

    fn decode(
        value: &Value,
        codecs: &impl ComponentValueCodec,
        equipment_drops: bool,
    ) -> io::Result<Self> {
        let enchanted = codec::decode(codec::required(value, "enchanted")?)?;
        let affected = if equipment_drops {
            if enchanted == EnchantmentTarget::DamagingEntity {
                return Err(codec::invalid(
                    "equipment drops require an attacker or victim",
                ));
            }
            EnchantmentTarget::Victim
        } else {
            codec::decode(codec::required(value, "affected")?)?
        };
        Ok(Self {
            enchanted,
            affected,
            conditional: ConditionalEffect::decode(value, codecs, Some(ParameterSet::Damage))?,
        })
    }

    pub fn matches(&self, context: &EnchantmentLootContext<'_>) -> bool {
        self.conditional.matches(context)
    }

    pub fn to_json(&self) -> Value {
        let mut value = self.equipment_drops_to_json();
        value["affected"] = json!(self.affected);
        value
    }

    pub fn equipment_drops_to_json(&self) -> Value {
        let mut value = self.conditional.to_json();
        value["enchanted"] = json!(self.enchanted);
        value
    }
}
