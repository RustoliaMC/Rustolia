use super::super::plugin::{PluginMeta, Registrar};
use super::*;
use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::future::ready;
use std::rc::Rc;

#[derive(Clone)]
pub struct CommandContext<'a> {
    source: &'a dyn CommandSourceStack,
    input: &'a str,
    arguments: BTreeMap<String, Rc<dyn Any>>,
}

impl<'a> CommandContext<'a> {
    pub fn new(source: &'a dyn CommandSourceStack, input: &'a str) -> Self {
        Self {
            source,
            input,
            arguments: BTreeMap::new(),
        }
    }

    pub fn source(&self) -> &'a dyn CommandSourceStack {
        self.source
    }
    pub fn input(&self) -> &'a str {
        self.input
    }

    pub fn insert_argument<T: 'static>(&mut self, name: impl Into<String>, value: T) {
        self.arguments.insert(name.into(), Rc::new(value));
    }

    pub fn argument<T: 'static>(&self, name: &str) -> Result<&T, CommandSyntaxError> {
        self.arguments
            .get(name)
            .and_then(|arg| arg.downcast_ref())
            .ok_or_else(|| {
                CommandSyntaxError::new(format!("Missing or incorrectly typed argument {name:?}"))
            })
    }
}

type Action = dyn Fn(&CommandContext<'_>) -> Result<i32, CommandSyntaxError>;
type Predicate = dyn Fn(&dyn CommandSourceStack) -> bool;
type Parse =
    dyn Fn(&mut StringReader<'_>, &mut CommandContext<'_>) -> Result<(), CommandSyntaxError>;
type Suggest =
    dyn for<'a> Fn(&'a CommandContext<'_>, SuggestionsBuilder<'a>) -> SuggestionsFuture<'a>;

pub struct Requirement {
    predicate: Box<Predicate>,
    restricted: bool,
}

impl Requirement {
    pub fn is_restricted(&self) -> bool {
        self.restricted
    }

    pub fn test(&self, source: &dyn CommandSourceStack) -> bool {
        (self.predicate)(source)
    }
}

enum NodeKind {
    Literal,
    Argument {
        parse: Box<Parse>,
        suggest: Box<Suggest>,
    },
}

pub struct CommandNode {
    name: String,
    kind: NodeKind,
    requirement: Option<Requirement>,
    execute: Option<Box<Action>>,
    children: Vec<Self>,
}

impl CommandNode {
    fn new(name: String, kind: NodeKind) -> Self {
        Self {
            name,
            kind,
            requirement: None,
            execute: None,
            children: Vec::new(),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn then(mut self, child: Self) -> Self {
        self.children.push(child);
        self
    }

    pub fn executes(
        mut self,
        action: impl Fn(&CommandContext<'_>) -> Result<i32, CommandSyntaxError> + 'static,
    ) -> Self {
        self.execute = Some(Box::new(action));
        self
    }

    pub fn requires(self, predicate: impl Fn(&dyn CommandSourceStack) -> bool + 'static) -> Self {
        self.with_requirement(Commands::unrestricted(predicate))
    }

    pub fn with_requirement(mut self, requirement: Requirement) -> Self {
        self.requirement = Some(requirement);
        self
    }

    pub fn suggests(
        self,
        suggest: impl Fn(&CommandContext<'_>, SuggestionsBuilder<'_>) -> Suggestions + 'static,
    ) -> Self {
        self.suggests_async(move |context, builder| Box::pin(ready(suggest(context, builder))))
    }

    pub fn suggests_async(
        mut self,
        suggest: impl for<'a> Fn(
            &'a CommandContext<'_>,
            SuggestionsBuilder<'a>,
        ) -> SuggestionsFuture<'a>
        + 'static,
    ) -> Self {
        if let NodeKind::Argument {
            suggest: provider, ..
        } = &mut self.kind
        {
            *provider = Box::new(suggest);
        }
        self
    }

    fn allowed(&self, source: &dyn CommandSourceStack, unattended: bool) -> bool {
        self.requirement
            .as_ref()
            .is_none_or(|rule| (!unattended || !rule.is_restricted()) && rule.test(source))
    }

    fn relevant_children(&self, input: &str) -> impl Iterator<Item = &Self> {
        let token = input.split(' ').next().unwrap_or_default();
        let literal = self
            .children
            .iter()
            .find(|child| matches!(child.kind, NodeKind::Literal) && child.name == token);
        self.children.iter().filter(move |child| match literal {
            Some(literal) => std::ptr::eq(*child, literal),
            None => matches!(child.kind, NodeKind::Argument { .. }),
        })
    }

    fn parse<'i>(
        &self,
        mut reader: StringReader<'i>,
        mut context: CommandContext<'i>,
    ) -> Result<(StringReader<'i>, CommandContext<'i>), CommandSyntaxError> {
        let start = reader.cursor();
        match &self.kind {
            NodeKind::Literal => {
                let next = reader
                    .remaining()
                    .strip_prefix(&self.name)
                    .filter(|rest| rest.is_empty() || rest.starts_with(' '));
                if next.is_none() {
                    return Err(
                        CommandSyntaxError::new(format!("Expected literal {}", self.name))
                            .at(start),
                    );
                }
                reader.set_cursor(start + self.name.len())?;
            }
            NodeKind::Argument { parse, .. } => parse(&mut reader, &mut context)?,
        }
        if reader.cursor() == start
            || (!reader.remaining().is_empty() && !reader.remaining().starts_with(' '))
        {
            return Err(
                CommandSyntaxError::new("Expected an argument followed by a space")
                    .at(reader.cursor()),
            );
        }
        Ok((reader, context))
    }

    fn find_action<'n, 'i>(
        &'n self,
        reader: StringReader<'i>,
        context: CommandContext<'i>,
        unattended: bool,
    ) -> Result<(&'n Action, CommandContext<'i>), CommandSyntaxError> {
        let mut reader = reader;
        if reader.remaining().is_empty() {
            return self
                .execute
                .as_deref()
                .map(|action| (action, context))
                .ok_or_else(|| CommandSyntaxError::new("Incomplete command").at(reader.cursor()));
        }
        reader.read();
        let mut error = CommandSyntaxError::new("Unknown argument").at(reader.cursor());
        for child in self
            .relevant_children(reader.remaining())
            .filter(|child| child.allowed(context.source(), unattended))
        {
            match child
                .parse(reader, context.clone())
                .and_then(|(reader, context)| child.find_action(reader, context, unattended))
            {
                Ok(found) => return Ok(found),
                Err(candidate) if candidate.cursor >= error.cursor => error = candidate,
                Err(_) => {}
            }
        }
        Err(error)
    }

    fn collect_completion_requests<'n, 'i>(
        &'n self,
        mut reader: StringReader<'i>,
        context: CommandContext<'i>,
        output: &mut Vec<CompletionRequest<'n, 'i>>,
    ) {
        if reader.read() != Some(' ') {
            return;
        }
        let mut advanced = false;
        for child in self
            .relevant_children(reader.remaining())
            .filter(|child| child.allowed(context.source(), false))
        {
            if let Ok((next, parsed)) = child.parse(reader, context.clone())
                && next.remaining().starts_with(' ')
            {
                advanced = true;
                child.collect_completion_requests(next, parsed, output);
            }
        }
        if !advanced {
            output.extend(
                self.children
                    .iter()
                    .filter(|child| child.allowed(context.source(), false))
                    .map(|node| CompletionRequest {
                        node,
                        context: context.clone(),
                        start: reader.cursor(),
                    }),
            );
        }
    }
}

struct CompletionRequest<'n, 'i> {
    node: &'n CommandNode,
    context: CommandContext<'i>,
    start: usize,
}

impl CompletionRequest<'_, '_> {
    async fn resolve(self) -> Option<Suggestions> {
        let mut builder = SuggestionsBuilder::new(self.context.input(), self.start).ok()?;
        let suggestions = match &self.node.kind {
            NodeKind::Literal => {
                if self
                    .node
                    .name
                    .to_lowercase()
                    .starts_with(&builder.remaining().to_lowercase())
                {
                    builder.suggest(&self.node.name);
                }
                builder.build()
            }
            NodeKind::Argument { suggest, .. } => suggest(&self.context, builder).await,
        };
        (!suggestions.values.is_empty()).then_some(suggestions)
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum CommandRegistrationFlag {
    FlattenAliases,
    ServerOnly,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommandRegistration {
    pub plugin: String,
    pub description: Option<String>,
    pub aliases: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CommandOrigin {
    Vanilla,
    Bukkit,
    Plugin,
}

struct RootEntry {
    node: Rc<CommandNode>,
    origin: CommandOrigin,
    metadata: Option<CommandRegistration>,
}

#[derive(Default)]
pub struct CommandDispatcher {
    entries: BTreeMap<String, RootEntry>,
}

impl CommandDispatcher {
    pub fn labels(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    pub fn registration(&self, label: &str) -> Option<&CommandRegistration> {
        self.entries.get(label)?.metadata.as_ref()
    }

    pub fn insert_vanilla(&mut self, node: CommandNode) -> Result<(), CommandSyntaxError> {
        self.insert_external(node, CommandOrigin::Vanilla)
    }

    pub fn insert_bukkit(&mut self, node: CommandNode) -> Result<(), CommandSyntaxError> {
        self.insert_external(node, CommandOrigin::Bukkit)
    }

    fn insert_external(
        &mut self,
        node: CommandNode,
        origin: CommandOrigin,
    ) -> Result<(), CommandSyntaxError> {
        check_literal(&node)?;
        self.entries.insert(
            node.name.clone(),
            RootEntry {
                node: Rc::new(node),
                origin,
                metadata: None,
            },
        );
        Ok(())
    }

    pub fn execute(
        &self,
        input: &str,
        source: &dyn CommandSourceStack,
    ) -> Result<i32, CommandSyntaxError> {
        self.execute_with_context(input, source, false)
    }

    pub fn execute_with_context(
        &self,
        input: &str,
        source: &dyn CommandSourceStack,
        unattended: bool,
    ) -> Result<i32, CommandSyntaxError> {
        let label = input.split(' ').next().unwrap_or_default();
        let entry = self
            .entries
            .get(label)
            .filter(|entry| entry.node.allowed(source, unattended))
            .ok_or_else(|| CommandSyntaxError::new("Unknown command").at(0))?;
        let mut reader = StringReader::new(input);
        reader.set_cursor(label.len())?;
        let (action, context) =
            entry
                .node
                .find_action(reader, CommandContext::new(source, input), unattended)?;
        action(&context)
    }

    pub async fn suggestions(&self, input: &str, source: &dyn CommandSourceStack) -> Suggestions {
        if let Some((label, _)) = input.split_once(' ') {
            let mut requests = Vec::new();
            if let Some(entry) = self
                .entries
                .get(label)
                .filter(|entry| entry.node.allowed(source, false))
            {
                let mut reader = StringReader::new(input);
                if reader.set_cursor(label.len()).is_ok() {
                    entry.node.collect_completion_requests(
                        reader,
                        CommandContext::new(source, input),
                        &mut requests,
                    );
                }
            }
            let mut output = Vec::with_capacity(requests.len());
            for request in requests {
                output.extend(request.resolve().await);
            }
            let start = output
                .iter()
                .map(|value| value.start)
                .min()
                .unwrap_or(input.len());
            let values = output
                .into_iter()
                .filter_map(|result| {
                    let prefix = input.get(start..result.start)?;
                    Some(
                        result
                            .values
                            .into_iter()
                            .map(move |value| format!("{prefix}{value}")),
                    )
                })
                .flatten()
                .collect();
            return Suggestions { start, values };
        }
        Suggestions {
            start: 0,
            values: self
                .entries
                .iter()
                .filter(|(label, entry)| {
                    label.as_str() != input
                        && label.to_lowercase().starts_with(&input.to_lowercase())
                        && entry.node.allowed(source, false)
                })
                .map(|(label, _)| label.clone())
                .collect(),
        }
    }
}

fn check_label(label: &str) -> Result<(), CommandSyntaxError> {
    if label.is_empty() || label.chars().any(char::is_whitespace) {
        Err(CommandSyntaxError::new(format!(
            "Invalid literal command label {label:?}"
        )))
    } else {
        Ok(())
    }
}

fn check_literal(node: &CommandNode) -> Result<(), CommandSyntaxError> {
    if !matches!(node.kind, NodeKind::Literal) {
        return Err(CommandSyntaxError::new("A root command must be a literal"));
    }
    check_label(&node.name)
}

pub struct Commands {
    dispatcher: CommandDispatcher,
    owner: Option<PluginMeta>,
    valid: bool,
}

impl Default for Commands {
    fn default() -> Self {
        Self::new(CommandDispatcher::default())
    }
}

impl Commands {
    pub fn new(dispatcher: CommandDispatcher) -> Self {
        Self {
            dispatcher,
            owner: None,
            valid: true,
        }
    }

    pub fn literal(name: impl Into<String>) -> CommandNode {
        CommandNode::new(name.into(), NodeKind::Literal)
    }

    pub fn argument<T: 'static>(
        name: impl Into<String>,
        argument: impl ArgumentType<T> + 'static,
    ) -> CommandNode {
        Self::argument_boxed(name, Box::new(argument))
    }

    pub fn argument_boxed<T: 'static>(
        name: impl Into<String>,
        argument: NativeArgument<T>,
    ) -> CommandNode {
        let name = name.into();
        let argument: Rc<dyn ArgumentType<T>> = Rc::from(argument);
        let parse_argument = argument.clone();
        let argument_name = name.clone();
        CommandNode::new(
            name,
            NodeKind::Argument {
                parse: Box::new(move |reader, context| {
                    let value = parse_argument.parse_with_source(reader, context.source())?;
                    context.insert_argument(&argument_name, value);
                    Ok(())
                }),
                suggest: Box::new(move |context, builder| {
                    let argument = argument.clone();
                    Box::pin(async move { argument.list_suggestions(context, builder).await })
                }),
            },
        )
    }

    pub fn restricted(
        predicate: impl Fn(&dyn CommandSourceStack) -> bool + 'static,
    ) -> Requirement {
        Requirement {
            predicate: Box::new(predicate),
            restricted: true,
        }
    }

    pub fn unrestricted(
        predicate: impl Fn(&dyn CommandSourceStack) -> bool + 'static,
    ) -> Requirement {
        Requirement {
            predicate: Box::new(predicate),
            restricted: false,
        }
    }

    pub fn dispatcher(&mut self) -> Result<&mut CommandDispatcher, CommandSyntaxError> {
        if self.valid {
            Ok(&mut self.dispatcher)
        } else {
            Err(CommandSyntaxError::new(
                "Cannot access the dispatcher in this context",
            ))
        }
    }

    pub fn into_dispatcher(self) -> CommandDispatcher {
        self.dispatcher
    }

    pub fn register(
        &mut self,
        node: CommandNode,
        description: Option<&str>,
        aliases: &[&str],
    ) -> Result<BTreeSet<String>, CommandSyntaxError> {
        let owner = self
            .owner
            .clone()
            .ok_or_else(|| CommandSyntaxError::new("No lifecycle owner context is set"))?;
        self.register_for(&owner, node, description, aliases)
    }

    pub fn register_for(
        &mut self,
        owner: &PluginMeta,
        node: CommandNode,
        description: Option<&str>,
        aliases: &[&str],
    ) -> Result<BTreeSet<String>, CommandSyntaxError> {
        self.register_with_flags(owner, node, description, aliases, &BTreeSet::new())
    }

    pub fn register_with_flags(
        &mut self,
        owner: &PluginMeta,
        node: CommandNode,
        description: Option<&str>,
        aliases: &[&str],
        _flags: &BTreeSet<CommandRegistrationFlag>,
    ) -> Result<BTreeSet<String>, CommandSyntaxError> {
        check_literal(&node)?;
        for alias in aliases {
            check_label(alias)?;
        }
        let namespace = owner.namespace();
        let primary = [format!("{namespace}:{}", node.name), node.name.clone()];
        check_label(&primary[0])?;
        let entries = &mut self.dispatcher()?.entries;
        let node = Rc::new(node);
        let mut registered: BTreeSet<String> = primary.into_iter().collect();
        let mut added_aliases = Vec::new();
        for label in aliases
            .iter()
            .flat_map(|alias| [alias.to_string(), format!("{namespace}:{alias}")])
        {
            if !registered.contains(&label)
                && entries
                    .get(&label)
                    .is_none_or(|entry| entry.origin == CommandOrigin::Vanilla)
            {
                registered.insert(label.clone());
                added_aliases.push(label);
            }
        }
        let metadata = CommandRegistration {
            plugin: owner.name.clone(),
            description: description.map(str::to_owned),
            aliases: added_aliases,
        };
        for label in &registered {
            entries.insert(
                label.clone(),
                RootEntry {
                    node: node.clone(),
                    origin: CommandOrigin::Plugin,
                    metadata: Some(metadata.clone()),
                },
            );
        }
        Ok(registered)
    }

    pub fn register_basic(
        &mut self,
        label: impl Into<String>,
        description: Option<&str>,
        aliases: &[&str],
        command: impl BasicCommand + 'static,
    ) -> Result<BTreeSet<String>, CommandSyntaxError> {
        self.register(
            Self::basic_node(label.into(), command),
            description,
            aliases,
        )
    }

    pub fn register_basic_for(
        &mut self,
        owner: &PluginMeta,
        label: impl Into<String>,
        description: Option<&str>,
        aliases: &[&str],
        command: impl BasicCommand + 'static,
    ) -> Result<BTreeSet<String>, CommandSyntaxError> {
        self.register_for(
            owner,
            Self::basic_node(label.into(), command),
            description,
            aliases,
        )
    }

    fn basic_node(label: String, command: impl BasicCommand + 'static) -> CommandNode {
        let command = Rc::new(command);
        let permission = command.clone();
        let suggest = command.clone();
        let execute = command.clone();
        Self::literal(label)
            .requires(move |source| permission.can_use(source.sender()))
            .executes(move |context| {
                command.execute(context.source(), &[])?;
                Ok(1)
            })
            .then(
                Self::argument("args", StringArgument::Greedy)
                    .suggests(move |context, builder| {
                        let remaining = builder.remaining();
                        let mut args: Vec<_> = remaining
                            .split(brigadier_whitespace)
                            .filter(|arg| !arg.is_empty())
                            .collect();
                        if remaining.ends_with(' ') {
                            args.push("");
                        }
                        let offset = builder.input().rfind(' ').map_or(0, |index| index + 1);
                        let Ok(mut shifted) = builder.create_offset(offset) else {
                            return builder.build();
                        };
                        for suggestion in suggest.suggest(context.source(), &args) {
                            shifted.suggest(suggestion);
                        }
                        shifted.build()
                    })
                    .executes(move |context| {
                        let args: Vec<_> = context
                            .argument::<String>("args")?
                            .split(' ')
                            .filter(|arg| !arg.is_empty())
                            .collect();
                        execute.execute(context.source(), &args)?;
                        Ok(1)
                    }),
            )
    }
}

impl Registrar for Commands {
    fn set_current_owner(&mut self, owner: Option<&PluginMeta>) {
        self.owner = owner.cloned();
    }

    fn set_valid(&mut self, valid: bool) {
        self.valid = valid;
    }
}
