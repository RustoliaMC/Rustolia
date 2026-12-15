//! Loot function holders, conditionals, and the vanilla function dispatch.

mod components;
mod copy;
mod items;
mod list_operation;

pub(super) use items::choose;
pub use list_operation::{ListOperation, StandAlone};

use super::{
    codec::{Fields, RegistrySet, holder, invalid},
    predicates::Condition,
    table::{LootStack, Session},
    validation::{Validatable, ValidationContext},
};
use crate::{components::ComponentValueCodec, predicates::ItemPredicate, random::RandomSource};
use serde_json::{Value, json};
use std::io;

#[derive(Clone, Debug)]
pub struct LootItemFunction {
    inner: LootItemConditionalFunction,
    definition: Value,
}

#[derive(Clone, Debug)]
pub struct LootItemConditionalFunction {
    condition: Option<Condition>,
    kind: Function,
}

#[derive(Clone, Debug)]
enum Function {
    Reference(String),
    Sequence(SequenceFunction),
    Filtered(Box<FilteredFunction>),
    Item(items::ItemFunction),
    Component(components::ComponentFunction),
    Copy(copy::CopyFunction),
}

#[derive(Clone, Debug)]
pub struct SequenceFunction(RegistrySet<LootItemFunction>);

#[derive(Clone, Debug)]
pub struct FilteredFunction {
    predicate: ItemPredicate,
    on_pass: Option<LootItemFunction>,
    on_fail: Option<LootItemFunction>,
}

pub trait FunctionUserBuilder: Sized {
    fn apply(self, modifier: LootItemFunction) -> Self;
}

pub struct LootItemFunctions;

const MODIFIER: &str = "minecraft:item_modifier";

impl LootItemFunctions {
    pub const IDS: &[&str] = &[
        "set_count",
        "set_item",
        "enchant_with_levels",
        "enchant_randomly",
        "set_enchantments",
        "set_custom_data",
        "set_components",
        "furnace_smelt",
        "enchanted_count_increase",
        "set_damage",
        "set_attributes",
        "set_name",
        "exploration_map",
        "set_stew_effect",
        "copy_name",
        "set_contents",
        "modify_contents",
        "filtered",
        "limit_count",
        "apply_bonus",
        "set_loot_table",
        "explosion_decay",
        "set_lore",
        "fill_player_head",
        "copy_custom_data",
        "copy_state",
        "set_banner_pattern",
        "set_potion",
        "set_random_dyes",
        "set_random_potion",
        "set_instrument",
        "sequence",
        "copy_components",
        "set_fireworks",
        "set_firework_explosion",
        "set_book_cover",
        "set_written_book_pages",
        "set_writable_book_pages",
        "toggle_tooltips",
        "set_ominous_bottle_amplifier",
        "set_custom_model_data",
        "discard",
    ];
}

impl LootItemFunction {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let (kind, condition) = if value.is_array()
            || value.as_str().is_some_and(|v| v.starts_with('#'))
        {
            (
                Function::Sequence(SequenceFunction(Self::terms(value, codecs)?)),
                None,
            )
        } else if value.is_string() {
            (Function::Reference(holder(value, MODIFIER, codecs)?), None)
        } else {
            let fields = Fields::new(value)?;
            let id = fields.kind()?;
            let name = id
                .strip_prefix("minecraft:")
                .filter(|name| LootItemFunctions::IDS.contains(name))
                .ok_or_else(|| invalid(format!("unknown loot function {id}")))?;
            let kind = match name {
                "sequence" => Function::Sequence(SequenceFunction(Self::terms(
                    fields.required("functions")?,
                    codecs,
                )?)),
                "filtered" => Function::Filtered(Box::new(FilteredFunction {
                    predicate: ItemPredicate::from_json(fields.required("item_filter")?, codecs)?,
                    on_pass: fields.optional("on_pass", |v| Self::from_json(v, codecs))?,
                    on_fail: fields.optional("on_fail", |v| Self::from_json(v, codecs))?,
                })),
                "copy_state" | "copy_components" | "copy_custom_data" | "copy_name" => {
                    Function::Copy(copy::CopyFunction::decode(name, &fields, codecs)?)
                }
                "set_components"
                | "set_attributes"
                | "set_banner_pattern"
                | "set_book_cover"
                | "set_custom_data"
                | "set_custom_model_data"
                | "set_firework_explosion"
                | "set_fireworks"
                | "set_lore"
                | "set_writable_book_pages"
                | "set_written_book_pages"
                | "toggle_tooltips"
                | "set_loot_table"
                | "set_contents"
                | "modify_contents"
                | "set_name" => Function::Component(components::ComponentFunction::decode(
                    name, value, &fields, codecs,
                )?),
                _ => Function::Item(items::ItemFunction::decode(name, value, &fields, codecs)?),
            };
            (
                kind,
                fields.optional("condition", |v| Condition::from_json(v, codecs))?,
            )
        };
        Ok(Self {
            inner: LootItemConditionalFunction { condition, kind },
            definition: value.clone(),
        })
    }

    fn terms(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<RegistrySet<Self>> {
        RegistrySet::from_json(value, MODIFIER, codecs, |value| {
            if value.is_array() || value.as_str().is_some_and(|v| v.starts_with('#')) {
                return Err(invalid("expected a typed loot modifier"));
            }
            Self::from_json(value, codecs)
        })
    }

    pub(super) fn sequence(first: Self, second: Self) -> Self {
        let definition =
            json!({"type":"minecraft:sequence","functions":[first.to_json(),second.to_json()]});
        Self {
            definition,
            inner: LootItemConditionalFunction {
                condition: None,
                kind: Function::Sequence(SequenceFunction(RegistrySet::Direct(vec![
                    first, second,
                ]))),
            },
        }
    }

    pub fn to_json(&self) -> &Value {
        &self.definition
    }

    pub fn apply<R: RandomSource>(
        &self,
        stack: LootStack,
        params: &super::LootParams<'_>,
        random: &mut R,
    ) -> io::Result<LootStack> {
        self.apply_in(stack, &mut Session::new(params, random))
    }

    pub(super) fn apply_in<R: RandomSource>(
        &self,
        mut stack: LootStack,
        state: &mut Session<'_, '_, R>,
    ) -> io::Result<LootStack> {
        if !state.test(self.inner.condition.as_ref()) {
            return Ok(stack);
        }
        match &self.inner.kind {
            Function::Reference(id) => return Self::reference(id, stack, state),
            Function::Sequence(SequenceFunction(set)) => match set {
                RegistrySet::Direct(parts) => {
                    for part in parts {
                        stack = part.apply_in(stack, state)?;
                    }
                }
                RegistrySet::Tag(tag) => {
                    let registry = state.params().registry;
                    for id in registry.tag(MODIFIER, tag).unwrap_or_default() {
                        stack = Self::reference(id, stack, state)?;
                    }
                }
            },
            Function::Filtered(filter) => {
                let params = state.params();
                let components =
                    stack.effective_components(params.world.item_components(&stack.id));
                let context = params.world.entity_context(params.origin());
                let modifier = if stack
                    .view(&components)
                    .matches(&filter.predicate, context.components)
                {
                    &filter.on_pass
                } else {
                    &filter.on_fail
                };
                return state.modify(modifier.as_ref(), stack);
            }
            Function::Item(function) => function.apply(&mut stack, state)?,
            Function::Component(function) => function.apply(&mut stack, state)?,
            Function::Copy(function) => function.apply(&mut stack, state)?,
        }
        Ok(stack)
    }

    fn reference<R: RandomSource>(
        id: &str,
        stack: LootStack,
        state: &mut Session<'_, '_, R>,
    ) -> io::Result<LootStack> {
        let Some(modifier) = state.params().registry.modifiers.get(id) else {
            return Ok(stack);
        };
        if !state.active_modifiers.insert(id.to_owned()) {
            return Ok(stack);
        }
        let result = modifier.apply_in(stack, state);
        state.active_modifiers.remove(id);
        result
    }
}

impl Validatable for LootItemFunction {
    fn validate(&self, ctx: &mut ValidationContext<'_>) {
        ctx.field("condition", |ctx| {
            self.inner.condition.as_ref().map(|v| v.validate(ctx))
        });
        match &self.inner.kind {
            Function::Reference(id) => ctx.modifier(id),
            Function::Sequence(SequenceFunction(set)) => ctx.field("functions", |ctx| match set {
                RegistrySet::Direct(parts) => ctx.list(parts),
                RegistrySet::Tag(tag) => ctx.tag(MODIFIER, tag, |ctx, id| ctx.modifier(id)),
            }),
            Function::Filtered(filter) => {
                ctx.field("on_pass", |ctx| {
                    filter.on_pass.as_ref().map(|v| v.validate(ctx))
                });
                ctx.field("on_fail", |ctx| {
                    filter.on_fail.as_ref().map(|v| v.validate(ctx))
                });
            }
            Function::Item(function) => function.validate(ctx),
            Function::Component(function) => function.validate(ctx),
            Function::Copy(function) => function.validate(ctx),
        }
    }
}
