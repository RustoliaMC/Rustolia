//! LecternBlockEntity stores the entire stack under Book without a slot.
//! Facing, has_book and powered are separate properties of the block.
use super::{ChunkData, chest};
use crate::books::{WRITABLE, WRITABLE_CONTENT, WRITTEN, WRITTEN_CONTENT};
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::io;
use std::sync::Arc;

pub const LECTERN: &str = "minecraft:lectern";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lectern {
    pub book: Option<Item>,
    pub page: i32,
}

fn is_book(item: &Item) -> bool {
    // The writable prototype supplies an empty draft. Written content is
    // only present on a signed stack.
    item.id == WRITABLE || (item.id == WRITTEN && item.components().get(WRITTEN_CONTENT).is_some())
}

fn validate(item: &Item, registry: &RegistrySnapshot) -> io::Result<()> {
    if !is_book(item) || item.map_post_processing().is_some() {
        return Err(invalid("unsupported lectern book"));
    }
    // Includes the literal-only writable and written page codecs. With
    // Paper's default resolveSelectorsInBooks=false, keep resolved as-is.
    chest::validate(item, registry)
}

impl Lectern {
    pub fn has_book(&self) -> bool {
        self.book.as_ref().is_some_and(is_book)
    }

    pub fn set_book(&mut self, book: Option<Item>, registry: &RegistrySnapshot) -> io::Result<()> {
        if let Some(item) = &book {
            validate(item, registry)?;
        }
        self.book = book;
        self.page = 0;
        Ok(())
    }

    pub fn page_count(&self) -> i32 {
        let Some(item) = &self.book else { return 0 };
        // Validation already checked the page list. Avoid decoding and
        // allocating all the text again on each comparator read.
        let key = if item.id == WRITTEN {
            WRITTEN_CONTENT
        } else {
            WRITABLE_CONTENT
        };
        let Some(Tag::Compound(content)) = item.components().get(key) else {
            return 0;
        };
        match content.get("pages") {
            Some(Tag::List(pages)) => pages.len() as i32,
            _ => 0,
        }
    }

    pub fn set_page(&mut self, page: i32) -> bool {
        // Mth.clamp applies max first, then min. For zero pages the
        // upper bound is -1 and Rust's clamp would panic.
        let next = page.max(0).min(self.page_count() - 1);
        let changed = self.page != next;
        self.page = next;
        changed
    }

    /// Raw LecternBlockEntity.getRedstoneSignal, even for an empty entity.
    pub fn signal(&self) -> u8 {
        let count = self.page_count();
        let progress = if count > 1 {
            self.page.clamp(0, count - 1) as f32 / (count - 1) as f32
        } else {
            1.0
        };
        (progress * 14.0).floor() as u8 + u8::from(self.has_book())
    }

    /// LecternBlock gates the entity signal on its has_book state.
    pub fn comparator_output(&self) -> u8 {
        if self.has_book() { self.signal() } else { 0 }
    }

    pub fn from_nbt(root: &Compound, registry: &RegistrySnapshot) -> io::Result<Self> {
        let mut value = Self::snapshot(root, registry)?;
        // loadAdditional always clamps, including a freshly saved blank.
        value.set_page(value.page);
        Ok(value)
    }

    fn snapshot(root: &Compound, registry: &RegistrySnapshot) -> io::Result<Self> {
        if !matches!(root.get("id"), Some(Tag::String(id)) if *id == LECTERN)
            || root.iter().any(|(key, value)| {
                if *key == "components" {
                    !matches!(value, Tag::Compound(c) if c.is_empty())
                } else if *key == "keepPacked" {
                    !matches!(value, Tag::Byte(0))
                } else if *key == "x" || *key == "y" || *key == "z" {
                    !matches!(value, Tag::Int(_))
                } else {
                    !(*key == "id" || *key == "Book" || *key == "Page")
                }
            })
        {
            return Err(invalid("unsupported lectern block entity"));
        }
        let book = match root.get("Book") {
            None => None,
            Some(Tag::Compound(stack))
                if stack
                    .iter()
                    .all(|(key, _)| *key == "id" || *key == "count" || *key == "components") =>
            {
                Some(Item::parse(stack)?)
            }
            _ => return Err(invalid("unsupported lectern stack")),
        };
        let mut value = Self::default();
        value.set_book(book, registry)?;
        match root.get("Page") {
            // Preserve setBook's initial 0 in live snapshots. Stored native
            // books are clamped once during reload_lectern_pages.
            None | Some(Tag::Int(0)) => {}
            Some(&Tag::Int(page)) => {
                value.set_page(page);
            }
            _ => return Err(invalid("invalid lectern page")),
        }
        Ok(value)
    }

    pub fn to_nbt(&self, [x, y, z]: [i32; 3], registry: &RegistrySnapshot) -> io::Result<Compound> {
        let mut root: Compound = [
            ("id", Tag::String(LECTERN.into())),
            ("x", Tag::Int(x)),
            ("y", Tag::Int(y)),
            ("z", Tag::Int(z)),
            ("components", Tag::Compound(Compound::new())),
            ("keepPacked", Tag::Byte(0)),
        ]
        .into_iter()
        .collect();
        if let Some(item) = &self.book {
            validate(item, registry)?;
            let count = self.page_count();
            if self.page != 0 && self.page != self.page.max(0).min(count - 1) {
                return Err(invalid("lectern page out of range"));
            }
            root.insert("Book", item.compound(None));
            root.insert("Page", Tag::Int(self.page));
        }
        Ok(root)
    }
}

fn missing() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "missing lectern block entity")
}

impl ChunkData {
    /// Native load only. Java loadAdditional clamps even a newly saved
    /// zero-page book to -1. Keep all other fields and the block revision.
    pub(crate) fn reload_lectern_pages(&mut self, registry: &RegistrySnapshot) {
        fn position(fields: &Compound) -> Option<[i32; 3]> {
            Some([
                super::field_int(fields, "x").ok()?,
                super::field_int(fields, "y").ok()?,
                super::field_int(fields, "z").ok()?,
            ])
        }
        let Ok(entries) = self.block_entities() else {
            return;
        };
        let mut pages = std::collections::HashMap::new();
        for (index, tag) in entries.iter().enumerate() {
            let Tag::Compound(root) = tag else { return };
            if !matches!(root.get("id"), Some(Tag::String(name)) if *name == LECTERN)
                || !matches!(root.get("Page"), None | Some(Tag::Int(0)))
                || root.get("Book").is_none()
            {
                continue;
            }
            let Some(pos @ [x, y, z]) = position(root) else {
                return;
            };
            if let Some(state) = self.block(x, y, z)
                && *state.name() == LECTERN
                && state.property("has_book").is_some_and(|v| *v == "true")
                && registry
                    .chunk_metadata(state)
                    .is_some_and(|m| m.has_block_entity)
                && Lectern::from_nbt(root, registry).is_ok_and(|stand| stand.page == -1)
            {
                pages.insert(pos, index);
            }
        }
        if pages.is_empty() {
            return;
        }
        // Match find_block_entity's position and uniqueness checks without
        // a separate full scan for every stand in a library.
        for (index, tag) in entries.iter().enumerate() {
            let Tag::Compound(root) = tag else { return };
            let Some(pos) = position(root) else { return };
            if pages.get(&pos).is_some_and(|&other| other != index) {
                pages.remove(&pos);
            }
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            return;
        };
        for index in pages.into_values() {
            if let Tag::Compound(root) = &mut entries[index] {
                root.insert("Page", Tag::Int(-1));
            }
        }
    }

    /// Copied chunks can only turn pages in a complete, inactive stand.
    /// Check the saved page and item before applying loadAdditional's clamp.
    pub(crate) fn copied_lectern(
        &self,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> Option<Lectern> {
        let (state, root) = self.copied_machine(pos, registry)?;
        let facing = state.property("facing")?.to_string_lossy();
        let expected = super::BlockState::new(LECTERN)
            .with_property("facing", facing.as_str())
            .with_property("has_book", "true")
            .with_property("powered", "false");
        if *state != expected {
            return None;
        }
        let mut stand = Lectern::snapshot(root, registry).ok()?;
        if !stand.has_book() || *root != stand.to_nbt(pos, registry).ok()? {
            return None;
        }
        stand.set_page(stand.page);
        Some(stand)
    }

    /// Only called on a private clone of a validated copied_lectern snapshot.
    /// Keep the exact stack tags and field order, including the original Book.
    pub(crate) fn set_copied_lectern_page(&mut self, pos: [i32; 3], page: i32) -> io::Result<()> {
        let (index, _) = self.find_block_entity(pos, LECTERN)?.ok_or_else(missing)?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            return Err(missing());
        };
        let Tag::Compound(root) = &mut entries[index] else {
            return Err(missing());
        };
        let Some(Tag::Int(old)) = root.get_mut("Page") else {
            return Err(invalid("missing copied lectern page"));
        };
        *old = page;
        Ok(())
    }

    fn find_lectern(
        &self,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> io::Result<Option<(usize, Lectern)>> {
        self.find_block_entity(pos, LECTERN)?
            .map(|(index, root)| Ok((index, Lectern::snapshot(root, registry)?)))
            .transpose()
    }

    pub fn lectern(
        &self,
        x: i32,
        y: i32,
        z: i32,
        registry: &RegistrySnapshot,
    ) -> io::Result<Lectern> {
        Ok(self
            .find_lectern([x, y, z], registry)?
            .ok_or_else(missing)?
            .1)
    }

    pub fn set_lectern(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        lectern: &Lectern,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let pos = [x, y, z];
        // A foreign or unsupported previous entity must survive rejected
        // writes, including the case of replacing it with an empty lectern.
        let previous = self.find_lectern(pos, registry)?;
        let next = Tag::Compound(lectern.to_nbt(pos, registry)?);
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

    pub fn remove_lectern(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        registry: &RegistrySnapshot,
    ) -> io::Result<Lectern> {
        let (index, lectern) = self
            .find_lectern([x, y, z], registry)?
            .ok_or_else(missing)?;
        let Some(Tag::List(entities)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entities.remove(index);
        Ok(lectern)
    }
}

#[test]
fn lectern_signal_and_page_change_follow_java_clamping() -> io::Result<()> {
    use crate::books::{Text, Writable};
    let mut value = Lectern::default();
    assert_eq!(value.signal(), 14);
    assert_eq!(value.comparator_output(), 0);
    assert!(value.set_page(0));
    assert_eq!(value.page, -1);
    let mut book = Item::new(WRITABLE, 1)?;
    for (count, expected) in [(0, &[15][..]), (1, &[15][..]), (4, &[1, 5, 10, 15][..])] {
        book.set_writable_book(&Writable {
            pages: vec![Text::plain("page"); count],
        })?;
        let mut value = Lectern {
            book: Some(book.clone()),
            page: 0,
        };
        assert_eq!(value.page_count(), count as i32);
        for (page, &signal) in expected.iter().enumerate() {
            assert_eq!(value.set_page(page as i32), count == 0 || page > 0);
            assert_eq!(value.comparator_output(), signal);
        }
        assert!(!value.set_page(i32::MAX));
        assert_eq!(value.page, count as i32 - 1);
        assert_eq!(value.set_page(i32::MIN), count > 1);
        assert_eq!(value.page, if count == 0 { -1 } else { 0 });
    }
    Ok(())
}

#[test]
#[ignore = "requires a current vanilla registry snapshot"]
fn lectern_persists_books_and_rejects_opaque_edits() -> io::Result<()> {
    use crate::books::{Text, Written};
    use crate::chunk::BlockState;
    use crate::region::ChunkPos;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let pos @ [x, y, z] = [7, 64, -2];
    let mut chunk = crate::storage::flat_chunk(ChunkPos::new(0, -1));
    let mut value = Lectern::default();
    assert!(chunk.set_lectern(x, y, z, &value, &registry).is_err());
    chunk
        .set_block(
            x,
            y,
            z,
            BlockState::new(LECTERN)
                .with_property("facing", "north")
                .with_property("powered", "false")
                .with_property("has_book", "true"),
        )
        .unwrap();
    let empty = value.to_nbt(pos, &registry)?;
    assert!(empty.get("Book").is_none() && empty.get("Page").is_none());
    assert_eq!(Lectern::from_nbt(&empty, &registry)?.page, -1);
    let mut book = Item::new(WRITABLE, 1)?;
    value.set_book(Some(book.clone()), &registry)?;
    chunk.set_lectern(x, y, z, &value, &registry)?;
    assert_eq!(chunk.lectern(x, y, z, &registry)?, value);
    let reloaded = Lectern::from_nbt(&value.to_nbt(pos, &registry)?, &registry)?;
    assert_eq!(reloaded.page, -1);
    chunk.set_lectern(x, y, z, &reloaded, &registry)?;
    assert_eq!(chunk.lectern(x, y, z, &registry)?, reloaded);
    book.set_written_book(&Written {
        title: Text::plain("Notes"),
        author: "Ada".into(),
        pages: vec![
            Text::plain("1"),
            Text {
                raw: "2".into(),
                filtered: Some("two".into()),
            },
        ],
        ..Default::default()
    })?;
    value.set_book(Some(book), &registry)?;
    assert!(value.set_page(42));
    assert_eq!(value.page, 1);
    chunk.set_lectern(x, y, z, &value, &registry)?;
    let mut chunk = ChunkData::from_nbt(chunk.into_nbt()).unwrap();
    assert_eq!(chunk.remove_lectern(x, y, z, &registry)?, value);
    let mut unsupported = value.to_nbt(pos, &registry)?;
    let Some(Tag::Compound(stack)) = unsupported.get_mut("Book") else {
        unreachable!()
    };
    stack.insert("plugin", Tag::Int(5));
    let mut extra = empty;
    extra.insert("PublicBukkitValues", Tag::Compound(Compound::new()));
    for old in [unsupported, extra] {
        let entities = Tag::List(vec![Tag::Compound(old)]);
        Arc::make_mut(&mut chunk.fields).insert("block_entities", entities.clone());
        assert!(
            chunk
                .set_lectern(x, y, z, &Lectern::default(), &registry)
                .is_err()
        );
        assert!(chunk.remove_lectern(x, y, z, &registry).is_err());
        assert_eq!(chunk.fields.get("block_entities"), Some(&entities));
    }
    Ok(())
}
