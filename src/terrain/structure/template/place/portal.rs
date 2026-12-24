//! RuinedPortalPiece expands the placing chunk's clip box to the complete
//! template, then scatters netherrack using that chunk's decoration stream.
use super::super::{mansion::Mirror, portal::Vertical};
use super::*;

const FACES: [&str; 4] = ["north", "east", "south", "west"];

fn state(registry: &RegistrySnapshot, name: &str) -> io::Result<u32> {
    registry
        .default_block_state(name)
        .ok_or_else(|| invalid(format!("missing portal block {name}")))
}

fn with_properties(
    registry: &RegistrySnapshot,
    name: &str,
    properties: &[(&str, &str)],
) -> io::Result<u32> {
    let defaults = registry.block_state(state(registry, name)?).unwrap();
    let values = defaults
        .pairs()
        .map(|(k, v)| {
            (
                k,
                properties
                    .iter()
                    .find(|(prop, _)| *prop == k)
                    .map_or(v, |(_, value)| *value),
            )
        })
        .collect::<Vec<_>>();
    registry
        .block_state_id(name, &values)
        .ok_or_else(|| invalid(format!("invalid portal state {name}")))
}

fn age(registry: &RegistrySnapshot, id: u32, seed: i64, mossiness: f32) -> io::Result<u32> {
    // BlockAgeProcessor takes a fresh position seed independently of the
    // RuleProcessor. Both stair candidates are generated before either roll.
    let mut rng = LegacyRandomSource::new(seed);
    let original = registry.block_state(id).unwrap();
    let name = original.name.as_str();
    let copy = |name| with_properties(registry, name, &original.pairs().collect::<Vec<_>>());
    match name {
        "minecraft:stone" | "minecraft:stone_bricks" | "minecraft:chiseled_stone_bricks"
            if rng.next_float() < 0.5 =>
        {
            let stairs = [false, true].map(|_| {
                let facing = FACES[rng.next_bounded(4) as usize];
                let half = if rng.next_bounded(2) == 0 {
                    "top"
                } else {
                    "bottom"
                };
                [("facing", facing), ("half", half)]
            });
            let mossy = rng.next_float() < mossiness;
            if rng.next_bounded(2) == 0 {
                state(
                    registry,
                    if mossy {
                        "minecraft:mossy_stone_bricks"
                    } else {
                        "minecraft:cracked_stone_bricks"
                    },
                )
            } else {
                with_properties(
                    registry,
                    if mossy {
                        "minecraft:mossy_stone_brick_stairs"
                    } else {
                        "minecraft:stone_brick_stairs"
                    },
                    &stairs[usize::from(mossy)],
                )
            }
        }
        _ if name.ends_with("_stairs") && rng.next_float() < 0.5 => {
            match (rng.next_float() < mossiness, rng.next_bounded(2)) {
                (false, 0) => state(registry, "minecraft:stone_slab"),
                (false, _) => state(registry, "minecraft:stone_brick_slab"),
                (true, 0) => copy("minecraft:mossy_stone_brick_stairs"),
                (true, _) => state(registry, "minecraft:mossy_stone_brick_slab"),
            }
        }
        _ if name.ends_with("_slab") && rng.next_float() < mossiness => {
            copy("minecraft:mossy_stone_brick_slab")
        }
        _ if name.ends_with("_wall") && rng.next_float() < mossiness => {
            copy("minecraft:mossy_stone_brick_wall")
        }
        "minecraft:obsidian" if rng.next_float() < 0.15 => {
            state(registry, "minecraft:crying_obsidian")
        }
        _ => Ok(id),
    }
}

impl PortalStart<'_> {
    pub(in crate::terrain) fn place(
        &self,
        registry: &RegistrySnapshot,
        target: ChunkPos,
        read: impl Fn(Pos) -> u32,
    ) -> io::Result<TemplateSlice> {
        self.place_transformed(registry, target, read, None)
    }

    pub(in crate::terrain) fn place_transformed(
        &self,
        registry: &RegistrySnapshot,
        target: ChunkPos,
        read: impl Fn(Pos) -> u32,
        placement: Option<crate::terrain::structure::PlacementScope>,
    ) -> io::Result<TemplateSlice> {
        let center = self.center_chunk();
        let mut random = WorldgenRandom::new(XoroshiroRandomSource::new(0));
        let base = random.set_decoration_seed(self.seed, center.x << 4, center.z << 4);
        random.set_feature_seed(base, self.index, self.step);
        let mut world = World::new(registry, &read, self.seed)?;
        world.placement = placement;
        world.nether = self.vertical == Vertical::Nether;
        self.template(&mut world, &mut random)?;
        self.scatter(&mut world, &mut random)?;
        let mut slice = self.slice(target);
        let bounds = if self.vertical == Vertical::Nether {
            0..256
        } else {
            -64..320
        };
        let here = |[x, y, z]: Pos| x >> 4 == target.x && z >> 4 == target.z && bounds.contains(&y);
        if target == center {
            slice.random_draws = random.count();
        }
        // Replay writes into the complete feature window. Only block entities
        // and fluid ticks belonging to the requested destination are saved.
        slice.blocks = world
            .blocks
            .into_iter()
            .filter(|(p, _)| bounds.contains(&p[1]))
            .collect();
        slice.block_entities = world
            .entities
            .into_values()
            .filter(|e| here(e.pos))
            .collect();
        slice.water_ticks = world.water_ticks.into_iter().filter(|&p| here(p)).collect();
        slice.fluid_ticks = world
            .fluid_ticks
            .into_iter()
            .filter(|t| here(t.pos))
            .collect();
        slice.block_ticks = world.block_ticks;
        Ok(slice)
    }

    fn process(&self, world: &World<'_>, pos: Pos, id: u32) -> io::Result<Option<(u32, u32)>> {
        let registry = world.registry;
        let original = registry.block_state(id).unwrap();
        let [x, y, z] = pos;
        let seed = position_seed(x, y, z);
        let mut rng = LegacyRandomSource::new(seed);
        let id = match original.name.as_str() {
            "minecraft:structure_block" => return Ok(None),
            "minecraft:air" if !self.air_pocket() => return Ok(None),
            "minecraft:gold_block" if rng.next_float() < 0.3 => world.air,
            "minecraft:lava" if self.vertical == Vertical::Ocean => {
                state(registry, "minecraft:magma_block")?
            }
            "minecraft:lava" if self.cold => state(registry, "minecraft:netherrack")?,
            "minecraft:lava" if rng.next_float() < 0.2 => state(registry, "minecraft:magma_block")?,
            "minecraft:netherrack" if !self.cold && rng.next_float() < 0.07 => {
                state(registry, "minecraft:magma_block")?
            }
            _ => id,
        };
        let mut id = age(registry, id, seed, self.mossiness)?;
        if self.catalog.protected.contains(&world.get(pos)?) {
            return Ok(None);
        }
        if world.state(pos)?.name == "minecraft:lava" && !self.catalog.full_shapes.contains(&id) {
            id = state(registry, "minecraft:lava")?;
        }
        // BlackstoneReplaceProcessor precedes mirror and rotation. The
        // snapshot also holds the corresponding waterlogged result.
        let variants = self
            .catalog
            .portal_states
            .get(&id)
            .ok_or_else(|| invalid("missing ruined portal transform"))?;
        let index = self.piece.rotation
            + 8 * usize::from(matches!(self.piece.mirror, Mirror::FrontBack))
            + 16 * usize::from(self.vertical == Vertical::Nether);
        Ok(Some((variants[index], variants[index + 4])))
    }

    fn template(&self, world: &mut World<'_>, random: &mut impl RandomSource) -> io::Result<()> {
        let template = self.piece.template;
        let mut placed = Vec::new();
        let mut liquids = Waterlogging::default();
        for block in &template.blocks {
            let pos = self.piece.transform(block.pos);
            if !(-64..320).contains(&pos[1]) {
                continue;
            }
            let original = template.palettes[0][block.state][0];
            let Some((mut id, wet)) = self.process(world, pos, original)? else {
                continue;
            };
            id = world.restore(&mut liquids, pos, id, wet)?;
            world.set(pos, id);
            placed.push(pos);
            if let Some(tag) = &block.normalized
                && world.registry.block_metadata(id).unwrap().has_block_entity
            {
                let mut data = tag.clone();
                for (key, value) in ["x", "y", "z"].into_iter().zip(pos) {
                    data.insert(key, Tag::Int(value));
                }
                if block.randomizable {
                    data.insert("LootTableSeed", Tag::Long(random.next_long()));
                }
                let block = world.state(pos)?.name.clone();
                world
                    .entities
                    .insert(pos, TemplateBlockEntity { pos, block, data });
            }
        }
        world.fill_liquids(liquids)?;
        world.finish(&placed, false)
    }

    fn scatter(&self, world: &mut World<'_>, random: &mut impl RandomSource) -> io::Result<()> {
        const PROBABILITY: [f32; 14] = [
            1., 1., 1., 1., 1., 1., 1., 0.9, 0.9, 0.8, 0.7, 0.6, 0.4, 0.2,
        ];
        let [cx, cz] = self.center();
        let [x0, base, z0, x1, y1, z1] = self.piece.bounds();
        let follow_ground = matches!(self.vertical, Vertical::Land | Vertical::Ocean);
        let width = (x1 - x0 + z1 - z0 + 2) / 2;
        let offset = random.next_bounded((8 - width / 2).max(1));
        let rock = state(world.registry, "minecraft:netherrack")?;
        let magma = state(world.registry, "minecraft:magma_block")?;
        for x in cx - 14..=cx + 14 {
            for z in cz - 14..=cz + 14 {
                let distance = ((x - cx).abs() + (z - cz).abs() + offset) as usize;
                if distance >= PROBABILITY.len()
                    || random.next_double() >= f64::from(PROBABILITY[distance])
                {
                    continue;
                }
                let surface = world.height(x, z, self.vertical == Vertical::Ocean)? - 1;
                let y = if follow_ground {
                    surface
                } else {
                    base.min(surface)
                };
                let pos = [x, y, z];
                if (y - base).abs() <= 3 && self.rock(world, random, pos, rock, magma)? {
                    if self.overgrown {
                        leaves(world, random, pos, rock)?;
                    }
                    self.drip(world, random, [x, y - 1, z], rock, magma)?;
                }
            }
        }
        for x in x0 + 1..x1 {
            for z in z0 + 1..z1 {
                if world.get([x, base, z])? == rock {
                    self.drip(world, random, [x, base - 1, z], rock, magma)?;
                }
            }
        }
        if self.vines || self.overgrown {
            // BlockPos.betweenClosed advances X first.
            for z in z0..=z1 {
                for y in base..=y1 {
                    for x in x0..=x1 {
                        let p = [x, y, z];
                        if self.vines
                            && !world.meta(p)?.is_air
                            && world.state(p)?.name != "minecraft:vine"
                        {
                            let d = random.next_bounded(4) as usize;
                            let [dx, dz] = [[0, -1], [1, 0], [0, 1], [-1, 0]][d];
                            let q = [x + dx, y, z + dz];
                            if world.meta(q)?.is_air
                                && (world.meta(p)?.full_collision
                                    || world.meta(p)?.sturdy_faces & (1 << [2, 5, 3, 4][d]) != 0)
                            {
                                let vine = with_properties(
                                    world.registry,
                                    "minecraft:vine",
                                    &[(FACES[(d + 2) % 4], "true")],
                                )?;
                                world.set(q, vine);
                            }
                        }
                        if self.overgrown {
                            leaves(world, random, p, rock)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn rock(
        &self,
        world: &mut World<'_>,
        random: &mut impl RandomSource,
        pos: Pos,
        rock: u32,
        magma: u32,
    ) -> io::Result<bool> {
        let id = world.get(pos)?;
        if self.catalog.protected.contains(&id)
            || matches!(
                world.state(pos)?.name.as_str(),
                "minecraft:air" | "minecraft:obsidian"
            )
            || (self.vertical != Vertical::Nether && world.state(pos)?.name == "minecraft:lava")
        {
            return Ok(false);
        }
        world.set(
            pos,
            if !self.cold && random.next_float() < 0.07 {
                magma
            } else {
                rock
            },
        );
        Ok(true)
    }

    fn drip(
        &self,
        world: &mut World<'_>,
        random: &mut impl RandomSource,
        mut pos: Pos,
        rock: u32,
        magma: u32,
    ) -> io::Result<()> {
        self.rock(world, random, pos, rock, magma)?;
        for _ in 0..8 {
            if random.next_float() >= 0.5 {
                break;
            }
            pos[1] -= 1;
            self.rock(world, random, pos, rock, magma)?;
        }
        Ok(())
    }
}

fn leaves(
    world: &mut World<'_>,
    random: &mut impl RandomSource,
    [x, y, z]: Pos,
    rock: u32,
) -> io::Result<()> {
    let above = [x, y + 1, z];
    if random.next_float() < 0.5 && world.get([x, y, z])? == rock && world.meta(above)?.is_air {
        world.set(
            above,
            with_properties(
                world.registry,
                "minecraft:jungle_leaves",
                &[("persistent", "true")],
            )?,
        );
    }
    Ok(())
}
