//! Canonical WritableBookContent and WrittenBookContent patches. Signing
//! uses Component.literal. A styled or dynamic page stays opaque.
use crate::nbt::{Compound, Limits, Tag};

pub const WRITABLE: &str = "minecraft:writable_book";
pub const WRITTEN: &str = "minecraft:written_book";
pub const WRITABLE_CONTENT: &str = "minecraft:writable_book_content";
pub const WRITTEN_CONTENT: &str = "minecraft:written_book_content";
pub const MAX_PAGES: usize = 100;
pub const PAGE_EDIT_LENGTH: usize = 1024;
pub const TITLE_MAX_LENGTH: usize = 32;
pub const PAGE_LENGTH: usize = 32767;
pub const MAX_GENERATION: u8 = 3;

/// The Java signed page list has no count limit. The NBT reader charges
/// a minimum of 158 bytes for a page (list slot, compound, raw key, string).
pub fn signed_page_budget() -> usize {
    Limits::default().max_bytes as usize / 158
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Text {
    pub raw: String,
    pub filtered: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Writable {
    pub pages: Vec<Text>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Written {
    pub title: Text,
    pub author: String,
    pub generation: u8,
    pub pages: Vec<Text>,
    pub resolved: bool,
}

fn string(tag: &Tag) -> Option<String> {
    let Tag::String(s) = tag else { return None };
    String::from_utf16(s.as_utf16()).ok()
}

// flatRestrictedCodec measures the Gson JSON string in UTF-16 code units,
// including quotes and escapes. Saved NBT also has a modified UTF-8 limit.
fn length(value: &str, max: usize, literal: bool) -> Option<usize> {
    let mut units = 0;
    let mut encoded = if literal { 2 } else { 0 };
    let mut bytes = 0;
    for n in value.encode_utf16() {
        units += 1;
        encoded += match n {
            _ if !literal => 1,
            8 | 9 | 10 | 12 | 13 | 34 | 92 => 2,
            0..=31 | 0x2028 | 0x2029 => 6,
            _ => 1,
        };
        bytes += match n {
            1..=127 => 1,
            0 | 128..=2047 => 2,
            _ => 3,
        };
        if encoded > max || bytes > u16::MAX as usize {
            return None;
        }
    }
    Some(units)
}

impl Text {
    pub fn plain(raw: impl Into<String>) -> Self {
        Self {
            raw: raw.into(),
            filtered: None,
        }
    }

    fn parse(tag: &Tag) -> Option<Self> {
        // Filterable.codec writes the full record even for pass-through.
        let Tag::Compound(fields) = tag else {
            return None;
        };
        let raw = string(fields.get("raw")?)?;
        let filtered = match fields.get("filtered") {
            Some(value) if fields.len() == 2 => Some(string(value)?),
            None if fields.len() == 1 => None,
            _ => return None,
        };
        Some(Self { raw, filtered })
    }

    fn tag(&self) -> Tag {
        let mut fields = Compound::new();
        fields.insert("raw", Tag::String(self.raw.as_str().into()));
        if let Some(filtered) = &self.filtered {
            fields.insert("filtered", Tag::String(filtered.as_str().into()));
        }
        Tag::Compound(fields)
    }

    fn cost(&self, max: usize, literal: bool) -> Option<usize> {
        let mut bytes = 158 + 2 * length(&self.raw, max, literal)?;
        if let Some(filtered) = &self.filtered {
            bytes += 116 + 2 * length(filtered, max, literal)?;
        }
        Some(bytes)
    }
}

pub(crate) struct PageBudget {
    bytes: usize,
    length: usize,
    signed: bool,
}

impl PageBudget {
    pub(crate) fn new(count: usize, signed: bool) -> Option<Self> {
        let (max, length) = if signed {
            (signed_page_budget(), PAGE_LENGTH)
        } else {
            (MAX_PAGES, PAGE_EDIT_LENGTH)
        };
        (count <= max).then_some(Self {
            bytes: Limits::default().max_bytes as usize,
            length,
            signed,
        })
    }

    pub(crate) fn take(&mut self, text: &Text) -> Option<()> {
        self.bytes = self
            .bytes
            .checked_sub(text.cost(self.length, self.signed)?)?;
        Some(())
    }
}

fn pages(tag: &Tag, signed: bool) -> Option<Vec<Text>> {
    let Tag::List(list) = tag else { return None };
    if list.is_empty() {
        return None;
    }
    let mut budget = PageBudget::new(list.len(), signed)?;
    let mut result = Vec::with_capacity(list.len());
    for entry in list {
        let page = Text::parse(entry)?;
        budget.take(&page)?;
        result.push(page);
    }
    Some(result)
}

fn page_list(values: &[Text], signed: bool) -> Option<Tag> {
    if values.is_empty() {
        return None;
    }
    let mut budget = PageBudget::new(values.len(), signed)?;
    let mut entries = Vec::with_capacity(values.len());
    for page in values {
        budget.take(page)?;
        entries.push(page.tag());
    }
    Some(Tag::List(entries))
}

impl Writable {
    pub fn parse(tag: &Tag) -> Option<Self> {
        let Tag::Compound(fields) = tag else {
            return None;
        };
        if fields.len() != 1 {
            return None;
        }
        Some(Self {
            pages: pages(fields.get("pages")?, false)?,
        })
    }

    pub fn to_nbt(&self) -> Option<Tag> {
        let mut fields = Compound::new();
        fields.insert("pages", page_list(&self.pages, false)?);
        Some(Tag::Compound(fields))
    }
}

impl Written {
    pub fn parse(tag: &Tag) -> Option<Self> {
        let Tag::Compound(fields) = tag else {
            return None;
        };
        let title = Text::parse(fields.get("title")?)?;
        title.cost(TITLE_MAX_LENGTH, false)?;
        let author = string(fields.get("author")?)?;
        length(&author, PAGE_LENGTH, false)?;
        let mut book = Self {
            title,
            author,
            ..Default::default()
        };
        for (key, value) in fields.iter() {
            match (key.to_string_lossy().as_str(), value) {
                ("title" | "author", _) => {}
                ("pages", tag) => book.pages = pages(tag, true)?,
                ("generation", &Tag::Int(n @ 1..=3)) => book.generation = n as u8,
                ("resolved", Tag::Byte(1)) => book.resolved = true,
                _ => return None,
            }
        }
        Some(book)
    }

    pub fn to_nbt(&self) -> Option<Tag> {
        self.title.cost(TITLE_MAX_LENGTH, false)?;
        length(&self.author, PAGE_LENGTH, false)?;
        if self.generation > MAX_GENERATION {
            return None;
        }
        let mut fields = Compound::new();
        fields.insert("title", self.title.tag());
        fields.insert("author", Tag::String(self.author.as_str().into()));
        if self.generation != 0 {
            fields.insert("generation", Tag::Int(self.generation.into()));
        }
        if !self.pages.is_empty() {
            fields.insert("pages", page_list(&self.pages, true)?);
        }
        if self.resolved {
            fields.insert("resolved", Tag::Byte(1));
        }
        Some(Tag::Compound(fields))
    }
}
