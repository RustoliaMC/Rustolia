//! MiscOverworldPlacements.SULFUR_POOL is a sequence. Even if its final
//! wet sulfur placement fails, the lake and its scheduled ticks remain.
use super::*;
use crate::nbt::{self, Compound, Tag};
use crate::terrain::weather::{Temperature, Weather};

const POTENT: &str = "minecraft:potent_sulfur";

pub(in crate::terrain::ore) struct Pool {
    lake: Lake,
    sulfur: u32,
    water: u32,
    wet: u32,
    entity: Compound,
    ice: u32,
    temperature: Temperature,
    climates: Vec<Weather>,
}

impl Pool {
    pub(in crate::terrain::ore) fn read(
        row: &Value,
        root: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<(Count, Placement, Feature)> {
        let [count, square, range, solid, scan, offset, substrate, biome] =
            list(&row["placement"])?
        else {
            return Err(invalid("missing sulfur pool placement"));
        };
        if row["definition"]["type"] != "minecraft:sequence"
            || !matches!(Count::read(count)?, Count::Fixed(256))
            || square["type"] != "minecraft:in_square"
            || range["type"] != "minecraft:height_range"
            || range["height"]["type"] != "minecraft:uniform"
            || range["height"]["min_inclusive"]["above_bottom"] != 0
            || range["height"]["max_inclusive"]["absolute"] != 256
            || solid["type"] != "minecraft:block_predicate_filter"
            || scan["type"] != "minecraft:environment_scan"
            || scan["direction_of_search"] != "up"
            || scan["max_steps"] != 32
            || offset["type"] != "minecraft:offset"
            || offset["y"] != -1
            || substrate["type"] != "minecraft:block_predicate_filter"
            || biome["type"] != "minecraft:biome"
        {
            return Err(invalid("unsupported sulfur pool placement"));
        }
        let pool = Self {
            lake: Lake::materials(
                root,
                registry,
                "minecraft:water",
                "minecraft:sulfur",
                Some(block_id(registry, "minecraft:sulfur_spike")?),
            )?,
            sulfur: block_id(registry, "minecraft:sulfur")?,
            water: state(registry, "minecraft:water")?,
            wet: registry
                .block_state_id(POTENT, &[("potent_sulfur_state", "wet")])
                .ok_or_else(|| invalid("missing wet sulfur state"))?,
            entity: read_entity(&root["potent_sulfur"], POTENT)?,
            ice: state(registry, "minecraft:ice")?,
            temperature: Temperature::new(),
            climates: registry
                .entries(BIOMES)
                .ok_or_else(|| invalid("missing sulfur pool biome data"))?
                .iter()
                .map(|name| Weather::read(&root["temperatures"][name]))
                .collect::<io::Result<_>>()?,
        };
        Ok((
            Count::Fixed(256),
            Placement::Range(Height {
                low: -64,
                high: 256,
                plateau: None,
            }),
            Feature::SulfurPool(Box::new(pool)),
        ))
    }

    pub(in crate::terrain::ore) fn place(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        pos @ [x, y, z]: Pos,
        biomes: &[bool],
    ) -> bool {
        if !grid.state(pos).legacy_solid {
            return false;
        }
        let Some(ceiling) = (y..=y + 32).find(|&yy| grid.state([x, yy, z]).plant.air_tag) else {
            return false;
        };
        let y = ceiling - 1;
        let pos = [x, y, z];
        if grid.state(pos).block != self.sulfur
            || !biomes[grid.biome(pos)]
            || !self.lake.place(grid, random, pos)
        {
            return false;
        }
        // LakeFeature checks water temperature in every column before
        // running the second child. A pool may straddle a biome boundary.
        for xx in x - 8..x + 8 {
            for zz in z - 8..z + 8 {
                let cell = [xx, y, zz];
                if grid.state_id(cell) == self.water
                    && self.temperature.at_height(
                        cell,
                        grid.sea_level,
                        &self.climates[grid.biome(cell)],
                    ) < 0.15
                {
                    grid.set(cell, self.ice);
                }
            }
        }
        for yy in (y - 4..=y).rev() {
            let p = [x, yy, z];
            if grid.state(p).legacy_solid && grid.state([x, yy + 1, z]).water {
                grid.set(p, self.wet);
                set_entity(grid, p, POTENT, &self.entity);
                return true;
            }
        }
        false
    }
}

pub(in crate::terrain::ore) fn read_entity(raw: &Value, block: &str) -> io::Result<Compound> {
    let raw = raw
        .as_str()
        .ok_or_else(|| invalid("missing spring entity encoding"))?;
    if !raw.is_ascii() || raw.len() % 2 != 0 || raw.len() > 131072 {
        return Err(invalid("invalid spring entity length"));
    }
    let bytes = (0..raw.len())
        .step_by(2)
        .map(|i| {
            u8::from_str_radix(&raw[i..i + 2], 16)
                .map_err(|_| invalid("invalid spring entity encoding"))
        })
        .collect::<io::Result<Vec<_>>>()?;
    let Ok(Tag::Compound(nbt)) = nbt::read_network(&bytes, nbt::Limits::default()) else {
        return Err(invalid("invalid spring entity tag"));
    };
    if !matches!(nbt.get("id"),Some(Tag::String(id)) if *id==block) {
        return Err(invalid("spring block entity id mismatch"));
    }
    Ok(nbt)
}

pub(in crate::terrain::ore) fn set_entity(grid: &mut Grid, pos: Pos, block: &str, tag: &Compound) {
    let mut data = tag.clone();
    for (key, n) in ["x", "y", "z"].into_iter().zip(pos) {
        data.insert(key, Tag::Int(n));
    }
    grid.room_entities.retain(|e| e.pos != pos);
    grid.room_entities.push(TemplateBlockEntity {
        pos,
        block: block.to_owned(),
        data,
    });
}
