use super::*;
use crate::random::PositionalRandomFactory;

impl Piece<'_> {
    pub(super) fn ruin_height(&self, world: &World<'_>) -> io::Result<i32> {
        let [x, _, z] = self.origin;
        let height = world.height(x, z, true)?;
        let [x0, _, z0, x1, _, z1] = self.bounds();
        let top = height - 1;
        let mut area = 0;
        let mut min = 512;
        for z in z0..=z1 {
            for x in x0..=x1 {
                let mut y = top;
                while y > -63 {
                    let p = [x, y, z];
                    if !world.meta(p)?.is_air
                        && !matches!(
                            world.fluid(p)?,
                            Some("minecraft:water" | "minecraft:flowing_water")
                        )
                        && !matches!(
                            world.state(p)?.name.as_str(),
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
