//! Brigadier command trees, parsing, dispatch, and completions.
mod suggestion;
pub use suggestion::{IntegerSuggestion, StringRange, Suggestion, Suggestions};

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

pub const CONTEXT_AMOUNT: usize = 10;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyntaxKind {
    UnknownCommand,
    UnknownArgument,
    ExpectedSeparator,
    IncorrectLiteral,
    InvalidArgument,
    NonRecoverable,
    CommandFailed,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommandSyntaxException {
    pub kind: SyntaxKind,
    pub raw_message: String,
    pub input: Option<String>,
    pub cursor: Option<isize>,
}

impl CommandSyntaxException {
    pub fn new(kind: SyntaxKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            raw_message: message.into(),
            input: None,
            cursor: None,
        }
    }

    pub fn with_context(mut self, input: &str, cursor: isize) -> Self {
        self.input = Some(input.to_owned());
        self.cursor = Some(cursor);
        self
    }

    /// Preserves surrogate code units if the cursor or context window splits a pair.
    pub fn context_utf16(&self) -> Option<Vec<u16>> {
        let cursor = usize::try_from(self.cursor?).ok()?;
        let input: Vec<_> = self.input.as_deref()?.encode_utf16().collect();
        let cursor = cursor.min(input.len());
        let begin = cursor.saturating_sub(CONTEXT_AMOUNT);
        let mut context = Vec::new();
        if begin > 0 {
            context.extend("...".encode_utf16());
        }
        context.extend_from_slice(&input[begin..cursor]);
        context.extend("<--[HERE]".encode_utf16());
        Some(context)
    }

    pub fn get_context(&self) -> Option<String> {
        self.context_utf16()
            .map(|context| String::from_utf16_lossy(&context))
    }

    pub fn context(&self) -> Option<String> {
        self.get_context()
    }
}

impl fmt::Display for CommandSyntaxException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.raw_message)?;
        if let (Some(cursor), Some(context)) = (self.cursor, self.context()) {
            write!(f, " at position {cursor}: {context}")?;
        }
        Ok(())
    }
}
impl std::error::Error for CommandSyntaxException {}

fn units(input: &str, byte: usize) -> usize {
    input[..byte].encode_utf16().count()
}

fn byte_at(input: &str, cursor: usize) -> Option<usize> {
    let mut start = 0;
    for (byte, ch) in input.char_indices() {
        if start == cursor {
            return Some(byte);
        }
        start += ch.len_utf16();
        if start > cursor {
            return None;
        }
    }
    (start == cursor).then_some(input.len())
}

fn syntax(
    kind: SyntaxKind,
    message: impl Into<String>,
    input: &str,
    byte: usize,
) -> CommandSyntaxException {
    CommandSyntaxException::new(kind, message).with_context(input, units(input, byte) as isize)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LiteralCommandNode {
    literal: String,
    lowercase: String,
}

impl LiteralCommandNode {
    pub fn new(literal: impl Into<String>) -> Self {
        let literal = literal.into();
        let lowercase = literal.to_lowercase();
        Self { literal, lowercase }
    }

    pub fn literal(&self) -> &str {
        &self.literal
    }

    /// Parses at a UTF-16 cursor and returns the ending UTF-16 cursor.
    pub fn parse(&self, input: &str, start: usize) -> Result<usize, CommandSyntaxException> {
        let byte = byte_at(input, start)
            .ok_or_else(|| self.incorrect_literal().with_context(input, start as isize))?;
        self.parse_bytes(input, byte).map(|end| units(input, end))
    }

    fn incorrect_literal(&self) -> CommandSyntaxException {
        CommandSyntaxException::new(
            SyntaxKind::IncorrectLiteral,
            format!("Expected literal {}", self.literal),
        )
    }

    fn parse_bytes(&self, input: &str, start: usize) -> Result<usize, CommandSyntaxException> {
        let remaining = &input[start..];
        match literal_end(remaining, &self.literal)
            .or_else(|| literal_end(remaining, self.literal.strip_prefix("minecraft:")?))
        {
            Some(length) => Ok(start + length),
            None => Err(self
                .incorrect_literal()
                .with_context(input, units(input, start) as isize)),
        }
    }

    pub fn is_valid_input(&self, input: &str) -> bool {
        literal_end(input, &self.literal).is_some()
    }

    fn suggest(
        &self,
        remaining: &[u16],
        remaining_lowercase: &[u16],
        range: StringRange,
    ) -> Option<Suggestion> {
        (!self.literal.encode_utf16().eq(remaining.iter().copied())
            && self
                .lowercase
                .encode_utf16()
                .take(remaining_lowercase.len())
                .eq(remaining_lowercase.iter().copied()))
        .then(|| Suggestion::new(range, &self.literal, None))
    }
}

fn literal_end(input: &str, literal: &str) -> Option<usize> {
    let suffix = input.strip_prefix(literal)?;
    (suffix.is_empty() || suffix.starts_with(' ')).then_some(literal.len())
}

#[derive(Clone, Debug, PartialEq)]
pub enum ArgumentValue {
    String(String),
    Integer(i32),
    Float(f64),
    Bool(bool),
}

pub struct CommandContext<'a, S> {
    pub source: &'a S,
    pub input: &'a str,
    pub arguments: &'a BTreeMap<String, ArgumentValue>,
    pub range: StringRange,
}

type Command<S> = Arc<dyn Fn(&CommandContext<'_, S>) -> Result<i32, CommandSyntaxException>>;
type Requirement<S> = Arc<dyn Fn(&S) -> bool>;
type Modifier<S> = Arc<dyn Fn(&CommandContext<'_, S>) -> Result<Vec<S>, CommandSyntaxException>>;
type Parser = Arc<dyn Fn(&str) -> Result<(usize, ArgumentValue), CommandSyntaxException>>;
type Completer<S> = Arc<
    dyn Fn(
        &CommandContext<'_, S>,
        &str,
        StringRange,
    ) -> Result<SuggestionOutcome, CommandSyntaxException>,
>;
type Consumer<S> = Box<dyn Fn(&CommandContext<'_, S>, bool, i32)>;

pub enum SuggestionOutcome {
    Ready(Vec<Suggestion>),
    Failed(CommandSyntaxException),
}

enum Kind<S> {
    Root,
    Literal(LiteralCommandNode),
    Argument {
        parser: Parser,
        examples: Vec<String>,
        suggest: Option<Completer<S>>,
    },
}

struct Redirect<S> {
    target: Option<Vec<String>>,
    modifier: Option<Modifier<S>>,
    forks: bool,
}

impl<S> Clone for Redirect<S> {
    fn clone(&self) -> Self {
        Self {
            target: self.target.clone(),
            modifier: self.modifier.clone(),
            forks: self.forks,
        }
    }
}

pub struct CommandNode<S> {
    name: String,
    kind: Kind<S>,
    children: Vec<CommandNode<S>>,
    command: Option<Command<S>>,
    pub requirement: Requirement<S>,
    redirect: Option<Redirect<S>>,
}

impl<S> CommandNode<S> {
    pub fn root() -> Self {
        Self::new(String::new(), Kind::Root)
    }

    fn new(name: String, kind: Kind<S>) -> Self {
        Self {
            name,
            kind,
            children: Vec::new(),
            command: None,
            requirement: Arc::new(|_| true),
            redirect: None,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn can_use(&self, source: &S) -> bool {
        (self.requirement)(source)
    }
    pub fn children(&self) -> &[Self] {
        &self.children
    }
    pub fn child(&self, name: &str) -> Option<&Self> {
        self.children.iter().find(|child| child.name == name)
    }
    pub fn child_mut(&mut self, name: &str) -> Option<&mut Self> {
        self.children.iter_mut().find(|child| child.name == name)
    }
    pub fn clear_all(&mut self) {
        self.children.clear();
    }
    pub fn remove_command(&mut self, name: &str) -> Option<Self> {
        let index = self.children.iter().position(|child| child.name == name)?;
        Some(self.children.remove(index))
    }

    pub fn add_child(&mut self, node: Self) -> Result<(), BuildError> {
        if matches!(node.kind, Kind::Root) {
            return Err(BuildError::RootChild);
        }
        if let Some(child) = self.child_mut(&node.name) {
            if node.command.is_some() {
                child.command = node.command;
            }
            for grandchild in node.children {
                child.add_child(grandchild)?;
            }
        } else {
            self.children.push(node);
        }
        Ok(())
    }

    pub fn is_fork(&self) -> bool {
        self.redirect
            .as_ref()
            .is_some_and(|redirect| redirect.forks)
    }
    pub fn redirect_path(&self) -> Option<&[String]> {
        self.redirect
            .as_ref()
            .and_then(|redirect| redirect.target.as_deref())
    }
    pub fn is_executable(&self) -> bool {
        self.command.is_some()
    }
    pub fn compare(&self, other: &Self) -> Ordering {
        (!matches!(self.kind, Kind::Literal(_)))
            .cmp(&!matches!(other.kind, Kind::Literal(_)))
            .then_with(|| self.name.encode_utf16().cmp(other.name.encode_utf16()))
    }
    pub fn usage_text(&self) -> String {
        if matches!(self.kind, Kind::Argument { .. }) {
            format!("<{}>", self.name)
        } else {
            self.name.clone()
        }
    }

    fn copy_without_children(&self) -> Self {
        let kind = match &self.kind {
            Kind::Root => Kind::Root,
            Kind::Literal(literal) => Kind::Literal(literal.clone()),
            Kind::Argument {
                parser,
                examples,
                suggest,
            } => Kind::Argument {
                parser: parser.clone(),
                examples: examples.clone(),
                suggest: suggest.clone(),
            },
        };
        let mut node = Self::new(self.name.clone(), kind);
        node.command.clone_from(&self.command);
        node.requirement.clone_from(&self.requirement);
        node.redirect.clone_from(&self.redirect);
        node
    }

    fn copy_tree(&self) -> Self {
        let mut node = self.copy_without_children();
        node.children = self.children.iter().map(Self::copy_tree).collect();
        node
    }

    pub fn create_builder(&self) -> Result<ArgumentBuilder<S>, BuildError> {
        if matches!(self.kind, Kind::Root) {
            return Err(BuildError::RootChild);
        }
        Ok(ArgumentBuilder(self.copy_without_children()))
    }

    fn valid_input(&self, input: &str) -> bool {
        match &self.kind {
            Kind::Literal(literal) => literal.is_valid_input(input),
            Kind::Argument { parser, .. } => parser(input).is_ok_and(|(length, _)| {
                input
                    .get(length..)
                    .is_some_and(|tail| tail.is_empty() || tail.starts_with(' '))
            }),
            Kind::Root => false,
        }
    }

    fn relevant(&self, remaining: &str, prefer_minecraft: impl FnOnce(&str) -> bool) -> Vec<&Self> {
        let token = remaining.split(' ').next().unwrap_or_default();
        let literal = |name: &str| {
            self.child(name)
                .filter(|node| matches!(node.kind, Kind::Literal(_)))
        };
        if self
            .children
            .iter()
            .any(|node| matches!(node.kind, Kind::Literal(_)))
            && prefer_minecraft(token)
            && !token.contains(':')
            && let Some(node) = literal(&format!("minecraft:{token}"))
        {
            return vec![node];
        }
        if let Some(node) = literal(token) {
            return vec![node];
        }
        self.children
            .iter()
            .filter(|child| matches!(child.kind, Kind::Argument { .. }))
            .collect()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BuildError {
    RedirectHasChildren,
    RootChild,
    ExpectedLiteral,
}

pub struct ArgumentBuilder<S>(CommandNode<S>);

impl<S> ArgumentBuilder<S> {
    pub fn literal(literal: impl Into<String>) -> Self {
        let literal = LiteralCommandNode::new(literal);
        Self(CommandNode::new(
            literal.literal.clone(),
            Kind::Literal(literal),
        ))
    }

    pub fn argument(
        name: impl Into<String>,
        examples: Vec<String>,
        parser: impl Fn(&str) -> Result<(usize, ArgumentValue), CommandSyntaxException> + 'static,
    ) -> Self {
        Self(CommandNode::new(
            name.into(),
            Kind::Argument {
                parser: Arc::new(parser),
                examples,
                suggest: None,
            },
        ))
    }

    pub fn then(self, child: Self) -> Result<Self, BuildError> {
        self.then_node(child.build())
    }
    pub fn then_node(mut self, child: CommandNode<S>) -> Result<Self, BuildError> {
        if self.0.redirect_path().is_some() {
            return Err(BuildError::RedirectHasChildren);
        }
        self.0.add_child(child)?;
        Ok(self)
    }

    pub fn executes(
        mut self,
        command: impl Fn(&CommandContext<'_, S>) -> Result<i32, CommandSyntaxException> + 'static,
    ) -> Self {
        self.0.command = Some(Arc::new(command));
        self
    }

    pub fn requires(mut self, requirement: impl Fn(&S) -> bool + 'static) -> Self {
        self.0.requirement = Arc::new(requirement);
        self
    }

    pub fn suggests(
        self,
        suggest: impl Fn(
            &CommandContext<'_, S>,
            &str,
            StringRange,
        ) -> Result<Vec<Suggestion>, CommandSyntaxException>
        + 'static,
    ) -> Self {
        self.suggests_with_outcome(move |context, prefix, range| {
            suggest(context, prefix, range).map(SuggestionOutcome::Ready)
        })
    }

    /// A syntax error from the provider is skipped. A failed outcome propagates
    /// through `try_completions`, like an exceptional Java completion future.
    pub fn suggests_with_outcome(
        mut self,
        suggest: impl Fn(
            &CommandContext<'_, S>,
            &str,
            StringRange,
        ) -> Result<SuggestionOutcome, CommandSyntaxException>
        + 'static,
    ) -> Self {
        if let Kind::Argument {
            suggest: provider, ..
        } = &mut self.0.kind
        {
            *provider = Some(Arc::new(suggest));
        }
        self
    }

    pub fn redirect(self, target: Vec<String>) -> Result<Self, BuildError> {
        self.forward(target, None, false)
    }

    pub fn redirect_with(
        self,
        target: Vec<String>,
        modifier: impl Fn(&CommandContext<'_, S>) -> Result<S, CommandSyntaxException> + 'static,
    ) -> Result<Self, BuildError> {
        self.forward(
            target,
            Some(Arc::new(move |context| {
                modifier(context).map(|source| vec![source])
            })),
            false,
        )
    }

    pub fn fork(
        self,
        target: Vec<String>,
        modifier: impl Fn(&CommandContext<'_, S>) -> Result<Vec<S>, CommandSyntaxException> + 'static,
    ) -> Result<Self, BuildError> {
        self.forward(target, Some(Arc::new(modifier)), true)
    }

    pub fn forward(
        self,
        target: Vec<String>,
        modifier: Option<Modifier<S>>,
        forks: bool,
    ) -> Result<Self, BuildError> {
        self.forward_to(Some(target), modifier, forks)
    }

    pub fn forward_to(
        mut self,
        target: Option<Vec<String>>,
        modifier: Option<Modifier<S>>,
        forks: bool,
    ) -> Result<Self, BuildError> {
        if !self.0.children.is_empty() {
            return Err(BuildError::RedirectHasChildren);
        }
        self.0.redirect = Some(Redirect {
            target,
            modifier,
            forks,
        });
        Ok(self)
    }

    pub fn build(self) -> CommandNode<S> {
        self.0
    }
}

struct Matched<'a, S> {
    node: &'a CommandNode<S>,
    start: usize,
    end: usize,
    value: Option<ArgumentValue>,
    forwarded: Option<&'a CommandNode<S>>,
}

pub struct ParseResults<'a, S> {
    pub input: &'a str,
    pub source: &'a S,
    start: usize,
    cursor: usize,
    pub errors: Vec<(&'a CommandNode<S>, CommandSyntaxException)>,
    matches: Vec<Matched<'a, S>>,
}

impl<S> ParseResults<'_, S> {
    pub fn cursor(&self) -> usize {
        units(self.input, self.cursor)
    }

    pub fn remaining(&self) -> &str {
        &self.input[self.cursor..]
    }
}

enum ExecutionSource<'a, S> {
    Original(&'a S),
    Modified(S),
}

impl<S> AsRef<S> for ExecutionSource<'_, S> {
    fn as_ref(&self) -> &S {
        match self {
            Self::Original(source) => source,
            Self::Modified(source) => source,
        }
    }
}

type NamespacePreference<S> = Box<dyn Fn(&S, &str) -> bool>;

pub struct CommandDispatcher<S> {
    root: CommandNode<S>,
    merged_registration: Option<CommandNode<S>>,
    consumer: Consumer<S>,
    prefer_minecraft: NamespacePreference<S>,
}

impl<S> Default for CommandDispatcher<S> {
    fn default() -> Self {
        Self::new(CommandNode::root())
    }
}

impl<S> CommandDispatcher<S> {
    pub fn new(root: CommandNode<S>) -> Self {
        Self {
            root,
            merged_registration: None,
            consumer: Box::new(|_, _, _| {}),
            prefer_minecraft: Box::new(|_, _| false),
        }
    }

    pub fn root(&self) -> &CommandNode<S> {
        &self.root
    }
    pub fn root_mut(&mut self) -> &mut CommandNode<S> {
        &mut self.root
    }
    pub fn set_consumer(&mut self, consumer: impl Fn(&CommandContext<'_, S>, bool, i32) + 'static) {
        self.consumer = Box::new(consumer);
    }

    /// Supply Canvas's function or command-block override policy for the source.
    pub fn set_minecraft_preference(&mut self, prefer: impl Fn(&S, &str) -> bool + 'static) {
        self.prefer_minecraft = Box::new(prefer);
    }

    pub fn register(&mut self, builder: ArgumentBuilder<S>) -> Result<&CommandNode<S>, BuildError> {
        let node = builder.build();
        if !matches!(node.kind, Kind::Literal(_)) {
            return Err(BuildError::ExpectedLiteral);
        }
        let name = node.name.clone();
        if self.root.child(&name).is_some() {
            self.root.add_child(node.copy_tree())?;
            // Java returns the incoming registration when an existing node absorbs it.
            return Ok(self.merged_registration.insert(node));
        }
        self.merged_registration = None;
        self.root.add_child(node)?;
        Ok(self.root.child(&name).unwrap())
    }

    pub fn find_node<'a, 'p>(
        &'a self,
        path: impl IntoIterator<Item = &'p str>,
    ) -> Option<&'a CommandNode<S>> {
        path.into_iter().try_fold(&self.root, CommandNode::child)
    }

    pub fn path<'a>(&'a self, target: &CommandNode<S>) -> Option<Vec<&'a str>> {
        fn walk<'a, S>(
            node: &'a CommandNode<S>,
            target: &CommandNode<S>,
            path: &mut Vec<&'a str>,
        ) -> bool {
            if std::ptr::eq(node, target) {
                return true;
            }
            for child in &node.children {
                path.push(child.name());
                if walk(child, target, path) {
                    return true;
                }
                path.pop();
            }
            false
        }
        let mut path = Vec::new();
        walk(&self.root, target, &mut path).then_some(path)
    }

    pub fn get_path<'a>(&'a self, target: &CommandNode<S>) -> Vec<&'a str> {
        self.path(target).unwrap_or_default()
    }

    pub fn parse<'a>(&'a self, input: &'a str, source: &'a S) -> ParseResults<'a, S> {
        self.parse_bytes(input, source, 0)
    }

    pub fn parse_from<'a>(
        &'a self,
        input: &'a str,
        source: &'a S,
        cursor: usize,
    ) -> Option<ParseResults<'a, S>> {
        Some(self.parse_bytes(input, source, byte_at(input, cursor)?))
    }

    fn parse_bytes<'a>(
        &'a self,
        input: &'a str,
        source: &'a S,
        start: usize,
    ) -> ParseResults<'a, S> {
        let mut parse = self.parse_nodes(&self.root, input, source, start);
        parse.start = start;
        parse
    }

    fn parse_nodes<'a>(
        &'a self,
        parent: &'a CommandNode<S>,
        input: &'a str,
        source: &'a S,
        cursor: usize,
    ) -> ParseResults<'a, S> {
        let remaining = &input[cursor..];
        let fallback = |errors| ParseResults {
            input,
            source,
            start: cursor,
            cursor,
            errors,
            matches: Vec::new(),
        };
        let mut errors = Vec::new();
        let mut best = None;
        for child in parent.relevant(remaining, |name| (self.prefer_minecraft)(source, name)) {
            if !child.can_use(source) {
                continue;
            }
            let parsed = match &child.kind {
                Kind::Literal(literal) => literal.parse_bytes(input, cursor).map(|end| (end, None)),
                Kind::Argument { parser, .. } => {
                    catch_unwind(AssertUnwindSafe(|| parser(remaining)))
                        .unwrap_or_else(|panic| {
                            let message = panic
                                .downcast_ref::<String>()
                                .map(String::as_str)
                                .or_else(|| panic.downcast_ref::<&str>().copied())
                                .unwrap_or("argument parser panicked");
                            Err(CommandSyntaxException::new(
                                SyntaxKind::InvalidArgument,
                                format!("Could not parse command: {message}"),
                            ))
                        })
                        .and_then(|(length, value)| {
                            if remaining.get(length..).is_none() {
                                return Err(CommandSyntaxException::new(
                                    SyntaxKind::InvalidArgument,
                                    "Invalid argument length",
                                ));
                            }
                            Ok((cursor + length, Some(value)))
                        })
                        .map_err(|error| {
                            let local = error.cursor.unwrap_or_default();
                            if local < 0 {
                                error
                            } else {
                                error.with_context(
                                    input,
                                    (units(input, cursor) as isize).saturating_add(local),
                                )
                            }
                        })
                }
                Kind::Root => unreachable!(),
            }
            .and_then(|(end, value)| {
                if end == input.len() || input.as_bytes()[end] == b' ' {
                    Ok((end, value))
                } else {
                    Err(syntax(
                        SyntaxKind::ExpectedSeparator,
                        "Expected whitespace to end one argument, but found trailing data",
                        input,
                        end,
                    ))
                }
            });
            let (end, value) = match parsed {
                Ok(value) => value,
                Err(error) => {
                    let terminal = error.kind == SyntaxKind::NonRecoverable;
                    errors.push((child, error));
                    if terminal {
                        return fallback(errors);
                    }
                    continue;
                }
            };
            let redirect = child
                .redirect_path()
                .and_then(|path| self.find_node(path.iter().map(String::as_str)));
            let forwarded = redirect.filter(|_| end < input.len());
            let mut option = if input.len() - end >= if redirect.is_some() { 1 } else { 2 } {
                self.parse_nodes(redirect.unwrap_or(child), input, source, end + 1)
            } else {
                ParseResults {
                    input,
                    source,
                    start: cursor,
                    cursor: end,
                    errors: Vec::new(),
                    matches: Vec::new(),
                }
            };
            option.matches.insert(
                0,
                Matched {
                    node: child,
                    start: cursor,
                    end,
                    value,
                    forwarded,
                },
            );
            if forwarded.is_some() {
                return option;
            }
            let rank = |result: &ParseResults<'_, S>| {
                (result.cursor != input.len(), !result.errors.is_empty())
            };
            if best
                .as_ref()
                .is_none_or(|previous| rank(&option) < rank(previous))
            {
                best = Some(option);
            }
        }
        best.unwrap_or_else(|| fallback(errors))
    }

    pub fn execute(&self, input: &str, source: &S) -> Result<i32, CommandSyntaxException> {
        self.execute_parsed(&self.parse(input, source))
    }

    pub fn execute_parsed(
        &self,
        parse: &ParseResults<'_, S>,
    ) -> Result<i32, CommandSyntaxException> {
        let input = parse.input;
        if parse.cursor < input.len() {
            if let [(_, error)] = parse.errors.as_slice() {
                return Err(error.clone());
            }
            let original_end = parse
                .matches
                .iter()
                .find(|matched| matched.forwarded.is_some())
                .or_else(|| parse.matches.last())
                .map_or(parse.start, |matched| matched.end);
            return Err(if parse.start == original_end {
                syntax(
                    SyntaxKind::UnknownCommand,
                    "Unknown command",
                    input,
                    parse.cursor,
                )
            } else {
                syntax(
                    SyntaxKind::UnknownArgument,
                    "Incorrect argument for command",
                    input,
                    parse.cursor,
                )
            });
        }
        let unknown = || {
            syntax(
                SyntaxKind::UnknownCommand,
                "Unknown command",
                input,
                parse.cursor,
            )
        };
        let Some(command) = parse
            .matches
            .last()
            .filter(|matched| matched.forwarded.is_none())
            .and_then(|matched| matched.node.command.as_ref())
        else {
            let original = parse
                .matches
                .split_inclusive(|matched| matched.forwarded.is_some())
                .next()
                .unwrap_or_default();
            let args = arguments(original);
            (self.consumer)(
                &CommandContext {
                    source: parse.source,
                    input,
                    arguments: &args,
                    range: match_range(input, original, parse.start),
                },
                false,
                0,
            );
            return Err(unknown());
        };
        let mut sources = vec![ExecutionSource::Original(parse.source)];
        let mut forked = false;
        let mut segment = 0;
        for (index, matched) in parse
            .matches
            .iter()
            .enumerate()
            .take(parse.matches.len() - 1)
        {
            let Some(redirect) = matched
                .node
                .redirect
                .as_ref()
                .filter(|_| matched.forwarded.is_some())
            else {
                continue;
            };
            forked |= redirect.forks;
            if let Some(modifier) = &redirect.modifier {
                let args = arguments(&parse.matches[segment..=index]);
                let range = match_range(input, &parse.matches[segment..=index], parse.start);
                let mut next = Vec::new();
                for source in sources {
                    let context = CommandContext {
                        source: source.as_ref(),
                        input,
                        arguments: &args,
                        range,
                    };
                    match modifier(&context) {
                        Ok(values) => {
                            next.extend(values.into_iter().map(ExecutionSource::Modified))
                        }
                        Err(error) => {
                            (self.consumer)(&context, false, 0);
                            if !forked {
                                return Err(error);
                            }
                        }
                    }
                }
                sources = next;
            }
            segment = index + 1;
        }
        let args = arguments(&parse.matches[segment..]);
        let range = match_range(input, &parse.matches[segment..], parse.start);
        let mut result: i32 = 0;
        for source in sources {
            let context = CommandContext {
                source: source.as_ref(),
                input,
                arguments: &args,
                range,
            };
            match command(&context) {
                Ok(value) => {
                    (self.consumer)(&context, true, value);
                    result = result.wrapping_add(if forked { 1 } else { value });
                }
                Err(error) => {
                    (self.consumer)(&context, false, 0);
                    if !forked {
                        return Err(error);
                    }
                }
            }
        }
        Ok(result)
    }

    /// Returns completions at the given UTF-16 cursor offset.
    pub fn completions(&self, parse: &ParseResults<'_, S>, cursor: usize) -> Option<Suggestions> {
        self.try_completions(parse, cursor).ok().flatten()
    }

    pub fn try_completions(
        &self,
        parse: &ParseResults<'_, S>,
        cursor: usize,
    ) -> Result<Option<Suggestions>, CommandSyntaxException> {
        let input = parse.input;
        let full: Vec<_> = input.encode_utf16().collect();
        let Some(truncated) = full.get(..cursor) else {
            return Ok(None);
        };
        let mut parent = &self.root;
        let mut segment_start = parse.start;
        if cursor < units(input, segment_start) {
            return Ok(None);
        }
        let mut matches = parse.matches.as_slice();
        let segment = loop {
            let end = matches
                .iter()
                .position(|matched| matched.forwarded.is_some())
                .map_or(matches.len(), |index| index + 1);
            let (segment, tail) = matches.split_at(end);
            if let Some(last) = segment.last()
                && let Some(target) = last.forwarded
                && cursor > units(input, last.end)
            {
                parent = target;
                segment_start = last.end + 1;
                matches = tail;
            } else {
                break segment;
            }
        };

        let mut start = units(input, segment_start);
        for matched in segment {
            if cursor <= units(input, matched.end) {
                start = units(input, matched.start);
                break;
            }
            parent = matched.node;
            start = units(input, matched.end) + 1;
        }
        let start = start.min(cursor);
        let truncated_input = String::from_utf16_lossy(truncated);
        let complete_byte = byte_at(input, cursor);
        let complete_prefix = complete_byte.unwrap_or_else(|| byte_at(input, cursor - 1).unwrap());
        let mut lowercase: Vec<_> = input[..complete_prefix]
            .to_lowercase()
            .encode_utf16()
            .collect();
        if complete_byte.is_none() {
            lowercase.push(truncated[cursor - 1]);
        }
        let range = StringRange::new(start, cursor);
        let args = arguments(segment);
        let context = CommandContext {
            source: parse.source,
            input: &truncated_input,
            arguments: &args,
            range: match_range(input, segment, segment_start),
        };
        let prefix = String::from_utf16_lossy(&truncated[start..]);
        let mut values = Vec::new();
        let mut failure = None;
        for node in &parent.children {
            if !node.can_use(parse.source) {
                continue;
            }
            match &node.kind {
                Kind::Literal(literal) => values.extend(literal.suggest(
                    &truncated[start..],
                    lowercase.get(start..).unwrap_or_default(),
                    range,
                )),
                Kind::Argument {
                    suggest: Some(suggest),
                    ..
                } => match suggest(&context, &prefix, range) {
                    Ok(SuggestionOutcome::Ready(suggestions)) => values.extend(suggestions),
                    Ok(SuggestionOutcome::Failed(error)) => {
                        failure.get_or_insert(error);
                    }
                    Err(_) => {}
                },
                _ => {}
            }
        }
        if let Some(error) = failure {
            Err(error)
        } else {
            Ok(Some(Suggestions::create(input, values)))
        }
    }

    fn redirect_usage(&self, path: &[String]) -> String {
        if path.is_empty() {
            "...".into()
        } else {
            let usage = self
                .find_node(path.iter().map(String::as_str))
                .map(CommandNode::usage_text)
                .unwrap_or_else(|| path.last().unwrap().clone());
            format!("-> {usage}")
        }
    }

    pub fn all_usage(&self, node: &CommandNode<S>, source: Option<&S>) -> Vec<String> {
        fn walk<S>(
            dispatcher: &CommandDispatcher<S>,
            node: &CommandNode<S>,
            source: Option<&S>,
            prefix: &str,
            out: &mut Vec<String>,
        ) {
            if source.is_some_and(|source| !node.can_use(source)) {
                return;
            }
            if node.is_executable() {
                out.push(prefix.into());
            }
            if let Some(path) = node.redirect_path() {
                let prefix = if prefix.is_empty() {
                    node.usage_text()
                } else {
                    prefix.to_owned()
                };
                out.push(format!("{prefix} {}", dispatcher.redirect_usage(path)));
            } else {
                for child in &node.children {
                    let usage = child.usage_text();
                    let next = if prefix.is_empty() {
                        usage
                    } else {
                        format!("{prefix} {usage}")
                    };
                    walk(dispatcher, child, source, &next, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(self, node, source, "", &mut out);
        out
    }

    pub fn smart_usage<'a>(
        &self,
        node: &'a CommandNode<S>,
        source: Option<&S>,
    ) -> Vec<(&'a CommandNode<S>, String)> {
        node.children
            .iter()
            .filter_map(|child| {
                self.smart(child, source, node.is_executable(), false)
                    .map(|usage| (child, usage))
            })
            .collect()
    }

    fn smart(
        &self,
        node: &CommandNode<S>,
        source: Option<&S>,
        optional: bool,
        deep: bool,
    ) -> Option<String> {
        if source.is_some_and(|source| !node.can_use(source)) {
            return None;
        }
        let usage = node.usage_text();
        let usage = if optional {
            format!("[{usage}]")
        } else {
            usage
        };
        if deep {
            return Some(usage);
        }
        if let Some(path) = node.redirect_path() {
            return Some(format!("{usage} {}", self.redirect_usage(path)));
        }
        let children: Vec<_> = node
            .children
            .iter()
            .filter(|child| source.is_none_or(|source| child.can_use(source)))
            .collect();
        let optional = node.is_executable();
        match children.as_slice() {
            [] => Some(usage),
            [child] => self
                .smart(child, source, optional, optional)
                .map_or(Some(usage.clone()), |child| {
                    Some(format!("{usage} {child}"))
                }),
            _ => {
                let mut distinct = Vec::new();
                for child in &children {
                    if let Some(child) = self.smart(child, source, optional, true)
                        && !distinct.contains(&child)
                    {
                        distinct.push(child);
                    }
                }
                let options = if distinct.is_empty() {
                    return Some(usage);
                } else if distinct.len() == 1 {
                    if optional {
                        format!("[{}]", distinct[0])
                    } else {
                        distinct.remove(0)
                    }
                } else {
                    let choices = children
                        .iter()
                        .map(|child| child.usage_text())
                        .collect::<Vec<_>>()
                        .join("|");
                    if optional {
                        format!("[{choices}]")
                    } else {
                        format!("({choices})")
                    }
                };
                Some(format!("{usage} {options}"))
            }
        }
    }

    pub fn find_ambiguities(
        &self,
        mut report: impl FnMut(&CommandNode<S>, &CommandNode<S>, &CommandNode<S>, Vec<String>),
    ) {
        fn visit<S>(
            node: &CommandNode<S>,
            report: &mut impl FnMut(&CommandNode<S>, &CommandNode<S>, &CommandNode<S>, Vec<String>),
        ) {
            for child in &node.children {
                let examples = match &child.kind {
                    Kind::Root => &[],
                    Kind::Literal(literal) => std::slice::from_ref(&literal.literal),
                    Kind::Argument { examples, .. } => examples.as_slice(),
                };
                for sibling in &node.children {
                    if std::ptr::eq(child, sibling) {
                        continue;
                    }
                    let mut matches: Vec<_> = examples
                        .iter()
                        .filter(|input| sibling.valid_input(input))
                        .cloned()
                        .collect();
                    matches.sort();
                    matches.dedup();
                    if !matches.is_empty() {
                        report(node, child, sibling, matches);
                    }
                }
                visit(child, report);
            }
        }
        visit(&self.root, &mut report);
    }
}

fn arguments<S>(matches: &[Matched<'_, S>]) -> BTreeMap<String, ArgumentValue> {
    matches
        .iter()
        .filter_map(|matched| Some((matched.node.name.clone(), matched.value.clone()?)))
        .collect()
}

fn match_range<S>(input: &str, matches: &[Matched<'_, S>], start: usize) -> StringRange {
    matches.first().zip(matches.last()).map_or_else(
        || {
            let start = units(input, start);
            StringRange::new(start, start)
        },
        |(first, last)| StringRange::new(units(input, first.start), units(input, last.end)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn integer(input: &str) -> Result<(usize, ArgumentValue), CommandSyntaxException> {
        let number = input.split(' ').next().unwrap();
        number
            .parse::<i32>()
            .map(|value| (number.len(), ArgumentValue::Integer(value)))
            .map_err(|_| {
                CommandSyntaxException::new(SyntaxKind::InvalidArgument, "Expected integer")
            })
    }

    #[test]
    fn dispatcher_prefers_vanilla_filters_permissions_and_forks() {
        let mut dispatcher = CommandDispatcher::<i32>::default();
        dispatcher.set_minecraft_preference(|source, _| *source == 0);
        dispatcher
            .register(ArgumentBuilder::literal("test").executes(|_| Ok(9)))
            .unwrap();
        let argument =
            ArgumentBuilder::argument("number", vec!["1".into()], integer).executes(|ctx| {
                let ArgumentValue::Integer(number) = ctx.arguments["number"] else {
                    unreachable!()
                };
                Ok(number + ctx.source)
            });
        dispatcher
            .register(
                ArgumentBuilder::literal("minecraft:test")
                    .then(argument)
                    .unwrap(),
            )
            .unwrap();
        dispatcher
            .register(ArgumentBuilder::literal("secret").requires(|source| *source > 3))
            .unwrap();
        dispatcher
            .register(
                ArgumentBuilder::literal("fork")
                    .fork(vec!["minecraft:test".into()], |_| Ok(vec![10, 20]))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(dispatcher.execute("test 4", &0), Ok(4));
        assert_eq!(dispatcher.execute("test", &1), Ok(9));
        assert_eq!(dispatcher.execute("fork 4", &0), Ok(2));
        assert_eq!(
            dispatcher.execute("test nope", &0).unwrap_err().to_string(),
            "Expected integer at position 5: test <--[HERE]"
        );
        assert!(
            dispatcher
                .completions(&dispatcher.parse("s", &0), 1)
                .unwrap()
                .values
                .is_empty()
        );
        assert_eq!(
            dispatcher
                .completions(&dispatcher.parse("s", &4), 1)
                .unwrap()
                .values[0]
                .text,
            "secret"
        );
        assert_eq!(
            dispatcher.path(dispatcher.find_node(["minecraft:test", "number"]).unwrap()),
            Some(vec!["minecraft:test", "number"])
        );
        assert_eq!(
            dispatcher.all_usage(dispatcher.root(), Some(&0)),
            ["test", "minecraft:test <number>", "fork -> minecraft:test"]
        );
    }

    #[test]
    fn nonrecoverable_errors_and_redirect_completion() {
        let mut dispatcher = CommandDispatcher::<()>::default();
        let fatal = ArgumentBuilder::argument("fatal", vec![], |_| {
            Err(CommandSyntaxException::new(
                SyntaxKind::NonRecoverable,
                "invalid tag",
            ))
        });
        let other = ArgumentBuilder::argument("other", vec![], integer).executes(|_| Ok(7));
        dispatcher
            .register(
                ArgumentBuilder::literal("cmd")
                    .then(fatal)
                    .unwrap()
                    .then(other)
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(
            dispatcher.execute("cmd 4", &()).unwrap_err().kind,
            SyntaxKind::NonRecoverable
        );

        let target = ArgumentBuilder::literal("😀")
            .then(ArgumentBuilder::literal("next").executes(|_| Ok(2)))
            .unwrap();
        dispatcher.register(target).unwrap();
        dispatcher
            .register(
                ArgumentBuilder::literal("go")
                    .executes(|_| Ok(1))
                    .redirect(vec!["😀".into()])
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(dispatcher.execute("go", &()), Ok(1));
        assert_eq!(
            dispatcher.execute("go ", &()).unwrap_err().kind,
            SyntaxKind::UnknownCommand
        );
        let parsed = dispatcher.parse("😀 n", &());
        assert_eq!(parsed.cursor(), 3);
        let suggestions = dispatcher.completions(&parsed, 4).unwrap();
        assert_eq!(suggestions.range, StringRange::new(3, 4));
        assert_eq!(
            suggestions.values[0].apply("😀 n").as_deref(),
            Some("😀 next")
        );
    }

    #[test]
    fn literal_boundaries_builder_merge_and_context() {
        let literal = LiteralCommandNode::new("minecraft:test");
        assert_eq!(literal.parse("test more", 0), Ok(4));
        assert!(!literal.is_valid_input("test"));
        assert!(literal.parse("test\t", 0).is_err());
        let error = CommandSyntaxException::new(SyntaxKind::InvalidArgument, "bad")
            .with_context("abcdefghijklm", 50);
        assert_eq!(
            error.to_string(),
            "bad at position 50: ...defghijklm<--[HERE]"
        );
        let mut dispatcher = CommandDispatcher::<()>::default();
        dispatcher
            .register(
                ArgumentBuilder::literal("a")
                    .then(ArgumentBuilder::literal("b").executes(|_| Ok(2)))
                    .unwrap(),
            )
            .unwrap();
        dispatcher
            .register(ArgumentBuilder::literal("a").executes(|_| Ok(1)))
            .unwrap();
        assert_eq!(dispatcher.execute("a", &()), Ok(1));
        assert_eq!(dispatcher.execute("a b", &()), Ok(2));
        assert_eq!(
            dispatcher.smart_usage(dispatcher.root(), None)[0].1,
            "a [b]"
        );
        assert!(matches!(
            ArgumentBuilder::<()>::literal("a")
                .redirect(vec![])
                .unwrap()
                .then(ArgumentBuilder::literal("b")),
            Err(BuildError::RedirectHasChildren)
        ));
    }
    #[test]
    fn syntax_context_preserves_utf16_windows_and_negative_cursors() {
        let error = CommandSyntaxException::new(SyntaxKind::InvalidArgument, "bad");
        let negative = error.clone().with_context("😀", -2);
        assert_eq!(negative.get_context(), None);
        assert_eq!(negative.to_string(), "bad");

        let split = error.with_context("😀abcdefghij", 11);
        let mut expected: Vec<_> = "...".encode_utf16().collect();
        expected.push(0xde00);
        expected.extend("abcdefghi<--[HERE]".encode_utf16());
        assert_eq!(split.context_utf16(), Some(expected));
        assert_eq!(
            split.to_string(),
            "bad at position 11: ...�abcdefghi<--[HERE]"
        );
    }

    #[test]
    fn literal_offsets_and_suggestions_use_case_and_utf16_boundaries() {
        let literal = LiteralCommandNode::new("Go😀");
        assert_eq!(literal.parse("😀Go😀 next", 2), Ok(6));
        assert_eq!(literal.parse("😀go😀", 2).unwrap_err().cursor, Some(2));
        assert!(literal.is_valid_input("Go😀 rest"));
        assert!(!literal.is_valid_input("Go😀\trest"));

        let mut dispatcher = CommandDispatcher::<()>::default();
        dispatcher
            .register(ArgumentBuilder::literal("Go😀"))
            .unwrap();
        let exact = dispatcher.parse("Go😀", &());
        assert!(dispatcher.completions(&exact, 4).unwrap().values.is_empty());
        assert_eq!(
            dispatcher.completions(&exact, 3).unwrap().values[0].range,
            StringRange::new(0, 3)
        );
        let folded = dispatcher.parse("go😀", &());
        assert_eq!(
            dispatcher.completions(&folded, 4).unwrap().values[0].text,
            "Go😀"
        );
        assert!(dispatcher.completions(&folded, 5).is_none());
    }

    #[test]
    fn builder_copy_forward_and_node_merge_preserve_original_metadata() {
        let mut root = CommandNode::<i32>::root();
        assert!(matches!(
            root.add_child(CommandNode::root()),
            Err(BuildError::RootChild)
        ));
        let original = ArgumentBuilder::literal("leaf")
            .requires(|source: &i32| *source > 1)
            .redirect(vec!["target".into()])
            .unwrap()
            .executes(|_| Ok(1));
        root.add_child(original.build()).unwrap();
        root.add_child(
            ArgumentBuilder::argument("leaf", vec![], integer)
                .then(ArgumentBuilder::literal("merged"))
                .unwrap()
                .build(),
        )
        .unwrap();
        let leaf = root.child("leaf").unwrap();
        assert!(matches!(leaf.kind, Kind::Literal(_)));
        assert!(leaf.is_executable());
        assert!(!leaf.can_use(&1));
        assert!(leaf.child("merged").is_some());
        let copied = leaf.create_builder().unwrap().build();
        assert!(copied.children().is_empty());
        assert_eq!(copied.redirect_path(), leaf.redirect_path());
        assert!(!copied.can_use(&1));

        let cleared = copied
            .create_builder()
            .unwrap()
            .forward_to(None, None, true)
            .unwrap();
        let built = cleared
            .then(ArgumentBuilder::literal("child"))
            .unwrap()
            .build();
        assert!(built.is_fork());
        assert!(built.redirect_path().is_none());
        assert!(matches!(
            built
                .create_builder()
                .unwrap()
                .then(ArgumentBuilder::literal("child"))
                .unwrap()
                .forward_to(None, None, false),
            Err(BuildError::RedirectHasChildren)
        ));

        assert!(root.remove_command("leaf").is_some());
        assert!(root.relevant("leaf", |_| true).is_empty());
        root.add_child(built).unwrap();
        root.clear_all();
        assert!(root.relevant("leaf", |_| true).is_empty());
    }

    #[test]
    fn duplicate_registration_returns_the_incoming_literal() {
        let mut dispatcher = CommandDispatcher::<bool>::default();
        dispatcher
            .register(
                ArgumentBuilder::literal("name")
                    .requires(|source: &bool| *source)
                    .executes(|_| Ok(1)),
            )
            .unwrap();
        let incoming = dispatcher
            .register(
                ArgumentBuilder::literal("name")
                    .then(ArgumentBuilder::literal("sub").executes(|_| Ok(2)))
                    .unwrap(),
            )
            .unwrap();
        assert!(incoming.can_use(&false));
        assert!(!incoming.is_executable());
        assert!(incoming.child("sub").is_some());
        let installed = dispatcher.find_node(["name"]).unwrap();
        assert!(!installed.can_use(&false));
        assert!(installed.is_executable());
        assert_eq!(dispatcher.execute("name sub", &true), Ok(2));
    }

    #[test]
    fn node_order_paths_and_directional_ambiguities() {
        let mut dispatcher = CommandDispatcher::<()>::default();
        dispatcher.register(ArgumentBuilder::literal("😀")).unwrap();
        dispatcher
            .register(ArgumentBuilder::literal("\u{e000}"))
            .unwrap();
        dispatcher.register(ArgumentBuilder::literal("10")).unwrap();
        let number = ArgumentBuilder::argument("n", vec!["10".into(), "10".into()], integer);
        dispatcher.root_mut().add_child(number.build()).unwrap();
        let root = dispatcher.root();
        assert_eq!(
            root.children()[0].compare(&root.children()[1]),
            Ordering::Less
        );
        assert_eq!(
            root.children()[2].compare(&root.children()[3]),
            Ordering::Less
        );
        assert!(std::ptr::eq(dispatcher.find_node([]).unwrap(), root));
        assert!(dispatcher.find_node(["10", "missing"]).is_none());
        assert_eq!(dispatcher.get_path(&root.children()[3]), ["n"]);
        assert!(dispatcher.get_path(&CommandNode::root()).is_empty());
        let mut seen = Vec::new();
        dispatcher.find_ambiguities(|parent, node, sibling, matching| {
            assert!(std::ptr::eq(parent, root));
            seen.push((node.name().to_owned(), sibling.name().to_owned(), matching));
        });
        assert_eq!(
            seen,
            [
                ("10".to_owned(), "n".to_owned(), vec!["10".to_owned()]),
                ("n".to_owned(), "10".to_owned(), vec!["10".to_owned()])
            ]
        );
    }

    #[test]
    fn usage_handles_permissions_redirects_and_identical_alternatives() {
        let mut dispatcher = CommandDispatcher::<bool>::default();
        let hub = ArgumentBuilder::literal("hub")
            .executes(|_| Ok(0))
            .then(ArgumentBuilder::literal("<n>").executes(|_| Ok(1)))
            .unwrap()
            .then(ArgumentBuilder::argument("n", vec![], integer).executes(|_| Ok(2)))
            .unwrap()
            .then(
                ArgumentBuilder::literal("secret")
                    .requires(|source: &bool| *source)
                    .executes(|_| Ok(3)),
            )
            .unwrap();
        dispatcher.register(hub).unwrap();
        dispatcher
            .register(ArgumentBuilder::literal("root").redirect(vec![]).unwrap())
            .unwrap();
        dispatcher
            .register(
                ArgumentBuilder::literal("alias")
                    .redirect(vec!["hub".into(), "n".into()])
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(
            dispatcher.all_usage(dispatcher.root(), Some(&false)),
            ["hub", "hub <n>", "hub <n>", "root ...", "alias -> <n>"]
        );
        let usages = |source: Option<&bool>| {
            dispatcher
                .smart_usage(dispatcher.root(), source)
                .into_iter()
                .map(|(_, usage)| usage)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            usages(Some(&false)),
            ["hub [[<n>]]", "root ...", "alias -> <n>"]
        );
        assert_eq!(
            usages(None),
            ["hub [<n>|<n>|secret]", "root ...", "alias -> <n>"]
        );
    }

    #[test]
    fn redirect_modifiers_and_consumer_receive_their_own_segments() {
        use std::cell::RefCell;
        use std::rc::Rc;

        let mut dispatcher = CommandDispatcher::<i32>::default();
        let completed = Rc::new(RefCell::new(Vec::new()));
        let events = completed.clone();
        dispatcher.set_consumer(move |context, ok, result| {
            events
                .borrow_mut()
                .push((*context.source, context.range, ok, result));
        });
        let fail = || CommandSyntaxException::new(SyntaxKind::CommandFailed, "failure");
        let end = ArgumentBuilder::literal("target")
            .then(
                ArgumentBuilder::argument("right", vec![], integer).executes(move |context| {
                    assert!(!context.arguments.contains_key("left"));
                    if *context.source < 0 {
                        Err(fail())
                    } else {
                        Ok(*context.source)
                    }
                }),
            )
            .unwrap();
        dispatcher.register(end).unwrap();
        let redirect = ArgumentBuilder::argument("left", vec![], integer)
            .redirect_with(vec!["target".into()], |context| {
                assert_eq!(context.range, StringRange::new(0, 7));
                assert_eq!(
                    context.arguments.get("left"),
                    Some(&ArgumentValue::Integer(4))
                );
                Ok(context.source + 3)
            })
            .unwrap();
        dispatcher
            .register(ArgumentBuilder::literal("alias").then(redirect).unwrap())
            .unwrap();
        dispatcher
            .register(
                ArgumentBuilder::literal("fork")
                    .fork(vec!["target".into()], |_| Ok(vec![-1, 4, 8]))
                    .unwrap(),
            )
            .unwrap();
        dispatcher
            .register(
                ArgumentBuilder::literal("bad")
                    .redirect_with(vec!["target".into()], move |_| Err(fail()))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(dispatcher.execute("alias 4 9", &2), Ok(5));
        assert_eq!(dispatcher.execute("fork 9", &0), Ok(2));
        assert_eq!(dispatcher.execute("bad 9", &3), Err(fail()));
        assert_eq!(
            *completed.borrow(),
            [
                (5, StringRange::new(8, 9), true, 5),
                (-1, StringRange::new(5, 6), false, 0),
                (4, StringRange::new(5, 6), true, 4),
                (8, StringRange::new(5, 6), true, 8),
                (3, StringRange::new(0, 3), false, 0)
            ]
        );
    }

    #[test]
    fn earlier_completion_uses_full_redirect_segment_and_propagates_failed_outcomes() {
        let mut dispatcher = CommandDispatcher::<()>::default();
        let item = ArgumentBuilder::argument("item", vec![], integer)
            .suggests(|context, prefix, range| {
                assert_eq!(context.input, "go 1");
                assert_eq!(
                    context.arguments.get("tail"),
                    Some(&ArgumentValue::Integer(3))
                );
                assert_eq!(context.range, StringRange::new(3, 7));
                assert_eq!(prefix, "1");
                Ok(vec![Suggestion::new(range, "11", None)])
            })
            .then(ArgumentBuilder::argument("tail", vec![], integer))
            .unwrap();
        dispatcher
            .register(ArgumentBuilder::literal("target").then(item).unwrap())
            .unwrap();
        dispatcher
            .register(
                ArgumentBuilder::literal("go")
                    .redirect(vec!["target".into()])
                    .unwrap(),
            )
            .unwrap();
        let parsed = dispatcher.parse("go 12 3", &());
        assert_eq!(
            dispatcher.completions(&parsed, 4).unwrap().values[0].text,
            "11"
        );

        let failed = ArgumentBuilder::argument("failed", vec![], integer).suggests_with_outcome(
            |_, _, _| {
                Ok(SuggestionOutcome::Failed(CommandSyntaxException::new(
                    SyntaxKind::InvalidArgument,
                    "future",
                )))
            },
        );
        let ignored = ArgumentBuilder::argument("ignored", vec![], integer).suggests(|_, _, _| {
            Err(CommandSyntaxException::new(
                SyntaxKind::InvalidArgument,
                "synchronous",
            ))
        });
        dispatcher.root_mut().add_child(ignored.build()).unwrap();
        dispatcher.root_mut().add_child(failed.build()).unwrap();
        assert_eq!(
            dispatcher
                .try_completions(&dispatcher.parse("", &()), 0)
                .unwrap_err()
                .raw_message,
            "future"
        );
    }

    #[test]
    fn offset_parsing_ranks_candidates_and_wraps_parser_panics() {
        let mut dispatcher = CommandDispatcher::<()>::default();
        let broken = ArgumentBuilder::argument("broken", vec![], |_| panic!("bad parser"));
        let value = ArgumentBuilder::argument("value", vec![], integer).executes(|context| {
            assert_eq!(context.range, StringRange::new(3, 7));
            Ok(4)
        });
        dispatcher
            .register(
                ArgumentBuilder::literal("a")
                    .then(broken)
                    .unwrap()
                    .then(value)
                    .unwrap(),
            )
            .unwrap();
        dispatcher
            .register(
                ArgumentBuilder::literal("b")
                    .then(ArgumentBuilder::argument("broken", vec![], |_| {
                        panic!("bad parser")
                    }))
                    .unwrap(),
            )
            .unwrap();
        let parsed = dispatcher.parse_from("😀 a 12", &(), 3).unwrap();
        assert_eq!(parsed.cursor(), 7);
        assert_eq!(dispatcher.execute_parsed(&parsed), Ok(4));
        assert!(dispatcher.parse_from("😀 a 12", &(), 1).is_none());
        assert_eq!(
            dispatcher.execute("b z", &()).unwrap_err().to_string(),
            "Could not parse command: bad parser at position 2: b <--[HERE]"
        );
    }
}
