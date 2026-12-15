//! Loot pool entry codecs and composable expansion.

use super::{
    codec::{Fields, RegistrySet, holder, id, invalid, list, string},
    functions::{FunctionUserBuilder, LootItemFunction},
    predicates::{Condition, ConditionUserBuilder},
    slots::SlotSource,
    table::{LootStack, Output, Session, TableHolder},
    validation::{Validatable, ValidationContext},
};
use crate::{components::ComponentValueCodec, random::RandomSource};
use serde_json::Value;
use std::io;

pub struct LootPoolEntries;

impl LootPoolEntries {
    pub const IDS: &[&str] = &[
        "empty",
        "item",
        "loot_table",
        "dynamic",
        "tag",
        "slots",
        "alternatives",
        "sequence",
        "group",
    ];
}

#[derive(Clone, Debug)]
pub struct LootPoolEntryContainer {
    kind: ContainerKind,
    condition: Option<Condition>,
    modifier: Option<LootItemFunction>,
    definition: Value,
}

#[derive(Clone, Debug)]
enum ContainerKind {
    Uniform(UniformContainerBase),
    Composite(CompositeEntryBase),
}

#[derive(Clone, Debug)]
pub struct UniformContainerBase {
    weight: i32,
    quality: i32,
    kind: UniformKind,
}

#[derive(Clone, Debug)]
enum UniformKind {
    Single(SingleEntryContainerBase),
    Expandable(ExpandableContainerBase),
}

#[derive(Clone, Debug)]
pub enum SingleEntryContainerBase {
    LootItem(String),
    EmptyLootItem,
    DynamicLoot(String),
    SlotLoot(SlotSource),
}

#[derive(Clone, Debug)]
pub struct ExpandableContainerBase {
    expand: bool,
    kind: ExpandableKind,
}

#[derive(Clone, Debug)]
enum ExpandableKind {
    TagEntry(RegistrySet<String>),
    NestedLootTable(RegistrySet<TableHolder>),
}

#[derive(Clone, Debug)]
pub struct CompositeEntryBase {
    children: Vec<LootPoolEntryContainer>,
    kind: Composition,
}

#[derive(Clone, Copy, Debug)]
pub enum Composition {
    AlternativesEntry,
    EntryGroup,
    SequentialEntry,
}

pub trait ComposableEntryContainer {
    fn collect<R: RandomSource>(
        &self,
        params: &super::LootParams<'_>,
        random: &mut R,
    ) -> io::Result<(bool, Vec<LootStack>)>;
}

impl LootPoolEntryContainer {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let fields = Fields::new(value)?;
        let type_id = fields.kind()?;
        let kind = match type_id.as_str() {
            "minecraft:alternatives" | "minecraft:group" | "minecraft:sequence" => {
                ContainerKind::Composite(CompositeEntryBase {
                    children: fields
                        .optional("children", |v| list(v, |v| Self::from_json(v, codecs)))?
                        .unwrap_or_default(),
                    kind: match type_id.as_str() {
                        "minecraft:alternatives" => Composition::AlternativesEntry,
                        "minecraft:group" => Composition::EntryGroup,
                        _ => Composition::SequentialEntry,
                    },
                })
            }
            _ => {
                let kind = match type_id.as_str() {
                    "minecraft:item" => UniformKind::Single(SingleEntryContainerBase::LootItem(
                        holder(fields.required("name")?, "minecraft:item", codecs)?,
                    )),
                    "minecraft:empty" => {
                        UniformKind::Single(SingleEntryContainerBase::EmptyLootItem)
                    }
                    "minecraft:dynamic" => {
                        UniformKind::Single(SingleEntryContainerBase::DynamicLoot(id(string(
                            fields.required("name")?,
                        )?)?))
                    }
                    "minecraft:slots" => UniformKind::Single(SingleEntryContainerBase::SlotLoot(
                        SlotSource::from_json(fields.required("slot_source")?, codecs)?,
                    )),
                    "minecraft:tag" | "minecraft:loot_table" => {
                        UniformKind::Expandable(ExpandableContainerBase {
                            expand: fields.default("expand", false)?,
                            kind: if type_id == "minecraft:tag" {
                                ExpandableKind::TagEntry(RegistrySet::from_json(
                                    fields.required("items")?,
                                    "minecraft:item",
                                    codecs,
                                    |v| holder(v, "minecraft:item", codecs),
                                )?)
                            } else {
                                ExpandableKind::NestedLootTable(RegistrySet::from_json(
                                    fields.required("value")?,
                                    "minecraft:loot_table",
                                    codecs,
                                    |v| TableHolder::from_json(v, codecs),
                                )?)
                            },
                        })
                    }
                    _ => return Err(invalid(format!("unknown loot entry {type_id}"))),
                };
                ContainerKind::Uniform(UniformContainerBase {
                    weight: fields.default("weight", 1)?,
                    quality: fields.default("quality", 0)?,
                    kind,
                })
            }
        };
        Ok(Self {
            kind,
            condition: fields.optional("condition", |v| Condition::from_json(v, codecs))?,
            modifier: fields.optional("modifier", |v| LootItemFunction::from_json(v, codecs))?,
            definition: value.clone(),
        })
    }

    pub fn to_json(&self) -> &Value {
        &self.definition
    }

    pub(super) fn expand<'a, R: RandomSource>(
        &'a self,
        state: &mut Session<'_, '_, R>,
        output: &mut Vec<LootPoolEntry<'a>>,
    ) -> bool {
        if !state.test(self.condition.as_ref()) {
            return false;
        }
        let start = output.len();
        let success = match &self.kind {
            ContainerKind::Uniform(base) => {
                base.expand(state, output);
                true
            }
            ContainerKind::Composite(base) => match base.kind {
                Composition::AlternativesEntry => base
                    .children
                    .iter()
                    .any(|child| child.expand(state, output)),
                Composition::SequentialEntry => base
                    .children
                    .iter()
                    .all(|child| child.expand(state, output)),
                Composition::EntryGroup => match base.children.as_slice() {
                    [child] => child.expand(state, output),
                    children => {
                        for child in children {
                            child.expand(state, output);
                        }
                        true
                    }
                },
            },
        };
        if let Some(modifier) = &self.modifier {
            for entry in &mut output[start..] {
                entry.modifiers.push(modifier);
            }
        }
        success
    }
}

impl ComposableEntryContainer for LootPoolEntryContainer {
    fn collect<R: RandomSource>(
        &self,
        params: &super::LootParams<'_>,
        random: &mut R,
    ) -> io::Result<(bool, Vec<LootStack>)> {
        let mut state = Session::new(params, random);
        let mut entries = Vec::new();
        let success = self.expand(&mut state, &mut entries);
        let mut stacks = Vec::new();
        for entry in entries {
            entry.emit(&mut state, &mut |stack, state| {
                state.split(stack, &mut stacks);
                Ok(())
            })?;
        }
        Ok((success, stacks))
    }
}

impl ConditionUserBuilder for LootPoolEntryContainer {
    fn when(mut self, condition: Condition) -> Self {
        let definition = match self.condition.as_ref() {
            Some(previous) => {
                serde_json::json!({"type":"minecraft:all_of","terms":[previous.to_json(),condition.to_json()]})
            }
            None => condition.to_json().clone(),
        };
        if let Some(previous) = self.condition.take() {
            self.condition = Some(Condition::all(previous, condition));
        } else {
            self.condition = Some(condition);
        }
        self.definition["condition"] = definition;
        self
    }
}

impl FunctionUserBuilder for LootPoolEntryContainer {
    fn apply(mut self, modifier: LootItemFunction) -> Self {
        self.modifier = Some(match self.modifier.take() {
            Some(previous) => LootItemFunction::sequence(previous, modifier),
            None => modifier,
        });
        if let Some(function) = &self.modifier {
            self.definition["modifier"] = function.to_json().clone();
        }
        self
    }
}

impl UniformContainerBase {
    fn expand<'a, R: RandomSource>(
        &'a self,
        state: &Session<'_, '_, R>,
        output: &mut Vec<LootPoolEntry<'a>>,
    ) {
        let mut push = |source| {
            output.push(LootPoolEntry {
                base: self,
                source,
                modifiers: Vec::new(),
            })
        };
        let items = |set: &RegistrySet<String>, registry| match set {
            RegistrySet::Direct(values) => values.clone(),
            RegistrySet::Tag(tag) => state
                .params()
                .registry
                .tag(registry, tag)
                .unwrap_or_default()
                .to_vec(),
        };

        match &self.kind {
            UniformKind::Single(entry) => push(Source::Single(entry)),
            UniformKind::Expandable(base) => match &base.kind {
                ExpandableKind::TagEntry(set) => {
                    let items = items(set, "minecraft:item");
                    if base.expand {
                        for item in items {
                            push(Source::Items(vec![item]));
                        }
                    } else {
                        push(Source::Items(items));
                    }
                }
                ExpandableKind::NestedLootTable(set) => match set {
                    RegistrySet::Direct(tables) if base.expand => {
                        for table in tables {
                            push(Source::InlineTables(std::slice::from_ref(table)));
                        }
                    }
                    RegistrySet::Direct(tables) => push(Source::InlineTables(tables)),
                    RegistrySet::Tag(tag) => {
                        let ids = state
                            .params()
                            .registry
                            .tag("minecraft:loot_table", tag)
                            .unwrap_or_default();
                        if base.expand {
                            for id in ids {
                                push(Source::NamedTables(vec![id.clone()]));
                            }
                        } else {
                            push(Source::NamedTables(ids.to_vec()));
                        }
                    }
                },
            },
        }
    }
}

pub struct LootPoolEntry<'a> {
    base: &'a UniformContainerBase,
    source: Source<'a>,
    modifiers: Vec<&'a LootItemFunction>,
}

enum Source<'a> {
    Single(&'a SingleEntryContainerBase),
    Items(Vec<String>),
    InlineTables(&'a [TableHolder]),
    NamedTables(Vec<String>),
}

impl LootPoolEntry<'_> {
    pub fn weight(&self, luck: f32) -> i32 {
        self.configured_weight(luck, false)
    }

    pub(super) fn configured_weight(&self, luck: f32, alternative: bool) -> i32 {
        let mut base = f64::from(self.base.weight as f32 + self.base.quality as f32 * luck);
        if alternative {
            base *= 100.0;
            let impact = base * ((base - 100.0) / 100.0 / 100.0);
            let modifier = (luck * 10.0).min(100.0) / 100.0;
            base = (base - impact * f64::from(modifier)).ceil();
        }
        (base.floor() as i32).max(0)
    }

    pub(super) fn emit<'a, 'p, R: RandomSource>(
        &self,
        state: &mut Session<'a, 'p, R>,
        output: &mut Output<'_, 'a, 'p, R>,
    ) -> io::Result<()> {
        let mut emit = |mut stack, state: &mut Session<'a, 'p, R>| {
            for modifier in &self.modifiers {
                stack = modifier.apply_in(stack, state)?;
            }
            output(stack, state)
        };
        match &self.source {
            Source::Single(SingleEntryContainerBase::EmptyLootItem) => {}
            Source::Single(SingleEntryContainerBase::LootItem(id)) => {
                emit(LootStack::new(id, 1), state)?
            }
            Source::Single(SingleEntryContainerBase::DynamicLoot(name)) => {
                let mut stacks = Vec::new();
                state.params().add_dynamic_drops(name, &mut stacks);
                for stack in stacks {
                    emit(stack, state)?;
                }
            }
            Source::Single(SingleEntryContainerBase::SlotLoot(source)) => {
                for stack in source.copies(state.params())? {
                    if !stack.is_empty() {
                        emit(stack, state)?;
                    }
                }
            }
            Source::Items(items) => {
                for id in items {
                    emit(LootStack::new(id, 1), state)?;
                }
            }
            Source::InlineTables(tables) => {
                for table in *tables {
                    table.emit(state, &mut emit)?;
                }
            }
            Source::NamedTables(tables) => {
                for table in tables {
                    state.named_table(table, &mut emit)?;
                }
            }
        }
        Ok(())
    }
}

impl Validatable for LootPoolEntryContainer {
    fn validate(&self, ctx: &mut ValidationContext<'_>) {
        ctx.field("condition", |ctx| {
            self.condition.as_ref().map(|v| v.validate(ctx))
        });
        ctx.field("modifier", |ctx| {
            self.modifier.as_ref().map(|v| v.validate(ctx))
        });
        match &self.kind {
            ContainerKind::Composite(base) => {
                ctx.field("children", |ctx| ctx.list(&base.children));
                if matches!(base.kind, Composition::AlternativesEntry) {
                    for (index, child) in base
                        .children
                        .iter()
                        .enumerate()
                        .take(base.children.len().saturating_sub(1))
                    {
                        if child.condition.is_none() {
                            ctx.field(index, |ctx| {
                                ctx.report("following alternatives are unreachable")
                            });
                        }
                    }
                }
            }
            ContainerKind::Uniform(base) => match &base.kind {
                UniformKind::Expandable(expandable) => {
                    if let ExpandableKind::NestedLootTable(tables) = &expandable.kind {
                        ctx.field("value", |ctx| match tables {
                            RegistrySet::Direct(tables) => ctx.list(tables),
                            RegistrySet::Tag(tag) => {
                                ctx.tag("minecraft:loot_table", tag, |ctx, id| ctx.table(id))
                            }
                        });
                    }
                }
                UniformKind::Single(SingleEntryContainerBase::SlotLoot(source)) => {
                    ctx.field("slot_source", |ctx| source.validate(ctx))
                }
                UniformKind::Single(_) => {}
            },
        }
    }
}
