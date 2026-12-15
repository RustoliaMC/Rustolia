use super::*;
use crate::components::{SavedComponents, common_item_components, compound, integer, list, string};

#[derive(Clone, Debug, Default)]
pub struct ItemPredicate {
    pub items: Option<HolderSet>,
    pub count: Bounds<i32>,
    pub components: DataComponentMatchers,
}

impl ItemPredicate {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            items: optional(fields, "items", |value| {
                HolderSet::parse(value, "minecraft:item", codecs)
            })?,
            count: optional(fields, "count", Bounds::from_json)?.unwrap_or_default(),
            components: DataComponentMatchers::parse(fields, codecs)?,
        })
    }

    pub fn matches_item(
        &self,
        item: &str,
        count: i32,
        components: &dyn DataComponentGetter,
        context: &dyn PredicateContext,
    ) -> bool {
        self.items
            .as_ref()
            .is_none_or(|items| items.contains(context, "minecraft:item", item))
            && self.count.matches(count)
            && self.components.matches(components, context)
    }

    fn matches_template(&self, value: &Tag, context: &dyn PredicateContext) -> bool {
        let fields = compound(value);
        let id = fields.and_then(|fields| fields.get("id")).unwrap_or(value);
        let Some(id) = string(id).and_then(|id| identifier(&id).ok()) else {
            return false;
        };
        let count = fields
            .and_then(|fields| fields.get("count"))
            .and_then(integer)
            .unwrap_or(1);
        let patch = fields
            .and_then(|fields| fields.get("components"))
            .and_then(compound);
        static DEFAULTS: std::sync::OnceLock<crate::components::DataComponentMap> =
            std::sync::OnceLock::new();
        let prototype = context
            .item_prototype(&id)
            .unwrap_or_else(|| DEFAULTS.get_or_init(common_item_components));
        if let Some(patch) = patch {
            self.matches_item(&id, count, &SavedComponents::new(patch, prototype), context)
        } else {
            self.matches_item(&id, count, prototype, context)
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct BundlePredicate {
    pub items: Option<CollectionPredicate<ItemPredicate>>,
}

impl BundlePredicate {
    pub(super) fn parse(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        Ok(Self {
            items: optional(object(value)?, "items", |value| {
                CollectionPredicate::from_json(value, |item| ItemPredicate::from_json(item, codecs))
            })?,
        })
    }

    pub fn matches(
        &self,
        components: &dyn DataComponentGetter,
        context: &dyn PredicateContext,
    ) -> bool {
        component_matches(components, "minecraft:bundle_contents", |value| {
            self.items.as_ref().is_none_or(|items| {
                list(value).is_some_and(|values| {
                    items.matches(values, |test, item| test.matches_template(item, context))
                })
            })
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct ContainerPredicate {
    pub items: Option<CollectionPredicate<ItemPredicate>>,
}

impl ContainerPredicate {
    pub(super) fn parse(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        BundlePredicate::parse(value, codecs).map(|bundle| Self {
            items: bundle.items,
        })
    }

    pub fn matches(
        &self,
        components: &dyn DataComponentGetter,
        context: &dyn PredicateContext,
    ) -> bool {
        component_matches(components, "minecraft:container", |value| {
            self.items.as_ref().is_none_or(|items| {
                list(value).is_some_and(|slots| {
                    let mut indexed = std::collections::BTreeMap::new();
                    for fields in slots.iter().filter_map(compound) {
                        if let (Some(slot), Some(item)) =
                            (fields.get("slot").and_then(integer), fields.get("item"))
                        {
                            indexed.insert(slot, item);
                        }
                    }
                    let values: Vec<_> = indexed.into_values().collect();
                    items.matches(&values, |test, item| test.matches_template(item, context))
                })
            })
        })
    }
}
