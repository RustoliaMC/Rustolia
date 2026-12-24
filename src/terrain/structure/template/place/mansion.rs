//! Marker chests are created after each template's shape pass. Pillar
//! foundations are filled once after all pieces touching this chunk.
use super::*;

impl TemplateStart<'_> {
    pub(in crate::terrain) fn place_mansion(
        &self,
        registry: &RegistrySnapshot,
        chunk: ChunkPos,
        read: impl Fn(Pos) -> u32,
    ) -> io::Result<TemplateSlice> {
        self.place_mansion_transformed(registry, chunk, read, None)
    }

    pub(in crate::terrain) fn place_mansion_transformed(
        &self,
        registry: &RegistrySnapshot,
        chunk: ChunkPos,
        read: impl Fn(Pos) -> u32,
        placement: Option<crate::terrain::structure::PlacementScope>,
    ) -> io::Result<TemplateSlice> {
        let mut world = World::new(registry, &read, self.seed)?;
        world.placement = placement;
        let mut rng = WorldgenRandom::new(XoroshiroRandomSource::new(0));
        let decoration = rng.set_decoration_seed(self.seed, chunk.x << 4, chunk.z << 4);
        rng.set_feature_seed(decoration, self.index, self.step);
        let mut lowest = i32::MAX;
        let mut boxes = Vec::new();
        for piece in &self.pieces {
            let bounds = piece.bounds();
            let [a, b, c, d, e, f] = bounds;
            lowest = lowest.min(b);
            if (a >> 4..=d >> 4).contains(&chunk.x)
                && (c >> 4..=f >> 4).contains(&chunk.z)
                && b <= 319
                && e >= -63
            {
                let mut piece = piece.clone();
                piece.place(self.kind, chunk, &mut rng, &mut world)?;
                boxes.push(bounds);
            }
        }
        world.placement = None;
        if lowest < 320 {
            let stone = registry
                .default_block_state("minecraft:cobblestone")
                .ok_or_else(|| invalid("missing mansion foundation"))?;
            for x in chunk.x << 4..(chunk.x + 1) << 4 {
                for z in chunk.z << 4..(chunk.z + 1) << 4 {
                    if world.meta([x, lowest, z])?.is_air
                        || !boxes.iter().any(|&[a, b, c, d, _, f]| {
                            b == lowest && (a..=d).contains(&x) && (c..=f).contains(&z)
                        })
                    {
                        continue;
                    }
                    for y in (-63..lowest).rev() {
                        let pos = [x, y, z];
                        if !world.meta(pos)?.is_air
                            && !matches!(
                                world.state(pos)?.name.as_str(),
                                "minecraft:water" | "minecraft:lava"
                            )
                        {
                            break;
                        }
                        world.set(pos, stone);
                    }
                }
            }
        }
        Ok(TemplateSlice {
            source: self.source,
            chunk,
            kind: self.kind,
            start: self.to_nbt(),
            random_draws: rng.count(),
            blocks: world.blocks.into_iter().collect(),
            block_entities: world.entities.into_values().collect(),
            pending_spawns: world.spawns.into_iter().map(|(_, e)| e).collect(),
            water_ticks: world.water_ticks,
            fluid_ticks: world.fluid_ticks,
            block_ticks: world.block_ticks,
        })
    }
}

impl Piece<'_> {
    pub(super) fn mansion_marker(
        &self,
        world: &mut World<'_>,
        pos: Pos,
        marker: Marker,
        rng: &mut impl RandomSource,
    ) -> io::Result<()> {
        match marker {
            Marker::MansionChest(facing) => {
                if world.state(pos)?.name == "minecraft:chest" {
                    return Ok(());
                }
                let dir = ["north", "east", "south", "west"][(self.rotation + facing) % 4];
                let chest = world
                    .registry
                    .block_state_id(
                        "minecraft:chest",
                        &[
                            ("facing", dir),
                            ("type", "single"),
                            ("waterlogged", "false"),
                        ],
                    )
                    .ok_or_else(|| invalid("missing mansion chest"))?;
                let data = GeneratedChest {
                    pos,
                    loot_table: "minecraft:chests/woodland_mansion",
                    loot_seed: rng.next_long(),
                }
                .to_nbt();
                world.set(pos, chest);
                world.entities.insert(
                    pos,
                    TemplateBlockEntity {
                        pos,
                        block: "minecraft:chest".into(),
                        data,
                    },
                );
            }
            Marker::Resident(id) => {
                // One allay marker represents a group. The owner, not the
                // structure random, draws its size when first activated.
                world.spawn(pos, StructureSpawn { id, block: pos }.request_nbt());
                world.set(pos, world.air);
            }
            _ => return Err(invalid("invalid mansion marker")),
        }
        Ok(())
    }
}
