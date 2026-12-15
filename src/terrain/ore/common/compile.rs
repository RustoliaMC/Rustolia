use super::*;
use crate::registry::RegistrySnapshot;
use crate::terrain::ore::compile::block_id;
use crate::terrain::read::{decode_snapshot, int, list, read_snapshot, text};
use serde_json::Value;
use std::path::Path;

impl TerrainDecorator {
    pub fn load(
        path: impl AsRef<Path>,
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        Self::from_bytes(&read_snapshot(path)?, registry, preset, seed)
    }

    pub fn from_bytes(
        bytes: &[u8],
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        let root = decode_snapshot(bytes, b"RDEC")?;
        Self::compile(&root, registry, preset, seed, Profile::Mixed)
    }

    pub(in crate::terrain::ore) fn compile(
        root: &Value,
        registry: &RegistrySnapshot,
        preset: BiomePreset,
        seed: i64,
        profile: Profile,
    ) -> io::Result<Self> {
        let mut inner = OreDecorator::compile(root, registry, preset, seed, profile)?;
        let ids = root["solid_states"]
            .as_array()
            .filter(|ids| !ids.is_empty() && ids.len() <= inner.states.len())
            .ok_or_else(|| invalid("invalid solid state list"))?;
        for id in ids {
            let meta = inner
                .states
                .get_mut(int(id)? as usize)
                .ok_or_else(|| invalid("unknown solid state"))?;
            if std::mem::replace(&mut meta.legacy_solid, true) {
                return Err(invalid("duplicate solid state"));
            }
        }
        Ok(Self(inner))
    }
}

fn blocks(v: &Value, registry: &RegistrySnapshot) -> io::Result<Vec<u32>> {
    let names = if v.is_string() {
        std::slice::from_ref(v)
    } else {
        list(v)?
    };
    if names.is_empty() {
        return Err(invalid("expected a block set"));
    }
    names
        .iter()
        .map(|name| block_id(registry, text(name)?))
        .collect()
}

impl Spring {
    pub(in crate::terrain::ore) fn read(
        def: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        let state = &def["state"];
        let name = text(&state["id"])?;
        if !matches!(name, "minecraft:water" | "minecraft:lava")
            || state["properties"]["falling"] != "true"
        {
            return Err(invalid("unsupported spring fluid"));
        }
        let state = registry
            .default_block_state(name)
            .ok_or_else(|| invalid("unknown spring block"))?;
        let below = match def.get("requires_block_below") {
            Some(v) => v
                .as_bool()
                .ok_or_else(|| invalid("invalid spring support flag"))?,
            None => true,
        };
        let rock_count = def.get("rock_count").map(int).transpose()?.unwrap_or(4) as usize;
        let hole_count = def.get("hole_count").map(int).transpose()?.unwrap_or(1) as usize;
        if rock_count > 5 || hole_count > 5 || rock_count + hole_count > 5 {
            return Err(invalid("invalid spring neighbor counts"));
        }
        Ok(Self {
            state,
            below,
            rock_count,
            hole_count,
            valid: blocks(&def["valid_blocks"], registry)?,
        })
    }
}

impl Predicate {
    pub(in crate::terrain::ore) fn well(
        v: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        let [surface, volume] = list(&v["predicates"])? else {
            return Err(invalid("missing desert well predicates"));
        };
        let sand = block_id(registry, "minecraft:sand")?;
        let air = &volume["match"]["predicate"];
        if v["type"] != "minecraft:all_of"
            || !matches!(Self::read(surface,registry,0)?,Self::Block(0,blocks) if blocks==[sand])
            || volume["type"] != "minecraft:volume_match"
            || volume["min"] != serde_json::json!([-2, -2, -2])
            || volume["max"] != serde_json::json!([2, -1, 2])
            || volume["match"]["type"] != "minecraft:not"
            || air["type"] != "minecraft:matching_block_tag"
            || air["tag"] != "minecraft:air"
        {
            return Err(invalid("unsupported desert well base"));
        }
        Ok(Self::WellBase(sand))
    }

    pub(in crate::terrain::ore) fn read(
        v: &Value,
        registry: &RegistrySnapshot,
        depth: u8,
    ) -> io::Result<Self> {
        if depth >= 16 {
            return Err(invalid("too many nested disk predicates"));
        }
        let dy = if let Some(offset) = v.get("offset") {
            match list(offset)? {
                [x, y, z] if x == 0 && z == 0 && (-1..=1).contains(&int(y)?) => int(y)?,
                _ => return Err(invalid("unsupported disk predicate offset")),
            }
        } else {
            0
        };
        let nested = |p| Self::read(p, registry, depth + 1);
        Ok(match text(&v["type"])? {
            "minecraft:matching_blocks" => Self::Block(dy, blocks(&v["blocks"], registry)?),
            "minecraft:matching_fluids" if v["fluids"] == "minecraft:water" => Self::Water(dy),
            "minecraft:solid" => Self::Solid(dy),
            "minecraft:not" if dy == 0 => Self::Not(Box::new(nested(&v["predicate"])?)),
            "minecraft:any_of" if dy == 0 => Self::Any(
                list(&v["predicates"])?
                    .iter()
                    .map(nested)
                    .collect::<io::Result<_>>()?,
            ),
            _ => return Err(invalid("unsupported disk predicate")),
        })
    }
}

pub(in crate::terrain::ore) fn state(v: &Value, registry: &RegistrySnapshot) -> io::Result<u32> {
    if v.is_string() {
        return registry
            .default_block_state(text(v)?)
            .ok_or_else(|| invalid("unknown terrain block state"));
    }
    let mut pairs = vec![];
    if let Some(properties) = v.get("properties") {
        for (key, value) in properties
            .as_object()
            .ok_or_else(|| invalid("invalid disk properties"))?
        {
            pairs.push((
                key.as_str(),
                value
                    .as_str()
                    .ok_or_else(|| invalid("invalid disk property"))?,
            ));
        }
    }
    registry
        .block_state_id(text(&v["id"])?, &pairs)
        .ok_or_else(|| invalid("unknown disk state"))
}

impl Disk {
    pub(in crate::terrain::ore) fn read(
        def: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        let provider = &def["state_provider"];
        let mut rules = vec![];
        let fallback = if provider["type"] == "minecraft:rule_based" {
            for rule in list(&provider["rules"])? {
                rules.push((
                    Predicate::read(&rule["if_true"], registry, 0)?,
                    state(&rule["then"], registry)?,
                ));
            }
            state(&provider["fallback"], registry)?
        } else {
            state(provider, registry)?
        };
        let radius = &def["radius"];
        let min_radius = int(&radius["min_inclusive"])?;
        let max_radius = int(&radius["max_inclusive"])?;
        let half_height = int(&def["half_height"])?;
        if radius["type"] != "minecraft:uniform"
            || !(0..=8).contains(&min_radius)
            || !(min_radius..=8).contains(&max_radius)
            || !(0..=4).contains(&half_height)
        {
            return Err(invalid("unsupported disk dimensions"));
        }
        let target = Predicate::read(&def["target"], registry, 0)?;
        Ok(Self {
            min_radius,
            max_radius,
            half_height,
            fallback,
            rules,
            target,
        })
    }
}
