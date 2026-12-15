//! Filterable.streamCodec writes a raw value and an optional second
//! value. Only the signed pages use ComponentSerialization.STREAM_CODEC.
use super::super::take;
use crate::books::{
    MAX_GENERATION, PAGE_EDIT_LENGTH, PageBudget, TITLE_MAX_LENGTH, Text, WRITABLE,
    WRITABLE_CONTENT, WRITTEN, WRITTEN_CONTENT, Writable, Written,
};
use crate::nbt::{self, Tag};
use crate::player_data::Item;
use crate::protocol::{invalid, put_string, put_varint, read_string, varint};
use std::io;

#[derive(Clone, Copy)]
enum Encoding {
    Utf8(usize),
    Literal,
}

const TITLE: Encoding = Encoding::Utf8(TITLE_MAX_LENGTH);
const DRAFT: Encoding = Encoding::Utf8(PAGE_EDIT_LENGTH);

impl Encoding {
    fn read_value(self, data: &mut &[u8]) -> Option<String> {
        match self {
            Self::Utf8(limit) => Some(read_string(data, limit).ok()?.to_owned()),
            Self::Literal => {
                // Canonical plain components collapse to a string. Reject
                // compound and list tags before decoding any nested values.
                if data.first() != Some(&8) {
                    return None;
                }
                let (Tag::String(s), size) =
                    nbt::read_network_prefix(data, nbt::Limits::default()).ok()?
                else {
                    return None;
                };
                *data = &data[size..];
                String::from_utf16(s.as_utf16()).ok()
            }
        }
    }

    fn read(self, data: &mut &[u8]) -> Option<Text> {
        let raw = self.read_value(data)?;
        let filtered = if take::<1>(data).ok()? == [0] {
            None
        } else {
            Some(self.read_value(data)?)
        };
        Some(Text { raw, filtered })
    }

    fn pages(self, data: &mut &[u8]) -> Option<Vec<Text>> {
        let count = varint(data, 5).ok()? as usize;
        let signed = matches!(self, Self::Literal);
        let mut budget = PageBudget::new(count, signed)?;
        let minimum = if signed { 4 } else { 2 };
        if count > data.len() / minimum {
            return None;
        }
        let mut pages = Vec::with_capacity(count);
        for _ in 0..count {
            let page = self.read(data)?;
            budget.take(&page)?;
            pages.push(page);
        }
        Some(pages)
    }

    fn write_value(self, bytes: &mut Vec<u8>, value: &str) -> io::Result<()> {
        match self {
            Self::Utf8(_) => put_string(bytes, value),
            Self::Literal => bytes.extend(
                nbt::write_network(&Tag::String(value.into()))
                    .map_err(|_| invalid("invalid written book page"))?,
            ),
        }
        Ok(())
    }

    fn write(self, bytes: &mut Vec<u8>, text: &Text) -> io::Result<()> {
        self.write_value(bytes, &text.raw)?;
        bytes.push(text.filtered.is_some() as u8);
        if let Some(filtered) = &text.filtered {
            self.write_value(bytes, filtered)?;
        }
        Ok(())
    }

    fn write_pages(self, bytes: &mut Vec<u8>, pages: &[Text]) -> io::Result<()> {
        put_varint(bytes, pages.len());
        for page in pages {
            self.write(bytes, page)?;
        }
        Ok(())
    }
}

fn signed(data: &mut &[u8]) -> Option<Written> {
    let title = TITLE.read(data)?;
    let author = read_string(data, 32767).ok()?.to_owned();
    let generation = u8::try_from(varint(data, 5).ok()?).ok()?;
    if generation > MAX_GENERATION {
        return None;
    }
    let pages = Encoding::Literal.pages(data)?;
    let resolved = take::<1>(data).ok()? != [0];
    Some(Written {
        title,
        author,
        generation,
        pages,
        resolved,
    })
}

pub(super) fn valid(item: &Item, name: &str, value: &Tag) -> bool {
    match (name, item.id.as_str()) {
        (WRITABLE_CONTENT, WRITABLE) => Writable::parse(value).is_some(),
        (WRITTEN_CONTENT, WRITTEN) => Written::parse(value).is_some(),
        _ => false,
    }
}

pub(super) fn read(data: &mut &[u8], name: &str, item: &mut Item) -> bool {
    // A creative component patch cannot turn a draft into a signed item.
    match (name, item.id.as_str()) {
        (WRITABLE_CONTENT, WRITABLE) => DRAFT
            .pages(data)
            .is_some_and(|pages| item.set_writable_book(&Writable { pages }).is_ok()),
        (WRITTEN_CONTENT, WRITTEN) => {
            signed(data).is_some_and(|book| item.set_written_book(&book).is_ok())
        }
        _ => false,
    }
}

pub(super) fn write(bytes: &mut Vec<u8>, name: &str, value: &Tag) -> io::Result<()> {
    if name == WRITABLE_CONTENT {
        let draft = Writable::parse(value).ok_or_else(|| invalid("invalid writable book"))?;
        return DRAFT.write_pages(bytes, &draft.pages);
    }
    let book = Written::parse(value).ok_or_else(|| invalid("invalid written book"))?;
    TITLE.write(bytes, &book.title)?;
    put_string(bytes, &book.author);
    put_varint(bytes, book.generation.into());
    Encoding::Literal.write_pages(bytes, &book.pages)?;
    bytes.push(book.resolved as u8);
    Ok(())
}

#[test]
fn draft_pages_use_utf16_limits_on_raw_and_filtered_text() {
    for extra in ["", "x"] {
        let mut bytes = vec![1, 0, 1]; // one page with only filtered text
        put_string(&mut bytes, &("🌙".repeat(512) + extra));
        assert_eq!(
            DRAFT.pages(&mut bytes.as_slice()).is_some(),
            extra.is_empty()
        );
    }
    let mut too_many = vec![101];
    too_many.resize(203, 0);
    assert!(DRAFT.pages(&mut too_many.as_slice()).is_none());
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn book_patches_reject_cross_item_content_and_rich_pages_without_mutation() -> io::Result<()> {
    use super::read_patch;
    let registry = crate::registry::RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut draft = Item::new(WRITABLE, 1)?;
    assert!(read_patch(&[1, 0, 56, 1, 0], &registry, &mut draft)?);
    assert!(!draft.has_components());
    let signed = [1, 0, 57, 6, 0, 0, 0, 0, 0, 0];
    assert!(!read_patch(&signed, &registry, &mut draft)?);
    assert_eq!(draft, Item::new(WRITABLE, 1)?);

    let mut book = Item::new(WRITTEN, 1)?;
    book.set_custom_name(Some("Copy"))?;
    let before = book.clone();
    for body in [
        &[0, 0, 0, 4, 0, 0][..],                        // generation > 3
        &[0, 0, 0, 0, 1, 10, 0, 0, 0],                  // compound page
        &[0, 0, 0, 0, 1, 8, 0, 0, 1, 10, 0, 0],         // compound filtered page
        &[0, 0, 0, 0, 1, 8, 0, 3, 237, 160, 128, 0, 1], // unpaired surrogate
    ] {
        let mut patch = vec![1, 0, 57, body.len() as u8];
        patch.extend_from_slice(body);
        assert!(!read_patch(&patch, &registry, &mut book)?);
        assert_eq!(book, before);
    }
    assert!(read_patch(&signed, &registry, &mut book)?);
    assert_eq!(book.custom_name().as_deref(), Some("Copy"));
    Ok(())
}
