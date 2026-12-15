use crate::{
    chat::Component,
    command_args::{SyntaxError, resources::normalize_identifier},
};
use std::{collections::HashMap, fmt, ops::Range, sync::Arc};

#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    /// Replacement offsets in UTF-16 code units.
    pub range: Range<usize>,
    pub text: String,
    pub tooltip: Option<Component>,
}

#[derive(Clone, Copy)]
pub struct SuggestionContext<'a> {
    pub input: &'a str,
    /// Byte offset at the beginning of the current argument.
    pub start: usize,
}

impl SuggestionContext<'_> {
    pub fn remaining(&self) -> &str {
        &self.input[self.start..]
    }

    pub fn suggest(
        &self,
        text: impl Into<String>,
        tooltip: Option<Component>,
    ) -> Option<Suggestion> {
        let text = text.into();
        if text == self.remaining() {
            return None;
        }
        let start = self.input[..self.start].encode_utf16().count();
        let end = start + self.remaining().encode_utf16().count();
        Some(Suggestion {
            range: start..end,
            text,
            tooltip,
        })
    }
}

pub struct SummonableEntity<'a> {
    pub id: &'a str,
    pub enabled: bool,
    pub can_summon: bool,
    pub description: Component,
}

pub trait SuggestionSource {
    fn custom_suggestion(
        &self,
        context: SuggestionContext<'_>,
    ) -> Result<Vec<Suggestion>, SyntaxError>;
    fn available_sounds(&self) -> Box<dyn Iterator<Item = &str> + '_>;
    fn summonable_entities(&self) -> Box<dyn Iterator<Item = SummonableEntity<'_>> + '_>;
    fn available_post_effects(&self) -> Box<dyn Iterator<Item = &str> + '_>;
}

pub type SuggestionProvider = dyn Fn(&dyn SuggestionSource, SuggestionContext<'_>) -> Result<Vec<Suggestion>, SyntaxError>
    + Send
    + Sync;

#[derive(Clone)]
pub struct RegisteredSuggestion {
    name: String,
    delegate: Arc<SuggestionProvider>,
}

impl RegisteredSuggestion {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn suggest(
        &self,
        source: &dyn SuggestionSource,
        context: SuggestionContext<'_>,
    ) -> Result<Vec<Suggestion>, SyntaxError> {
        (self.delegate)(source, context)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SuggestionError {
    InvalidIdentifier(String),
    Duplicate(String),
}

impl fmt::Display for SuggestionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidIdentifier(id) => {
                write!(f, "Invalid command suggestion provider identifier '{id}'")
            }
            Self::Duplicate(id) => write!(
                f,
                "A command suggestion provider is already registered with the name '{id}'"
            ),
        }
    }
}

impl std::error::Error for SuggestionError {}

pub struct SuggestionProviders {
    providers: HashMap<String, Arc<SuggestionProvider>>,
}

impl Default for SuggestionProviders {
    fn default() -> Self {
        let mut registry = Self {
            providers: HashMap::new(),
        };
        registry
            .register(Self::ASK_SERVER, |source, context| {
                source.custom_suggestion(context)
            })
            .unwrap();
        registry
            .register(Self::AVAILABLE_SOUNDS, |source, context| {
                Ok(resources(
                    context,
                    source.available_sounds().map(|id| (id, None)),
                ))
            })
            .unwrap();
        registry
            .register(Self::SUMMONABLE_ENTITIES, |source, context| {
                Ok(resources(
                    context,
                    source
                        .summonable_entities()
                        .filter(|entity| entity.enabled && entity.can_summon)
                        .map(|entity| (entity.id, Some(entity.description))),
                ))
            })
            .unwrap();
        registry
            .register(Self::POST_EFFECTS, |source, context| {
                Ok(resources(
                    context,
                    source.available_post_effects().map(|id| (id, None)),
                ))
            })
            .unwrap();
        registry
    }
}

impl SuggestionProviders {
    pub const ASK_SERVER: &str = "minecraft:ask_server";
    pub const AVAILABLE_SOUNDS: &str = "minecraft:available_sounds";
    pub const SUMMONABLE_ENTITIES: &str = "minecraft:summonable_entities";
    pub const POST_EFFECTS: &str = "minecraft:post_effects";

    pub fn register(
        &mut self,
        name: &str,
        provider: impl Fn(
            &dyn SuggestionSource,
            SuggestionContext<'_>,
        ) -> Result<Vec<Suggestion>, SyntaxError>
        + Send
        + Sync
        + 'static,
    ) -> Result<RegisteredSuggestion, SuggestionError> {
        let name = normalize_identifier(name)
            .ok_or_else(|| SuggestionError::InvalidIdentifier(name.into()))?;
        if self.providers.contains_key(&name) {
            return Err(SuggestionError::Duplicate(name));
        }
        let delegate: Arc<SuggestionProvider> = Arc::new(provider);
        self.providers.insert(name.clone(), delegate.clone());
        Ok(RegisteredSuggestion { name, delegate })
    }

    pub fn get_provider(&self, name: &str) -> &SuggestionProvider {
        normalize_identifier(name)
            .and_then(|name| self.providers.get(&name))
            .unwrap_or_else(|| &self.providers[Self::ASK_SERVER])
            .as_ref()
    }

    pub fn get_name(provider: Option<&RegisteredSuggestion>) -> &str {
        provider.map_or(Self::ASK_SERVER, RegisteredSuggestion::name)
    }

    pub fn registered(&self, name: &str) -> Option<RegisteredSuggestion> {
        let name = normalize_identifier(name)?;
        let delegate = self.providers.get(&name)?.clone();
        Some(RegisteredSuggestion { name, delegate })
    }
}

fn resources<'a>(
    context: SuggestionContext<'_>,
    values: impl Iterator<Item = (&'a str, Option<Component>)>,
) -> Vec<Suggestion> {
    let prefix = context.remaining().to_lowercase();
    let mut result = Vec::new();
    for (id, tooltip) in values {
        let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", id));
        let id = format!("{namespace}:{path}");
        let matches = if prefix.contains(':') {
            matches_substring(&prefix, &id)
        } else {
            matches_substring(&prefix, namespace) || matches_substring(&prefix, path)
        };
        if matches
            && let Some(item) = context.suggest(id, tooltip)
            && !result.contains(&item)
        {
            result.push(item);
        }
    }
    // Identifiers are already lower case and ASCII.
    result.sort_by(|left, right| left.text.cmp(&right.text));
    result
}

fn matches_substring(pattern: &str, input: &str) -> bool {
    input.starts_with(pattern)
        || input
            .match_indices(['.', '_', '/'])
            .any(|(index, _)| input[index + 1..].starts_with(pattern))
}
