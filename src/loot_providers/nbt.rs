//! NBT obtained from the loot context or command storage.

use serde_json::{Value, json};
use std::io;

use crate::{
    nbt::Tag, predicates::NbtPredicate, random::RandomSource, triggers::loot::EntityTarget,
};

use super::{
    codec::{field, fields, id, invalid, string},
    context::ProviderContext,
    score::{entity_name, entity_param, entity_target},
};

#[derive(Clone, Debug)]
pub enum NbtProvider {
    Context(ContextNbtProvider),
    Storage(StorageNbtProvider),
}

#[derive(Clone, Copy, Debug)]
pub enum ContextNbtProvider {
    Entity(EntityTarget),
    BlockEntity,
}

#[derive(Clone, Debug)]
pub struct StorageNbtProvider(pub String);

pub struct NbtProviders;

impl NbtProviders {
    pub const TYPES: &[&str] = &["minecraft:storage", "minecraft:context"];

    pub fn from_json(value: &Value) -> io::Result<NbtProvider> {
        if let Some(target) = value.as_str() {
            return Ok(NbtProvider::Context(ContextNbtProvider::parse(target)?));
        }
        let fields = fields(value)?;
        match id(field(fields, "type")?)?.as_str() {
            "minecraft:context" => Ok(NbtProvider::Context(ContextNbtProvider::parse(string(
                field(fields, "target")?,
            )?)?)),
            "minecraft:storage" => Ok(NbtProvider::Storage(StorageNbtProvider(id(field(
                fields, "source",
            )?)?))),
            kind => Err(invalid(format!("unknown NBT provider {kind}"))),
        }
    }
}

impl ContextNbtProvider {
    fn parse(target: &str) -> io::Result<Self> {
        match target {
            "block_entity" => Ok(Self::BlockEntity),
            _ => entity_target(target).map(Self::Entity),
        }
    }
}

impl NbtProvider {
    pub fn to_json(&self) -> Value {
        match self {
            Self::Context(ContextNbtProvider::Entity(target)) => json!(entity_name(*target)),
            Self::Context(ContextNbtProvider::BlockEntity) => json!("block_entity"),
            Self::Storage(storage) => json!({"type":"minecraft:storage", "source":storage.0}),
        }
    }

    pub fn get<R: RandomSource>(&self, context: &impl ProviderContext<R>) -> Option<Tag> {
        let tag = match self {
            Self::Context(ContextNbtProvider::Entity(target)) => {
                let entity = context.entity(*target)?;
                let mut tag = entity.save_without_id();
                if let Some(selected) = entity.selected_item_nbt() {
                    tag.insert(NbtPredicate::SELECTED_ITEM_TAG, selected);
                }
                tag
            }
            Self::Context(ContextNbtProvider::BlockEntity) => {
                context.block_entity()?.save_with_full_metadata()
            }
            Self::Storage(storage) => context.storage(&storage.0).cloned().unwrap_or_default(),
        };
        Some(Tag::Compound(tag))
    }

    pub fn referenced_context_param(&self) -> Option<&'static str> {
        match self {
            Self::Context(ContextNbtProvider::Entity(target)) => Some(entity_param(*target)),
            Self::Context(ContextNbtProvider::BlockEntity) => Some("block_entity"),
            Self::Storage(_) => None,
        }
    }
}
