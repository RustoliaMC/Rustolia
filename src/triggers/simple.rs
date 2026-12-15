use super::{
    CriteriaTriggers, Criterion, TriggerEvent, TriggerId, holders, id, invalid, list,
    loot::{LootCondition, LootContext, LootRuntime},
    object,
};
use crate::{
    components::{
        ComponentValueCodec,
        predicates::{HolderSet, PredicateContext},
    },
    predicates::{
        Ints, ItemPredicate,
        entity::{EntityContext, EntityView},
        world::WorldView,
    },
};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::{collections::HashMap, hash::Hash, io};

pub(crate) struct Fields<'a, C> {
    values: &'a Map<String, Value>,
    pub codecs: &'a C,
}

impl<'a, C: ComponentValueCodec> Fields<'a, C> {
    pub fn new(value: &'a Value, codecs: &'a C) -> io::Result<Self> {
        Ok(Self {
            values: object(value)?,
            codecs,
        })
    }

    pub fn required(&self, name: &str) -> io::Result<&'a Value> {
        self.values
            .get(name)
            .ok_or_else(|| invalid(format!("missing {name}")))
    }

    pub fn optional<T>(
        &self,
        name: &str,
        parse: impl FnOnce(&Value) -> io::Result<T>,
    ) -> io::Result<Option<T>> {
        self.values
            .get(name)
            .filter(|value| !value.is_null())
            .map(parse)
            .transpose()
    }

    pub fn decoded<T: DeserializeOwned>(&self, name: &str) -> io::Result<Option<T>> {
        self.optional(name, |value| T::deserialize(value).map_err(invalid))
    }

    pub fn loot(&self, name: &str) -> io::Result<Option<LootCondition>> {
        self.optional(name, |value| LootCondition::from_json(value, self.codecs))
    }

    pub fn loot_list(&self, name: &str) -> io::Result<Vec<LootCondition>> {
        Ok(self
            .optional(name, |value| {
                list(value, |value| LootCondition::from_json(value, self.codecs))
            })?
            .unwrap_or_default())
    }

    pub fn item(&self, name: &str) -> io::Result<Option<ItemPredicate>> {
        self.optional(name, |value| ItemPredicate::from_json(value, self.codecs))
    }

    pub fn item_list(&self, name: &str) -> io::Result<Vec<ItemPredicate>> {
        Ok(self
            .optional(name, |value| {
                list(value, |value| ItemPredicate::from_json(value, self.codecs))
            })?
            .unwrap_or_default())
    }

    pub fn ints(&self, name: &str) -> io::Result<Ints> {
        Ok(self.optional(name, Ints::from_json)?.unwrap_or_default())
    }

    pub fn id(&self, name: &str) -> io::Result<Option<String>> {
        self.optional(name, id)
    }

    pub fn holders(&self, name: &str, registry: &str) -> io::Result<Option<HolderSet>> {
        self.optional(name, |value| holders(value, registry, self.codecs))
    }
}

condition!(PlayerTrigger {});
condition!(StartRidingTrigger {});

impl PlayerTrigger {
    pub fn matches(&self, _context: &TriggerContext<'_>) -> bool {
        true
    }
}

impl StartRidingTrigger {
    pub fn matches(&self, _context: &TriggerContext<'_>) -> bool {
        true
    }
}

pub struct TriggerContext<'a> {
    pub player: &'a dyn EntityView,
    pub world: &'a dyn WorldView,
    pub components: &'a dyn PredicateContext,
    pub loot: &'a dyn LootRuntime,
    /// The owning level's Canvas disableCriterionTrigger setting.
    pub disabled: bool,
}

impl TriggerContext<'_> {
    pub fn entity_context(&self) -> EntityContext<'_> {
        EntityContext {
            world: self.world,
            components: self.components,
            origin: Some(self.player.position()),
        }
    }

    pub fn entity_matches(
        &self,
        condition: &Option<LootCondition>,
        entity: Option<&dyn EntityView>,
    ) -> bool {
        condition.as_ref().is_none_or(|condition| {
            condition.matches(&LootContext::for_entity(self, entity), self.loot)
        })
    }

    /// Canvas skips the test entirely when the event has no context for this entity.
    pub fn optional_entity_matches(
        &self,
        condition: &Option<LootCondition>,
        entity: Option<&dyn EntityView>,
    ) -> bool {
        condition.is_none() || entity.is_some() && self.entity_matches(condition, entity)
    }
}

/// An advancement identifier and a criterion name within that advancement.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct ListenerKey {
    pub advancement: String,
    pub criterion: String,
}

type TriggerListeners = HashMap<TriggerId, HashMap<ListenerKey, Criterion>>;

/// Listener maps are owned by the region/player advancement state. The player
/// key should identify a single advancement session, for example its UUID.
pub struct SimpleCriterionTrigger<P = [u8; 16]> {
    listeners: HashMap<P, TriggerListeners>,
}

impl<P> Default for SimpleCriterionTrigger<P> {
    fn default() -> Self {
        Self {
            listeners: HashMap::new(),
        }
    }
}

impl<P: Eq + Hash> SimpleCriterionTrigger<P> {
    pub fn add_listener(
        &mut self,
        player: P,
        key: ListenerKey,
        criterion: Criterion,
    ) -> Option<Criterion> {
        self.listeners
            .entry(player)
            .or_default()
            .entry(criterion.id())
            .or_default()
            .insert(key, criterion)
    }

    pub fn remove_listener(
        &mut self,
        player: &P,
        trigger: TriggerId,
        key: &ListenerKey,
    ) -> Option<Criterion> {
        let triggers = self.listeners.get_mut(player)?;
        let listeners = triggers.get_mut(&trigger)?;
        let removed = listeners.remove(key);
        if listeners.is_empty() {
            triggers.remove(&trigger);
        }
        if triggers.is_empty() {
            self.listeners.remove(player);
        }
        removed
    }

    pub fn remove_player(&mut self, player: &P) {
        self.listeners.remove(player);
    }

    pub fn matching_listeners(
        &self,
        player: &P,
        context: &TriggerContext<'_>,
        event: &TriggerEvent<'_>,
    ) -> Vec<ListenerKey> {
        if context.disabled {
            return Vec::new();
        }
        let Some(listeners) = self
            .listeners
            .get(player)
            .and_then(|triggers| triggers.get(&event.id()))
        else {
            return Vec::new();
        };
        listeners
            .iter()
            .filter(|(_, criterion)| CriteriaTriggers::matches(criterion, context, event))
            .map(|(key, _)| key.clone())
            .collect()
    }

    /// Snapshot all matches before awarding. Awards can remove listeners for
    /// criteria made unnecessary by a completed advancement.
    pub fn dispatch(
        &mut self,
        player: &P,
        context: &TriggerContext<'_>,
        event: &TriggerEvent<'_>,
        mut award: impl FnMut(&mut Self, &ListenerKey),
    ) {
        for key in self.matching_listeners(player, context, event) {
            award(self, &key);
        }
    }
}
