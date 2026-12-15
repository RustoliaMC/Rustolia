//! Legacy command senders, registration, dispatch, and completion.
pub mod defaults;

use super::configuration::Value;
use super::conversations::Conversable;
use std::collections::BTreeMap;
use std::fmt;
use std::net::SocketAddr;
use std::sync::Arc;

pub trait CommandSender {
    fn name(&self) -> &str;
    fn send_message(&mut self, message: &str);
    fn has_permission(&self, permission: &str) -> bool;
    fn send_messages(&mut self, messages: &[&str]) {
        for message in messages {
            self.send_message(message);
        }
    }
    fn send_message_from(&mut self, _: Option<[u8; 16]>, message: &str) {
        self.send_message(message);
    }
    fn is_player(&self) -> bool {
        false
    }
    fn is_console(&self) -> bool {
        false
    }
    fn can_see_player(&self, _: &str) -> bool {
        true
    }
    fn command_block_output(&self) -> bool {
        true
    }
}
pub trait ConsoleCommandSender: CommandSender + Conversable {}
pub trait RemoteConsoleCommandSender: CommandSender {
    fn address(&self) -> SocketAddr;
}
pub trait BlockCommandSender: CommandSender {
    fn block(&self) -> (String, [i32; 3]);
}
pub trait ProxiedCommandSender: CommandSender {
    fn caller(&self) -> &dyn CommandSender;
    fn callee(&self) -> &dyn CommandSender;
    fn caller_mut(&mut self) -> &mut dyn CommandSender;
}
pub trait MessageCommandSender: CommandSender {}

#[derive(Default, Debug)]
pub struct BufferedCommandSender {
    buffer: String,
}
impl BufferedCommandSender {
    pub fn buffer(&self) -> &str {
        &self.buffer
    }
    pub fn reset(&mut self) {
        self.buffer.clear();
    }
}
impl CommandSender for BufferedCommandSender {
    fn name(&self) -> &str {
        ""
    }
    fn has_permission(&self, _: &str) -> bool {
        false
    }
    fn send_message(&mut self, message: &str) {
        self.buffer.push_str(message);
        self.buffer.push('\n');
    }
}
impl MessageCommandSender for BufferedCommandSender {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CommandException {
    Execution(String),
    DisabledPlugin(String),
    AliasLoop(String),
}
impl fmt::Display for CommandException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Execution(message) => f.write_str(message),
            Self::DisabledPlugin(plugin) => write!(f, "Plugin {plugin} is disabled"),
            Self::AliasLoop(label) => write!(f, "Command alias cycle or nesting limit at {label}"),
        }
    }
}
impl std::error::Error for CommandException {}
pub type CommandResult<T> = Result<T, CommandException>;

#[derive(Clone, Debug, PartialEq)]
pub struct CommandLocation {
    pub world: String,
    pub position: [f64; 3],
}

/// Services provided by the server that owns the command map.
pub trait CommandServer {
    fn permission_message(&self) -> &str {
        "I'm sorry, but you do not have permission to perform this command."
    }
    fn online_players(&self) -> Vec<String> {
        Vec::new()
    }
    fn suggest_player_names(&self) -> bool {
        true
    }
    fn command_failed(&mut self, _: &str, _: &CommandException) {}
    fn help_topics(&self) -> Vec<defaults::HelpTopic> {
        Vec::new()
    }
    fn plugins(&self) -> Vec<defaults::PluginDescription> {
        Vec::new()
    }
    fn reload_permissions(&mut self) {}
    fn reload_command_aliases(&mut self) -> bool {
        false
    }
    fn reload_confirmed(&self) -> bool {
        false
    }
    fn reload(&mut self) -> CommandResult<()> {
        Err(CommandException::Execution("Reload unavailable".into()))
    }
    fn broadcast_administrative(&mut self, _: &dyn CommandSender, _: &str, _: bool) {}
    fn version_message(&mut self) -> String {
        "Unknown version, custom build?".into()
    }
}
impl CommandServer for () {}

pub struct CommandCall<'a> {
    pub sender: &'a mut dyn CommandSender,
    pub server: &'a mut dyn CommandServer,
    pub label: &'a str,
    pub args: &'a [&'a str],
}
pub trait CommandExecutor: Send + Sync {
    fn on_command(&self, command: &Command, call: &mut CommandCall<'_>) -> CommandResult<bool>;
    fn tab_completer(&self) -> Option<&dyn TabCompleter> {
        None
    }
}
impl<F> CommandExecutor for F
where
    F: Fn(&Command, &mut CommandCall<'_>) -> CommandResult<bool> + Send + Sync,
{
    fn on_command(&self, command: &Command, call: &mut CommandCall<'_>) -> CommandResult<bool> {
        self(command, call)
    }
}
pub trait TabCompleter: Send + Sync {
    fn on_tab_complete(
        &self,
        command: &Command,
        call: &mut CommandCall<'_>,
        location: Option<&CommandLocation>,
    ) -> CommandResult<Option<Vec<String>>>;
}
impl<F> TabCompleter for F
where
    F: Fn(
            &Command,
            &mut CommandCall<'_>,
            Option<&CommandLocation>,
        ) -> CommandResult<Option<Vec<String>>>
        + Send
        + Sync,
{
    fn on_tab_complete(
        &self,
        command: &Command,
        call: &mut CommandCall<'_>,
        location: Option<&CommandLocation>,
    ) -> CommandResult<Option<Vec<String>>> {
        self(command, call, location)
    }
}
pub trait TabExecutor: CommandExecutor + TabCompleter {}
impl<T: CommandExecutor + TabCompleter> TabExecutor for T {}

pub trait CommandPlugin: CommandExecutor {
    fn name(&self) -> &str;
    fn is_enabled(&self) -> bool;
}
pub trait PluginIdentifiableCommand {
    fn plugin(&self) -> &dyn CommandPlugin;
}

pub struct PluginCommand {
    owner: Arc<dyn CommandPlugin>,
    executor: Option<Arc<dyn CommandExecutor>>,
    completer: Option<Arc<dyn TabCompleter>>,
}
impl PluginCommand {
    pub fn new(owner: Arc<dyn CommandPlugin>) -> Self {
        Self {
            owner,
            executor: None,
            completer: None,
        }
    }
    pub fn set_executor(&mut self, executor: Option<Arc<dyn CommandExecutor>>) {
        self.executor = executor;
    }
    pub fn executor(&self) -> &dyn CommandExecutor {
        self.executor.as_deref().unwrap_or(self.owner.as_ref())
    }
    pub fn set_tab_completer(&mut self, completer: Option<Arc<dyn TabCompleter>>) {
        self.completer = completer;
    }
    pub fn tab_completer(&self) -> Option<&dyn TabCompleter> {
        self.completer.as_deref()
    }
    pub fn into_command(self, name: &str) -> Command {
        let mut command = Command::with_action(name, Action::Plugin(self));
        command.usage.clear();
        command
    }
    fn execute(&self, command: &Command, call: &mut CommandCall<'_>) -> CommandResult<bool> {
        if !self.owner.is_enabled() {
            return Err(CommandException::DisabledPlugin(self.owner.name().into()));
        }
        if !command.test_permission(call.sender, call.server) {
            return Ok(true);
        }
        let success = self.executor().on_command(command, call)?;
        if !success && !command.usage.is_empty() {
            let usage = command.usage.replace("<command>", call.label);
            for line in usage.trim_end_matches('\n').split('\n') {
                call.sender.send_message(line);
            }
        }
        Ok(success)
    }
}
impl PluginIdentifiableCommand for PluginCommand {
    fn plugin(&self) -> &dyn CommandPlugin {
        self.owner.as_ref()
    }
}

pub struct FormattedCommandAlias {
    pub formats: Vec<String>,
}
impl FormattedCommandAlias {
    pub fn into_command(self, name: &str) -> Command {
        Command::with_action(name, Action::Formatted(self))
    }
    pub fn build_command(format: &str, sender: &str, args: &[&str]) -> CommandResult<String> {
        let format = format.replace("$sender", sender);
        let mut remaining = format.as_str();
        let mut output = String::new();
        while let Some(index) = remaining.find('$') {
            let (literal, token) = remaining.split_at(index);
            if let Some(literal) = literal.strip_suffix('\\') {
                output.push_str(literal);
                output.push('$');
                remaining = &token[1..];
                continue;
            }
            output.push_str(literal);
            let token = &token[1..];
            let (required, token) = token
                .strip_prefix('$')
                .map_or((false, token), |rest| (true, rest));
            let end = token.bytes().take_while(u8::is_ascii_digit).count();
            let position = token[..end]
                .parse::<i32>()
                .ok()
                .filter(|&position| position > 0)
                .ok_or_else(|| CommandException::Execution("Invalid replacement token".into()))?
                as usize;
            let tail = &token[end..];
            let (rest, tail) = tail
                .strip_prefix('-')
                .map_or((false, tail), |tail| (true, tail));
            match args.get(position - 1) {
                Some(_) if rest => output.push_str(&args[position - 1..].join(" ")),
                Some(argument) => output.push_str(argument),
                None if required => {
                    return Err(CommandException::Execution(format!(
                        "Missing required argument {position}"
                    )));
                }
                None => {}
            }
            remaining = tail;
        }
        output.push_str(remaining);
        Ok(java_trim(&output).into())
    }
}
pub struct MultipleCommandAlias {
    pub commands: Vec<Command>,
}
impl MultipleCommandAlias {
    pub fn into_command(self, name: &str) -> Command {
        Command::with_action(name, Action::Multiple(self))
    }
}

enum Action {
    Executor(Box<dyn CommandExecutor>),
    Plugin(PluginCommand),
    Formatted(FormattedCommandAlias),
    Multiple(MultipleCommandAlias),
}

pub struct Command {
    name: String,
    label: String,
    next_label: String,
    configured_aliases: Vec<String>,
    active_aliases: Vec<String>,
    registered: bool,
    pub description: String,
    pub usage: String,
    pub permission: Option<String>,
    pub permission_message: Option<String>,
    pub can_be_overridden: bool,
    bukkit_fallback: bool,
    action: Action,
}
impl Command {
    pub fn new(name: &str, executor: impl CommandExecutor + 'static) -> Self {
        Self::with_action(name, Action::Executor(Box::new(executor)))
    }
    fn with_action(name: &str, action: Action) -> Self {
        Self {
            name: name.into(),
            label: name.into(),
            next_label: name.into(),
            configured_aliases: Vec::new(),
            active_aliases: Vec::new(),
            registered: false,
            description: String::new(),
            usage: format!("/{name}"),
            permission: None,
            permission_message: None,
            can_be_overridden: false,
            bukkit_fallback: false,
            action,
        }
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn label(&self) -> &str {
        &self.label
    }
    pub fn aliases(&self) -> &[String] {
        &self.active_aliases
    }
    pub fn is_registered(&self) -> bool {
        self.registered
    }
    pub fn set_name(&mut self, name: &str) -> bool {
        if self.registered {
            return false;
        }
        self.name = name.into();
        true
    }
    pub fn set_label(&mut self, label: &str) -> bool {
        self.next_label = label.into();
        if self.registered {
            return false;
        }
        self.label = label.into();
        true
    }
    pub fn set_aliases(&mut self, aliases: Vec<String>) {
        if !self.registered {
            self.active_aliases.clone_from(&aliases);
        }
        self.configured_aliases = aliases;
    }
    pub fn plugin_command(&self) -> Option<&PluginCommand> {
        if let Action::Plugin(plugin) = &self.action {
            Some(plugin)
        } else {
            None
        }
    }
    pub fn plugin_command_mut(&mut self) -> Option<&mut PluginCommand> {
        if let Action::Plugin(plugin) = &mut self.action {
            Some(plugin)
        } else {
            None
        }
    }
    pub fn test_permission_silent(&self, target: &dyn CommandSender) -> bool {
        self.permission.as_deref().is_none_or(|permission| {
            permission.is_empty()
                || (!permission.trim_end_matches(';').is_empty()
                    && permission
                        .trim_end_matches(';')
                        .split(';')
                        .any(|part| target.has_permission(part)))
        })
    }
    pub fn test_permission(
        &self,
        target: &mut dyn CommandSender,
        server: &dyn CommandServer,
    ) -> bool {
        if self.test_permission_silent(target) {
            return true;
        }
        let message = self
            .permission_message
            .as_deref()
            .unwrap_or_else(|| server.permission_message());
        if !message.is_empty() {
            target.send_message(
                &message.replace("<permission>", self.permission.as_deref().unwrap_or("")),
            );
        }
        false
    }
    pub fn broadcast_command_message(
        call: &mut CommandCall<'_>,
        message: &str,
        send_to_source: bool,
    ) {
        let enabled = call.sender.command_block_output();
        if enabled && send_to_source && !call.sender.is_console() {
            call.sender.send_message(message);
        }
        call.server
            .broadcast_administrative(call.sender, message, !enabled);
    }
    pub fn timing_name(&self) -> String {
        if matches!(self.action, Action::Formatted(_)) {
            format!("Command Forwarder - {}", self.name)
        } else {
            self.name.clone()
        }
    }
    pub fn execute(
        &self,
        map: &SimpleCommandMap,
        call: &mut CommandCall<'_>,
    ) -> CommandResult<bool> {
        map.execute_command(self, call, &mut Vec::new())
    }
    pub fn complete(
        &self,
        call: &mut CommandCall<'_>,
        location: Option<&CommandLocation>,
    ) -> CommandResult<Vec<String>> {
        let result = match &self.action {
            Action::Executor(executor) => executor
                .tab_completer()
                .map(|handler| handler.on_tab_complete(self, call, location))
                .transpose()?
                .flatten(),
            Action::Plugin(plugin) => {
                let completed = plugin
                    .tab_completer()
                    .map(|handler| handler.on_tab_complete(self, call, None))
                    .transpose()?
                    .flatten();
                if completed.is_some() {
                    completed
                } else {
                    plugin
                        .executor()
                        .tab_completer()
                        .map(|handler| handler.on_tab_complete(self, call, None))
                        .transpose()?
                        .flatten()
                }
            }
            _ => None,
        };
        Ok(result.unwrap_or_else(|| default_completion(call)))
    }
}

fn java_trim(value: &str) -> &str {
    value.trim_matches(|character| character <= '\u{20}')
}
fn starts_with_ignore_case(value: &str, prefix: &str) -> bool {
    value.to_lowercase().starts_with(&prefix.to_lowercase())
}
fn default_completion(call: &CommandCall<'_>) -> Vec<String> {
    let Some(prefix) = call
        .args
        .last()
        .filter(|_| call.server.suggest_player_names())
    else {
        return Vec::new();
    };
    let mut matches: Vec<_> = call
        .server
        .online_players()
        .into_iter()
        .filter(|name| {
            starts_with_ignore_case(name, prefix)
                && (!call.sender.is_player() || call.sender.can_see_player(name))
        })
        .collect();
    matches.sort_by_cached_key(|value| value.to_lowercase());
    matches
}

pub struct PluginCommandYamlParser;
impl PluginCommandYamlParser {
    pub fn parse(
        owner: Arc<dyn CommandPlugin>,
        definitions: &[(String, Value)],
        mut invalid: impl FnMut(&str),
    ) -> Vec<Command> {
        let mut commands = Vec::new();
        for (name, metadata) in definitions {
            if name.contains(':') {
                invalid(name);
                continue;
            }
            let mut command = PluginCommand::new(owner.clone()).into_command(name);
            let entries: Vec<_> = match metadata {
                Value::Map(entries) => entries
                    .iter()
                    .map(|(key, value)| (key.as_str(), value))
                    .collect(),
                Value::Section(section) => section
                    .entries()
                    .map(|(key, data)| (key, &data.value))
                    .collect(),
                _ => Vec::new(),
            };
            for (key, value) in entries {
                if key == "aliases" {
                    let items = value
                        .as_list()
                        .unwrap_or_else(|| std::slice::from_ref(value));
                    command.set_aliases(
                        items
                            .iter()
                            .filter_map(Value::as_text)
                            .filter(|alias| {
                                if alias.contains(':') {
                                    invalid(alias);
                                    false
                                } else {
                                    true
                                }
                            })
                            .collect(),
                    );
                    continue;
                }
                let Some(value) = value.as_text() else {
                    continue;
                };
                match key {
                    "description" => command.description = value,
                    "usage" => command.usage = value,
                    "permission" => command.permission = Some(value),
                    "permission-message" => command.permission_message = Some(value),
                    _ => {}
                }
            }
            commands.push(command);
        }
        commands
    }
}

pub trait CommandMap {
    fn register(&mut self, fallback_prefix: &str, command: Command) -> bool;
    fn register_label(&mut self, label: &str, fallback_prefix: &str, command: Command) -> bool;
    fn get_command(&self, name: &str) -> Option<&Command>;
    fn dispatch(
        &self,
        sender: &mut dyn CommandSender,
        server: &mut dyn CommandServer,
        line: &str,
    ) -> CommandResult<bool>;
    fn tab_complete(
        &self,
        sender: &mut dyn CommandSender,
        server: &mut dyn CommandServer,
        line: &str,
        location: Option<&CommandLocation>,
    ) -> CommandResult<Option<Vec<String>>>;
    fn clear_commands(&mut self);
    fn register_all(&mut self, fallback_prefix: &str, commands: Vec<Command>) {
        for command in commands {
            self.register(fallback_prefix, command);
        }
    }
}

pub struct SimpleCommandMap {
    commands: BTreeMap<u64, Command>,
    known: BTreeMap<String, u64>,
    next_id: u64,
}
impl Default for SimpleCommandMap {
    fn default() -> Self {
        Self::new()
    }
}
impl SimpleCommandMap {
    pub fn new() -> Self {
        let mut map = Self {
            commands: BTreeMap::new(),
            known: BTreeMap::new(),
            next_id: 0,
        };
        map.install_defaults();
        map
    }
    fn store(&mut self, command: Command) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.commands.insert(id, command);
        id
    }
    fn install_defaults(&mut self) {
        let reload = self.store(defaults::ReloadCommand::command("reload"));
        self.known.insert("bukkit:reload".into(), reload);
        self.known.insert("bukkit:rl".into(), reload);
        self.register("bukkit", defaults::TimingsCommand::command("timings"));
    }
    pub fn set_fallback_commands(&mut self) {
        self.register("bukkit", defaults::HelpCommand::command());
    }
    pub fn known_commands(&self) -> impl Iterator<Item = (&str, &Command)> {
        self.known
            .iter()
            .filter_map(|(key, id)| self.commands.get(id).map(|command| (key.as_str(), command)))
    }
    pub fn commands(&self) -> impl Iterator<Item = &Command> {
        self.known_commands().map(|(_, command)| command)
    }
    pub fn get_command_mut(&mut self, name: &str) -> Option<&mut Command> {
        self.commands.get_mut(self.known.get(&name.to_lowercase())?)
    }
    pub fn unregister(&mut self, lookup: &str) -> Option<Command> {
        let id = *self.known.get(&lookup.to_lowercase())?;
        self.known.retain(|_, registered| *registered != id);
        let mut command = self.commands.remove(&id)?;
        command.registered = false;
        command
            .active_aliases
            .clone_from(&command.configured_aliases);
        command.label.clone_from(&command.next_label);
        Some(command)
    }
    fn register_key(
        &mut self,
        key: &str,
        prefix: &str,
        id: u64,
        is_alias: bool,
        bukkit_fallback: bool,
    ) -> bool {
        self.known.insert(format!("{prefix}:{key}"), id);
        if let Some(existing) = self.known.get(key).and_then(|id| self.commands.get(id))
            && (is_alias || bukkit_fallback || existing.label() == key)
            && !existing.can_be_overridden
        {
            return false;
        }
        self.known.insert(key.into(), id);
        true
    }
    fn prune(&mut self) {
        let live: std::collections::BTreeSet<_> = self.known.values().copied().collect();
        self.commands.retain(|id, _| live.contains(id));
    }
    /// Each rejected server alias is returned with its invalid command lines.
    pub fn register_server_aliases(
        &mut self,
        aliases: impl IntoIterator<Item = (String, Vec<String>)>,
    ) -> Vec<(String, Vec<String>)> {
        let mut rejected = Vec::new();
        for (alias, formats) in aliases {
            let invalid: Vec<_> = formats
                .iter()
                .filter(|format| {
                    let label = format.split(' ').next().unwrap_or_default();
                    label.is_empty() || self.get_command(label).is_none()
                })
                .cloned()
                .collect();
            if alias.contains(' ') || !invalid.is_empty() {
                rejected.push((alias, invalid));
                continue;
            }
            let alias = alias.to_lowercase();
            if formats.is_empty() {
                self.known.remove(&alias);
            } else {
                let command = FormattedCommandAlias { formats }.into_command(&alias);
                let id = self.store(command);
                self.known.insert(alias, id);
            }
        }
        self.prune();
        rejected
    }

    fn execute_command(
        &self,
        command: &Command,
        call: &mut CommandCall<'_>,
        stack: &mut Vec<*const Command>,
    ) -> CommandResult<bool> {
        let identity = std::ptr::from_ref(command);
        if stack.len() >= 128 || stack.contains(&identity) {
            return Err(CommandException::AliasLoop(call.label.into()));
        }
        stack.push(identity);
        let result = self.execute_action(command, call, stack);
        stack.pop();
        result
    }
    fn execute_action(
        &self,
        command: &Command,
        call: &mut CommandCall<'_>,
        stack: &mut Vec<*const Command>,
    ) -> CommandResult<bool> {
        match &command.action {
            Action::Executor(executor) => executor.on_command(command, call),
            Action::Plugin(plugin) => plugin.execute(command, call),
            Action::Multiple(alias) => {
                let mut success = false;
                for child in &alias.commands {
                    success |= self.execute_command(child, call, stack)?;
                }
                Ok(success)
            }
            Action::Formatted(alias) => {
                let resolved: CommandResult<Vec<_>> = alias
                    .formats
                    .iter()
                    .map(|format| {
                        FormattedCommandAlias::build_command(format, call.sender.name(), call.args)
                    })
                    .collect();
                let resolved = match resolved {
                    Ok(lines) => lines,
                    Err(error) => {
                        call.sender.send_message(&error.to_string());
                        return Ok(false);
                    }
                };
                let mut handled = false;
                for line in resolved {
                    handled |= self.dispatch_line(call.sender, call.server, &line, stack)?;
                }
                Ok(handled)
            }
        }
    }
    fn dispatch_line(
        &self,
        sender: &mut dyn CommandSender,
        server: &mut dyn CommandServer,
        line: &str,
        stack: &mut Vec<*const Command>,
    ) -> CommandResult<bool> {
        let mut words = line.split(' ').filter(|word| !word.is_empty());
        let Some(label) = words.next().map(str::to_lowercase) else {
            return Ok(false);
        };
        let Some(command) = self.get_command(&label) else {
            return Ok(false);
        };
        let args: Vec<_> = words.collect();
        self.execute_command(
            command,
            &mut CommandCall {
                sender,
                server,
                label: &label,
                args: &args,
            },
            stack,
        )?;
        Ok(true)
    }
}
impl CommandMap for SimpleCommandMap {
    fn register(&mut self, prefix: &str, command: Command) -> bool {
        let label = command.name.clone();
        self.register_label(&label, prefix, command)
    }
    fn register_label(&mut self, label: &str, prefix: &str, command: Command) -> bool {
        let label = java_trim(label).to_lowercase();
        let prefix = java_trim(prefix).to_lowercase();
        let bukkit_fallback = command.bukkit_fallback;
        let aliases = command.active_aliases.clone();
        let id = self.store(command);
        let registered = self.register_key(&label, &prefix, id, false, bukkit_fallback);
        if registered && let Some(command) = self.commands.get_mut(&id) {
            command.set_label(&label);
        }
        let active = aliases
            .into_iter()
            .filter(|alias| self.register_key(alias, &prefix, id, true, bukkit_fallback))
            .collect();
        if let Some(command) = self.commands.get_mut(&id) {
            if !registered {
                command.set_label(&format!("{prefix}:{label}"));
            }
            command.active_aliases = active;
            command.registered = true;
        }
        self.prune();
        registered
    }
    fn get_command(&self, name: &str) -> Option<&Command> {
        self.commands.get(self.known.get(&name.to_lowercase())?)
    }
    fn clear_commands(&mut self) {
        self.commands.clear();
        self.known.clear();
        self.install_defaults();
    }
    fn dispatch(
        &self,
        sender: &mut dyn CommandSender,
        server: &mut dyn CommandServer,
        line: &str,
    ) -> CommandResult<bool> {
        let result = self.dispatch_line(sender, server, line, &mut Vec::new());
        if let Err(error) = &result {
            server.command_failed(line, error);
        }
        result
    }
    fn tab_complete(
        &self,
        sender: &mut dyn CommandSender,
        server: &mut dyn CommandServer,
        line: &str,
        location: Option<&CommandLocation>,
    ) -> CommandResult<Option<Vec<String>>> {
        if let Some((label, tail)) = line.split_once(' ') {
            let Some(command) = self
                .get_command(label)
                .filter(|command| command.test_permission_silent(sender))
            else {
                return Ok(None);
            };
            let args: Vec<_> = tail.split(' ').collect();
            let result = command.complete(
                &mut CommandCall {
                    sender,
                    server,
                    label,
                    args: &args,
                },
                location,
            );
            if let Err(error) = &result {
                server.command_failed(line, error);
            }
            result.map(Some)
        } else {
            let prefix = if sender.is_player() { "/" } else { "" };
            let mut messages: Vec<_> = self
                .known_commands()
                .filter(|(key, command)| {
                    starts_with_ignore_case(key, line) && command.test_permission_silent(sender)
                })
                .map(|(key, _)| format!("{prefix}{key}"))
                .collect();
            messages.sort_by_cached_key(|value| value.to_lowercase());
            Ok(Some(messages))
        }
    }
}
