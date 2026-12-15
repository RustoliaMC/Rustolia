use super::super::{
    FloatProvider, IntLimit, IntProvider,
    codec::{Fields, RegistrySet, decode, holder, id, invalid, list, string},
    params::{LootContextArg, LootContextParams, LootParam},
    predicates::killer_enchantment,
    table::{LootStack, Session, tag_int},
    validation::{Validatable, ValidationContext},
};
use crate::{
    components::ComponentValueCodec,
    nbt::{Compound, Tag},
    random::RandomSource,
    triggers::loot::EntityTarget,
};
use serde_json::Value;
use std::{collections::HashSet, io};

const ENCHANTMENT: &str = "minecraft:enchantment";
const POTION: &str = "minecraft:potion";
const DYE: &str = "minecraft:dyed_color";

#[derive(Clone, Debug)]
pub(super) enum ItemFunction {
    DiscardItem,
    SetItemFunction(String),
    SetCount(IntProvider, bool),
    LimitCount(IntLimit),
    SetItemDamageFunction(FloatProvider, bool),
    SetOminousBottleAmplifierFunction(IntProvider),
    EnchantWithLevelsFunction {
        levels: IntProvider,
        options: Option<RegistrySet<String>>,
        additional_cost: bool,
    },
    EnchantRandomly {
        options: Option<RegistrySet<String>>,
        compatible: bool,
        additional_cost: bool,
    },
    SetEnchantmentsFunction(Vec<(String, IntProvider)>, bool),
    EnchantedCountIncreaseFunction {
        enchantment: String,
        count: FloatProvider,
        limit: i32,
    },
    FillPlayerHead(EntityTarget),
    SetInstrumentFunction(RegistrySet<String>),
    SetPotionFunction(String),
    SetRandomPotionFunction(Option<RegistrySet<String>>),
    SetRandomDyesFunction(IntProvider),
    SetStewEffectFunction(Vec<(String, IntProvider)>),
    SmeltItemFunction(bool),
    ApplyBonus {
        enchantment: String,
        formula: BonusFormula,
    },
    ExplosionDecay,
    ExplorationMap(Value),
}

#[derive(Clone, Debug)]
pub(super) enum BonusFormula {
    Binomial { extra: i32, probability: f32 },
    Ore,
    Uniform { multiplier: i32 },
}

impl ItemFunction {
    pub fn decode(
        name: &str,
        value: &Value,
        fields: &Fields<'_>,
        codecs: &impl ComponentValueCodec,
    ) -> io::Result<Self> {
        let int = |key| IntProvider::from_json(fields.required(key)?, codecs);
        let float = |key| FloatProvider::from_json(fields.required(key)?, codecs);
        let options = |registry| fields.optional("options", |v| Self::set(v, registry, codecs));
        Ok(match name {
            "discard" => Self::DiscardItem,
            "set_item" => {
                Self::SetItemFunction(holder(fields.required("item")?, "minecraft:item", codecs)?)
            }
            "set_count" => Self::SetCount(int("count")?, fields.default("add", false)?),
            "limit_count" => {
                Self::LimitCount(IntLimit::from_json(fields.required("limit")?, codecs)?)
            }
            "set_damage" => {
                Self::SetItemDamageFunction(float("damage")?, fields.default("add", false)?)
            }
            "set_ominous_bottle_amplifier" => {
                Self::SetOminousBottleAmplifierFunction(int("amplifier")?)
            }
            "enchant_with_levels" => Self::EnchantWithLevelsFunction {
                levels: int("levels")?,
                options: options(ENCHANTMENT)?,
                additional_cost: fields.default("include_additional_cost_component", false)?,
            },
            "enchant_randomly" => Self::EnchantRandomly {
                options: options(ENCHANTMENT)?,
                compatible: fields.default("only_compatible", true)?,
                additional_cost: fields.default("include_additional_cost_component", false)?,
            },
            "set_enchantments" => {
                let enchantments = fields
                    .optional("enchantments", |v| {
                        Fields::new(v)?
                            .0
                            .iter()
                            .map(|(key, count)| {
                                let key = id(key)?;
                                codecs.validate_holder(ENCHANTMENT, &key, false)?;
                                Ok((key, IntProvider::from_json(count, codecs)?))
                            })
                            .collect::<io::Result<Vec<_>>>()
                    })?
                    .unwrap_or_default();
                Self::SetEnchantmentsFunction(enchantments, fields.default("add", false)?)
            }
            "enchanted_count_increase" => Self::EnchantedCountIncreaseFunction {
                enchantment: holder(fields.required("enchantment")?, ENCHANTMENT, codecs)?,
                count: float("count")?,
                limit: fields.default("limit", 0)?,
            },
            "fill_player_head" => {
                Self::FillPlayerHead(LootContextArg::entity(string(fields.required("entity")?)?)?)
            }
            "set_instrument" => Self::SetInstrumentFunction(Self::set(
                fields.required("options")?,
                "minecraft:instrument",
                codecs,
            )?),
            "set_potion" => {
                Self::SetPotionFunction(holder(fields.required("id")?, POTION, codecs)?)
            }
            "set_random_potion" => Self::SetRandomPotionFunction(options(POTION)?),
            "set_random_dyes" => Self::SetRandomDyesFunction(int("number_of_dyes")?),
            "set_stew_effect" => {
                let effects = fields
                    .optional("effects", |v| {
                        list(v, |v| {
                            let fields = Fields::new(v)?;
                            Ok((
                                holder(fields.required("type")?, "minecraft:mob_effect", codecs)?,
                                IntProvider::from_json(fields.required("duration")?, codecs)?,
                            ))
                        })
                    })?
                    .unwrap_or_default();
                let mut unique = HashSet::new();
                if effects.iter().any(|(effect, _)| !unique.insert(effect)) {
                    return Err(invalid("duplicate stew effect"));
                }
                Self::SetStewEffectFunction(effects)
            }
            "furnace_smelt" => Self::SmeltItemFunction(fields.default("use_input_count", true)?),
            "explosion_decay" => Self::ExplosionDecay,
            "apply_bonus" => {
                let enchantment = holder(fields.required("enchantment")?, ENCHANTMENT, codecs)?;
                let kind = id(string(fields.required("formula")?)?)?;
                let formula = match kind.as_str() {
                    "minecraft:ore_drops" => BonusFormula::Ore,
                    "minecraft:uniform_bonus_count" => BonusFormula::Uniform {
                        multiplier: decode(
                            Fields::new(fields.required("parameters")?)?
                                .required("bonusMultiplier")?,
                        )?,
                    },
                    "minecraft:binomial_with_bonus_count" => {
                        let p = Fields::new(fields.required("parameters")?)?;
                        BonusFormula::Binomial {
                            extra: decode(p.required("extra")?)?,
                            probability: decode(p.required("probability")?)?,
                        }
                    }
                    _ => return Err(invalid(format!("unknown bonus formula {kind}"))),
                };
                Self::ApplyBonus {
                    enchantment,
                    formula,
                }
            }
            "exploration_map" => {
                Self::set(
                    fields.required("destination")?,
                    "minecraft:structure",
                    codecs,
                )?;
                fields.optional("decoration", |v| {
                    holder(v, "minecraft:map_decoration_type", codecs)
                })?;
                fields.optional("zoom", decode::<i8>)?;
                fields.optional("search_radius", decode::<i32>)?;
                fields.optional("skip_existing_chunks", decode::<bool>)?;
                Self::ExplorationMap(value.clone())
            }
            _ => return Err(invalid(format!("unknown item function {name}"))),
        })
    }

    fn set(
        value: &Value,
        registry: &str,
        codecs: &impl ComponentValueCodec,
    ) -> io::Result<RegistrySet<String>> {
        RegistrySet::from_json(value, registry, codecs, |v| holder(v, registry, codecs))
    }

    pub fn apply<R: RandomSource>(
        &self,
        stack: &mut LootStack,
        state: &mut Session<'_, '_, R>,
    ) -> io::Result<()> {
        let params = state.params();
        let world = params.world;
        let registry = params.registry;
        let additional_cost_allowed = params
            .get(LootContextParams::AdditionalCostComponentAllowed)
            .is_some();
        match self {
            Self::DiscardItem => *stack = LootStack::new("minecraft:air", 0),
            Self::SetItemFunction(item) => {
                if !stack.is_empty() {
                    stack.id.clone_from(item);
                } else {
                    *stack = LootStack::new("minecraft:air", 0);
                }
            }
            Self::SetCount(count, add) => {
                let base = if *add { stack.count } else { 0 };
                stack.count = base.wrapping_add(state.int(count)?);
            }
            Self::LimitCount(limit) => {
                stack.count = limit.clamp(stack.count, &mut state.evaluation)?
            }
            Self::SetItemDamageFunction(damage, add) => {
                let prototype = world.item_components(&stack.id);
                let max = tag_int(stack.component(&prototype, "minecraft:max_damage"))
                    .unwrap_or_default();
                let current = tag_int(stack.component(&prototype, "minecraft:damage"));
                if max > 0
                    && current.is_some()
                    && stack
                        .component(&prototype, "minecraft:unbreakable")
                        .is_none()
                {
                    let base = if *add {
                        1.0 - current.unwrap_or_default().clamp(0, max) as f32 / max as f32
                    } else {
                        0.0
                    };
                    let damage = 1.0 - (state.float(damage)? + base).clamp(0.0, 1.0);
                    stack.components.set(
                        "minecraft:damage",
                        Tag::Int((damage * max as f32).floor() as i32),
                    );
                }
            }
            Self::SetOminousBottleAmplifierFunction(provider) => {
                stack.components.set(
                    "minecraft:ominous_bottle_amplifier",
                    Tag::Int(state.int(provider)?.clamp(0, 4)),
                );
            }
            Self::EnchantWithLevelsFunction {
                levels,
                options,
                additional_cost,
            } => {
                let levels = state.int(levels)?;
                crate::loot_tables::enchanting::enchant_with_levels(
                    stack,
                    levels,
                    options.as_ref(),
                    params,
                    state.evaluation.random,
                )?;
                if *additional_cost && additional_cost_allowed && !stack.is_empty() && levels > 0 {
                    stack
                        .components
                        .set("minecraft:additional_trade_cost", Tag::Int(levels));
                }
            }
            Self::EnchantRandomly {
                options,
                compatible,
                additional_cost,
            } => {
                crate::loot_tables::enchanting::enchant_randomly(
                    stack,
                    options.as_ref(),
                    *compatible,
                    *additional_cost && additional_cost_allowed,
                    params,
                    state.evaluation.random,
                );
            }
            Self::SetEnchantmentsFunction(enchantments, add) => {
                if stack.id == "minecraft:book" {
                    stack.id = "minecraft:enchanted_book".into();
                }
                let prototype = world.item_components(&stack.id);
                let key = if stack.id == "minecraft:enchanted_book" {
                    "minecraft:stored_enchantments"
                } else {
                    "minecraft:enchantments"
                };
                let mut levels = super::components::compound(stack.component(&prototype, key));
                for (id, provider) in enchantments {
                    let base = if *add {
                        tag_int(levels.get(id)).unwrap_or_default()
                    } else {
                        0
                    };
                    let level = base.wrapping_add(state.int(provider)?).clamp(0, 255);
                    if level == 0 {
                        levels.remove(id);
                    } else {
                        levels.insert(id.as_str(), Tag::Int(level));
                    }
                }
                stack.components.set(key, Tag::Compound(levels));
            }
            Self::EnchantedCountIncreaseFunction {
                enchantment,
                count,
                limit,
            } => {
                let level = killer_enchantment(params, enchantment);
                if level != 0 {
                    let addition = level as f32 * state.float(count)?;
                    stack.count = stack
                        .count
                        .wrapping_add((f64::from(addition) + 0.5).floor() as i32);
                    if *limit > 0 {
                        stack.count = stack.count.min(*limit);
                    }
                }
            }
            Self::FillPlayerHead(target) => {
                if stack.id == "minecraft:player_head" {
                    if let Some(profile) = params
                        .entity(*target)
                        .filter(|entity| entity.player().is_some())
                        .and_then(|entity| world.profile(entity))
                    {
                        stack.components.set("minecraft:profile", profile);
                    }
                }
            }
            Self::SetInstrumentFunction(options) => {
                if let Some(instrument) = choose(
                    resolve(options, "minecraft:instrument", registry),
                    state.evaluation.random,
                ) {
                    stack.components.set(
                        "minecraft:instrument",
                        Tag::String(instrument.as_str().into()),
                    );
                }
            }
            Self::SetPotionFunction(potion) => set_potion(stack, potion, params),
            Self::SetRandomPotionFunction(options) => {
                let all = options.as_ref().map_or(registry.potions.as_slice(), |set| {
                    resolve(set, POTION, registry)
                });
                if let Some(potion) = choose(all, state.evaluation.random) {
                    set_potion(stack, potion, params);
                }
            }
            Self::SetRandomDyesFunction(provider) => {
                let count = state.int(provider)?;
                if count > 0 {
                    let prototype = world.item_components(&stack.id);
                    let previous = tag_int(stack.component(&prototype, DYE));
                    let color = mix_dyes(previous, count, state.evaluation.random);
                    stack.count = 1;
                    stack.components.set(DYE, Tag::Int(color));
                }
            }
            Self::SetStewEffectFunction(effects) => {
                if stack.id == "minecraft:suspicious_stew" {
                    if let Some((effect, duration)) = choose(effects, state.evaluation.random) {
                        let mut duration = state.int(duration)?;
                        if !matches!(
                            effect.as_str(),
                            "minecraft:instant_health"
                                | "minecraft:instant_damage"
                                | "minecraft:saturation"
                        ) {
                            duration = duration.wrapping_mul(20);
                        }
                        let key = "minecraft:suspicious_stew_effects";
                        let prototype = world.item_components(&stack.id);
                        let mut effects =
                            super::components::tag_list(stack.component(&prototype, key)).to_vec();
                        let mut entry = Compound::new();
                        entry.insert("id", Tag::String(effect.as_str().into()));
                        entry.insert("duration", Tag::Int(duration));
                        effects.push(Tag::Compound(entry));
                        stack.components.set(key, Tag::List(effects));
                    }
                }
            }
            Self::SmeltItemFunction(use_input_count) => {
                if !stack.is_empty() {
                    if let Some(mut result) = world.smelt(stack).filter(|result| !result.is_empty())
                    {
                        let count = if *use_input_count { stack.count } else { 1 };
                        result.count = count
                            .wrapping_mul(result.count)
                            .min(result.max_stack_size(&world.item_components(&result.id)));
                        *stack = result;
                    }
                }
            }
            Self::ExplosionDecay => {
                if let Some(LootParam::ExplosionRadius(radius)) =
                    params.get(LootContextParams::ExplosionRadius)
                {
                    let probability = 1.0 / radius;
                    stack.count = (0..stack.count)
                        .filter(|_| state.evaluation.random.next_float() <= probability)
                        .count() as i32;
                }
            }
            Self::ApplyBonus {
                enchantment,
                formula,
            } => {
                if let Some(tool) = params.tool() {
                    let level = match tool.components.get("minecraft:enchantments") {
                        Some(Tag::Compound(levels)) => {
                            tag_int(levels.get(enchantment)).unwrap_or_default()
                        }
                        _ => 0,
                    };
                    stack.count = formula.apply(stack.count, level, state.evaluation.random)?;
                }
            }
            Self::ExplorationMap(options) => {
                if stack.id == "minecraft:map" {
                    world.exploration_map(stack, options, params);
                }
            }
        }
        Ok(())
    }
}

fn resolve<'a>(
    set: &'a RegistrySet<String>,
    kind: &str,
    registry: &'a super::super::LootRegistry,
) -> &'a [String] {
    match set {
        RegistrySet::Direct(items) => items,
        RegistrySet::Tag(tag) => registry.tag(kind, tag).unwrap_or_default(),
    }
}

pub(in crate::loot_tables) fn choose<'a, T>(
    items: &'a [T],
    random: &mut impl RandomSource,
) -> Option<&'a T> {
    let bound = i32::try_from(items.len()).ok()?;
    (bound > 0).then(|| &items[random.next_bounded(bound) as usize])
}

fn set_potion(stack: &mut LootStack, potion: &str, params: &super::super::LootParams<'_>) {
    let key = "minecraft:potion_contents";
    let prototype = params.world.item_components(&stack.id);
    let mut contents = super::components::compound(stack.component(&prototype, key));
    contents.insert("potion", Tag::String(potion.into()));
    stack.components.set(key, Tag::Compound(contents));
}

fn mix_dyes(previous: Option<i32>, rolls: i32, random: &mut impl RandomSource) -> i32 {
    const COLORS: [i32; 16] = [
        16383998, 16351261, 13061821, 3847130, 16701501, 8439583, 15961002, 4673362, 10329495,
        1481884, 8991416, 3949738, 8606770, 6192150, 11546150, 1908001,
    ];
    let mut sum = [0i32; 3];
    let mut brightness = 0i32;
    for color in previous
        .into_iter()
        .chain((0..rolls).map(|_| COLORS[random.next_bounded(16) as usize]))
    {
        let channels = [color >> 16 & 255, color >> 8 & 255, color & 255];
        brightness = brightness.wrapping_add(channels[0].max(channels[1]).max(channels[2]));
        for (sum, channel) in sum.iter_mut().zip(channels) {
            *sum = sum.wrapping_add(channel);
        }
    }
    let count = rolls.wrapping_add(i32::from(previous.is_some()));
    let channels = sum.map(|sum| sum / count);
    let max = channels[0].max(channels[1]).max(channels[2]) as f32;
    let target = brightness as f32 / count as f32;
    let [r, g, b] = channels.map(|channel| (channel as f32 * target / max) as i32 & 255);
    r << 16 | g << 8 | b
}

impl BonusFormula {
    fn apply(&self, count: i32, level: i32, random: &mut impl RandomSource) -> io::Result<i32> {
        Ok(match self {
            Self::Binomial { extra, probability } => {
                let successes = (0..level.wrapping_add(*extra))
                    .filter(|_| random.next_float() < *probability)
                    .count() as i32;
                count.wrapping_add(successes)
            }
            Self::Ore if level > 0 => {
                count.wrapping_mul((random.next_bounded(level + 2) - 1).max(0) + 1)
            }
            Self::Ore => count,
            Self::Uniform { multiplier } => {
                let bound = multiplier.wrapping_mul(level).wrapping_add(1);
                if bound <= 0 {
                    return Err(invalid("nonpositive uniform bonus bound"));
                }
                count.wrapping_add(random.next_bounded(bound))
            }
        })
    }
}

impl Validatable for ItemFunction {
    fn validate(&self, ctx: &mut ValidationContext<'_>) {
        use LootContextParams::*;
        match self {
            Self::SetCount(count, _) => ctx.field("count", |ctx| ctx.provider(count)),
            Self::LimitCount(limit) => ctx.field("limit", |ctx| limit.validate(ctx)),
            Self::SetItemDamageFunction(damage, _) => {
                ctx.field("damage", |ctx| ctx.provider(damage))
            }
            Self::SetOminousBottleAmplifierFunction(amplifier) => {
                ctx.field("amplifier", |ctx| ctx.provider(amplifier))
            }
            Self::EnchantWithLevelsFunction {
                levels,
                additional_cost,
                ..
            } => {
                if *additional_cost {
                    ctx.require(AdditionalCostComponentAllowed);
                }
                ctx.field("levels", |ctx| ctx.provider(levels));
            }
            Self::EnchantRandomly {
                additional_cost: true,
                ..
            } => ctx.require(AdditionalCostComponentAllowed),
            Self::SetEnchantmentsFunction(levels, _) => {
                for (key, value) in levels {
                    ctx.field(key, |ctx| ctx.provider(value));
                }
            }
            Self::EnchantedCountIncreaseFunction { count, .. } => {
                ctx.require(AttackingEntity);
                ctx.field("count", |ctx| ctx.provider(count));
            }
            Self::FillPlayerHead(entity) => {
                ctx.require(LootContextArg::Entity(*entity).parameter())
            }
            Self::SetRandomDyesFunction(count) => {
                ctx.field("number_of_dyes", |ctx| ctx.provider(count))
            }
            Self::SetStewEffectFunction(effects) => {
                for (index, (_, duration)) in effects.iter().enumerate() {
                    ctx.field("effects", |ctx| {
                        ctx.field(index, |ctx| {
                            ctx.field("duration", |ctx| ctx.provider(duration))
                        })
                    });
                }
            }
            Self::ApplyBonus { .. } => ctx.require(Tool),
            Self::ExplosionDecay => ctx.require(ExplosionRadius),
            Self::ExplorationMap(_) => ctx.require(Origin),
            _ => {}
        }
    }
}
