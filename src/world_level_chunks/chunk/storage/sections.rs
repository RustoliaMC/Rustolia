use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    ops::RangeInclusive,
    sync::Arc,
};

use crate::nbt::{Compound, Tag};

use super::super::super::{
    ChunkPos,
    entity::{ChunkEntities, EntityPersistentStorage, SectionPos},
    storage::{TagValueInput, ValueInput},
};
use super::{ChunkIOErrorReporter, SimpleRegionStorage};

pub trait EntityTagCodec<T> {
    fn decode(&mut self, input: TagValueInput<'_>) -> io::Result<Vec<Arc<T>>>;
    fn encode(&mut self, entity: &T) -> io::Result<Option<Compound>>;
}

pub struct EntityStorage<T, C, R> {
    pub region: SimpleRegionStorage,
    codec: C,
    reporter: R,
    empty_chunks: BTreeSet<ChunkPos>,
    entity: std::marker::PhantomData<fn() -> T>,
}

impl<T, C: EntityTagCodec<T>, R: ChunkIOErrorReporter> EntityStorage<T, C, R> {
    pub fn new(region: SimpleRegionStorage, codec: C, reporter: R) -> Self {
        Self {
            region,
            codec,
            reporter,
            empty_chunks: BTreeSet::new(),
            entity: std::marker::PhantomData,
        }
    }

    fn read_chunk(&mut self, pos: ChunkPos) -> io::Result<ChunkEntities<Arc<T>>> {
        if self.empty_chunks.contains(&pos) {
            return Ok(ChunkEntities {
                pos,
                entities: Vec::new(),
            });
        }
        let Some(tag) = self.region.read(pos)? else {
            self.empty_chunks.insert(pos);
            return Ok(ChunkEntities {
                pos,
                entities: Vec::new(),
            });
        };
        match tag.get("Position") {
            Some(Tag::IntArray(coordinates)) if coordinates.len() == 2 => {
                let other = ChunkPos {
                    x: coordinates[0],
                    z: coordinates[1],
                };
                if pos != other {
                    self.reporter
                        .report_misplaced_chunk(other, pos, self.region.storage_info());
                }
            }
            _ => self.reporter.report_chunk_load_failure(
                &io::Error::new(
                    io::ErrorKind::InvalidData,
                    "entity chunk Position must have two integers",
                ),
                self.region.storage_info(),
                pos,
            ),
        }
        let tag = self.region.upgrade_chunk_tag(tag, -1, None)?;
        let input = TagValueInput::without_context(&tag);
        let mut entities = Vec::new();
        for entity in input.children_list_or_empty("Entities") {
            match self.codec.decode(entity) {
                Ok(decoded) => entities.extend(decoded),
                Err(error) => {
                    self.reporter
                        .report_chunk_load_failure(&error, self.region.storage_info(), pos)
                }
            }
        }
        Ok(ChunkEntities { pos, entities })
    }

    fn save_chunk(&mut self, chunk: ChunkEntities<Arc<T>>) -> io::Result<()> {
        if chunk.entities.is_empty() {
            if !self.empty_chunks.contains(&chunk.pos) {
                self.region.write(chunk.pos, None)?;
                self.empty_chunks.insert(chunk.pos);
            }
            return Ok(());
        }
        let mut entities = Vec::new();
        for entity in chunk.entities {
            if let Some(tag) = self.codec.encode(&entity)? {
                entities.push(Tag::Compound(tag));
            }
        }
        let mut root = Compound::new();
        root.insert("DataVersion", Tag::Int(self.region.target_version()));
        root.insert("Entities", Tag::List(entities));
        root.insert("Position", Tag::IntArray(vec![chunk.pos.x, chunk.pos.z]));
        self.region.write(chunk.pos, Some(root))?;
        self.empty_chunks.remove(&chunk.pos);
        Ok(())
    }
}

impl<T, C: EntityTagCodec<T>, R: ChunkIOErrorReporter> EntityPersistentStorage<T>
    for EntityStorage<T, C, R>
{
    fn load_entities(&mut self, pos: ChunkPos) -> io::Result<ChunkEntities<Arc<T>>> {
        let result = self.read_chunk(pos);
        if let Err(error) = &result {
            self.reporter
                .report_chunk_load_failure(error, self.region.storage_info(), pos);
        }
        result
    }
    fn store_entities(&mut self, entities: ChunkEntities<Arc<T>>) -> io::Result<()> {
        let pos = entities.pos;
        let result = self.save_chunk(entities);
        if let Err(error) = &result {
            self.reporter
                .report_chunk_save_failure(error, self.region.storage_info(), pos);
        }
        result
    }
    fn flush(&mut self, sync: bool) -> io::Result<()> {
        self.region.synchronize(sync)
    }
    fn close(&mut self) -> io::Result<()> {
        self.region.close()
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum SectionLoad<'a, T> {
    Unloaded,
    Missing,
    Loaded(&'a T),
}

pub struct SectionStorage<T, R> {
    pub region: SimpleRegionStorage,
    reporter: R,
    section_range: RangeInclusive<i32>,
    sections: BTreeMap<i64, T>,
    loaded: BTreeSet<ChunkPos>,
    dirty: BTreeSet<ChunkPos>,
    decode: fn(TagValueInput<'_>) -> io::Result<T>,
    encode: fn(&T) -> io::Result<Compound>,
}

impl<T, R: ChunkIOErrorReporter> SectionStorage<T, R> {
    pub fn new(
        region: SimpleRegionStorage,
        reporter: R,
        section_range: RangeInclusive<i32>,
        decode: fn(TagValueInput<'_>) -> io::Result<T>,
        encode: fn(&T) -> io::Result<Compound>,
    ) -> Self {
        Self {
            region,
            reporter,
            section_range,
            sections: BTreeMap::new(),
            loaded: BTreeSet::new(),
            dirty: BTreeSet::new(),
            decode,
            encode,
        }
    }

    pub fn get(&self, pos: SectionPos) -> SectionLoad<'_, T> {
        match self.sections.get(&pos.packed()) {
            Some(value) => SectionLoad::Loaded(value),
            None if !self.loaded.contains(&pos.chunk()) => SectionLoad::Unloaded,
            None => SectionLoad::Missing,
        }
    }

    pub fn outside_stored_range(&self, pos: SectionPos) -> bool {
        !self.section_range.contains(&pos.0[1])
    }

    pub fn prefetch(&mut self, pos: ChunkPos) -> io::Result<()> {
        if self.loaded.contains(&pos) {
            return Ok(());
        }
        let upgraded = self.region.read(pos).and_then(|tag| {
            tag.map(|tag| self.region.upgrade_chunk_tag(tag, 1945, None))
                .transpose()
        });
        let upgraded = match upgraded {
            Ok(tag) => tag,
            Err(error) => {
                self.reporter
                    .report_chunk_load_failure(&error, self.region.storage_info(), pos);
                return Err(error);
            }
        };
        if let Some(root) = upgraded
            && let Some(Tag::Compound(sections)) = root.get("Sections")
        {
            for (key, tag) in sections.iter() {
                if let Ok(y) = key.to_string_lossy().parse::<i32>()
                    && self.section_range.contains(&y)
                    && let Tag::Compound(tag) = tag
                {
                    match (self.decode)(TagValueInput::without_context(tag)) {
                        Ok(section) => {
                            self.sections
                                .insert(SectionPos([pos.x, y, pos.z]).packed(), section);
                        }
                        Err(error) => self.reporter.report_chunk_load_failure(
                            &error,
                            self.region.storage_info(),
                            pos,
                        ),
                    }
                }
            }
        }
        self.loaded.insert(pos);
        Ok(())
    }

    pub fn get_or_load(&mut self, pos: SectionPos) -> io::Result<Option<&T>> {
        if self.outside_stored_range(pos) {
            return Ok(None);
        }
        self.prefetch(pos.chunk())?;
        Ok(self.sections.get(&pos.packed()))
    }

    pub fn get_or_create(
        &mut self,
        pos: SectionPos,
        create: impl FnOnce() -> T,
    ) -> io::Result<Option<&mut T>> {
        if self.outside_stored_range(pos) {
            return Ok(None);
        }
        self.prefetch(pos.chunk())?;
        self.dirty.insert(pos.chunk());
        Ok(Some(
            self.sections.entry(pos.packed()).or_insert_with(create),
        ))
    }

    pub fn set_dirty(&mut self, pos: SectionPos) -> bool {
        self.sections.contains_key(&pos.packed()) && self.dirty.insert(pos.chunk())
    }
    pub fn has_work(&self) -> bool {
        !self.dirty.is_empty()
    }

    pub fn flush(&mut self, pos: ChunkPos) -> io::Result<()> {
        if !self.dirty.contains(&pos) {
            return Ok(());
        }
        let result = self.write_chunk(pos);
        if let Err(error) = &result {
            self.reporter
                .report_chunk_save_failure(error, self.region.storage_info(), pos);
        } else {
            self.dirty.remove(&pos);
        }
        result
    }

    fn write_chunk(&self, pos: ChunkPos) -> io::Result<()> {
        let mut sections = Compound::new();
        let range =
            SectionPos([pos.x, 0, pos.z]).packed()..=SectionPos([pos.x, -1, pos.z]).packed();
        for (&key, section) in self.sections.range(range) {
            let y = SectionPos::from_packed(key).0[1];
            sections.insert(y.to_string(), Tag::Compound((self.encode)(section)?));
        }
        let mut root = Compound::new();
        root.insert("Sections", Tag::Compound(sections));
        root.insert("DataVersion", Tag::Int(self.region.target_version()));
        self.region.write(pos, Some(root))
    }

    pub fn tick(&mut self, mut have_time: impl FnMut() -> bool) -> io::Result<()> {
        while let Some(&pos) = self.dirty.first() {
            if !have_time() {
                break;
            }
            self.flush(pos)?;
        }
        Ok(())
    }
    pub fn flush_all(&mut self) -> io::Result<()> {
        self.tick(|| true)
    }
    pub fn close(&mut self) -> io::Result<()> {
        self.flush_all()?;
        self.region.close()
    }
}
