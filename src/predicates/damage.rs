use super::{
    Doubles, EntityPredicate, TagPredicate, array,
    bounds::bound,
    decode,
    entity::{EntityContext, EntityView},
    object, optional,
};
use crate::components::ComponentValueCodec;
use serde_json::Value;
use std::io;

pub struct DamageSourceView<'a> {
    pub damage_type: &'a str,
    pub direct_entity: Option<&'a dyn EntityView>,
    pub source_entity: Option<&'a dyn EntityView>,
    /// True when the direct and causing entity identities are equal,
    /// including sources without either entity.
    pub is_direct: bool,
}

#[derive(Clone, Debug, Default)]
pub struct DamageSourcePredicate {
    pub tags: Vec<TagPredicate>,
    pub direct_entity: Option<EntityPredicate>,
    pub source_entity: Option<EntityPredicate>,
    pub is_direct: Option<bool>,
}

impl DamageSourcePredicate {
    const REGISTRY: &str = "minecraft:damage_type";

    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let fields = object(value)?;
        let entity = |name| {
            optional(fields, name, |value| {
                EntityPredicate::from_json(value, codecs)
            })
        };
        Ok(Self {
            tags: optional(fields, "tags", |value| {
                array(value)?
                    .iter()
                    .map(|value| TagPredicate::from_json(value, Self::REGISTRY, codecs))
                    .collect::<io::Result<_>>()
            })?
            .unwrap_or_default(),
            direct_entity: entity("direct_entity")?,
            source_entity: entity("source_entity")?,
            is_direct: optional(fields, "is_direct", decode)?,
        })
    }

    pub fn matches(&self, context: &EntityContext<'_>, source: &DamageSourceView<'_>) -> bool {
        self.tags
            .iter()
            .all(|tag| tag.matches(Self::REGISTRY, source.damage_type, context.components))
            && self
                .direct_entity
                .as_ref()
                .is_none_or(|predicate| predicate.matches(context, source.direct_entity))
            && self
                .source_entity
                .as_ref()
                .is_none_or(|predicate| predicate.matches(context, source.source_entity))
            && self.is_direct.is_none_or(|value| value == source.is_direct)
    }
}

#[derive(Clone, Debug, Default)]
pub struct DamagePredicate {
    pub dealt: Doubles,
    pub taken: Doubles,
    pub source_entity: Option<EntityPredicate>,
    pub blocked: Option<bool>,
    pub damage_type: Option<DamageSourcePredicate>,
}

impl DamagePredicate {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            dealt: bound(fields, "dealt")?,
            taken: bound(fields, "taken")?,
            source_entity: optional(fields, "source_entity", |value| {
                EntityPredicate::from_json(value, codecs)
            })?,
            blocked: optional(fields, "blocked", decode)?,
            damage_type: optional(fields, "type", |value| {
                DamageSourcePredicate::from_json(value, codecs)
            })?,
        })
    }

    pub fn matches(
        &self,
        context: &EntityContext<'_>,
        source: &DamageSourceView<'_>,
        dealt: f32,
        taken: f32,
        blocked: bool,
    ) -> bool {
        self.dealt.matches(f64::from(dealt))
            && self.taken.matches(f64::from(taken))
            && self
                .source_entity
                .as_ref()
                .is_none_or(|predicate| predicate.matches(context, source.source_entity))
            && self.blocked.is_none_or(|value| value == blocked)
            && self
                .damage_type
                .as_ref()
                .is_none_or(|predicate| predicate.matches(context, source))
    }
}
