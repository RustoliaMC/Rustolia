//! A copy has a single Java session.lock and one set of region writers
//! per dimension. The last active dimension releases both world locks.
use super::*;
use crate::chunk::ChunkStatus;
use crate::level::BuiltinDimension;
use crate::nbt::Compound;
use std::sync::atomic::Ordering;

struct Owner {
    lock: SessionLock,
    active: AtomicU8,
}

pub(super) struct Lease {
    owner: Arc<Owner>,
    // Only requested for unfinished records. Missing entries in a staged
    // copy must still follow the read-only hole policy.
    terrain: std::sync::OnceLock<Arc<Generator>>,
    pub(super) id: BuiltinDimension,
    pub(super) paper_spawn: bool,
    pub(super) uid: Option<[u8; 16]>,
}

fn mask(id: BuiltinDimension) -> u8 {
    match id {
        BuiltinDimension::Overworld => 0,
        BuiltinDimension::Nether => 1,
        BuiltinDimension::End => 2,
    }
}

impl Lease {
    pub(super) fn primary(lock: SessionLock) -> Self {
        Self {
            owner: Arc::new(Owner {
                lock,
                active: AtomicU8::new(0),
            }),
            id: BuiltinDimension::Overworld,
            terrain: Default::default(),
            paper_spawn: false,
            uid: None,
        }
    }

    /// Read once while the copied dimension and its session are validated.
    /// A save without Paper metadata can still be mounted, but has no UID.
    pub(super) fn load_uid(&mut self, root: &Path) {
        let id = self.id.id();
        self.uid = crate::auxiliary::Auxiliary::with_lock(root, id, &self.owner.lock)
            .and_then(|aux| aux.checked_world_uuid(id))
            .ok();
    }

    fn child(&self, id: BuiltinDimension) -> io::Result<Self> {
        if self.id != BuiltinDimension::Overworld || id == self.id {
            return Err(invalid(
                "additional copies must open from the primary dimension",
            ));
        }
        if self.owner.active.fetch_or(mask(id), Ordering::AcqRel) & mask(id) != 0 {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "copied dimension already open",
            ));
        }
        Ok(Self {
            owner: self.owner.clone(),
            id,
            terrain: Default::default(),
            paper_spawn: false,
            uid: None,
        })
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.owner
            .active
            .fetch_and(!mask(self.id), Ordering::Release);
    }
}

impl World {
    /// Additional copies require their own initialized Paper spawn.
    /// Missing dimensions are never created or seeded from the Overworld.
    pub(in crate::play) fn open_copied_dimension(
        &self,
        settings: &PlaySettings,
        id: BuiltinDimension,
    ) -> io::Result<Option<(Self, Executor)>> {
        let session = self
            .save
            .session
            .as_ref()
            .ok_or_else(|| invalid("expected a disposable world copy"))?;
        self.save.check_writer()?;
        let root = self.save.root();
        let Some(save) = Save::open_copy(
            root.join("world"),
            self.save.lock.as_ref().expect("copy marker lock").clone(),
            session.child(id)?,
        )?
        else {
            return Ok(None);
        };
        Self::start(root, settings, save).map(Some)
    }
}

impl Save {
    pub(super) fn check_copied_path(&self) -> io::Result<()> {
        let session = self.session.as_ref().unwrap();
        let world = self.root().join("world");
        if !session.owner.lock.guards(&world)? {
            return Err(invalid("copied world session lock was replaced"));
        }
        let dimension = level::dimension_path(&world, session.id.id())?;
        let mut current = world.clone();
        for part in dimension.strip_prefix(&world).unwrap() {
            current.push(part);
            level::check_directory(&current)?;
        }
        if self.directory != dimension.join("region") {
            return Err(invalid("copied dimension directory mismatch"));
        }
        level::check_directory(&self.directory)
    }

    pub(in crate::play::world) fn copied_worldgen_settings(&self) -> io::Result<level::WorldGenSettings> {
        let unsupported = || io::Error::new(
            io::ErrorKind::Unsupported,
            "cannot resume Java terrain without saved generator settings",
        );
        let session = self.session.as_ref().ok_or_else(unsupported)?;
        let root = self.root().join("world");
        let level = LevelSave::inspect(&root)?;
        let dimension = |id: BuiltinDimension| level.dimensions.iter().find(|d| d.id == id.id());
        let mut settings = dimension(session.id).ok_or_else(unsupported)?.world_gen_settings()?;
        if settings.is_none() && session.id != BuiltinDimension::Overworld {
            settings = dimension(BuiltinDimension::Overworld).ok_or_else(unsupported)?.world_gen_settings()?;
        }
        if let Some(settings) = settings {
            return Ok(settings);
        }
        let fields = level.metadata.fields();
        let data = fields.get("world_gen_settings").or_else(|| fields.get("WorldGenSettings"))
            .ok_or_else(unsupported)?;
        level::WorldGenSettings::from_nbt([("data", data.clone())].into_iter().collect())
    }

    pub(in crate::play::world) fn copy_terrain(&self) -> io::Result<&Generator> {
        if let Some(generator) = self.generator() {
            return Ok(generator);
        }
        let unsupported = || io::Error::new(
            io::ErrorKind::Unsupported,
            "cannot resume Java terrain without saved generator settings",
        );
        let session = self.session.as_ref().ok_or_else(unsupported)?;
        if let Some(generator) = session.terrain.get() {
            return Ok(generator);
        }
        let settings = self.copied_worldgen_settings()?;
        let stem = settings.stem(session.id.id()).ok_or_else(unsupported)?;
        let root = self.root().join("world");
        let (generator, _) = java::generator::build(
            &root, session.id, None, settings.seed, settings.generate_structures, Some(stem),
        )?;
        Ok(session.terrain.get_or_init(|| generator))
    }

    pub(super) fn resume_copy_chunk(&self, chunk: ChunkData) -> io::Result<Prepared> {
        let dimension = self.dimension();
        let pos = chunk.pos();
        let status = ChunkStatus::parse(&chunk.status().to_string_lossy())
            .filter(|s| !matches!(s, ChunkStatus::Noise | ChunkStatus::Surface))
            .ok_or_else(|| io::Error::new(
                io::ErrorKind::Unsupported,
                format!("unsupported Java chunk status {} at {pos:?}", chunk.status().to_string_lossy()),
            ))?;
        if chunk.data_version() != DATA_VERSION
            || chunk.min_section_y() != dimension.min_section()
            || chunk.sections().iter().any(|section| {
                section.block_palette().is_some()
                    && !dimension.section_range().contains(&i32::from(section.y()))
            })
            || (status >= ChunkStatus::Carvers
                && !chunk.sections().iter().any(|s| s.block_palette().is_some()))
        {
            return Err(invalid("invalid Java protochunk terrain"));
        }

        // The 26.3 TERRAIN stage includes density, surface and carving.
        // A later status already owns its blocks, including deliberate air.
        let generated = if status < ChunkStatus::Features {
            if TickWorld::is_worker() {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            let generator = self.copy_terrain()?;
            let blenders = self.saved_blenders(generator, &[pos])?;
            let _slot = self.foreground.admit(
                1, &self.background, true, streaming::terrain_workers(),
            );
            Some(generator.resume_terrain(&chunk, status, blenders.get(&pos))?)
        } else {
            None
        };
        let mut fields = chunk.into_nbt();
        if let Some(output) = generated {
            merge_generation(&mut fields, output.into_nbt(), status)?;
        }
        if status < ChunkStatus::Light {
            ChunkData::discard_saved_light(&mut fields);
        }
        fields.insert("Status", Tag::String("minecraft:full".into()));
        let result = ChunkData::from_nbt(fields).map_err(io::Error::other)?;
        Self::validate_dimension(&result, true, dimension)?;
        let mut prepared = Prepared::stored(result, true);
        // Population runs at activation. Never repeat an already saved SPAWN.
        prepared.generated = status < ChunkStatus::Spawn;
        prepared.resumed = true;
        Ok(prepared)
    }

    // Light propagates across chunk borders. Only persist a completed light
    // pass when all eight neighbours are present. Streaming supplies the
    // remaining border chunks with their full neighbourhood later.
    pub(in crate::play::world) fn light_resumed(
        &self,
        columns: &mut [Prepared],
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let dim = self.dimension();
        for i in 0..columns.len() {
            let column = &columns[i];
            if !column.resumed || column.data.is_lit() {
                continue;
            }
            let pos = column.data.pos();
            let nearby = columns.iter().filter_map(|entry| {
                let other = entry.data.pos();
                (pos.x.abs_diff(other.x) <= 1 && pos.z.abs_diff(other.z) <= 1)
                    .then_some(entry.data.as_ref())
            });
            if nearby.clone().count() != 9 {
                continue;
            }
            let light = crate::lighting::compute(nearby, registry, dim.sections(), dim.skylight())?
                .into_iter()
                .find(|light| light.pos() == pos)
                .ok_or_else(|| invalid("missing resumed column light"))?;
            light.apply(Arc::make_mut(&mut columns[i].data))?;
        }
        Ok(())
    }

    pub(super) fn empty_copy_chunk(
        &self,
        pos: ChunkPos,
    ) -> Result<ChunkData, crate::chunk::ChunkError> {
        let dimension = self.dimension();
        let biome = match dimension {
            BuiltinDimension::Overworld => "minecraft:plains",
            BuiltinDimension::Nether => "minecraft:nether_wastes",
            BuiltinDimension::End => "minecraft:the_end",
        };
        ChunkData::new_flat(
            pos,
            dimension.min_section(),
            dimension.sections(),
            &[],
            biome,
        )
    }
}

// Replace only generated palettes. Section extensions, existing block entities,
// scheduled work and the Java structure graph belong to the saved record.
fn merge_generation(saved: &mut Compound, mut output: Compound, status: ChunkStatus) -> io::Result<()> {
    let Some(Tag::List(mut sections)) = output.remove("sections") else {
        return Err(invalid("missing generated sections"));
    };
    if let Some(Tag::List(original)) = saved.remove("sections") {
        for section in original {
            let Tag::Compound(mut old) = section else { return Err(invalid("invalid section")) };
            let target = sections.iter_mut().find_map(|entry| match entry {
                Tag::Compound(next) if next.get("Y") == old.get("Y") => Some(next),
                _ => None,
            });
            if let Some(next) = target {
                old.remove("block_states");
                if status < ChunkStatus::Biomes {
                    old.remove("biomes");
                }
                for (name, value) in old.iter() {
                    next.insert(name.clone(), value.clone());
                }
            } else {
                sections.push(Tag::Compound(old));
            }
        }
    }
    saved.insert("sections", Tag::List(sections));
    saved.remove("Heightmaps");

    if let Some(Tag::Compound(generated)) = output.remove("structures") {
        let mut structures = match saved.remove("structures") {
            None => Compound::new(),
            Some(Tag::Compound(value)) => value,
            _ => return Err(invalid("invalid saved structures")),
        };
        for (name, stage) in [
            ("starts", ChunkStatus::StructureStarts),
            ("References", ChunkStatus::StructureReferences),
        ] {
            if (status < stage || structures.get(name).is_none())
                && let Some(entries) = generated.get(name)
            {
                structures.insert(name, entries.clone());
            }
        }
        saved.insert("structures", Tag::Compound(structures));
    }

    for field in ["block_entities", "block_ticks", "fluid_ticks", "rustolia:pending_structure_spawns"] {
        let Some(Tag::List(entries)) = output.remove(field) else { continue };
        let mut old = match saved.remove(field) {
            None => Vec::new(),
            Some(Tag::List(entries)) => entries,
            _ => return Err(invalid("invalid protochunk queue")),
        };
        for entry in entries {
            let duplicate = old.iter().any(|other| match (&entry, other) {
                (Tag::Compound(a), Tag::Compound(b)) if !field.starts_with("rustolia:") => {
                    ["x", "y", "z", "i"].iter().all(|k| a.get(k) == b.get(k))
                }
                _ => entry == *other,
            });
            if !duplicate {
                old.push(entry);
            }
        }
        saved.insert(field, Tag::List(old));
    }
    if let Some(Tag::List(mut posts)) = output.remove("PostProcessing") {
        if let Some(previous) = saved.remove("PostProcessing") {
            let Tag::List(previous) = previous else { return Err(invalid("invalid protochunk posts")) };
            if previous.len() > posts.len() {
                return Err(invalid("too many protochunk post sections"));
            }
            for (old, new) in previous.into_iter().zip(&mut posts) {
                let (Tag::List(mut old), Tag::List(new)) = (old, new) else {
                    return Err(invalid("invalid protochunk post section"));
                };
                old.append(new);
                *new = old;
            }
        }
        saved.insert("PostProcessing", Tag::List(posts));
    }
    Ok(())
}

#[test]
fn saved_biomes_resume_terrain_without_losing_existing_data() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut save = Save::open(dir.path())?;
    let registry = RegistrySnapshot::load(crate::assets_path::resolve(crate::registry::VANILLA_SNAPSHOT))?;
    save.generator = Some(Arc::new(
        Generator::load(Arc::new(registry), crate::climate::BiomePreset::Overworld, 42)?
            .fresh_preview(false)?,
    ));
    let pos = ChunkPos::new(0, 0);
    let mut chunk = save.empty_copy_chunk(pos).map_err(io::Error::other)?;
    chunk.set_block(1, 240, 1, BlockState::new("minecraft:gold_block")).map_err(io::Error::other)?;
    let mut fields = chunk.into_nbt();
    fields.insert("Status", Tag::String("minecraft:biomes".into()));
    let refs = [("minecraft:village_plains", Tag::LongArray(vec![1]))].into_iter().collect();
    fields.insert("structures", Tag::Compound([("References", Tag::Compound(refs))].into_iter().collect()));
    let prepared = save.resume_copy_chunk(ChunkData::from_nbt(fields.clone()).unwrap())?;
    assert!(prepared.editable && prepared.resumed && prepared.generated);
    let mut columns = vec![prepared];
    for x in -1..=1 {
        for z in -1..=1 {
            let other = ChunkPos::new(x, z);
            if other != pos {
                columns.push(Prepared::stored(storage::flat_chunk(other), true));
            }
        }
    }
    save.light_resumed(&mut columns, save.generator().unwrap().dimension_registry())?;
    let data = &columns[0].data;
    assert!(*data.status() == "minecraft:full" && data.is_lit());
    assert!(*data.block(0, -64, 0).unwrap().name() != "minecraft:air");
    assert!(*data.block(1, 240, 1).unwrap().name() == "minecraft:gold_block");
    assert!(*data.biome(0, 64, 0).unwrap() == "minecraft:plains");
    let nbt = data.to_nbt();
    let Some(Tag::Compound(graph)) = nbt.get("structures") else { unreachable!() };
    let Some(Tag::Compound(old)) = fields.get("structures") else { unreachable!() };
    assert_eq!(graph.get("References"), old.get("References"));

    // At TERRAIN even air is authoritative. Recarving this same saved
    // volume would have filled its bottom layer with bedrock again.
    fields.insert("Status", Tag::String("minecraft:terrain".into()));
    let carved = save.resume_copy_chunk(ChunkData::from_nbt(fields).unwrap())?;
    assert!(*carved.data.block(0, -64, 0).unwrap().name() == "minecraft:air");
    assert!(*carved.data.block(1, 240, 1).unwrap().name() == "minecraft:gold_block");
    Ok(())
}

#[test]
fn late_java_protochunk_preserves_terrain_references_and_spawn_status() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let save = Save::open(dir.path())?;
    let pos = ChunkPos::new(1, 0);
    let mut chunk = storage::flat_chunk(pos);
    chunk.set_block(16, 80, 0, BlockState::new("minecraft:gold_block")).map_err(io::Error::other)?;
    let mut fields = chunk.into_nbt();
    let refs = [("minecraft:village_plains", Tag::LongArray(vec![42]))].into_iter().collect();
    fields.insert("structures", Tag::Compound([("References", Tag::Compound(refs))].into_iter().collect()));
    fields.insert("foreign", Tag::Long(123));
    for status in ["features", "initialize_light", "light", "spawn"] {
        fields.insert("Status", Tag::String(format!("minecraft:{status}").into()));
        let prepared = save.resume_copy_chunk(ChunkData::from_nbt(fields.clone()).unwrap())?;
        assert!(prepared.editable && prepared.resumed);
        assert_eq!(prepared.generated, status != "spawn");
        assert!(*prepared.data.status() == "minecraft:full");
        assert!(*prepared.data.block(16, 80, 0).unwrap().name() == "minecraft:gold_block");
        assert_eq!(prepared.data.to_nbt().get("structures"), fields.get("structures"));
        assert_eq!(prepared.data.to_nbt().get("foreign"), fields.get("foreign"));
    }
    Ok(())
}

#[test]
fn unknown_or_unresumable_java_stage_fails_instead_of_returning_void() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let save = Save::open(dir.path())?;
    let mut fields = storage::flat_chunk(ChunkPos::new(0, 0)).into_nbt();
    for status in ["demo:unknown", "minecraft:noise", "minecraft:biomes", "minecraft:terrain"] {
        fields.insert("Status", Tag::String(status.into()));
        let chunk = ChunkData::from_nbt(fields.clone()).unwrap();
        assert_eq!(save.resume_copy_chunk(chunk).err().unwrap().kind(), io::ErrorKind::Unsupported);
    }
    Ok(())
}
