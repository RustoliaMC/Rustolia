//! The initial spawn still comes from the flat, terrain or copied save.
//! Disposable saves keep changes beside their marker. Mounted saves write
//! the canonical Java spawn and update the dimension override.
use super::*;
use crate::nbt::{Compound, Tag};
use level::BuiltinDimension;
use tempfile::NamedTempFile;

const FILE: &str = "rustolia.spawn.dat";

fn spawn_file(save: &Save) -> PathBuf {
    // Copied dimensions share one outer marker. Keep overrides there and
    // leave the copied Java data files untouched.
    let name = match (save.is_copy(), save.dimension()) {
        (true, level::BuiltinDimension::Nether) => "rustolia.the_nether.spawn.dat",
        (true, level::BuiltinDimension::End) => "rustolia.the_end.spawn.dat",
        _ => FILE,
    };
    save.marker.with_file_name(name)
}
const HISTORY: usize = 128;

pub(in crate::play::world) struct WorldSpawn {
    live: Mutex<Journal>,
    // Only caller threads serialize file writes. Readers, protection checks,
    // and the global callback never acquire this mutex.
    disk: Mutex<Disk>,
}

// Each level has its own saved position. A successful /setworldspawn
// also selects that dimension for the server, even without a position
// change. Persist this ordering in the same atomic write as the position.
#[derive(Clone)]
struct Selection {
    dimension: BuiltinDimension,
    key: Arc<str>,
    pose: Pose,
    order: i64,
}

pub(in crate::play::world) struct Compass {
    selected: Mutex<Selection>,
    // Only command workers serialize across levels; never a tick owner.
    writer: Mutex<()>,
}

impl Compass {
    pub(in crate::play::world) fn new(save: &Save, spawn: &WorldSpawn) -> Self {
        let state = spawn.live.lock().unwrap();
        Self {
            selected: Mutex::new(Selection {
                dimension: save.dimension(),
                key: Arc::from(save.dimension_key()),
                pose: state.pose,
                order: state.order,
            }),
            writer: Mutex::new(()),
        }
    }
}

struct Journal {
    pose: Pose,
    order: i64,
    revision: u64,
    changes: VecDeque<Pose>,
}

impl Journal {
    fn publish(&mut self, pose: Pose, order: i64) {
        self.order = order;
        // ServerLevel.setRespawnData compares both the position and angles.
        if self.pose == pose {
            return;
        }
        if self.changes.len() == HISTORY {
            self.changes.pop_front();
        }
        self.changes.push_back(pose);
        self.revision = self.revision.wrapping_add(1);
        self.pose = pose;
    }

    fn poll(&self, cursor: &mut u64) -> Vec<Pose> {
        let count = self
            .revision
            .wrapping_sub(*cursor)
            .min(self.changes.len() as u64);
        *cursor = self.revision;
        self.changes
            .range(self.changes.len() - count as usize..)
            .copied()
            .collect()
    }
}

struct Disk {
    previous: Option<Compound>,
    durable: Option<(Pose, i64)>,
}

fn pose([x, y, z]: [i32; 3], rotation: [f32; 2]) -> Pose {
    Pose {
        pos: [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5],
        rotation,
        grounded: false,
    }
}

fn input(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn target(pos: [i32; 3], [yaw, pitch]: [f32; 2]) -> io::Result<Pose> {
    if !yaw.is_finite() || !pitch.is_finite() {
        return Err(input("Invalid spawn rotation"));
    }
    let mut yaw = yaw % 360.;
    if yaw >= 180. {
        yaw -= 360.;
    } else if yaw < -180. {
        yaw += 360.;
    }
    let desired = pose(pos, [yaw, pitch.clamp(-90., 90.)]);
    if !crate::play::game::allowed(desired.pos) {
        return Err(input("Position is outside playable world bounds"));
    }
    Ok(desired)
}

fn read(path: &Path) -> io::Result<Option<Compound>> {
    match level::read_gzip(path) {
        Ok(root) => Ok(Some(root)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn decode(root: &Compound, save: &Save) -> io::Result<Pose> {
    let fields = level::saved::data(root)?;
    let (
        Some(Tag::String(dimension)),
        Some(Tag::IntArray(pos)),
        Some(&Tag::Float(yaw)),
        Some(&Tag::Float(pitch)),
    ) = (
        fields.get("dimension"),
        fields.get("pos"),
        fields.get("yaw"),
        fields.get("pitch"),
    )
    else {
        return Err(invalid("invalid world spawn"));
    };
    let angles = [f32::from_bits(yaw), f32::from_bits(pitch)];
    let pos = pos
        .as_slice()
        .try_into()
        .map_err(|_| invalid("invalid world spawn coordinates"))?;
    let result = pose(pos, angles);
    if *dimension != save.dimension_key()
        || (save.dimension_key() != BuiltinDimension::Overworld.id()
            && !save.section_range().contains(&(pos[1] >> 4)))
        || !(-180.0..=180.0).contains(&angles[0])
        || !(-90.0..=90.0).contains(&angles[1])
        || !crate::play::game::allowed(result.pos)
    {
        return Err(invalid("unsupported world spawn"));
    }
    Ok(result)
}

impl Disk {
    fn store(
        &mut self,
        save: &Save,
        desired: Pose,
        order: i64,
        selected: bool,
        publish: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        if self.durable == Some((desired, order)) {
            return publish();
        }
        save.check_writer()?;
        if let Some(mount) = &save.java {
            publish()?;
            self.durable = None;
            mount.save_spawn(
                level::Spawn {
                    dimension: save.dimension_key().into(),
                    pos: desired.pos.map(|v| v.floor() as i32),
                    yaw: desired.rotation[0],
                    pitch: desired.rotation[1],
                },
                selected,
            )?;
            self.durable = Some((desired, order));
            return Ok(());
        }
        let path = spawn_file(save);
        let dir = path.parent().unwrap();
        level::check_directory(dir)?;
        if read(&path)? != self.previous {
            return Err(invalid("world spawn changed outside the running server"));
        }
        let mut root = self.previous.clone().unwrap_or_default();
        let mut fields = match root.remove("data") {
            Some(Tag::Compound(fields)) => fields,
            _ => Compound::new(),
        };
        fields.insert("dimension", Tag::String(save.dimension_key().into()));
        if order == 0 {
            fields.remove("spawn_order");
        } else {
            fields.insert("spawn_order", Tag::Long(order));
        }
        fields.insert(
            "pos",
            Tag::IntArray(desired.pos.map(|v| v.floor() as i32).into()),
        );
        fields.insert("yaw", Tag::Float(desired.rotation[0].to_bits()));
        fields.insert("pitch", Tag::Float(desired.rotation[1].to_bits()));
        root.insert("DataVersion", Tag::Int(DATA_VERSION));
        root.insert("data", Tag::Compound(fields));
        let mut stage = NamedTempFile::new_in(dir)?;
        stage.write_all(&nbt::encode_gzip_save(&root)?)?;
        stage.as_file().sync_all()?;
        // Stage before the global publication. A failed final rename or
        // directory sync leaves the current value dirty for a full save.
        publish()?;
        self.durable = None;
        if self.previous.is_some() {
            stage.persist(&path)?;
        } else {
            stage.persist_noclobber(&path)?;
        }
        self.previous = Some(root);
        #[cfg(unix)]
        File::open(dir)?.sync_all()?;
        self.durable = Some((desired, order));
        Ok(())
    }
}

impl Save {
    fn check_spawn_chunk(&self, pose: Pose) -> io::Result<()> {
        if self.is_copy() {
            let center = pose.chunk();
            if !self
                .load(center, None)?
                .iter()
                .any(|v| v.data.pos() == center && v.editable)
            {
                return Err(input(
                    "The copied dimension has no full chunk at this position",
                ));
            }
        }
        Ok(())
    }
}

impl WorldSpawn {
    pub(in crate::play::world) fn open(save: &Save) -> io::Result<Self> {
        let previous = if save.java.is_some() {
            None
        } else {
            read(&spawn_file(save))?
        };
        let mut order = match previous
            .as_ref()
            .map(level::saved::data)
            .transpose()?
            .and_then(|data| data.get("spawn_order"))
        {
            None => 0, // legacy marker or a Java level
            Some(&Tag::Long(value)) if value > 0 => value,
            _ => return Err(invalid("invalid spawn order")),
        };
        if let Some(mount) = &save.java {
            let primary = level::LevelSave::inspect(mount.primary_path())?.metadata;
            order = i64::from(primary.paper_spawn_dimension == save.dimension_key());
        }
        let pose = if let Some(root) = &previous {
            let saved = decode(root, save)?;
            save.check_spawn_chunk(saved)?;
            saved
        } else {
            save.spawn
        };
        Ok(Self {
            live: Mutex::new(Journal {
                pose,
                order,
                revision: 0,
                changes: VecDeque::new(),
            }),
            disk: Mutex::new(Disk {
                previous,
                durable: Some((pose, order)),
            }),
        })
    }

    pub(in crate::play::world) fn get(&self) -> Pose {
        self.live.lock().unwrap().pose
    }
}

impl WorldAccess {
    /// Publish the level spawn on the server's global owner and return the
    /// previous pose from the same journal transaction. The save worker
    /// persists the journal and connection threads send its revisions.
    pub fn plugin_set_spawn(
        &self,
        primary: &Self,
        pos: [i32; 3],
        rotation: [f32; 2],
    ) -> Option<PlayerLocation> {
        if !primary.live.owns_global()
            || primary.live.is_stopped()
            || self.live.is_stopped()
            || !self.compass.ptr_eq(&primary.compass)
        {
            return None;
        }
        let desired = target(pos, rotation).ok()?;
        let world = self.world.upgrade()?;
        if world.builtin_dimension() != Some(BuiltinDimension::Overworld)
            && !world.save.section_range().contains(&(pos[1] >> 4))
        {
            return None;
        }
        let spawn = self.spawn.upgrade()?;
        let compass = self.compass.upgrade()?;
        // Copied saves only accept full columns. The global owner can
        // consult resident snapshots without loading anything from disk.
        let full = if self.copied {
            self.chunk_stores
                .lock()
                .ok()?
                .values()
                .filter_map(Weak::upgrade)
                .any(|store| {
                    store.try_lock().is_ok_and(|chunks| {
                        chunks
                            .get(&desired.chunk())
                            .is_some_and(|column| column.editable)
                    })
                })
        } else {
            true
        };
        let mut local = spawn.live.lock().ok()?;
        let previous = local.pose;
        if !full && desired.chunk() != previous.chunk() {
            return None;
        }
        let mut selected = compass.selected.lock().ok()?;
        let order = local.order;
        local.publish(desired, order);
        if &*selected.key == world.dimension_key() {
            selected.pose = desired;
        }
        Some(previous.into())
    }
}

impl World {
    pub(in crate::play) fn share_compass(&mut self, primary: &Self) {
        let candidate = self.compass.selected.lock().unwrap().clone();
        self.compass = primary.compass.clone();
        let mut current = self.compass.selected.lock().unwrap();
        if candidate.order > current.order
            || (candidate.order == 0
                && current.order == 0
                && self
                    .save
                    .session
                    .as_ref()
                    .is_some_and(|lease| lease.paper_spawn))
        {
            *current = candidate;
        }
    }

    // MinecraftServer caches the adjusted spawn for the console and
    // default-spawn packets. Per-level saves and live notices retain the
    // command position itself.
    pub(in crate::play) fn adjust_initial_compass(&self) -> io::Result<()> {
        let _writer = self.compass.writer.lock().unwrap();
        let (key, spawn) = self.spawn_source_key();
        if &*key == self.dimension_key() {
            let adjusted = self.adjusted_spawn(spawn)?;
            self.compass.selected.lock().unwrap().pose = adjusted;
        }
        Ok(())
    }

    fn adjusted_spawn(&self, spawn: Pose) -> io::Result<Pose> {
        let time = self.time.as_ref().map_or(0, |clock| clock.game_time());
        let border = self.border_at(time);
        let [[x0, x1], [z0, z1]] = border.edges(self.border.limit);
        if (x0..x1).contains(&spawn.pos[0].floor()) && (z0..z1).contains(&spawn.pos[2].floor()) {
            return Ok(spawn);
        }
        let x = border.center_x.floor() as i32;
        let z = border.center_z.floor() as i32;
        let key = ChunkPos::new(x >> 4, z >> 4);
        // Request a single read-only FULL column. Foreign saves can be
        // sparse; do not manufacture a new spawn on a missing column.
        let snapshot = self.portal_columns(key, vec![(key, crate::ticket::FULL_CHUNK_LEVEL)])?;
        let Some(chunk) = snapshot.chunk(key) else {
            return Ok(spawn);
        };
        let bounds = self.build_range();
        let top = match chunk
            .heightmap("MOTION_BLOCKING", x, z, bounds.len() as u32)
            .map_err(io::Error::other)?
        {
            Some(y) => y,
            None => {
                let Some(registry) = self.registry.as_ref() else {
                    return Ok(spawn);
                };
                let bottom = bounds.start;
                bounds
                    .rev()
                    .find(|&y| {
                        chunk
                            .block(x, y, z)
                            .and_then(|block| registry.chunk_metadata(block))
                            .is_some_and(|meta| meta.motion_blocking)
                    })
                    .map_or(bottom, |y| y + 1)
            }
        };
        Ok(pose([x, top, z], spawn.rotation))
    }

    pub(in crate::play) fn spawn_source_key(&self) -> (Arc<str>, Pose) {
        let current = self.compass.selected.lock().unwrap();
        (current.key.clone(), current.pose)
    }

    pub(in crate::play) fn spawn_source(&self) -> (BuiltinDimension, Pose) {
        let current = self.compass.selected.lock().unwrap();
        (current.dimension, current.pose)
    }

    /// The initial packet uses the server default. Later changes are
    /// broadcast only in the level whose position or angles changed.
    pub(in crate::play) fn initial_spawn_key(&self, cursor: &mut u64) -> (Arc<str>, Pose) {
        let state = self.world_spawn.live.lock().unwrap();
        *cursor = state.revision;
        self.spawn_source_key()
    }

    pub(in crate::play) fn initial_spawn(&self, cursor: &mut u64) -> (BuiltinDimension, Pose) {
        let state = self.world_spawn.live.lock().unwrap();
        *cursor = state.revision;
        self.spawn_source()
    }

    pub(in crate::play) fn sync_spawn(&self, cursor: &mut u64) -> Pose {
        self.initial_spawn(cursor).1
    }

    pub(in crate::play) fn poll_spawn(&self, cursor: &mut u64) -> Vec<Pose> {
        self.world_spawn.live.lock().unwrap().poll(cursor)
    }

    pub(in crate::play) fn save_spawn(&self) -> io::Result<()> {
        let _writer = self.compass.writer.lock().unwrap();
        let mut disk = self.world_spawn.disk.lock().unwrap();
        let (pose, order) = {
            let local = self.world_spawn.live.lock().unwrap();
            (local.pose, local.order)
        };
        let selected = &*self.compass.selected.lock().unwrap().key == self.dimension_key();
        disk.store(&self.save, pose, order, selected, || Ok(()))
    }

    /// Called by the console or connection thread. File preparation and
    /// persistence must never run on a region or global tick owner.
    pub(in crate::play) fn set_spawn(&self, pos: [i32; 3], rotation: [f32; 2]) -> io::Result<Pose> {
        let desired = target(pos, rotation)?;
        if self.builtin_dimension() != Some(BuiltinDimension::Overworld)
            && !self.save.section_range().contains(&(pos[1] >> 4))
        {
            return Err(input("Position is outside dimension build height"));
        }
        if self.live.on_tick_owner() || self.live.is_stopped() {
            return Err(io::Error::other(
                "world spawn requires an active command worker",
            ));
        }
        let dimension = self.dimension();
        let _writer = self.compass.writer.lock().unwrap();
        let key: Arc<str> = Arc::from(self.dimension_key());
        let current = self.compass.selected.lock().unwrap().clone();
        let (order, adjusted) = if key == current.key && desired == self.spawn() {
            (current.order, current.pose)
        } else {
            let next = current
                .order
                .checked_add(1)
                .ok_or_else(|| invalid("spawn order overflow"))?;
            (next, self.adjusted_spawn(desired)?)
        };
        let mut disk = self.world_spawn.disk.lock().unwrap();
        if self.save.is_copy() && desired.chunk() != self.spawn().chunk() {
            let mut stripes = grid(desired.chunk()).map(stripe).collect::<Vec<_>>();
            stripes.sort_unstable();
            stripes.dedup();
            let _guards = stripes
                .into_iter()
                .map(|i| self.files[i].lock().unwrap())
                .collect::<Vec<_>>();
            self.save.check_spawn_chunk(desired)?;
        }
        let state = self.world_spawn.clone();
        let compass = self.compass.clone();
        let apply = move || {
            let mut local = state.live.lock().unwrap();
            local.publish(desired, order);
            *compass.selected.lock().unwrap() = Selection {
                dimension,
                key: key.clone(),
                pose: adjusted,
                order,
            };
            Ok(())
        };
        disk.store(&self.save, desired, order, true, || {
            if let Some(time) = &self.time {
                time.on_global(self, move |_| apply())
            } else {
                apply()
            }
        })?;
        Ok(desired)
    }
}

#[test]
fn world_spawn_tracks_rotation_protection_and_external_replacements() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join(FILE);
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    fs::write(
        dir.path().join("ops.json"),
        r#"[{"uuid":"12345678-1234-1234-1234-123456789012","name":"Alex"}]"#,
    )?;
    world.protect_spawn(3, Arc::new(Operators::load(dir.path(), 4)?));
    let guard = world.spawn_protection.clone().unwrap();
    let mut cursor = 0;
    let old = world.sync_spawn(&mut cursor);
    assert_eq!(old, Pose::default());
    world.save_spawn()?;
    assert!(!file.try_exists()?);
    assert!(guard.applies([40, 90, 40], [0; 16]));
    let pos = [-13, 64, 80];
    let first = world.set_spawn(pos, [540., 100.])?;
    assert_eq!(first.rotation, [-180., 90.]);
    assert_eq!(first.pos, [-12.5, 64., 80.5]);
    assert!(guard.applies(pos, [0; 16]));
    assert!(!guard.applies([40, 90, 40], [0; 16]));
    let last = world.set_spawn(pos, [45., -10.])?;
    world.set_spawn(pos, last.rotation)?;
    assert_eq!(world.poll_spawn(&mut cursor), [first, last]);
    assert!(world.poll_spawn(&mut cursor).is_empty());
    assert_eq!(
        decode(&level::read_gzip(&file)?, &world.save)?,
        last
    );
    let bytes = fs::read(&file)?;
    fs::write(&file, b"bad")?;
    assert!(world.set_spawn(pos, [0.; 2]).is_err());
    assert_eq!(world.spawn(), last);
    assert_eq!(fs::read(&file)?, b"bad");
    executor.shutdown().unwrap();
    drop(world);
    assert!(World::open(dir.path(), TickRate::default()).is_err());
    fs::write(&file, bytes)?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    assert_eq!(world.spawn(), last);
    executor.shutdown().unwrap();
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn world_spawn_keeps_copied_metadata_and_rejects_missing_chunks() -> io::Result<()> {
    let source = tempfile::tempdir()?;
    let target = tempfile::tempdir()?;
    crate::play::world::tests::java_world(source.path());
    let root = target.path().join("copy");
    let copied = level::copy_world(source.path(), &root)?;
    let original = fs::read(copied.join("level.dat"))?;
    let (world, executor) = World::open(&root, TickRate::default())?;
    assert_eq!(
        world.set_spawn([40, 64, 40], [0.; 2]).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    assert!(!root.join(FILE).try_exists()?);
    let changed = world.set_spawn([-5, 64, 8], [15., 8.])?;
    executor.shutdown().unwrap();
    drop(world);
    let (world, executor) = World::open(&root, TickRate::default())?;
    assert_eq!(world.spawn(), changed);
    assert_eq!(fs::read(copied.join("level.dat"))?, original);
    assert_eq!(fs::read(source.path().join("level.dat"))?, original);
    assert!(root.join(FILE).is_file());
    assert!(!copied.join(FILE).try_exists()?);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn mounted_world_spawn_persists_in_java_and_paper_metadata() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    crate::play::world::tests::java_world(dir.path());
    let region = level::dimension_path(dir.path(), BuiltinDimension::Overworld.id())?;
    fs::create_dir_all(region.join("data/paper"))?;
    let mut overrides = nbt::snbt::compound(
        r#"{data:{game_time:9L,game_type:0,initialized:1b,
            spawn:{pos:[I;-7,64,8],yaw:0f,pitch:0f,custom:4},
            difficulty_settings:{difficulty:"normal",hardcore:0b,locked:0b}}}"#,
    )?;
    overrides.insert("DataVersion", Tag::Int(DATA_VERSION));
    let paper = region.join("data/paper/level_overrides.dat");
    fs::write(&paper, nbt::encode_gzip_save(&overrides)?)?;
    let mount = level::MountedJava::primary(dir.path())?;
    let (world, executor) = World::open_java(mount, &PlaySettings::default())?;
    let original = fs::read(dir.path().join("level.dat"))?;
    world.set_spawn([-6, 65, 8], [45., 10.])?;
    world.save_spawn()?;
    let primary = level::LevelSave::inspect(dir.path())?.metadata;
    assert_eq!(primary.spawn.pos, [-6, 65, 8]);
    assert_eq!([primary.spawn.yaw, primary.spawn.pitch], [45., 10.]);
    assert_eq!(fs::read(dir.path().join("level.dat_old"))?, original);
    let local = level::LevelOverrides::from_nbt(
        BuiltinDimension::Overworld.id(),
        level::read_gzip(&paper)?,
    )?;
    assert_eq!(local.spawn, primary.spawn);
    assert_eq!(local.game_time, 9);
    assert!(matches!(level::saved::data(local.as_nbt())?.get("spawn"),
        Some(Tag::Compound(fields)) if fields.get("custom") == Some(&Tag::Int(4))));
    assert!(!dir.path().join(FILE).exists());
    executor.shutdown().unwrap();
    Ok(())
}
