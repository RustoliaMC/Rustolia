use super::*;
use crate::level::{BuiltinDimension, MountedJava};
use crate::registry::VANILLA_SNAPSHOT;

impl World {
    pub(in crate::play) fn open_java(
        mount: Arc<MountedJava>,
        settings: &PlaySettings,
    ) -> io::Result<(Self, Executor)> {
        Self::start_java(mount, settings, None)
    }

    fn start_java(
        mount: Arc<MountedJava>,
        settings: &PlaySettings,
        registry: Option<&Arc<RegistrySnapshot>>,
    ) -> io::Result<(Self, Executor)> {
        let root = mount.path.clone();
        let (save, registry) = Save::open_java(mount, registry)?;
        let (mut world, executor) = Self::start(&root, settings, save)?;
        world.registry = registry;
        Ok((world, executor))
    }

    pub(in crate::play) fn open_java_dimension(
        &self,
        settings: &PlaySettings,
        id: BuiltinDimension,
    ) -> io::Result<Option<(Self, Executor, PathBuf)>> {
        let Some(mount) = self.save.java.as_ref().expect("Java world").dimension(id)? else {
            return Ok(None);
        };
        let path = mount.path.clone();
        let (world, executor) = Self::start_java(mount, settings, self.registry.as_ref())?;
        Ok(Some((world, executor, path)))
    }

    pub(in crate::play) fn in_place_java(&self) -> bool {
        self.save.java.is_some()
    }

    pub(in crate::play) fn flush_java_directories(&self) -> io::Result<()> {
        self.save.check_writer()?;
        File::open(&self.save.directory)?.sync_all()?;
        if self.dimension() == BuiltinDimension::Overworld {
            self.players.flush_directory()?;
            let data = self.save.root().join("data");
            if data.try_exists()? {
                level::check_directory(&data)?;
                File::open(data)?.sync_all()?;
            }
        }
        File::open(self.save.root())?.sync_all()
    }

    pub(in crate::play) fn java_hardcore(&self) -> Option<bool> {
        self.save.java_hardcore
    }
}

impl Save {
    fn open_java(
        mount: Arc<MountedJava>,
        registry: Option<&Arc<RegistrySnapshot>>,
    ) -> io::Result<(Self, Option<Arc<RegistrySnapshot>>)> {
        let id = mount.id;
        let metadata = mount.metadata()?;
        metadata.require_current()?;
        let dimension = mount.layout(id)?;
        let overrides = dimension.level_overrides()?;
        let options = mount.generation_options(&dimension, &metadata)?;
        let mut terrain = None;
        if let Some((seed, structures)) = options {
            match java_generator(&mount, registry, seed, structures) {
                Ok(pair) => terrain = Some(pair),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        let (generator, registry) = terrain.unzip();
        let (name, locked) = overrides.as_ref().map_or(
            (metadata.difficulty.as_str(), metadata.difficulty_locked),
            |local| (local.difficulty.as_str(), local.difficulty_locked),
        );
        let difficulty = match name {
            "peaceful" => crate::properties::Difficulty::Peaceful,
            "easy" => crate::properties::Difficulty::Easy,
            "normal" => crate::properties::Difficulty::Normal,
            "hard" => crate::properties::Difficulty::Hard,
            _ => return Err(invalid("invalid Java world difficulty")),
        };
        let game_time = overrides
            .as_ref()
            .map_or(metadata.game_time, |local| local.game_time);
        let border = dimension
            .world_border_at(game_time)?
            .map_or_else(|| metadata.world_border(game_time), Ok)?;
        let weather = SavedWeather::from_dimension_or(&dimension, || metadata.weather())?;
        let spawn = overrides
            .as_ref()
            .map_or(&metadata.spawn, |local| &local.spawn);
        let ([x, y, z], rotation) = if spawn.dimension == id.id() {
            (spawn.pos, [spawn.yaw, spawn.pitch])
        } else {
            match id {
                BuiltinDimension::Overworld => (spawn.pos, [spawn.yaw, spawn.pitch]),
                BuiltinDimension::Nether => ([0, 64, 0], [0., 0.]),
                BuiltinDimension::End => ([100, 49, 0], [90., 0.]),
            }
        };
        let spawn = Pose {
            pos: [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5],
            rotation,
            grounded: false,
        };
        if !super::super::game::allowed(spawn.pos) {
            return Err(invalid("Java world spawn outside supported bounds"));
        }
        let directory = dimension.region_dir();
        fs::create_dir_all(&directory)?;
        level::check_directory(&directory)?;
        let save = Self {
            journal: storage::PairJournal::open(&directory)?,
            directory,
            marker: mount.path.join("session.lock"),
            lock: None,
            session: None,
            java: Some(mount),
            java_hardcore: Some(
                overrides
                    .as_ref()
                    .map_or(metadata.hardcore, |local| local.hardcore),
            ),
            copies: Default::default(),
            difficulty: Some((difficulty, locked)),
            view_distance: overrides.as_ref().and_then(|local| local.view_distance),
            simulation_distance: overrides
                .as_ref()
                .and_then(|local| local.simulation_distance),
            border,
            weather,
            generator,
            poi: Default::default(),
            pristine: Default::default(),
            foreground: Default::default(),
            background: Default::default(),
            seed: options.map(|(seed, _)| seed),
            spawn,
        };
        Ok((save, registry))
    }
}

fn java_generator(
    mount: &MountedJava,
    registry: Option<&Arc<RegistrySnapshot>>,
    seed: i64,
    structures: bool,
) -> io::Result<(Arc<Generator>, Arc<RegistrySnapshot>)> {
    let registry = match registry {
        Some(registry) => registry.clone(),
        None => Arc::new(RegistrySnapshot::load(crate::assets_path::resolve(
            VANILLA_SNAPSHOT,
        ))?),
    };
    if registry.data_version() != DATA_VERSION as u32 {
        return Err(invalid("registry version does not match the Java world"));
    }
    let generator = Generator::load(registry.clone(), mount.terrain_preset(), seed)?;
    let generator = match mount.id {
        BuiltinDimension::Overworld => generator.fresh_preview(structures),
        BuiltinDimension::Nether | BuiltinDimension::End => generator.dimension_profile(structures),
    }?;
    Ok((Arc::new(generator), registry))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::nbt::{Compound, Tag};
    use crate::storage::replace_inline;
    use std::time::{Duration, Instant};

    fn write_record(region: &Path, pos: ChunkPos, fields: &Compound) -> io::Result<()> {
        replace_inline(
            region,
            RegionChunk {
                chunk: pos,
                timestamp: 125,
                compression: Compression::Gzip,
                bytes: &nbt::write_file(fields).map_err(io::Error::other)?,
            },
        )
    }

    #[test]
    #[ignore = "requires the terrain and registry snapshots"]
    fn mounted_java_generates_streams_and_checkpoints_missing_anvil_chunks() -> io::Result<()> {
        const SEED: i64 = 8675309;
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("java_world");
        fs::create_dir(&root)?;
        let region = root.join("region");
        fs::rename(crate::play::world::tests::java_world(&root), &region)?;
        for folder in ["DIM-1", "DIM1"] {
            fs::create_dir(root.join(folder))?;
        }
        let level_path = root.join("level.dat");
        let metadata = LevelSave::inspect(&root)?.metadata;
        let mut fields = metadata.fields().clone();
        fields.insert("foreign_level", Tag::Long(26));
        fields.insert(
            "WorldGenSettings",
            Tag::Compound(
                [
                    ("seed", Tag::Long(SEED)),
                    ("generate_features", Tag::Byte(0)),
                ]
                .into_iter()
                .collect(),
            ),
        );
        let metadata = level::LevelMetadata::from_nbt(
            [("Data", Tag::Compound(fields))].into_iter().collect(),
        )?;
        fs::remove_file(&level_path)?;
        metadata.write_new(&level_path)?;
        let level_bytes = fs::read(&level_path)?;
        let lock_path = root.join("session.lock");
        fs::write(&lock_path, "☃")?;
        let lock = fs::read(&lock_path)?;

        let existing = ChunkPos::new(0, 0);
        let original = BlockState::new("minecraft:diamond_block");
        let mut chunk = storage::flat_chunk(existing);
        chunk
            .set_block(0, 64, 0, original.clone())
            .map_err(io::Error::other)?;
        chunk
            .set_block(1, 64, 0, BlockState::new("minecraft:ender_chest"))
            .map_err(io::Error::other)?;
        assert!(chunk.set_ender_chest(1, 64, 0)?);
        let mut fields = chunk.into_nbt();
        fields.insert("foreign_chunk", Tag::Long(9876));
        let Some(Tag::List(entities)) = fields.get_mut("block_entities") else {
            panic!("expected the ender chest entity");
        };
        let [Tag::Compound(chest)] = entities.as_mut_slice() else {
            panic!("expected exactly one block entity");
        };
        chest.insert("foreign_block_entity", Tag::Int(26));
        write_record(&region, existing, &fields)?;

        let proto = ChunkPos::new(1, 0);
        let mut partial = storage::flat_chunk(proto).into_nbt();
        partial.insert("Status", Tag::String("minecraft:biomes".into()));
        write_record(&region, proto, &partial)?;
        let existing_file = region.join(RegionPos::from(existing).name());
        let existing_bytes = fs::read(&existing_file)?;

        let settings = PlaySettings::default();
        let boot = || World::open_java(MountedJava::primary(&root)?, &settings);
        let (world, executor) = boot()?;
        let world = Arc::new(world);
        assert!(world.in_place_java());
        let generator = world.save.generator().unwrap();
        assert_eq!(generator.seed(), SEED);
        assert!(!generator.has_structures());
        let (view, columns) = world.watch(existing)?;
        assert_eq!(view.block([0, 64, 0]), Some(original.clone()));
        let loaded = columns
            .iter()
            .find(|chunk| chunk.pos() == existing)
            .unwrap()
            .to_nbt();
        assert_eq!(loaded.get("foreign_chunk"), fields.get("foreign_chunk"));
        assert_eq!(loaded.get("block_entities"), fields.get("block_entities"));
        assert!(!world.set_block(&view, [16, 64, 0], original.clone())?);
        assert!(!world.save.read_columns(std::iter::once(proto), None)?.0[0].generated);
        drop(view);

        let fresh = ChunkPos::new(42, 10);
        let fresh_file = region.join(RegionPos::from(fresh).name());
        let position = [fresh.x * 16, 319, fresh.z * 16];
        assert_eq!(
            *world.spread_chunk(fresh)?.unwrap().status(),
            "minecraft:full"
        );
        let job = world.request_terrain(fresh, vec![fresh], true)?.unwrap();
        let deadline = Instant::now() + Duration::from_secs(120);
        let streamed = loop {
            if let Some(streamed) = job.poll()? {
                break streamed;
            }
            assert!(Instant::now() < deadline, "terrain stream timed out");
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(streamed.len(), 1);
        assert_eq!(streamed[0].pos, fresh);
        assert!(!streamed[0].payload(&world, false)?.is_empty());

        let (view, columns) = world.watch(fresh)?;
        let chunk = columns.iter().find(|chunk| chunk.pos() == fresh).unwrap();
        assert_eq!(chunk.data_version(), DATA_VERSION);
        assert_ne!(
            *chunk.block(position[0], -64, position[2]).unwrap().name(),
            "minecraft:air"
        );
        let lights = crate::lighting::compute(
            columns.iter().map(AsRef::as_ref),
            world.registry.as_deref().unwrap(),
            world.dimension().sections(),
            world.dimension().skylight(),
        )?;
        let mut lit = (**chunk).clone();
        lights
            .into_iter()
            .find(|light| light.pos() == fresh)
            .unwrap()
            .apply(&mut lit)?;
        assert_eq!(
            lit.sky_light(position[0], position[1], position[2]),
            Some(15)
        );
        assert!(!fresh_file.exists());

        // Exercise deferred owner edits so the checkpoint performs the first write.
        let dirty = world.dirty.clone();
        world.call(fresh, move |chunks| {
            let loaded = chunks.get_mut(&fresh).unwrap();
            let mut edited = (**loaded.chunk.read().unwrap()).clone();
            edited
                .set_block(
                    position[0],
                    position[1],
                    position[2],
                    BlockState::new("minecraft:emerald_block"),
                )
                .unwrap();
            loaded.replace(Arc::new(edited));
            dirty.mark(fresh, loaded);
        })?;
        world.save_chunks()?;
        let saved = RegionFile::open(&region, fresh.into())?
            .read_chunk(fresh)?
            .unwrap();
        assert_eq!(*saved.status(), "minecraft:full");
        assert_eq!(
            *saved
                .block(position[0], position[1], position[2])
                .unwrap()
                .name(),
            "minecraft:emerald_block"
        );
        assert!(world.set_block(&view, position, original.clone())?);
        world.save_chunks()?;

        // A record appearing after generation must defeat the absent-slot baseline.
        let conflict = ChunkPos::new(fresh.x + 1, fresh.z);
        write_record(&region, conflict, &storage::flat_chunk(conflict).into_nbt())?;
        assert!(
            world
                .set_block(
                    &view,
                    [conflict.x * 16, 319, conflict.z * 16],
                    original.clone()
                )
                .is_err()
        );
        assert_eq!(fs::read(&existing_file)?, existing_bytes);
        drop(view);
        drop(streamed);
        world.stop_streaming()?;
        executor.shutdown().unwrap();
        drop(world);

        let (world, executor) = boot()?;
        let (view, _) = world.watch(fresh)?;
        assert_eq!(view.block(position), Some(original.clone()));
        let (old, columns) = world.watch(existing)?;
        assert_eq!(old.block([0, 64, 0]), Some(original));
        let reloaded = columns
            .iter()
            .find(|chunk| chunk.pos() == existing)
            .unwrap()
            .to_nbt();
        assert_eq!(reloaded.get("foreign_chunk"), fields.get("foreign_chunk"));
        assert_eq!(reloaded.get("block_entities"), fields.get("block_entities"));
        assert_eq!(fs::read(&level_path)?, level_bytes);
        assert_eq!(fs::read(&lock_path)?, lock);
        drop((view, old));
        for (id, folder) in [
            (BuiltinDimension::Nether, "DIM-1"),
            (BuiltinDimension::End, "DIM1"),
        ] {
            let (child, executor, path) = world.open_java_dimension(&settings, id)?.unwrap();
            assert_eq!(path, root.join(folder));
            assert_eq!(child.seed(), Some(SEED));
            let generator = child.save.generator().unwrap();
            assert_eq!(generator.dimension(), id);
            assert!(!generator.has_structures());
            let center = ChunkPos::new(0, 0);
            let (view, _) = child.watch(center)?;
            let at = [0, id.build_range().end - 1, 0];
            assert!(child.set_block(&view, at, BlockState::new("minecraft:diamond_block"))?);
            child.save_chunks()?;
            let disk = RegionFile::open(path.join("region"), center.into())?
                .read_chunk(center)?
                .unwrap();
            assert_eq!(disk.min_section_y(), id.min_section());
            assert_eq!(*disk.status(), "minecraft:full");
            assert_eq!(
                *disk.block(at[0], at[1], at[2]).unwrap().name(),
                "minecraft:diamond_block"
            );
            drop(view);
            executor.shutdown().unwrap();
        }
        executor.shutdown().unwrap();
        Ok(())
    }
}
