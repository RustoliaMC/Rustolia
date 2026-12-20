//! PistonMovingBlockEntity stores the previous tick's progress. Its custom
//! update tag contains no block entity coordinates, components or plugin data.
use super::{BlockState, ChunkData, Compound, Tag};
use crate::chunk_wire::ChunkIds;
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::{collections::BTreeMap, io};
use std::sync::Arc;

type Pos = [i32; 3];
const ID: &str = "minecraft:piston";
const MOVING: &str = "minecraft:moving_piston";

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MovingPiston {
    pub state: BlockState,
    pub facing: usize,
    pub progress: f32,
    pub extending: bool,
    pub source: bool,
}

fn malformed() -> io::Error {
    invalid("unsupported moving piston data")
}

fn position(fields: &Compound) -> Option<Pos> {
    match (fields.get("x"), fields.get("y"), fields.get("z")) {
        (Some(&Tag::Int(x)), Some(&Tag::Int(y)), Some(&Tag::Int(z))) => Some([x, y, z]),
        _ => None,
    }
}

impl MovingPiston {
    fn parse(fields: &Compound) -> io::Result<Self> {
        for (key, value) in fields.iter() {
            match key.to_string_lossy().as_str() {
                "x" | "y" | "z" | "id" | "blockState" | "facing" | "progress" | "extending"
                | "source" => {}
                "components" if matches!(value,Tag::Compound(c) if c.is_empty()) => {}
                "keepPacked" if *value == Tag::Byte(0) => {}
                _ => return Err(malformed()),
            }
        }
        let state = match fields.get("blockState") {
            Some(Tag::String(name)) => BlockState::new(name.clone()),
            Some(Tag::Compound(state))
                if state.len() == 2
                    && state.get("id").is_some()
                    && state.get("properties").is_some() =>
            {
                BlockState::from_nbt(state.clone()).map_err(|_| malformed())?
            }
            _ => return Err(malformed()),
        };
        let Some(&Tag::Byte(facing @ 0..=5)) = fields.get("facing") else {
            return Err(malformed());
        };
        let Some(&Tag::Float(progress)) = fields.get("progress") else {
            return Err(malformed());
        };
        let flag = |key| match fields.get(key) {
            Some(Tag::Byte(1)) => Ok(true),
            Some(Tag::Byte(0)) => Ok(false),
            _ => Err(malformed()),
        };
        let moving = Self {
            state,
            facing: facing as usize,
            progress: f32::from_bits(progress),
            extending: flag("extending")?,
            source: flag("source")?,
        };
        if !moving.valid() {
            return Err(malformed());
        }
        Ok(moving)
    }

    fn valid(&self) -> bool {
        let name = self.state.name();
        self.facing < 6
            && matches!(self.progress, 0. | 0.5 | 1.)
            && *name != MOVING
            && match (self.source, self.extending) {
                (true, true) => *name == "minecraft:piston_head",
                (true, false) => *name == ID || *name == "minecraft:sticky_piston",
                (false, _) => *name != "minecraft:piston_head",
            }
    }

    fn check(&self, block: &BlockState, registry: &RegistrySnapshot) -> io::Result<u32> {
        let shell = registry
            .block_id(block)
            .and_then(|id| registry.block_state(id))
            .ok_or_else(malformed)?;
        let state = registry.block_id(&self.state).ok_or_else(malformed)?;
        let meta = registry.block_metadata(state).ok_or_else(malformed)?;
        if !self.valid()
            || shell.name != MOVING
            || crate::redstone::direction(shell) != self.facing
            || meta.has_block_entity
            || meta.is_air
        {
            return Err(malformed());
        }
        if self.source
            && registry
                .block_state(state)
                .is_none_or(|s| crate::redstone::direction(s) != self.facing)
        {
            return Err(malformed());
        }
        Ok(state)
    }

    fn custom(&self, state: Tag) -> Compound {
        // Descending slots of the five fields saved into Paper's CompoundTag.
        [
            ("facing", Tag::Byte(self.facing as i8)),
            ("blockState", state),
            ("progress", Tag::Float(self.progress.to_bits())),
            ("extending", Tag::Byte(self.extending as i8)),
            ("source", Tag::Byte(self.source as i8)),
        ]
        .into_iter()
        .collect()
    }

    pub(crate) fn network(
        block: &BlockState,
        fields: &Compound,
        ids: &impl ChunkIds,
    ) -> Option<Tag> {
        if *block.name() != MOVING {
            return None;
        }
        let moving = Self::parse(fields).ok()?;
        ids.block_id(&moving.state)?;
        if ids.is_air(&moving.state) {
            return None;
        }
        Some(Tag::Compound(
            moving.custom(moving.state.clone().into_tag()),
        ))
    }
}

impl ChunkData {
    fn piston_record(
        &self,
        pos: Pos,
        registry: &RegistrySnapshot,
    ) -> io::Result<Option<(usize, MovingPiston)>> {
        let [x, y, z] = pos;
        let block = self
            .block(x, y, z)
            .filter(|block| *block.name() == MOVING)
            .ok_or_else(malformed)?;
        let Some((index, fields)) = self.find_block_entity_id(pos, ID)? else {
            return Ok(None);
        };
        let piston = MovingPiston::parse(fields)?;
        piston.check(block, registry)?;
        Ok(Some((index, piston)))
    }

    pub(crate) fn moving_piston(
        &self,
        pos: Pos,
        registry: &RegistrySnapshot,
    ) -> io::Result<MovingPiston> {
        self.piston_record(pos, registry)?
            .map(|(_, piston)| piston)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "missing moving piston"))
    }

    /// Activation visits the list once. Never schedule an ambiguous or
    /// unsupported record, including duplicate block entities at one position.
    pub(crate) fn moving_pistons(&self, registry: &RegistrySnapshot) -> Vec<(Pos, MovingPiston)> {
        if self.data_version() != super::DATA_VERSION {
            return Vec::new();
        }
        let mut found = BTreeMap::new();
        for entry in self.block_entities().unwrap_or_default() {
            let Tag::Compound(fields) = entry else {
                continue;
            };
            let Some(pos @ [x, y, z]) = position(fields) else {
                continue;
            };
            let Some(block) = self.block(x, y, z).filter(|b| *b.name() == MOVING) else {
                continue;
            };
            let value = found.entry(pos);
            match value {
                std::collections::btree_map::Entry::Occupied(mut duplicate) => {
                    duplicate.insert(None);
                }
                std::collections::btree_map::Entry::Vacant(slot) => {
                    let piston = matches!(fields.get("id"),Some(Tag::String(id)) if *id==ID)
                        .then(|| MovingPiston::parse(fields).ok())
                        .flatten()
                        .filter(|p| p.check(block, registry).is_ok());
                    slot.insert(piston);
                }
            }
        }
        found
            .into_iter()
            .filter_map(|(pos, p)| Some((pos, p?)))
            .collect()
    }

    pub(crate) fn set_moving_piston(
        &mut self,
        pos: Pos,
        piston: &MovingPiston,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let [x, y, z] = pos;
        let index = self.piston_record(pos, registry)?.map(|(index, _)| index);
        let id = piston.check(self.block(x, y, z).ok_or_else(malformed)?, registry)?;
        let state = registry.block_state(id).ok_or_else(malformed)?;
        // BlockState.CODEC saves a bare id for the default variant.
        let mut moved = BlockState::new(state.name.as_str());
        if registry.default_block_state(&state.name) != Some(id) {
            for (key, value) in state.pairs() {
                moved = moved.with_property(key, value);
            }
        }
        let mut fields = piston.custom(moved.into_tag());
        fields.insert("components", Tag::Compound(Compound::new()));
        fields.insert("id", Tag::String(ID.into()));
        fields.insert("x", Tag::Int(x));
        fields.insert("y", Tag::Int(y));
        fields.insert("z", Tag::Int(z));
        fields.insert("keepPacked", Tag::Byte(0));
        if self.fields.get("block_entities").is_none() {
            Arc::make_mut(&mut self.fields).insert("block_entities", Tag::List(Vec::new()));
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            return Err(malformed());
        };
        if let Some(i) = index {
            entries[i] = Tag::Compound(fields);
        } else {
            entries.push(Tag::Compound(fields));
        }
        Ok(())
    }

    pub(crate) fn remove_moving_piston(
        &mut self,
        pos: Pos,
        registry: &RegistrySnapshot,
    ) -> io::Result<MovingPiston> {
        let (index, piston) = self.piston_record(pos, registry)?.ok_or_else(malformed)?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            return Err(malformed());
        };
        entries.remove(index);
        Ok(piston)
    }
}
