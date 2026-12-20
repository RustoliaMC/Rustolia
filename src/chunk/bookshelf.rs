//! ChiseledBookShelfBlockEntity. Slots are ordered left to right from the
//! front of the block, with the upper row first.
use super::{BlockState, ChunkData, chest};
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::io;
use std::sync::Arc;

#[cfg(test)]
mod comparison;

pub const SHELF: &str = "minecraft:chiseled_bookshelf";

// Pinned minecraft:bookshelf_books. Membership is checked against UPDATE_TAGS
// in the snapshot test, keeping packet parsing out of hopper slot checks.
const BOOKS: [&str; 5] = [
    "minecraft:book",
    "minecraft:written_book",
    "minecraft:enchanted_book",
    "minecraft:writable_book",
    "minecraft:knowledge_book",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shelf {
    pub slots: [Option<Item>; 6],
    pub last: i32,
}

impl Default for Shelf {
    fn default() -> Self {
        Self {
            slots: Default::default(),
            last: -1,
        }
    }
}

impl Shelf {
    pub const OCCUPIED: [&'static str; 6] = [
        "slot_0_occupied",
        "slot_1_occupied",
        "slot_2_occupied",
        "slot_3_occupied",
        "slot_4_occupied",
        "slot_5_occupied",
    ];

    /// SelectableSlotContainer.getSection works in float pixel coordinates.
    /// Perform the face reflection in double before converting to Vec2.
    pub fn hit_slot(facing: &str, face: usize, [x, y, z]: [f64; 3]) -> Option<usize> {
        fn section(value: f32, count: usize) -> usize {
            let pixel = value * 16.0;
            let width = 16.0 / count as f32;
            ((pixel / width).floor() as usize).min(count - 1)
        }
        let horizontal = match (facing, face) {
            ("north", 2) => 1.0 - x,
            ("south", 3) => x,
            ("west", 4) => z,
            ("east", 5) => 1.0 - z,
            _ => return None,
        };
        if !horizontal.is_finite() || !y.is_finite() {
            return None;
        }
        Some(section(horizontal as f32, 3) + 3 * section(1.0 - y as f32, 2))
    }

    pub fn state(&self, facing: &str) -> BlockState {
        let mut state = BlockState::new(SHELF).with_property("facing", facing);
        for (key, item) in Self::OCCUPIED.into_iter().zip(&self.slots) {
            state = state.with_property(key, if item.is_some() { "true" } else { "false" });
        }
        state
    }

    pub fn comparator_output(&self) -> u8 {
        match self.last {
            0..=5 => self.last as u8 + 1,
            _ => 0,
        }
    }

    /// acceptsItemType tests the source stack before it is split.
    pub fn accepts(item: &Item, registry: &RegistrySnapshot) -> bool {
        BOOKS.contains(&item.id.as_str())
            && registry
                .id("minecraft:item", &item.id)
                .and_then(|id| registry.item_metadata(id))
                .is_some_and(|m| m.enabled)
    }

    pub fn can_place(&self, slot: usize, item: &Item, registry: &RegistrySnapshot) -> bool {
        matches!(self.slots.get(slot), Some(None)) && Self::accepts(item, registry)
    }

    /// Like the entity's setItem/removeItem, report whether updateState
    /// runs. Re-setting the same book counts, clearing an empty slot does not.
    pub fn set_item(
        &mut self,
        slot: usize,
        item: Option<Item>,
        registry: &RegistrySnapshot,
    ) -> io::Result<bool> {
        let current = self
            .slots
            .get_mut(slot)
            .ok_or_else(|| invalid("invalid bookshelf slot"))?;
        if let Some(book) = &item {
            if !Self::accepts(book, registry) {
                return Ok(false);
            }
            validate_book(book)?;
            chest::validate(book, registry)?;
        } else if current.is_none() {
            return Ok(false);
        }
        *current = item;
        self.last = slot as i32;
        Ok(true)
    }

    pub fn from_nbt(root: &Compound, registry: &RegistrySnapshot) -> io::Result<Self> {
        if !matches!(root.get("id"), Some(Tag::String(id)) if *id == SHELF)
            || root.iter().any(|(key, value)| {
                if *key == "components" {
                    !matches!(value, Tag::Compound(c) if c.is_empty())
                } else if *key == "keepPacked" {
                    !matches!(value, Tag::Byte(0))
                } else if *key == "x" || *key == "y" || *key == "z" {
                    !matches!(value, Tag::Int(_))
                } else {
                    !(*key == "id" || *key == "Items" || *key == "last_interacted_slot")
                }
            })
        {
            return Err(invalid("unsupported bookshelf block entity"));
        }
        let last = match root.get("last_interacted_slot") {
            None => -1,
            Some(&Tag::Int(n @ -1..=5)) => n,
            _ => return Err(invalid("invalid last bookshelf slot")),
        };
        let slots: [Option<Item>; 6] = match root.get("Items") {
            None => Default::default(),
            _ => chest::contents(root, 6, registry)?
                .try_into()
                .map_err(|_| invalid("invalid bookshelf size"))?,
        };
        for item in slots.iter().flatten() {
            validate_book(item)?;
        }
        Ok(Self { slots, last })
    }

    pub fn to_nbt(&self, [x, y, z]: [i32; 3], registry: &RegistrySnapshot) -> io::Result<Compound> {
        if !(-1..=5).contains(&self.last) {
            return Err(invalid("invalid last bookshelf slot"));
        }
        let mut items = Vec::new();
        for (slot, contents) in self.slots.iter().enumerate() {
            if let Some(item) = contents {
                validate_book(item)?;
                chest::validate(item, registry)?;
                items.push(item.compound(Some(slot)));
            }
        }
        Ok([
            ("id", Tag::String(SHELF.into())),
            ("x", Tag::Int(x)),
            ("y", Tag::Int(y)),
            ("z", Tag::Int(z)),
            ("components", Tag::Compound(Compound::new())),
            ("keepPacked", Tag::Byte(0)),
            ("Items", Tag::List(items)),
            ("last_interacted_slot", Tag::Int(self.last)),
        ]
        .into_iter()
        .collect())
    }
}

fn validate_book(item: &Item) -> io::Result<()> {
    if item.count != 1 || !BOOKS.contains(&item.id.as_str()) || item.map_post_processing().is_some()
    {
        return Err(invalid("unsupported bookshelf stack"));
    }
    Ok(())
}

fn missing() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "missing bookshelf block entity")
}

impl ChunkData {
    fn find_shelf(
        &self,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> io::Result<Option<(usize, Shelf)>> {
        self.find_block_entity(pos, SHELF)?
            .map(|(index, root)| Ok((index, Shelf::from_nbt(root, registry)?)))
            .transpose()
    }

    pub fn shelf(&self, x: i32, y: i32, z: i32, registry: &RegistrySnapshot) -> io::Result<Shelf> {
        Ok(self.find_shelf([x, y, z], registry)?.ok_or_else(missing)?.1)
    }

    /// The caller stages Shelf::state and this entity in the same chunk.
    /// The old entity may still describe the previous occupancy flags.
    pub fn set_shelf(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        shelf: &Shelf,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let pos = [x, y, z];
        let previous = self.find_shelf(pos, registry)?;
        let next = Tag::Compound(shelf.to_nbt(pos, registry)?);
        if self.fields.get("block_entities").is_none() {
            Arc::make_mut(&mut self.fields).insert("block_entities", Tag::List(Vec::new()));
        }
        let Some(Tag::List(entities)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        if let Some((index, _)) = previous {
            entities[index] = next;
        } else {
            entities.push(next);
        }
        Ok(())
    }

    pub fn remove_shelf(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        registry: &RegistrySnapshot,
    ) -> io::Result<Shelf> {
        let (index, shelf) = self.find_shelf([x, y, z], registry)?.ok_or_else(missing)?;
        let Some(Tag::List(entities)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entities.remove(index);
        Ok(shelf)
    }
}

#[test]
fn shelf_hit_sections_follow_front_face_and_shared_edges() {
    for (facing, face, first, last) in [
        ("north", 2, [1., 1., 0.], [0., 0., 0.]),
        ("south", 3, [0., 1., 1.], [1., 0., 1.]),
        ("west", 4, [0., 1., 0.], [0., 0., 1.]),
        ("east", 5, [1., 1., 1.], [1., 0., 0.]),
    ] {
        assert_eq!(Shelf::hit_slot(facing, face, first), Some(0));
        assert_eq!(Shelf::hit_slot(facing, face, last), Some(5));
        assert_eq!(Shelf::hit_slot(facing, face ^ 1, last), None);
    }
    assert_eq!(Shelf::hit_slot("south", 3, [1. / 3., 0.5, 1.]), Some(4));
    assert_eq!(Shelf::hit_slot("south", 3, [2. / 3., 0.5, 1.]), Some(5));
    assert_eq!(Shelf::hit_slot("south", 3, [1.5, 1.5, 1.]), Some(2));
}

#[test]
#[ignore = "requires a current vanilla registry snapshot"]
fn shelf_verifies_pinned_tag_and_preserves_opaque_entities() -> io::Result<()> {
    use crate::region::ChunkPos;
    use std::collections::BTreeSet;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let actual = registry
        .tag_ids("minecraft:item", "minecraft:bookshelf_books")?
        .unwrap()
        .into_iter()
        .map(|id| registry.name("minecraft:item", id).unwrap())
        .collect::<BTreeSet<_>>();
    assert_eq!(actual, BTreeSet::from(BOOKS));
    let mut shelf = Shelf::default();
    let pos @ [x, y, z] = [-1, 64, 0];
    let mut chunk = crate::storage::flat_chunk(ChunkPos::new(-1, 0));
    assert!(chunk.set_shelf(x, y, z, &shelf, &registry).is_err());
    chunk.set_block(x, y, z, shelf.state("east")).unwrap();
    chunk.set_shelf(x, y, z, &shelf, &registry)?;
    assert!(shelf.can_place(3, &Item::new("book", 64)?, &registry));
    assert!(!shelf.set_item(3, Some(Item::new("stone", 1)?), &registry)?);
    assert!(
        shelf
            .set_item(3, Some(Item::new("book", 2)?), &registry)
            .is_err()
    );
    assert_eq!(shelf, Shelf::default());
    for (slot, name) in BOOKS.into_iter().enumerate() {
        let book = Item::new(name, 1)?;
        assert!(shelf.can_place(slot, &book, &registry));
        assert!(shelf.set_item(slot, Some(book.clone()), &registry)?);
        assert!(!shelf.can_place(slot, &book, &registry));
    }
    assert!(shelf.set_item(3, None, &registry)?);
    assert!(!shelf.set_item(5, None, &registry)?);
    assert_eq!(shelf.comparator_output(), 4);
    let state = shelf.state("east");
    assert!(registry.chunk_metadata(&state).unwrap().has_block_entity);
    chunk.set_block(x, y, z, state).unwrap();
    chunk.set_shelf(x, y, z, &shelf, &registry)?;
    let mut chunk = ChunkData::from_nbt(chunk.into_nbt()).unwrap();
    assert_eq!(chunk.shelf(x, y, z, &registry)?, shelf);
    assert_eq!(chunk.remove_shelf(x, y, z, &registry)?, shelf);
    let book = Item::new("book", 1)?.compound(Some(0));
    for (key, value) in [
        ("last_interacted_slot", Tag::Int(6)),
        ("Items", Tag::List(vec![book.clone(), book])),
        (
            "Items",
            Tag::List(vec![Item::new("stone", 1)?.compound(Some(2))]),
        ),
        ("PublicBukkitValues", Tag::Compound(Compound::new())),
    ] {
        let mut old = shelf.to_nbt(pos, &registry)?;
        old.insert(key, value);
        let entities = Tag::List(vec![Tag::Compound(old)]);
        Arc::make_mut(&mut chunk.fields).insert("block_entities", entities.clone());
        assert!(
            chunk
                .set_shelf(x, y, z, &Shelf::default(), &registry)
                .is_err()
        );
        assert!(chunk.remove_shelf(x, y, z, &registry).is_err());
        assert_eq!(chunk.fields.get("block_entities"), Some(&entities));
    }
    Ok(())
}
