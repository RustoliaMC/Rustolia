use super::*;

struct EntitySections<T, C> {
    callbacks: C,
    visible: EntityLookup<T>,
    sections: EntitySectionStorage<T>,
    locations: HashMap<i32, SectionPos>,
    uuids: HashSet<Uuid>,
    visibility: HashMap<ChunkPos, Visibility>,
    fallback: Visibility,
}

impl<T: EntityAccess, C: LevelCallback<T>> EntitySections<T, C> {
    fn new(callbacks: C, fallback: Visibility) -> Self {
        Self {
            callbacks,
            fallback,
            visible: EntityLookup::default(),
            sections: EntitySectionStorage::default(),
            locations: HashMap::new(),
            uuids: HashSet::new(),
            visibility: HashMap::new(),
        }
    }

    fn visibility(&self, pos: ChunkPos) -> Visibility {
        self.visibility.get(&pos).copied().unwrap_or(self.fallback)
    }

    fn add(&mut self, entity: Arc<T>, loaded: bool) -> bool {
        if self.locations.contains_key(&entity.id()) || !self.uuids.insert(entity.uuid()) {
            return false;
        }
        let pos = SectionPos::from_block(entity.block_position());
        let status = self.visibility(pos.chunk());
        self.locations.insert(entity.id(), pos);
        self.sections
            .get_or_create(pos, status)
            .add(Arc::clone(&entity));
        if !loaded {
            self.callbacks.on_created(&entity);
        }
        let effective = status.effective(entity.as_ref());
        if effective.is_accessible() {
            self.start_tracking(&entity);
        }
        if effective.is_ticking() {
            self.callbacks.on_ticking_start(&entity);
        }
        true
    }

    fn start_tracking(&mut self, entity: &Arc<T>) {
        self.visible.add(Arc::clone(entity));
        self.callbacks.on_tracking_start(entity);
    }

    fn stop_tracking(&mut self, entity: &T) {
        self.callbacks.on_tracking_end(entity);
        self.visible.remove(entity.id());
    }

    fn take_from_section(&mut self, pos: SectionPos, id: i32) -> Option<(Arc<T>, Visibility)> {
        let section = self.sections.sections.get_mut(&pos.packed())?;
        let entity = section.remove(id)?;
        let status = section.status();
        if section.is_empty() {
            self.sections.remove(pos);
        }
        Some((entity, status))
    }

    fn on_move(&mut self, id: i32) {
        let Some(&old_pos) = self.locations.get(&id) else {
            return;
        };
        let Some(entity) = self
            .sections
            .get(old_pos)
            .and_then(|section| section.entities().iter().find(|entity| entity.id() == id))
        else {
            return;
        };
        let new_pos = SectionPos::from_block(entity.block_position());
        if old_pos == new_pos {
            return;
        }

        let Some((entity, old_status)) = self.take_from_section(old_pos, id) else {
            return;
        };
        let new_status = self.visibility(new_pos.chunk());
        self.sections
            .get_or_create(new_pos, new_status)
            .add(Arc::clone(&entity));
        self.locations.insert(id, new_pos);

        let old = old_status.effective(entity.as_ref());
        let new = new_status.effective(entity.as_ref());
        let transient = self.fallback == Visibility::Tracked;
        if transient {
            self.callbacks.on_section_change(&entity);
        }
        match (old.is_accessible(), new.is_accessible()) {
            (false, true) => self.start_tracking(&entity),
            (true, false) => self.stop_tracking(&entity),
            _ => {}
        }
        match (old.is_ticking(), new.is_ticking()) {
            (false, true) => self.callbacks.on_ticking_start(&entity),
            (true, false) => self.callbacks.on_ticking_end(&entity),
            _ => {}
        }
        if !transient && new.is_accessible() {
            self.callbacks.on_section_change(&entity);
        }
    }

    fn on_remove(&mut self, id: i32, reason: RemovalReason) {
        let Some(pos) = self.locations.remove(&id) else {
            return;
        };
        let Some((entity, status)) = self.take_from_section(pos, id) else {
            return;
        };
        let effective = status.effective(entity.as_ref());
        if effective.is_ticking() {
            self.callbacks.on_ticking_end(&entity);
        }
        let transient = self.fallback == Visibility::Tracked;
        if transient {
            self.callbacks.on_tracking_end(&entity);
            self.callbacks.on_destroyed(&entity);
            self.visible.remove(id);
        } else {
            if effective.is_accessible() {
                self.stop_tracking(&entity);
            }
            if reason.should_destroy() {
                self.callbacks.on_destroyed(&entity);
            }
        }
        self.uuids.remove(&entity.uuid());
    }

    fn update_visibility(&mut self, pos: ChunkPos, status: Visibility) {
        if status == self.fallback {
            self.visibility.remove(&pos);
        } else {
            self.visibility.insert(pos, status);
        }

        let positions: Vec<_> = self.sections.in_chunk(pos).map(|(key, _)| key).collect();
        for position in positions {
            let section = self.sections.get_or_create(position, status);
            let old = section.update_chunk_status(status);
            if old == status {
                continue;
            }
            let entities: Vec<_> = section
                .entities()
                .iter()
                .filter(|entity| !entity.is_always_ticking())
                .cloned()
                .collect();
            if old.is_ticking() && !status.is_ticking() {
                for entity in &entities {
                    self.callbacks.on_ticking_end(entity);
                }
            }
            match (old.is_accessible(), status.is_accessible()) {
                (false, true) => {
                    for entity in &entities {
                        self.start_tracking(entity);
                    }
                }
                (true, false) => {
                    for entity in &entities {
                        self.stop_tracking(entity);
                    }
                }
                _ => {}
            }
            if !old.is_ticking() && status.is_ticking() {
                for entity in &entities {
                    self.callbacks.on_ticking_start(entity);
                }
            }
        }
    }

    fn getter(&self) -> LevelEntityGetterAdapter<'_, T> {
        LevelEntityGetterAdapter {
            visible: &self.visible,
            sections: &self.sections,
        }
    }
}

pub struct TransientEntitySectionManager<T, C> {
    inner: EntitySections<T, C>,
}

impl<T: EntityAccess, C: LevelCallback<T>> TransientEntitySectionManager<T, C> {
    pub fn new(callbacks: C) -> Self {
        Self {
            inner: EntitySections::new(callbacks, Visibility::Tracked),
        }
    }
    pub fn start_ticking(&mut self, pos: ChunkPos) {
        self.inner.update_visibility(pos, Visibility::Ticking);
    }
    pub fn stop_ticking(&mut self, pos: ChunkPos) {
        self.inner.update_visibility(pos, Visibility::Tracked);
    }
    pub fn add_entity(&mut self, entity: Arc<T>) -> bool {
        self.inner.add(entity, false)
    }
    pub fn getter(&self) -> LevelEntityGetterAdapter<'_, T> {
        self.inner.getter()
    }
    pub fn count(&self) -> usize {
        self.inner.visible.count()
    }
    pub fn callbacks(&self) -> &C {
        &self.inner.callbacks
    }
    pub fn gather_stats(&self) -> String {
        format!(
            "{},{},{}",
            self.count(),
            self.inner.sections.count(),
            self.inner.visibility.len()
        )
    }
}

impl<T: EntityAccess, C: LevelCallback<T>> EntityInLevelCallback
    for TransientEntitySectionManager<T, C>
{
    fn on_move(&mut self, id: i32) {
        self.inner.on_move(id);
    }
    fn on_remove(&mut self, id: i32, reason: RemovalReason) {
        self.inner.on_remove(id, reason);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ChunkLoadStatus {
    Pending,
    Loaded,
}

pub struct PersistentEntitySectionManager<T, C, S> {
    inner: EntitySections<T, C>,
    storage: S,
    loads: BTreeMap<ChunkPos, ChunkLoadStatus>,
    to_unload: BTreeSet<ChunkPos>,
}

impl<T: EntityAccess, C: LevelCallback<T>, S: EntityPersistentStorage<T>>
    PersistentEntitySectionManager<T, C, S>
{
    pub fn new(callbacks: C, storage: S) -> Self {
        Self {
            inner: EntitySections::new(callbacks, Visibility::Hidden),
            storage,
            loads: BTreeMap::new(),
            to_unload: BTreeSet::new(),
        }
    }

    pub fn add_new_entity(&mut self, entity: Arc<T>) -> bool {
        self.inner.add(entity, false)
    }

    pub fn add_legacy_chunk_entities(&mut self, entities: impl IntoIterator<Item = Arc<T>>) {
        for entity in entities {
            self.inner.add(entity, true);
        }
    }
    pub fn add_world_gen_chunk_entities(&mut self, entities: impl IntoIterator<Item = Arc<T>>) {
        for entity in entities {
            self.add_new_entity(entity);
        }
    }

    pub fn getter(&self) -> LevelEntityGetterAdapter<'_, T> {
        self.inner.getter()
    }
    pub fn count(&self) -> usize {
        self.inner.visible.count()
    }
    pub fn callbacks(&self) -> &C {
        &self.inner.callbacks
    }
    pub fn is_loaded(&self, uuid: Uuid) -> bool {
        self.inner.uuids.contains(&uuid)
    }
    pub fn is_ticking(&self, pos: ChunkPos) -> bool {
        self.inner.visibility(pos).is_ticking()
    }
    pub fn are_entities_loaded(&self, pos: ChunkPos) -> bool {
        self.loads.get(&pos) == Some(&ChunkLoadStatus::Loaded)
    }
    pub fn is_pending(&self, pos: ChunkPos) -> bool {
        self.loads.get(&pos) == Some(&ChunkLoadStatus::Pending)
    }
    pub fn entities_in_chunk(&self, pos: ChunkPos) -> impl Iterator<Item = &Arc<T>> {
        self.inner
            .sections
            .in_chunk(pos)
            .flat_map(|(_, section)| section.entities())
    }

    pub fn ensure_chunk_queued_for_load(&mut self, pos: ChunkPos) {
        self.loads.entry(pos).or_insert(ChunkLoadStatus::Pending);
    }

    pub fn update_chunk_status(&mut self, pos: ChunkPos, status: Visibility) {
        if status.is_accessible() {
            self.to_unload.remove(&pos);
            self.ensure_chunk_queued_for_load(pos);
        } else {
            self.to_unload.insert(pos);
        }
        self.inner.update_visibility(pos, status);
    }

    pub fn process_pending_loads(&mut self) -> io::Result<()> {
        let pending: Vec<_> = self
            .loads
            .iter()
            .filter_map(|(&pos, &state)| (state == ChunkLoadStatus::Pending).then_some(pos))
            .collect();
        let mut first_error = None;
        for pos in pending {
            match self.storage.load_entities(pos) {
                Ok(chunk) if chunk.pos == pos => {
                    self.add_legacy_chunk_entities(chunk.entities);
                    self.loads.insert(pos, ChunkLoadStatus::Loaded);
                    let entities: Vec<_> = self.entities_in_chunk(pos).cloned().collect();
                    self.inner.callbacks.on_entities_loaded(pos, &entities);
                }
                result => {
                    first_error.get_or_insert_with(|| {
                        result.err().unwrap_or_else(|| {
                            io::Error::new(
                                io::ErrorKind::InvalidData,
                                "entity storage returned the wrong chunk",
                            )
                        })
                    });
                }
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    fn store_chunk(&mut self, pos: ChunkPos, unload: bool) -> io::Result<bool> {
        let state = self.loads.get(&pos).copied();
        if state == Some(ChunkLoadStatus::Pending) {
            return Ok(false);
        }
        let roots: Vec<_> = self
            .entities_in_chunk(pos)
            .filter(|entity| entity.should_be_saved())
            .cloned()
            .collect();
        if state.is_none() && !roots.is_empty() {
            self.ensure_chunk_queued_for_load(pos);
            return Ok(false);
        }
        if state == Some(ChunkLoadStatus::Loaded) {
            if unload {
                self.inner.callbacks.on_entities_unloaded(pos, &roots);
            }
            self.storage.store_entities(ChunkEntities {
                pos,
                entities: roots.clone(),
            })?;
        }
        if unload {
            let mut seen = HashSet::new();
            let mut ids: Vec<_> = roots.iter().rev().map(|entity| entity.id()).collect();
            while let Some(id) = ids.pop() {
                if !seen.insert(id) {
                    continue;
                }
                if let Some(entity) = self
                    .inner
                    .locations
                    .get(&id)
                    .and_then(|&section| self.inner.sections.get(section))
                    .and_then(|section| section.entities().iter().find(|entity| entity.id() == id))
                {
                    ids.extend(entity.passenger_ids().into_iter().rev());
                    entity.set_removed(RemovalReason::UnloadedToChunk);
                }
                self.inner.on_remove(id, RemovalReason::UnloadedToChunk);
            }
            self.loads.remove(&pos);
            self.to_unload.remove(&pos);
        }
        Ok(true)
    }

    pub fn tick(&mut self) -> io::Result<()> {
        let mut result = self.process_pending_loads();
        for pos in self.to_unload.clone() {
            if let Err(error) = self.store_chunk(pos, true) {
                result = result.and(Err(error));
            }
        }
        result
    }

    fn chunks_to_save(&self) -> BTreeSet<ChunkPos> {
        let mut chunks = self.inner.sections.chunks();
        chunks.extend(
            self.loads
                .iter()
                .filter_map(|(&pos, &state)| (state == ChunkLoadStatus::Loaded).then_some(pos)),
        );
        chunks
    }

    pub fn auto_save(&mut self) -> io::Result<()> {
        for pos in self.chunks_to_save() {
            self.store_chunk(pos, !self.inner.visibility(pos).is_accessible())?;
        }
        Ok(())
    }

    pub fn save_all(&mut self) -> io::Result<()> {
        let mut remaining = self.chunks_to_save();
        while !remaining.is_empty() {
            self.storage.flush(false)?;
            self.process_pending_loads()?;
            for pos in remaining.clone() {
                if self.store_chunk(pos, !self.inner.visibility(pos).is_accessible())? {
                    remaining.remove(&pos);
                }
            }
        }
        self.storage.flush(true)
    }

    pub fn close(&mut self, save: bool) -> io::Result<()> {
        if save {
            self.save_all()?;
        }
        self.storage.close()
    }

    pub fn dump_sections(&self, mut output: impl io::Write) -> io::Result<()> {
        writeln!(output, "x,y,z,visibility,load_status,entity_count")?;
        for (&key, section) in &self.inner.sections.sections {
            let pos = SectionPos::from_packed(key);
            let [x, y, z] = pos.0;
            let status = match section.status() {
                Visibility::Hidden => "HIDDEN",
                Visibility::Tracked => "TRACKED",
                Visibility::Ticking => "TICKING",
            };
            let load = match self.loads.get(&pos.chunk()) {
                None => "FRESH",
                Some(ChunkLoadStatus::Pending) => "PENDING",
                Some(ChunkLoadStatus::Loaded) => "LOADED",
            };
            writeln!(output, "{x},{y},{z},{status},{load},{}", section.len())?;
        }
        Ok(())
    }

    pub fn gather_stats(&self) -> String {
        format!(
            "{},{},{},{},{},0,{}",
            self.inner.uuids.len(),
            self.count(),
            self.inner.sections.count(),
            self.loads.len(),
            self.inner.visibility.len(),
            self.to_unload.len()
        )
    }
}

impl<T: EntityAccess, C: LevelCallback<T>, S: EntityPersistentStorage<T>> EntityInLevelCallback
    for PersistentEntitySectionManager<T, C, S>
{
    fn on_move(&mut self, id: i32) {
        self.inner.on_move(id);
    }
    fn on_remove(&mut self, id: i32, reason: RemovalReason) {
        self.inner.on_remove(id, reason);
    }
}

impl<T: EntityAccess, C: LevelCallback<T>, S: EntityPersistentStorage<T>> ChunkStatusUpdateListener
    for PersistentEntitySectionManager<T, C, S>
{
    fn on_chunk_status_change(&mut self, pos: ChunkPos, status: FullChunkStatus) {
        self.update_chunk_status(pos, Visibility::from_full_chunk_status(status));
    }
}
