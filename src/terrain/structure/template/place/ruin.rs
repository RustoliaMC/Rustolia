use super::*;
use crate::random::PositionalRandomFactory;

impl World<'_> {
    pub(super) fn ruin_height(&self, [x, _, z]: Pos, bounds: [i32; 6]) -> io::Result<i32> {
        // OceanRuinPiece queries OCEAN_FLOOR_WG at the origin. A previous
        // layer can add gravel there, but only the depth scan sees that write.
        let height = match self.ruin_floor {
            Some(floor) => floor(x, z)
                .filter(|y| (-64..=320).contains(y))
                .ok_or_else(|| invalid("missing or invalid ocean ruin generation floor"))?,
            None => self.height(x, z, true)?,
        };
        let [x0, _, z0, x1, _, z1] = bounds;
        let top = height - 1;
        let mut area = 0;
        let mut min = 512;
        for z in z0..=z1 {
            for x in x0..=x1 {
                let mut y = top;
                while y > -63 {
                    let p = [x, y, z];
                    if !self.meta(p)?.is_air
                        && !matches!(
                            self.fluid(p)?,
                            Some("minecraft:water" | "minecraft:flowing_water")
                        )
                        && !matches!(
                            self.state(p)?.name.as_str(),
                            "minecraft:ice"
                                | "minecraft:packed_ice"
                                | "minecraft:blue_ice"
                                | "minecraft:frosted_ice"
                        )
                    {
                        break;
                    }
                    y -= 1;
                }
                min = min.min(y);
                if y < top - 2 {
                    area += 1;
                }
            }
        }
        Ok(if top - min > 2 && area > x1 - x0 - 2 {
            min + 1
        } else {
            height
        })
    }
}

impl Piece<'_> {
    /// CappedProcessor.evaluatesEntirePieceState is true. Generate the
    /// shuffled replacement set before clipping to the current chunk.
    pub(super) fn process_ruin(
        &self,
        kind: TemplateKind,
        world: &World<'_>,
    ) -> io::Result<Vec<Option<u32>>> {
        let Some(layer) = self.ruin else {
            return Ok(Vec::new());
        };
        let mut filtered = Vec::new();
        let blocks = &self.template.blocks;
        let mut resolved = vec![None; blocks.len()];
        for (i, b) in blocks.iter().enumerate() {
            if b.marker.is_some() {
                continue;
            }
            let state = self.template.palettes[0][b.state][self.rotation];
            let def = world
                .registry
                .block_state(state)
                .ok_or_else(|| invalid("unknown ocean ruin state"))?;
            let [x, y, z] = self.transform(b.pos);
            if def.name != "minecraft:air"
                && LegacyRandomSource::new(position_seed(x, y, z)).next_float() <= layer.integrity
            {
                resolved[i] = Some(state);
                filtered.push(i);
            }
        }
        let [x, y, z] = self.transform([0; 3]);
        let mut rng = LegacyRandomSource::new(world.seed)
            .fork_positional()
            .at(x, y, z);
        for n in (2..=filtered.len()).rev() {
            filtered.swap(n - 1, rng.next_bounded(n as i32) as usize);
        }
        let (candidate, output) = if kind == TemplateKind::ColdRuin {
            ("minecraft:gravel", "minecraft:suspicious_gravel")
        } else {
            ("minecraft:sand", "minecraft:suspicious_sand")
        };
        let replacement = world
            .registry
            .default_block_state(output)
            .ok_or_else(|| invalid("missing suspicious block"))?;
        let mut remaining = 5;
        for i in filtered {
            let state = resolved[i].unwrap();
            if world.registry.block_state(state).unwrap().name == candidate {
                resolved[i] = Some(replacement);
                remaining -= 1;
                if remaining == 0 {
                    break;
                }
            }
        }
        Ok(resolved)
    }

    pub(super) fn ruin_marker(
        &self,
        marker: Marker,
        pos: Pos,
        rng: &mut impl RandomSource,
        world: &mut World<'_>,
    ) -> io::Result<()> {
        match marker {
            Marker::RuinChest => {
                let wet = matches!(
                    world.fluid(pos)?,
                    Some("minecraft:water" | "minecraft:flowing_water")
                );
                let id = world
                    .registry
                    .block_state_id(
                        "minecraft:chest",
                        &[
                            ("facing", "north"),
                            ("type", "single"),
                            ("waterlogged", if wet { "true" } else { "false" }),
                        ],
                    )
                    .ok_or_else(|| invalid("missing underwater chest"))?;
                world.set(pos, id);
                let loot_table = if self.ruin.unwrap().large {
                    "minecraft:chests/underwater_ruin_big"
                } else {
                    "minecraft:chests/underwater_ruin_small"
                };
                let data = GeneratedChest {
                    pos,
                    loot_table,
                    loot_seed: rng.next_long(),
                }
                .to_nbt();
                world.entities.insert(
                    pos,
                    TemplateBlockEntity {
                        pos,
                        block: "minecraft:chest".into(),
                        data,
                    },
                );
            }
            Marker::Drowned => {
                let id = if pos[1] > 63 {
                    world.air
                } else {
                    world
                        .registry
                        .default_block_state("minecraft:water")
                        .ok_or_else(|| invalid("missing water"))?
                };
                world.set(pos, id);
                let spawn = StructureSpawn {
                    id: "minecraft:drowned",
                    block: pos,
                };
                world.spawns.push((pos, spawn.request_nbt()));
            }
            _ => return Err(invalid("unexpected ocean ruin data marker")),
        }
        Ok(())
    }
}

pub(super) fn archaeology(kind: TemplateKind, pos: Pos, world: &mut World<'_>) -> io::Result<()> {
    let [x, y, z] = pos;
    let loot_table = if kind == TemplateKind::ColdRuin {
        "minecraft:archaeology/ocean_ruin_cold"
    } else {
        "minecraft:archaeology/ocean_ruin_warm"
    };
    let data = TempleContainer {
        pos,
        id: "minecraft:brushable_block",
        loot_table,
        loot_seed: LegacyRandomSource::new(position_seed(x, y, z)).next_long(),
    }
    .to_nbt();
    world.entities.insert(
        pos,
        TemplateBlockEntity {
            pos,
            block: world.state(pos)?.name.clone(),
            data,
        },
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cold_ruin_layers_keep_the_generation_floor_but_scan_live_depth() {
        let registry = crate::registry::heightmap_registry();
        let stone = registry.default_block_state("minecraft:stone").unwrap();
        let water = registry.default_block_state("minecraft:water").unwrap();
        let read = |[_, y, _]: Pos| if y < 57 { stone } else { water };
        let origin = [16_336, 90, 16_320];
        let bounds = [16_330, 90, 16_320, 16_336, 96, 16_325];
        let floor = |x, z| ((x, z) == (origin[0], origin[2])).then_some(57);
        let mut world = World::new(&registry, &read, 12345).unwrap();

        // At chunk (1021, 1020) the cracked layer puts a solid at Y 57.
        // Without a generation floor the legacy path sees the higher surface.
        world.set([origin[0], 57, origin[2]], stone);
        assert_eq!(world.ruin_height(origin, bounds).unwrap(), 58);
        world.ruin_floor = Some(&floor);
        assert_eq!(world.ruin_height(origin, bounds).unwrap(), 57);

        // Five live, three-block depressions exceed this footprint's threshold.
        for x in 16_330..16_335 {
            for y in 54..=56 {
                world.set([x, y, origin[2]], water);
            }
        }
        assert_eq!(world.ruin_height(origin, bounds).unwrap(), 54);
        world.ruin_floor = Some(&|_, _| None);
        assert!(world.ruin_height(origin, bounds).is_err());
    }
}
