use super::*;
use std::future::Future;
use std::pin::Pin;

component! {
    ItemLore, ItemLoreBuilder() {
        copy {}
        borrow { lines: Vec<Component> => [Component] = Vec::new() }
        optional {}
        set { lines: Vec<Component> }
        validate |value| check(value.lines.len() <= 256, "lore cannot have more than 256 lines")
    }
}
append!(ItemLoreBuilder, lines, add_line, add_lines, Component);

impl ItemLore {
    pub fn new(lines: Vec<Component>) -> Result<Self, ComponentError> {
        Self::builder().lines(lines).build()
    }

    pub fn styled_lines(&self) -> Vec<Component> {
        self.lines
            .iter()
            .cloned()
            .map(|mut line| {
                line.style
                    .entry("color".into())
                    .or_insert_with(|| "dark_purple".into());
                line.style
                    .entry("italic".into())
                    .or_insert_with(|| "true".into());
                line
            })
            .collect()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Filtered<T> {
    pub raw: T,
    pub filtered: Option<T>,
}

impl<T> Filtered<T> {
    pub fn new(raw: T, filtered: Option<T>) -> Self {
        Self { raw, filtered }
    }
    pub fn display(&self) -> &T {
        self.filtered.as_ref().unwrap_or(&self.raw)
    }

    fn variants(&self) -> impl Iterator<Item = &T> {
        std::iter::once(&self.raw).chain(&self.filtered)
    }
}

impl<T> From<T> for Filtered<T> {
    fn from(raw: T) -> Self {
        Self::new(raw, None)
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Book {
    pub title: Component,
    pub author: Component,
    pub pages: Vec<Component>,
}

pub trait BookLike {
    fn as_book(&self) -> Book;
}

component! {
    WritableBookContent, WritableBookContentBuilder() {
        copy {}
        borrow { pages: Vec<Filtered<String>> => [Filtered<String>] = Vec::new() }
        optional {}
        set {}
        validate |value| {
            check(value.pages.len() <= 100, "writable book cannot have more than 100 pages")?;
            check(value.pages.iter().flat_map(Filtered::variants).all(|text| text.encode_utf16().count() <= 1024),
                "writable book page cannot exceed 1024 UTF-16 code units")
        }
    }
}
append!(
    WritableBookContentBuilder,
    pages,
    add_filtered_page,
    add_filtered_pages,
    Filtered<String>
);

impl WritableBookContentBuilder {
    pub fn add_page(self, page: impl Into<String>) -> Self {
        self.add_filtered_page(page.into().into())
    }
    pub fn add_pages(self, pages: impl IntoIterator<Item = String>) -> Self {
        self.add_filtered_pages(pages.into_iter().map(Filtered::from))
    }
}

impl BookLike for WritableBookContent {
    fn as_book(&self) -> Book {
        Book {
            pages: self
                .pages
                .iter()
                .map(|page| Component::from(page.display().as_str()))
                .collect(),
            ..Book::default()
        }
    }
}

component! {
    WrittenBookContent, WrittenBookContentBuilder(title: impl Into<Filtered<String>>, author: impl Into<String>) {
        copy { generation: i32 = 0, resolved: bool = false }
        borrow {
            title: Filtered<String> => Filtered<String> = title.into(),
            author: String => str = author.into(),
            pages: Vec<Filtered<Component>> => [Filtered<Component>] = Vec::new(),
        }
        optional {}
        set { author: String, generation: i32, resolved: bool }
        validate |value| {
            check(value.title.variants().all(|title| title.encode_utf16().count() <= 32),
                "written book title cannot exceed 32 UTF-16 code units")?;
            check((0..=3).contains(&value.generation), "written book generation must be in 0..=3")?;
            check(value.pages.iter().flat_map(Filtered::variants).all(|page| component_json_size(page) <= 32_767),
                "serialized written book page cannot exceed 32767 UTF-16 code units")
        }
    }
}
append!(
    WrittenBookContentBuilder,
    pages,
    add_filtered_page,
    add_filtered_pages,
    Filtered<Component>
);

impl WrittenBookContentBuilder {
    pub fn title(self, title: impl Into<String>) -> Self {
        self.filtered_title(title.into().into())
    }
    pub fn filtered_title(mut self, title: Filtered<String>) -> Self {
        self.0.title = title;
        self
    }
    pub fn add_page(self, page: impl Into<Component>) -> Self {
        self.add_filtered_page(page.into().into())
    }
    pub fn add_pages(self, pages: impl IntoIterator<Item = Component>) -> Self {
        self.add_filtered_pages(pages.into_iter().map(Filtered::from))
    }
}

impl BookLike for WrittenBookContent {
    fn as_book(&self) -> Book {
        Book {
            title: Component::from(self.title.display().as_str()),
            author: Component::from(self.author.as_str()),
            pages: self
                .pages
                .iter()
                .map(|page| page.display().clone())
                .collect(),
        }
    }
}

// Count the UTF-16 length of the JSON text object, including text escaping,
// style members and children. Walk iteratively so deeply styled pages are bounded.
fn component_json_size(root: &Component) -> usize {
    fn quoted_size(text: &str) -> usize {
        2 + text
            .chars()
            .map(|ch| match ch {
                '"' | '\\' | '\n' | '\r' | '\t' | '\u{0008}' | '\u{000c}' => 2,
                '\u{0000}'..='\u{001f}' | '\u{2028}' | '\u{2029}' => 6,
                _ => ch.len_utf16(),
            })
            .sum::<usize>()
    }

    let mut total = 0_usize;
    let mut pending = vec![root];
    while let Some(component) = pending.pop() {
        total = total.saturating_add(9 + quoted_size(&component.text));
        for (key, value) in &component.style {
            let value_size = match (key.as_str(), value.as_str()) {
                (
                    "bold" | "italic" | "underlined" | "strikethrough" | "obfuscated",
                    "true" | "false",
                ) => value.len(),
                _ => quoted_size(value),
            };
            total = total.saturating_add(2 + quoted_size(key) + value_size);
        }
        if !component.children.is_empty() {
            total = total.saturating_add(10 + component.children.len());
            pending.extend(&component.children);
        }
        if total > 32_767 {
            break;
        }
    }
    total
}

component! {
    SignText, SignTextBuilder() {
        copy { color: DyeColor = DyeColor::Black, has_glowing_text: bool = false }
        borrow { lines: Vec<Component> => [Component] = vec![Component::default(); 4] }
        optional {}
        set { color: DyeColor, has_glowing_text: bool }
        validate |value| check(value.lines.len() == 4, "signs have four lines")
    }
}
buildable!(SignText, SignTextBuilder);

impl SignText {
    pub fn new(lines: Vec<Component>) -> Result<Self, ComponentError> {
        Self::builder().lines(lines)?.build()
    }
}

impl SignTextBuilder {
    pub fn lines(mut self, mut lines: Vec<Component>) -> Result<Self, ComponentError> {
        check(lines.len() <= 4, "cannot have more than four sign lines")?;
        lines.resize(4, Component::default());
        self.0.lines = lines;
        Ok(self)
    }

    pub fn line(mut self, index: usize, line: Component) -> Result<Self, ComponentError> {
        let slot = self
            .0
            .lines
            .get_mut(index)
            .ok_or(ComponentError("sign line index must be in 0..4"))?;
        *slot = line;
        Ok(self)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SkinModel {
    Classic,
    Slim,
}

component! {
    SkinPatch, SkinPatchBuilder() {
        copy { model: Option<SkinModel> = None }
        borrow {}
        optional { body: Key = None, cape: Key = None, elytra: Key = None }
        set { model: Option<SkinModel>, body: Option<Key>, cape: Option<Key>, elytra: Option<Key> }
        validate |_value| Ok(())
    }
}

impl SkinPatch {
    pub const fn empty() -> Self {
        Self {
            body: None,
            cape: None,
            elytra: None,
            model: None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.body.is_none() && self.cape.is_none() && self.elytra.is_none() && self.model.is_none()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProfileProperty {
    pub name: String,
    pub value: String,
    pub signature: Option<String>,
}

impl ProfileProperty {
    pub fn new(
        name: String,
        value: String,
        signature: Option<String>,
    ) -> Result<Self, ComponentError> {
        let property = Self {
            name,
            value,
            signature,
        };
        property.validate()?;
        Ok(property)
    }

    fn validate(&self) -> Result<(), ComponentError> {
        check(
            self.name.encode_utf16().count() <= 64,
            "profile property name cannot exceed 64 UTF-16 code units",
        )?;
        check(
            self.value.encode_utf16().count() <= 32_767,
            "profile property value cannot exceed 32767 UTF-16 code units",
        )?;
        check(
            self.signature
                .as_ref()
                .is_none_or(|signature| signature.encode_utf16().count() <= 1024),
            "profile property signature cannot exceed 1024 UTF-16 code units",
        )
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PlayerProfile {
    pub uuid: Option<u128>,
    pub name: Option<String>,
    pub properties: Vec<ProfileProperty>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProfileResolutionError(pub String);

impl fmt::Display for ProfileResolutionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ProfileResolutionError {}

pub type ProfileResolution<'a> =
    Pin<Box<dyn Future<Output = Result<PlayerProfile, ProfileResolutionError>> + 'a>>;

pub trait ProfileResolver {
    fn resolve<'a>(&'a self, profile: &'a PlayerProfile) -> ProfileResolution<'a>;
}

component! {
    ResolvableProfile, ResolvableProfileBuilder() {
        copy { uuid: Option<u128> = None }
        borrow {
            properties: Vec<ProfileProperty> => [ProfileProperty] = Vec::new(),
            skin_patch: SkinPatch => SkinPatch = SkinPatch::empty(),
        }
        optional { name: String = None }
        set { name: Option<String>, uuid: Option<u128>, skin_patch: SkinPatch }
        validate |value| {
            check(value.name.as_ref().is_none_or(|name| name.len() <= 16 && name.bytes().all(|byte| (b'!'..=b'~').contains(&byte))),
                "profile name must contain at most 16 printable ASCII characters")?;
            check(value.properties.len() <= 16, "profile cannot contain more than 16 properties")?;
            value.properties.iter().try_for_each(ProfileProperty::validate)
        }
    }
}

impl ResolvableProfile {
    pub fn from_profile(profile: PlayerProfile) -> Result<Self, ComponentError> {
        Self::builder()
            .name(profile.name)
            .uuid(profile.uuid)
            .add_properties(profile.properties)
            .build()
    }

    pub fn dynamic(&self) -> bool {
        self.properties.is_empty() && (self.name.is_some() != self.uuid.is_some())
    }

    pub async fn resolve(
        &self,
        resolver: &impl ProfileResolver,
    ) -> Result<PlayerProfile, ProfileResolutionError> {
        let profile = PlayerProfile {
            uuid: self.uuid,
            name: self.name.clone(),
            properties: self.properties.clone(),
        };
        if self.dynamic() {
            resolver.resolve(&profile).await
        } else {
            Ok(profile)
        }
    }

    pub fn player_head(&self) -> PlayerHeadSkin {
        if self.dynamic() {
            PlayerHeadSkin {
                uuid: self.uuid,
                name: self.name.clone(),
                ..PlayerHeadSkin::default()
            }
        } else {
            PlayerHeadSkin {
                uuid: self.uuid,
                name: self.name.clone(),
                properties: self.properties.clone(),
                texture: self.skin_patch.body().cloned(),
            }
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PlayerHeadSkin {
    pub uuid: Option<u128>,
    pub name: Option<String>,
    pub properties: Vec<ProfileProperty>,
    pub texture: Option<Key>,
}

impl ResolvableProfileBuilder {
    pub fn add_property(mut self, property: ProfileProperty) -> Self {
        if !self.0.properties.contains(&property) {
            self.0.properties.push(property);
        }
        self
    }

    pub fn add_properties(self, properties: impl IntoIterator<Item = ProfileProperty>) -> Self {
        properties.into_iter().fold(self, Self::add_property)
    }

    pub fn configure_skin_patch(
        self,
        configure: impl FnOnce(SkinPatchBuilder) -> SkinPatchBuilder,
    ) -> Self {
        let builder = SkinPatchBuilder(self.0.skin_patch.clone());
        self.skin_patch(configure(builder).0)
    }
}
