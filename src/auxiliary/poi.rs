mod kind;
pub use kind::PoiType;

use super::{Digest, boolean, compound, compound_mut, current, id, invalid, list, list_mut};
use crate::chunk::DATA_VERSION;
use crate::nbt::{Compound, Tag};
use crate::region::ChunkPos;
use std::collections::{BTreeMap, HashSet};
use std::io;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PoiRecord {
    pub pos: [i32; 3],
    pub id: String,
    pub free_tickets: i32,
}

impl PoiRecord {
    fn read(fields: &Compound) -> io::Result<Self> {
        let Some(Tag::IntArray(abc)) = fields.get("pos") else {
            return Err(invalid("missing POI position"));
        };
        let pos = abc
            .as_slice()
            .try_into()
            .map_err(|_| invalid("expected three POI coordinates"))?;
        let id = id(fields, "type")?;
        let free_tickets = match fields.get("free_tickets") {
            None => 0,
            Some(&Tag::Int(n)) if n >= 0 => n,
            _ => return Err(invalid("invalid POI free_tickets")),
        };
        if PoiType::get(&id).is_some_and(|kind| free_tickets > kind.max_tickets) {
            return Err(invalid("POI tickets exceed type capacity"));
        }
        Ok(Self {
            pos,
            id,
            free_tickets,
        })
    }

    pub fn kind(&self) -> Option<PoiType> {
        PoiType::get(&self.id)
    }
    pub fn has_space(&self) -> bool {
        self.free_tickets > 0
    }
    pub fn is_occupied(&self) -> Option<bool> {
        self.kind()
            .map(|kind| kind.max_tickets != self.free_tickets)
    }

    fn write_tickets(&self, fields: &mut Compound) {
        // PoiRecord.Packed.CODEC omits the default zero.
        if self.free_tickets == 0 {
            fields.remove("free_tickets");
        } else {
            fields.insert("free_tickets", Tag::Int(self.free_tickets));
        }
    }
}

#[derive(Debug)]
pub struct PoiSection {
    pub valid: bool,
    pub records: Vec<PoiRecord>,
}

impl PoiSection {
    pub fn is_empty(&self) -> bool {
        self.valid && self.records.is_empty()
    }

    fn index(&self, pos: [i32; 3]) -> Option<usize> {
        self.records.iter().position(|entry| entry.pos == pos)
    }
}

#[derive(Debug)]
pub struct PoiChunk {
    pos: ChunkPos,
    root: Compound,
    sections: BTreeMap<i32, PoiSection>,
    managed: HashSet<[i32; 3]>,
    pub(super) source: Option<Digest>,
}

fn in_chunk(chunk: ChunkPos, [x, _, z]: [i32; 3]) -> bool {
    x >> 4 == chunk.x && z >> 4 == chunk.z
}

impl PoiChunk {
    pub fn new(pos: ChunkPos) -> Self {
        let mut root = Compound::new();
        root.insert("Sections", Tag::Compound(Compound::new()));
        root.insert("DataVersion", Tag::Int(DATA_VERSION));
        Self {
            pos,
            root,
            sections: BTreeMap::new(),
            managed: HashSet::new(),
            source: None,
        }
    }

    pub fn from_nbt(pos: ChunkPos, root: Compound) -> io::Result<Self> {
        current(&root)?;
        let Some(Tag::Compound(raw)) = root.get("Sections") else {
            return Err(invalid("missing POI Sections"));
        };
        let mut sections = BTreeMap::new();
        let mut managed = HashSet::new();
        for (name, tag) in raw.iter() {
            let name = name.to_string_lossy();
            let Ok(y) = name.parse::<i32>() else {
                // A namespaced extension within Sections is opaque.
                if name.contains(':') {
                    continue;
                }
                return Err(invalid("invalid POI section key"));
            };
            if y.to_string() != name || !((i32::MIN >> 4)..=(i32::MAX >> 4)).contains(&y) {
                return Err(invalid("invalid POI section key"));
            }
            let fields = compound(tag)?;
            let valid = boolean(fields, "Valid", false)?;
            let entries = list(fields, "Records")?;
            if entries.len() > 4096 {
                return Err(invalid("too many POIs in a section"));
            }
            let mut records = Vec::with_capacity(entries.len());
            let mut seen = HashSet::new();
            for entry in entries {
                let fields = compound(entry)?;
                let record = PoiRecord::read(fields)?;
                if matches!(fields.get("rustolia:managed"), Some(Tag::Byte(1))) {
                    managed.insert(record.pos);
                }
                if !in_chunk(pos, record.pos) || record.pos[1] >> 4 != y {
                    return Err(invalid("POI position outside section"));
                }
                if !seen.insert(record.pos) {
                    return Err(invalid("duplicate POI block position"));
                }
                records.push(record);
            }
            sections.insert(y, PoiSection { valid, records });
        }
        Ok(Self {
            pos,
            root,
            sections,
            managed,
            source: None,
        })
    }

    pub fn pos(&self) -> ChunkPos {
        self.pos
    }
    pub fn as_nbt(&self) -> &Compound {
        &self.root
    }
    pub fn into_nbt(self) -> Compound {
        self.root
    }
    pub fn sections(&self) -> &BTreeMap<i32, PoiSection> {
        &self.sections
    }

    pub fn record(&self, pos: [i32; 3]) -> Option<&PoiRecord> {
        let section = self.sections.get(&(pos[1] >> 4))?;
        Some(&section.records[section.index(pos)?])
    }

    /// An invalid section must survive a save even with no POIs. On load
    /// it prompts the server to refresh against the chunk's block palette.
    pub fn is_empty(&self) -> bool {
        self.sections.values().all(PoiSection::is_empty)
    }

    fn section_mut(&mut self, y: i32) -> (&mut PoiSection, &mut Compound) {
        let sections = compound_mut(self.root.get_mut("Sections").expect("validated Sections"));
        let key = y.to_string();
        let typed = self.sections.entry(y).or_insert_with(|| {
            let mut fields = Compound::new();
            fields.insert("Valid", Tag::Byte(1));
            fields.insert("Records", Tag::List(Vec::new()));
            sections.insert(key.as_str(), Tag::Compound(fields));
            PoiSection {
                valid: true,
                records: Vec::new(),
            }
        });
        (
            typed,
            compound_mut(sections.get_mut(&key).expect("matching POI projection")),
        )
    }

    pub fn set_valid(&mut self, y: i32, valid: bool) -> io::Result<()> {
        if !((i32::MIN >> 4)..=(i32::MAX >> 4)).contains(&y) {
            return Err(invalid("invalid POI section key"));
        }
        let (typed, fields) = self.section_mut(y);
        typed.valid = valid;
        if valid {
            fields.insert("Valid", Tag::Byte(1));
        } else {
            fields.remove("Valid");
        }
        Ok(())
    }

    /// Return false for an identical registration. Replacing a different
    /// type requires an explicit removal to avoid losing occupancy data.
    pub fn insert(&mut self, pos: [i32; 3], id: &str) -> io::Result<bool> {
        if !in_chunk(self.pos, pos) {
            return Err(invalid("POI position outside chunk"));
        }
        let kind = PoiType::get(id).ok_or_else(|| invalid("unknown POI type capacity"))?;
        if let Some(old) = self.record(pos) {
            if old.id == kind.id {
                return Ok(false);
            }
            return Err(invalid("another POI is registered at that position"));
        }
        let (section, fields) = self.section_mut(pos[1] >> 4);
        let record = PoiRecord {
            pos,
            id: kind.id.to_owned(),
            free_tickets: kind.max_tickets,
        };
        let mut entry = Compound::new();
        entry.insert("pos", Tag::IntArray(pos.into()));
        entry.insert("type", Tag::String(kind.id.into()));
        record.write_tickets(&mut entry);
        list_mut(fields, "Records").push(Tag::Compound(entry));
        section.records.push(record);
        Ok(true)
    }

    pub fn remove(&mut self, pos: [i32; 3]) -> Option<Compound> {
        let y = pos[1] >> 4;
        let index = self.sections.get(&y)?.index(pos)?;
        let (section, fields) = self.section_mut(y);
        section.records.remove(index);

        let Tag::Compound(record) = list_mut(fields, "Records").remove(index) else {
            unreachable!()
        };
        self.managed.remove(&pos);
        Some(record)
    }

    pub(crate) fn managed(&self, pos: [i32; 3]) -> bool {
        self.managed.contains(&pos)
    }

    /// Only records created by this native terrain writer are authoritative
    /// mirrors of resident memories. Imported or plugin POIs retain their
    /// own ticket counts and any extension fields, even on a type conflict.
    pub(crate) fn refresh_native(
        &mut self,
        mut sites: BTreeMap<[i32; 3], (PoiType, i32)>,
    ) -> io::Result<bool> {
        let mut removed = Vec::new();
        let mut changed = false;
        for (&y, section) in &self.sections {
            if !section.valid {
                sites.retain(|pos, _| pos[1] >> 4 != y);
                continue;
            }
            for record in &section.records {
                if !self.managed(record.pos) || record.kind().is_none() {
                    sites.remove(&record.pos);
                } else if sites
                    .get(&record.pos)
                    .is_none_or(|(kind, _)| Some(*kind) != record.kind())
                {
                    removed.push(record.pos);
                }
            }
        }
        for pos in removed {
            self.remove(pos);
            changed = true;
        }
        for (pos, (kind, used)) in sites {
            let inserted = self.insert(pos, kind.id)?;
            let free = kind.max_tickets - used.clamp(0, kind.max_tickets);
            if !inserted
                && self
                    .record(pos)
                    .is_some_and(|record| record.free_tickets == free)
            {
                continue;
            }
            let (section, fields) = self.section_mut(pos[1] >> 4);
            let index = section.index(pos).expect("registered POI");
            let record = &mut section.records[index];
            let raw = compound_mut(&mut list_mut(fields, "Records")[index]);
            record.free_tickets = free;
            record.write_tickets(raw);
            raw.insert("rustolia:managed", Tag::Byte(1));
            self.managed.insert(pos);
            changed = true;
        }
        Ok(changed)
    }

    /// Reconcile vanilla registrations against durable mounted terrain.
    /// A matching record keeps its occupancy and complete NBT payload.
    pub(crate) fn refresh_mounted(
        &mut self,
        mut sites: BTreeMap<[i32; 3], PoiType>,
        sections: std::ops::Range<i32>,
    ) -> io::Result<bool> {
        let mut removed = Vec::new();
        let mut invalid = Vec::new();
        for (&y, section) in self.sections.range(sections) {
            if !section.valid {
                invalid.push(y);
            }
            for record in &section.records {
                match record.kind() {
                    None => {
                        sites.remove(&record.pos);
                    }
                    Some(kind) if sites.get(&record.pos) == Some(&kind) => {
                        sites.remove(&record.pos);
                    }
                    Some(_) => removed.push(record.pos),
                }
            }
        }
        let changed = !removed.is_empty() || !invalid.is_empty() || !sites.is_empty();
        for pos in removed {
            self.remove(pos);
        }
        for (pos, kind) in sites {
            self.insert(pos, kind.id)?;
        }
        for y in invalid {
            self.set_valid(y, true)?;
        }
        Ok(changed)
    }

    pub fn acquire_ticket(&mut self, pos: [i32; 3]) -> io::Result<bool> {
        self.change(pos, true)
    }
    pub fn release_ticket(&mut self, pos: [i32; 3]) -> io::Result<bool> {
        self.change(pos, false)
    }

    fn change(&mut self, pos: [i32; 3], acquire: bool) -> io::Result<bool> {
        let y = pos[1] >> 4;
        let index = self
            .sections
            .get(&y)
            .and_then(|s| s.index(pos))
            .ok_or_else(|| invalid("unknown POI position"))?;
        let (section, fields) = self.section_mut(y);
        let record = &mut section.records[index];
        let capacity = record
            .kind()
            .ok_or_else(|| invalid("unknown POI capacity"))?
            .max_tickets;
        if acquire {
            if record.free_tickets == 0 {
                return Ok(false);
            }
            record.free_tickets -= 1;
        } else {
            if record.free_tickets == capacity {
                return Ok(false);
            }
            record.free_tickets += 1;
        }
        record.write_tickets(compound_mut(&mut list_mut(fields, "Records")[index]));
        Ok(true)
    }
}
