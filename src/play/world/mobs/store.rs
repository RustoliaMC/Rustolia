//! Checkpoint residents and both independent generation histories together.
//! Only UUIDs survive a restart. The live entity allocator supplies fresh IDs.
use crate::chunk::DATA_VERSION;
use crate::crypto::sha256;
use crate::level::{open_regular, saved::lab_is_copy};
use crate::mobs::Mob;
use crate::nbt::{self, Compound, Limits, Tag};
use crate::region::ChunkPos;
use crate::storage::Compression;
use crate::thrown::{Kind as ShotKind, Thrown};
use std::collections::HashSet;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

mod boats;
pub(super) mod frames;
mod java_entities;
pub(super) use java_entities::Resident as ObjectRecord;
pub(in crate::play::world) use java_entities::JavaTree;
mod java_nbt;
pub(super) use java_nbt::JavaNbt;
mod ravagers;
mod shot_store;
use super::Falling;
use super::cloud::Resident;
use crate::play::world::Boat;

const FILE: &str = "rustolia.mobs.dat";
const FORMAT: &str = "Rustolia mobs v1";
const POPULATION: &str = "PopulatedChunks";

const PROJECTILES: &str = "Projectiles";

type SavedShot = (Thrown, [u8; 16]);
type Snapshot = (
    Vec<Mob>,
    HashSet<ChunkPos>,
    HashSet<ChunkPos>,
    Vec<SavedShot>,
    Vec<Resident>,
);

struct Source {
    digest: Option<[u8; 32]>,
    has_pearls: bool,
}

pub(super) struct Store {
    root: PathBuf,
    source: Mutex<Option<Source>>,
    // Checkpoint handoff, serialized with the other groups by Simulation::store.
    residents: Mutex<ResidentGroups>,
}

// The compact object codecs validate their entity-specific fields exactly.
// Keep common tags alongside those records, keyed by the persistent identity.
pub(super) type ObjectTags = std::collections::BTreeMap<[u8; 16], crate::auxiliary::EntityTags>;

#[derive(Default)]
pub(super) struct ResidentGroups {
    pub(super) object_tags: ObjectTags,
    pub(super) tnt: Vec<super::tnt::Primed>,
    pub(super) riders: super::mounts::Riders,
    pub(super) falls: Vec<Arc<Vec<Falling>>>,
    pub(super) boats: Vec<Boat>,
    pub(super) frames: super::frames::Frames,
    pub(super) cushions: super::cushions::Cushions,
    pub(super) paintings: super::paintings::Paintings,
    pub(super) stands: Vec<super::ArmorStand>,
    pub(super) displays: Vec<(i32, Compound)>,
    pub(super) bullets: Vec<super::Bullet>,
    pub(super) eyes: Vec<Arc<Vec<super::eyes::Eye>>>,
    pub(super) fangs: Vec<super::fangs::Fang>,
    pub(super) ominous: Vec<super::ominous::Spawner>,
}

fn invalid(message: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

fn check_world(root: &Path) -> io::Result<()> {
    if lab_is_copy(root)? {
        return Err(invalid("mob checkpoints cannot modify a copied world"));
    }
    Ok(())
}

fn read_chunks(chunks: &[i64], kind: &str) -> io::Result<HashSet<ChunkPos>> {
    let mut processed = HashSet::new();
    for &packed in chunks {
        let chunk = ChunkPos::from_packed(packed);
        // Match the generation bounds, including the edge of a player view.
        if chunk.x.unsigned_abs() > 1_875_002 || chunk.z.unsigned_abs() > 1_875_002 {
            return Err(invalid(format!("{kind} chunk outside world bounds")));
        }
        if !processed.insert(chunk) {
            return Err(invalid(format!("duplicate {kind} chunk")));
        }
    }
    Ok(processed)
}

fn decode(
    root: Compound,
    mut allocate: impl FnMut() -> io::Result<i32>,
) -> io::Result<(Snapshot, ResidentGroups)> {
    let mut object_tags = ObjectTags::new();
    if let Some(tag) = root.get("ObjectTags") {
        let Tag::Compound(entries) = tag else {
            return Err(invalid("invalid object tags"));
        };
        for (name, value) in entries.iter() {
            let uuid = crate::play::operators::parse_uuid(&name.to_string_lossy())
                .map_err(|_| invalid("invalid tagged object UUID"))?;
            let Tag::Compound(fields) = value else {
                return Err(invalid("invalid object tag record"));
            };
            let tags = crate::auxiliary::EntityTags::read(fields);
            let mut canonical = Compound::new();
            tags.write(&mut canonical);
            if canonical.is_empty()
                || &canonical != fields
                || object_tags.insert(uuid, tags).is_some()
            {
                return Err(invalid("invalid or duplicate object tags"));
            }
        }
    }
    let population = root.get(POPULATION);
    let projectiles = root.get(PROJECTILES);
    let clouds = root.get("Clouds");
    let falls = root.get("FallingBlocks");
    let tnt = root.get("PrimedTnt");
    let boats = root.get("Boats");
    let frames = root.get("ItemFrames");
    let cushions = root.get("Cushions");
    let paintings = root.get("Paintings");
    let stands = root.get("ArmorStands");
    let displays = root.get("Displays");
    let bullets = root.get("ShulkerBullets");
    let eyes = root.get("EyesOfEnder");
    let fangs = root.get("EvokerFangs");
    let ominous = root.get("OminousItemSpawners");
    let mounts = root.get("Mounts");
    if root.len()
        != 4 + usize::from(root.get("ObjectTags").is_some())
            + usize::from(population.is_some())
            + usize::from(projectiles.is_some())
            + usize::from(clouds.is_some())
            + usize::from(falls.is_some())
            + usize::from(tnt.is_some())
            + usize::from(boats.is_some())
            + usize::from(frames.is_some())
            + usize::from(cushions.is_some())
            + usize::from(paintings.is_some())
            + usize::from(stands.is_some())
            + usize::from(displays.is_some())
            + usize::from(bullets.is_some())
            + usize::from(eyes.is_some())
            + usize::from(fangs.is_some())
            + usize::from(ominous.is_some())
            + usize::from(mounts.is_some())
        || root.get("DataVersion") != Some(&Tag::Int(DATA_VERSION))
        || !matches!(root.get("Format"), Some(Tag::String(name)) if *name == FORMAT)
    {
        return Err(invalid("incompatible mob checkpoint"));
    }
    let Some(Tag::LongArray(chunks)) = root.get("ProcessedHuts") else {
        return Err(invalid("missing or invalid processed hut chunks"));
    };
    let processed = read_chunks(chunks, "processed hut")?;
    // Early v1 files only recorded huts. A hut chunk is independently
    // eligible for animal generation, including when it has no residents.
    let population = match population {
        None => HashSet::new(),
        Some(Tag::LongArray(chunks)) => read_chunks(chunks, "populated")?,
        Some(_) => return Err(invalid("invalid populated chunks")),
    };
    let Some(Tag::List(entities)) = root.get("Entities") else {
        return Err(invalid("missing or invalid mob list"));
    };
    let mut mobs = Vec::new();
    let mut uuids = HashSet::new();
    for entity in entities {
        let Tag::Compound(fields) = entity else {
            return Err(invalid("invalid mob entry"));
        };
        if fields.get("Passengers").is_some() {
            ravagers::read(fields, &mut allocate, &mut uuids, &mut mobs)?;
            continue;
        }
        let mob = Mob::load(allocate()?, fields)?;
        if !uuids.insert(mob.uuid) {
            return Err(invalid("duplicate mob UUID"));
        }
        mobs.push(mob);
    }
    let mut active = Vec::new();
    if let Some(clouds) = clouds {
        let Tag::List(list) = clouds else {
            return Err(invalid("not a cloud list"));
        };
        for entry in list {
            let Tag::Compound(fields) = entry else {
                return Err(invalid("invalid cloud entry"));
            };
            let cloud = Resident::load(allocate()?, fields)?;
            if !uuids.insert(cloud.uuid) {
                return Err(invalid("duplicate cloud or mob UUID"));
            }
            active.push(cloud);
        }
    }
    let mut falling = Vec::new();
    if let Some(tag) = falls {
        let Tag::List(list) = tag else {
            return Err(invalid("invalid falling block list"));
        };
        for entry in list {
            let Tag::Compound(fields) = entry else {
                return Err(invalid("invalid falling block"));
            };
            let fall = Falling::load(allocate()?, fields)?;
            if !uuids.insert(fall.uuid) {
                return Err(invalid("duplicate falling block UUID"));
            }
            falling.push(fall);
        }
    }
    let tnt = super::tnt::Primed::read_all(tnt, &mut uuids, &mut allocate)?;
    let boats = boats::read(boats, &mut mobs, &mut uuids, &mut allocate)?;
    let riders = super::mounts::read(mounts, &mobs, &boats)?;
    let frames = frames::read(frames, &mut uuids, &mut allocate)?;
    let cushions = super::Cushion::read_all(cushions, &mut uuids, &mut allocate)?;
    let paintings = super::Painting::read_all(paintings, &mut uuids, &mut allocate)?;
    let stands = super::ArmorStand::read_all(stands, &mut uuids, &mut allocate)?;
    let mut display_records = Vec::new();
    if let Some(tag) = displays {
        let Tag::List(entries) = tag else {
            return Err(invalid("invalid display list"));
        };
        for entry in entries {
            let Tag::Compound(fields) = entry else {
                return Err(invalid("invalid display record"));
            };
            let record = crate::auxiliary::EntityRecord::read(fields)?;
            if !uuids.insert(record.uuid) {
                return Err(invalid("duplicate display UUID"));
            }
            display_records.push((allocate()?, fields.clone()));
        }
    }
    let bullets = super::Bullet::read_all(bullets, &mut uuids, &mut allocate)?;
    let eyes = super::eyes::Eye::read_all(eyes, &mut uuids, &mut allocate)?;
    let fangs = super::fangs::Fang::read_all(fangs, &mut uuids, &mut allocate)?;
    let ominous = super::ominous::Spawner::read_all(ominous, &mut uuids, &mut allocate)?;
    let mut shots = shot_store::read(projectiles, &mut uuids, allocate)?;
    let shooters = std::cell::OnceCell::new();
    for (shot, shooter) in &mut shots {
        if shot.mob_owned() {
            let owners = shooters.get_or_init(|| {
                mobs.iter()
                    .map(|mob| (mob.uuid, (mob.id, mob.kind)))
                    .collect::<std::collections::HashMap<_, _>>()
            });
            // A dead owner may be absent. Skeletons can convert while the
            // arrow is in flight, so accept either form independently of tip.
            shot.owner = owners
                .get(&*shooter)
                .filter(|(_, kind)| match shot.kind {
                    ShotKind::Arrow(arrow) if arrow.pillager() => {
                        matches!(
                            *kind,
                            crate::mobs::Kind::Pillager | crate::mobs::Kind::Piglin
                        )
                    }
                    ShotKind::Arrow(_) => {
                        matches!(
                            kind,
                            crate::mobs::Kind::Skeleton
                                | crate::mobs::Kind::Stray
                                | crate::mobs::Kind::Bogged
                                | crate::mobs::Kind::Parched
                        )
                    }
                    ShotKind::Splash => *kind == crate::mobs::Kind::Witch,
                    ShotKind::Snowball => *kind == crate::mobs::Kind::SnowGolem,
                    ShotKind::Spit => kind.llama(),
                    ShotKind::Firework { .. } => *kind == crate::mobs::Kind::Villager,
                    ShotKind::BreezeWindCharge => *kind == crate::mobs::Kind::Breeze,
                    ShotKind::LargeFireball { .. } => *kind == crate::mobs::Kind::Ghast,
                    ShotKind::WitherSkull { .. } => *kind == crate::mobs::Kind::Wither,
                    _ => *kind == crate::mobs::Kind::Blaze,
                })
                .map_or(0, |(id, _)| *id);
            if shot.owner == 0 && uuids.contains(&*shooter) {
                return Err(invalid("invalid projectile shooter"));
            }
        } else if shot.kind.redirectable() && uuids.contains(&*shooter) {
            shot.owner = mobs
                .iter()
                .find(|mob| mob.uuid == *shooter)
                .map(|mob| mob.id)
                .ok_or_else(|| invalid("invalid redirected projectile shooter"))?;
        }
    }
    if active
        .iter()
        .any(|cloud| cloud.shooter.is_some_and(|id| uuids.contains(&id)))
    {
        return Err(invalid("cloud owner is not a player"));
    }
    let falls = if falling.is_empty() {
        Vec::new()
    } else {
        vec![Arc::new(falling)]
    };
    Ok((
        (mobs, processed, population, shots, active),
        ResidentGroups {
            object_tags,
            tnt,
            riders,
            falls,
            boats,
            frames,
            cushions,
            paintings,
            stands,
            displays: display_records,
            bullets,
            eyes,
            fangs,
            ominous,
        },
    ))
}

fn write_chunks(processed: &HashSet<ChunkPos>) -> Tag {
    let mut chunks: Vec<_> = processed.iter().map(|pos| pos.packed()).collect();
    chunks.sort_unstable();
    Tag::LongArray(chunks)
}

fn checkpoint(
    mobs: &[Mob],
    processed: &HashSet<ChunkPos>,
    population: &HashSet<ChunkPos>,
    shots: &[(&Thrown, [u8; 16])],
    clouds: &[&Resident],
) -> io::Result<Compound> {
    let mut entities = Vec::with_capacity(mobs.len());
    for mob in mobs {
        mob.pose.validate()?;
        if !(0..=i32::from(i16::MAX)).contains(&mob.hurt_ticks) {
            return Err(invalid("mob hurt time cannot be stored as an NBT short"));
        }
        entities.push(Tag::Compound(mob.save()));
    }
    let mut root: Compound = [
        ("DataVersion", Tag::Int(DATA_VERSION)),
        ("Format", Tag::String(FORMAT.into())),
        ("Entities", Tag::List(entities)),
        ("ProcessedHuts", write_chunks(processed)),
    ]
    .into_iter()
    .collect();
    if !population.is_empty() {
        root.insert(POPULATION, write_chunks(population));
    }
    shot_store::write(&mut root, shots)?;
    if !clouds.is_empty() {
        let mut active = clouds.to_vec();
        active.sort_unstable_by_key(|cloud| cloud.uuid);
        let tags = active
            .into_iter()
            .map(|cloud| cloud.save().map(Tag::Compound))
            .collect::<io::Result<_>>()?;
        root.insert("Clouds", Tag::List(tags));
    }
    Ok(root)
}

fn encode(root: Compound) -> io::Result<(Vec<u8>, bool)> {
    let raw = nbt::write_file(&root).map_err(invalid)?;
    drop(root);
    let limit = Limits::uncompressed().max_bytes;
    if raw.len() as u64 > limit {
        return Err(invalid("mob checkpoint exceeds the decoded size limit"));
    }
    // Enforce the reader's tag and allocation quotas before replacement.
    // Validation must never consume IDs from the live world.
    let checked = nbt::read_file(&raw, Limits::uncompressed()).map_err(invalid)?;
    let has_pearls = decode(checked, || Ok(1))?
        .0
        .3
        .iter()
        .any(|(shot, _)| shot.kind == ShotKind::Pearl);
    let bytes = Compression::Gzip.encode(&raw)?;
    if bytes.len() as u64 > limit {
        return Err(invalid("mob checkpoint exceeds the compressed size limit"));
    }
    Ok((bytes, has_pearls))
}

impl Store {
    pub(super) fn stage_residents(&self, groups: ResidentGroups) {
        *self.residents.lock().unwrap() = groups;
    }
    pub(super) fn take_residents(&self) -> ResidentGroups {
        std::mem::take(&mut *self.residents.lock().unwrap())
    }

    pub(super) fn open(root: &Path) -> io::Result<Self> {
        check_world(root)?;
        Ok(Self {
            root: root.canonicalize()?,
            source: Mutex::new(None),
            residents: Mutex::default(),
        })
    }

    fn read(&self) -> io::Result<Option<Vec<u8>>> {
        check_world(&self.root)?;
        let file = match open_regular(&self.root.join(FILE), false) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        if file.metadata()?.permissions().readonly() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "read-only mob checkpoint",
            ));
        }
        let limit = Limits::uncompressed().max_bytes;
        let mut bytes = Vec::new();
        file.take(limit + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit {
            return Err(invalid("mob checkpoint exceeds the compressed size limit"));
        }
        Ok(Some(bytes))
    }

    pub(super) fn load(&self, allocate: impl FnMut() -> io::Result<i32>) -> io::Result<Snapshot> {
        let mut source = self.source.lock().unwrap();
        *source = None;
        let bytes = self.read()?;
        let (snapshot, residents) = match &bytes {
            None => Default::default(),
            Some(bytes) => {
                let raw =
                    Compression::Gzip.decode(bytes, Limits::uncompressed().max_bytes as usize)?;
                let root = nbt::read_file(&raw, Limits::uncompressed()).map_err(invalid)?;
                // The shared Java-compatible reader accepts repeated keys
                // and keeps the last value. Reject a shadowed Entities list
                // before a subsequent checkpoint can discard any residents.
                if nbt::write_file(&root).map_err(invalid)? != raw {
                    return Err(invalid("noncanonical or duplicate mob checkpoint fields"));
                }
                decode(root, allocate)?
            }
        };
        *source = Some(Source {
            digest: bytes.as_deref().map(sha256),
            has_pearls: snapshot
                .3
                .iter()
                .any(|(shot, _)| shot.kind == ShotKind::Pearl),
        });
        self.stage_residents(residents);
        Ok(snapshot)
    }

    pub(super) fn save(
        &self,
        mobs: &[Mob],
        processed: &HashSet<ChunkPos>,
        population: &HashSet<ChunkPos>,
        shots: &[(&Thrown, [u8; 16])],
        clouds: &[&Resident],
    ) -> io::Result<()> {
        let mut source = self.source.lock().unwrap();
        let Some(previous) = &mut *source else {
            return Err(invalid("mob checkpoint has not been loaded"));
        };
        let ResidentGroups {
            object_tags,
            tnt,
            riders,
            falls,
            boats,
            frames,
            cushions,
            paintings,
            stands,
            displays: display_records,
            bullets,
            eyes,
            fangs,
            ominous,
        } = self.take_residents();
        if object_tags.is_empty()
            && falls.is_empty()
            && tnt.is_empty()
            && boats.is_empty()
            && frames.is_empty()
            && cushions.is_empty()
            && paintings.is_empty()
            && stands.is_empty()
            && display_records.is_empty()
            && bullets.is_empty()
            && eyes.is_empty()
            && fangs.is_empty()
            && ominous.is_empty()
            && previous.digest.is_none()
            && mobs.is_empty()
            && processed.is_empty()
            && population.is_empty()
            && clouds.is_empty()
            && shots.iter().all(|(shot, _)| shot.hit.is_some())
            && self.read()?.is_none()
        {
            return Ok(());
        }
        let mut root = checkpoint(mobs, processed, population, shots, clouds)?;
        let mut entries = Compound::new();
        for (uuid, tags) in object_tags {
            let mut fields = Compound::new();
            tags.write(&mut fields);
            if !fields.is_empty() {
                entries.insert(crate::play::operators::format_uuid(uuid), Tag::Compound(fields));
            }
        }
        if !entries.is_empty() {
            root.insert("ObjectTags", Tag::Compound(entries));
        }
        super::mounts::write(&mut root, riders);
        super::tnt::Primed::write_all(&mut root, tnt)?;
        let nested = ravagers::write(&mut root, mobs)?;
        boats::write(&mut root, boats, mobs, &nested)?;
        frames::write(&mut root, frames)?;
        super::Cushion::write_all(&mut root, cushions)?;
        super::Painting::write_all(&mut root, paintings)?;
        super::ArmorStand::write_all(&mut root, stands)?;
        if !display_records.is_empty() {
            root.insert(
                "Displays",
                Tag::List(
                    display_records
                        .into_iter()
                        .map(|(_, fields)| Tag::Compound(fields))
                        .collect(),
                ),
            );
        }
        super::Bullet::write_all(&mut root, bullets)?;
        super::eyes::Eye::write_all(&mut root, eyes)?;
        super::fangs::Fang::write_all(&mut root, fangs)?;
        super::ominous::Spawner::write_all(&mut root, ominous)?;
        if !falls.is_empty() {
            let mut sorted = falls.iter().flat_map(|g| g.iter()).collect::<Vec<_>>();
            // Preserve the order of pieces within each falling column.
            sorted.sort_by_key(|f| f.pose.chunk().packed());
            let tags = sorted
                .into_iter()
                .map(|f| f.save().map(Tag::Compound))
                .collect::<io::Result<_>>()?;
            root.insert("FallingBlocks", Tag::List(tags));
        }
        self.commit(previous, root)
    }

    fn commit(&self, previous: &mut Source, root: Compound) -> io::Result<()> {
        let (bytes, has_pearls) = encode(root)?;
        let digest = sha256(&bytes);
        check_world(&self.root)?;
        let mut stage = tempfile::NamedTempFile::new_in(&self.root)?;
        stage.write_all(&bytes)?;
        stage.as_file().sync_all()?;
        if self.read()?.as_deref().map(sha256) != previous.digest {
            return Err(invalid("mob checkpoint changed outside the server"));
        }
        let path = self.root.join(FILE);
        if previous.digest.is_some() {
            stage.persist(path)?;
        } else {
            stage.persist_noclobber(path)?;
        }
        *previous = Source {
            digest: Some(digest),
            has_pearls,
        };
        #[cfg(unix)]
        std::fs::File::open(&self.root)?.sync_all()?;
        Ok(())
    }
}
