use super::*;

#[derive(Default)]
struct Current {
    records: BTreeMap<Uuid, Vec<u8>>,
    managed: BTreeMap<Uuid, Digest>,
    order: Vec<Uuid>,
    has_mobs: bool,
}

struct Edit {
    slot: Slot,
    compression: Compression,
    bytes: Vec<u8>,
}

impl Copied {
    /// Snapshot immutable handles under the ground mutex. Encoding and region
    /// work happen off owner threads without holding the simulation lock.
    fn current(&self, ground: &Ground) -> io::Result<BTreeMap<ChunkPos, Current>> {
        let mut result = BTreeMap::<ChunkPos, Current>::new();
        let mut seen = HashSet::new();
        let mut size = 0;
        let mut emit = |pos, id, fields, mob| {
            let mut pending = vec![&fields];
            while let Some(fields) = pending.pop() {
                let entity = EntityRecord::read(fields)?;
                if self.protected.contains(&entity.uuid) || !seen.insert(entity.uuid) {
                    return Err(invalid("duplicate or protected copied entity"));
                }
                if let Some(Tag::List(seats)) = fields.get("Passengers") {
                    for seat in seats {
                        let Tag::Compound(seat) = seat else {
                            return Err(invalid("invalid Java passenger"));
                        };
                        pending.push(seat);
                    }
                }
            }
            if !self.writable(pos) {
                return Err(invalid("copied entity occupies a protected chunk"));
            }
            let bytes = encode(&fields)?;
            size += bytes.len();
            if seen.len() > MAX_ACTIVE
                || seen.len() + self.protected.len() > MAX_ENTITIES
                || size > MAX_TOTAL_BYTES
            {
                return Err(invalid("copied ground entity checkpoint limit exceeded"));
            }
            let slot = result.entry(pos).or_default();
            slot.has_mobs |= mob;
            slot.order.push(id);
            slot.managed.insert(id, sha256(&bytes));
            slot.records.insert(id, bytes);
            Ok(())
        };
        let simulation = ground.simulation.upgrade();
        if ground.in_place_java
            && let Some(sim) = simulation.as_ref().and_then(|sim| sim.get())
        {
            self.activate_java_entities(sim)?;
            let (captured, groups, objects) = sim.capture_java_entities(|| ground.capture());
            captured.encode(Some(MAX_ACTIVE), |pos, id, fields| {
                emit(pos, id, fields, false)
            })?;
            objects.encode(&groups, &self.java_trees, MAX_ACTIVE, |pos, id, fields| {
                emit(pos, id, fields, true)
            })?;
        } else {
            if self.java_mobs.lock().unwrap().is_some()
                || !self.java_trees.lock().unwrap().is_empty()
            {
                return Err(invalid("Java mob simulation has not been installed"));
            }
            ground.saved_entities(Some(MAX_ACTIVE), |pos, id, fields| {
                emit(pos, id, fields, false)
            })?;
        }
        Ok(result)
    }

    pub(in crate::play::world::ground) fn save(
        &self,
        save: &Save,
        ground: &Ground,
        ensure_mob_terrain: impl Fn(ChunkPos) -> io::Result<()>,
    ) -> io::Result<()> {
        // Serialize checkpoints, including the selection of the snapshot.
        let mut prior = self.slots.lock().unwrap();
        let dir = save.copied_entities(ground.path.parent().unwrap())?;
        self.journal.check()?;
        PairJournal::require_clean(&dir)?;
        let mut active = self.current(ground)?;
        let positions: BTreeSet<_> = prior
            .keys()
            .copied()
            .chain(active.keys().copied())
            .collect();
        if positions.len() + self.blocked.len() > MAX_CHUNKS {
            return Err(invalid("copied entity chunk limit exceeded"));
        }
        let mut changes = BTreeMap::new();
        let mut total = self.blocked_bytes;
        for pos in positions {
            let old = prior.get(&pos);
            let current = active.remove(&pos).unwrap_or_default();
            if let Some(old) = old
                && old.managed == current.managed
                && old.order == current.order
            {
                total += old.size;
            } else {
                let region = RegionPos::from(pos);
                changes
                    .entry((region.x, region.z))
                    .or_insert_with(Vec::new)
                    .push((pos, current));
            }
        }
        if changes.is_empty() {
            return Ok(());
        }
        if regions(&dir)?
            .into_iter()
            .chain(changes.keys().copied())
            .collect::<BTreeSet<_>>()
            .len()
            > MAX_REGIONS
        {
            return Err(invalid("copied entity region limit exceeded"));
        }
        let mut edits = BTreeMap::new();
        let mut mob_columns = Vec::new();
        for ((x, z), updates) in changes {
            let mut file = open_region(&dir, RegionPos { x, z })?;
            for (pos, current) in updates {
                if current.has_mobs {
                    mob_columns.push(pos);
                }
                let edit = update(file.as_mut(), pos, prior.get(&pos), current)?;
                total += edit.bytes.len();
                if total > MAX_TOTAL_BYTES {
                    return Err(invalid("copied entity byte limit exceeded"));
                }
                edits.insert(pos, edit);
            }
        }
        for pos in mob_columns {
            ensure_mob_terrain(pos)?;
        }
        save.copied_entities(ground.path.parent().unwrap())?;
        if !dir.try_exists()? {
            fs::create_dir(&dir)?;
            #[cfg(unix)]
            fs::File::open(dir.parent().unwrap())?.sync_all()?;
        }
        let timestamp = save::timestamp();
        self.journal.replace_many(
            &dir,
            edits.iter().map(|(&chunk, edit)| RegionChunk {
                chunk,
                timestamp,
                bytes: &edit.bytes,
                compression: edit.compression,
            }),
        )?;
        for (pos, edit) in edits {
            prior.insert(pos, edit.slot);
        }
        Ok(())
    }
}

fn update(
    file: Option<&mut RegionFile>,
    pos: ChunkPos,
    prior: Option<&Slot>,
    current: Current,
) -> io::Result<Edit> {
    let mut compression = Compression::Deflate;
    let mut raw = None;
    if let Some(file) = file
        && let Some(entry) = file.entry(pos)?
    {
        if entry.external {
            return Err(invalid("copied entity chunk became external"));
        }
        compression = entry.compression;
        raw = file.read_limited(pos, MAX_CHUNK_BYTES, MAX_CHUNK_BYTES)?;
    }
    if raw.as_deref().map(sha256) != prior.map(|slot| slot.disk) {
        return Err(invalid("stale copied entity chunk"));
    }
    let chunk = match raw {
        Some(bytes) => EntityChunk::from_nbt(
            pos,
            level::upgrade::upgrade_nbt_in_memory(
                decode(&bytes)?,
                crate::filefix::access::DataType::EntityChunk,
            )?,
        )?,
        None => EntityChunk::new(pos),
    };
    // Leave unmanaged roots in relative order. Reuse the exact tags of
    // unchanged entities even if a swap removal has moved them to a new slot.
    let ids = chunk.entities().iter().map(|e| e.uuid).collect::<Vec<_>>();
    let mut root = chunk.into_nbt();
    let Some(Tag::List(records)) = root.get_mut("Entities") else {
        unreachable!()
    };
    let mut retained = HashMap::new();
    let mut slots = Vec::new();
    for (id, tag) in ids.into_iter().zip(std::mem::take(records)) {
        if let Some(old) = prior.and_then(|slot| slot.managed.get(&id)) {
            if current.managed.get(&id) == Some(old) {
                retained.insert(id, tag);
            }
            slots.push(None);
        } else {
            slots.push(Some(tag));
        }
    }
    let mut managed = current.order.iter().map(|id| -> io::Result<Tag> {
        if let Some(tag) = retained.remove(id) {
            return Ok(tag);
        }
        Ok(Tag::Compound(decode(&current.records[id])?))
    });
    let mut next = Vec::new();
    for slot in slots {
        if let Some(tag) = slot {
            next.push(tag);
        } else if let Some(tag) = managed.next() {
            next.push(tag?);
        }
    }
    for tag in managed {
        next.push(tag?);
    }
    *records = next;
    let bytes = nbt::write_file(&root).map_err(io::Error::other)?;
    if bytes.len() > MAX_CHUNK_BYTES {
        return Err(invalid("copied entity chunk too large"));
    }
    // Enforce the same load limits on the newly composed chunk. In
    // particular, a concentrated group of orbs must still reopen.
    EntityChunk::from_nbt(pos, decode(&bytes)?)?;
    let slot = Slot {
        disk: sha256(&bytes),
        size: bytes.len(),
        managed: current.managed,
        order: current.order,
    };
    Ok(Edit {
        slot,
        compression,
        bytes,
    })
}
