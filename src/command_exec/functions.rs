//! Function loading, macro substitution, and compiled function instances.

mod macro_chars;
mod macro_nbt;

pub(super) use macro_nbt::decimal::{java_double, java_float};

use super::{
    core::{BrigadierExceptions, FunctionInstantiationException},
    execution::UnboundEntryAction,
    tasks::{BuildContexts, ContextChain, ExecutionSource},
};
use crate::{
    chat::{Component, contents::TranslationArg},
    command_args::{Reader, SyntaxError},
    nbt::{Compound, NbtString, Tag},
};
use std::{
    collections::{HashMap, VecDeque},
    fmt,
    sync::{Arc, Mutex},
};

pub const MAX_COMMAND_LINE_LENGTH: usize = 2_000_000;
const MAX_CACHE_ENTRIES: usize = 8;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommandLineTooLong {
    pub length: usize,
    pub prefix: NbtString,
}

impl fmt::Display for CommandLineTooLong {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Command too long: {} characters, contents: {}...",
            self.length,
            self.prefix.to_string_lossy()
        )
    }
}

impl std::error::Error for CommandLineTooLong {}

fn check_length(
    length: usize,
    prefix: impl FnOnce() -> NbtString,
) -> Result<(), CommandLineTooLong> {
    if length > MAX_COMMAND_LINE_LENGTH {
        return Err(CommandLineTooLong {
            length,
            prefix: prefix(),
        });
    }
    Ok(())
}

pub fn check_command_line_length(line: &str) -> Result<(), CommandLineTooLong> {
    check_length(line.encode_utf16().count(), || line_prefix(line))
}

/// The dispatcher validates the complete command and supplies its flattened
/// executable chain. Hosts with a UTF-16 parser can override the macro hook to
/// support command strings containing isolated Java surrogates.
pub trait FunctionCompiler<S> {
    fn parse(
        &self,
        source: &S,
        reader: &mut Reader<'_>,
    ) -> crate::command_args::Result<Option<ContextChain<S>>>;

    fn compile_macro(
        &self,
        source: &S,
        command: &[u16],
    ) -> crate::command_args::Result<UnboundEntryAction<S>>
    where
        S: ExecutionSource,
    {
        let command = String::from_utf16(command).map_err(|_| {
            SyntaxError::plain("command.exception", vec!["Invalid UTF-16 command".into()])
        })?;
        parse_command(self, source, &command)
    }
}

impl<S, F> FunctionCompiler<S> for F
where
    F: Fn(&S, &mut Reader<'_>) -> crate::command_args::Result<Option<ContextChain<S>>>,
{
    fn parse(
        &self,
        source: &S,
        reader: &mut Reader<'_>,
    ) -> crate::command_args::Result<Option<ContextChain<S>>> {
        self(source, reader)
    }
}

fn parse_command<S: ExecutionSource>(
    compiler: &(impl FunctionCompiler<S> + ?Sized),
    source: &S,
    command: &str,
) -> crate::command_args::Result<UnboundEntryAction<S>> {
    let mut reader = Reader::new(command);
    let chain = compiler.parse(source, &mut reader)?;
    let error = if chain.is_some() && !reader.remaining().is_empty() {
        BrigadierExceptions::DispatcherUnknownArgument
    } else {
        BrigadierExceptions::DispatcherUnknownCommand
    };
    match chain {
        Some(chain) if reader.remaining().is_empty() => {
            Ok(BuildContexts::new(command, chain).unbound())
        }
        _ => Err(error.error(&reader, vec![])),
    }
}

#[derive(Debug)]
pub enum FunctionLoadError {
    ContinuationAtEnd,
    LeadingSlash {
        line: usize,
        input: String,
        name: Option<String>,
    },
    Command {
        id: String,
        line: usize,
        error: SyntaxError,
    },
    Macro {
        line: usize,
        input: String,
        error: TemplateError,
    },
    Length(CommandLineTooLong),
}

impl fmt::Display for FunctionLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ContinuationAtEnd => f.write_str("Line continuation at end of file"),
            Self::LeadingSlash { line, input, name } => {
                write!(f, "Unknown or invalid command '{input}' on line {line}")?;
                match name {
                    Some(name) => write!(
                        f,
                        " (did you mean '{name}'? Do not use a preceding forwards slash.)"
                    ),
                    None => f.write_str(" (if you intended to make a comment, use '#' not '//')"),
                }
            }
            Self::Command { id, line, error } => {
                write!(
                    f,
                    "Whilst parsing command on line {line} of {id}: {}",
                    BrigadierExceptions::format_error(error)
                )
            }
            Self::Macro { line, input, .. } => {
                write!(f, "Can't parse function line {line}: '{input}'")
            }
            Self::Length(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for FunctionLoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Command { error, .. } => Some(error),
            Self::Macro { error, .. } => Some(error),
            Self::Length(error) => Some(error),
            _ => None,
        }
    }
}

impl From<CommandLineTooLong> for FunctionLoadError {
    fn from(error: CommandLineTooLong) -> Self {
        Self::Length(error)
    }
}

pub enum CommandFunction<S> {
    Plain(PlainTextFunction<S>),
    Macro(MacroFunction<S>),
}

impl<S> CommandFunction<S> {
    pub fn id(&self) -> &str {
        match self {
            Self::Plain(function) => function.id(),
            Self::Macro(function) => function.id(),
        }
    }
}

impl<S: ExecutionSource> CommandFunction<S> {
    pub fn from_text(
        id: impl Into<String>,
        compiler: &impl FunctionCompiler<S>,
        source: &S,
        text: &str,
    ) -> Result<Self, FunctionLoadError> {
        // BufferedReader recognizes CR, LF, and CRLF and omits the final delimiter.
        let mut lines = text.split_inclusive(['\r', '\n']).peekable();
        let lines = std::iter::from_fn(move || {
            let line = lines.next()?;
            if line.ends_with('\r') && lines.peek() == Some(&"\n") {
                lines.next();
            }
            Some(line.trim_end_matches(['\r', '\n']))
        });
        Self::from_lines(id, compiler, source, lines)
    }

    pub fn from_lines(
        id: impl Into<String>,
        compiler: &impl FunctionCompiler<S>,
        source: &S,
        lines: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> Result<Self, FunctionLoadError> {
        let id = id.into();
        let mut builder = FunctionBuilder::default();
        let mut lines = lines.into_iter().enumerate();
        while let Some((index, input)) = lines.next() {
            let line_number = index + 1;
            let mut line = java_trim(input.as_ref()).to_owned();
            let mut length = line.encode_utf16().count();
            while line.ends_with('\\') {
                let (_, next) = lines.next().ok_or(FunctionLoadError::ContinuationAtEnd)?;
                let next = java_trim(next.as_ref());
                line.pop();
                line.push_str(next);
                length = length - 1 + next.encode_utf16().count();
                check_length(length, || line_prefix(&line))?;
            }
            check_length(length, || line_prefix(&line))?;

            let mut reader = Reader::new(&line);
            match reader.peek() {
                None | Some('#') => {}
                Some('/') => {
                    reader.read();
                    let name =
                        (reader.peek() != Some('/')).then(|| reader.read_unquoted().to_owned());
                    return Err(FunctionLoadError::LeadingSlash {
                        line: line_number,
                        input: line,
                        name,
                    });
                }
                Some('$') => builder.add_macro(&line[1..], line_number, source.clone())?,
                _ => builder.add_command(parse_command(compiler, source, &line).map_err(
                    |error| FunctionLoadError::Command {
                        id: id.clone(),
                        line: line_number,
                        error,
                    },
                )?),
            }
        }
        Ok(builder.build(id))
    }

    pub fn instantiate(
        &self,
        arguments: Option<&Compound>,
        compiler: &impl FunctionCompiler<S>,
    ) -> Result<Arc<InstantiatedFunction<S>>, FunctionInstantiationException> {
        match self {
            Self::Plain(function) => Ok(function.instantiate()),
            Self::Macro(function) => function.instantiate(arguments, compiler),
        }
    }
}

fn java_trim(input: &str) -> &str {
    input.trim_matches(|ch| ch <= '\u{20}')
}

fn line_prefix(line: &str) -> NbtString {
    NbtString::from_utf16(&line.encode_utf16().take(512).collect::<Vec<_>>())
}

pub struct InstantiatedFunction<S> {
    id: String,
    entries: Vec<UnboundEntryAction<S>>,
}

impl<S> InstantiatedFunction<S> {
    pub fn new(id: impl Into<String>, entries: Vec<UnboundEntryAction<S>>) -> Self {
        Self {
            id: id.into(),
            entries,
        }
    }
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn entries(&self) -> &[UnboundEntryAction<S>] {
        &self.entries
    }
}

pub struct PlainTextFunction<S>(Arc<InstantiatedFunction<S>>);

impl<S> PlainTextFunction<S> {
    pub fn new(id: impl Into<String>, entries: Vec<UnboundEntryAction<S>>) -> Self {
        Self(Arc::new(InstantiatedFunction::new(id, entries)))
    }
    pub fn id(&self) -> &str {
        self.0.id()
    }
    pub fn instantiate(&self) -> Arc<InstantiatedFunction<S>> {
        self.0.clone()
    }
}

enum MacroEntry<S> {
    Plain(UnboundEntryAction<S>),
    Template {
        line: usize,
        template: StringTemplate,
        indices: Vec<usize>,
        source: S,
    },
}

pub struct FunctionBuilder<S> {
    entries: Vec<MacroEntry<S>>,
    parameters: Vec<String>,
    parameter_indices: HashMap<String, usize>,
}

impl<S> Default for FunctionBuilder<S> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            parameters: Vec::new(),
            parameter_indices: HashMap::new(),
        }
    }
}

impl<S> FunctionBuilder<S> {
    pub fn add_command(&mut self, command: UnboundEntryAction<S>) {
        self.entries.push(MacroEntry::Plain(command));
    }
    pub fn add_macro(
        &mut self,
        input: &str,
        line: usize,
        source: S,
    ) -> Result<(), FunctionLoadError> {
        let template =
            StringTemplate::from_string(input).map_err(|error| FunctionLoadError::Macro {
                line,
                input: input.into(),
                error,
            })?;
        let indices = template
            .variables()
            .iter()
            .map(|variable| {
                *self
                    .parameter_indices
                    .entry(variable.clone())
                    .or_insert_with(|| {
                        let index = self.parameters.len();
                        self.parameters.push(variable.clone());
                        index
                    })
            })
            .collect();
        self.entries.push(MacroEntry::Template {
            line,
            template,
            indices,
            source,
        });
        Ok(())
    }

    pub fn build(self, id: impl Into<String>) -> CommandFunction<S> {
        if self.parameters.is_empty() {
            let entries = self
                .entries
                .into_iter()
                .map(|entry| match entry {
                    MacroEntry::Plain(action) => action,
                    MacroEntry::Template { .. } => unreachable!("template has parameters"),
                })
                .collect();
            CommandFunction::Plain(PlainTextFunction::new(id, entries))
        } else {
            CommandFunction::Macro(MacroFunction {
                id: id.into(),
                entries: self.entries,
                parameters: self.parameters,
                cache: Mutex::new(VecDeque::with_capacity(MAX_CACHE_ENTRIES)),
            })
        }
    }
}

type InstanceCache<S> = VecDeque<(Vec<NbtString>, Arc<InstantiatedFunction<S>>)>;

pub struct MacroFunction<S> {
    id: String,
    entries: Vec<MacroEntry<S>>,
    parameters: Vec<String>,
    cache: Mutex<InstanceCache<S>>,
}

impl<S> MacroFunction<S> {
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn parameters(&self) -> &[String] {
        &self.parameters
    }
    pub fn stringify(tag: &Tag) -> NbtString {
        macro_nbt::stringify(tag)
    }
}

impl<S: ExecutionSource> MacroFunction<S> {
    pub fn instantiate(
        &self,
        arguments: Option<&Compound>,
        compiler: &impl FunctionCompiler<S>,
    ) -> Result<Arc<InstantiatedFunction<S>>, FunctionInstantiationException> {
        let arguments = arguments.ok_or_else(|| {
            self.error(
                "commands.function.error.missing_arguments",
                "Missing arguments to function %s",
                [],
            )
        })?;
        let values = self
            .parameters
            .iter()
            .map(|name| {
                arguments.get(name).map(Self::stringify).ok_or_else(|| {
                    self.error(
                        "commands.function.error.missing_argument",
                        "Missing argument %2$s to function %1$s",
                        [TranslationArg::String(name.clone())],
                    )
                })
            })
            .collect::<Result<Vec<_>, _>>()?;

        let mut cache = self
            .cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(index) = cache.iter().position(|(key, _)| *key == values) {
            let entry = cache.remove(index).expect("cached entry exists");
            let function = entry.1.clone();
            cache.push_back(entry);
            return Ok(function);
        }
        if cache.len() >= MAX_CACHE_ENTRIES {
            cache.pop_front();
        }

        let entries = self
            .entries
            .iter()
            .map(|entry| match entry {
                MacroEntry::Plain(action) => Ok(action.clone()),
                MacroEntry::Template {
                    line,
                    template,
                    indices,
                    source,
                } => {
                    let command = template
                        .substitute_utf16(indices.iter().map(|&i| values[i].as_utf16()))
                        .map_err(|error| {
                            FunctionInstantiationException::new(Component::literal(
                                error.to_string(),
                            ))
                        })?;
                    compiler.compile_macro(source, &command).map_err(|error| {
                        self.error(
                            "commands.function.error.parse",
                            "While instantiating macro %s: Command '%s' caused error: %s",
                            [
                                TranslationArg::Utf16(NbtString::from_utf16(&command)),
                                TranslationArg::String(format!(
                                    "line {line}: {}",
                                    BrigadierExceptions::format_error(&error)
                                )),
                            ],
                        )
                    })
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        let hash = self.parameters.iter().fold(1i32, |hash, name| {
            let string_hash = name.encode_utf16().fold(0i32, |hash, ch| {
                hash.wrapping_mul(31).wrapping_add(i32::from(ch))
            });
            hash.wrapping_mul(31).wrapping_add(string_hash)
        });
        let function = Arc::new(InstantiatedFunction::new(
            format!("{}/{hash}", self.id),
            entries,
        ));
        cache.push_back((values, function.clone()));
        Ok(function)
    }

    fn error(
        &self,
        key: &str,
        fallback: &str,
        args: impl IntoIterator<Item = TranslationArg>,
    ) -> FunctionInstantiationException {
        let args = std::iter::once(TranslationArg::Component(Component::literal(self.id())))
            .chain(args)
            .collect();
        FunctionInstantiationException::new(Component::translatable_with_fallback(
            key,
            Some(fallback.into()),
            args,
        ))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TemplateError {
    UnterminatedVariable,
    InvalidVariable(String),
    NoVariables,
    ArgumentCount { expected: usize, found: usize },
    Length(CommandLineTooLong),
}

impl fmt::Display for TemplateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnterminatedVariable => f.write_str("Unterminated macro variable"),
            Self::InvalidVariable(name) => write!(f, "Invalid macro variable name '{name}'"),
            Self::NoVariables => f.write_str("No variables in macro"),
            Self::ArgumentCount { expected, found } => {
                write!(f, "Expected {expected} macro arguments, got {found}")
            }
            Self::Length(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for TemplateError {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StringTemplate {
    segments: Vec<String>,
    variables: Vec<String>,
}

impl StringTemplate {
    pub fn from_string(mut input: &str) -> Result<Self, TemplateError> {
        let mut segments = Vec::new();
        let mut variables = Vec::new();
        while let Some((segment, rest)) = input.split_once("$(") {
            let (variable, next) = rest
                .split_once(')')
                .ok_or(TemplateError::UnterminatedVariable)?;
            if !Self::is_valid_variable_name(variable) {
                return Err(TemplateError::InvalidVariable(variable.into()));
            }
            segments.push(segment.into());
            variables.push(variable.into());
            input = next;
        }
        if variables.is_empty() {
            return Err(TemplateError::NoVariables);
        }
        if !input.is_empty() {
            segments.push(input.into());
        }
        Ok(Self {
            segments,
            variables,
        })
    }

    pub fn is_valid_variable_name(variable: &str) -> bool {
        variable.encode_utf16().all(|unit| {
            if unit < 0x80 {
                return (unit as u8).is_ascii_alphanumeric() || unit == u16::from(b'_');
            }
            let ranges = macro_chars::LETTER_OR_DIGIT;
            let index = ranges.partition_point(|&(_, end)| end < unit);
            ranges.get(index).is_some_and(|&(start, _)| start <= unit)
        })
    }

    pub fn segments(&self) -> &[String] {
        &self.segments
    }
    pub fn variables(&self) -> &[String] {
        &self.variables
    }

    pub fn substitute(&self, arguments: &[impl AsRef<str>]) -> Result<String, TemplateError> {
        let arguments: Vec<Vec<u16>> = arguments
            .iter()
            .map(|arg| arg.as_ref().encode_utf16().collect())
            .collect();
        let output = self.substitute_utf16(arguments.iter().map(Vec::as_slice))?;
        Ok(String::from_utf16(&output).expect("segments and arguments are UTF-8"))
    }

    pub fn substitute_utf16<'a>(
        &self,
        arguments: impl ExactSizeIterator<Item = &'a [u16]>,
    ) -> Result<Vec<u16>, TemplateError> {
        let found = arguments.len();
        if found < self.variables.len() {
            return Err(TemplateError::ArgumentCount {
                expected: self.variables.len(),
                found,
            });
        }
        let mut output = Vec::new();
        for (segment, argument) in self
            .segments
            .iter()
            .zip(arguments.take(self.variables.len()))
        {
            output.extend(segment.encode_utf16());
            output.extend_from_slice(argument);
            check_substitution_length(&output)?;
        }
        if self.segments.len() > self.variables.len() {
            output.extend(self.segments[self.variables.len()].encode_utf16());
        }
        check_substitution_length(&output)?;
        Ok(output)
    }
}

fn check_substitution_length(output: &[u16]) -> Result<(), TemplateError> {
    check_length(output.len(), || NbtString::from_utf16(&output[..512]))
        .map_err(TemplateError::Length)
}
