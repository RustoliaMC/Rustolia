//! Brigadier command trees, parsing, dispatch, and completions.
mod suggestion;
pub use suggestion::{IntegerSuggestion, StringRange, Suggestion, Suggestions};

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;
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
    pub cursor: Option<usize>,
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

    pub fn with_context(mut self, input: &str, cursor: usize) -> Self {
        self.input = Some(input.to_owned());
        self.cursor = Some(cursor);
        self
    }

    pub fn context(&self) -> Option<String> {
        let input: Vec<_> = self.input.as_ref()?.encode_utf16().collect();
        let cursor = self.cursor?.min(input.len());
        let begin = cursor.saturating_sub(CONTEXT_AMOUNT);
        let prefix = if begin > 0 { "..." } else { "" };
        Some(format!(
            "{prefix}{}<--[HERE]",
            String::from_utf16_lossy(&input[begin..cursor])
        ))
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

fn syntax(
    kind: SyntaxKind,
    message: impl Into<String>,
    input: &str,
    byte: usize,
) -> CommandSyntaxException {
    CommandSyntaxException::new(kind, message).with_context(input, units(input, byte))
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

    pub fn parse(&self, input: &str, start: usize) -> Result<usize, CommandSyntaxException> {
        let remaining = input.get(start..).ok_or_else(|| {
            CommandSyntaxException::new(SyntaxKind::IncorrectLiteral, "Invalid literal start")
        })?;
        match literal_end(remaining, &self.literal)
            .or_else(|| literal_end(remaining, self.literal.strip_prefix("minecraft:")?))
        {
            Some(length) => Ok(start + length),
            None => Err(syntax(
                SyntaxKind::IncorrectLiteral,
                format!("Expected literal {}", self.literal),
                input,
                start,
            )),
        }
    }

    pub fn is_valid_input(&self, input: &str) -> bool {
        literal_end(input, &self.literal).is_some()
    }

    fn suggest(&self, remaining: &str, range: StringRange) -> Option<Suggestion> {
        (self.literal != remaining && self.lowercase.starts_with(&remaining.to_lowercase()))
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
    ) -> Result<Vec<Suggestion>, CommandSyntaxException>,
>;
type Consumer<S> = Box<dyn Fn(&CommandContext<'_, S>, bool, i32)>;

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
    target: Vec<String>,
    modifier: Option<Modifier<S>>,
    forks: bool,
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
            .map(|redirect| redirect.target.as_slice())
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

    fn valid_input(&self, input: &str) -> bool {
        match &self.kind {
            Kind::Literal(literal) => literal.is_valid_input(input),
            Kind::Argument { parser, .. } => parser(input).is_ok_and(|(length, _)| {
                length > 0
                    && input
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
        if !token.contains(':')
            && prefer_minecraft(token)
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

    pub fn then(mut self, child: Self) -> Result<Self, BuildError> {
        self = self.then_node(child.build())?;
        Ok(self)
    }
    pub fn then_node(mut self, child: CommandNode<S>) -> Result<Self, BuildError> {
        if self.0.redirect.is_some() {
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
        mut self,
        suggest: impl Fn(
            &CommandContext<'_, S>,
            &str,
            StringRange,
        ) -> Result<Vec<Suggestion>, CommandSyntaxException>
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

    pub fn fork(
        self,
        target: Vec<String>,
        modifier: impl Fn(&CommandContext<'_, S>) -> Result<Vec<S>, CommandSyntaxException> + 'static,
    ) -> Result<Self, BuildError> {
        self.forward(target, Some(Arc::new(modifier)), true)
    }

    pub fn forward(
        mut self,
        target: Vec<String>,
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
    forwarded: bool,
}

pub struct ParseResults<'a, S> {
    pub input: &'a str,
    pub source: &'a S,
    cursor: usize,
    pub errors: Vec<(&'a CommandNode<S>, CommandSyntaxException)>,
    matches: Vec<Matched<'a, S>>,
    completion_parent: &'a CommandNode<S>,
    completion_start: usize,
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

    pub fn parse<'a>(&'a self, input: &'a str, source: &'a S) -> ParseResults<'a, S> {
        self.parse_nodes(&self.root, input, source, 0)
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
            cursor,
            errors,
            matches: Vec::new(),
            completion_parent: parent,
            completion_start: cursor,
        };
        let mut errors = Vec::new();
        let mut best = None;
        for child in parent.relevant(remaining, |name| (self.prefer_minecraft)(source, name)) {
            if !child.can_use(source) {
                continue;
            }
            let parsed = match &child.kind {
                Kind::Literal(literal) => literal.parse(input, cursor).map(|end| (end, None)),
                Kind::Argument { parser, .. } => parser(remaining)
                    .and_then(|(length, value)| {
                        if length == 0 || remaining.get(length..).is_none() {
                            return Err(CommandSyntaxException::new(
                                SyntaxKind::InvalidArgument,
                                "Invalid argument length",
                            ));
                        }
                        Ok((cursor + length, Some(value)))
                    })
                    .map_err(|error| {
                        let local = error
                            .cursor
                            .unwrap_or(0)
                            .min(remaining.encode_utf16().count());
                        error.with_context(input, units(input, cursor) + local)
                    }),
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
            let forwarded = redirect.is_some() && end < input.len();
            let mut option = if input.len() - end >= if redirect.is_some() { 1 } else { 2 } {
                self.parse_nodes(redirect.unwrap_or(child), input, source, end + 1)
            } else {
                ParseResults {
                    input,
                    source,
                    cursor: end,
                    errors: Vec::new(),
                    matches: Vec::new(),
                    completion_parent: redirect.unwrap_or(child),
                    completion_start: end + 1,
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
            if forwarded {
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
            return Err(if parse.matches.is_empty() {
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
            .filter(|matched| !matched.forwarded)
            .and_then(|matched| matched.node.command.as_ref())
        else {
            let args = arguments(&parse.matches);
            (self.consumer)(
                &CommandContext {
                    source: parse.source,
                    input,
                    arguments: &args,
                    range: StringRange::new(0, units(input, parse.cursor)),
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
            let Some(redirect) = matched.node.redirect.as_ref().filter(|_| matched.forwarded)
            else {
                continue;
            };
            forked |= redirect.forks;
            if let Some(modifier) = &redirect.modifier {
                let args = arguments(&parse.matches[segment..=index]);
                let range = match_range(input, &parse.matches[segment..=index]);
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
        let range = match_range(input, &parse.matches[segment..]);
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
        let input = parse.input;
        let mut offset = 0;
        let byte = input
            .char_indices()
            .find_map(|(byte, ch)| {
                let at_cursor = offset == cursor;
                offset += ch.len_utf16();
                at_cursor.then_some(byte)
            })
            .or_else(|| (offset == cursor).then_some(input.len()))?;
        let mut parent = &self.root;
        let mut start = 0;
        let mut segment = 0;
        let mut count = 0;
        for (index, matched) in parse.matches.iter().enumerate() {
            if byte <= matched.end {
                start = matched.start.min(byte);
                break;
            }
            count = index + 1;
            if let Some(target) = matched
                .node
                .redirect_path()
                .and_then(|path| self.find_node(path.iter().map(String::as_str)))
            {
                parent = target;
                segment = count;
            } else {
                parent = matched.node;
            }
            start = (matched.end + 1).min(byte);
        }
        if byte >= parse.completion_start && count == parse.matches.len() {
            parent = parse.completion_parent;
            start = parse.completion_start;
        }
        let args = arguments(&parse.matches[segment..count]);
        let prefix = &input[start..byte];
        let range = StringRange::new(units(input, start), cursor);
        let context = CommandContext {
            source: parse.source,
            input: &input[..byte],
            arguments: &args,
            range: match_range(input, &parse.matches[segment..count]),
        };
        let mut values = Vec::new();
        for node in &parent.children {
            if !node.can_use(parse.source) {
                continue;
            }
            match &node.kind {
                Kind::Literal(literal) => values.extend(literal.suggest(prefix, range)),
                Kind::Argument {
                    suggest: Some(suggest),
                    ..
                } => {
                    if let Ok(suggestions) = suggest(&context, prefix, range) {
                        values.extend(suggestions);
                    }
                }
                _ => {}
            }
        }
        Some(Suggestions::create(input, values))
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
                .map(|child| format!("{usage} {child}")),
            _ => {
                let mut distinct = Vec::new();
                for child in &children {
                    if let Some(child) = self.smart(child, source, optional, true)
                        && !distinct.contains(&child)
                    {
                        distinct.push(child);
                    }
                }
                let options = if distinct.len() == 1 {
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

fn match_range<S>(input: &str, matches: &[Matched<'_, S>]) -> StringRange {
    matches
        .first()
        .zip(matches.last())
        .map_or(StringRange::default(), |(first, last)| {
            StringRange::new(units(input, first.start), units(input, last.end))
        })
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
}
