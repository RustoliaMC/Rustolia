use super::{BlockState, ChunkData, DATA_VERSION};
use crate::furnace::{Furnace, FurnaceKind, Furnaces};
use crate::nbt::{Compound, Tag};
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::{borrow::Cow, io};
use std::sync::Arc;

fn missing() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "missing furnace entity")
}

/// Both machine writers replace the entire Items list and their timer fields.
/// Require Java's explicit Slot/count tags and every other field we rewrite.
/// Unrelated top-level data stays in the original compound.
pub(super) fn complete_record(root: &Compound, known: &Compound) -> bool {
    root.get("CustomName").is_none()
        && known
            .iter()
            .all(|(key, value)| root.get_utf16(key.as_utf16()) == Some(value))
}

// Java may omit an empty Items list. Copy admission still compares the
// original record against the full encoded inventory.
pub(super) fn machine_inventory(root: &Compound) -> Cow<'_, Compound> {
    if root.get("Items").is_some() {
        Cow::Borrowed(root)
    } else {
        let mut fields = root.clone();
        fields.insert("Items", Tag::List(Vec::new()));
        Cow::Owned(fields)
    }
}

impl ChunkData {
    pub(super) fn copied_machine(
        &self,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> Option<(&BlockState, &Compound)> {
        let (state, root) = self.copied_record(pos, registry)?;
        matches!(root.get("id"), Some(Tag::String(id)) if id == state.name())
            .then_some((state, root))
    }

    /// A copied block entity must have one unambiguous position even after
    /// Java's BlockEntity.getPosFromTag folds foreign X/Z into this chunk.
    /// Callers check the entity id and that the region entry is editable.
    pub(super) fn copied_record(
        &self,
        pos @ [x, y, z]: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> Option<(&BlockState, &Compound)> {
        if self.data_version() != DATA_VERSION
            || *self.status() != "minecraft:full"
            || !(-64..320).contains(&y)
        {
            return None;
        }
        let state = self.block(x, y, z)?;
        // BlockState.CODEC represents the exact default as a bare identifier.
        // A partial property compound is not such a default.
        if state.properties().is_none() && !matches!(state.clone().into_tag(), Tag::String(_)) {
            return None;
        }
        registry.chunk_metadata(state)?;
        let mut found = None;
        for tag in self.block_entities().ok()? {
            let Tag::Compound(root) = tag else {
                return None;
            };
            let (Tag::Int(bx), Tag::Int(by), Tag::Int(bz)) =
                (root.get("x")?, root.get("y")?, root.get("z")?)
            else {
                return None;
            };
            if [bx & 15, *by, bz & 15] != [x & 15, y, z & 15] {
                continue;
            }
            if [*bx, *by, *bz] != pos || found.is_some() {
                return None;
            }
            found = Some(root);
        }
        Some((state, found?))
    }

    /// A bottle or lit flag cannot affect any heightmap. A furnace light
    /// change does invalidate the saved lighting and its version markers.
    pub(crate) fn set_copied_machine_state(
        &mut self,
        [x, y, z]: [i32; 3],
        state: &BlockState,
    ) -> io::Result<BlockState> {
        let current = self.block(x, y, z).ok_or_else(missing)?;
        if current.name() != state.name()
            || (*state.name() != crate::brewing::STAND
                && FurnaceKind::from_block(&state.name().to_string_lossy()).is_none())
        {
            return Err(invalid("unexpected copied machine block change"));
        }
        let old = self
            .at_mut(x, y, z)
            .and_then(|section| section.replace_block(x, y, z, state))
            .map_err(io::Error::other)?;
        if old != *state {
            self.block_revision = self.block_revision.wrapping_add(1);
            if old.property("lit") != state.property("lit") {
                let fields = Arc::make_mut(&mut self.fields);
                fields.remove("isLightOn");
                fields.remove("starlight.light_version");
                for section in Arc::make_mut(&mut self.sections) {
                    section.invalidate_light();
                }
            }
        }
        Ok(old)
    }

    pub(crate) fn copied_furnace(
        &self,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
        tables: &Furnaces,
    ) -> Option<Furnace> {
        self.transfer_furnace(pos, registry, tables, false)
    }

    pub(crate) fn transfer_furnace(
        &self,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
        tables: &Furnaces,
        allow_label: bool,
    ) -> Option<Furnace> {
        let (state, root) = self.copied_machine(pos, registry)?;
        if !allow_label && root.get("CustomName").is_some() {
            return None;
        }
        if let Some(properties) = state.properties() {
            let pairs: Vec<_> = properties
                .iter()
                .map(|(key, value)| {
                    let Tag::String(value) = value else {
                        return None;
                    };
                    Some((key.to_string_lossy(), value.to_string_lossy()))
                })
                .collect::<Option<_>>()?;
            let pairs: Vec<_> = pairs
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_str()))
                .collect();
            registry.block_state_id(&state.name().to_string_lossy(), &pairs)?;
        }
        let fields = super::filled::inventory_fields(root).ok()?;
        let furnace = Furnace::from_nbt(&fields, registry).ok()?;
        let lit = if furnace.is_lit() { "true" } else { "false" };
        if *state.expanded_state(registry)?.property("lit")? != lit
            || !furnace.compatible_copy(tables)
        {
            return None;
        }
        let known = furnace.to_nbt(pos, registry).ok()?;
        complete_record(&fields, &known).then_some(furnace)
    }

    pub(crate) fn accepts_copied_furnace(
        &self,
        x: i32,
        y: i32,
        z: i32,
        registry: &RegistrySnapshot,
        tables: &Furnaces,
    ) -> bool {
        self.copied_furnace([x, y, z], registry, tables).is_some()
    }

    fn find_furnace(
        &self,
        x: i32,
        y: i32,
        z: i32,
        registry: &RegistrySnapshot,
    ) -> io::Result<(FurnaceKind, Option<(usize, Furnace)>)> {
        if self.data_version() != DATA_VERSION {
            return Err(invalid("unsupported furnace chunk version"));
        }
        let kind = self
            .block(x, y, z)
            .and_then(|block| FurnaceKind::from_block(&block.name().to_string_lossy()))
            .ok_or_else(|| invalid("missing furnace block"))?;
        let mut previous = None;
        for (index, tag) in self
            .block_entities()
            .map_err(|_| invalid("invalid furnace block entities"))?
            .iter()
            .enumerate()
        {
            let Tag::Compound(root) = tag else {
                return Err(invalid("invalid block entity"));
            };
            let (Some(&Tag::Int(bx)), Some(&Tag::Int(by)), Some(&Tag::Int(bz))) =
                (root.get("x"), root.get("y"), root.get("z"))
            else {
                return Err(invalid("invalid block entity position"));
            };
            if [bx, by, bz] == [x, y, z] {
                let value = Furnace::from_nbt(&machine_inventory(root), registry)?;
                if value.kind() != kind || previous.replace((index, value)).is_some() {
                    return Err(invalid("duplicate or conflicting furnace entity"));
                }
            }
        }
        Ok((kind, previous))
    }

    pub fn furnace(
        &self,
        x: i32,
        y: i32,
        z: i32,
        registry: &RegistrySnapshot,
    ) -> io::Result<Furnace> {
        Ok(self
            .find_furnace(x, y, z, registry)?
            .1
            .ok_or_else(missing)?
            .1)
    }

    /// Update only the block entity. The world owner applies the block's
    /// lit property separately to run its normal block and light updates.
    pub fn set_furnace(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        furnace: &Furnace,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let (kind, previous) = self.find_furnace(x, y, z, registry)?;
        if furnace.kind() != kind {
            return Err(invalid("furnace block and entity types differ"));
        }
        let value = furnace.to_nbt([x, y, z], registry)?;
        if self.fields.get("block_entities").is_none() {
            Arc::make_mut(&mut self.fields).insert("block_entities", Tag::List(Vec::new()));
        }
        let Some(Tag::List(entities)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        if let Some((index, _)) = previous {
            let Tag::Compound(root) = &mut entities[index] else {
                unreachable!()
            };
            for (key, tag) in value.iter() {
                root.insert(key.clone(), tag.clone());
            }
        } else {
            entities.push(Tag::Compound(value));
        }
        Ok(())
    }

    pub fn remove_furnace(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        registry: &RegistrySnapshot,
    ) -> io::Result<Furnace> {
        let (index, entity) = self
            .find_furnace(x, y, z, registry)?
            .1
            .ok_or_else(missing)?;
        let known = entity.to_nbt([x, y, z], registry)?;
        let Some(Tag::List(entities)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(root) = &entities[index] else {
            unreachable!()
        };
        if root
            .iter()
            .any(|(key, _)| known.get_utf16(key.as_utf16()).is_none())
        {
            return Err(invalid("removing furnace would lose custom block data"));
        }
        entities.remove(index);
        Ok(entity)
    }
}

impl BlockState {
    /// Expand a bare default before toggling lit so facing survives the
    /// transition. Explicit properties retain their original palette format.
    pub(crate) fn expanded_state(&self, registry: &RegistrySnapshot) -> Option<Self> {
        let mut state = self.clone();
        if self.properties().is_none() {
            let id = registry.default_block_state(&self.name().to_string_lossy())?;
            for (key, value) in registry.block_state(id)?.pairs() {
                state = state.with_property(key, value);
            }
        }
        Some(state)
    }
}
