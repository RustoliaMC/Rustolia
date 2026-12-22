//! SavedDataType world_clocks with the same lowercase data compound as
//! PackedClockStates.CODEC. Disposable saves keep game time in the
//! overlay. Mounted Java saves use the level metadata.

use super::{ClockState, WorldClocks, invalid};
use crate::chunk::DATA_VERSION;
use crate::level::saved::{SavedLevel, data, read_dimension};
use crate::level::{BuiltinDimension, LevelSave, LevelSource};
use crate::nbt::{Compound, Tag};
use crate::registry::RegistrySnapshot;
use std::io::{self, ErrorKind};
use std::path::Path;

const FILE: &str = "world_clocks.dat";
const TIME: &str = "rustolia:game_time";
const ADVANCE: &str = "rustolia:advance_time";

fn boolean(fields: &Compound, key: &str, default: bool) -> io::Result<bool> {
    match fields.get(key) {
        None => Ok(default),
        Some(Tag::Byte(value)) => Ok(*value != 0),
        _ => Err(invalid(format!("invalid clock boolean {key}"))),
    }
}

fn number(fields: &Compound, key: &str, default: f32) -> io::Result<f32> {
    match fields.get(key) {
        None => Ok(default),
        Some(Tag::Float(value)) if f32::from_bits(*value).is_finite() => Ok(f32::from_bits(*value)),
        _ => Err(invalid(format!("invalid clock float {key}"))),
    }
}

impl ClockState {
    fn read(fields: &Compound) -> io::Result<Self> {
        let Some(&Tag::Long(total_ticks)) = fields.get("total_ticks") else {
            return Err(invalid("missing or invalid clock total_ticks"));
        };
        let partial_tick = number(fields, "partial_tick", 0.)?;
        let rate = number(fields, "rate", 1.)?;
        if rate <= 0. {
            return Err(invalid("clock rate must be positive"));
        }
        Ok(Self {
            total_ticks,
            partial_tick,
            rate,
            paused: boolean(fields, "paused", false)?,
        })
    }

    fn write(&self, fields: &mut Compound) {
        fields.insert("total_ticks", Tag::Long(self.total_ticks));
        for (key, tag, default) in [
            (
                "partial_tick",
                Tag::Float(self.partial_tick.to_bits()),
                self.partial_tick.to_bits() == 0,
            ),
            ("rate", Tag::Float(self.rate.to_bits()), self.rate == 1.),
            ("paused", Tag::Byte(1), !self.paused),
        ] {
            if default {
                fields.remove(key);
            } else {
                fields.insert(key, tag);
            }
        }
    }
}

fn nested<'a>(fields: &'a mut Compound, key: &str) -> &'a mut Compound {
    if fields.get(key).is_none() {
        fields.insert(key, Tag::Compound(Compound::new()));
    }
    let Some(Tag::Compound(child)) = fields.get_mut(key) else {
        unreachable!("validated clock compound")
    };
    child
}

impl WorldClocks {
    /// A shared manager starts from the server's world_clocks, not from
    /// the Overworld's custom time. Keep local game time and advance_time
    /// with the level, including when switching back to per-world clocks.
    pub(crate) fn use_server_clock(&mut self) -> io::Result<()> {
        let target = self
            .target
            .as_ref()
            .ok_or_else(|| invalid("no clock store"))?;
        let saved = match target.server().read(FILE)? {
            Some(root) => Some(root),
            None => match target.imported()? {
                Some(world) => crate::level::saved::read_saved(&world, FILE)?,
                None => None,
            },
        };
        let inactive = Box::new(self.to_nbt());
        if let Some(root) = saved {
            let (time, advance) = (self.game_time, self.advance_time);
            self.load(root)?;
            (self.game_time, self.advance_time) = (time, advance);
        } else {
            self.root = Compound::new();
            for clock in &mut self.clocks {
                clock.state = ClockState::default();
            }
        }
        self.shared = Some(super::SharedClock::Server {
            inactive,
            day: Default::default(),
        });
        self.publish_day();
        Ok(())
    }

    pub(crate) fn dimension(&self) -> BuiltinDimension {
        self.target
            .as_ref()
            .map_or(BuiltinDimension::Overworld, |target| target.dimension)
    }

    /// The owner must keep its world lock while this store is live. The
    /// outer disposable directory alone is a write target, including for
    /// copied worlds which are initially seeded from their Java metadata.
    pub fn open_disposable(
        root: impl AsRef<Path>,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        Self::open_level(root.as_ref(), registry, BuiltinDimension::Overworld)
    }

    pub(crate) fn open_level(
        root: &Path,
        registry: &RegistrySnapshot,
        id: BuiltinDimension,
    ) -> io::Result<Self> {
        let mount = crate::level::MountedJava::lookup(root)?;
        let root = SavedLevel::open(root, id)?;
        let mut result = Self::from_registry(registry)?;
        if let Some(saved) = root.read(FILE)? {
            result.load(saved)?;
        } else if let Some(world) = root.imported()? {
            result.seed_copy(&world, id)?;
        }
        if let Some(mount) = mount {
            let metadata = mount.metadata()?;
            let layout = mount.layout(id)?;
            result.game_time = layout
                .level_overrides()?
                .map_or(metadata.game_time, |local| local.game_time);
        }
        result.target = Some(root);
        Ok(result)
    }

    fn seed_copy(&mut self, world: &Path, id: BuiltinDimension) -> io::Result<()> {
        let level = LevelSave::inspect(world)?;
        level.metadata.require_current()?;
        if level.source != LevelSource::Primary {
            return Err(invalid("missing primary level metadata for clock import"));
        }
        let dimension = level.dimensions.iter().find(|d| d.id == id.id());
        let read = |file| read_dimension(world, dimension, id, file);
        if let Some(saved) = read(FILE)? {
            self.load(saved)?;
        }
        self.game_time = level.metadata.game_time;
        if let Some(dimension) = dimension
            && let Some(overrides) = dimension.level_overrides()?
        {
            self.game_time = overrides.game_time;
        }
        self.advance_time = match read("game_rules.dat")? {
            Some(rules) => boolean(data(&rules)?, "minecraft:advance_time", true)?,
            None => true,
        };
        Ok(())
    }

    /// Parse a current SavedData file without granting write access.
    pub fn from_nbt(registry: &RegistrySnapshot, root: Compound) -> io::Result<Self> {
        let mut result = Self::from_registry(registry)?;
        result.load(root)?;
        Ok(result)
    }

    fn load(&mut self, root: Compound) -> io::Result<()> {
        let fields = data(&root)?;
        for clock in &mut self.clocks {
            clock.state = match fields.get(&clock.name) {
                Some(Tag::Compound(state)) => ClockState::read(state)?,
                None => ClockState::default(),
                _ => return Err(invalid("invalid clock saved state")),
            };
        }
        self.game_time = match root.get(TIME) {
            None => 0,
            Some(&Tag::Long(value)) => value,
            _ => return Err(invalid("invalid clock game time")),
        };
        self.advance_time = boolean(&root, ADVANCE, true)?;
        self.root = root;
        Ok(())
    }

    /// Preserve custom root, clock, and state fields on a read-edit-save.
    pub fn to_nbt(&self) -> Compound {
        let mut root = self.root.clone();
        root.insert("DataVersion", Tag::Int(DATA_VERSION));
        root.insert(TIME, Tag::Long(self.game_time));
        root.insert(ADVANCE, Tag::Byte(i8::from(self.advance_time)));
        let data = nested(&mut root, "data");
        for clock in &self.clocks {
            clock.state.write(nested(data, &clock.name));
        }
        root
    }

    /// Atomically replace the disposable file after syncing its new bytes.
    pub fn save(&self) -> io::Result<()> {
        let root = self.target.as_ref().ok_or_else(|| {
            io::Error::new(
                ErrorKind::PermissionDenied,
                "clocks have no disposable target",
            )
        })?;
        let mount = root.mounted_java()?;
        let mut clocks = self.to_nbt();
        if mount.is_some() {
            clocks.remove(TIME);
        }
        if let Some(super::SharedClock::Server { inactive, .. }) = &self.shared {
            let mut local = (**inactive).clone();
            if mount.is_some() {
                local.remove(TIME);
            } else {
                local.insert(TIME, Tag::Long(self.game_time));
            }
            local.insert(ADVANCE, Tag::Byte(i8::from(self.advance_time)));
            root.server().write(FILE, &clocks)?;
            root.write(FILE, &local)?;
        } else {
            root.write(FILE, &clocks)?;
        }
        if let Some(mount) = mount {
            mount.save_game_time(self.game_time)?;
        }
        Ok(())
    }
}

#[test]
fn mount_reads_canonical_time_and_saves_both_java_clocks() -> io::Result<()> {
    use crate::level::MountedJava;
    use std::fs;

    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let level = crate::nbt::snbt::compound(&format!(
        "{{Data:{{DataVersion:{DATA_VERSION},version:19133,Version:{{Id:{DATA_VERSION},Series:main}},Time:12L,Extra:7}}}}"
    ))?;
    fs::write(
        root.join("level.dat"),
        crate::nbt::encode_gzip_save(&level)?,
    )?;
    let mount = MountedJava::primary(root)?;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let old_clock = WorldClocks::from_registry(&registry)?;
    let mut stale = old_clock.to_nbt();
    stale.insert(TIME, Tag::Long(9000));
    let store = SavedLevel::open(root, BuiltinDimension::Overworld)?;
    store.write(FILE, &stale)?;

    let mut clocks = WorldClocks::open_level(root, &registry, BuiltinDimension::Overworld)?;
    assert_eq!(clocks.game_time(), 12);
    clocks.tick();
    clocks.save()?;
    assert_eq!(mount.metadata()?.game_time, 13);
    assert_eq!(mount.metadata()?.fields().get("Extra"), Some(&Tag::Int(7)));
    assert_eq!(crate::level::read_gzip(&root.join("level.dat_old"))?, level);
    assert!(store.read(FILE)?.unwrap().get(TIME).is_none());

    fs::create_dir(root.join("DIM-1"))?;
    let nether = mount.dimension(BuiltinDimension::Nether)?.unwrap();
    let mut clocks = WorldClocks::open_level(&nether.path, &registry, BuiltinDimension::Nether)?;
    assert_eq!(clocks.game_time(), 13);
    clocks.tick();
    clocks.save()?;
    assert_eq!(mount.metadata()?.game_time, 13);
    assert_eq!(
        nether
            .layout(BuiltinDimension::Nether)?
            .level_overrides()?
            .unwrap()
            .game_time,
        14
    );
    assert_eq!(
        WorldClocks::open_level(&nether.path, &registry, BuiltinDimension::Nether)?.game_time(),
        14
    );
    Ok(())
}
