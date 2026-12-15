//! Paper's API dispatcher and the legacy Bukkit forwarding view share one tree.

use super::arguments::{
    ArgumentType, ArgumentValue, NativeArgument, NativeKind, NativeResolution, NativeValue,
    SignedMessage, StringReader, Suggestion,
};
use super::builtins::PaperCommandHost;
use super::registry::{PaperRegistryAccess, RegistryError};
use super::source::{Location, PaperCommandSourceStack, SenderHandle, SourceHost};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandError {
    Syntax { cursor: usize, message: String },
    Unavailable(&'static str),
    InvalidLabel(String),
    InvalidTree(String),
    UnknownCommand,
    NoContext,
    Permission,
    RequiresEntity,
    RequiresPlayer,
    Registry(RegistryError),
    Host(String),
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for CommandError {}
impl From<RegistryError> for CommandError {
    fn from(error: RegistryError) -> Self {
        Self::Registry(error)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommandHandle(pub u64);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PluginMeta {
    pub handle: u64,
    pub namespace: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApiCommandMeta {
    pub plugin: Option<PluginMeta>,
    pub description: Option<String>,
    pub aliases: Vec<String>,
    pub help_namespace: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BuildContext(pub u64);

pub trait CommandHost: SourceHost {
    fn registries(&self) -> Option<&PaperRegistryAccess> {
        None
    }

    fn parse_native(
        &self,
        _kind: NativeKind,
        reader: &mut StringReader<'_>,
        _source: PaperCommandSourceStack,
    ) -> Result<u64, CommandError> {
        Err(reader.error("native argument unavailable"))
    }

    fn resolve_native(
        &mut self,
        _argument: &NativeArgument,
        _source: PaperCommandSourceStack,
        _request: NativeResolution,
    ) -> Result<NativeValue, CommandError> {
        Err(CommandError::Unavailable("native argument resolver"))
    }

    fn suggest_native(
        &self,
        _kind: NativeKind,
        _prefix: &str,
        _source: PaperCommandSourceStack,
    ) -> Vec<String> {
        Vec::new()
    }

    fn run_command(
        &mut self,
        _handle: CommandHandle,
        _context: &CommandContext<'_>,
    ) -> Result<i32, CommandError> {
        Err(CommandError::Unavailable("command callback"))
    }

    fn can_use(&self, _handle: CommandHandle, _sender: SenderHandle) -> bool {
        true
    }

    fn execute_legacy(
        &mut self,
        _handle: CommandHandle,
        _source: PaperCommandSourceStack,
        _label: &str,
        _args: &[&str],
    ) -> Result<bool, CommandError> {
        Err(CommandError::Unavailable("legacy command callback"))
    }

    fn suggest_legacy(
        &mut self,
        _handle: CommandHandle,
        _source: PaperCommandSourceStack,
        _label: &str,
        _args: &[&str],
        _position: Option<Location>,
    ) -> Result<Vec<String>, CommandError> {
        Ok(Vec::new())
    }

    fn bukkit_tab_complete(
        &mut self,
        _sender: SenderHandle,
        _input: &str,
        _position: Location,
        completions: Vec<String>,
    ) -> Option<Vec<String>> {
        Some(completions)
    }

    fn report_tab_complete_error(
        &mut self,
        _sender: SenderHandle,
        _input: &str,
        _error: &CommandError,
    ) {
    }

    fn resolve_signed_message(
        &mut self,
        _source: PaperCommandSourceStack,
        _name: &str,
        _content: &str,
    ) -> Result<SignedMessage, CommandError> {
        Err(CommandError::Unavailable("signed message resolver"))
    }

    fn paper(&mut self) -> Option<&mut dyn PaperCommandHost> {
        None
    }
}

#[derive(Clone, Debug)]
pub struct CommandContext<'a> {
    pub input: &'a str,
    pub label: &'a str,
    pub source: PaperCommandSourceStack,
    pub arguments: BTreeMap<String, ArgumentValue>,
}

impl CommandContext<'_> {
    pub fn argument(&self, name: &str) -> Option<&ArgumentValue> {
        self.arguments.get(name)
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        match self.argument(name) {
            Some(ArgumentValue::Text(value)) => Some(value),
            _ => None,
        }
    }

    pub fn resolve_signed_message(
        &self,
        name: &str,
        host: &mut dyn CommandHost,
    ) -> Result<SignedMessage, CommandError> {
        match self.argument(name) {
            Some(ArgumentValue::SignedMessage(content)) => {
                host.resolve_signed_message(self.source, name, content)
            }
            _ => Err(CommandError::InvalidTree(name.into())),
        }
    }
}

type Execute = dyn Fn(&PaperCommands, &mut dyn CommandHost, &CommandContext<'_>) -> Result<i32, CommandError>
    + Send
    + Sync;
type Suggest = dyn Fn(&mut dyn CommandHost, &CommandContext<'_>, &str) -> Result<Vec<String>, CommandError>
    + Send
    + Sync;
type ParseArgument = dyn Fn(
        &mut StringReader<'_>,
        PaperCommandSourceStack,
        &dyn CommandHost,
    ) -> Result<ArgumentValue, CommandError>
    + Send
    + Sync;
type Require = dyn Fn(&dyn CommandHost, PaperCommandSourceStack) -> bool + Send + Sync;
type Forward = dyn Fn(
        &mut dyn CommandHost,
        &CommandContext<'_>,
    ) -> Result<Vec<PaperCommandSourceStack>, CommandError>
    + Send
    + Sync;

#[derive(Clone)]
struct Redirect {
    target: Vec<String>,
    forward: Option<Arc<Forward>>,
    fork: bool,
}

#[derive(Clone)]
enum NodeKind {
    Literal,
    Argument(ArgumentType),
}

#[derive(Clone)]
pub struct CommandNode {
    name: String,
    kind: NodeKind,
    children: Vec<Self>,
    execute: Option<Arc<Execute>>,
    suggest: Option<Arc<Suggest>>,
    parse_argument: Option<Arc<ParseArgument>>,
    requires: Option<Arc<Require>>,
    redirect: Option<Redirect>,
}

impl CommandNode {
    fn new(name: impl Into<String>, kind: NodeKind) -> Self {
        Self {
            name: name.into(),
            kind,
            children: Vec::new(),
            execute: None,
            suggest: None,
            parse_argument: None,
            requires: None,
            redirect: None,
        }
    }
    pub fn literal(name: impl Into<String>) -> Self {
        Self::new(name, NodeKind::Literal)
    }
    pub fn argument(name: impl Into<String>, kind: ArgumentType) -> Self {
        Self::new(name, NodeKind::Argument(kind))
    }
    pub fn custom_argument(
        name: impl Into<String>,
        client: ArgumentType,
        server: impl Fn(
            &mut StringReader<'_>,
            PaperCommandSourceStack,
            &dyn CommandHost,
        ) -> Result<ArgumentValue, CommandError>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        let mut node = Self::argument(name, client);
        node.parse_argument = Some(Arc::new(server));
        node
    }

    fn parse_value(
        &self,
        kind: ArgumentType,
        reader: &mut StringReader<'_>,
        source: PaperCommandSourceStack,
        host: &dyn CommandHost,
    ) -> Result<ArgumentValue, CommandError> {
        if let Some(parse) = &self.parse_argument {
            let start = reader.cursor();
            let value = parse(reader, source, host)?;
            if reader.cursor() <= start {
                return Err(reader.error("expected argument"));
            }
            Ok(value)
        } else {
            kind.parse(reader, source, host)
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn children(&self) -> &[Self] {
        &self.children
    }

    pub fn then(mut self, child: Self) -> Self {
        self.children.push(child);
        self
    }

    pub fn executes(
        mut self,
        execute: impl Fn(&mut dyn CommandHost, &CommandContext<'_>) -> Result<i32, CommandError>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.execute = Some(Arc::new(move |_, host, context| execute(host, context)));
        self
    }

    pub(crate) fn executes_with_dispatcher(
        mut self,
        execute: impl Fn(
            &PaperCommands,
            &mut dyn CommandHost,
            &CommandContext<'_>,
        ) -> Result<i32, CommandError>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.execute = Some(Arc::new(execute));
        self
    }

    pub fn executes_handle(self, handle: CommandHandle) -> Self {
        self.executes(move |host, context| host.run_command(handle, context))
    }

    pub fn suggests(
        mut self,
        suggest: impl Fn(
            &mut dyn CommandHost,
            &CommandContext<'_>,
            &str,
        ) -> Result<Vec<String>, CommandError>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.suggest = Some(Arc::new(suggest));
        self
    }

    pub fn requires(
        mut self,
        requires: impl Fn(&dyn CommandHost, PaperCommandSourceStack) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.requires = Some(Arc::new(requires));
        self
    }

    pub fn permission(self, permission: impl Into<String>) -> Self {
        let permission = permission.into();
        self.requires(move |host, source| {
            source
                .sender(host)
                .is_ok_and(|sender| host.has_permission(sender, &permission))
        })
    }

    pub fn redirect(mut self, target: Vec<String>) -> Self {
        self.redirect = Some(Redirect {
            target,
            forward: None,
            fork: false,
        });
        self
    }

    pub fn forward(
        mut self,
        target: Vec<String>,
        fork: bool,
        modifier: impl Fn(
            &mut dyn CommandHost,
            &CommandContext<'_>,
        ) -> Result<Vec<PaperCommandSourceStack>, CommandError>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.redirect = Some(Redirect {
            target,
            forward: Some(Arc::new(modifier)),
            fork,
        });
        self
    }

    pub fn copy_literal(&self, name: impl Into<String>) -> Self {
        let mut copy = self.clone();
        copy.name = name.into();
        copy
    }

    fn allowed(&self, host: &dyn CommandHost, source: PaperCommandSourceStack) -> bool {
        self.requires
            .as_ref()
            .is_none_or(|requires| requires(host, source))
    }

    fn usage(&self) -> String {
        match self.kind {
            NodeKind::Literal => self.name.clone(),
            NodeKind::Argument(_) => format!("<{}>", self.name),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommandOrigin {
    Vanilla,
    Api,
    Bukkit,
}

pub enum ApiNode<'a> {
    Command(&'a CommandNode),
    Shadow(ShadowBrigNode<'a>),
}

pub struct ShadowBrigNode<'a> {
    label: &'a str,
}

impl ShadowBrigNode<'_> {
    pub fn name(&self) -> &str {
        self.label
    }
    pub fn redirect_path(&self) -> Vec<String> {
        vec![self.label.into()]
    }
}

#[derive(Clone)]
struct Root {
    node: CommandNode,
    origin: CommandOrigin,
    meta: Option<ApiCommandMeta>,
    bukkit: Option<CommandHandle>,
}

/// An owned command-map entry suitable for removal and reinsertion during reload.
pub struct DetachedCommand(Root);

impl DetachedCommand {
    pub fn label(&self) -> &str {
        &self.0.node.name
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClientNode {
    pub name: String,
    pub argument_type: Option<ArgumentType>,
    pub executable: bool,
    pub ask_server_for_suggestions: bool,
    pub redirect: Option<Vec<String>>,
    pub children: Vec<Self>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommandView {
    pub label: String,
    pub usage: String,
    pub origin: CommandOrigin,
    pub meta: Option<ApiCommandMeta>,
    pub bukkit: Option<CommandHandle>,
}

/// Registration access follows the lifecycle scope. Dispatch uses the internal
/// tree so commands remain executable once the registrar is invalidated.
#[derive(Default)]
pub struct PaperCommands {
    roots: BTreeMap<String, Root>,
    owner: Option<PluginMeta>,
    context: Option<BuildContext>,
    invalid: bool,
}

impl PaperCommands {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_dispatcher(&mut self, context: BuildContext) {
        self.roots.clear();
        self.context = Some(context);
        self.invalid = false;
    }
    pub fn set_current_context(&mut self, owner: Option<PluginMeta>) {
        self.owner = owner;
    }
    pub fn invalidate(&mut self) {
        self.invalid = true;
    }
    pub fn set_valid(&mut self) {
        self.invalid = false;
    }
    pub fn build_context(&self) -> Result<BuildContext, CommandError> {
        self.context
            .ok_or(CommandError::Unavailable("build context"))
    }
    fn registrar(&self) -> Result<(), CommandError> {
        if self.invalid || self.context.is_none() {
            Err(CommandError::Unavailable("dispatcher"))
        } else {
            Ok(())
        }
    }

    pub fn register(
        &mut self,
        node: CommandNode,
        description: Option<String>,
        aliases: &[&str],
    ) -> Result<BTreeSet<String>, CommandError> {
        let owner = self.owner.clone().ok_or(CommandError::NoContext)?;
        self.register_for(owner, node, description, aliases)
    }

    pub fn register_for(
        &mut self,
        owner: PluginMeta,
        node: CommandNode,
        description: Option<String>,
        aliases: &[&str],
    ) -> Result<BTreeSet<String>, CommandError> {
        let namespace = owner.namespace.clone();
        self.register_internal(Some(owner), &namespace, None, node, description, aliases)
    }

    pub fn register_internal(
        &mut self,
        plugin: Option<PluginMeta>,
        namespace: &str,
        help_namespace: Option<String>,
        node: CommandNode,
        description: Option<String>,
        aliases: &[&str],
    ) -> Result<BTreeSet<String>, CommandError> {
        self.registrar()?;
        validate_root(&node)?;
        validate_namespace(namespace)?;
        for alias in aliases {
            validate_label(alias)?;
        }
        let meta = ApiCommandMeta {
            plugin,
            description,
            aliases: Vec::new(),
            help_namespace,
        };
        let primary = node.name.clone();
        let fallback = format!("{namespace}:{primary}");
        let qualified = node.copy_literal(&fallback);
        for command in [qualified.clone(), node] {
            self.put(command, CommandOrigin::Api, Some(meta.clone()), None, true);
        }
        let mut registered_aliases = Vec::new();
        for alias in aliases {
            for name in [(*alias).to_string(), format!("{namespace}:{alias}")] {
                if self.put(
                    qualified.copy_literal(&name),
                    CommandOrigin::Api,
                    Some(meta.clone()),
                    None,
                    false,
                ) {
                    registered_aliases.push(name);
                }
            }
        }
        for label in [&primary, &fallback] {
            if let Some(meta) = self
                .roots
                .get_mut(label)
                .and_then(|root| root.meta.as_mut())
            {
                meta.aliases.clone_from(&registered_aliases);
            }
        }
        Ok(registered_aliases
            .into_iter()
            .chain([primary, fallback])
            .collect())
    }

    pub fn register_vanilla(&mut self, node: CommandNode) -> Result<(), CommandError> {
        self.build_context()?;
        validate_root(&node)?;
        self.put(node, CommandOrigin::Vanilla, None, None, true);
        Ok(())
    }

    pub fn register_basic(
        &mut self,
        label: &str,
        handle: CommandHandle,
        description: Option<String>,
        aliases: &[&str],
    ) -> Result<BTreeSet<String>, CommandError> {
        self.register(legacy_node(label, handle, false), description, aliases)
    }

    pub fn put_bukkit(
        &mut self,
        label: &str,
        handle: CommandHandle,
    ) -> Result<Option<CommandView>, CommandError> {
        self.put_bukkit_node(legacy_node(label, handle, true), Some(handle), true)
    }

    pub(crate) fn put_bukkit_node(
        &mut self,
        node: CommandNode,
        handle: Option<CommandHandle>,
        replace: bool,
    ) -> Result<Option<CommandView>, CommandError> {
        self.build_context()?;
        validate_root(&node)?;
        let previous = self.view(&node.name);
        if replace || previous.is_none() {
            self.put(node, CommandOrigin::Bukkit, None, handle, replace);
        }
        Ok(previous)
    }

    fn put(
        &mut self,
        node: CommandNode,
        origin: CommandOrigin,
        meta: Option<ApiCommandMeta>,
        bukkit: Option<CommandHandle>,
        replace: bool,
    ) -> bool {
        if !replace
            && self
                .roots
                .get(&node.name)
                .is_some_and(|root| root.origin != CommandOrigin::Vanilla)
        {
            return false;
        }
        self.roots.insert(
            node.name.clone(),
            Root {
                node,
                origin,
                meta,
                bukkit,
            },
        );
        true
    }

    pub fn move_bukkit_commands_from(&mut self, old: &Self) -> Result<(), CommandError> {
        self.build_context()?;
        for (label, root) in &old.roots {
            if root.origin == CommandOrigin::Bukkit {
                self.roots.insert(label.clone(), root.clone());
            }
        }
        Ok(())
    }

    pub fn view(&self, label: &str) -> Option<CommandView> {
        let root = self.roots.get(label)?;
        let usage_node = root
            .node
            .redirect
            .as_ref()
            .and_then(|redirect| self.find(&redirect.target))
            .unwrap_or(&root.node);
        let usage = if usage_node.children.is_empty() {
            root.node.usage()
        } else {
            usage_node
                .children
                .iter()
                .map(|child| format!("{} {}", root.node.usage(), smart_usage(child)))
                .collect::<Vec<_>>()
                .join("\n")
        };
        Some(CommandView {
            label: label.into(),
            usage,
            origin: root.origin,
            meta: root.meta.clone(),
            bukkit: root.bukkit,
        })
    }

    pub fn client_tree(
        &self,
        source: PaperCommandSourceStack,
        host: &dyn CommandHost,
    ) -> Vec<ClientNode> {
        fn project(
            node: &CommandNode,
            source: PaperCommandSourceStack,
            host: &dyn CommandHost,
        ) -> Option<ClientNode> {
            if !node.allowed(host, source) {
                return None;
            }
            Some(ClientNode {
                name: node.name.clone(),
                argument_type: match node.kind {
                    NodeKind::Literal => None,
                    NodeKind::Argument(kind) => Some(kind),
                },
                executable: node.execute.is_some(),
                ask_server_for_suggestions: node.suggest.is_some(),
                redirect: node
                    .redirect
                    .as_ref()
                    .map(|redirect| redirect.target.clone()),
                children: node
                    .children
                    .iter()
                    .filter_map(|child| project(child, source, host))
                    .collect(),
            })
        }
        self.roots
            .values()
            .filter_map(|root| project(&root.node, source, host))
            .collect()
    }

    /// Vanilla roots are visible as opaque redirect targets in the API view.
    pub fn api_node(&self, label: &str) -> Result<Option<ApiNode<'_>>, CommandError> {
        self.registrar()?;
        Ok(self.roots.get(label).map(|root| match root.origin {
            CommandOrigin::Api => ApiNode::Command(&root.node),
            _ => ApiNode::Shadow(ShadowBrigNode {
                label: &root.node.name,
            }),
        }))
    }

    pub fn labels(&self) -> impl Iterator<Item = &str> {
        self.roots.keys().map(String::as_str)
    }
    pub fn remove(&mut self, label: &str) -> Option<CommandView> {
        let view = self.view(label)?;
        self.roots.remove(label);
        Some(view)
    }
    pub fn detach(&mut self, label: &str) -> Option<DetachedCommand> {
        self.roots.remove(label).map(DetachedCommand)
    }

    pub fn restore(
        &mut self,
        command: DetachedCommand,
    ) -> Result<Option<DetachedCommand>, CommandError> {
        self.build_context()?;
        Ok(self
            .roots
            .insert(command.0.node.name.clone(), command.0)
            .map(DetachedCommand))
    }

    pub fn clear(&mut self) {
        self.roots.clear();
    }

    fn find(&self, path: &[String]) -> Option<&CommandNode> {
        let (label, children) = path.split_first()?;
        let mut node = &self.roots.get(label)?.node;
        for label in children {
            node = node.children.iter().find(|child| &child.name == label)?;
        }
        Some(node)
    }

    pub fn dispatch(
        &self,
        input: &str,
        source: PaperCommandSourceStack,
        host: &mut dyn CommandHost,
    ) -> Result<i32, CommandError> {
        let mut reader = StringReader::new(input);
        if reader.peek() == Some('/') {
            reader.read_char();
        }
        let label = reader.token();
        let root = self.roots.get(label).ok_or(CommandError::UnknownCommand)?;
        if !root.node.allowed(host, source) {
            return Err(CommandError::Permission);
        }
        let context = CommandContext {
            input,
            label,
            source,
            arguments: BTreeMap::new(),
        };
        let matched = self.parse(&root.node, reader.cursor(), context, host, Vec::new(), 0)?;
        let mut contexts = vec![matched.context];
        let mut forked = false;
        for (redirect, arguments) in matched.redirects {
            forked |= redirect.fork;
            if let Some(forward) = &redirect.forward {
                let mut next = Vec::new();
                for context in contexts {
                    let redirect_context = CommandContext {
                        arguments: arguments.clone(),
                        ..context.clone()
                    };
                    match forward(host, &redirect_context) {
                        Ok(sources) => {
                            next.extend(sources.into_iter().map(|source| CommandContext {
                                source,
                                ..context.clone()
                            }))
                        }
                        Err(error) if !forked => return Err(error),
                        Err(_) => {}
                    }
                }
                contexts = next;
            }
        }
        let mut sum = 0i32;
        let mut successes = 0i32;
        for context in contexts {
            match (matched.execute)(self, host, &context) {
                Ok(result) => {
                    sum = sum.saturating_add(result);
                    successes = successes.saturating_add(1);
                }
                Err(error) if !forked => return Err(error),
                Err(_) => {}
            }
        }
        Ok(if forked { successes } else { sum })
    }

    fn parse<'a, 'b>(
        &'a self,
        node: &'a CommandNode,
        cursor: usize,
        mut context: CommandContext<'b>,
        host: &dyn CommandHost,
        mut redirects: Vec<RedirectStep<'a>>,
        depth: usize,
    ) -> Result<Match<'a, 'b>, CommandError> {
        let mut reader = StringReader::new(context.input);
        reader.set_cursor(cursor)?;
        if depth >= MAX_DEPTH {
            return Err(reader.error("command is too deeply nested"));
        }
        reader.skip_spaces();
        if reader.peek().is_none() {
            return node
                .execute
                .as_deref()
                .map(|execute| Match {
                    context,
                    execute,
                    redirects,
                })
                .ok_or_else(|| CommandError::Syntax {
                    cursor,
                    message: "incomplete command".into(),
                });
        }
        if cursor == reader.cursor() {
            return Err(reader.error("expected argument separator"));
        }
        let start = reader.cursor();
        let children = if let Some(redirect) = &node.redirect {
            redirects.push((redirect, std::mem::take(&mut context.arguments)));
            if redirect.target.is_empty() {
                return self.parse_root_redirect(start, context, host, redirects, depth);
            }
            &self
                .find(&redirect.target)
                .ok_or_else(|| reader.error("missing redirect target"))?
                .children
        } else {
            &node.children
        };
        let token = reader.token();
        let literal = children
            .iter()
            .find(|child| matches!(child.kind, NodeKind::Literal) && child.name == token);
        let mut best = CommandError::Syntax {
            cursor: start,
            message: "unknown argument".into(),
        };
        for child in children.iter().filter(|child| {
            literal.map_or(matches!(child.kind, NodeKind::Argument(_)), |literal| {
                std::ptr::eq(*child, literal)
            })
        }) {
            if !child.allowed(host, context.source) {
                continue;
            }
            let mut candidate = context.clone();
            let result = (|| {
                reader.set_cursor(start)?;
                match child.kind {
                    NodeKind::Literal => {
                        reader.token();
                    }
                    NodeKind::Argument(kind) => {
                        let value = child.parse_value(kind, &mut reader, candidate.source, host)?;
                        candidate.arguments.insert(child.name.clone(), value);
                    }
                }
                self.parse(
                    child,
                    reader.cursor(),
                    candidate,
                    host,
                    redirects.clone(),
                    depth + 1,
                )
            })();
            match result {
                Ok(result) => return Ok(result),
                Err(error) if error_position(&error) >= error_position(&best) => best = error,
                Err(_) => {}
            }
        }
        Err(best)
    }

    fn parse_root_redirect<'a, 'b>(
        &'a self,
        cursor: usize,
        context: CommandContext<'b>,
        host: &dyn CommandHost,
        redirects: Vec<RedirectStep<'a>>,
        depth: usize,
    ) -> Result<Match<'a, 'b>, CommandError> {
        let mut reader = StringReader::new(context.input);
        reader.set_cursor(cursor)?;
        let root = self
            .roots
            .get(reader.token())
            .ok_or(CommandError::UnknownCommand)?;
        if !root.node.allowed(host, context.source) {
            return Err(CommandError::Permission);
        }
        self.parse(
            &root.node,
            reader.cursor(),
            context,
            host,
            redirects,
            depth + 1,
        )
    }

    pub fn suggest(
        &self,
        input: &str,
        cursor: usize,
        source: PaperCommandSourceStack,
        host: &mut dyn CommandHost,
    ) -> Result<Vec<Suggestion>, CommandError> {
        let input = input.get(..cursor).ok_or_else(|| CommandError::Syntax {
            cursor,
            message: "invalid cursor".into(),
        })?;
        let mut reader = StringReader::new(input);
        if reader.peek() == Some('/') {
            reader.read_char();
        }
        let start = reader.cursor();
        let label = reader.token();
        let mut suggestions = Vec::new();
        if reader.peek().is_none() {
            self.suggest_roots(label, start..cursor, source, host, &mut suggestions);
        } else if let Some(root) = self
            .roots
            .get(label)
            .filter(|root| root.node.allowed(host, source))
        {
            reader.skip_spaces();
            let context = CommandContext {
                input,
                label,
                source,
                arguments: BTreeMap::new(),
            };
            self.suggest_children(
                &root.node,
                reader.cursor(),
                &context,
                host,
                &mut suggestions,
                0,
            )?;
        }
        suggestions.sort_by(|a, b| {
            (a.range.start, a.range.end, &a.text).cmp(&(b.range.start, b.range.end, &b.text))
        });
        suggestions.dedup();
        Ok(suggestions)
    }

    fn suggest_roots(
        &self,
        prefix: &str,
        range: std::ops::Range<usize>,
        source: PaperCommandSourceStack,
        host: &dyn CommandHost,
        output: &mut Vec<Suggestion>,
    ) {
        output.extend(
            self.roots
                .iter()
                .filter(|(label, root)| {
                    label.starts_with(&prefix.to_ascii_lowercase())
                        && label.as_str() != prefix
                        && root.node.allowed(host, source)
                })
                .map(|(label, _)| Suggestion {
                    range: range.clone(),
                    text: label.clone(),
                }),
        );
    }

    fn suggest_children(
        &self,
        parent: &CommandNode,
        start: usize,
        context: &CommandContext<'_>,
        host: &mut dyn CommandHost,
        output: &mut Vec<Suggestion>,
        depth: usize,
    ) -> Result<(), CommandError> {
        if depth >= MAX_DEPTH {
            return Ok(());
        }
        let input = context.input;
        let remaining = &input[start..];
        if let Some(redirect) = &parent.redirect
            && redirect.target.is_empty()
        {
            let token = remaining.split(' ').next().unwrap_or_default();
            if token == remaining {
                self.suggest_roots(token, start..input.len(), context.source, host, output);
            } else if let Some(root) = self
                .roots
                .get(token)
                .filter(|root| root.node.allowed(host, context.source))
            {
                let next = start + token.len();
                let next = input.len() - input[next..].trim_start_matches(' ').len();
                self.suggest_children(&root.node, next, context, host, output, depth + 1)?;
            }
            return Ok(());
        }
        let children = match &parent.redirect {
            Some(redirect) => self
                .find(&redirect.target)
                .map(|target| target.children.as_slice())
                .unwrap_or_default(),
            None => &parent.children,
        };
        let first = remaining.split(' ').next().unwrap_or_default();
        let literal = children
            .iter()
            .find(|child| child.name == first && matches!(child.kind, NodeKind::Literal));
        for child in children {
            if !child.allowed(host, context.source) {
                continue;
            }
            match child.kind {
                NodeKind::Literal if child.name == first && remaining.len() > first.len() => {
                    let next = input.len() - remaining[first.len()..].trim_start_matches(' ').len();
                    self.suggest_children(child, next, context, host, output, depth + 1)?;
                }
                NodeKind::Literal
                    if child.name.starts_with(&remaining.to_ascii_lowercase())
                        && child.name != remaining =>
                {
                    output.push(Suggestion {
                        range: start..input.len(),
                        text: child.name.clone(),
                    });
                }
                NodeKind::Argument(kind) if literal.is_none() => {
                    let mut reader = StringReader::new(input);
                    reader.set_cursor(start)?;
                    let parsed = child.parse_value(kind, &mut reader, context.source, host);
                    if let Ok(value) = parsed
                        && reader.peek() == Some(' ')
                    {
                        reader.skip_spaces();
                        let mut context = context.clone();
                        context.arguments.insert(child.name.clone(), value);
                        self.suggest_children(
                            child,
                            reader.cursor(),
                            &context,
                            host,
                            output,
                            depth + 1,
                        )?;
                        continue;
                    }
                    let (offset, suggestions) = if let Some(suggest) = &child.suggest {
                        let offset = if matches!(kind, ArgumentType::GreedyString) {
                            input
                                .rfind(' ')
                                .map_or(start, |index| (index + 1).max(start))
                        } else {
                            start
                        };
                        (offset, suggest(host, context, remaining)?)
                    } else {
                        (start, kind.suggestions(remaining, context.source, host))
                    };
                    output.extend(
                        suggestions
                            .into_iter()
                            .filter(|value| value != &input[offset..])
                            .map(|text| Suggestion {
                                range: offset..input.len(),
                                text,
                            }),
                    );
                }
                _ => {}
            }
        }
        Ok(())
    }
}

type RedirectStep<'a> = (&'a Redirect, BTreeMap<String, ArgumentValue>);

struct Match<'a, 'b> {
    context: CommandContext<'b>,
    execute: &'a Execute,
    redirects: Vec<RedirectStep<'a>>,
}

fn error_position(error: &CommandError) -> usize {
    match error {
        CommandError::Syntax { cursor, .. } => *cursor,
        _ => usize::MAX,
    }
}

const MAX_DEPTH: usize = 256;

fn validate_namespace(name: &str) -> Result<(), CommandError> {
    if !name.is_empty()
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_.-".contains(&byte)
        })
    {
        Ok(())
    } else {
        Err(CommandError::InvalidLabel(name.into()))
    }
}

fn validate_label(name: &str) -> Result<(), CommandError> {
    if name.is_empty()
        || name
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || ch == '/')
    {
        return Err(CommandError::InvalidLabel(name.into()));
    }
    Ok(())
}

fn validate_root(node: &CommandNode) -> Result<(), CommandError> {
    if !matches!(node.kind, NodeKind::Literal) {
        return Err(CommandError::InvalidTree(node.name.clone()));
    }
    let mut stack = vec![(node, 0)];
    while let Some((node, depth)) = stack.pop() {
        validate_label(&node.name)?;
        if depth >= MAX_DEPTH || node.redirect.is_some() && !node.children.is_empty() {
            return Err(CommandError::InvalidTree(node.name.clone()));
        }
        let mut seen = BTreeSet::new();
        for child in &node.children {
            if !seen.insert(child.name.as_str()) {
                return Err(CommandError::InvalidTree(child.name.clone()));
            }
            stack.push((child, depth + 1));
        }
    }
    Ok(())
}

fn smart_usage(node: &CommandNode) -> String {
    let mut result = node.usage();
    let usage = match node.children.as_slice() {
        [] => return result,
        [child] => smart_usage(child),
        children => format!(
            "({})",
            children
                .iter()
                .map(CommandNode::usage)
                .collect::<Vec<_>>()
                .join("|")
        ),
    };
    result.push(' ');
    if node.execute.is_some() {
        result.push_str(&format!("[{usage}]"));
    } else {
        result.push_str(&usage);
    }
    result
}

fn legacy_node(label: &str, handle: CommandHandle, bukkit: bool) -> CommandNode {
    let bukkit_label = label.to_string();
    let execute = move |host: &mut dyn CommandHost, context: &CommandContext<'_>| {
        let args: Vec<_> = context
            .text("args")
            .unwrap_or_default()
            .split(' ')
            .filter(|arg| !arg.is_empty())
            .collect();
        let label = if bukkit { &bukkit_label } else { context.label };
        host.execute_legacy(handle, context.source, label, &args)?;
        Ok(1)
    };
    let bukkit_label = label.to_string();
    let args_node = CommandNode::argument("args", ArgumentType::GreedyString)
        .executes(execute.clone())
        .suggests(move |host, context, remaining| {
            let (label, args, location) = if bukkit {
                (
                    bukkit_label.as_str(),
                    remaining.split(' ').collect::<Vec<_>>(),
                    Some(context.source.location(host)?),
                )
            } else {
                let mut args: Vec<_> = remaining.split_whitespace().collect();
                if remaining.ends_with(' ') {
                    args.push("");
                }
                (context.label, args, None)
            };
            let mut suggestions =
                host.suggest_legacy(handle, context.source, label, &args, location);
            if let Some(location) = location {
                let sender = context.source.sender(host)?;
                if let Err(error) = suggestions {
                    host.report_tab_complete_error(sender, remaining, &error);
                    context.source.send_failure(
                        host,
                        "An internal error occurred while attempting to tab-complete this command",
                    )?;
                    suggestions = Ok(Vec::new());
                }
                if host.sender_is_player(sender) {
                    return Ok(host
                        .bukkit_tab_complete(sender, context.input, location, suggestions?)
                        .unwrap_or_default());
                }
            }
            suggestions
        });
    CommandNode::literal(label)
        .executes(execute)
        .then(args_node)
        .requires(move |host, source| {
            bukkit && host.is_null_source(source.0)
                || source
                    .sender(host)
                    .is_ok_and(|sender| host.can_use(handle, sender))
        })
}
