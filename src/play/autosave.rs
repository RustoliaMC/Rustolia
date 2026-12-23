use super::LocalServer;
use crate::config::Autosave;
use std::io;
use std::time::Duration;

/// Canvas's global EnderPearls data contains only disconnected owners.
/// Shutdown also collects the live projectiles from all remaining regions.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum PearlSave {
    All,
    Suspended,
    KeepPrevious,
}

impl PearlSave {
    pub(super) fn selected(enabled: bool) -> Self {
        if enabled {
            Self::Suspended
        } else {
            Self::KeepPrevious
        }
    }
}

impl LocalServer {
    /// Periodic host checkpoint. EnderPearls is independent of player saves.
    pub fn autosave(&self, options: &Autosave) -> io::Result<()> {
        let pause = self
            .roster
            .checkpoints
            .pause_selected(Duration::from_secs(10), options.autosave_players)?;
        let mut result = self.time.save_selected(Some(options));
        if options.autosave_command_storage {
            result = result.and(self.command_storage.save(&self.directory));
        }
        if options.autosave_maps {
            result = result.and(self.world.save_maps());
        }
        // Dedicated save-off affects unforced level saves. The global save,
        // player checkpoint, manual save-all and shutdown remain independent.
        let save_levels = self.roster.limits.autosave();
        // Inventory transfers must not be committed on just the world side.
        // With no active players we can still save the ground and chunks.
        for level in self.worlds.active_levels() {
            if save_levels && level.world.runtime_autosave()
                && level.world.dimension() != crate::level::BuiltinDimension::Overworld
                && let Some(local) = &level.world.time
            {
                result = result.and(local.save_selected(Some(options)));
            }
            if save_levels && level.world.runtime_autosave() && pause.save_ground_and_chunks {
                result = result.and(
                    level
                        .world
                        .save_ground_and_chunks(PearlSave::selected(options.autosave_pearls)),
                );
            } else if options.autosave_pearls {
                // Active inventories still own the ground transaction.
                result = result.and(level.world.autosave_pearls());
            }
        }
        if options.autosave_pearls {
            result = result.and_then(|()| self.worlds.save_canvas_pearls());
        }
        result
    }
}

#[test]
#[ignore = "requires a current vanilla registry snapshot"]
fn map_autosave_controls_pixels_and_index_independently_of_manual_saves() -> io::Result<()> {
    use crate::level::{read_nbt_file, saved::data};
    use crate::nbt::{Limits, Tag};
    use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
    use std::fs;
    use std::sync::Arc;

    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let root = tempfile::tempdir()?;
    let dir = root.path().join("data/minecraft/maps");
    let index = dir.join("last_id.dat");
    let first = dir.join("0.dat");
    let disabled = Autosave {
        autosave_maps: false,
        ..Default::default()
    };
    let check = |last: i32, pixel: u8| -> io::Result<()> {
        let counter = read_nbt_file(&index, Limits::default(), true)?;
        assert_eq!(data(&counter)?.get("map"), Some(&Tag::Int(last)));
        let map = read_nbt_file(&first, Limits::default(), true)?;
        let Some(Tag::ByteArray(colors)) = data(&map)?.get("colors") else {
            panic!()
        };
        assert_eq!(colors.len(), 128 * 128);
        assert_eq!(colors[42], pixel);
        Ok(())
    };
    let host = LocalServer::start(root.path(), 0, registry.clone())?;
    let maps = host.world.maps.as_ref().unwrap();
    assert_eq!(maps.create(-65, 64)?, 0);
    assert!(maps.paint(0, &[(42, 12)])?);
    host.autosave(&disabled)?;
    assert!(!first.try_exists()?);
    assert!(!index.try_exists()?);

    host.autosave(&Autosave::default())?;
    check(0, 12)?;
    let before = (fs::read(&index)?, fs::read(&first)?);
    assert!(maps.paint(0, &[(42, 51)])?);
    assert_eq!(maps.scale(0)?, Some(1));
    host.autosave(&disabled)?;
    assert_eq!(before, (fs::read(&index)?, fs::read(&first)?));
    assert!(!dir.join("1.dat").try_exists()?);
    host.save_all(false)?;
    check(1, 51)?;
    assert!(dir.join("1.dat").is_file());

    assert!(maps.paint(0, &[(42, 81)])?);
    assert_eq!(maps.create(0, 0)?, 2);
    host.autosave(&disabled)?;
    check(1, 51)?;
    assert!(!dir.join("2.dat").try_exists()?);
    host.shutdown()?;
    check(2, 81)?;
    let host = LocalServer::start(root.path(), 0, registry)?;
    let maps = host.world.maps.as_ref().unwrap();
    assert_eq!(maps.get(0)?.unwrap().colors[42], 81);
    assert_eq!(maps.get(1)?.unwrap().scale, 1);
    assert!(maps.get(2)?.is_some());
    assert_eq!(maps.create(0, 0)?, 3);
    host.shutdown()
}
