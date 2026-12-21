//! Canonical WritableBookContent and WrittenBookContent patches.
use crate::chat::ComponentSerialization;
use crate::nbt::{self, Compound, Limits, Tag};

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
pub struct Text<T = String> {
    pub raw: T,
    pub filtered: Option<T>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Writable {
    pub pages: Vec<Text>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Book<T> {
    pub title: Text,
    pub author: String,
    pub generation: u8,
    pub pages: Vec<Text<T>>,
    pub resolved: bool,
}

impl<T> Default for Book<T> {
    fn default() -> Self {
        Self {
            title: Text::default(),
            author: String::new(),
            generation: 0,
            pages: Vec::new(),
            resolved: false,
        }
    }
}

pub type Written = Book<String>;
pub type RichWritten = Book<PageComponent>;

impl From<&Written> for RichWritten {
    fn from(book: &Written) -> Self {
        Self {
            title: book.title.clone(),
            author: book.author.clone(),
            generation: book.generation,
            pages: book
                .pages
                .iter()
                .map(|page| Text {
                    raw: page.raw.clone().into(),
                    filtered: page.filtered.as_ref().map(|value| value.clone().into()),
                })
                .collect(),
            resolved: book.resolved,
        }
    }
}

impl From<&RichWritten> for RichWritten {
    fn from(book: &RichWritten) -> Self {
        book.clone()
    }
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

/// A signed page keeps the original component tree for persistence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageComponent(Tag);

impl From<String> for PageComponent {
    fn from(text: String) -> Self {
        let literal = Tag::String(text.as_str().into());
        // A literal that resembles a legacy JSON page needs an explicit
        // text component so it keeps its meaning after a save and load.
        if Self::legacy(&text).is_some() {
            Self(Tag::Compound([("text", literal)].into_iter().collect()))
        } else {
            Self(literal)
        }
    }
}

impl From<&str> for PageComponent {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

impl PageComponent {
    fn legacy(text: &str) -> Option<Tag> {
        if !text.trim_start().starts_with(['{', '[']) {
            return None;
        }
        let json = serde_json::from_str(text).ok()?;
        let decoded = ComponentSerialization::from_json(&json).ok()?;
        ComponentSerialization::to_nbt(&decoded).ok()
    }

    /// Network components already use native NBT. Protect a string that
    /// could be mistaken for a legacy JSON component on disk.
    pub(crate) fn from_wire(tag: Tag) -> Option<Self> {
        Some(match tag {
            Tag::String(_) => Self::from(string(&tag)?),
            tag => Self(tag),
        })
    }

    pub(crate) fn wire_tag(&self) -> std::borrow::Cow<'_, Tag> {
        if let Tag::String(text) = &self.0
            && let Some(tag) = Self::legacy(&text.to_string_lossy())
        {
            return std::borrow::Cow::Owned(tag);
        }
        std::borrow::Cow::Borrowed(&self.0)
    }

    fn cost(&self) -> Option<usize> {
        if let Tag::String(_) = &self.0 {
            let text = string(&self.0)?;
            if Self::legacy(&text).is_none() {
                return Some(2 * length(&text, PAGE_LENGTH, true)?);
            }
        }
        let wire = self.wire_tag();
        let decoded = ComponentSerialization::from_nbt(&wire).ok()?;
        let json = ComponentSerialization::to_json(&decoded).ok()?;
        let flat = serde_json::to_string(&json).ok()?;
        length(&flat, PAGE_LENGTH, false)?;
        // Charge the retained tree's size as well as the flat text limit.
        let bytes = nbt::write_network(&self.0).ok()?;
        let limits = Limits::default();
        let (_, used) = nbt::read_network_prefix(&bytes, limits).ok()?;
        Some(used * 2)
    }
}

impl<T: From<String>> Text<T> {
    pub fn plain(raw: impl Into<String>) -> Self {
        Self {
            raw: T::from(raw.into()),
            filtered: None,
        }
    }
}

impl<T> Text<T> {
    fn parse(tag: &Tag, decode: impl Fn(&Tag) -> Option<T>) -> Option<Self> {
        let Tag::Compound(fields) = tag else {
            return None;
        };
        let raw = decode(fields.get("raw")?)?;
        let filtered = match fields.get("filtered") {
            Some(value) if fields.len() == 2 => Some(decode(value)?),
            None if fields.len() == 1 => None,
            _ => return None,
        };
        Some(Self { raw, filtered })
    }

    fn tag(&self, encode: impl Fn(&T) -> Tag) -> Tag {
        let mut fields = Compound::new();
        fields.insert("raw", encode(&self.raw));
        if let Some(filtered) = &self.filtered {
            fields.insert("filtered", encode(filtered));
        }
        Tag::Compound(fields)
    }

    fn cost(&self, measure: impl Fn(&T) -> Option<usize>) -> Option<usize> {
        let mut bytes = 158 + measure(&self.raw)?;
        if let Some(filtered) = &self.filtered {
            bytes += 116 + measure(filtered)?;
        }
        Some(bytes)
    }
}

fn plain_tag(value: &str) -> Tag {
    Tag::String(value.into())
}

fn plain_cost(max: usize) -> impl Fn(&String) -> Option<usize> {
    move |value| Some(2 * length(value, max, false)?)
}

pub(crate) struct PageBudget {
    remaining: usize,
    signed: bool,
}

impl PageBudget {
    pub(crate) fn new(count: usize, signed: bool) -> Option<Self> {
        let max = if signed {
            signed_page_budget()
        } else {
            MAX_PAGES
        };
        (count <= max).then_some(Self {
            remaining: Limits::default().max_bytes as usize,
            signed,
        })
    }

    pub(crate) fn take_plain(&mut self, text: &Text) -> Option<()> {
        self.charge(text.cost(plain_cost(PAGE_EDIT_LENGTH))?)
    }

    pub(crate) fn take(&mut self, text: &Text) -> Option<()> {
        if self.signed {
            self.take_book(text)
        } else {
            self.take_plain(text)
        }
    }

    pub(crate) fn take_book<T: BookPage>(&mut self, text: &Text<T>) -> Option<()> {
        self.charge(text.cost(BookPage::page_cost)?)
    }

    fn charge(&mut self, cost: usize) -> Option<()> {
        self.remaining = self.remaining.checked_sub(cost)?;
        Some(())
    }
}

/// The persisted value and size accounting for a signed page.
pub trait BookPage: Sized {
    fn decode(tag: &Tag) -> Option<Self>;
    fn encode(&self) -> Tag;
    fn page_cost(&self) -> Option<usize>;
}

impl BookPage for String {
    fn decode(tag: &Tag) -> Option<Self> {
        string(tag)
    }

    fn encode(&self) -> Tag {
        plain_tag(self)
    }

    fn page_cost(&self) -> Option<usize> {
        Some(2 * length(self, PAGE_LENGTH, true)?)
    }
}

impl BookPage for PageComponent {
    fn decode(tag: &Tag) -> Option<Self> {
        Some(Self(tag.clone()))
    }

    fn encode(&self) -> Tag {
        self.0.clone()
    }

    fn page_cost(&self) -> Option<usize> {
        self.cost()
    }
}

fn pages<T>(
    tag: &Tag,
    signed: bool,
    decode: impl Fn(&Tag) -> Option<T>,
    take: impl Fn(&mut PageBudget, &Text<T>) -> Option<()>,
) -> Option<Vec<Text<T>>> {
    let Tag::List(list) = tag else { return None };
    let mut budget = PageBudget::new(list.len(), signed)?;
    list.iter()
        .map(|entry| {
            let page = Text::parse(entry, &decode)?;
            take(&mut budget, &page)?;
            Some(page)
        })
        .collect()
}

fn page_list<T>(
    values: &[Text<T>],
    signed: bool,
    encode: impl Fn(&T) -> Tag,
    take: impl Fn(&mut PageBudget, &Text<T>) -> Option<()>,
) -> Option<Tag> {
    let mut budget = PageBudget::new(values.len(), signed)?;
    let entries = values
        .iter()
        .map(|page| {
            take(&mut budget, page)?;
            Some(page.tag(&encode))
        })
        .collect::<Option<_>>()?;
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
            pages: pages(fields.get("pages")?, false, string, PageBudget::take_plain)?,
        })
    }

    pub fn to_nbt(&self) -> Option<Tag> {
        let mut fields = Compound::new();
        fields.insert(
            "pages",
            page_list(
                &self.pages,
                false,
                |page| plain_tag(page),
                PageBudget::take_plain,
            )?,
        );
        Some(Tag::Compound(fields))
    }
}

impl<T: BookPage> Book<T> {
    pub fn parse(tag: &Tag) -> Option<Self> {
        let Tag::Compound(fields) = tag else {
            return None;
        };
        let title = Text::parse(fields.get("title")?, string)?;
        title.cost(plain_cost(TITLE_MAX_LENGTH))?;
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
                ("pages", tag) => {
                    book.pages = pages(tag, true, T::decode, PageBudget::take_book)?;
                }
                ("generation", &Tag::Int(n @ 0..=3)) => book.generation = n as u8,
                ("resolved", &Tag::Byte(value @ (0 | 1))) => book.resolved = value == 1,
                _ => return None,
            }
        }
        Some(book)
    }

    pub fn to_nbt(&self) -> Option<Tag> {
        self.title.cost(plain_cost(TITLE_MAX_LENGTH))?;
        length(&self.author, PAGE_LENGTH, false)?;
        if self.generation > MAX_GENERATION {
            return None;
        }
        let mut fields = Compound::new();
        fields.insert("title", self.title.tag(|text| plain_tag(text)));
        fields.insert("author", Tag::String(self.author.as_str().into()));
        if self.generation != 0 {
            fields.insert("generation", Tag::Int(self.generation.into()));
        }
        if !self.pages.is_empty() {
            fields.insert(
                "pages",
                page_list(&self.pages, true, T::encode, PageBudget::take_book)?,
            );
        }
        if self.resolved {
            fields.insert("resolved", Tag::Byte(1));
        }
        Some(Tag::Compound(fields))
    }
}

#[test]
fn signed_book_preserves_raw_filtered_and_legacy_components() -> std::io::Result<()> {
    let book = nbt::snbt::compound(
        r#"{title:{raw:"Guide"},author:"Ada",resolved:1b,pages:[
            {raw:{translate:"chat.type.text",with:["Ada",{text:"Hello",bold:1b}]},
             filtered:[{text:"Filtered",italic:1b}," line"]},
            {raw:'{"text":"old","color":"gold","click_event":{"action":"change_page","page":1}}'}
        ]}"#,
    )
    .unwrap();
    let value = Tag::Compound(book.clone());
    let decoded = RichWritten::parse(&value).unwrap();
    assert_eq!(decoded.to_nbt(), Some(value));
    let encoded = nbt::write_file(&book).map_err(std::io::Error::other)?;
    let saved = nbt::read_file(&encoded, Limits::default()).map_err(std::io::Error::other)?;
    assert_eq!(
        RichWritten::parse(&Tag::Compound(saved)),
        Some(decoded.clone())
    );
    assert!(
        matches!(decoded.pages[1].raw.wire_tag().as_ref(), Tag::Compound(fields)
        if fields.get("click_event").is_some())
    );
    let literal = PageComponent::from(r#"{"text":"Player input","bold":true}"#);
    assert!(matches!(literal.wire_tag().as_ref(), Tag::Compound(fields)
        if fields.get("bold").is_none()));
    Ok(())
}
