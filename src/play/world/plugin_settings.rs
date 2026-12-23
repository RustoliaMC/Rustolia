//! Settings shared by plugin calls and simulation for the mounted world.
use super::*;

pub(super) struct RuntimeSettings {
    pub(super) autosave: bool,
    pub(super) monsters: bool,
    pub(super) animals: bool,
    pub(super) void_enabled: bool,
    pub(super) void_damage: f32,
    pub(super) void_offset: f64,
}

impl RuntimeSettings {
    pub(super) fn new(environment: crate::config::EnvironmentSettings) -> Self {
        Self {
            autosave: true,
            monsters: true,
            animals: true,
            void_enabled: environment.void_damage > 0.,
            void_damage: environment.void_damage,
            void_offset: environment.void_offset,
        }
    }
}

impl World {
    pub(in crate::play) fn runtime_void(&self) -> (f32, f64) {
        let settings = self.runtime_settings.read().unwrap();
        (
            if settings.void_enabled { settings.void_damage } else { 0. },
            settings.void_offset,
        )
    }

    pub(in crate::play) fn runtime_autosave(&self) -> bool {
        self.runtime_settings.read().unwrap().autosave
    }
}

impl WorldAccess {
    pub(crate) fn set_plugin_spawn_flags(
        &self,
        global: &WorldAccess,
        monsters: bool,
        animals: Option<bool>,
    ) -> Result<(), PluginBlockError> {
        let monsters = i64::from(monsters);
        let (field, value) = animals.map_or((1, monsters), |animals| (2, monsters | (i64::from(animals) << 1)));
        self.plugin_world_setting(global, field, Some(value)).map(|_| ())
    }

    pub fn plugin_world_setting(
        &self,
        global: &WorldAccess,
        field: i32,
        value: Option<i64>,
    ) -> Result<i64, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};

        let world = self.world.upgrade().ok_or(Unavailable)?;
        if value.is_some() && !global.live.owns_global() && !self.live.owns_global() {
            return Err(WrongOwner);
        }
        if field == 0 {
            if let Some(value) = value {
                if !matches!(value, 0 | 1) {
                    return Err(Unavailable);
                }
                world.difficulty.as_ref().ok_or(Unavailable)?.set_hardcore(value == 1);
                return Ok(0);
            }
            return Ok(i64::from(world.hardcore()));
        }
        if let Some(value) = value {
            let mut settings = world.runtime_settings.write().unwrap();
            match (field, value) {
                (1, 0 | 1) => settings.monsters = value == 1,
                (2, 0..=3) => {
                    settings.monsters = value & 1 != 0;
                    settings.animals = value & 2 != 0;
                }
                (3, 0 | 1) => settings.autosave = value == 1,
                (4, 0 | 1) => settings.void_enabled = value == 1,
                (5, _) if f32::from_bits(value as u32).is_finite() => {
                    settings.void_damage = f32::from_bits(value as u32);
                }
                (6, _) if f64::from_bits(value as u64).is_finite() => {
                    settings.void_offset = f64::from_bits(value as u64);
                }
                _ => return Err(Unavailable),
            }
            return Ok(0);
        }
        let settings = world.runtime_settings.read().unwrap();
        Ok(match field {
            1 => i64::from(settings.monsters),
            2 => i64::from(settings.animals),
            3 => i64::from(settings.autosave),
            4 => i64::from(settings.void_enabled),
            5 => i64::from(settings.void_damage.to_bits()),
            6 => settings.void_offset.to_bits() as i64,
            _ => return Err(Unavailable),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_settings_commit_on_global_owner() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let (world, executor) = World::open(root.path(), TickRate::default())?;
        let world = Arc::new(world);
        world.weak.set(Arc::downgrade(&world)).unwrap();
        let view = world.access();
        assert_eq!(view.plugin_world_setting(&view, 3, Some(0)), Err(PluginBlockError::WrongOwner));
        assert!(world.runtime_autosave());
        let (tx, rx) = mpsc::channel();
        world.live.schedule_global(1, None, move |_, _| {
            for (field, value) in [(2, 1), (3, 0), (4, 0), (5, i64::from(8.0_f32.to_bits()))] {
                assert_eq!(view.plugin_world_setting(&view, field, Some(value)), Ok(0));
            }
            assert_eq!(view.plugin_world_setting(&view, 1, None), Ok(1));
            assert_eq!(view.plugin_world_setting(&view, 2, None), Ok(0));
            let _ = tx.send(());
        }).map_err(io::Error::other)?;
        rx.recv_timeout(Duration::from_secs(5)).map_err(io::Error::other)?;
        assert!(!world.runtime_autosave());
        assert_eq!(world.runtime_void(), (0., -64.));
        assert_eq!(world.access().plugin_world_setting(&world.access(), 5, None), Ok(i64::from(8.0_f32.to_bits())));
        executor.shutdown().unwrap();
        Ok(())
    }
}
