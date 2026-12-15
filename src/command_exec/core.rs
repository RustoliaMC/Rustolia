//! Command source support, parsed argument visitation, and diagnostics.

use crate::chat::{Component, contents::TranslationArg, signed::SignedChatMessage};
use crate::command_args::{Reader, SyntaxError, resources::normalize_identifier};
use std::{
    collections::{HashMap, HashSet},
    fmt,
    hash::{Hash, Hasher},
    sync::{Arc, OnceLock},
};

use super::{functions::CommandFunction, sync::ArgumentTemplate};

pub struct ArgumentVisitor;

pub struct ParsedArgument {
    /// UTF-16 offsets in the original command input.
    pub range: std::ops::Range<usize>,
    pub value: Box<dyn std::any::Any + Send + Sync>,
}

pub struct ParsedArgumentNode {
    pub name: String,
    pub argument: ArgumentTemplate,
}

pub struct ParsedContext<S> {
    /// Stable identity of the root node used by this stage of the parse.
    pub root: usize,
    pub source: S,
    pub arguments: HashMap<String, ParsedArgument>,
    pub nodes: Vec<ParsedArgumentNode>,
    pub child: Option<Box<Self>>,
}

impl ArgumentVisitor {
    pub fn visit_arguments<S>(
        root: &ParsedContext<S>,
        reject_root_redirects: bool,
        mut output: impl FnMut(&ParsedContext<S>, &ParsedArgumentNode, Option<&ParsedArgument>),
    ) {
        let mut current = Some(root);
        while let Some(context) = current {
            for node in &context.nodes {
                output(context, node, context.arguments.get(&node.name));
            }
            current = context
                .child
                .as_deref()
                .filter(|child| !reject_root_redirects || child.root != root.root);
        }
    }
}

/// Built-in errors, using Canvas translation keys and argument order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BrigadierExceptions {
    DoubleTooLow,
    DoubleTooHigh,
    FloatTooLow,
    FloatTooHigh,
    IntegerTooLow,
    IntegerTooHigh,
    LongTooLow,
    LongTooHigh,
    LiteralIncorrect,
    ReaderExpectedStartOfQuote,
    ReaderExpectedEndOfQuote,
    ReaderInvalidEscape,
    ReaderInvalidBool,
    ReaderInvalidInt,
    ReaderExpectedInt,
    ReaderInvalidLong,
    ReaderExpectedLong,
    ReaderInvalidDouble,
    ReaderExpectedDouble,
    ReaderInvalidFloat,
    ReaderExpectedFloat,
    ReaderExpectedBool,
    ReaderExpectedSymbol,
    DispatcherUnknownCommand,
    DispatcherUnknownArgument,
    DispatcherExpectedArgumentSeparator,
    DispatcherParseException,
}

impl BrigadierExceptions {
    pub const fn key(self) -> &'static str {
        match self {
            Self::DoubleTooLow => "argument.double.low",
            Self::DoubleTooHigh => "argument.double.big",
            Self::FloatTooLow => "argument.float.low",
            Self::FloatTooHigh => "argument.float.big",
            Self::IntegerTooLow => "argument.integer.low",
            Self::IntegerTooHigh => "argument.integer.big",
            Self::LongTooLow => "argument.long.low",
            Self::LongTooHigh => "argument.long.big",
            Self::LiteralIncorrect => "argument.literal.incorrect",
            Self::ReaderExpectedStartOfQuote => "parsing.quote.expected.start",
            Self::ReaderExpectedEndOfQuote => "parsing.quote.expected.end",
            Self::ReaderInvalidEscape => "parsing.quote.escape",
            Self::ReaderInvalidBool => "parsing.bool.invalid",
            Self::ReaderInvalidInt => "parsing.int.invalid",
            Self::ReaderExpectedInt => "parsing.int.expected",
            Self::ReaderInvalidLong => "parsing.long.invalid",
            Self::ReaderExpectedLong => "parsing.long.expected",
            Self::ReaderInvalidDouble => "parsing.double.invalid",
            Self::ReaderExpectedDouble => "parsing.double.expected",
            Self::ReaderInvalidFloat => "parsing.float.invalid",
            Self::ReaderExpectedFloat => "parsing.float.expected",
            Self::ReaderExpectedBool => "parsing.bool.expected",
            Self::ReaderExpectedSymbol => "parsing.expected",
            Self::DispatcherUnknownCommand => "command.unknown.command",
            Self::DispatcherUnknownArgument => "command.unknown.argument",
            Self::DispatcherExpectedArgumentSeparator => "command.expected.separator",
            Self::DispatcherParseException => "command.exception",
        }
    }

    pub fn error(self, reader: &Reader<'_>, mut arguments: Vec<String>) -> SyntaxError {
        self.order_arguments(&mut arguments);
        reader.error(self.key(), arguments)
    }

    pub fn component(self, mut arguments: Vec<String>) -> Component {
        self.order_arguments(&mut arguments);
        Self::message_component(self.key(), &arguments).expect("built-in error has a translation")
    }

    /// Render an exception for a function-load diagnostic using the Canvas
    /// English fallback and the existing reader's cursor and context.
    pub fn format_error(error: &SyntaxError) -> String {
        let Some(component) = Self::message_component(error.key, &error.arguments) else {
            return error.to_string();
        };
        let message = component.get_string();
        match (error.cursor, error.context()) {
            (Some(cursor), Some(context)) => format!("{message} at position {cursor}: {context}"),
            _ => message,
        }
    }

    fn message_component(key: &str, arguments: &[String]) -> Option<Component> {
        let key = match key {
            "reader.expected_start" => "parsing.quote.expected.start",
            "reader.expected_end" => "parsing.quote.expected.end",
            "reader.invalid_escape" => "parsing.quote.escape",
            "reader.invalid_bool" => "parsing.bool.invalid",
            "reader.expected_bool" => "parsing.bool.expected",
            "reader.invalid_int" => "parsing.int.invalid",
            "reader.expected_int" => "parsing.int.expected",
            "reader.invalid_long" => "parsing.long.invalid",
            "reader.expected_long" => "parsing.long.expected",
            "reader.invalid_double" => "parsing.double.invalid",
            "reader.expected_double" => "parsing.double.expected",
            "reader.invalid_float" => "parsing.float.invalid",
            "reader.expected_float" => "parsing.float.expected",
            "reader.expected_symbol" => "parsing.expected",
            "reader.literal_incorrect" => "argument.literal.incorrect",
            "reader.dispatcher_parse" => "command.exception",
            key => key,
        };
        let fallback = match key {
            "argument.double.low" => "Double must not be less than %s: found %s",
            "argument.double.big" => "Double must not be more than %s: found %s",
            "argument.float.low" => "Float must not be less than %s: found %s",
            "argument.float.big" => "Float must not be more than %s: found %s",
            "argument.integer.low" => "Integer must not be less than %s: found %s",
            "argument.integer.big" => "Integer must not be more than %s: found %s",
            "argument.long.low" => "Long must not be less than %s: found %s",
            "argument.long.big" => "Long must not be more than %s: found %s",
            "argument.literal.incorrect" => "Expected literal %s",
            "parsing.quote.expected.start" => "Expected quote to start a string",
            "parsing.quote.expected.end" => "Unclosed quoted string",
            "parsing.quote.escape" => "Invalid escape sequence '\\%s' in quoted string",
            "parsing.bool.invalid" => "Invalid boolean: expected 'true' or 'false' but found '%s'",
            "parsing.int.invalid" => "Invalid integer '%s'",
            "parsing.int.expected" => "Expected integer",
            "parsing.long.invalid" => "Invalid long '%s'",
            "parsing.long.expected" => "Expected long",
            "parsing.double.invalid" => "Invalid double '%s'",
            "parsing.double.expected" => "Expected double",
            "parsing.float.invalid" => "Invalid float '%s'",
            "parsing.float.expected" => "Expected float",
            "parsing.bool.expected" => "Expected boolean",
            "parsing.expected" => "Expected '%s'",
            "command.unknown.command" => "Unknown or incomplete command. See below for error",
            "command.unknown.argument" => "Incorrect argument for command",
            "command.expected.separator" => {
                "Expected whitespace to end one argument, but found trailing data"
            }
            "command.exception" => "Could not parse command: %s",
            "command.forkLimit" => "Maximum number of contexts (%s) reached",
            _ => return None,
        };
        Some(Component::translatable_with_fallback(
            key,
            Some(fallback.into()),
            arguments
                .iter()
                .cloned()
                .map(TranslationArg::String)
                .collect(),
        ))
    }

    fn order_arguments(self, arguments: &mut [String]) {
        use BrigadierExceptions::*;
        if matches!(
            self,
            DoubleTooLow
                | DoubleTooHigh
                | FloatTooLow
                | FloatTooHigh
                | IntegerTooLow
                | IntegerTooHigh
                | LongTooLow
                | LongTooHigh
        ) {
            arguments.reverse();
        }
    }
}

/// Resolves an identifier once, including successful lookups of absent functions.
pub struct CacheableFunction<S> {
    id: String,
    resolved: OnceLock<Option<Arc<CommandFunction<S>>>>,
}

impl<S> CacheableFunction<S> {
    pub fn new(id: &str) -> Option<Self> {
        Some(Self {
            id: normalize_identifier(id)?,
            resolved: OnceLock::new(),
        })
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn get(
        &self,
        lookup: impl FnOnce(&str) -> Option<Arc<CommandFunction<S>>>,
    ) -> Option<Arc<CommandFunction<S>>> {
        self.resolved.get_or_init(|| lookup(&self.id)).clone()
    }
}

impl<S> PartialEq for CacheableFunction<S> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl<S> Eq for CacheableFunction<S> {}

impl<S> Hash for CacheableFunction<S> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl<S> serde::Serialize for CacheableFunction<S> {
    fn serialize<T: serde::Serializer>(&self, serializer: T) -> Result<T::Ok, T::Error> {
        serializer.serialize_str(&self.id)
    }
}

impl<'de, S> serde::Deserialize<'de> for CacheableFunction<S> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let id = <String as serde::Deserialize>::deserialize(deserializer)?;
        Self::new(&id).ok_or_else(|| serde::de::Error::custom("invalid function identifier"))
    }
}

pub type FeatureSet = HashSet<String>;

pub trait RegistryLookup {
    type Entry;
    fn get(&self, id: &str) -> Option<&Self::Entry>;
    fn entries(&self) -> Box<dyn Iterator<Item = (&str, &Self::Entry)> + '_>;
    fn tag(&self, id: &str) -> Option<Vec<&Self::Entry>>;
    fn is_enabled(&self, entry: &Self::Entry, features: &FeatureSet) -> bool;
}

pub trait RegistryProvider {
    type Lookup: RegistryLookup;
    fn registry_keys(&self) -> Box<dyn Iterator<Item = &str> + '_>;
    fn lookup(&self, key: &str) -> Option<&Self::Lookup>;
}

pub struct CommandBuildContext<'a, P> {
    access: &'a P,
    features: &'a FeatureSet,
}

impl<'a, P: RegistryProvider> CommandBuildContext<'a, P> {
    pub fn simple(access: &'a P, features: &'a FeatureSet) -> Self {
        Self { access, features }
    }
    pub fn registry_keys(&self) -> impl Iterator<Item = &str> {
        self.access.registry_keys()
    }
    pub fn enabled_features(&self) -> &FeatureSet {
        self.features
    }
    pub fn lookup(&self, key: &str) -> Option<FilteredRegistry<'_, P::Lookup>> {
        let filter = matches!(
            key.strip_prefix("minecraft:").unwrap_or(key),
            "item" | "block" | "entity_type" | "game_rule" | "menu" | "potion" | "mob_effect"
        );
        Some(FilteredRegistry {
            lookup: self.access.lookup(key)?,
            features: filter.then_some(self.features),
        })
    }
}

pub struct FilteredRegistry<'a, R> {
    lookup: &'a R,
    features: Option<&'a FeatureSet>,
}

impl<R: RegistryLookup> FilteredRegistry<'_, R> {
    pub fn get(&self, id: &str) -> Option<&R::Entry> {
        self.lookup.get(id).filter(|entry| self.enabled(entry))
    }
    pub fn entries(&self) -> impl Iterator<Item = (&str, &R::Entry)> {
        self.lookup
            .entries()
            .filter(|(_, entry)| self.enabled(entry))
    }
    fn enabled(&self, entry: &R::Entry) -> bool {
        self.features
            .is_none_or(|features| self.lookup.is_enabled(entry, features))
    }

    pub fn tag(&self, id: &str) -> Option<Vec<&R::Entry>> {
        self.lookup.tag(id)
    }
}

#[derive(Clone, Default)]
pub struct CommandResultCallback(Option<Arc<dyn Fn(bool, i32) + Send + Sync>>);

impl CommandResultCallback {
    pub const EMPTY: Self = Self(None);

    pub fn new(callback: impl Fn(bool, i32) + Send + Sync + 'static) -> Self {
        Self(Some(Arc::new(callback)))
    }

    pub fn on_result(&self, success: bool, result: i32) {
        if let Some(callback) = &self.0 {
            callback(success, result);
        }
    }

    pub fn on_success(&self, result: i32) {
        self.on_result(true, result);
    }
    pub fn on_failure(&self) {
        self.on_result(false, 0);
    }

    pub fn chain(first: Self, second: Self) -> Self {
        if first.0.is_none() {
            return second;
        }
        if second.0.is_none() {
            return first;
        }
        Self::new(move |success, result| {
            first.on_result(success, result);
            second.on_result(success, result);
        })
    }
}

#[derive(Default)]
pub enum CommandSigningContext {
    #[default]
    Anonymous,
    SignedArguments(HashMap<String, SignedChatMessage>),
}

impl CommandSigningContext {
    pub const ANONYMOUS: Self = Self::Anonymous;

    pub fn get_argument(&self, name: &str) -> Option<&SignedChatMessage> {
        match self {
            Self::Anonymous => None,
            Self::SignedArguments(arguments) => arguments.get(name),
        }
    }
}

#[derive(Clone, Debug)]
pub struct FunctionInstantiationException {
    message: Box<Component>,
}

impl FunctionInstantiationException {
    pub fn new(message: Component) -> Self {
        Self {
            message: Box::new(message),
        }
    }
    pub fn message_component(&self) -> &Component {
        &self.message
    }
}

impl fmt::Display for FunctionInstantiationException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message.get_string())
    }
}

impl std::error::Error for FunctionInstantiationException {}

pub struct ParserUtils;

impl ParserUtils {
    pub fn read_while<'a>(reader: &mut Reader<'a>, predicate: impl Fn(char) -> bool) -> &'a str {
        reader.take_while(predicate)
    }
}
