//! The old wrapper file blocks play until its complete contents are reflected
//! in the Java entities. A durable pending copy distinguishes interrupted
//! migrations from UUID collisions, even across a successful journal commit.
use super::*;
use std::io::Read;

const PENDING: &str = "rustolia.items.dat.migrating";
const ARCHIVE: &str = "rustolia.items.dat.migrated";
type Expected = BTreeMap<ChunkPos, BTreeMap<Uuid, Digest>>;

fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    match level::open_regular(path, false) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    .take(MAX_CHUNK_BYTES as u64 + 1)
    .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_CHUNK_BYTES {
        return Err(invalid("legacy ground file exceeds migration limit"));
    }
    Ok(Some(bytes))
}

fn identical(path: &Path, bytes: &[u8]) -> io::Result<bool> {
    match read(path)? {
        None => Ok(false),
        Some(old) if old == bytes => Ok(true),
        Some(_) => Err(invalid("legacy ground file or backup changed")),
    }
}

fn sync(root: &Path) -> io::Result<()> {
    #[cfg(unix)]
    fs::File::open(root)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = root;
    Ok(())
}

fn restore(store: &mut Ground, copy: &Copied, legacy: &[Tag]) -> io::Result<(Expected, usize)> {
    if !copy.blocked.is_empty() {
        return Err(invalid(
            "cannot check migration UUIDs across external entity streams",
        ));
    }
    let slots = copy.slots.lock().unwrap();
    let active: HashSet<_> = slots
        .values()
        .flat_map(|slot| slot.managed.keys().copied())
        .collect();
    let mut expected = Expected::new();
    let mut seen = HashSet::new();
    let mut already = 0;
    for tag in legacy {
        let Tag::Compound(fields) = tag else {
            return Err(invalid("invalid legacy ground entity"));
        };
        let entity = EntityRecord::read(fields)?;
        if !seen.insert(entity.uuid)
            || copy.protected.contains(&entity.uuid)
            || !standalone(&entity, fields)
        {
            return Err(invalid("duplicate or protected legacy ground entity"));
        }
        let digest = sha256(&encode(fields)?);
        let pos = entity.pose.chunk();
        expected.entry(pos).or_default().insert(entity.uuid, digest);
        if active.contains(&entity.uuid) {
            already += 1;
            continue;
        }
        let canonical = if entity.id == "minecraft:experience_orb" {
            let orb = Orb::from_nbt(store.id()?, fields)?;
            let canonical = orb.to_nbt()?;
            store.state.get_mut().unwrap().add_orb(orb);
            canonical
        } else {
            let item = GroundItem::from_nbt(store.id()?, fields, &store.registry)?;
            let canonical = item.to_nbt()?;
            store.state.get_mut().unwrap().add_item(item);
            canonical
        };
        if sha256(&encode(&canonical)?) != digest {
            return Err(invalid(
                "legacy ground entity cannot be migrated losslessly",
            ));
        }
    }
    Ok((expected, already))
}

// Re-read the actual saved records, including UUID and exact tag contents.
// A retry must find either the entire original transfer or none of it.
fn validate(dir: &Path, expected: &Expected, published: bool) -> io::Result<()> {
    let mut groups = BTreeMap::new();
    for (&pos, ids) in expected {
        let region = RegionPos::from(pos);
        groups
            .entry((region.x, region.z))
            .or_insert_with(Vec::new)
            .push((pos, ids));
    }
    for ((x, z), positions) in groups {
        let region = RegionPos { x, z };
        let mut terrain = open_region(&dir.with_file_name("region"), region)?;
        let mut file = if published {
            open_region(dir, region)?
        } else {
            None
        };
        for (pos, ids) in positions {
            if !writable_terrain(terrain.as_mut(), pos, level::BuiltinDimension::Overworld)? {
                return Err(invalid("migration requires existing full inline terrain"));
            }
            if !published {
                continue;
            }
            let missing = || invalid("missing migrated ground record");
            let file = file.as_mut().ok_or_else(missing)?;
            if file.entry(pos)?.is_none_or(|e| e.external) {
                return Err(missing());
            }
            let bytes = file
                .read_limited(pos, MAX_CHUNK_BYTES, MAX_CHUNK_BYTES)?
                .ok_or_else(missing)?;
            let chunk = EntityChunk::from_nbt(
                pos,
                level::upgrade::upgrade_nbt_in_memory(
                    decode(&bytes)?,
                    crate::filefix::access::DataType::EntityChunk,
                )?,
            )?;
            let Some(Tag::List(records)) = chunk.as_nbt().get("Entities") else {
                unreachable!()
            };
            let mut count = 0;
            for (entity, tag) in chunk.entities().iter().zip(records) {
                let Some(digest) = ids.get(&entity.uuid) else {
                    continue;
                };
                let Tag::Compound(fields) = tag else {
                    unreachable!()
                };
                if &sha256(&encode(fields)?) != digest {
                    return Err(invalid("migrated entity data differs from the original"));
                }
                count += 1;
            }
            if count != ids.len() {
                return Err(missing());
            }
        }
    }
    Ok(())
}

/// Explicit offline upgrade for older disposable Java copies. Returns
/// the number of migrated entities, or zero if no legacy records remain.
/// The original gzip is retained as rustolia.items.dat.migrated.
pub fn migrate_ground(
    root: impl AsRef<Path>,
    registry: Arc<RegistrySnapshot>,
) -> io::Result<usize> {
    if registry.protocol_version() != crate::protocol::VERSION
        || registry.data_version() != crate::chunk::DATA_VERSION as u32
    {
        return Err(invalid("registry version does not match this build"));
    }
    let root = root.as_ref();
    let save = Save::for_migration(root)?;
    let dir = save.copied_entities(root)?;
    let mut store = Ground::new(
        root,
        registry,
        DropSettings::default(),
        OrbSettings::default(),
    );
    let Some(original) = read(&store.path)? else {
        return Ok(0);
    };
    let data = decode(&Compression::Gzip.decode(&original, MAX_CHUNK_BYTES)?)?;
    let records = legacy_records(&data)?;
    if records.is_empty() {
        return Ok(0);
    }
    if records.len() > MAX_ACTIVE {
        return Err(invalid("legacy entity count exceeds migration limit"));
    }
    let pending = root.join(PENDING);
    let archive = root.join(ARCHIVE);
    let staged = identical(&pending, &original)?;
    let archived = identical(&archive, &original)?;
    let copy = Copied::load(&save, &mut store)?;
    let (expected, already) = restore(&mut store, &copy, records)?;
    if already == 0 && !archived {
        validate(&dir, &expected, false)?;
        if !staged {
            let mut backup = tempfile::NamedTempFile::new_in(root)?;
            backup.write_all(&original)?;
            backup.as_file().sync_all()?;
            backup.persist_noclobber(&pending)?;
        }
        sync(root)?;
        if !identical(&store.path, &original)? {
            return Err(invalid("missing legacy ground file"));
        }
        copy.save(&save, &store, |_| unreachable!())?;
    } else if already != records.len() || !(staged || archived) {
        return Err(invalid(
            "legacy ground entity UUID collision or incomplete migration",
        ));
    }
    save.copied_entities(root)?;
    validate(&dir, &expected, true)?;
    if !archived {
        // Never clobber an existing backup, even if it appears during save.
        fs::hard_link(&pending, &archive)?;
    }
    sync(root)?;
    if !identical(&archive, &original)? || !identical(&store.path, &original)? {
        return Err(invalid("missing original or archived ground file"));
    }
    if identical(&pending, &original)? {
        fs::remove_file(&pending)?;
        sync(root)?;
    }
    save.copied_entities(root)?;
    fs::remove_file(&store.path)?;
    sync(root)?;
    Ok(records.len())
}
