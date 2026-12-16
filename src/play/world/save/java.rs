use super::*;
use crate::level::{BuiltinDimension, MountedJava};

impl World {
    pub(in crate::play) fn open_java(
        mount: Arc<MountedJava>,
        settings: &PlaySettings,
    ) -> io::Result<(Self, Executor)> {
        let root = mount.path.clone();
        Self::start(&root, settings, Save::open_java(mount)?)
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
        let (world, executor) = Self::start(&path, settings, Save::open_java(mount)?)?;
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
    fn open_java(mount: Arc<MountedJava>) -> io::Result<Self> {
        let id = mount.id;
        let metadata = mount.metadata()?;
        metadata.require_current()?;
        let dimension = mount.layout(id)?;
        let overrides = dimension.level_overrides()?;
        let settings = dimension.world_gen_settings()?;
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
        Ok(Self {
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
            generator: None,
            poi: Default::default(),
            pristine: Default::default(),
            foreground: Default::default(),
            background: Default::default(),
            seed: match settings {
                Some(settings) => Some(settings.seed),
                None => metadata.world_seed()?,
            },
            spawn,
        })
    }
}
