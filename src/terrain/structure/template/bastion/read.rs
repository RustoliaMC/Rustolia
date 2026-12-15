use super::super::read::{compound, field, int, list, string};
use super::jigsaw::{States, chance, rotations, text};
use super::*;
use crate::nbt::{Limits, read_network};
use crate::terrain::read::{bounded_payload, read_bounded};
use std::path::Path;

const MAX_BYTES: usize = 4 * 1024 * 1024;
fn rules(t: &Compound, registry: &RegistrySnapshot) -> io::Result<Vec<Rule>> {
    let processors = list(field(t, "processors")?)?;
    if processors.is_empty() {
        return Ok(vec![]);
    }
    let [processor] = processors else {
        return Err(invalid("unexpected bastion processor sequence"));
    };
    let processor = compound(processor)?;
    if text(processor, "processor_type")? != "minecraft:rule" {
        return Err(invalid("unknown bastion processor"));
    }
    let mut rules = vec![];
    for r in list(field(processor, "rules")?)? {
        let r = compound(r)?;
        let location = compound(field(r, "location_predicate")?)?;
        let input = compound(field(r, "input_predicate")?)?;
        if text(location, "predicate_type")? != "minecraft:always_true"
            || r.get("block_entity_modifier").is_some()
        {
            return Err(invalid("unsupported bastion location or entity rule"));
        }
        let predicate = match (
            text(input, "predicate_type")?.as_str(),
            r.get("position_predicate"),
        ) {
            ("minecraft:random_block_match", None) => {
                let name = text(input, "block")?;
                if registry.default_block_state(&name).is_none() {
                    return Err(invalid("unknown input block"));
                }
                Predicate::Block {
                    name,
                    chance: chance(input, "probability")?,
                }
            }
            ("minecraft:always_true", Some(pos)) => {
                let pos = compound(pos)?;
                let distance = int(field(pos, "max_dist")?)?;
                if text(pos, "predicate_type")? != "minecraft:axis_aligned_linear_pos"
                    || pos.len() != 3
                    || distance <= 0
                {
                    return Err(invalid("unsupported bastion height rule"));
                }
                Predicate::Height {
                    distance,
                    chance: chance(pos, "max_chance")?,
                }
            }
            _ => return Err(invalid("unknown bastion predicate")),
        };
        let output = registry
            .default_block_state(&text(r, "output_state")?)
            .ok_or_else(|| invalid("unknown bastion replacement"))?;
        rules.push(Rule { predicate, output });
    }
    if rules.len() > 16 {
        return Err(invalid("too many bastion predicates"));
    }
    Ok(rules)
}

impl Shape {
    fn read(t: &Compound, states: &States, registry: &RegistrySnapshot) -> io::Result<Self> {
        let (size, ports, cells) = jigsaw::decode(t, states, false)?;
        let mut containers = HashMap::new();
        for (k, v) in compound(field(t, "containers")?)?.iter() {
            let n = k
                .to_string_lossy()
                .parse::<usize>()
                .map_err(|_| invalid("invalid bastion container index"))?;
            let cell = cells
                .get(n)
                .ok_or_else(|| invalid("missing container block"))?;
            let tag = compound(v)?;
            let block = registry.block_state(cell.states[0]).unwrap();
            let data = match (block.name.as_str(), text(tag, "id")?.as_str()) {
                ("minecraft:chest", "minecraft:chest") => {
                    let name = text(tag, "LootTable")?;
                    let table = [
                        "minecraft:chests/bastion_other",
                        "minecraft:chests/bastion_treasure",
                        "minecraft:chests/bastion_hoglin_stable",
                        "minecraft:chests/bastion_bridge",
                    ]
                    .into_iter()
                    .find(|&t| t == name)
                    .ok_or_else(|| invalid("unknown bastion loot table"))?;
                    Container::Chest(table)
                }
                ("minecraft:spawner", "minecraft:mob_spawner") => Container::Spawner(tag.clone()),
                _ => return Err(invalid("unsupported bastion container")),
            };
            if containers.insert(n, data).is_some() {
                return Err(invalid("repeated bastion container"));
            }
        }
        let mut entities = vec![];
        for tag in list(field(t, "entities")?)? {
            let e = Entity::read(tag, size)?;
            if !matches!(
                text(&e.tag, "id")?.as_str(),
                "minecraft:piglin" | "minecraft:piglin_brute" | "minecraft:hoglin"
            ) || !entities.is_empty()
            {
                return Err(invalid("unsupported bastion entity"));
            }
            entities.push(e);
        }
        Ok(Self {
            size,
            ports,
            cells,
            containers,
            entities,
        })
    }
}

impl BastionCatalog {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        Self::from_bytes(&read_bounded(path, MAX_BYTES)?, registry)
    }

    pub fn from_bytes(bytes: &[u8], registry: &RegistrySnapshot) -> io::Result<Self> {
        let data = bounded_payload(bytes, b"RBST", 1, MAX_BYTES)?;
        let root = read_network(
            data,
            Limits {
                max_bytes: 16 * 1024 * 1024,
                max_depth: 48,
                max_tags: 100_000,
            },
        )
        .map_err(|e| invalid(e.to_string()))?;
        let root = compound(&root)?;
        let states = rotations(root, registry)?;
        let mut processors = HashMap::new();
        for (k, v) in compound(field(root, "rules")?)?.iter() {
            processors.insert(k.to_string_lossy(), rules(compound(v)?, registry)?);
        }
        let mut shapes = HashMap::new();
        for (k, v) in compound(field(root, "shapes")?)?.iter() {
            shapes.insert(
                k.to_string_lossy(),
                Shape::read(compound(v)?, &states, registry)?,
            );
        }
        let mut pools = HashMap::new();
        let mut elements = vec![];
        for (k, v) in compound(field(root, "pools")?)?.iter() {
            let pool = compound(v)?;
            if text(pool, "fallback")? != EMPTY {
                return Err(invalid("unsupported bastion fallback"));
            }
            let mut ids = vec![];
            for t in list(field(pool, "entries")?)? {
                let t = compound(t)?;
                let weight = int(field(t, "weight")?)?;
                let data = compound(field(t, "element")?)?;
                let name = text(data, "location")?;
                let key = match field(data, "processors")? {
                    Tag::Compound(p) if list(field(p, "processors")?)?.is_empty() => EMPTY.into(),
                    tag => string(tag)?,
                };
                if !(1..=5).contains(&weight)
                    || ids.len() + weight as usize > 16
                    || !shapes.contains_key(&name)
                    || !processors.contains_key(&key)
                    || text(data, "projection")? != "rigid"
                    || text(data, "element_type")? != "minecraft:single_pool_element"
                {
                    return Err(invalid("invalid bastion pool element"));
                }
                ids.extend(std::iter::repeat_n(elements.len(), weight as usize));
                elements.push(Element {
                    name,
                    processors: key,
                    data: data.clone(),
                });
            }
            pools.insert(k.to_string_lossy(), ids);
        }
        if pools.len() != 61
            || elements.len() != 176
            || shapes.len() != 167
            || processors.len() != 13
            || pools.get(EMPTY).is_none_or(|v| !v.is_empty())
            || pools.get(STARTS).is_none_or(|v| v.len() != 4)
            || shapes
                .values()
                .flat_map(|s| &s.ports)
                .any(|p| !pools.contains_key(&p.pool))
        {
            return Err(invalid("incomplete bastion catalog"));
        }
        Ok(Self {
            pools,
            elements,
            shapes,
            rules: processors,
        })
    }
}
