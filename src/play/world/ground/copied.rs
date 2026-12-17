//! Imported roots share the ordinary owner index for the lifetime of a
//! copied world. A chunk ticket can cycle without loading an entity twice.
//! Only startup and explicit checkpoints do I/O. Unsupported trees and
//! inactive chunks remain in their original entity records.
use super::*;
use crate::auxiliary::{EntityChunk, EntityLimits, EntityRecord};
use crate::crypto::sha256;
use crate::level;
use crate::mobs::{Kind, Mob};
use crate::nbt::Compound;
use crate::storage::{Compression, PairJournal, RegionChunk, RegionFile, RegionPos};
use mobs::portal::JavaTree;
use std::collections::BTreeSet;
use std::fs;

mod checkpoint;
mod migration;
pub use migration::migrate_ground;
#[cfg(all(test, target_os = "linux"))]
mod tests;

// Each store scans one copied dimension. Refuse larger
// copies instead of partially populating the index or silently truncating it.
const MAX_REGIONS: usize = 1024;
const MAX_CHUNKS: usize = 65_536;
const MAX_ENTITIES: usize = 262_144;
const MAX_ACTIVE: usize = 16_384;
const MAX_ROOT_BYTES: usize = 64 * 1024;
const MAX_CHUNK_BYTES: usize = 8 * 1024 * 1024;
const MAX_TOTAL_BYTES: usize = 64 * 1024 * 1024;
type Uuid = [u8; 16];
type Digest = [u8; 32];

// The disk digest covers even unrecognized tags. Managed hashes instead
// use the typed entity's projection to avoid normalizing untouched records.
struct Slot {
    disk: Digest,
    size: usize,
    managed: BTreeMap<Uuid, Digest>,
    order: Vec<Uuid>,
}

pub(super) struct Copied {
    journal: PairJournal,
    blocked: HashSet<ChunkPos>,
    blocked_bytes: usize,
    protected: HashSet<Uuid>,
    java_mobs: Mutex<Option<Vec<Mob>>>,
    java_trees: Mutex<Vec<JavaTree>>,
    // Keep imported trees reserved through startup and dismounts. Checkpoint
    // duplicate detection separately visits every UUID in the live snapshot.
    java_tree_ids: HashSet<Uuid>,
    slots: Mutex<BTreeMap<ChunkPos, Slot>>,
}

fn regions(dir: &Path) -> io::Result<BTreeSet<(i32, i32)>> {
    let mut result = BTreeSet::new();
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(result),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.ends_with(".mca") {
            continue;
        }
        let parse = || {
            let (x, z) = name
                .strip_prefix("r.")?
                .strip_suffix(".mca")?
                .split_once('.')?;
            Some(RegionPos {
                x: x.parse().ok()?,
                z: z.parse().ok()?,
            })
        };
        let pos = parse().ok_or_else(|| invalid("unexpected copied entity region name"))?;
        if name != pos.name()
            || !entry.file_type()?.is_file()
            || RegionPos::from(ChunkPos::new(pos.x << 5, pos.z << 5)) != pos
        {
            return Err(invalid("invalid copied entity region path"));
        }
        result.insert((pos.x, pos.z));
        if result.len() > MAX_REGIONS {
            return Err(invalid("copied entity region limit exceeded"));
        }
    }
    Ok(result)
}

fn open_region(dir: &Path, pos: RegionPos) -> io::Result<Option<RegionFile>> {
    match level::open_regular(&dir.join(pos.name()), false) {
        Ok(_) => RegionFile::open(dir, pos).map(Some),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn writable_terrain(
    file: Option<&mut RegionFile>,
    pos: ChunkPos,
    dimension: level::BuiltinDimension,
) -> io::Result<bool> {
    let Some(file) = file else { return Ok(false) };
    if file.entry(pos)?.is_none_or(|e| e.external) {
        return Ok(false);
    }
    let raw = file
        .read(pos)?
        .ok_or_else(|| invalid("missing copied terrain"))?;
    let fields = nbt::read_file(&raw, nbt::Limits::uncompressed())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let fields =
        level::upgrade::upgrade_nbt_in_memory(fields, crate::filefix::access::DataType::Chunk)?;
    let chunk = crate::chunk::ChunkData::from_nbt(fields)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(Save::validate_dimension(&chunk, true, dimension).is_ok())
}

fn decode(bytes: &[u8]) -> io::Result<Compound> {
    let limits = nbt::Limits {
        max_bytes: 32 * 1024 * 1024,
        max_depth: 64,
        max_tags: 250_000,
    };
    nbt::read_file(bytes, limits).map_err(io::Error::other)
}

fn encode(root: &Compound) -> io::Result<Vec<u8>> {
    let bytes = nbt::write_file(root).map_err(io::Error::other)?;
    if bytes.len() > MAX_ROOT_BYTES {
        return Err(invalid("copied ground entity size limit exceeded"));
    }
    Ok(bytes)
}

fn orb_origin(value: &Tag) -> bool {
    let Tag::Compound(data) = value else {
        return false;
    };
    data.iter().all(
        |(name, value)| match (name.to_string_lossy().as_str(), value) {
            ("source" | "trigger", Tag::IntArray(uuid)) => uuid.len() == 4,
            ("reason", Tag::String(reason)) => matches!(
                reason.to_string_lossy().as_str(),
                "PLAYER_DEATH"
                    | "ENTITY_DEATH"
                    | "FURNACE"
                    | "BREED"
                    | "VILLAGER_TRADE"
                    | "FISHING"
                    | "BLOCK_BREAK"
                    | "CUSTOM"
                    | "EXP_BOTTLE"
                    | "GRINDSTONE"
                    | "UNKNOWN"
            ),
            ("source" | "trigger" | "reason", _) => false,
            _ => true,
        },
    )
}

fn standalone(entity: &EntityRecord, root: &Compound) -> bool {
    // Ground codecs carry opaque root tags through checkpoints. Keep entities
    // whose base state requires unsupported simulation behavior in the file.
    let state = &entity.state;
    if !entity.passengers.is_empty()
        || !entity.persist
        || !entity.visible_by_default
        || state.persistent_invisibility
        || state.invulnerable
        || state.glowing
        || state.silent
        || state.custom_name_visible
        // Burning orbs have a ticking Fire short. Burning item entities
        // still require ItemStack damage-resistance component handling.
        || (state.fire_ticks > 0 && entity.id != "minecraft:experience_orb")
        || state.ticks_frozen > 0
        || !state.tags.is_empty()
        || entity.freeze_locked
    {
        return false;
    }
    entity.id != "minecraft:experience_orb" || root.get("Paper.ExpData").is_none_or(orb_origin)
}

// A few loaders project a subset of a compound (for example VillagerData).
// Require every input field to survive, including fields in nested records.
fn preserved_fields(original: &Compound, saved: &Compound) -> bool {
    original.iter().all(|(key, value)| {
        saved
            .get_utf16(key.as_utf16())
            .is_some_and(|saved| preserved_tag(value, saved))
    })
}

fn preserved_tag(original: &Tag, saved: &Tag) -> bool {
    match (original, saved) {
        (Tag::Compound(original), Tag::Compound(saved)) => preserved_fields(original, saved),
        (Tag::List(original), Tag::List(saved)) => {
            original.len() == saved.len()
                && original.iter().zip(saved).all(|(a, b)| preserved_tag(a, b))
        }
        _ => original == saved,
    }
}

fn java_mob(fields: &Compound, store: &Ground, save: &Save) -> Option<(Mob, Compound)> {
    // The simulation supplies the live ID when it takes ownership at startup.
    let mut mob = Mob::load(1, fields).ok()?;
    mobs::prepare_saved_mob(&mut mob, &store.registry, save.dimension()).ok()?;
    let canonical = mob.save();
    preserved_fields(fields, &canonical).then_some((mob, canonical))
}

impl Copied {
    pub(super) fn take_java_mobs(&self) -> Vec<Mob> {
        // Keep Some after the handoff so a concurrent save cannot mistake
        // the startup transfer for a ground-only mount.
        self.java_mobs
            .lock()
            .unwrap()
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    fn activate_java_entities(&self, sim: &mobs::Simulation) -> io::Result<()> {
        sim.publish_java_trees(&self.java_trees)
    }

    pub(super) fn protects(&self, uuid: Uuid) -> bool {
        self.protected.contains(&uuid) || self.java_tree_ids.contains(&uuid)
    }

    pub(super) fn writable(&self, pos: ChunkPos) -> bool {
        !self.blocked.contains(&pos)
    }

    pub(super) fn load(save: &Save, store: &mut Ground) -> io::Result<Self> {
        let dir = save.copied_entities(store.path.parent().unwrap())?;
        let journal = PairJournal::open(&dir)?;
        let mut blocked = HashSet::new();
        let mut blocked_bytes = 0;
        let mut seen = HashSet::new();
        let mut slots = BTreeMap::new();
        let mut java_mobs = Vec::new();
        let mut java_trees = Vec::new();
        let mut java_tree_ids = HashSet::new();
        let mut frame_slots = HashSet::new();
        let painting_dimensions = if store.in_place_java {
            store.registry.painting_dimensions()?
        } else {
            Vec::new()
        };
        let mut total = 0;
        let mut active = 0;
        let terrain = dir.with_file_name("region");
        for (x, z) in regions(&dir)? {
            let region = RegionPos { x, z };
            let mut file = open_region(&dir, region)?
                .ok_or_else(|| invalid("copied entity region disappeared"))?;
            let mut blocks = open_region(&terrain, region)?;
            let entries = file.entries().copied().collect::<Vec<_>>();
            if entries.len() + slots.len() + blocked.len() > MAX_CHUNKS {
                return Err(invalid("copied entity chunk limit exceeded"));
            }
            for entry in entries {
                let pos = entry.chunk;
                if entry.external {
                    level::open_regular(&dir.join(format!("c.{}.{}.mcc", pos.x, pos.z)), false)?;
                    if !store.in_place_java {
                        blocked.insert(pos);
                        continue;
                    }
                }
                let raw = file
                    .read_limited(pos, MAX_CHUNK_BYTES, MAX_CHUNK_BYTES)?
                    .unwrap();
                total += raw.len();
                if total > MAX_TOTAL_BYTES {
                    return Err(invalid("copied entity byte limit exceeded"));
                }
                let raw_fields = decode(&raw)?;
                let reproducible = !store.in_place_java
                    || nbt::write_file(&raw_fields).map_err(io::Error::other)? == raw;
                let fields = level::upgrade::upgrade_nbt_in_memory(
                    raw_fields,
                    crate::filefix::access::DataType::EntityChunk,
                )?;
                let chunk = EntityChunk::from_nbt(pos, fields)?;
                if seen.len() + chunk.entity_count() > MAX_ENTITIES {
                    return Err(invalid("copied entity count limit exceeded"));
                }
                for entity in chunk.load_order(&EntityLimits::default()) {
                    if !seen.insert(entity.uuid) {
                        return Err(invalid("duplicate entity UUID across copied chunks"));
                    }
                }
                // Keep external chunks and encodings the NBT reader cannot
                // reproduce intact. The UUIDs still reserve their identities.
                if entry.external || !reproducible {
                    blocked.insert(pos);
                    blocked_bytes += raw.len();
                    continue;
                }
                let mut managed = BTreeMap::new();
                let mut order = Vec::new();
                let Some(Tag::List(records)) = chunk.as_nbt().get("Entities") else {
                    unreachable!()
                };
                let mut writable = None;
                let mut mob_order = Vec::new();
                for (entity, tag) in chunk.entities().iter().zip(records) {
                    let Tag::Compound(fields) = tag else {
                        unreachable!()
                    };
                    let ground = matches!(
                        entity.id.as_str(),
                        "minecraft:item" | "minecraft:experience_orb"
                    );
                    let adopt_java = store.in_place_java && JavaTree::supports(&entity.id);
                    if !(adopt_java || ground && standalone(entity, fields)) {
                        continue;
                    }
                    if writable.is_none() {
                        writable = Some(writable_terrain(blocks.as_mut(), pos, save.dimension())?)
                    }
                    if writable == Some(false) {
                        break;
                    }
                    let canonical = if adopt_java {
                        let standalone_mob = fields.get("Passengers").is_none()
                            && Kind::from_id(&entity.id).is_some();
                        let raw = if standalone_mob {
                            let Some((mob, canonical)) = java_mob(fields, store, save) else {
                                continue;
                            };
                            let Ok(raw) = encode(&canonical) else {
                                continue;
                            };
                            java_mobs.push(mob);
                            raw
                        } else {
                            let Ok(tree) = JavaTree::load(
                                fields,
                                &store.registry,
                                &painting_dimensions,
                                save.dimension(),
                            ) else {
                                continue;
                            };
                            let Ok(raw) = tree.canonical().and_then(|fields| encode(&fields))
                            else {
                                continue;
                            };
                            if tree
                                .frame_slot()
                                .is_some_and(|slot| !frame_slots.insert(slot))
                            {
                                continue;
                            }
                            let mut pending = vec![entity];
                            while let Some(record) = pending.pop() {
                                active += usize::from(record.uuid != entity.uuid);
                                java_tree_ids.insert(record.uuid);
                                pending.extend(&record.passengers);
                            }
                            java_trees.push(tree);
                            raw
                        };
                        mob_order.push(entity.uuid);
                        raw
                    } else if entity.id == "minecraft:item" {
                        let Ok(item) = GroundItem::from_nbt(store.id()?, fields, &store.registry)
                        else {
                            continue;
                        };
                        let Ok(raw) = encode(&item.to_nbt()?) else {
                            continue;
                        };
                        store.state.get_mut().unwrap().add_item(item);
                        raw
                    } else {
                        let Ok(orb) = Orb::from_nbt(store.id()?, fields) else {
                            continue;
                        };
                        let Ok(raw) = encode(&orb.to_nbt()?) else {
                            continue;
                        };
                        store.state.get_mut().unwrap().add_orb(orb);
                        raw
                    };
                    active += 1;
                    if active > MAX_ACTIVE {
                        return Err(invalid("active copied ground entity limit exceeded"));
                    }
                    if ground {
                        order.push(entity.uuid);
                    }
                    managed.insert(entity.uuid, sha256(&canonical));
                }
                mob_order.sort_unstable();
                order.extend(mob_order);
                slots.insert(
                    pos,
                    Slot {
                        disk: sha256(&raw),
                        size: raw.len(),
                        managed,
                        order,
                    },
                );
            }
        }
        for slot in slots.values() {
            for id in slot.managed.keys() {
                seen.remove(id);
            }
        }
        seen.retain(|id| !java_tree_ids.contains(id));
        Ok(Self {
            journal,
            blocked,
            blocked_bytes,
            protected: seen,
            java_mobs: Mutex::new((!java_mobs.is_empty()).then_some(java_mobs)),
            java_trees: Mutex::new(java_trees),
            java_tree_ids,
            slots: Mutex::new(slots),
        })
    }
}

impl Ground {
    pub(in crate::play::world) fn activate_java_entities(
        &self,
        sim: &mobs::Simulation,
    ) -> io::Result<()> {
        if let Some(copied) = &self.copied {
            copied.activate_java_entities(sim)?;
        }
        Ok(())
    }
}
