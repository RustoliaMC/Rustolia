//! Slot sources consumed by loot entries.

use super::{
    LootParams, LootStack,
    codec::{Fields, RegistrySet, decode, holder, invalid, string},
    manipulators::ContainerComponentManipulator,
    params::{LootContextArg, LootContextParams, LootParam},
    validation::{Validatable, ValidationContext},
};
use crate::{
    components::ComponentValueCodec,
    predicates::{ItemPredicate, item::SlotRange},
};
use serde_json::Value;
use std::io;

pub const REGISTRY: &str = "minecraft:slot_source";

#[derive(Clone, Debug)]
pub struct SlotSource {
    kind: Kind,
    definition: Value,
}

#[derive(Clone, Debug)]
enum Kind {
    Reference(String),
    Group(RegistrySet<SlotSource>),
    Filtered(Box<SlotSource>, Box<ItemPredicate>),
    Limit(Box<SlotSource>, usize),
    Contents(Box<SlotSource>, ContainerComponentManipulator),
    Range(Option<LootContextArg>, SlotRange),
    Empty,
}

impl SlotSource {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let group = |value| {
            RegistrySet::from_json(value, REGISTRY, codecs, |v| {
                if v.is_array() {
                    return Err(invalid("expected a typed slot source"));
                }
                Self::from_json(v, codecs)
            })
            .map(Kind::Group)
        };
        let kind = if value.is_array() || value.as_str().is_some_and(|v| v.starts_with('#')) {
            group(value)?
        } else if value.is_string() {
            Kind::Reference(holder(value, REGISTRY, codecs)?)
        } else {
            let fields = Fields::new(value)?;
            let source = || Self::from_json(fields.required("slot_source")?, codecs).map(Box::new);
            match fields.kind()?.as_str() {
                "minecraft:group" => group(fields.required("terms")?)?,
                "minecraft:filtered" => Kind::Filtered(
                    source()?,
                    Box::new(ItemPredicate::from_json(
                        fields.required("item_filter")?,
                        codecs,
                    )?),
                ),
                "minecraft:limit_slots" => {
                    let limit = decode::<i32>(fields.required("limit")?)?;
                    if limit <= 0 {
                        return Err(invalid("slot limit must be positive"));
                    }
                    Kind::Limit(source()?, limit as usize)
                }
                "minecraft:contents" => Kind::Contents(
                    source()?,
                    ContainerComponentManipulator::from_json(
                        fields.required("component")?,
                        codecs,
                    )?,
                ),
                "minecraft:slot_range" => {
                    let source = fields
                        .0
                        .get("source")
                        .map(string)
                        .transpose()?
                        .unwrap_or("container");
                    let source = if source == "container" {
                        None
                    } else {
                        Some(LootContextArg::from_name(source)?)
                    };
                    if matches!(source, Some(LootContextArg::Tool)) {
                        return Err(invalid("tool is not a slot provider"));
                    }
                    Kind::Range(
                        source,
                        SlotRange::from_name(string(fields.required("slots")?)?)?,
                    )
                }
                "minecraft:empty" => Kind::Empty,
                kind => return Err(invalid(format!("unknown slot source {kind}"))),
            }
        };
        Ok(Self {
            kind,
            definition: value.clone(),
        })
    }

    pub fn to_json(&self) -> &Value {
        &self.definition
    }

    pub fn copies(&self, params: &LootParams<'_>) -> io::Result<Vec<LootStack>> {
        self.collect(params, &mut Vec::new())
    }

    fn collect(
        &self,
        params: &LootParams<'_>,
        active: &mut Vec<String>,
    ) -> io::Result<Vec<LootStack>> {
        if let Some(stacks) = params.world.slots(&self.definition, params) {
            return Ok(stacks);
        }
        Ok(match &self.kind {
            Kind::Reference(id) => Self::reference(id, params, active)?,
            Kind::Group(set) => {
                let mut items = Vec::new();
                match set {
                    RegistrySet::Direct(terms) => {
                        for term in terms {
                            items.extend(term.collect(params, active)?);
                        }
                    }
                    RegistrySet::Tag(tag) => {
                        for id in params.registry.tag(REGISTRY, tag).unwrap_or_default() {
                            items.extend(Self::reference(id, params, active)?);
                        }
                    }
                }
                items
            }
            Kind::Filtered(source, filter) => {
                let context = params.world.entity_context(params.origin());
                source
                    .collect(params, active)?
                    .into_iter()
                    .filter(|item| {
                        let components =
                            item.effective_components(params.world.item_components(&item.id));
                        item.view(&components).matches(filter, context.components)
                    })
                    .collect()
            }
            Kind::Limit(source, count) => {
                let mut items = source.collect(params, active)?;
                items.truncate(*count);
                items
            }
            Kind::Contents(source, component) => {
                let mut items = Vec::new();
                for stack in source.collect(params, active)? {
                    items.extend(component.slots(&stack, params.world)?);
                }
                items
            }
            Kind::Range(source, range) => match source {
                None => match params.get(LootContextParams::Container) {
                    Some(LootParam::Container(slots)) => range
                        .ids
                        .iter()
                        .filter_map(|slot| slots.get(usize::from(*slot)).cloned())
                        .collect(),
                    _ => Vec::new(),
                },
                Some(LootContextArg::Entity(target)) => {
                    params.entity(*target).map_or_else(Vec::new, |entity| {
                        range
                            .ids
                            .iter()
                            .filter_map(|slot| entity.slot(*slot))
                            .map(|item| {
                                let mut stack = LootStack::new(item.id, item.count);
                                let prototype = params.world.item_components(item.id);
                                use crate::components::DataComponentGetter;
                                for ty in crate::components::BUILTIN_TYPES {
                                    match (item.components.get(ty.id), prototype.get(ty.id)) {
                                        (Some(value), base) if Some(value) != base => {
                                            stack.components.set(ty.id, value.clone());
                                        }
                                        (None, Some(_)) => {
                                            stack.components.remove(ty.id);
                                        }
                                        _ => {}
                                    }
                                }
                                stack
                            })
                            .collect()
                    })
                }
                Some(LootContextArg::BlockEntity) => {
                    params.block_entity().map_or_else(Vec::new, |block| {
                        params.world.block_entity_slots(block, &range.ids)
                    })
                }
                Some(LootContextArg::Tool) => Vec::new(),
            },
            Kind::Empty => Vec::new(),
        })
    }

    fn reference(
        id: &str,
        params: &LootParams<'_>,
        active: &mut Vec<String>,
    ) -> io::Result<Vec<LootStack>> {
        if active.iter().any(|key| key == id) {
            return Ok(Vec::new());
        }
        let Some(source) = params.registry.slot_sources.get(id) else {
            return Ok(Vec::new());
        };
        active.push(id.to_owned());
        let result = source.collect(params, active);
        active.pop();
        result
    }
}

impl Validatable for SlotSource {
    fn validate(&self, ctx: &mut ValidationContext<'_>) {
        match &self.kind {
            Kind::Reference(id) => ctx.slot_source(id),
            Kind::Group(set) => ctx.field("terms", |ctx| match set {
                RegistrySet::Direct(terms) => ctx.list(terms),
                RegistrySet::Tag(tag) => ctx.tag(REGISTRY, tag, |ctx, id| ctx.slot_source(id)),
            }),
            Kind::Filtered(source, _) | Kind::Limit(source, _) | Kind::Contents(source, _) => {
                ctx.field("slot_source", |ctx| source.validate(ctx));
            }
            Kind::Range(source, _) => {
                ctx.require(source.map_or(LootContextParams::Container, LootContextArg::parameter))
            }
            Kind::Empty => {}
        }
    }
}
