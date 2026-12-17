use super::*;
use crate::registry::RegistrySnapshot;

impl ChunkData {
    /// Convert a NoiseBasedChunkGenerator volume into a modern noise-stage
    /// chunk. Y varies fastest in the input block and fluid volumes. Each
    /// 4×4×4 biome section uses the same YZX order as the on-disk palette.
    /// Omitted upper block sections consist of air, as in Nether generation.
    pub fn from_noise(
        pos: ChunkPos,
        min_section_y: i32,
        states: &[u32],
        fluid_updates: &[bool],
        biomes: &[[u32; 64]],
        registry: &RegistrySnapshot,
    ) -> Result<Self, ChunkError> {
        if states.len() != fluid_updates.len()
            || states.is_empty()
            || !states.len().is_multiple_of(4096)
            || biomes.is_empty()
            || biomes.len() > 256
            || states.len() / 4096 > biomes.len()
        {
            return Err(ChunkError::InvalidHeight);
        }
        let count = biomes.len();
        let mut result = Self::new_flat(pos, min_section_y, count as u16, &[], "minecraft:plains")?;
        let height = states.len() / 256;
        let air = registry
            .default_block_state("minecraft:air")
            .ok_or(ChunkError::InvalidField("air"))?;
        let mut post = vec![Vec::new(); count];
        let mut surface = [0usize; 256];
        let mut ocean = [0usize; 256];
        // Keep the generator's exact post-processing traversal, including
        // the descending order of Y entries within each column.
        for column in 0..256 {
            let x = column & 15;
            let z = column >> 4;
            for y in (0..height).rev() {
                let index = column * height + y;
                let state = states[index];
                let meta = registry
                    .block_metadata(state)
                    .ok_or(ChunkError::PaletteIndex {
                        field: "block_states",
                        index,
                        value: state as usize,
                    })?;
                if meta.is_air {
                    continue;
                }
                if surface[column] == 0 {
                    surface[column] = y + 1;
                }
                if ocean[column] == 0 && meta.blocks_motion {
                    ocean[column] = y + 1;
                }
                if meta.has_fluid && fluid_updates[index] {
                    let packed = x | ((y & 15) << 4) | (z << 8);
                    post[y >> 4].push(Tag::Short(packed as i16));
                }
            }
        }
        let mut section = [air; 4096];
        for (i, biome) in biomes.iter().enumerate() {
            if i * 16 < height {
                for (index, id) in section.iter_mut().enumerate() {
                    *id = states[(index & 255) * height + i * 16 + (index >> 8)];
                }
            } else if i * 16 == height {
                section.fill(air);
            }
            let y = (min_section_y + i as i32) as i8;
            result.sections[i] = ChunkSection::generated(y, &section, biome, registry)?;
        }
        let mut maps = Compound::new();
        let bits = usize::BITS - (count * 16).leading_zeros();
        for (name, values) in [("WORLD_SURFACE_WG", surface), ("OCEAN_FLOOR_WG", ocean)] {
            let mut words = vec![0; palette::word_count(bits, 256)];
            for (i, value) in values.into_iter().enumerate() {
                palette::write(&mut words, bits, i, value);
            }
            maps.insert(name, Tag::LongArray(words));
        }
        result.fields.insert("Heightmaps", Tag::Compound(maps));
        result.fields.insert(
            "PostProcessing",
            Tag::List(post.into_iter().map(Tag::List).collect()),
        );
        // 26.3 runs density, surface and carvers together under TERRAIN.
        // Keep the partial export at BIOMES, pending structure integration.
        result.status = "minecraft:biomes".into();
        result
            .fields
            .insert("rustolia:terrain", Tag::String("density".into()));
        result
            .fields
            .insert("Status", Tag::String(result.status.clone()));
        Ok(result)
    }

    pub(crate) fn from_decorated(
        pos: ChunkPos,
        min_section_y: i32,
        decorated: &crate::terrain::DecoratedVolume,
        nests: &[crate::terrain::GeneratedNest],
        structures: Option<&crate::terrain::structure::GeneratedStructures>,
        registry: &RegistrySnapshot,
        stage: &str,
    ) -> Result<Self, ChunkError> {
        let cells = &decorated.volume.cells;
        let mut result = Self::from_noise(
            pos,
            min_section_y,
            &cells.states,
            &cells.updates,
            &decorated.volume.biomes,
            registry,
        )?;
        result
            .fields
            .insert("rustolia:terrain", Tag::String(stage.into()));
        // A tree originating in another chunk can still place its nest
        // here. Never serialize a duplicate, orphaned or out-of-chunk entity.
        let mut positions = std::collections::HashSet::new();
        let mut entities = Vec::with_capacity(nests.len());
        for nest in nests {
            let [x, y, z] = nest.pos;
            if !positions.insert(nest.pos)
                || !result
                    .block(x, y, z)
                    .is_some_and(|block| *block.name() == "minecraft:bee_nest")
                || !(2..=3).contains(&nest.ticks_in_hive.len())
                || nest.ticks_in_hive.iter().any(|&t| !(0..599).contains(&t))
            {
                return Err(ChunkError::InvalidField("block_entities"));
            }
            entities.push(Tag::Compound(nest.to_nbt()));
        }
        for gateway in &decorated.gateways {
            let [x, y, z] = gateway.pos;
            if !positions.insert(gateway.pos)
                || !result
                    .block(x, y, z)
                    .is_some_and(|b| *b.name() == "minecraft:end_gateway")
            {
                return Err(ChunkError::InvalidField("block_entities"));
            }
            entities.push(Tag::Compound(gateway.to_nbt()));
        }
        let mut pending = Vec::new();
        for crystal in &decorated.crystals {
            let [x, y, z] = crystal.pos;
            if result.at(x, y, z).is_none()
                || !(0.0..360.0).contains(&f32::from_bits(crystal.yaw_bits))
            {
                return Err(ChunkError::InvalidField(
                    "rustolia:pending_structure_spawns",
                ));
            }
            pending.push(Tag::Compound(crystal.request_nbt()));
        }
        if let Some(piece) = structures.and_then(|s| s.treasure.as_ref()) {
            if piece.source != pos || piece.pos[0] >> 4 != pos.x || piece.pos[2] >> 4 != pos.z {
                return Err(ChunkError::InvalidField("structures"));
            }
            if let Some(chest) = &piece.chest {
                let [x, y, z] = chest.pos;
                if chest.pos != piece.pos
                    || !positions.insert(chest.pos)
                    || !result
                        .block(x, y, z)
                        .is_some_and(|block| *block.name() == "minecraft:chest")
                {
                    return Err(ChunkError::InvalidField("block_entities"));
                }
                entities.push(Tag::Compound(chest.to_nbt()));
            }
        }
        if let Some(generated) = structures {
            for slice in &generated.temples {
                if slice.chunk != pos {
                    return Err(ChunkError::InvalidField("structures"));
                }
                for container in &slice.containers {
                    let [x, y, z] = container.pos;
                    if !positions.insert(container.pos)
                        || !result
                            .block(x, y, z)
                            .is_some_and(|block| *block.name() == container.block_name())
                    {
                        return Err(ChunkError::InvalidField("block_entities"));
                    }
                    entities.push(Tag::Compound(container.to_nbt()));
                }
            }
            for slice in &generated.templates {
                if slice.chunk != pos {
                    return Err(ChunkError::InvalidField("structures"));
                }
            }
            for request in generated
                .templates
                .iter()
                .flat_map(|s| &s.pending_spawns)
                .chain(&generated.arrivals)
            {
                let Some(Tag::IntArray(block)) = request.get("block") else {
                    return Err(ChunkError::InvalidField("structures"));
                };
                if block.len() != 3 || result.at(block[0], block[1], block[2]).is_none() {
                    return Err(ChunkError::InvalidField("structures"));
                }
                pending.push(Tag::Compound(request.clone()));
            }
            result.set_spawn_bounds(&generated.templates)?;
            if let Some(hut) = &generated.swamp_hut {
                if hut.source() != pos
                    || hut
                        .spawn_requests
                        .iter()
                        .any(|s| result.at(s.block[0], s.block[1], s.block[2]).is_none())
                {
                    return Err(ChunkError::InvalidField("structures"));
                }
                pending.extend(
                    hut.spawn_requests
                        .iter()
                        .map(|s| Tag::Compound(s.request_nbt())),
                );
            }
            result
                .fields
                .insert("structures", Tag::Compound(generated.to_nbt()));
        }
        for entry in structures
            .into_iter()
            .flat_map(|generated| &generated.templates)
            .flat_map(|slice| &slice.block_entities)
            .chain(&decorated.room_entities)
        {
            let [x, y, z] = entry.pos;
            if !positions.insert(entry.pos)
                || !result
                    .block(x, y, z)
                    .is_some_and(|b| *b.name() == entry.block.as_str())
                || ["x", "y", "z"]
                    .into_iter()
                    .zip(entry.pos)
                    .any(|(k, v)| entry.data.get(k) != Some(&Tag::Int(v)))
            {
                return Err(ChunkError::InvalidField("block_entities"));
            }
            entities.push(Tag::Compound(entry.data.clone()));
        }
        if !pending.is_empty() {
            result
                .fields
                .insert("rustolia:pending_structure_spawns", Tag::List(pending));
        }
        result.fields.insert("block_entities", Tag::List(entities));
        let Some(Tag::List(sections)) = result.fields.get_mut("PostProcessing") else {
            return Err(ChunkError::InvalidField("PostProcessing"));
        };
        for &[x, y, z] in &decorated.post_processing {
            if x >> 4 != pos.x || z >> 4 != pos.z {
                return Err(ChunkError::InvalidField("PostProcessing"));
            }
            let section = ((y >> 4) - min_section_y) as usize;
            let Some(Tag::List(offsets)) = sections.get_mut(section) else {
                return Err(ChunkError::InvalidField("PostProcessing"));
            };
            offsets.push(Tag::Short(
                ((x & 15) | ((y & 15) << 4) | ((z & 15) << 8)) as i16,
            ));
        }

        // Each ProtoChunkTicks queue retains the first request per
        // position and registry key. Fluid and block queues are independent.
        let mut seen = std::collections::HashSet::new();
        let mut pending = Vec::new();
        for tick in &decorated.fluid_ticks {
            let [x, y, z] = tick.pos;
            let fluid = registry
                .block_metadata(tick.state)
                .filter(|m| m.has_fluid)
                .and_then(|m| registry.fluid_state(m.fluid_state))
                .and_then(|s| crate::fluids::FluidKind::from_name(&s.name));
            let Some(id) = fluid.map(crate::fluids::FluidKind::name) else {
                return Err(ChunkError::InvalidField("fluid_ticks"));
            };
            if result.at(x, y, z).is_none() {
                return Err(ChunkError::InvalidField("fluid_ticks"));
            }
            if seen.insert((tick.pos, id)) {
                pending.push(pending_tick(tick.pos, id, tick.delay, 0));
            }
        }
        result.fields.insert("fluid_ticks", Tag::List(pending));
        let mut seen = std::collections::HashSet::new();
        let mut pending = Vec::new();
        for tick in &decorated.block_ticks {
            let [x, y, z] = tick.pos;
            if result.at(x, y, z).is_none()
                || registry.id("minecraft:block", &tick.id).is_none()
                || !(-3..=3).contains(&tick.priority)
            {
                return Err(ChunkError::InvalidField("block_ticks"));
            }
            if seen.insert((tick.pos, &tick.id)) {
                pending.push(pending_tick(tick.pos, &tick.id, tick.delay, tick.priority));
            }
        }
        result.fields.insert("block_ticks", Tag::List(pending));
        Ok(result)
    }

    pub(crate) fn has_monster_room_profile(&self) -> bool {
        matches!(self.fields.get("rustolia:terrain"), Some(Tag::String(s)) if crate::generation::overworld_has_rooms(s))
    }

    /// Only disposable preview worlds expose unfinished terrain as playable.
    /// The in-memory copy can use the same light engine as a full chunk.
    pub(crate) fn prepare_preview(&mut self, stage: &str) -> Result<(), ChunkError> {
        if *self.status() != "minecraft:biomes"
            || !matches!(self.fields.get("rustolia:terrain"), Some(Tag::String(s)) if *s == stage)
        {
            return Err(ChunkError::InvalidField("rustolia:terrain"));
        }
        self.status = "minecraft:full".into();
        self.fields
            .insert("Status", Tag::String(self.status.clone()));
        // Initial preview generation carries worldgen maps. An edited preview
        // also carries the live maps saved by the region owner.
        if let Some(Tag::Compound(maps)) = self.fields.get_mut("Heightmaps") {
            maps.remove("WORLD_SURFACE_WG");
            maps.remove("OCEAN_FLOOR_WG");
            if maps.is_empty() {
                self.fields.remove("Heightmaps");
            }
        }
        // Keep scheduled updates in the edited preview until they can run.
        Ok(())
    }

    /// Only call on a newly generated preview after it reaches FULL.
    /// Existing flags, deferred placeholders and opaque records must survive.
    pub(crate) fn mark_generated_block_entities_live(&mut self, registry: &RegistrySnapshot) {
        let Some(Tag::List(entities)) = self.fields.get_mut("block_entities") else {
            return;
        };
        for entity in entities {
            if let Tag::Compound(record) = entity
                && record.get("keepPacked").is_none()
                && let Some(Tag::String(id)) = record.get("id")
                && registry
                    .id("minecraft:block_entity_type", &id.to_string_lossy())
                    .is_some()
            {
                // Unopened vanilla chests serialize the loot table in place
                // of the empty inventory emitted by the Canvas generator.
                if *id == "minecraft:chest"
                    && matches!(record.get("LootTable"), Some(Tag::String(_)))
                    && matches!(record.get("Items"), Some(Tag::List(items)) if items.is_empty())
                {
                    record.remove("Items");
                }
                record.insert("keepPacked", Tag::Byte(0));
            }
        }
    }

    /// Never advertise the prototype as a completed Java chunk on disk.
    pub(crate) fn preview_nbt(&self) -> Compound {
        let mut data = self.to_nbt();
        data.insert("Status", Tag::String("minecraft:biomes".into()));
        data
    }
}

fn pending_tick([x, y, z]: [i32; 3], id: &str, delay: i32, priority: i32) -> Tag {
    Tag::Compound(
        [
            ("i", Tag::String(id.into())),
            ("x", Tag::Int(x)),
            ("y", Tag::Int(y)),
            ("z", Tag::Int(z)),
            ("t", Tag::Int(delay)),
            ("p", Tag::Int(priority)),
        ]
        .into_iter()
        .collect(),
    )
}

#[test]
fn fresh_block_entity_flags_leave_packed_and_reopened_records_unchanged() {
    let mut chunk = ChunkData::new_flat(
        ChunkPos::new(0, 0),
        0,
        1,
        &[(1, BlockState::new("minecraft:barrel"))],
        "minecraft:plains",
    )
    .unwrap();
    chunk
        .fields
        .insert("rustolia:terrain", Tag::String("trial_chambers".into()));
    let record = |x, id: &str, flag: Option<i8>| {
        let mut fields = Compound::new();
        fields.insert("id", Tag::String(id.into()));
        fields.insert("x", Tag::Int(x));
        fields.insert("y", Tag::Int(0));
        fields.insert("z", Tag::Int(0));
        if let Some(value) = flag {
            fields.insert("keepPacked", Tag::Byte(value));
        }
        Tag::Compound(fields)
    };
    let barrel = "minecraft:barrel";
    let original = vec![
        record(0, barrel, None),
        record(1, barrel, Some(1)),
        record(2, "DUMMY", None),
    ];
    chunk
        .fields
        .insert("block_entities", Tag::List(original.clone()));
    let mut reopened = ChunkData::from_nbt(chunk.preview_nbt()).unwrap();
    reopened.prepare_preview("trial_chambers").unwrap();
    assert_eq!(reopened.block_entities().unwrap(), original);

    chunk.mark_generated_block_entities_live(&crate::registry::heightmap_registry());
    let mut expected = original;
    expected[0] = record(0, barrel, Some(0));
    assert_eq!(chunk.block_entities().unwrap(), expected);
}
