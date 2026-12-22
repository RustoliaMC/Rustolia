//! Raids.TYPE is dimension-local. The raid registry and its resident
//! snapshot share the mob store's checkpoint lock, but no region or raid
//! lock is held across a read, compression, fsync or file replacement.
use super::*;
use crate::chunk::DATA_VERSION;
use crate::level::{check_directory, open_regular, saved as level_data};
use crate::nbt::{self, Compound, Limits, Tag};
use crate::storage::Compression;
use std::collections::HashSet;
use std::io::Read;

const FILE: &str = "raids.dat";

#[derive(Clone, Default)]
pub(super) struct Disk {
    previous: Option<Arc<Compound>>,
    tick: i32,
    written_at: i64,
    sync_pending: bool,
}

// Like the native mob checkpoint, reject shadowed keys before any rewrite.
// Accept both SavedDataStorage encodings, retaining unknown tags (including
// Paper BukkitValues) even if Rust never interprets them.
fn read(save: &save::Save) -> io::Result<Option<Compound>> {
    let root = save.root();
    if (save.is_copy() && !save.in_place_java()) || level_data::lab_is_copy(root)? {
        return Err(invalid("raids require a native world"));
    }
    let data = root.join("data");
    let dir = data.join("minecraft");
    let file = match check_directory(&data)
        .and_then(|()| check_directory(&dir))
        .and_then(|()| open_regular(&dir.join(FILE), false))
    {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    let limits = Limits::uncompressed();
    let mut bytes = Vec::new();
    file.take(limits.max_bytes + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limits.max_bytes {
        return Err(invalid("oversized saved raids"));
    }
    if bytes.starts_with(&[0x1f, 0x8b]) {
        bytes = Compression::Gzip.decode(&bytes, limits.max_bytes as usize)?;
    }
    let doc = nbt::read_file(&bytes, limits).map_err(|_| invalid("invalid saved raids"))?;
    if !save.in_place_java()
        && nbt::write_file(&doc).map_err(|_| invalid("invalid saved raids"))? != bytes
    {
        return Err(invalid("noncanonical or duplicate saved raid fields"));
    }
    level_data::data(&doc)?;
    Ok(Some(doc))
}

fn int(fields: &Compound, key: &str) -> io::Result<i32> {
    match fields.get(key) {
        Some(Tag::Int(n)) => Ok(*n),
        _ => Err(invalid("invalid raid integer")),
    }
}

fn flag(fields: &Compound, key: &str) -> io::Result<bool> {
    match fields.get(key) {
        Some(Tag::Byte(v @ 0..=1)) => Ok(*v == 1),
        _ => Err(invalid("invalid raid flag")),
    }
}

fn heroes(fields: &Compound) -> io::Result<Vec<Uuid>> {
    let Some(Tag::List(players)) = fields.get("heroes_of_the_village") else {
        return Err(invalid("missing raid heroes"));
    };
    let mut seen = HashSet::new();
    players
        .iter()
        .map(|tag| {
            let Tag::IntArray(words) = tag else {
                return Err(invalid("invalid raid hero"));
            };
            let mut uuid = [0; 16];
            if words.len() != 4 {
                return Err(invalid("invalid raid hero UUID"));
            }
            for (word, bytes) in words.iter().zip(uuid.as_chunks_mut::<4>().0) {
                bytes.copy_from_slice(&word.to_be_bytes());
            }
            if !seen.insert(uuid) {
                return Err(invalid("duplicate raid hero"));
            }
            Ok(uuid)
        })
        .collect()
}

impl Raid {
    fn decode(fields: &Compound, dimension: BuiltinDimension) -> io::Result<Self> {
        let Some(Tag::String(status)) = fields.get("status") else {
            return Err(invalid("missing raid status"));
        };
        let status = match status.to_string_lossy().as_str() {
            "ongoing" => RaidStatus::Ongoing,
            "victory" => RaidStatus::Victory,
            "loss" => RaidStatus::Loss,
            "stopped" => RaidStatus::Stopped,
            _ => return Err(invalid("invalid raid status")),
        };
        let (Some(Tag::IntArray(pos)), Some(Tag::Long(ticks)), Some(Tag::Float(health))) = (
            fields.get("center"),
            fields.get("ticks_active"),
            fields.get("total_health"),
        ) else {
            return Err(invalid("invalid raid center, timer or health"));
        };
        let center: Pos = pos
            .as_slice()
            .try_into()
            .map_err(|_| invalid("invalid raid center"))?;
        if !dimension.build_range().contains(&center[1])
            || ![center[0], center[2]]
                .into_iter()
                .all(|v| (-30_000_000..30_000_000).contains(&v))
        {
            return Err(invalid("raid outside level bounds"));
        }
        let mut raid = Self::new(center, Difficulty::Peaceful);
        raid.id = int(fields, "id")?;
        raid.started = flag(fields, "started")?;
        raid.active = flag(fields, "active")?;
        raid.ticks = *ticks;
        raid.omen = int(fields, "raid_omen_level")?;
        raid.groups = int(fields, "groups_spawned")?;
        raid.cooldown = int(fields, "cooldown_ticks")?;
        raid.post = int(fields, "post_raid_ticks")?;
        raid.total = f32::from_bits(*health);
        raid.waves = int(fields, "group_count")?;
        raid.status = status;
        raid.heroes = heroes(fields)?;
        raid.persistent = fields.get("BukkitValues").cloned();
        if !(0..=7).contains(&raid.waves)
            || !(0..=raid.waves + 1).contains(&raid.groups)
            || raid.omen < 0 // /raid start can exceed the ordinary cap.
            || !(0..=48_000).contains(&raid.ticks)
            || !(0..=300).contains(&raid.cooldown)
            || !(0..=40).contains(&raid.post)
            || !raid.total.is_finite()
            || raid.total < 0.
            || !matches!(fields.get("BukkitValues"), None | Some(Tag::Compound(_)))
        {
            return Err(invalid("invalid saved raid fields"));
        }
        Ok(raid)
    }

    fn encode(&self, mut fields: Compound) -> Tag {
        if let Some(tag) = &self.persistent {
            fields.insert("BukkitValues", tag.clone());
        }
        fields.insert("id", Tag::Int(self.id));
        fields.insert("started", Tag::Byte(i8::from(self.started)));
        fields.insert("active", Tag::Byte(i8::from(self.active)));
        fields.insert("ticks_active", Tag::Long(self.ticks));
        fields.insert("raid_omen_level", Tag::Int(self.omen));
        fields.insert("groups_spawned", Tag::Int(self.groups));
        fields.insert("cooldown_ticks", Tag::Int(self.cooldown));
        fields.insert("post_raid_ticks", Tag::Int(self.post));
        fields.insert("total_health", Tag::Float(self.total.to_bits()));
        fields.insert("group_count", Tag::Int(self.waves));
        let status = match self.status {
            RaidStatus::Ongoing => "ongoing",
            RaidStatus::Victory => "victory",
            RaidStatus::Loss => "loss",
            RaidStatus::Stopped => "stopped",
        };
        fields.insert("status", Tag::String(status.into()));
        fields.insert("center", Tag::IntArray(self.center.to_vec()));
        fields.insert(
            "heroes_of_the_village",
            Tag::List(
                self.heroes
                    .iter()
                    .map(|id| {
                        Tag::IntArray(
                            id.as_chunks::<4>()
                                .0
                                .iter()
                                .map(|&part| i32::from_be_bytes(part))
                                .collect(),
                        )
                    })
                    .collect(),
            ),
        );
        Tag::Compound(fields)
    }
}

impl Simulation {
    pub(in crate::play::world::mobs) fn load_raids(
        &mut self,
        save: &save::Save,
        mobs: &mut [Mob],
    ) -> io::Result<()> {
        let registry = self.raids.get_mut().unwrap();
        if let Some(doc) = read(save)? {
            let data = level_data::data(&doc)?;
            registry.saved.tick = int(data, "tick")?;
            registry.last_id = int(data, "next_id")?;
            if registry.last_id < 1 {
                return Err(invalid("invalid next raid id"));
            }
            if let Some(entries) = data.get("raids") {
                let Tag::List(entries) = entries else {
                    return Err(invalid("invalid raid list"));
                };
                for entry in entries {
                    let Tag::Compound(fields) = entry else {
                        return Err(invalid("invalid raid entry"));
                    };
                    let raid = Raid::decode(fields, self.dimension)?;
                    if !(1..=registry.last_id).contains(&raid.id)
                        || registry.raids.insert(raid.id, raid).is_some()
                    {
                        return Err(invalid("duplicate or unallocated raid id"));
                    }
                }
            }
            registry.saved.previous = Some(Arc::new(doc));
        }
        // Raider.readAdditionalSaveData links only surviving IDs. Its
        // addWaveMob(..., false) leaves total_health at the wave-start value.
        for mob in mobs {
            let Some(member) = mob.brain.raid else {
                continue;
            };
            let Some(raid) = registry.raids.get_mut(&member.id) else {
                mob.brain.raid = None;
                continue;
            };
            if mob.health > 0. {
                raid.remaining += 1;
                raid.progress += mob.health;
            }
        }
        for raid in registry.raids.values_mut() {
            raid.progress = if raid.remaining > 0 {
                (raid.progress / raid.total.max(1.)).clamp(0., 1.)
            } else if raid.cooldown > 0 && raid.status == RaidStatus::Ongoing {
                (300 - raid.cooldown) as f32 / 300.
            } else {
                0.
            };
        }
        Ok(())
    }

    pub(in crate::play::world::mobs) fn save_raids(
        &self,
        save: &save::Save,
        mut snapshot: Raids,
    ) -> io::Result<()> {
        let disk = snapshot.saved;
        let mut doc = disk.previous.as_deref().cloned().unwrap_or_default();
        doc.insert("DataVersion", Tag::Int(DATA_VERSION));
        let mut data = match doc.remove("data") {
            Some(Tag::Compound(data)) => data,
            _ => Compound::new(),
        };
        // Keep each retained raid's position in the list. New ids follow it.
        let mut entries = Vec::new();
        if let Some(Tag::List(old)) = data.remove("raids") {
            for entry in old {
                let Tag::Compound(fields) = entry else {
                    return Err(invalid("invalid saved raid"));
                };
                if let Some(raid) = snapshot.raids.remove(&int(&fields, "id")?) {
                    entries.push(raid.encode(fields));
                }
            }
        }
        entries.extend(
            snapshot
                .raids
                .values()
                .map(|raid| raid.encode(Compound::new())),
        );
        if !entries.is_empty() {
            data.insert("raids", Tag::List(entries));
        }
        data.insert("next_id", Tag::Int(snapshot.last_id));

        // Raids.globalTick is global, including paused game ticks. Only
        // crossing a multiple of 200 marks an otherwise idle registry dirty.
        let now = self.clock.global_tick();
        let elapsed = now.wrapping_sub(disk.written_at);
        let tick = disk.tick.wrapping_add(elapsed as i32);
        let due =
            elapsed >= 200 || (1..=elapsed).any(|n| disk.tick.wrapping_add(n as i32) % 200 == 0);
        if !due
            && !disk.sync_pending
            && let Some(previous) = disk.previous.as_deref()
            && level_data::data(previous)? == &data
        {
            return Ok(());
        }
        data.insert("tick", Tag::Int(tick));
        doc.insert("data", Tag::Compound(data));

        if read(save)?.as_ref() != disk.previous.as_deref() {
            return Err(invalid("saved raids changed outside the server"));
        }
        let doc = Arc::new(doc);
        level_data::replace_saved_in_after_publish(
            save.root(),
            "minecraft",
            FILE,
            &doc,
            |previous| {
                if previous != disk.previous.as_deref() {
                    return Err(invalid("saved raids changed outside the server"));
                }
                Ok(())
            },
            || {
                // Acknowledge the published snapshot without overwriting live raid fields.
                self.raids.lock().unwrap().saved = Disk {
                    previous: Some(doc.clone()),
                    tick,
                    written_at: now,
                    sync_pending: true,
                };
            },
        )?;
        self.raids.lock().unwrap().saved.sync_pending = false;
        Ok(())
    }
}

#[test]
fn raid_checkpoint_retries_changed_data_after_publication_sync_failure() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, _executor) = World::open(dir.path(), TickRate::default())?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    let roster = Roster::default();
    world.install_mobs(
        dir.path(),
        registry,
        roster.entities(),
        &PlaySettings::default(),
        false,
    )?;
    let sim = world.mobs.get().unwrap();

    let write = |id| {
        let mut snapshot = sim.raids.lock().unwrap().clone();
        snapshot.last_id = id;
        sim.save_raids(&world.save, snapshot)
    };
    let on_disk = || int(level_data::data(&read(&world.save)?.unwrap())?, "next_id");
    level_data::FAIL_NEXT_DIRECTORY_SYNC.set(true);
    assert_eq!(
        write(4).unwrap_err().to_string(),
        "injected directory sync failure"
    );
    assert_eq!(on_disk()?, 4);
    assert!(sim.raids.lock().unwrap().saved.sync_pending);
    write(5)?;
    assert_eq!(on_disk()?, 5);
    assert!(!sim.raids.lock().unwrap().saved.sync_pending);

    let mut foreign = read(&world.save)?.unwrap();
    foreign.insert("foreign", Tag::Int(1));
    level_data::write_saved(dir.path(), FILE, &foreign)?;
    assert!(write(6).is_err());
    assert_eq!(read(&world.save)?, Some(foreign));
    Ok(())
}

#[test]
fn custom_waves_and_plugin_data_survive_raid_reload() {
    let mut raid = Raid::new([32, 64, -10], Difficulty::Normal);
    raid.edit(&[1, 0, 0, 0, 4]).unwrap();
    let mut values = Compound::default();
    values.insert("probe:value", Tag::Int(42));
    let mut edit = vec![11];
    edit.extend(nbt::write_network(&Tag::Compound(values)).unwrap());
    raid.edit(&edit).unwrap();
    let Tag::Compound(fields) = raid.encode(Compound::default()) else {
        panic!()
    };
    let restored = Raid::decode(&fields, BuiltinDimension::Overworld).unwrap();
    assert_eq!(restored.waves, 4);
    assert_eq!(restored.persistent, raid.persistent);
}
