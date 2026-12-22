//! Checked lookup shared by simple block entities. An enchanting table and
//! an ender chest store no inventory in the block itself.
use super::{ChunkData, DATA_VERSION};
use crate::nbt::{Compound, Tag};
use crate::protocol::invalid;
use std::io;
use std::sync::Arc;

const END_PORTAL: &str = "minecraft:end_portal";
const END_GATEWAY: &str = "minecraft:end_gateway";
const ENDER_CHEST: &str = "minecraft:ender_chest";
const TABLE: &str = "minecraft:enchanting_table";
const COMPARATOR: &str = "minecraft:comparator";

fn missing() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "missing block entity")
}

pub(crate) const PUBLIC_BUKKIT_VALUES: &str = "PublicBukkitValues";

pub(crate) fn tile_data(record: &Compound) -> io::Result<Compound> {
    match record.get(PUBLIC_BUKKIT_VALUES) {
        None => Ok(Compound::new()),
        Some(Tag::Compound(data)) => Ok(data.clone()),
        _ => Err(invalid("invalid PublicBukkitValues")),
    }
}

/// Java block entity types shared by several block names.
pub(crate) fn command_entity_type(state: &super::BlockState) -> String {
    let name = state.name().to_string_lossy();
    let kind = if let Some(kind) = super::Sign::entity_id(&name) {
        kind
    } else if super::Banner::dye(state).is_some() {
        "minecraft:banner"
    } else if super::skull(state) {
        "minecraft:skull"
    } else if super::WoodenShelf::named(&name) {
        "minecraft:shelf"
    } else if super::statue::named(&name) {
        "minecraft:copper_golem_statue"
    } else if let Some(grid) = super::StorageGrid::for_block(state, 3) {
        grid.entity_id()
    } else {
        match name.as_str() {
            "minecraft:spawner" => "minecraft:mob_spawner",
            "minecraft:moving_piston" => "minecraft:piston",
            "minecraft:chain_command_block" | "minecraft:repeating_command_block" => {
                "minecraft:command_block"
            }
            "minecraft:soul_campfire" => "minecraft:campfire",
            "minecraft:bee_nest" => "minecraft:beehive",
            "minecraft:suspicious_gravel" | "minecraft:suspicious_sand" => {
                "minecraft:brushable_block"
            }
            _ => return name,
        }
    };
    kind.into()
}

impl ChunkData {
    /// Replace the records gathered by a staged command edit. The caller
    /// publishes this snapshot with its corresponding block and revision.
    pub(crate) fn set_command_entities(&mut self, entries: Vec<Tag>) {
        Arc::make_mut(&mut self.fields).insert("block_entities", Tag::List(entries));
    }

    pub(crate) fn mark_command_entity_change(&mut self) {
        self.block_revision = self.block_revision.wrapping_add(1);
    }

    /// The template plan has already verified the block state against the
    /// registry. Never replace an inventory or orphaned saved record here.
    pub(crate) fn install_template_record(
        &mut self,
        pos: [i32; 3],
        mut data: Compound,
    ) -> io::Result<()> {
        let Some(Tag::String(id)) = data.get("id") else {
            return Err(invalid("missing template entity id"));
        };
        if self
            .find_block_entity_id(pos, &id.to_string_lossy())?
            .is_some()
        {
            return Err(invalid("duplicate template entity"));
        }
        for (name, value) in ["x", "y", "z"].into_iter().zip(pos) {
            data.insert(name, Tag::Int(value));
        }
        if self.fields.get("block_entities").is_none() {
            Arc::make_mut(&mut self.fields).insert("block_entities", Tag::List(Vec::new()));
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entries.push(Tag::Compound(data));
        Ok(())
    }

    /// Attach the captured occupants only after staging a new bee nest.
    /// The block entity itself uses the shared minecraft:beehive ID.
    pub(crate) fn install_nest(&mut self, nest: crate::terrain::GeneratedNest) -> io::Result<()> {
        if !(2..=3).contains(&nest.ticks_in_hive.len())
            || nest.ticks_in_hive.iter().any(|&n| !(0..599).contains(&n))
            || self
                .find_block_entity(nest.pos, "minecraft:bee_nest")?
                .is_some()
        {
            return Err(invalid("invalid or duplicate generated bee nest"));
        }
        if self.fields.get("block_entities").is_none() {
            Arc::make_mut(&mut self.fields).insert("block_entities", Tag::List(Vec::new()));
        }
        let Some(Tag::List(entities)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entities.push(Tag::Compound(nest.to_nbt()));
        Ok(())
    }

    pub(crate) fn comparator_output(&self, pos: [i32; 3]) -> io::Result<u8> {
        let Some((_, fields)) = self.find_block_entity(pos, COMPARATOR)? else {
            return Ok(0);
        };
        match fields.get("OutputSignal") {
            None => Ok(0),
            Some(&Tag::Int(signal @ 0..=15)) => Ok(signal as u8),
            _ => Err(invalid("invalid comparator signal")),
        }
    }

    /// Updating a comparator's analog output need not change POWERED.
    /// Keep unrelated block entity fields when only the signal changes.
    pub(crate) fn set_comparator_output(&mut self, pos: [i32; 3], value: u8) -> io::Result<()> {
        if value > 15 {
            return Err(invalid("invalid comparator signal"));
        }
        self.add_empty_entity(pos, COMPARATOR)?;
        let (index, _) = self
            .find_block_entity(pos, COMPARATOR)?
            .ok_or_else(missing)?;
        let Some(Tag::List(entities)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(fields) = &mut entities[index] else {
            unreachable!()
        };
        fields.insert("OutputSignal", Tag::Int(i32::from(value)));
        Ok(())
    }

    pub(crate) fn sensor_frequency(&self, pos: [i32; 3], name: &str) -> io::Result<u8> {
        let (_, fields) = self.find_block_entity(pos, name)?.ok_or_else(missing)?;
        match fields.get("last_vibration_frequency") {
            None => Ok(0),
            Some(&Tag::Int(value @ 0..=15)) => Ok(value as u8),
            _ => Err(invalid("invalid vibration frequency")),
        }
    }

    pub(crate) fn set_sensor(
        &mut self,
        pos: [i32; 3],
        name: &str,
        frequency: u8,
        listener: Tag,
    ) -> io::Result<()> {
        self.add_empty_entity(pos, name)?;
        let (index, _) = self.find_block_entity(pos, name)?.ok_or_else(missing)?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(fields) = &mut entries[index] else {
            unreachable!()
        };
        fields.insert("last_vibration_frequency", Tag::Int(frequency.into()));
        fields.insert("listener", listener);
        Ok(())
    }

    pub(crate) fn remove_sensor(&mut self, pos: [i32; 3], name: &str) -> io::Result<()> {
        let (index, _) = self.find_block_entity(pos, name)?.ok_or_else(missing)?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entries.remove(index);
        Ok(())
    }

    pub(crate) fn remove_comparator(&mut self, pos: [i32; 3]) -> io::Result<()> {
        self.remove_simple_entity(pos, COMPARATOR)
    }

    pub(super) fn find_block_entity(
        &self,
        [x, y, z]: [i32; 3],
        kind: &str,
    ) -> io::Result<Option<(usize, &Compound)>> {
        if self
            .block(x, y, z)
            .is_none_or(|state| *state.name() != kind)
        {
            return Err(invalid("unexpected block or data version"));
        }
        self.find_block_entity_id([x, y, z], kind)
    }

    /// The caller first checks the palette. Signs derive their entity ID
    /// from the block name, while simple containers use that name directly.
    pub(crate) fn find_block_entity_id(
        &self,
        [x, y, z]: [i32; 3],
        kind: &str,
    ) -> io::Result<Option<(usize, &Compound)>> {
        if self.data_version() != DATA_VERSION {
            return Err(invalid("unexpected block or data version"));
        }
        let mut found = None;
        for (index, tag) in self
            .block_entities()
            .map_err(io::Error::other)?
            .iter()
            .enumerate()
        {
            let Tag::Compound(fields) = tag else {
                return Err(invalid("invalid block entity"));
            };
            let (Some(&Tag::Int(bx)), Some(&Tag::Int(by)), Some(&Tag::Int(bz))) =
                (fields.get("x"), fields.get("y"), fields.get("z"))
            else {
                return Err(invalid("invalid block entity position"));
            };
            if [bx, by, bz] != [x, y, z] {
                continue;
            }
            if found.is_some()
                || !matches!(fields.get("id"),Some(Tag::String(name)) if *name==kind)
                || !matches!(fields.get("keepPacked"), None | Some(Tag::Byte(0)))
            {
                return Err(invalid("invalid, duplicate or packed block entity"));
            }
            found = Some((index, fields));
        }
        Ok(found)
    }

    pub(crate) fn tile_record(&self, pos: [i32; 3], kind: &str) -> io::Result<&Compound> {
        Ok(self.find_block_entity_id(pos, kind)?.ok_or_else(missing)?.1)
    }

    pub(crate) fn set_tile_data(
        &mut self,
        pos: [i32; 3],
        kind: &str,
        data: Compound,
    ) -> io::Result<bool> {
        let previous = self.tile_record(pos, kind)?;
        let current = tile_data(previous)?;
        if current == data {
            return Ok(false);
        }
        let mut replacement = previous.clone();
        if data.is_empty() {
            replacement.remove(PUBLIC_BUKKIT_VALUES);
        } else {
            replacement.insert(PUBLIC_BUKKIT_VALUES, Tag::Compound(data));
        }
        self.replace_tile_record(pos, kind, replacement)?;
        Ok(true)
    }

    pub(crate) fn replace_tile_record(
        &mut self,
        pos: [i32; 3],
        kind: &str,
        replacement: Compound,
    ) -> io::Result<()> {
        let (index, _) = self.find_block_entity_id(pos, kind)?.ok_or_else(missing)?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            return Err(missing());
        };
        entries[index] = Tag::Compound(replacement);
        Ok(())
    }

    pub fn enchanting_table(&self, x: i32, y: i32, z: i32) -> io::Result<&Compound> {
        Ok(self
            .find_block_entity([x, y, z], TABLE)?
            .ok_or_else(missing)?
            .1)
    }

    pub fn ender_chest(&self, x: i32, y: i32, z: i32) -> io::Result<&Compound> {
        Ok(self
            .find_block_entity([x, y, z], ENDER_CHEST)?
            .ok_or_else(missing)?
            .1)
    }

    pub(crate) fn accepts_copied_ender(
        &self,
        pos: [i32; 3],
        registry: &crate::registry::RegistrySnapshot,
    ) -> bool {
        let Some((state, root)) = self.copied_machine(pos, registry) else {
            return false;
        };
        // This block is only a viewer location. An inventory, lock or
        // deferred loot at this position is not a vanilla ender chest.
        *state.name() == ENDER_CHEST
            && root
                .iter()
                .all(|(key, value)| match key.to_string_lossy().as_str() {
                    "id" | "x" | "y" | "z" => true,
                    "components" => matches!(value, Tag::Compound(c) if c.is_empty()),
                    "keepPacked" => matches!(value, Tag::Byte(0)),
                    _ => false,
                })
    }

    pub(crate) fn has_end_exit(&self, pos: [i32; 3], gateway: bool) -> io::Result<bool> {
        let id = if gateway { END_GATEWAY } else { END_PORTAL };
        if self
            .block(pos[0], pos[1], pos[2])
            .is_none_or(|s| *s.name() != id)
        {
            return Ok(false);
        }
        self.find_block_entity(pos, id)?.ok_or_else(missing)?;
        Ok(true)
    }

    /// EndGatewayFeature.delayedExitSearch has no exit_portal or ExactTeleport yet.
    pub(crate) fn set_delayed_end_gateway(&mut self, pos: [i32; 3]) -> io::Result<bool> {
        if !self.add_empty_entity(pos, END_GATEWAY)? {
            return Ok(false);
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Some(Tag::Compound(stored)) = entries.last_mut() else {
            unreachable!()
        };
        stored.insert("Age", Tag::Long(0));
        Ok(true)
    }

    pub(crate) fn set_bell(&mut self, pos: [i32; 3]) -> io::Result<bool> {
        self.add_empty_entity(pos, "minecraft:bell")
    }

    pub(crate) fn remove_bell(&mut self, pos: [i32; 3]) -> io::Result<()> {
        if self.find_block_entity(pos, "minecraft:bell")?.is_some() {
            self.remove_simple_entity(pos, "minecraft:bell")?;
        }
        Ok(())
    }

    pub(crate) fn set_end_portal(&mut self, pos: [i32; 3]) -> io::Result<bool> {
        self.add_empty_entity(pos, END_PORTAL)
    }

    pub(crate) fn remove_end_portal(&mut self, pos: [i32; 3]) -> io::Result<()> {
        self.remove_simple_entity(pos, END_PORTAL)
    }

    pub fn set_ender_chest(&mut self, x: i32, y: i32, z: i32) -> io::Result<bool> {
        self.add_empty_entity([x, y, z], ENDER_CHEST)
    }

    pub fn remove_ender_chest(&mut self, x: i32, y: i32, z: i32) -> io::Result<()> {
        self.remove_simple_entity([x, y, z], ENDER_CHEST)
    }

    /// Add an unnamed table only if the matching block has no entity.
    /// Existing data, including a CustomName and plugin fields, stays intact.
    pub fn set_enchanting_table(&mut self, x: i32, y: i32, z: i32) -> io::Result<bool> {
        self.add_empty_entity([x, y, z], TABLE)
    }

    pub(super) fn add_empty_entity(&mut self, [x, y, z]: [i32; 3], kind: &str) -> io::Result<bool> {
        if self.block(x, y, z).is_none_or(|s| *s.name() != kind) {
            return Err(invalid("unexpected block"));
        }
        self.add_empty_entity_id([x, y, z], kind)
    }

    pub(super) fn add_empty_entity_id(
        &mut self,
        [x, y, z]: [i32; 3],
        kind: &str,
    ) -> io::Result<bool> {
        if self.find_block_entity_id([x, y, z], kind)?.is_some() {
            return Ok(false);
        }
        if self.fields.get("block_entities").is_none() {
            Arc::make_mut(&mut self.fields).insert("block_entities", Tag::List(vec![]));
        }
        let Some(Tag::List(entities)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entities.push(Tag::Compound(
            [
                ("components", Tag::Compound(Compound::new())),
                ("id", Tag::String(kind.into())),
                ("x", Tag::Int(x)),
                ("y", Tag::Int(y)),
                ("z", Tag::Int(z)),
                ("keepPacked", Tag::Byte(0)),
            ]
            .into_iter()
            .collect(),
        ));
        Ok(true)
    }

    /// A normal drop cannot carry arbitrary block entity data. Protect any
    /// customized table against replacement until the drop supports it.
    pub fn remove_enchanting_table(&mut self, x: i32, y: i32, z: i32) -> io::Result<()> {
        self.remove_simple_entity([x, y, z], TABLE)
    }

    fn remove_simple_entity(&mut self, pos: [i32; 3], kind: &str) -> io::Result<()> {
        let [x, y, z] = pos;
        if self.block(x, y, z).is_none_or(|s| *s.name() != kind) {
            return Err(invalid("unexpected block"));
        }
        self.remove_simple_entity_id(pos, kind)
    }

    pub(super) fn remove_simple_entity_id(&mut self, pos: [i32; 3], kind: &str) -> io::Result<()> {
        let (index, fields) = self.find_block_entity_id(pos, kind)?.ok_or_else(missing)?;
        if fields
            .iter()
            .any(|(name, value)| match name.to_string_lossy().as_str() {
                "id" | "x" | "y" | "z" | "keepPacked" => false,
                "components" => !matches!(value,Tag::Compound(values) if values.is_empty()),
                "OutputSignal" if kind == COMPARATOR => !matches!(value, Tag::Int(0..=15)),
                _ => true,
            })
        {
            return Err(invalid("removing the block would discard custom data"));
        }
        let Some(Tag::List(entities)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entities.remove(index);
        Ok(())
    }
}

#[test]
fn comparator_output_preserves_extra_data_and_rejects_invalid_strengths() {
    use crate::redstone::placement;
    use crate::region::ChunkPos;
    let pos = [-2, 64, 1];
    let mut chunk =
        ChunkData::new_flat(ChunkPos::new(-1, 0), 4, 1, &[], "minecraft:plains").unwrap();
    assert!(chunk.set_comparator_output(pos, 4).is_err());
    chunk
        .set_block(-2, 64, 1, placement::comparator(0.))
        .unwrap();
    assert_eq!(chunk.comparator_output(pos).unwrap(), 0);
    chunk.set_comparator_output(pos, 7).unwrap();
    assert!(chunk.set_comparator_output(pos, 16).is_err());
    assert_eq!(chunk.comparator_output(pos).unwrap(), 7);
    let Some(Tag::List(entries)) = Arc::make_mut(&mut chunk.fields).get_mut("block_entities")
    else {
        unreachable!()
    };
    let Tag::Compound(fields) = &mut entries[0] else {
        unreachable!()
    };
    fields.insert("extra", Tag::Long(42));
    chunk.set_comparator_output(pos, 12).unwrap();
    assert!(chunk.remove_comparator(pos).is_err());
    let (_, fields) = chunk.find_block_entity(pos, COMPARATOR).unwrap().unwrap();
    assert_eq!(fields.get("extra"), Some(&Tag::Long(42)));
    assert_eq!(fields.get("OutputSignal"), Some(&Tag::Int(12)));
}
