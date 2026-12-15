use super::super::{
    Key,
    persistence::{Compound, Tag},
};
use super::{DialogError, DialogResponseView, is_valid_variable_name};
use std::collections::BTreeMap;
use std::ops::Range;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub enum ClickEvent {
    OpenUrl(String),
    RunCommand(String),
    SuggestCommand(String),
    ChangePage(i32),
    CopyToClipboard(String),
    ShowDialog(Key),
    Custom { id: Key, payload: Option<Tag> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandTemplate {
    template: String,
    variables: Vec<Range<usize>>,
}

impl CommandTemplate {
    pub fn new(template: impl Into<String>) -> Result<Self, DialogError> {
        let template = template.into();
        let mut search = 0;
        let mut variables = Vec::new();
        while let Some(offset) = template[search..].find("$(") {
            let begin = search + offset + 2;
            let end = begin
                + template[begin..]
                    .find(')')
                    .ok_or(DialogError::InvalidTemplate)?;
            if !is_valid_variable_name(&template[begin..end]) {
                return Err(DialogError::InvalidTemplate);
            }
            variables.push(begin..end);
            search = end + 1;
        }
        if variables.is_empty() {
            return Err(DialogError::InvalidTemplate);
        }
        Ok(Self {
            template,
            variables,
        })
    }
    pub fn template(&self) -> &str {
        &self.template
    }
    pub fn substitute<'a>(
        &self,
        mut lookup: impl FnMut(&str) -> Option<&'a str>,
    ) -> Result<String, DialogError> {
        let mut result = String::new();
        let mut length = 0;
        let mut start = 0;
        let mut append = |part: &str| {
            length += part.encode_utf16().count();
            if length > 2_000_000 {
                return Err(DialogError::CommandTooLong);
            }
            result.push_str(part);
            Ok(())
        };
        for variable in &self.variables {
            append(&self.template[start..variable.start - 2])?;
            append(lookup(&self.template[variable.clone()]).unwrap_or(""))?;
            start = variable.end + 1;
        }
        append(&self.template[start..])?;
        Ok(result)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum DialogAction {
    Static(ClickEvent),
    CommandTemplate(CommandTemplate),
    CustomClick {
        id: Key,
        additions: Option<Compound>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct SubmittedValue {
    pub text: String,
    pub tag: Tag,
}

impl DialogAction {
    pub fn static_action(click: ClickEvent) -> Self {
        Self::Static(click)
    }
    pub fn command_template(template: impl Into<String>) -> Result<Self, DialogError> {
        CommandTemplate::new(template).map(Self::CommandTemplate)
    }
    pub fn custom_click(id: Key, additions: Option<Compound>) -> Self {
        Self::CustomClick { id, additions }
    }
    pub fn resolve(
        &self,
        inputs: &BTreeMap<String, SubmittedValue>,
    ) -> Result<ClickEvent, DialogError> {
        Ok(match self {
            Self::Static(event) => event.clone(),
            Self::CommandTemplate(template) => ClickEvent::RunCommand(
                template.substitute(|key| inputs.get(key).map(|value| value.text.as_str()))?,
            ),
            Self::CustomClick { id, additions } => {
                let mut payload = additions.clone().unwrap_or_default();
                payload.extend(
                    inputs
                        .iter()
                        .map(|(key, value)| (key.clone(), value.tag.clone())),
                );
                ClickEvent::Custom {
                    id: id.clone(),
                    payload: Some(Tag::Compound(payload)),
                }
            }
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallbackOptions {
    /// Absence grants unlimited uses during the callback's lifetime.
    pub uses: Option<u32>,
    pub lifetime: Duration,
}
impl Default for CallbackOptions {
    fn default() -> Self {
        Self {
            uses: Some(1),
            lifetime: Duration::from_secs(12 * 60 * 60),
        }
    }
}

pub type DialogActionCallback<A> = Box<dyn Fn(&DialogResponseView, &A) + Send + Sync + 'static>;
pub trait DialogCallbacks {
    type Audience;
    fn register(
        &mut self,
        callback: DialogActionCallback<Self::Audience>,
        options: CallbackOptions,
    ) -> Key;

    fn custom_click_callback(
        &mut self,
        callback: DialogActionCallback<Self::Audience>,
        options: CallbackOptions,
    ) -> DialogAction {
        DialogAction::custom_click(self.register(callback, options), None)
    }
}
