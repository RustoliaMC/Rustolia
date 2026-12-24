use super::*;
use crate::random::{XoroshiroRandomSource, position_seed};
use crate::terrain::ore::liquids::{Source, Waterlogging, wet_state};

type Draws = WorldgenRandom<XoroshiroRandomSource>;

#[cfg(test)]
#[test]
fn desert_camel_without_rotation_uses_rotated_default_pose() {
    use crate::assets_path::resolve;
    let registry = RegistrySnapshot::load(resolve(crate::registry::VANILLA_SNAPSHOT)).unwrap();
    let catalog = VillageCatalog::load(resolve(VANILLA_VILLAGES), &registry).unwrap();
    let shape = &catalog.shapes["minecraft:village/desert/camel_spawn"];
    let [entity] = shape.entities.as_slice() else {
        panic!("expected a camel")
    };
    assert_eq!(
        entity.tag.get("id"),
        Some(&Tag::String("minecraft:camel".into()))
    );
    assert!(entity.tag.get("Rotation").is_none());
    let piece = Piece {
        element: 0,
        turn: 1,
        origin: [32, 64, 48],
        bb: [0; 6],
        ground: 0,
        junctions: Vec::new(),
        anchors: Vec::new(),
    };
    let request = resident(entity, &piece).expect("camel spawn");
    assert_eq!(request.get("id"), entity.tag.get("id"));
    assert_eq!(
        request.get("PersistenceRequired"),
        entity.tag.get("PersistenceRequired")
    );
    let [x, y, z] = entity.block;
    assert_eq!(
        request.get("block"),
        Some(&Tag::IntArray(vec![32 - z, 64 + y, 48 + x]))
    );
    let [x, y, z] = entity.local;
    assert_eq!(
        request.get("Pos"),
        Some(&Tag::List(
            [33. - z, 64. + y, 48. + x]
                .map(|n| Tag::Double(n.to_bits()))
                .to_vec()
        ))
    );
    assert_eq!(
        request.get("Rotation"),
        Some(&Tag::List(vec![
            Tag::Float(90_f32.to_bits()),
            Tag::Float(0)
        ]))
    );
}

fn process(
    registry: &RegistrySnapshot,
    rules: &[Rule],
    cell: &Block,
    turn: usize,
    [x, y, z]: Pos,
    old: u32,
) -> u32 {
    let mut rng = LegacyRandomSource::new(position_seed(x, y, z));
    let raw = cell.states[0];
    let name = &registry.block_state(raw).unwrap().name;
    for rule in rules {
        let matches = match &rule.predicate {
            Predicate::Name(input, chance) => {
                input == name && chance.is_none_or(|v| rng.next_float() < v)
            }
            Predicate::Door => name.ends_with("_door"),
            Predicate::State(id) => raw == *id,
        };
        if matches
            && rule
                .location
                .as_ref()
                .is_none_or(|s| registry.block_state(old).is_some_and(|v| &v.name == s))
        {
            return rule.output[turn];
        }
    }
    cell.states[turn]
}

fn resident(entity: &Entity, piece: &Piece) -> Option<Compound> {
    let block = piece.transform(entity.block);
    let mut request = entity.spawn(block, piece.turn, [0; 3], piece.origin);
    // ArmorStand loads its equipment and pose directly from the template.
    if matches!(request.get("id"), Some(Tag::String(id)) if *id == "minecraft:armor_stand") {
        return Some(request);
    }
    let Tag::Compound(mut fields) = request.remove("entity")? else {
        return None;
    };
    // Entity.load defaults to zero when the rotation codec has no value.
    let (yaw, pitch) = match fields.get("Rotation") {
        Some(Tag::List(rotation)) => match rotation.as_slice() {
            [Tag::Float(yaw), Tag::Float(pitch)] => (f32::from_bits(*yaw), *pitch),
            _ => (0., 0),
        },
        _ => (0., 0),
    };
    let value = yaw + 90.0 * piece.turn as f32;
    let yaw = ((value + 180.).rem_euclid(360.) - 180.).to_bits();
    let mut out = Compound::new();
    out.insert("block", Tag::IntArray(block.to_vec()));
    out.insert(
        "Rotation",
        Tag::List(vec![Tag::Float(yaw), Tag::Float(pitch)]),
    );
    for key in [
        "id",
        "Pos",
        "VillagerData",
        "Age",
        "variant",
        "PersistenceRequired",
        "Health",
        "Motion",
    ] {
        if let Some(value) = fields.remove(key) {
            out.insert(key, value);
        }
    }
    Some(out)
}

impl VillageStart<'_> {
    pub(in crate::terrain) fn random(&self, chunk: ChunkPos) -> Draws {
        let mut rng = WorldgenRandom::new(XoroshiroRandomSource::new(0));
        let seed = rng.set_decoration_seed(self.seed, chunk.x << 4, chunk.z << 4);
        rng.set_feature_seed(seed, self.index, self.step);
        rng
    }

    pub(in crate::terrain) fn place_with(
        &self,
        registry: &RegistrySnapshot,
        chunk: ChunkPos,
        rng: &mut Draws,
        grid: &mut crate::terrain::ore::Grid<'_, '_>,
    ) -> io::Result<TemplateSlice> {
        let mut blocks = BTreeMap::new();
        let mut containers = BTreeMap::new();
        let mut pending_spawns = Vec::new();
        let mut water_ticks = Vec::new();
        let inside =
            |[x, y, z]: Pos| x >> 4 == chunk.x && z >> 4 == chunk.z && (-64..320).contains(&y);
        for piece in self.pieces.iter() {
            let [x, _, z, u, _, v] = piece.bb;
            if !(x >> 4..=u >> 4).contains(&chunk.x) || !(z >> 4..=v >> 4).contains(&chunk.z) {
                continue;
            }
            let element = &self.catalog.elements[piece.element];
            let shape = &self.catalog.shapes[&element.name];
            if let Some(name) = &shape.feature {
                // The element has a one-cell bounding box. Java passes its
                // origin, no projection, rotation or biome placement pass.
                let writes = if let Some(sculk) = &self.catalog.sculk {
                    grid.ancient_sculk(sculk, rng, piece.origin)?
                } else if let Some(feature) = self.catalog.camp_features.get(name) {
                    grid.camp_feature(feature, rng, piece.origin)?
                } else {
                    grid.village_feature(registry, name, rng, piece.origin)?
                };
                for (pos, id) in writes {
                    blocks.insert(pos, id);
                    containers.remove(&pos);
                }
                continue;
            }
            let rules = &self.catalog.processors[&element.processor];
            let degradation = self.catalog.degradation.get(&element.processor).copied();
            let overlays = element
                .overlays
                .iter()
                .map(|(name, chance)| (&self.catalog.shapes[name], *chance));
            for (shape, integrity) in std::iter::once((shape, None)).chain(overlays) {
                let existing = |p: Pos| grid.state_id(p);
                // CappedProcessor evaluates all cells, including those outside
                // this destination chunk. Trail ruin rules never inspect the
                // terrain, so there is no read beyond the decoration window.
                let trail = self.catalog.archaeology.as_ref().map(|archaeology| {
                    let mut states: Vec<_> = shape
                        .cells
                        .iter()
                        .map(|cell| {
                            process(
                                registry,
                                rules,
                                cell,
                                piece.turn,
                                piece.transform(cell.local),
                                0,
                            )
                        })
                        .collect();
                    let loot = archaeology.finalize(
                        self.seed,
                        piece.origin,
                        &element.processor,
                        &mut states,
                    );
                    (states, loot)
                });
                // Processors read the previous piece, never the first blocks
                // written by their own piece. Gravity uses WORLD_SURFACE_WG-1.
                let mut heights = HashMap::new();
                let mut staged = Vec::new();
                let mut liquids = Waterlogging::default();
                for (i, cell) in shape.cells.iter().enumerate() {
                    let raw @ [x, _, z] = piece.transform(cell.local);
                    if x >> 4 != chunk.x || z >> 4 != chunk.z {
                        continue;
                    }
                    // StructurePlaceSettings.getRandom(pos) seeds each block
                    // independently, leaving the decoration stream for loot.
                    let rot = degradation.filter(|_| {
                        self.catalog
                            .sculk
                            .as_ref()
                            .is_some_and(|s| s.rottable(cell.states[0]))
                    });
                    if let Some(chance) = integrity.or(rot)
                        && LegacyRandomSource::new(position_seed(x, raw[1], z)).next_float()
                            > chance
                    {
                        continue;
                    }
                    let id = if let Some((states, _)) = &trail {
                        states[i]
                    } else {
                        process(registry, rules, cell, piece.turn, raw, existing(raw))
                    };
                    // SinglePoolElement includes the air that hollows corridors.
                    // Its protected-block processor runs after the bulb rules.
                    if self
                        .catalog
                        .sculk
                        .as_ref()
                        .is_some_and(|s| !rules.is_empty() && s.protected(existing(raw)))
                    {
                        continue;
                    }
                    if self.catalog.family == Family::Trial
                        && !rules.is_empty()
                        && registry.block_state(existing(raw)).is_some_and(|s| {
                            matches!(
                                s.name.as_str(),
                                "minecraft:bedrock"
                                    | "minecraft:spawner"
                                    | "minecraft:chest"
                                    | "minecraft:end_portal_frame"
                                    | "minecraft:reinforced_deepslate"
                                    | "minecraft:trial_spawner"
                                    | "minecraft:vault"
                            )
                        })
                    {
                        continue;
                    }
                    if registry
                        .block_metadata(id)
                        .is_none_or(|m| !self.catalog.family.underground() && m.is_air)
                    {
                        continue;
                    }
                    let mut pos = raw;
                    if !element.rigid {
                        let y = heights.entry((x, z)).or_insert_with(|| {
                            (-64..320)
                                .rev()
                                .find(|&y| {
                                    registry
                                        .block_metadata(existing([x, y, z]))
                                        .is_some_and(|m| !m.is_air)
                                })
                                .unwrap_or(-65)
                        });
                        pos[1] = *y + cell.local[1];
                    }
                    if !inside(pos) {
                        continue;
                    }
                    staged.push((i, pos, id));
                }
                // SinglePoolElement uses known shapes. Source restoration
                // still runs per template, except in trial chambers.
                for (i, pos, mut id) in staged {
                    if self.direct || self.catalog.family != Family::Trial {
                        let next = liquids.place(
                            pos,
                            id,
                            wet_state(registry, id),
                            Source::at(registry, id),
                            || Source::at(registry, grid.state_id(pos)),
                        );
                        if next != id {
                            water_ticks.push(pos);
                        }
                        id = next;
                    }
                    let mut data = if let Some(&loot) = trail.as_ref().and_then(|(_, loot)| loot.get(&i)) {
                        Some(trail::brushable(pos, loot).data)
                    } else if let Some(entity) = shape.containers.get(&i)
                        && registry.block_metadata(id).is_some_and(|meta| meta.has_block_entity)
                    {
                        let block = &registry.block_state(id).unwrap().name;
                        let mut data = entity.clone();
                        for (axis, n) in ["x", "y", "z"].into_iter().zip(pos) {
                            data.insert(axis, Tag::Int(n));
                        }
                        if matches!(
                            block.as_str(),
                            "minecraft:chest"
                                | "minecraft:barrel"
                                | "minecraft:dispenser"
                                | "minecraft:decorated_pot"
                                | "minecraft:hopper"
                        ) {
                            let seed = rng.next_long();
                            if data.get("LootTable").is_some() {
                                if seed != 0 {
                                    data.insert("LootTableSeed", Tag::Long(seed));
                                } else {
                                    data.remove("LootTableSeed");
                                }
                            }
                        }
                        Some(data)
                    } else {
                        None
                    };
                    let placed = grid.village_block_with_data(pos, id, &mut data);
                    blocks.insert(pos, placed);
                    containers.remove(&pos);
                    if let Some(data) = data
                        && registry.block_metadata(placed).is_some_and(|meta| meta.has_block_entity)
                    {
                        let block = registry.block_state(placed).unwrap().name.clone();
                        containers.insert(pos, TemplateBlockEntity { pos, block, data });
                    }
                }
                if self.direct || self.catalog.family != Family::Trial {
                    liquids.fill_grid(grid, |grid, p, id| {
                        let placed = grid.village_block(p, id);
                        blocks.insert(p, placed);
                        if placed != id {
                            containers.remove(&p);
                        }
                        water_ticks.push(p);
                    });
                }
                for entity in &shape.entities {
                    if inside(piece.transform(entity.block))
                        && let Some(mut request) = resident(entity, piece)
                        && grid.village_spawn(&mut request)
                    {
                        pending_spawns.push(request);
                    }
                }
            }
        }
        Ok(TemplateSlice {
            source: self.source,
            chunk,
            kind: self.kind,
            start: if self.direct {
                Compound::new()
            } else {
                self.nbt()
            },
            random_draws: rng.count(),
            blocks: blocks.into_iter().collect(),
            block_entities: containers.into_values().collect(),
            pending_spawns,
            fluid_ticks: if water_ticks.is_empty() {
                vec![]
            } else {
                let water = registry
                    .default_block_state("minecraft:water")
                    .ok_or_else(|| invalid("missing water"))?;
                water_ticks
                    .iter()
                    .map(|&p| crate::terrain::SpringTick::water(p, water))
                    .collect()
            },
            water_ticks,
            block_ticks: vec![],
        })
    }
}

#[test]
fn outpost_cage_resident_requests_keep_template_health_and_motion() -> io::Result<()> {
    use crate::assets_path::resolve;
    let registry = RegistrySnapshot::load(resolve(crate::registry::VANILLA_SNAPSHOT))?;
    let catalog = OutpostCatalog::load(resolve(VANILLA_OUTPOSTS), &registry)?;
    let cage = &catalog.0.shapes["minecraft:pillager_outpost/feature_cage_with_allays"];
    assert_eq!(cage.entities.len(), 2);
    let piece = Piece {
        element: 0,
        turn: 1,
        origin: [32, 64, 48],
        bb: [0; 6],
        ground: 0,
        junctions: Vec::new(),
        anchors: Vec::new(),
    };
    for allay in &cage.entities {
        let fields = resident(allay, &piece).expect("allay spawn");
        assert_eq!(fields.get("Health"), Some(&Tag::Float(10_f32.to_bits())));
        assert!(matches!(fields.get("Motion"), Some(Tag::List(_))));
        assert_eq!(fields.get("Motion"), allay.tag.get("Motion"));
    }
    Ok(())
}
