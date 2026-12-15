//! Registry-backed block predicates and state providers passed to the level.

use super::super::codec;
use crate::{
    components::{ComponentValueCodec, predicates::HolderSet},
    value_providers::IntProviders,
};
use serde_json::Value;
use std::{collections::BTreeMap, io};

const BLOCK: &str = "minecraft:block";
const STATE_PROVIDER: &str = "minecraft:worldgen/block_state_provider";

pub(super) fn predicate(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<()> {
    let id = codec::kind(value)?;
    let field = |name| codec::required(value, name);
    let offset = || {
        value
            .get("offset")
            .map(|value| position(value, true))
            .transpose()
            .map(drop)
    };
    match id.as_str() {
        "minecraft:matching_blocks" => {
            offset()?;
            holder_set(field("blocks")?, BLOCK, codecs)
        }
        "minecraft:matching_block_tag" => {
            offset()?;
            codecs.validate_holder(BLOCK, &codec::id(field("tag")?)?, true)
        }
        "minecraft:matching_fluids" => {
            offset()?;
            holder_set(field("fluids")?, "minecraft:fluid", codecs)
        }
        "minecraft:matching_biomes" => {
            holder_set(field("biomes")?, "minecraft:worldgen/biome", codecs)
        }
        "minecraft:has_sturdy_face" => {
            offset()?;
            direction(field("direction")?)
        }
        "minecraft:solid" | "minecraft:replaceable" | "minecraft:inside_world_bounds" => offset(),
        "minecraft:would_survive" => {
            offset()?;
            state(field("state")?, true, codecs)
        }
        "minecraft:all_of" | "minecraft:any_of" => list(field("predicates")?)?
            .iter()
            .try_for_each(|term| predicate(term, codecs)),
        "minecraft:not" => predicate(field("predicate")?, codecs),
        "minecraft:true" => Ok(()),
        "minecraft:unobstructed" => value
            .get("offset")
            .map(|v| position(v, false))
            .transpose()
            .map(drop),
        "minecraft:height_range" => {
            anchor(field("min_inclusive")?)?;
            anchor(field("max_inclusive")?)
        }
        "minecraft:volume_match" => {
            position(field("min")?, true)?;
            position(field("max")?, true)?;
            predicate(field("match")?, codecs)
        }
        _ => Err(codec::invalid(format!("unknown block predicate {id}"))),
    }
}

pub(super) fn provider(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<()> {
    if value.is_string() {
        return codecs.validate_holder(STATE_PROVIDER, &codec::id(value)?, false);
    }
    if value.get("id").is_some() && value.get("type").is_none() {
        return state(value, false, codecs);
    }
    let id = codec::kind(value)?;
    let field = |name| codec::required(value, name);
    match id.as_str() {
        "minecraft:simple" => state(field("state")?, true, codecs),
        "minecraft:copy_properties" => provider(field("source")?, codecs),
        "minecraft:random_block" => holder_set(field("blocks")?, BLOCK, codecs),
        "minecraft:rotated" => {
            if let Some(value) = value.get("direction") {
                direction(value)?;
            }
            provider(field("state")?, codecs)
        }
        "minecraft:randomized_int" => {
            let _: String = codec::decode(field("property")?)?;
            IntProviders::from_json(field("values")?)?;
            provider(field("source")?, codecs)
        }
        "minecraft:rule_based" => {
            if let Some(value) = value.get("fallback") {
                provider(value, codecs)?;
            }
            for rule in list(field("rules")?)? {
                predicate(codec::required(rule, "if_true")?, codecs)?;
                provider(codec::required(rule, "then")?, codecs)?;
            }
            Ok(())
        }
        "minecraft:weighted" => {
            let mut total = 0i32;
            for entry in list(field("entries")?)? {
                let weight = codec::integer(codec::required(entry, "weight")?)?;
                total = total
                    .checked_add(weight)
                    .filter(|_| weight >= 0)
                    .ok_or_else(|| codec::invalid("invalid block state weight"))?;
                state(codec::required(entry, "data")?, true, codecs)?;
            }
            if total == 0 {
                return Err(codec::invalid(
                    "weighted provider requires positive total weight",
                ));
            }
            Ok(())
        }
        "minecraft:noise" | "minecraft:dual_noise" | "minecraft:noise_threshold" => {
            let _: i64 = codec::decode(field("seed")?)?;
            noise(field("noise")?)?;
            float_range(field("scale")?, f32::from_bits(1), f32::MAX)?;
            if id == "minecraft:noise_threshold" {
                float_range(field("threshold")?, -1.0, 1.0)?;
                float_range(field("high_chance")?, 0.0, 1.0)?;
                state(field("default_state")?, true, codecs)?;
                state_list(field("low_states")?, codecs)?;
                state_list(field("high_states")?, codecs)?;
            } else {
                if id == "minecraft:dual_noise" {
                    noise(field("slow_noise")?)?;
                    variety(field("variety")?)?;
                    float_range(field("slow_scale")?, f32::from_bits(1), f32::MAX)?;
                }
                state_list(field("states")?, codecs)?;
            }
            Ok(())
        }
        _ => Err(codec::invalid(format!("unknown block state provider {id}"))),
    }
}

fn list(value: &Value) -> io::Result<&[Value]> {
    value
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| codec::invalid("expected a list"))
}

fn state(value: &Value, allow_constant: bool, codecs: &impl ComponentValueCodec) -> io::Result<()> {
    let id = if allow_constant && value.is_string() {
        codec::id(value)?
    } else {
        if let Some(properties) = value.get("properties") {
            let _: BTreeMap<String, String> = codec::decode(properties)?;
        }
        codec::id(codec::required(value, "id")?)?
    };
    codecs.validate_holder(BLOCK, &id, false)
}

fn state_list(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<()> {
    let values = list(value)?;
    if values.is_empty() {
        return Err(codec::invalid("expected at least one block state"));
    }
    values
        .iter()
        .try_for_each(|value| state(value, true, codecs))
}

fn holder_set(value: &Value, registry: &str, codecs: &impl ComponentValueCodec) -> io::Result<()> {
    codec::validate_set(&HolderSet::from_json(value)?, registry, codecs)
}

fn direction(value: &Value) -> io::Result<()> {
    match value.as_str() {
        Some("down" | "up" | "north" | "south" | "east" | "west") => Ok(()),
        _ => Err(codec::invalid("invalid direction")),
    }
}

fn position(value: &Value, bounded: bool) -> io::Result<()> {
    let values = list(value)?;
    if values.len() != 3 {
        return Err(codec::invalid("expected three block coordinates"));
    }
    for part in values {
        let part = codec::integer(part)?;
        if bounded && part.wrapping_abs() > 16 {
            return Err(codec::invalid("block offset exceeds 16"));
        }
    }
    Ok(())
}

fn anchor(value: &Value) -> io::Result<()> {
    let fields = codec::object(value)?;
    let mut values = [
        "absolute",
        "above_bottom",
        "below_top",
        "relative_to_sea_level",
    ]
    .into_iter()
    .filter_map(|key| fields.get(key));
    let anchor = values
        .next()
        .ok_or_else(|| codec::invalid("missing vertical anchor"))?;
    let _ = codec::integer(anchor)?;
    if values.next().is_some() {
        return Err(codec::invalid("multiple vertical anchors"));
    }
    Ok(())
}

fn float_range(value: &Value, min: f32, max: f32) -> io::Result<()> {
    if !(min..=max).contains(&codec::decode(value)?) {
        return Err(codec::invalid("float outside its permitted range"));
    }
    Ok(())
}

fn variety(value: &Value) -> io::Result<()> {
    let (min, max) = if value.is_number() {
        let value = codec::integer(value)?;
        (value, value)
    } else if let Some(entries) = value.as_array() {
        let [min, max] = entries.as_slice() else {
            return Err(codec::invalid("expected two inclusive limits"));
        };
        (codec::integer(min)?, codec::integer(max)?)
    } else {
        (
            codec::integer(codec::required(value, "min_inclusive")?)?,
            codec::integer(codec::required(value, "max_inclusive")?)?,
        )
    };
    if !(1..=64).contains(&min) || !(min..=64).contains(&max) {
        return Err(codec::invalid(
            "noise variety must be an ordered range within 1..=64",
        ));
    }
    Ok(())
}

fn noise(value: &Value) -> io::Result<()> {
    let octave = codec::integer(codec::required(value, "base_octave")?)?;
    let count = value
        .get("octave_count")
        .map(codec::integer)
        .transpose()?
        .unwrap_or(1);
    let base: f64 = value
        .get("base_amplitude")
        .map(codec::decode)
        .transpose()?
        .unwrap_or(1.0);
    if !(-32..=32).contains(&octave)
        || !(1..=32).contains(&count)
        || !(f64::from(1.0e-5_f32)..=1_000_000.0).contains(&base)
    {
        return Err(codec::invalid(
            "noise parameters outside their permitted range",
        ));
    }
    if let Some(normalize) = value.get("normalize") {
        if !normalize.is_boolean() && normalize.as_str() != Some("legacy") {
            return Err(codec::invalid("invalid noise normalization"));
        }
    }
    if let Some(modifiers) = value.get("amplitude_modifiers") {
        let modifiers: Vec<f64> = codec::decode(modifiers)?;
        if !modifiers.is_empty()
            && (modifiers.len() != count as usize
                || modifiers
                    .into_iter()
                    .any(|modifier| !(0.0..=1_000_000.0).contains(&modifier)))
        {
            return Err(codec::invalid("invalid noise amplitude modifiers"));
        }
    }
    Ok(())
}
