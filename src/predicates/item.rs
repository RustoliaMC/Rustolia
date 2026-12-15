use super::{invalid, object};
use crate::components::{
    ComponentValueCodec, DataComponentGetter, DataComponentMap, predicates::PredicateContext,
};
use crate::nbt::Tag;
use serde_json::Value;
use std::io;

pub use crate::components::predicates::{DataComponentMatchers, ItemPredicate};

pub trait SingleComponentItemPredicate {
    fn component_type(&self) -> &str;
    fn matches_value(&self, value: &Tag, context: &dyn PredicateContext) -> bool;

    fn matches(
        &self,
        components: &dyn DataComponentGetter,
        context: &dyn PredicateContext,
    ) -> bool {
        components
            .get(self.component_type())
            .is_some_and(|value| self.matches_value(value, context))
    }
}

#[derive(Clone, Copy)]
pub struct ItemView<'a> {
    pub id: &'a str,
    pub count: i32,
    pub components: &'a dyn DataComponentGetter,
}

impl ItemView<'_> {
    pub fn matches(self, predicate: &ItemPredicate, context: &dyn PredicateContext) -> bool {
        predicate.matches_item(self.id, self.count, self.components, context)
    }
}

impl ItemView<'static> {
    pub fn empty() -> Self {
        static COMPONENTS: std::sync::OnceLock<DataComponentMap> = std::sync::OnceLock::new();
        Self {
            id: "minecraft:air",
            count: 0,
            components: COMPONENTS.get_or_init(DataComponentMap::default),
        }
    }
}

#[derive(Clone, Debug)]
pub struct SlotRange {
    pub name: String,
    pub ids: Vec<u16>,
}

impl SlotRange {
    pub fn from_name(name: &str) -> io::Result<Self> {
        let ids = match name {
            "contents" => vec![0],
            "weapon" | "weapon.mainhand" => vec![98],
            "weapon.offhand" => vec![99],
            "weapon.*" => vec![98, 99],
            "armor.head" => vec![103],
            "armor.chest" => vec![102],
            "armor.legs" => vec![101],
            "armor.feet" => vec![100],
            "armor.body" => vec![105],
            "armor.*" => vec![103, 102, 101, 100, 105],
            "saddle" => vec![106],
            "horse.chest" | "player.cursor" => vec![499],
            _ => {
                let unknown = || invalid(format!("unknown slot range {name}"));
                let (prefix, offset, size) = [
                    ("container.", 0, 54),
                    ("hotbar.", 0, 9),
                    ("inventory.", 9, 27),
                    ("enderchest.", 200, 27),
                    ("mob.inventory.", 300, 8),
                    ("horse.", 500, 15),
                    ("player.crafting.", 500, 4),
                ]
                .into_iter()
                .find(|(prefix, _, _)| name.starts_with(prefix))
                .ok_or_else(unknown)?;
                let index = &name[prefix.len()..];
                if index == "*" {
                    (offset..offset + size).collect()
                } else {
                    let id = index
                        .parse::<u16>()
                        .ok()
                        .filter(|&id| id < size && id.to_string() == index)
                        .ok_or_else(unknown)?;
                    vec![offset + id]
                }
            }
        };
        Ok(Self {
            name: name.to_owned(),
            ids,
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct SlotsPredicate(pub Vec<(SlotRange, ItemPredicate)>);

impl SlotsPredicate {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        object(value)?
            .iter()
            .map(|(name, value)| {
                Ok((
                    SlotRange::from_name(name)?,
                    ItemPredicate::from_json(value, codecs)?,
                ))
            })
            .collect::<io::Result<_>>()
            .map(Self)
    }

    /// A supported empty slot is reported as an empty item view.
    pub fn matches<'a>(
        &self,
        slot: impl Fn(u16) -> Option<ItemView<'a>>,
        context: &dyn PredicateContext,
    ) -> bool {
        self.0.iter().all(|(range, predicate)| {
            range
                .ids
                .iter()
                .any(|&id| slot(id).is_some_and(|stack| stack.matches(predicate, context)))
        })
    }
}
