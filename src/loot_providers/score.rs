//! Score holder names taken from a loot entity or specified directly.

use serde_json::{Value, json};
use std::io;

use crate::{random::RandomSource, triggers::loot::EntityTarget};

use super::{
    codec::{field, fields, id, invalid, string},
    context::ProviderContext,
};

#[derive(Clone, Debug)]
pub enum ScoreboardNameProvider {
    Context(ContextScoreboardNameProvider),
    Fixed(FixedScoreboardNameProvider),
}

#[derive(Clone, Copy, Debug)]
pub struct ContextScoreboardNameProvider(pub EntityTarget);

#[derive(Clone, Debug)]
pub struct FixedScoreboardNameProvider(pub String);

pub struct ScoreboardNameProviders;

impl ScoreboardNameProviders {
    pub const TYPES: &[&str] = &["minecraft:fixed", "minecraft:context"];

    pub fn from_json(value: &Value) -> io::Result<ScoreboardNameProvider> {
        if let Some(target) = value.as_str() {
            return Ok(ScoreboardNameProvider::Context(
                ContextScoreboardNameProvider(entity_target(target)?),
            ));
        }
        let fields = fields(value)?;
        match id(field(fields, "type")?)?.as_str() {
            "minecraft:context" => Ok(ScoreboardNameProvider::Context(
                ContextScoreboardNameProvider(entity_target(string(field(fields, "target")?)?)?),
            )),
            "minecraft:fixed" => Ok(ScoreboardNameProvider::Fixed(FixedScoreboardNameProvider(
                string(field(fields, "name")?)?.to_owned(),
            ))),
            kind => Err(invalid(format!("unknown score provider {kind}"))),
        }
    }
}

impl ScoreboardNameProvider {
    pub fn to_json(&self) -> Value {
        match self {
            Self::Context(context) => json!(entity_name(context.0)),
            Self::Fixed(name) => json!({"type":"minecraft:fixed", "name":name.0}),
        }
    }

    pub fn get<'a, R: RandomSource>(
        &'a self,
        context: &'a impl ProviderContext<R>,
    ) -> Option<&'a str> {
        match self {
            Self::Context(target) => context.score_holder(target.0),
            Self::Fixed(name) => Some(&name.0),
        }
    }

    pub fn referenced_context_param(&self) -> Option<&'static str> {
        match self {
            Self::Context(target) => Some(entity_param(target.0)),
            Self::Fixed(_) => None,
        }
    }
}

pub(super) fn entity_target(name: &str) -> io::Result<EntityTarget> {
    use EntityTarget::*;
    Ok(match name {
        "this" => This,
        "attacker" => Attacker,
        "direct_attacker" => DirectAttacker,
        "attacking_player" => AttackingPlayer,
        "target_entity" => TargetEntity,
        "interacting_entity" => InteractingEntity,
        _ => return Err(invalid(format!("unknown entity target {name}"))),
    })
}

pub(super) fn entity_name(target: EntityTarget) -> &'static str {
    use EntityTarget::*;
    match target {
        This => "this",
        Attacker => "attacker",
        DirectAttacker => "direct_attacker",
        AttackingPlayer => "attacking_player",
        TargetEntity => "target_entity",
        InteractingEntity => "interacting_entity",
    }
}

pub(super) fn entity_param(target: EntityTarget) -> &'static str {
    use EntityTarget::*;
    match target {
        This => "this_entity",
        Attacker => "attacking_entity",
        DirectAttacker => "direct_attacking_entity",
        AttackingPlayer => "last_damage_player",
        TargetEntity => "target_entity",
        InteractingEntity => "interacting_entity",
    }
}
