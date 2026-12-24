use super::*;
use crate::terrain::structure::StructureSpawn;
use std::io;

const PENDING: &str = "rustolia:pending_structure_spawns";
const HUT: &str = "minecraft:swamp_hut";
const ANCIENT_CITIES: &str = "rustolia:ancient_city_bounds";
const OUTPOSTS: &str = "rustolia:outpost_bounds";
const TRIAL: &str = "rustolia:trial_pieces";
const HUT_MOBS: [&str; 2] = ["minecraft:witch", "minecraft:cat"];

fn invalid_hut() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid swamp hut spawn requests",
    )
}

fn matches_legacy_spawn(request: &Compound, spawn: &StructureSpawn) -> bool {
    let mut original = request.clone();
    if let Some(edit) = original.remove("rustolia:transform")
        && !matches!(edit, Tag::Compound(_))
    {
        return false;
    }
    original == spawn.request_nbt()
}

#[cfg(test)]
#[test]
fn legacy_structure_markers_accept_data_edits_without_loosening_the_anchor() {
    let spawn = StructureSpawn { id: "minecraft:witch", block: [2, 64, 5] };
    let mut request = spawn.request_nbt();
    let mut edited = Compound::new();
    edited.insert("CustomName", Tag::String("Marsh keeper".into()));
    request.insert("rustolia:transform", Tag::Compound(edited));
    assert!(matches_legacy_spawn(&request, &spawn));
    request.insert("block", Tag::IntArray(vec![18, 64, 5]));
    assert!(!matches_legacy_spawn(&request, &spawn));
    request.insert("block", Tag::IntArray(spawn.block.to_vec()));
    request.insert("rustolia:transform", Tag::Int(1));
    assert!(!matches_legacy_spawn(&request, &spawn));
}

impl ChunkData {
    pub(crate) fn legacy_spawn_edit(&self, id: &str, block: [i32; 3]) -> Option<&Compound> {
        let Tag::List(entries) = self.fields.get(PENDING)? else { return None };
        entries.iter().find_map(|entry| {
            let Tag::Compound(request) = entry else { return None };
            if matches!(request.get("id"), Some(Tag::String(name)) if *name == id)
                && matches!(request.get("block"), Some(Tag::IntArray(pos)) if pos.as_slice() == block)
                && let Some(Tag::Compound(edit)) = request.get("rustolia:transform")
            {
                return Some(edit);
            }
            None
        })
    }

    // Cache the applicable override geometry at generation, so owner
    // threads never load a distant structure start to choose a spawn.
    pub(super) fn set_spawn_bounds(
        &mut self,
        slices: &[crate::terrain::structure::TemplateSlice],
    ) -> Result<(), ChunkError> {
        let pos = self.pos();
        use crate::terrain::structure::TemplateKind;
        let mut bounds = Vec::new();
        let mut outposts = Vec::new();
        let mut cities = Vec::new();
        for slice in slices {
            if !matches!(
                slice.kind,
                TemplateKind::TrialChambers | TemplateKind::Outpost | TemplateKind::AncientCity
            ) {
                continue;
            }
            let mut limits = [i32::MAX, i32::MAX, i32::MAX, i32::MIN, i32::MIN, i32::MIN];
            let Some(Tag::List(pieces)) = slice.start.get("Children") else {
                return Err(ChunkError::InvalidField("structures"));
            };
            for piece in pieces {
                let Tag::Compound(piece) = piece else {
                    return Err(ChunkError::InvalidField("structures"));
                };
                let Some(Tag::IntArray(bb)) = piece.get("BB") else {
                    return Err(ChunkError::InvalidField("structures"));
                };
                if bb.len() != 6 {
                    return Err(ChunkError::InvalidField("structures"));
                }
                if slice.kind != TemplateKind::TrialChambers {
                    for axis in 0..3 {
                        limits[axis] = limits[axis].min(bb[axis]);
                        limits[axis + 3] = limits[axis + 3].max(bb[axis + 3]);
                    }
                } else if (bb[0] >> 4..=bb[3] >> 4).contains(&pos.x)
                    && (bb[2] >> 4..=bb[5] >> 4).contains(&pos.z)
                {
                    bounds.extend_from_slice(bb);
                }
            }
            // STRUCTURE covers the union bounding box even between pieces.
            // BEARD_THIN and BEARD_BOX both expand all axes by 12.
            if slice.kind != TemplateKind::TrialChambers && !pieces.is_empty() {
                for axis in 0..3 {
                    limits[axis] -= 12;
                    limits[axis + 3] += 12;
                }
                if slice.kind == TemplateKind::AncientCity {
                    cities.extend(limits);
                } else {
                    outposts.extend(limits);
                }
            }
        }
        if !cities.is_empty() {
            Arc::make_mut(&mut self.fields).insert(ANCIENT_CITIES, Tag::IntArray(cities));
        }
        if !outposts.is_empty() {
            Arc::make_mut(&mut self.fields).insert(OUTPOSTS, Tag::IntArray(outposts));
        }
        if !bounds.is_empty() {
            Arc::make_mut(&mut self.fields).insert(TRIAL, Tag::IntArray(bounds));
        }
        Ok(())
    }

    pub(crate) fn trial_piece_contains(&self, pos: [i32; 3]) -> bool {
        self.inside_spawn_bounds(TRIAL, pos)
    }

    pub(crate) fn ancient_city_contains(&self, pos: [i32; 3]) -> bool {
        self.inside_spawn_bounds(ANCIENT_CITIES, pos)
    }

    pub(crate) fn outpost_contains(&self, pos: [i32; 3]) -> bool {
        self.inside_spawn_bounds(OUTPOSTS, pos)
    }

    fn inside_spawn_bounds(&self, key: &str, [x, y, z]: [i32; 3]) -> bool {
        if let Some(Tag::IntArray(bounds)) = self.fields.get(key) {
            bounds.as_chunks::<6>().0.iter().any(|b| {
                (b[0]..=b[3]).contains(&x)
                    && (b[1]..=b[4]).contains(&y)
                    && (b[2]..=b[5]).contains(&z)
            })
        } else {
            false
        }
    }

    pub(crate) fn has_generated_fortress_geometry(&self) -> bool {
        matches!(self.fields.get("rustolia:terrain"), Some(Tag::String(s))
            if *s == "fortresses" || *s == "bastions" || *s == "monster_rooms")
    }

    pub(crate) fn has_generated_monument_geometry(&self) -> bool {
        matches!(self.fields.get("rustolia:terrain"), Some(Tag::String(s)) if *s == "trial_chambers")
    }

    pub(crate) fn structure_references(&self, id: &str) -> &[i64] {
        if self.version == DATA_VERSION
            && let Some(Tag::Compound(structures)) = self.fields.get("structures")
            && let Some(Tag::Compound(references)) = structures.get("References")
            && let Some(Tag::LongArray(keys)) = references.get(id)
        {
            keys
        } else {
            &[]
        }
    }

    pub(crate) fn structure_start_boxes(&self, name: &str) -> Option<Vec<[i32; 6]>> {
        let Tag::Compound(structures) = self.fields.get("structures")? else {
            return None;
        };
        let Tag::Compound(starts) = structures.get("starts")? else {
            return None;
        };
        let Tag::Compound(start) = starts.get(name)? else {
            return None;
        };
        if !matches!(start.get("id"),Some(Tag::String(id)) if *id == name)
            || start.get("ChunkX") != Some(&Tag::Int(self.pos.x))
            || start.get("ChunkZ") != Some(&Tag::Int(self.pos.z))
        {
            return None;
        }
        let Tag::List(children) = start.get("Children")? else {
            return None;
        };
        children
            .iter()
            .map(|child| {
                let Tag::Compound(piece) = child else {
                    return None;
                };
                let Tag::IntArray(bb) = piece.get("BB")? else {
                    return None;
                };
                let bb: [i32; 6] = bb.as_slice().try_into().ok()?;
                (0..3).all(|i| bb[i] <= bb[i + 3]).then_some(bb)
            })
            .collect()
    }

    pub(crate) fn ship_frames(&self) -> io::Result<Vec<([i32; 3], u8)>> {
        let bad = || io::Error::new(io::ErrorKind::InvalidData, "invalid End ship frame marker");
        let Some(pending) = self.fields.get(PENDING) else {
            return Ok(Vec::new());
        };
        let Tag::List(entries) = pending else {
            return Err(bad());
        };
        let mut out = Vec::new();
        for entry in entries {
            let Tag::Compound(tag) = entry else {
                return Err(bad());
            };
            if !matches!(tag.get("id"),Some(Tag::String(id)) if *id=="minecraft:item_frame") {
                continue;
            }
            if !matches!(tag.get("item"),Some(Tag::String(item)) if *item=="minecraft:elytra") {
                continue;
            }
            let (Some(Tag::String(facing)), Some(Tag::IntArray(arr))) =
                (tag.get("facing"), tag.get("block"))
            else {
                return Err(bad());
            };
            let pos @ [x, y, z] = <[i32; 3]>::try_from(arr.as_slice()).map_err(|_| bad())?;
            if tag.len() != 4
                || self.pos != ChunkPos::new(x >> 4, z >> 4)
                || !(0..256).contains(&y)
                || out.iter().any(|(other, _)| *other == pos)
            {
                return Err(bad());
            }
            let face = match facing.to_string_lossy().as_ref() {
                "north" => 2,
                "south" => 3,
                "west" => 4,
                "east" => 5,
                _ => return Err(bad()),
            };
            out.push((pos, face));
        }
        Ok(out)
    }

    pub(crate) fn spike_crystal(
        &self,
        center: [i32; 2],
    ) -> io::Result<Option<crate::terrain::GeneratedCrystal>> {
        let malformed = || {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid End crystal spawn request",
            )
        };
        let Some(requests) = self.fields.get(PENDING) else {
            return Ok(None);
        };
        let Tag::List(entries) = requests else {
            return Err(malformed());
        };
        let mut found = None;
        for entry in entries {
            let Tag::Compound(request) = entry else {
                return Err(malformed());
            };
            if !matches!(request.get("id"), Some(Tag::String(id)) if *id=="minecraft:end_crystal") {
                continue;
            }
            let (Some(Tag::IntArray(pos)), Some(&Tag::Float(yaw_bits))) =
                (request.get("block"), request.get("yaw"))
            else {
                return Err(malformed());
            };
            let [x, y, z] = <[i32; 3]>::try_from(pos.as_slice()).map_err(|_| malformed())?;
            let crystal = crate::terrain::GeneratedCrystal {
                pos: [x, y, z],
                yaw_bits,
            };
            if found.is_some()
                || [x, z] != center
                || self.pos != ChunkPos::new(x >> 4, z >> 4)
                || !(77..=104).contains(&y)
                || (y - 77) % 3 != 0
                || !(0.0..360.).contains(&f32::from_bits(yaw_bits))
                || crystal.request_nbt() != *request
            {
                return Err(malformed());
            }
            found = Some(crystal);
        }
        Ok(found)
    }

    /// EndCityPiece.handleDataMarker creates the mob at the bottom center
    /// of each sentry marker. Frame and spike requests share this list.
    pub(crate) fn sentry_spawns(&self) -> io::Result<Vec<(&'static str, [f64; 3])>> {
        const ID: &str = "minecraft:shulker";
        let bad = || io::Error::new(io::ErrorKind::InvalidData, "invalid End city sentry marker");
        let Some(pending) = self.fields.get(PENDING) else {
            return Ok(Vec::new());
        };
        let Tag::List(entries) = pending else {
            return Err(bad());
        };
        let mut out = Vec::new();
        for entry in entries {
            let Tag::Compound(request) = entry else {
                return Err(bad());
            };
            if !matches!(request.get("id"), Some(Tag::String(id)) if *id == ID) {
                continue;
            }
            let Some(Tag::IntArray(pos)) = request.get("block") else {
                return Err(bad());
            };
            let [x, y, z] = <[i32; 3]>::try_from(pos.as_slice()).map_err(|_| bad())?;
            if !matches_legacy_spawn(request, &StructureSpawn { id: ID, block: [x, y, z] })
                || self.pos != ChunkPos::new(x >> 4, z >> 4)
                || !(0..256).contains(&y)
            {
                return Err(bad());
            }
            out.push((ID, [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5]));
        }
        Ok(out)
    }

    /// Mansion and ocean ruin template markers. Group size is rolled once
    /// when the loader prepares residents, never at individual player joins.
    pub(crate) fn template_resident_spawns(&self) -> io::Result<Vec<(&'static str, [f64; 3])>> {
        let bad = || {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid template resident marker",
            )
        };
        let Some(pending) = self.fields.get(PENDING) else {
            return Ok(Vec::new());
        };
        let Tag::List(requests) = pending else {
            return Err(bad());
        };
        let mut result = Vec::new();
        for entry in requests {
            let Tag::Compound(data) = entry else {
                return Err(bad());
            };
            let Some(Tag::String(name)) = data.get("id") else {
                continue;
            };
            // Caged outpost allays carry the original template position.
            // village_spawns handles their precise offsets and rotation.
            if *name == "minecraft:allay" && data.get("Pos").is_some() {
                continue;
            }
            let Some(id) = [
                "minecraft:vindicator",
                "minecraft:drowned",
                "minecraft:evoker",
                "minecraft:allay",
            ]
            .into_iter()
            .find(|s| *name == *s) else {
                continue;
            };
            let Some(Tag::IntArray(xyz)) = data.get("block") else {
                return Err(bad());
            };
            let block @ [x, y, z] = <[i32; 3]>::try_from(xyz.as_slice()).map_err(|_| bad())?;
            let entry = (id, [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5]);
            if self.pos != ChunkPos::new(x >> 4, z >> 4)
                || !(-64..320).contains(&y)
                || result.len() >= 128
                || result.contains(&entry)
                || !matches_legacy_spawn(data, &StructureSpawn { id, block })
            {
                return Err(bad());
            }
            result.push(entry);
        }
        Ok(result)
    }

    /// OceanMonumentPiece.spawnElder places each resident at the bottom
    /// center, with no structure rotation applied to the entity yaw.
    pub(crate) fn elder_spawns(&self) -> io::Result<Vec<(&'static str, [f64; 3])>> {
        const ID: &str = "minecraft:elder_guardian";
        let bad = || io::Error::new(io::ErrorKind::InvalidData, "invalid monument elder marker");
        let Some(pending) = self.fields.get(PENDING) else {
            return Ok(Vec::new());
        };
        let Tag::List(entities) = pending else {
            return Err(bad());
        };
        let mut result = Vec::new();
        for entity in entities {
            let Tag::Compound(data) = entity else {
                return Err(bad());
            };
            if !matches!(data.get("id"), Some(Tag::String(id)) if *id==ID) {
                continue;
            }
            let Some(Tag::IntArray(xyz)) = data.get("block") else {
                return Err(bad());
            };
            let block @ [x, y, z] = <[i32; 3]>::try_from(xyz.as_slice()).map_err(|_| bad())?;
            let entry = (ID, [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5]);
            if self.pos != ChunkPos::new(x >> 4, z >> 4)
                || !(-64..320).contains(&y)
                || result.len() >= 3
                || result.contains(&entry)
                || !matches_legacy_spawn(data, &StructureSpawn { id: ID, block })
            {
                return Err(bad());
            }
            result.push(entry);
        }
        Ok(result)
    }

    /// A hut fits in its start chunk. Its requests are ordered witch then
    /// cat, with either spawn possibly vetoed by a structure transformer.
    pub(crate) fn hut_spawns(&self) -> io::Result<Vec<(&'static str, [f64; 3])>> {
        let entries = match self.fields.get(PENDING) {
            None => return Ok(Vec::new()),
            Some(Tag::List(entries)) => entries,
            _ => return Err(invalid_hut()),
        };
        let mut pair = Vec::new();
        for entry in entries {
            let Tag::Compound(request) = entry else {
                return Err(invalid_hut());
            };
            let Some(Tag::String(id)) = request.get("id") else {
                return Err(invalid_hut());
            };
            // Hut requests store a block center. Village template entities
            // preserve their original fractional position and rotation.
            if HUT_MOBS.iter().any(|mob| *id == *mob) && request.get("Pos").is_none() {
                if pair.len() == HUT_MOBS.len() {
                    return Err(invalid_hut());
                }
                pair.push(request);
            }
        }
        if pair.is_empty() {
            return Ok(Vec::new());
        }
        let (block, _) = self.hut().ok_or_else(invalid_hut)?;
        let mut expected = HUT_MOBS.into_iter();
        pair.into_iter()
            .map(|request| {
                expected
                    .find_map(|id| {
                        let spawn = StructureSpawn { id, block };
                        matches_legacy_spawn(request, &spawn).then(|| (id, spawn.position()))
                    })
                    .ok_or_else(invalid_hut)
            })
            .collect()
    }

    pub(crate) fn village_spawns(&self) -> io::Result<Vec<&Compound>> {
        let Some(Tag::List(entries)) = self.fields.get(PENDING) else {
            return Ok(Vec::new());
        };
        let mut residents = Vec::new();
        for entry in entries {
            let Tag::Compound(fields) = entry else {
                return Err(invalid_hut());
            };
            // Igloo prisoners and equipment stands retain their original
            // StructureTemplate entity record without mob finalization.
            if fields.get("Pos").is_some()
                || fields.get("entity").is_some()
                    && matches!(fields.get("id"), Some(Tag::String(id)) if *id=="minecraft:villager" || *id=="minecraft:zombie_villager" || *id=="minecraft:armor_stand")
            {
                residents.push(fields);
            }
        }
        Ok(residents)
    }

    pub(crate) fn hut_contains(&self, point: [i32; 3]) -> bool {
        self.structure_start_boxes(HUT).is_some_and(|pieces| {
            pieces
                .iter()
                .any(|bounds| (0..3).all(|i| (bounds[i]..=bounds[i + 3]).contains(&point[i])))
        })
    }

    fn hut(&self) -> Option<([i32; 3], [i32; 6])> {
        if self.version != DATA_VERSION
            || self.min_section_y() != -4
            || !matches!(self.stage(), Some(ChunkStatus::Biomes | ChunkStatus::Full))
            || !matches!(self.fields.get("rustolia:terrain"), Some(Tag::String(s)) if crate::generation::overworld_has_huts(s))
        {
            return None;
        }
        let Tag::Compound(structures) = self.fields.get("structures")? else {
            return None;
        };
        let Tag::Compound(references) = structures.get("References")? else {
            return None;
        };
        let Tag::Compound(starts) = structures.get("starts")? else {
            return None;
        };
        let Tag::Compound(start) = starts.get(HUT)? else {
            return None;
        };
        if !matches!(references.get(HUT), Some(Tag::LongArray(ids)) if ids.as_slice() == [self.pos.packed()])
            || !matches!(start.get("id"), Some(Tag::String(id)) if *id == HUT)
            || start.get("ChunkX") != Some(&Tag::Int(self.pos.x))
            || start.get("ChunkZ") != Some(&Tag::Int(self.pos.z))
        {
            return None;
        }
        let Tag::List(children) = start.get("Children")? else {
            return None;
        };
        let [Tag::Compound(piece)] = children.as_slice() else {
            return None;
        };
        if !matches!(piece.get("id"), Some(Tag::String(id)) if *id == "minecraft:tesh")
            || piece.get("Witch") != Some(&Tag::Byte(1))
            || piece.get("Cat") != Some(&Tag::Byte(1))
        {
            return None;
        }
        // SwampHutPiece uses local (2,2,5). The serialized horizontal
        // orientations are south, west, north and east, respectively.
        let (dx, dz, width, depth) = match piece.get("O")? {
            Tag::Int(0) => (2, 5, 7, 9),
            Tag::Int(1) => (3, 2, 9, 7),
            Tag::Int(2) => (2, 3, 7, 9),
            Tag::Int(3) => (5, 2, 9, 7),
            _ => return None,
        };
        let &Tag::Int(y @ -64..=317) = piece.get("HPos")? else {
            return None;
        };
        let x = self.pos.x.checked_mul(16)?;
        let z = self.pos.z.checked_mul(16)?;
        let Tag::IntArray(bounds) = piece.get("BB")? else {
            return None;
        };
        if bounds.as_slice() != [x, y, z, x + width - 1, y + 6, z + depth - 1] {
            return None;
        }
        let block = [x + dx, y + 2, z + dz];
        self.block(block[0], block[1], block[2])?;
        Some((block, bounds.as_slice().try_into().ok()?))
    }

    /// Bastion templates carry the nested structure record, including
    /// the unmodified per-entity equipment and behavior flags.
    pub(crate) fn bastion_residents(&self) -> io::Result<Vec<&Compound>> {
        if self.fields.get(PENDING).is_none() {
            return Ok(vec![]);
        }
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid bastion resident");
        let mut residents = Vec::new();
        let local = !self
            .structure_references("minecraft:bastion_remnant")
            .is_empty();
        for raw in self.nether_requests().map_err(|_| invalid())? {
            let Tag::Compound(request) = raw else {
                return Err(invalid());
            };
            let Some(Tag::String(id)) = request.get("id") else {
                return Err(invalid());
            };
            if matches!(
                id.to_string_lossy().as_str(),
                "minecraft:piglin" | "minecraft:piglin_brute" | "minecraft:hoglin"
            ) {
                if !local
                    && !matches!(request.get("structure"), Some(Tag::String(name)) if *name == "minecraft:bastion_remnant")
                {
                    return Err(invalid());
                }
                if !matches!(request.get("entity"), Some(Tag::Compound(_))) {
                    return Err(invalid());
                }
                residents.push(request);
            }
        }
        Ok(residents)
    }

    /// Borrow only generated Nether requests. The bastions profile also
    /// covers other dimensions, so require a real bastion reference.
    pub(crate) fn bastion_spawns(&self) -> Result<&[Tag], ChunkError> {
        if self
            .structure_references("minecraft:bastion_remnant")
            .is_empty()
        {
            return Err(ChunkError::InvalidField(PENDING));
        }
        self.nether_requests()
    }

    fn nether_requests(&self) -> Result<&[Tag], ChunkError> {
        let invalid = ChunkError::InvalidField(PENDING);
        if self.version != DATA_VERSION
            || self.min_y != 0
            || !matches!(self.fields.get("rustolia:terrain"), Some(Tag::String(s)) if *s == "bastions" || *s == "monster_rooms")
        {
            return Err(invalid);
        }
        match self.fields.get(PENDING) {
            None => Ok(&[]),
            Some(Tag::List(requests)) => Ok(requests),
            _ => Err(invalid),
        }
    }

    /// Remove just the committed kind, retaining the order of other requests.
    pub(crate) fn consume_structure_spawns(&mut self, id: &str) {
        if let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut(PENDING) {
            entries.retain(|entry| {
                !matches!(entry, Tag::Compound(c) if matches!(c.get("id"), Some(Tag::String(s)) if *s == id))
            });
            if entries.is_empty() {
                Arc::make_mut(&mut self.fields).remove(PENDING);
            }
        }
    }
}
