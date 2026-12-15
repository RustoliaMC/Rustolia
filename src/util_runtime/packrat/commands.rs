//! Command grammars, Brigadier-style terminals and resource completion.

use super::{
    DelayedException, Dictionary, ErrorReason, NamedRule, ParseState, Rule, SuggestionSupplier,
    Term,
};
use crate::{
    command_args::{
        Argument, Reader, SyntaxError, basic::NbtTagArgument, resources::IdentifierArgument,
    },
    command_exec::sync::{Suggestion, SuggestionContext},
    nbt::Tag,
};
use std::{fmt::Display, rc::Rc};

pub type StringReaderParserState<'input, 'grammar> = ParseState<'input, 'grammar>;

pub trait CommandArgumentParser<T>: Sized {
    fn parse_for_commands(&self, reader: &mut Reader<'_>) -> Result<T, SyntaxError>;

    fn parse_for_suggestions(&self, context: SuggestionContext<'_>) -> Vec<Suggestion>;

    fn map_result<U>(self, map: impl Fn(T) -> U) -> impl CommandArgumentParser<U> {
        MappedParser {
            parser: self,
            map,
            value: std::marker::PhantomData,
        }
    }

    fn with_codec<U, V, E: Display>(
        self,
        value_parser: impl CommandArgumentParser<V>,
        decode: impl Fn(V) -> Result<U, E>,
        exception: &'static str,
    ) -> impl CommandArgumentParser<U> {
        ParserAdapter {
            parse: move |reader: &mut Reader<'_>| {
                let start = reader.offset();
                let value = value_parser.parse_for_commands(reader)?;
                decode(value).map_err(|error| {
                    reader.reset(start);
                    reader.error(exception, vec![error.to_string()])
                })
            },
            suggest: move |context: SuggestionContext<'_>| self.parse_for_suggestions(context),
        }
    }
}

struct MappedParser<P, F, T> {
    parser: P,
    map: F,
    value: std::marker::PhantomData<fn(T)>,
}

impl<P, F, T, U> CommandArgumentParser<U> for MappedParser<P, F, T>
where
    P: CommandArgumentParser<T>,
    F: Fn(T) -> U,
{
    fn parse_for_commands(&self, reader: &mut Reader<'_>) -> Result<U, SyntaxError> {
        self.parser.parse_for_commands(reader).map(&self.map)
    }

    fn parse_for_suggestions(&self, context: SuggestionContext<'_>) -> Vec<Suggestion> {
        self.parser.parse_for_suggestions(context)
    }
}

struct ParserAdapter<P, S> {
    parse: P,
    suggest: S,
}

impl<T, P, S> CommandArgumentParser<T> for ParserAdapter<P, S>
where
    P: Fn(&mut Reader<'_>) -> Result<T, SyntaxError>,
    S: Fn(SuggestionContext<'_>) -> Vec<Suggestion>,
{
    fn parse_for_commands(&self, reader: &mut Reader<'_>) -> Result<T, SyntaxError> {
        (self.parse)(reader)
    }

    fn parse_for_suggestions(&self, context: SuggestionContext<'_>) -> Vec<Suggestion> {
        (self.suggest)(context)
    }
}

pub struct Grammar<T> {
    rules: Dictionary,
    top: NamedRule<T>,
}

impl<T: 'static> Grammar<T> {
    pub fn new(rules: Dictionary, top: NamedRule<T>) -> Result<Self, Vec<String>> {
        rules.check_all_bound()?;
        rules.get_or_throw(top.name());
        Ok(Self { rules, top })
    }

    pub fn state<'input>(&self, reader: Reader<'input>) -> StringReaderParserState<'input, '_> {
        StringReaderParserState::new(reader, &self.rules)
    }

    pub fn parse(&self, state: &mut StringReaderParserState<'_, '_>) -> Option<Rc<T>> {
        state.parse_top_rule(&self.top)
    }
}

impl<T: Clone + 'static> CommandArgumentParser<T> for Grammar<T> {
    fn parse_for_commands(&self, reader: &mut Reader<'_>) -> Result<T, SyntaxError> {
        let mut state = self.state(*reader);
        let result = self.parse(&mut state);
        *reader = *state.input();
        if let Some(value) = result {
            return Ok((*value).clone());
        }
        for entry in state.errors().entries() {
            match &entry.reason {
                ErrorReason::Delayed(error) => {
                    return Err(error.create(reader.input(), entry.cursor));
                }
                ErrorReason::Syntax(error) => return Err(error.clone()),
                ErrorReason::Message(_) => {}
            }
        }
        let messages = state
            .errors()
            .entries()
            .iter()
            .filter_map(|entry| match &entry.reason {
                ErrorReason::Message(message) => Some(message.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        Err(reader.error(
            "packrat.failed_to_parse",
            messages.into_iter().map(str::to_owned).collect(),
        ))
    }

    fn parse_for_suggestions(&self, context: SuggestionContext<'_>) -> Vec<Suggestion> {
        let mut reader = Reader::new(context.input);
        reader.reset(context.start);
        let mut state = self.state(reader);
        self.parse(&mut state);
        let entries = state.errors().entries();
        let Some(first) = entries.first() else {
            return Vec::new();
        };
        let context = SuggestionContext {
            start: first.offset,
            ..context
        };
        let prefix = context.remaining().to_lowercase();
        let mut suggestions = Vec::new();
        for entry in entries {
            let resource = matches!(entry.suggestions, SuggestionSupplier::Resources(_));
            for value in entry.suggestions.possible_values(&state) {
                let lower = value.to_lowercase();
                let matched = if resource && !prefix.contains(':') {
                    let (namespace, path) = lower.split_once(':').unwrap_or(("minecraft", &lower));
                    matches_substring(&prefix, namespace) || matches_substring(&prefix, path)
                } else {
                    matches_substring(&prefix, &lower)
                };
                if matched && let Some(suggestion) = context.suggest(value, None) {
                    suggestions.push(suggestion);
                }
            }
        }
        suggestions.sort_by_cached_key(|suggestion| {
            (suggestion.text.to_lowercase(), suggestion.text.clone())
        });
        suggestions.dedup();
        suggestions
    }
}

fn matches_substring(prefix: &str, value: &str) -> bool {
    value.starts_with(prefix)
        || value
            .match_indices(['.', '_', '/'])
            .any(|(offset, _)| value[offset + 1..].starts_with(prefix))
}

pub struct ParserBasedArgument<P, T> {
    parser: P,
    value: std::marker::PhantomData<fn() -> T>,
}

impl<P: CommandArgumentParser<T>, T> ParserBasedArgument<P, T> {
    pub fn new(parser: P) -> Self {
        Self {
            parser,
            value: std::marker::PhantomData,
        }
    }

    pub fn list_suggestions(&self, context: SuggestionContext<'_>) -> Vec<Suggestion> {
        self.parser.parse_for_suggestions(context)
    }
}

impl<P: CommandArgumentParser<T>, T> Argument for ParserBasedArgument<P, T> {
    type Output = T;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<T, SyntaxError> {
        self.parser.parse_for_commands(reader)
    }
}

pub struct StringReaderTerms;

impl StringReaderTerms {
    pub fn create_reader(contents: &str, cursor: usize) -> Reader<'_> {
        let mut reader = Reader::new(contents);
        let mut units = 0;
        while units < cursor {
            let ch = reader.read().expect("UTF-16 cursor exceeds input length");
            units += ch.len_utf16();
        }
        assert_eq!(units, cursor, "UTF-16 cursor splits a Unicode scalar");
        reader
    }

    pub fn word(value: impl Into<String>) -> Term {
        let value = value.into();
        Self::terminal(vec![value.clone()], move |reader| {
            reader.read_unquoted() == value
        })
    }

    pub fn character(value: char) -> Term {
        Self::characters_matching([value], move |ch| ch == value)
    }

    pub fn characters(first: char, second: char) -> Term {
        Self::characters_matching([first, second], move |ch| ch == first || ch == second)
    }

    pub fn characters_matching(
        values: impl IntoIterator<Item = char>,
        matches: impl Fn(char) -> bool + 'static,
    ) -> Term {
        Self::terminal(
            values.into_iter().map(|ch| ch.to_string()).collect(),
            move |reader| reader.read().is_some_and(&matches),
        )
    }

    fn terminal(values: Vec<String>, matches: impl Fn(&mut Reader<'_>) -> bool + 'static) -> Term {
        let error = DelayedException::new("reader.literal_incorrect", vec![values.join("|")]);
        let suggestions = SuggestionSupplier::Values(Rc::new(move |_| values.clone()));
        Term::new(move |state, _| {
            state.input_mut().skip_whitespace();
            let start = state.mark();
            if matches(state.input_mut()) {
                true
            } else {
                state.store(start, suggestions.clone(), error.clone());
                false
            }
        })
    }
}

pub struct GreedyPatternParseRule<P> {
    /// Anchored match function returning the UTF-8 end offset in the supplied region.
    pub match_prefix: P,
    pub error: DelayedException,
}

impl<P: Fn(&str) -> Option<usize>> Rule<String> for GreedyPatternParseRule<P> {
    fn parse(&self, state: &mut ParseState<'_, '_>) -> Option<String> {
        let remaining = state.input().remaining();
        let start = state.mark();
        if let Some(value) = (self.match_prefix)(remaining).and_then(|end| remaining.get(..end)) {
            state.restore(start + value.len());
            Some(value.into())
        } else {
            state.store(start, SuggestionSupplier::Empty, self.error.clone());
            None
        }
    }
}

pub struct GreedyPredicateParseRule<P> {
    pub min_size: usize,
    pub max_size: usize,
    pub accepts: P,
    pub error: DelayedException,
}

impl<P: Fn(char) -> bool> Rule<String> for GreedyPredicateParseRule<P> {
    fn parse(&self, state: &mut ParseState<'_, '_>) -> Option<String> {
        let remaining = state.input().remaining();
        let start = state.mark();
        let mut end = 0;
        let mut units = 0;
        for ch in remaining.chars() {
            if units + ch.len_utf16() > self.max_size || !(self.accepts)(ch) {
                break;
            }
            units += ch.len_utf16();
            end += ch.len_utf8();
        }
        if units < self.min_size {
            state.store(start, SuggestionSupplier::Empty, self.error.clone());
            return None;
        }
        state.restore(start + end);
        Some(remaining[..end].into())
    }
}

pub struct NumberRunParseRule<P> {
    pub accepts: P,
    pub no_value: DelayedException,
    pub invalid_underscore: DelayedException,
}

impl<P: Fn(char) -> bool> Rule<String> for NumberRunParseRule<P> {
    fn parse(&self, state: &mut ParseState<'_, '_>) -> Option<String> {
        state.input_mut().skip_whitespace();
        let start = state.mark();
        let run = state.input_mut().take_while(&self.accepts);
        let error = if run.is_empty() {
            &self.no_value
        } else if run.starts_with('_') || run.ends_with('_') {
            &self.invalid_underscore
        } else {
            return Some(run.into());
        };
        state.restore(start);
        state.store(start, SuggestionSupplier::Empty, error.clone());
        None
    }
}

pub struct IdentifierParseRule;

impl Rule<String> for IdentifierParseRule {
    fn parse(&self, state: &mut ParseState<'_, '_>) -> Option<String> {
        IdentifierArgument::read_nonempty(state.input_mut()).ok()
    }
}

pub struct UnquotedStringParseRule {
    pub min_size: usize,
    pub error: DelayedException,
}

impl Rule<String> for UnquotedStringParseRule {
    fn parse(&self, state: &mut ParseState<'_, '_>) -> Option<String> {
        state.input_mut().skip_whitespace();
        let start = state.mark();
        let value = state.input_mut().read_unquoted();
        if value.len() < self.min_size {
            state.store(start, SuggestionSupplier::Empty, self.error.clone());
            None
        } else {
            Some(value.into())
        }
    }
}

pub struct TagParseRule;

impl TagParseRule {
    /// Bind a tag parser for a different value representation.
    pub fn with_parser<A: Argument>(parser: A) -> impl Rule<A::Output> {
        move |state: &mut ParseState<'_, '_>| {
            state.input_mut().skip_whitespace();
            let start = state.mark();
            match parser.parse(state.input_mut()) {
                Ok(tag) => Some(tag),
                Err(error) => {
                    state.store(start, SuggestionSupplier::Empty, error);
                    None
                }
            }
        }
    }
}

impl Rule<Tag> for TagParseRule {
    fn parse(&self, state: &mut ParseState<'_, '_>) -> Option<Tag> {
        Self::with_parser(NbtTagArgument).parse(state)
    }
}

#[derive(Clone)]
pub struct ResourceSuggestion(pub Rc<dyn Fn() -> Vec<String>>);

impl ResourceSuggestion {
    pub fn possible_resources(&self) -> Vec<String> {
        (self.0)()
    }
}

pub struct ResourceLookupRule<C, F> {
    pub id_parser: NamedRule<String>,
    pub context: C,
    pub validate_element: F,
    pub resources: ResourceSuggestion,
}

impl<C, F, V, E: Into<ErrorReason>> Rule<V> for ResourceLookupRule<C, F>
where
    F: Fn(&C, &Reader<'_>, &str) -> Result<V, E>,
{
    fn parse(&self, state: &mut ParseState<'_, '_>) -> Option<V> {
        state.input_mut().skip_whitespace();
        let mark = state.mark();
        let reason: ErrorReason = if let Some(id) = state.parse(&self.id_parser) {
            match (self.validate_element)(&self.context, state.input(), &id) {
                Ok(value) => return Some(value),
                Err(error) => error.into(),
            }
        } else {
            DelayedException::new("argument.id.invalid", vec![]).into()
        };
        state.store(
            mark,
            SuggestionSupplier::Resources(self.resources.0.clone()),
            reason,
        );
        None
    }
}
