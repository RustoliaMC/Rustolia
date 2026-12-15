use super::*;
use crate::terrain::weather::{Temperature, Weather};

struct Climate {
    weather: Weather,
    precipitation: bool,
}

struct Support {
    can_hold: bool,
    snowy: Option<u32>,
}

pub(in crate::terrain::ore) struct Snow {
    climate: Vec<Climate>,
    temperature: Temperature,
    support: Vec<Support>,
    still_water: u32,
    layer_block: u32,
    layer_state: u32,
    ice: u32,
}

impl Snow {
    pub(super) fn read(root: &Value, registry: &RegistrySnapshot) -> io::Result<Self> {
        let mut climate = vec![];
        for name in registry
            .entries(BIOMES)
            .ok_or_else(|| invalid("missing frost biomes"))?
        {
            let value = &root["temperatures"][name];
            climate.push(Climate {
                weather: Weather::read(value)?,
                precipitation: value["precipitation"]
                    .as_bool()
                    .ok_or_else(|| invalid("missing precipitation flag"))?,
            });
        }
        let deny = tag(root, registry, "minecraft:cannot_support_snow_layer")?;
        let allow = tag(root, registry, "minecraft:support_override_snow_layer")?;
        let layer_block = block_id(registry, "minecraft:snow")?;
        let mut support = Vec::with_capacity(registry.block_states().len());
        for (id, s) in registry.block_states().iter().enumerate() {
            let block = block_id(registry, &s.name)?;
            let meta = registry
                .block_metadata(id as u32)
                .ok_or_else(|| invalid("missing frost metadata"))?;
            let full_snow =
                block == layer_block && s.pairs().any(|(k, v)| k == "layers" && v == "8");
            let can_hold = !deny.contains(&block)
                && (allow.contains(&block)
                    || meta.full_collision
                    || meta.sturdy_faces & 2 != 0
                    || full_snow);
            let snowy = if s.pairs().any(|(k, _)| k == "snowy") {
                let props = s
                    .pairs()
                    .map(|(k, v)| (k, if k == "snowy" { "true" } else { v }))
                    .collect::<Vec<_>>();
                Some(
                    registry
                        .block_state_id(&s.name, &props)
                        .ok_or_else(|| invalid("missing snowy state"))?,
                )
            } else {
                None
            };
            support.push(Support { can_hold, snowy });
        }
        Ok(Self {
            climate,
            temperature: Temperature::new(),
            support,
            layer_block,
            still_water: state(registry, "minecraft:water")?,
            layer_state: state(registry, "minecraft:snow")?,
            ice: state(registry, "minecraft:ice")?,
        })
    }

    pub(super) fn place(&self, grid: &mut Grid, [x0, _, z0]: Pos) -> bool {
        // WorldGenRegion reports zero block light before initial lighting.
        for x in x0..x0 + 16 {
            for z in z0..z0 + 16 {
                let y = grid.motion_blocking(x, z);
                let top = [x, y, z];
                let below = [x, y - 1, z];
                let Some((index, cell)) = grid.index(below) else {
                    continue;
                };
                let climate = &self.climate[grid.biome(top)];
                let sea_level = grid.sea_level;
                let cold =
                    |pos| self.temperature.at_height(pos, sea_level, &climate.weather) < 0.15;
                let mut state = grid.chunks[index].cells.states[cell];
                if state == self.still_water && cold(below) {
                    grid.set(below, self.ice);
                    state = self.ice;
                }
                let support = &self.support[state as usize];
                if climate.precipitation
                    && grid.index(top).is_some()
                    && cold(top)
                    && support.can_hold
                    && (grid.air(top) || grid.state(top).block == self.layer_block)
                {
                    grid.set(top, self.layer_state);
                    if let Some(snowy) = support.snowy {
                        grid.set(below, snowy);
                    }
                }
            }
        }
        true
    }
}
