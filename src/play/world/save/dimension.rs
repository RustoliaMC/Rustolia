use super::*;
use crate::generation::dimension::{directory_by_key, read_profile};
use crate::level::BuiltinDimension;

impl World {
    /// The primary save must already exist. Player data stays under the
    /// primary root. Terrain, random sequences and the local spawn are scoped.
    pub(in crate::play) fn open_dimension(
        root: &Path,
        settings: &PlaySettings,
        generator: Generator,
        generate_structures: bool,
    ) -> io::Result<(Self, Executor)> {
        let save = Save::open_dimension(root, generator, generate_structures)?;
        Self::start(root, settings, save)
    }
}

impl Save {
    pub(in crate::play::world) fn root(&self) -> &Path {
        self.marker.parent().expect("marker under save directory")
    }

    fn open_dimension(root: &Path, generator: Generator, structures: bool) -> io::Result<Self> {
        let id = generator.dimension();
        let custom = generator.custom_dimension();
        let key = custom.map_or(id.id(), |custom| custom.id.as_str());
        let (dimension, seed) = directory_by_key(root, key, Some(generator.seed()))?;
        let path = &dimension.path;
        let marker = path.join("rustolia.terrain");
        let (generator, lock) = if level::fresh_world(path)? {
            // Resolve required inputs and spawn before claiming a new save.
            let generator = if custom.is_some() {
                generator
            } else {
                generator.dimension_profile(structures)?
            };
            let at = spawn::dimension_spawn(&generator)?;
            if !level::fresh_world(path)? {
                return Err(invalid("dimension changed during spawn selection"));
            }
            let mut lock = MarkerLock::acquire(File::create_new(&marker)?)?;
            let mut file = File::create_new(path.join("terrain.seed"))?;
            file.write_all(generator.preview_metadata().as_bytes())?;
            file.sync_all()?;
            spawn::store(path, &generator, at)?;
            for dir in [
                dimension.region_dir(),
                dimension.poi_dir(),
                dimension.entities_dir(),
            ] {
                fs::create_dir(dir)?;
            }
            // Publish eligibility only after the full layout exists.
            lock.file.write_all(generation::MARKER)?;
            lock.file.sync_all()?;
            #[cfg(unix)]
            File::open(path)?.sync_all()?;
            (generator, lock)
        } else {
            let lock = MarkerLock::acquire(level::open_regular(&marker, true)?)?;
            lock.check(&marker, generation::MARKER)?;
            let generator = if custom.is_some() {
                Self::check_custom_profile(path, &generator)?;
                generator
            } else {
                generator.dimension_profile(read_profile(path, id, seed)?)?
            };
            for dir in [
                dimension.region_dir(),
                dimension.poi_dir(),
                dimension.entities_dir(),
            ] {
                level::check_directory(&dir)?;
            }
            (generator, lock)
        };
        let [x, y, z] = spawn::restore(path, &generator)?;
        let directory = dimension.region_dir();
        Ok(Self {
            journal: storage::PairJournal::open(&directory)?,
            directory,
            marker,
            lock: Some(Arc::new(lock)),
            session: None,
            java: None,
            java_hardcore: None,
            copies: Default::default(),
            terrain_write: Mutex::new(()),
            invalidated_light: Mutex::new(HashMap::new()),
            poi: Default::default(),
            pristine: Default::default(),
            foreground: Default::default(),
            background: Default::default(),
            difficulty: None,
            view_distance: None,
            simulation_distance: None,
            border: level::WorldBorder::default(),
            weather: SavedWeather::default(),
            generator: Some(Arc::new(generator)),
            spawn: Pose {
                pos: [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5],
                rotation: if dimension.id == BuiltinDimension::End.id() {
                    [90., 0.]
                } else {
                    [0., 0.]
                },
                grounded: false,
            },
            seed: Some(seed),
        })
    }

    fn check_custom_profile(path: &Path, generator: &Generator) -> io::Result<()> {
        let mut record = Vec::new();
        level::open_regular(&path.join("terrain.seed"), false)?
            .take(generation::PROFILE_LIMIT + 1)
            .read_to_end(&mut record)?;
        if record != generator.preview_metadata().as_bytes() {
            return Err(invalid("custom dimension generation profile changed"));
        }
        Ok(())
    }

    pub(super) fn check_dimension(&self) -> io::Result<()> {
        if let Some(java) = &self.java {
            java.check()?;
            if java.layout(self.dimension())?.region_dir() != self.directory {
                return Err(invalid("Java dimension directory changed while mounted"));
            }
            return level::check_directory(&self.directory);
        }
        if self.is_copy() {
            return self.check_copied_path();
        }
        let Some(generator) = self.generator() else {
            return Ok(());
        };
        let id = generator.dimension();
        let key = self.dimension_key();
        if key == BuiltinDimension::Overworld.id() {
            return Ok(());
        }
        let depth = 2 + key.split('/').count();
        let root = self
            .root()
            .ancestors()
            .nth(depth)
            .ok_or_else(|| invalid("invalid dimension path"))?;
        let (dimension, seed) = directory_by_key(root, key, None)?;
        if dimension.path != self.root()
            || self.directory != dimension.region_dir()
            || seed != generator.seed()
        {
            return Err(invalid("generated dimension changed"));
        }
        level::check_directory(&self.directory)?;
        if generator.custom_dimension().is_some() {
            return Self::check_custom_profile(self.root(), generator);
        }
        let enabled = read_profile(self.root(), id, seed)?;
        if enabled != matches!(generator.stage(), "bastions" | "end_cities") {
            return Err(invalid("dimension generation profile changed"));
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires registry and generated terrain snapshots"]
fn generated_dimensions_reopen_isolated_anvil_records() -> io::Result<()> {
    use crate::auxiliary::{Auxiliary, EntityChunk, PoiChunk};
    use crate::climate::BiomePreset;
    use crate::registry::VANILLA_SNAPSHOT;
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let generator = |preset| Generator::load(registry.clone(), preset, 0);
    let primary = Save::terrain(root, generator(BiomePreset::Overworld)?, None)?;
    let settings = PlaySettings::default();
    let key = ChunkPos::new(2, 2);
    for (preset, id, stage, material) in [
        (
            BiomePreset::Nether,
            BuiltinDimension::Nether,
            "nether_terrain",
            "minecraft:gold_block",
        ),
        (
            BiomePreset::End,
            BuiltinDimension::End,
            "end_features",
            "minecraft:iron_block",
        ),
    ] {
        let path = level::dimension_path(root, id.id())?;
        let open =
            |structures| World::open_dimension(root, &settings, generator(preset)?, structures);
        let (world, executor) = open(false)?;
        assert_eq!(world.dimension(), id);
        assert!(!path.join("players").try_exists()?);
        assert!(Auxiliary::open_generated(root, id).is_err());
        let spawn = world.spawn();
        if id == BuiltinDimension::End {
            assert_eq!(spawn.pos, [100.5, 49., 0.5]);
        } else {
            assert!((1.0..127.0).contains(&spawn.pos[1]));
        }
        let mut chunk = world.save.generator().unwrap().generate(key)?;
        chunk.prepare_preview(stage).map_err(io::Error::other)?;
        chunk
            .set_block(40, 100, 40, BlockState::new(material))
            .map_err(io::Error::other)?;
        world.save.write(&chunk)?;
        assert!(world.save.write(&storage::flat_chunk(key)).is_err());
        executor.shutdown().unwrap();
        drop(world);
        let mut aux = Auxiliary::open_generated(root, id)?;
        let mut poi = PoiChunk::new(key);
        assert!(poi.insert([40, 100, 40], "minecraft:nether_portal")?);
        aux.save_poi(&mut poi)?;
        aux.save_entities(&mut EntityChunk::new(key))?;
        drop(aux);
        let (world, executor) = open(true)?;
        assert_eq!(world.spawn(), spawn);
        assert_eq!(world.save.generator().unwrap().stage(), stage);
        let layout = level::Dimension {
            path,
            id: id.id().to_owned(),
        };
        let mut stored = RegionFile::open(layout.region_dir(), key.into())?
            .read_chunk(key)?
            .unwrap();
        assert_eq!(*stored.status(), "minecraft:biomes");
        stored.prepare_preview(stage).map_err(io::Error::other)?;
        assert_eq!(*stored.block(40, 100, 40).unwrap().name(), material);
        let services = Auxiliary::inspect(&layout)?;
        assert!(services.poi(key)?.unwrap().record([40, 100, 40]).is_some());
        assert_eq!(services.entities(key)?.unwrap().pos(), key);
        executor.shutdown().unwrap();
    }
    assert_eq!(primary.dimension(), BuiltinDimension::Overworld);
    assert!(!root.join(REGION.name()).try_exists()?);
    Ok(())
}
