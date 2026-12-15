use super::{
    Digest, EntityPose, EntityRecord, compound, compound_mut, current, identifier, invalid, list,
    list_mut,
};
use crate::chunk::DATA_VERSION;
use crate::nbt::{Compound, MAX_DEPTH, Tag};
use crate::region::ChunkPos;
use std::collections::{HashMap, HashSet};
use std::io;

/// Paper chunks.entity-per-chunk-save-limit. An absent or negative limit is
/// unlimited. Loading counts riders, while saving counts only vehicle roots.
#[derive(Default, Debug)]
pub struct EntityLimits(HashMap<String, usize>);

impl EntityLimits {
    pub fn set(&mut self, id: &str, limit: i32) -> io::Result<()> {
        let key = identifier(id)?;
        if limit < 0 {
            self.0.remove(&key);
        } else {
            self.0.insert(key, limit as usize);
        }
        Ok(())
    }
}

fn accept(limits: &mut HashMap<String, usize>, id: &str) -> bool {
    let Some(count) = limits.get_mut(id) else {
        return true;
    };
    if *count == 0 {
        return false;
    }
    *count -= 1;
    true
}

fn parse(
    fields: &Compound,
    depth: usize,
    seen: &mut HashSet<[u8; 16]>,
) -> io::Result<EntityRecord> {
    // Each mount adds a list and a compound. Reserve room for the root and Pos.
    if depth > (MAX_DEPTH - 2) / 2 {
        return Err(invalid("passenger tree exceeds NBT depth"));
    }
    let mut record = EntityRecord::read(fields)?;
    if !seen.insert(record.uuid) {
        return Err(invalid("duplicate entity UUID in chunk"));
    }
    if fields.get("Passengers").is_some() {
        for tag in list(fields, "Passengers")? {
            record
                .passengers
                .push(parse(compound(tag)?, depth + 1, seen)?);
        }
    }
    Ok(record)
}

fn locate(records: &[EntityRecord], uuid: [u8; 16], path: &mut Vec<usize>) -> bool {
    for (i, record) in records.iter().enumerate() {
        path.push(i);
        if record.uuid == uuid || locate(&record.passengers, uuid, path) {
            return true;
        }
        path.pop();
    }
    false
}

fn align_riders(vehicle: &mut EntityRecord, fields: &mut Compound) {
    if vehicle.passengers.is_empty() {
        return;
    }
    for (child, raw) in vehicle
        .passengers
        .iter_mut()
        .zip(list_mut(fields, "Passengers"))
    {
        // Entity.saveWithoutId writes the vehicle's horizontal coordinates,
        // retaining the rider's own Y, motion and rotation.
        let fields = compound_mut(raw);
        child.pose.pos[0] = vehicle.pose.pos[0];
        child.pose.pos[2] = vehicle.pose.pos[2];
        child.pose.write_position(fields);
        align_riders(child, fields);
    }
}

fn filter_riders(record: &EntityRecord, fields: &mut Compound) {
    if record.passengers.is_empty() {
        return;
    }
    let raw = list_mut(fields, "Passengers");
    let mut riders = record.passengers.iter();
    raw.retain_mut(|entry| {
        let rider = riders.next().expect("matching passenger projection");
        if !rider.persist {
            return false;
        }
        filter_riders(rider, compound_mut(entry));
        true
    });
    if raw.is_empty() {
        fields.remove("Passengers");
    }
}

#[derive(Debug)]
pub struct EntityChunk {
    pos: ChunkPos,
    root: Compound,
    entities: Vec<EntityRecord>,
    uuids: HashSet<[u8; 16]>,
    pub(super) source: Option<Digest>,
}

impl EntityChunk {
    pub fn new(pos: ChunkPos) -> Self {
        let mut root = Compound::new();
        root.insert("DataVersion", Tag::Int(DATA_VERSION));
        root.insert("Entities", Tag::List(Vec::new()));
        root.insert("Position", Tag::IntArray(vec![pos.x, pos.z]));
        Self {
            pos,
            root,
            entities: Vec::new(),
            uuids: HashSet::new(),
            source: None,
        }
    }

    pub fn from_nbt(pos: ChunkPos, root: Compound) -> io::Result<Self> {
        current(&root)?;
        let Some(Tag::IntArray(pair)) = root.get("Position") else {
            return Err(invalid("missing entity chunk position"));
        };
        if pair.as_slice() != [pos.x, pos.z] {
            return Err(invalid(
                "entity chunk coordinates disagree with region index",
            ));
        }
        let mut entities = Vec::new();
        let mut uuids = HashSet::new();
        for tag in list(&root, "Entities")? {
            let record = parse(compound(tag)?, 1, &mut uuids)?;
            if record.pose.chunk() != pos {
                return Err(invalid("entity root outside chunk"));
            }
            entities.push(record);
        }
        Ok(Self {
            pos,
            root,
            entities,
            uuids,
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
    pub fn entities(&self) -> &[EntityRecord] {
        &self.entities
    }
    pub fn entity_count(&self) -> usize {
        self.uuids.len()
    }

    pub(crate) const BASTION_BRUTES: &str = "rustolia:bastion_brutes";

    /// Keep a structure's consumed requests in the same atomic replacement
    /// as its entities, without discarding the source revision for save.
    pub(crate) fn mark_bastion_brutes(&mut self, receipt: Compound) {
        self.root
            .insert(Self::BASTION_BRUTES, Tag::Compound(receipt));
    }

    /// EntityType.loadEntitiesRecursive visits roots in list order, then
    /// their descendants in preorder. Skipping a vehicle skips its riders.
    pub fn load_order(&self, limits: &EntityLimits) -> Vec<&EntityRecord> {
        let mut left = limits.0.clone();
        let mut pending: Vec<_> = self.entities.iter().rev().collect();
        let mut result = Vec::new();
        while let Some(record) = pending.pop() {
            if accept(&mut left, &record.id) {
                result.push(record);
                pending.extend(record.passengers.iter().rev());
            }
        }
        result
    }

    /// Project a live save with the configured limits and Bukkit persistence
    /// flags. Raw disk edits keep all records unless explicitly removed.
    pub fn packed_for_save(&self, limits: &EntityLimits, force: bool) -> Option<Compound> {
        let mut left = limits.0.clone();
        let mut result = self.root.clone();
        let mut roots = self.entities.iter();
        let records = list_mut(&mut result, "Entities");
        records.retain_mut(|tag| {
            let entity = roots.next().expect("matching entity projection");
            if !accept(&mut left, &entity.id) || !entity.persist {
                return false;
            }
            filter_riders(entity, compound_mut(tag));
            true
        });
        if !force && records.is_empty() {
            None
        } else {
            Some(result)
        }
    }

    fn path(&self, uuid: [u8; 16]) -> Option<Vec<usize>> {
        let mut path = Vec::new();
        (self.uuids.contains(&uuid) && locate(&self.entities, uuid, &mut path)).then_some(path)
    }

    fn at(&self, path: &[usize]) -> (&EntityRecord, &Compound) {
        let mut typed = &self.entities;
        let mut fields = &self.root;
        let mut key = "Entities";
        for (depth, &i) in path.iter().enumerate() {
            let entry = &typed[i];
            fields = compound(&list(fields, key).expect("validated entity list")[i])
                .expect("validated entity tag");
            if depth + 1 == path.len() {
                return (entry, fields);
            }
            typed = &entry.passengers;
            key = "Passengers";
        }
        unreachable!()
    }

    fn siblings_mut(
        &mut self,
        parent: &[usize],
    ) -> (&mut Vec<EntityRecord>, &mut Compound, &'static str) {
        let mut typed = &mut self.entities;
        let mut fields = &mut self.root;
        let mut key = "Entities";
        for &i in parent {
            typed = &mut typed[i].passengers;
            fields = compound_mut(&mut list_mut(fields, key)[i]);
            key = "Passengers";
        }
        (typed, fields, key)
    }

    pub fn find(&self, uuid: [u8; 16]) -> Option<&EntityRecord> {
        Some(self.at(&self.path(uuid)?).0)
    }

    pub fn record_nbt(&self, uuid: [u8; 16]) -> Option<&Compound> {
        Some(self.at(&self.path(uuid)?).1)
    }

    pub fn insert(&mut self, fields: Compound) -> io::Result<()> {
        self.insert_at(&[], fields)
    }

    pub fn insert_passenger(&mut self, vehicle: [u8; 16], fields: Compound) -> io::Result<()> {
        let path = self
            .path(vehicle)
            .ok_or_else(|| invalid("unknown vehicle UUID"))?;
        self.insert_at(&path, fields)
    }

    fn insert_at(&mut self, parent: &[usize], mut fields: Compound) -> io::Result<()> {
        let mut incoming = HashSet::new();
        let mut record = parse(&fields, parent.len() + 1, &mut incoming)?;
        if !incoming.is_disjoint(&self.uuids) {
            return Err(invalid("duplicate entity UUID in chunk"));
        }
        if parent.is_empty() {
            if record.pose.chunk() != self.pos {
                return Err(invalid("entity root outside chunk"));
            }
        } else {
            let vehicle = self.at(parent).0.pose;
            record.pose.pos[0] = vehicle.pos[0];
            record.pose.pos[2] = vehicle.pos[2];
            record.pose.write_position(&mut fields);
            align_riders(&mut record, &mut fields);
        }
        let (typed, node, key) = self.siblings_mut(parent);
        if node.get(key).is_none() {
            node.insert(key, Tag::List(Vec::new()));
        }
        list_mut(node, key).push(Tag::Compound(fields));
        typed.push(record);
        self.uuids.extend(incoming);
        Ok(())
    }

    pub fn remove(&mut self, uuid: [u8; 16]) -> Option<Compound> {
        let path = self.path(uuid)?;
        let (&i, parent) = path.split_last()?;
        let (typed, node, key) = self.siblings_mut(parent);
        let record = typed.remove(i);
        let Tag::Compound(fields) = list_mut(node, key).remove(i) else {
            unreachable!()
        };
        if !parent.is_empty() && typed.is_empty() {
            node.remove(key);
        }
        let mut pending = vec![&record];
        while let Some(entry) = pending.pop() {
            self.uuids.remove(&entry.uuid);
            pending.extend(&entry.passengers);
        }
        Some(fields)
    }

    pub fn set_pose(&mut self, uuid: [u8; 16], mut pose: EntityPose) -> io::Result<()> {
        pose.validate()?;
        let path = self
            .path(uuid)
            .ok_or_else(|| invalid("unknown entity UUID"))?;
        let (&i, parent) = path.split_last().expect("entity path");
        if parent.is_empty() {
            if pose.chunk() != self.pos {
                return Err(invalid(
                    "use separate ownership transfer for a cross-chunk move",
                ));
            }
        } else {
            let vehicle = self.at(parent).0.pose;
            pose.pos[0] = vehicle.pos[0];
            pose.pos[2] = vehicle.pos[2];
        }
        let (typed, node, key) = self.siblings_mut(parent);
        let fields = compound_mut(&mut list_mut(node, key)[i]);
        typed[i].pose = pose;
        pose.write(fields);
        align_riders(&mut typed[i], fields);
        Ok(())
    }
}
