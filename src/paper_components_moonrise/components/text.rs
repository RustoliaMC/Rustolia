use super::*;
use crate::chat::{Component, Style, TextColor};

/// Component codec wrapper for item values that carry chat components.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ItemText(
    #[serde(
        serialize_with = "serialize_text",
        deserialize_with = "deserialize_text"
    )]
    pub Component,
);

impl Default for ItemText {
    fn default() -> Self {
        Self(Component::empty())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PaperItemLore(pub Vec<ItemText>);

impl PaperItemLore {
    pub fn styled_lines(&self) -> impl Iterator<Item = Component> + '_ {
        let lore = Style {
            color: TextColor::named("dark_purple"),
            italic: Some(true),
            ..Style::EMPTY
        };
        self.0.iter().map(move |ItemText(line)| {
            let mut line = line.clone();
            line.style = line.style.apply_to(&lore);
            line
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filtered<T> {
    pub raw: T,
    pub filtered: Option<T>,
}

impl<T> Filtered<T> {
    pub fn pass_through(raw: T) -> Self {
        Self {
            raw,
            filtered: None,
        }
    }
    pub fn view(&self, filtered: bool) -> &T {
        if filtered {
            self.filtered.as_ref().unwrap_or(&self.raw)
        } else {
            &self.raw
        }
    }
}

impl<T: Serialize> Serialize for Filtered<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut record =
            serializer.serialize_struct("Filtered", 1 + usize::from(self.filtered.is_some()))?;
        record.serialize_field("raw", &self.raw)?;
        if let Some(filtered) = &self.filtered {
            record.serialize_field("filtered", filtered)?;
        }
        record.end()
    }
}

impl<'de, T: serde::de::DeserializeOwned> Deserialize<'de> for Filtered<T> {
    fn deserialize<D: Deserializer<'de>>(source: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Full<T> {
            raw: T,
            filtered: Option<T>,
        }
        let value = Value::deserialize(source)?;
        if value.get("raw").is_some() {
            let Full { raw, filtered } =
                serde_json::from_value(value).map_err(serde::de::Error::custom)?;
            Ok(Self { raw, filtered })
        } else {
            serde_json::from_value(value)
                .map(Self::pass_through)
                .map_err(serde::de::Error::custom)
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaperWritableBookContent {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<Filtered<String>>,
}

impl PaperWritableBookContent {
    pub fn pages(&self, filtered: bool) -> impl Iterator<Item = &str> {
        self.pages
            .iter()
            .map(move |page| page.view(filtered).as_str())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PaperWrittenBookContent {
    pub title: Filtered<String>,
    pub author: String,
    #[serde(default, skip_serializing_if = "zero")]
    pub generation: i32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<Filtered<ItemText>>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub resolved: bool,
}

impl PaperWrittenBookContent {
    pub fn new(title: Filtered<String>, author: String) -> Self {
        Self {
            title,
            author,
            generation: 0,
            pages: Vec::new(),
            resolved: false,
        }
    }

    pub fn pages(&self, filtered: bool) -> impl Iterator<Item = &Component> {
        self.pages.iter().map(move |page| &page.view(filtered).0)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PaperSignText {
    pub messages: [ItemText; 4],
    pub filtered_messages: Option<[ItemText; 4]>,
    pub color: DyeColor,
    pub has_glowing_text: bool,
}

impl Serialize for PaperSignText {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let filtered = self
            .filtered_messages
            .as_ref()
            .filter(|messages| *messages != &self.messages);
        let mut state =
            serializer.serialize_struct("SignText", 3 + usize::from(filtered.is_some()))?;
        state.serialize_field("messages", &self.messages)?;
        if let Some(messages) = filtered {
            state.serialize_field("filtered_messages", messages)?;
        }
        state.serialize_field("color", &self.color)?;
        state.serialize_field("has_glowing_text", &self.has_glowing_text)?;
        state.end()
    }
}

impl<'de> Deserialize<'de> for PaperSignText {
    fn deserialize<D: Deserializer<'de>>(source: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct SignData {
            messages: [ItemText; 4],
            filtered_messages: Option<Value>,
            #[serde(default)]
            color: DyeColor,
            #[serde(default)]
            has_glowing_text: bool,
        }
        let data = SignData::deserialize(source)?;
        Ok(Self {
            messages: data.messages,
            filtered_messages: data
                .filtered_messages
                .and_then(|value| serde_json::from_value(value).ok()),
            color: data.color,
            has_glowing_text: data.has_glowing_text,
        })
    }
}

impl PaperSignText {
    pub fn lines(&self, filtered: bool) -> &[ItemText; 4] {
        if filtered {
            self.filtered_messages.as_ref().unwrap_or(&self.messages)
        } else {
            &self.messages
        }
    }
    pub fn set_line(&mut self, index: usize, line: Component) -> Result<(), ComponentError> {
        let entry = self
            .messages
            .get_mut(index)
            .ok_or_else(|| ComponentError("sign line index must be in 0..4".into()))?;
        *entry = ItemText(line);
        Ok(())
    }
    pub fn set_lines(&mut self, lines: Vec<Component>) -> Result<(), ComponentError> {
        check(lines.len() <= 4, "sign has more than four lines")?;
        let mut lines = lines.into_iter();
        self.messages = std::array::from_fn(|_| lines.next().map(ItemText).unwrap_or_default());
        Ok(())
    }
}
