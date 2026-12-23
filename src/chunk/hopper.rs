//! HopperBlockEntity persists five ContainerHelper slots and a signed
//! TransferCooldown. Facing and enabled belong to the world block state.
use super::{ChunkData, chest};
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::io;
use std::sync::Arc;

pub const HOPPER: &str = "minecraft:hopper";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hopper {
    pub slots: [Option<Item>; 5],
    pub cooldown: i32,
}

impl Default for Hopper {
    fn default() -> Self {
        Self {
            slots: Default::default(),
            cooldown: -1,
        }
    }
}

impl Hopper {
    pub(super) fn read_cooldown(root: &Compound) -> io::Result<i32> {
        if !matches!(root.get("id"), Some(Tag::String(id)) if *id == HOPPER)
            || !matches!(
                root.get(super::PUBLIC_BUKKIT_VALUES),
                None | Some(Tag::Compound(_))
            )
            || ["x", "y", "z"]
                .iter()
                .any(|key| root.get(key).is_some_and(|tag| !matches!(tag, Tag::Int(_))))
        {
            return Err(invalid("unsupported hopper block entity"));
        }
        match root.get("TransferCooldown") {
            None => Ok(-1),
            Some(&Tag::Int(value)) => Ok(value),
            _ => Err(invalid("invalid hopper cooldown")),
        }
    }

    pub fn from_nbt(root: &Compound, registry: &RegistrySnapshot) -> io::Result<Self> {
        let cooldown = Self::read_cooldown(root)?;
        chest::validate_access(root)?;
        if !chest::loot_was_filled(root)
            && (root.get("LootTable").is_some() || root.get("LootTableSeed").is_some())
        {
            return Err(invalid("unresolved hopper loot"));
        }
        let slots = match root.get("Items") {
            // ContainerHelper.loadAllItems uses listOrEmpty.
            None => Default::default(),
            Some(Tag::List(items)) if items.is_empty() => Default::default(),
            _ => chest::contents(root, 5, registry)?
                .try_into()
                .map_err(|_| invalid("invalid hopper inventory size"))?,
        };
        Ok(Self { slots, cooldown })
    }

    pub fn to_nbt(&self, [x, y, z]: [i32; 3], registry: &RegistrySnapshot) -> io::Result<Compound> {
        let mut items = Vec::new();
        for (slot, contents) in self.slots.iter().enumerate() {
            if let Some(item) = contents {
                chest::validate(item, registry)?;
                if item.map_post_processing().is_some() {
                    return Err(invalid("transient map preview in hopper inventory"));
                }
                items.push(item.compound(Some(slot)));
            }
        }
        Ok([
            ("id", Tag::String(HOPPER.into())),
            ("x", Tag::Int(x)),
            ("y", Tag::Int(y)),
            ("z", Tag::Int(z)),
            ("components", Tag::Compound(Compound::new())),
            ("keepPacked", Tag::Byte(0)),
            ("Items", Tag::List(items)),
            ("TransferCooldown", Tag::Int(self.cooldown)),
        ]
        .into_iter()
        .collect())
    }
}

fn missing() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "missing hopper block entity")
}

impl ChunkData {
    // Keep debits at column level so replacing or breaking the hopper
    // before the next ground checkpoint cannot erase the receipt.
    pub(crate) fn pickup_debits(&self, epoch: i64) -> &[i64] {
        match self.fields.get("rustolia:hopper_debits") {
            Some(Tag::LongArray(values)) if values.first() == Some(&epoch) => &values[1..],
            _ => &[],
        }
    }

    pub(crate) fn record_pickups(&mut self, epoch: i64, debits: &[([u8; 16], u8)]) {
        if debits.is_empty() {
            return;
        }
        let fields = Arc::make_mut(&mut self.fields);
        if !matches!(fields.get("rustolia:hopper_debits"), Some(Tag::LongArray(values)) if values.first() == Some(&epoch))
        {
            fields.insert("rustolia:hopper_debits", Tag::LongArray(vec![epoch]));
        }
        let Some(Tag::LongArray(values)) = fields.get_mut("rustolia:hopper_debits") else {
            unreachable!()
        };
        for &(uuid, count) in debits {
            let id = i128::from_be_bytes(uuid);
            values.extend([(id >> 64) as i64, id as i64, i64::from(count)]);
        }
    }

    /// Edited copies retain the current cooldown and never activate an
    /// automatic transfer. Require the pinned writer's complete record
    /// before permitting the menu to replace its slots.
    pub(crate) fn accepts_copied_hopper(&self, pos: [i32; 3], registry: &RegistrySnapshot) -> bool {
        let Some((_, root)) = self.copied_machine(pos, registry) else {
            return false;
        };
        Hopper::from_nbt(root, registry)
            .and_then(|hopper| hopper.to_nbt(pos, registry))
            .is_ok_and(|known| {
                root.len() == known.len() && super::furnace::complete_record(root, &known)
            })
    }

    fn find_hopper(
        &self,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> io::Result<Option<(usize, Hopper)>> {
        self.find_block_entity(pos, HOPPER)?
            .map(|(index, root)| {
                let fields = super::filled::inventory_fields(root)?;
                Ok((index, Hopper::from_nbt(&fields, registry)?))
            })
            .transpose()
    }

    pub fn hopper(
        &self,
        x: i32,
        y: i32,
        z: i32,
        registry: &RegistrySnapshot,
    ) -> io::Result<Hopper> {
        Ok(self
            .find_hopper([x, y, z], registry)?
            .ok_or_else(missing)?
            .1)
    }

    pub fn set_hopper(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        hopper: &Hopper,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        self.write_hopper([x, y, z], hopper, registry, false)
    }

    pub(crate) fn update_hopper(
        &mut self,
        pos: [i32; 3],
        hopper: &Hopper,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        self.write_hopper(pos, hopper, registry, true)
    }

    fn write_hopper(
        &mut self,
        pos: [i32; 3],
        hopper: &Hopper,
        registry: &RegistrySnapshot,
        preserve_name: bool,
    ) -> io::Result<()> {
        // Validate both sides before modifying even the block entity list.
        let previous = self.find_hopper(pos, registry)?;
        let mut next = hopper.to_nbt(pos, registry)?;
        if self.fields.get("block_entities").is_none() {
            Arc::make_mut(&mut self.fields).insert("block_entities", Tag::List(Vec::new()));
        }
        let Some(Tag::List(entities)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        if let Some((index, _)) = previous {
            let Tag::Compound(fields) = &mut entities[index] else {
                unreachable!()
            };
            if !preserve_name && Self::custom_hopper_data(fields) {
                return Err(invalid("cannot replace a customized hopper"));
            }
            fields.insert("Items", next.remove("Items").unwrap());
            fields.insert("TransferCooldown", Tag::Int(hopper.cooldown));
        } else {
            entities.push(Tag::Compound(next));
        }
        Ok(())
    }

    fn custom_hopper_data(fields: &Compound) -> bool {
        fields.iter().any(|(key, _)| {
            !matches!(
                key.to_string_lossy().as_str(),
                "Items"
                    | "id"
                    | "x"
                    | "y"
                    | "z"
                    | "keepPacked"
                    | "components"
                    | "TransferCooldown"
                    | "Paper.LootableData"
                    | "LootTable"
                    | "LootTableSeed"
                    | super::PUBLIC_BUKKIT_VALUES
            )
        }) || matches!(fields.get("components"), Some(Tag::Compound(values)) if !values.is_empty())
    }

    pub fn remove_hopper(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        registry: &RegistrySnapshot,
    ) -> io::Result<Hopper> {
        let (index, hopper) = self.find_hopper([x, y, z], registry)?.ok_or_else(missing)?;
        let Some(Tag::List(entities)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        if matches!(&entities[index],Tag::Compound(fields) if Self::custom_hopper_data(fields) || fields.get(super::PUBLIC_BUKKIT_VALUES).is_some())
        {
            return Err(invalid("removing hopper would lose custom data"));
        }
        entities.remove(index);
        Ok(hopper)
    }

    /// The owner already validated the inventory in this snapshot. Only
    /// change the timer, leaving every item and slot component in place.
    pub(crate) fn set_hopper_cooldown(&mut self, pos: [i32; 3], cooldown: i32) -> io::Result<()> {
        let (index, root) = self.find_block_entity(pos, HOPPER)?.ok_or_else(missing)?;
        if Hopper::read_cooldown(super::filled::inventory_fields(root)?.as_ref())? == cooldown {
            return Ok(());
        }
        let Some(Tag::List(entities)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(root) = &mut entities[index] else {
            unreachable!()
        };
        if let Some(Tag::Int(timer)) = root.get_mut("TransferCooldown") {
            *timer = cooldown;
        } else {
            root.insert("TransferCooldown", Tag::Int(cooldown));
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires a current vanilla registry snapshot"]
fn hopper_persists_typed_slots_and_rejects_lossy_edits() -> io::Result<()> {
    use crate::chunk::BlockState;
    use crate::region::ChunkPos;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let pos @ [x, y, z] = [-3, 64, 7];
    let mut chunk = crate::storage::flat_chunk(ChunkPos::new(-1, 0));
    assert!(
        chunk
            .set_hopper(x, y, z, &Hopper::default(), &registry)
            .is_err()
    );
    chunk
        .set_block(
            x,
            y,
            z,
            BlockState::new(HOPPER)
                .with_property("facing", "east")
                .with_property("enabled", "true"),
        )
        .unwrap();
    assert_eq!(
        chunk.hopper(x, y, z, &registry).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    let mut hopper = Hopper::default();
    let mut tool = Item::new("iron_pickaxe", 1)?;
    tool.set_damage(19)?;
    hopper.slots[0] = Some(Item::new("stone", 64)?);
    hopper.slots[4] = Some(tool);
    chunk.set_hopper(x, y, z, &hopper, &registry)?;
    let mut chunk = ChunkData::from_nbt(chunk.into_nbt()).unwrap();
    assert_eq!(chunk.hopper(x, y, z, &registry)?, hopper);
    let mut root = hopper.to_nbt(pos, &registry)?;
    root.remove("TransferCooldown");
    assert_eq!(Hopper::from_nbt(&root, &registry)?, hopper);
    chunk.set_hopper_cooldown(pos, 7)?;
    hopper.cooldown = 7;
    assert_eq!(chunk.hopper(x, y, z, &registry)?, hopper);
    let mut oversized = hopper.clone();
    oversized.slots[4].as_mut().unwrap().count = 2;
    assert!(chunk.set_hopper(x, y, z, &oversized, &registry).is_err());
    assert_eq!(chunk.remove_hopper(x, y, z, &registry)?, hopper);
    let duplicate = hopper.slots[0].as_ref().unwrap().compound(Some(0));
    for (key, tag) in [
        ("Items", Tag::List(vec![duplicate.clone(), duplicate])),
        ("CustomName", Tag::String("stored".into())),
        (
            "LootTable",
            Tag::String("minecraft:chests/simple_dungeon".into()),
        ),
        ("lock", Tag::Compound(Compound::new())),
        ("keepPacked", Tag::Byte(1)),
        ("TransferCooldown", Tag::String("not a number".into())),
        ("plugin", Tag::Int(4)),
    ] {
        let mut bad = root.clone();
        bad.insert(key, tag);
        let entities = Tag::List(vec![Tag::Compound(bad)]);
        Arc::make_mut(&mut chunk.fields).insert("block_entities", entities.clone());
        assert!(
            chunk.set_hopper(x, y, z, &hopper, &registry).is_err(),
            "{key}"
        );
        assert!(chunk.remove_hopper(x, y, z, &registry).is_err(), "{key}");
        assert_eq!(chunk.fields.get("block_entities"), Some(&entities));
    }
    Ok(())
}
