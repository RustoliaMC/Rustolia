use super::{ChunkData, DATA_VERSION};
use crate::brewing::{Brewing, BrewingStand, STAND};
use crate::nbt::Tag;
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::io;
use std::sync::Arc;

fn missing() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "missing brewing stand entity")
}

impl ChunkData {
    pub(crate) fn copied_brewing_stand(
        &self,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
        tables: &Brewing,
    ) -> Option<BrewingStand> {
        self.transfer_brewing_stand(pos, registry, tables, false)
    }

    pub(crate) fn transfer_brewing_stand(
        &self,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
        tables: &Brewing,
        allow_label: bool,
    ) -> Option<BrewingStand> {
        let (_, root) = self.copied_machine(pos, registry)?;
        if !allow_label && root.get("CustomName").is_some() {
            return None;
        }
        let fields = super::filled::inventory_fields(root).ok()?;
        let stand = BrewingStand::from_nbt(&fields, registry).ok()?;
        if !stand.compatible_copy(tables) {
            return None;
        }
        // A slot edit can precede the next bottle flag update. Validate
        // the saved inventory itself, independent of that visual state.
        let known = stand.to_nbt(pos, registry).ok()?;
        super::furnace::complete_record(&fields, &known).then_some(stand)
    }

    pub(crate) fn accepts_copied_brewing_stand(
        &self,
        x: i32,
        y: i32,
        z: i32,
        registry: &RegistrySnapshot,
        tables: &Brewing,
    ) -> bool {
        self.copied_brewing_stand([x, y, z], registry, tables)
            .is_some()
    }

    fn find_stand(
        &self,
        x: i32,
        y: i32,
        z: i32,
        registry: &RegistrySnapshot,
    ) -> io::Result<Option<(usize, BrewingStand)>> {
        if self.data_version() != DATA_VERSION
            || self
                .block(x, y, z)
                .is_none_or(|state| *state.name() != STAND)
        {
            return Err(invalid(
                "missing brewing stand or unsupported chunk version",
            ));
        }
        let mut previous = None;
        for (index, tag) in self
            .block_entities()
            .map_err(io::Error::other)?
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
            if [x, y, z] == [bx, by, bz] {
                let entity =
                    BrewingStand::from_nbt(&super::furnace::machine_inventory(root), registry)?;
                if previous.replace((index, entity)).is_some() {
                    return Err(invalid("duplicate brewing stand entity"));
                }
            }
        }
        Ok(previous)
    }

    pub fn brewing_stand(
        &self,
        x: i32,
        y: i32,
        z: i32,
        registry: &RegistrySnapshot,
    ) -> io::Result<BrewingStand> {
        let (_, mut stand) = self.find_stand(x, y, z, registry)?.ok_or_else(missing)?;
        stand.normalize_java_timers();
        Ok(stand)
    }

    /// Bottle flags are world block changes and are published by the owner
    /// on its next stand tick. This method only updates block entity data.
    pub fn set_brewing_stand(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        stand: &BrewingStand,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let previous = self.find_stand(x, y, z, registry)?;
        let value = stand.to_nbt([x, y, z], registry)?;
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

    pub fn remove_brewing_stand(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        registry: &RegistrySnapshot,
    ) -> io::Result<BrewingStand> {
        let (index, stand) = self.find_stand(x, y, z, registry)?.ok_or_else(missing)?;
        let known = stand.to_nbt([x, y, z], registry)?;
        let Some(Tag::List(entities)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(root) = &entities[index] else {
            unreachable!()
        };
        if root
            .iter()
            .any(|(name, _)| known.get_utf16(name.as_utf16()).is_none())
        {
            return Err(invalid("removing brewing stand would lose custom data"));
        }
        entities.remove(index);
        Ok(stand)
    }
}
