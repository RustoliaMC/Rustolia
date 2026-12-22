use super::super::read::{decode_snapshot_version, float, int, invalid, list, read_snapshot, text};
use super::spread::Reduction;
use super::*;
use crate::registry::RegistrySnapshot;
use serde_json::Value;
use std::io;
use std::path::Path;

impl StructureCatalog {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        Self::from_bytes(&read_snapshot(path)?, registry)
    }

    // Keep the compiled biome masks and decoration indices of referenced
    // structures, but take membership, order and placement from the winning set.
    pub(crate) fn apply_structure_sets(
        &mut self,
        overrides: &BTreeMap<String, crate::generation::datapack::StructureSet>,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        if overrides.is_empty() {
            return Ok(());
        }
        for preset in &mut self.presets {
            for set in &mut preset.sets {
                let Some(def) = overrides.get(&set.name) else { continue };
                let mut entries = Vec::with_capacity(def.structures.len());
                let mut total = 0i32;
                for weighted in &def.structures {
                    let original = set.entries.iter().find(|e| e.name == weighted.structure)
                        .ok_or_else(|| invalid(format!(
                            "unsupported structure {} in {}", weighted.structure, set.name
                        )))?;
                    let weight = i32::try_from(weighted.weight)
                        .map_err(|_| invalid("structure weight overflow"))?;
                    total = total.checked_add(weight)
                        .ok_or_else(|| invalid("structure weight overflow"))?;
                    entries.push(StructureEntry {
                        name: original.name.clone(),
                        weight,
                        step: original.step,
                        index: original.index,
                        biomes: original.biomes.clone(),
                    });
                }
                let p = &def.placement;
                set.offset = locate_offset(p)?;
                set.placement = match text(&p["type"])? {
                    "minecraft:random_spread" => Placement::Spread(spread(p, int(&p["salt"])?)?),
                    "minecraft:concentric_rings" if set.name == "minecraft:strongholds" => {
                        let Placement::Rings(original) = &set.placement else {
                            return Err(invalid("missing stronghold placement"));
                        };
                        let preferred = match p.get("preferred_biomes") {
                            None => original.preferred.clone(),
                            Some(Value::String(tag)) if tag.starts_with('#') => {
                                let mut ids = registry.tag_ids("minecraft:worldgen/biome", &tag[1..])?
                                    .ok_or_else(|| invalid("unknown preferred biome tag"))?;
                                ids.sort_unstable();
                                ids
                            }
                            Some(id @ Value::String(_)) => biomes(&serde_json::json!([id]), registry)?,
                            Some(ids) => biomes(ids, registry)?,
                        };
                        Placement::Rings(Rings {
                            distance: bounded(&p["distance"], 0, 1023)?,
                            spread: bounded(&p["spread"], 1, 1023)?,
                            count: bounded(&p["count"], 1, 4095)?,
                            preferred,
                        })
                    }
                    _ => return Err(invalid("unsupported structure set placement")),
                };
                set.entries = entries;
            }
            validate_exclusions(&preset.sets)?;
        }
        Ok(())
    }

    pub fn from_bytes(bytes: &[u8], registry: &RegistrySnapshot) -> io::Result<Self> {
        let root = decode_snapshot_version(bytes, b"RSTR", 2)?;
        let compile = |key: &str| preset(&root[key], registry);
        Ok(Self {
            presets: [
                compile("minecraft:nether")?,
                compile("minecraft:overworld")?,
                compile("minecraft:large_biomes")?,
                compile("minecraft:amplified")?,
                compile("minecraft:end")?,
            ],
            buried_salt: int(&root["buried_treasure_salt"])?,
            temples: None,
            templates: None,
            ruins: None,
            fossils: None,
            cities: None,
            fortresses: None,
            villages: None,
            trial_chambers: None,
            outposts: None,
            camps: None,
            ancient_cities: None,
            trail_ruins: None,
            bastions: None,
            monument_biomes: None,
            mineshafts: None,
            mansions: None,
        })
    }
}

fn preset(v: &Value, registry: &RegistrySnapshot) -> io::Result<Preset> {
    let spawn = list(&v["spawn"])?
        .iter()
        .map(spawn_point)
        .collect::<io::Result<_>>()?;
    let mut sets = Vec::new();
    for row in list(&v["sets"])? {
        let name = text(&row["name"])?;
        if sets.iter().any(|s: &StructureSet| s.name == name) {
            return Err(invalid("duplicate structure set"));
        }
        let mut entries = Vec::new();
        let mut total = 0i32;
        for entry in list(&row["structures"])? {
            let weight = bounded(&entry["weight"], 1, i32::MAX)?;
            total = total
                .checked_add(weight)
                .ok_or_else(|| invalid("structure weight overflow"))?;
            entries.push(StructureEntry {
                name: text(&entry["structure"])?.to_owned(),
                weight,
                step: bounded(&entry["step"], 0, 10)?,
                index: bounded(&entry["index"], 0, 9999)?,
                biomes: biomes(&entry["biomes"], registry)?,
            });
        }
        if entries.is_empty() {
            return Err(invalid("empty structure set"));
        }
        let p = &row["placement"];
        let offset = locate_offset(p)?;
        let placement = match text(&p["type"])? {
            "minecraft:random_spread" => Placement::Spread(spread(p, int(&row["original_salt"])?)?),
            "minecraft:concentric_rings"
                if name == "minecraft:strongholds"
                    && p.get("frequency").is_none()
                    && p.get("exclusion_zone").is_none() =>
            {
                Placement::Rings(Rings {
                    distance: bounded(&p["distance"], 0, 1023)?,
                    spread: bounded(&p["spread"], 1, 1023)?,
                    count: bounded(&p["count"], 1, 4095)?,
                    preferred: biomes(&row["preferred"], registry)?,
                })
            }
            "minecraft:dimension_origin" => Placement::Origin,
            name => return Err(invalid(format!("unsupported structure placement {name}"))),
        };
        sets.push(StructureSet {
            name: name.to_owned(),
            entries,
            offset,
            placement,
        });
    }
    if sets.is_empty() {
        return Err(invalid("missing structure sets"));
    }
    validate_exclusions(&sets)?;
    Ok(Preset {
        sets,
        spawn,
        excluded: vec![],
        fixed_biome: None,
    })
}

fn validate_exclusions(sets: &[StructureSet]) -> io::Result<()> {
    for set in sets {
        if let Placement::Spread(Spread {
            exclusion: Some((other, _)),
            ..
        }) = &set.placement
            && !sets.iter().any(|s| {
                s.name == *other
                    && matches!(
                        s.placement,
                        Placement::Spread(Spread {
                            exclusion: None,
                            ..
                        })
                    )
            })
        {
            return Err(invalid("missing or nested structure exclusion"));
        }
    }
    Ok(())
}

fn locate_offset(p: &Value) -> io::Result<[i32; 3]> {
    Ok(match p.get("locate_offset") {
        None => [0; 3],
        Some(v) => {
            let [x, y, z] = list(v)? else {
                return Err(invalid("invalid structure offset"));
            };
            [
                bounded(x, -16, 16)?,
                bounded(y, -16, 16)?,
                bounded(z, -16, 16)?,
            ]
        }
    })
}

fn bounded(v: &Value, min: i32, max: i32) -> io::Result<i32> {
    let n = int(v)?;
    if (min..=max).contains(&n) {
        Ok(n)
    } else {
        Err(invalid("invalid structure parameter"))
    }
}

fn spawn_point(v: &Value) -> io::Result<Vec<(usize, Parameter)>> {
    let parameters = v
        .as_object()
        .filter(|v| !v.is_empty() && v.len() <= 5)
        .ok_or_else(|| invalid("invalid spawn target"))?;
    let mut point = Vec::new();
    for (name, range) in parameters {
        let key = name
            .strip_prefix("minecraft:overworld/")
            .or_else(|| name.strip_prefix("minecraft:overworld_large_biomes/"));
        let axis = match key {
            Some("temperature") => 0,
            Some("vegetation") => 1,
            Some("continents") => 2,
            Some("erosion") => 3,
            Some("ridges") => 5,
            _ => return Err(invalid("unknown spawn axis")),
        };
        let (min, max) = if range.is_number() {
            (range, range)
        } else {
            let [min, max] = list(range)? else {
                return Err(invalid("invalid spawn range"));
            };
            (min, max)
        };
        point.push((axis, Parameter::span(float(min)?, float(max)?)?));
    }
    Ok(point)
}

fn biomes(v: &Value, registry: &RegistrySnapshot) -> io::Result<Vec<u32>> {
    let mut ids = list(v)?
        .iter()
        .map(|k| {
            registry
                .id("minecraft:worldgen/biome", text(k)?)
                .ok_or_else(|| invalid("unknown structure biome"))
        })
        .collect::<io::Result<Vec<_>>>()?;
    ids.sort_unstable();
    if ids.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(invalid("duplicate structure biome"));
    }
    Ok(ids)
}

fn spread(v: &Value, original_salt: i32) -> io::Result<Spread> {
    let spacing = bounded(&v["spacing"], 1, 4096)?;
    let separation = bounded(&v["separation"], 0, spacing - 1)?;
    let triangular = match v.get("spread_type").map(Value::as_str) {
        None | Some(Some("linear")) => false,
        Some(Some("triangular")) => true,
        _ => return Err(invalid("unknown structure spread")),
    };
    let frequency = v.get("frequency").map(float).transpose()?.unwrap_or(1.);
    if !(0.0..=1.0).contains(&frequency) {
        return Err(invalid("invalid structure frequency"));
    }
    let reducer = match v.get("frequency_reduction_method").map(Value::as_str) {
        None | Some(Some("default")) => Reduction::Default,
        Some(Some("legacy_type_1")) => Reduction::Outpost,
        Some(Some("legacy_type_2")) => Reduction::Treasure,
        Some(Some("legacy_type_3")) => Reduction::Mineshaft,
        _ => return Err(invalid("unknown frequency reducer")),
    };
    let exclusion = match v.get("exclusion_zone") {
        None => None,
        Some(z) => Some((
            text(&z["other_set"])?.to_owned(),
            bounded(&z["chunk_count"], 1, 16)?,
        )),
    };
    Ok(Spread {
        spacing,
        separation,
        triangular,
        salt: int(&v["salt"])?,
        original_salt,
        frequency,
        reducer,
        exclusion,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn invalid_spacing_frequency_and_axis_are_rejected() {
        assert!(spread(&json!({"spacing":3, "separation":3, "salt":0}), 0).is_err());
        assert!(
            spread(
                &json!({"spacing":1, "separation":0, "salt":0, "frequency":1.1}),
                0
            )
            .is_err()
        );
        assert!(spawn_point(&json!({"minecraft:overworld/unknown": [-1,1]})).is_err());
        assert!(spawn_point(&json!({"minecraft:overworld/erosion": [1,-1]})).is_err());
    }
}
