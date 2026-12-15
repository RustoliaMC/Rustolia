//! Built-in command routing and reporting. Server snapshots and side effects
//! are supplied by the host, including Canvas global-region tasks.

use super::arguments::ArgumentType;
use super::catalog::RegistryId;
use super::commands::{CommandContext, CommandError, CommandHost, CommandNode, PaperCommands};
use super::sets::Key;
use super::source::{
    Click, Component, EntityHandle, PaperCommandSourceStack, SenderHandle, WorldHandle,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub struct PluginInfo {
    pub name: String,
    pub version: String,
    pub description: Option<String>,
    pub website: Option<String>,
    pub authors: Vec<String>,
    pub contributors: Vec<String>,
    pub paper: bool,
    pub enabled: bool,
}

#[derive(Clone, Debug)]
pub struct WorldInfo {
    pub handle: WorldHandle,
    pub key: Key,
    pub command_name: String,
}

#[derive(Clone, Debug)]
pub struct PlayerInfo {
    pub handle: EntityHandle,
    pub name: String,
    pub world: WorldHandle,
}

#[derive(Clone, Debug)]
pub struct EntityInfo {
    pub kind: Key,
    pub chunk: [i32; 2],
    pub entity_ticking: bool,
    pub chunk_ticking: bool,
}

#[derive(Clone, Debug)]
pub struct Mobcap {
    pub category: String,
    pub count: u32,
    pub limit: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct ListenerInfo {
    pub plugin: String,
    pub listener_class: String,
    pub priority: String,
    pub priority_slot: u8,
    pub listener: String,
    pub executor: String,
    pub ignoring_cancelled: bool,
    pub debug_description: String,
}

pub enum ListenerLookup {
    ClassMissing,
    HandlerListMissing,
    Found(Vec<ListenerInfo>),
}

#[derive(Clone, Debug)]
pub struct ItemComponent {
    pub key: Key,
    /// A removed patch entry has no value.
    pub snbt: Option<String>,
    pub transient: bool,
}

#[derive(Clone, Debug)]
pub struct ItemSnapshot {
    pub item: Key,
    pub patch: Vec<ItemComponent>,
    pub prototype: Vec<ItemComponent>,
}

impl ItemSnapshot {
    pub fn definition(&self, all: bool) -> String {
        let mut handled = BTreeSet::new();
        let mut components = Vec::new();
        for entry in self
            .patch
            .iter()
            .chain(self.prototype.iter().filter(|_| all))
        {
            if entry.transient || !handled.insert(&entry.key) {
                continue;
            }
            let (_, path) = entry
                .key
                .as_str()
                .split_once(':')
                .unwrap_or(("minecraft", entry.key.as_str()));
            components.push(match &entry.snbt {
                Some(value) => format!("{path}={value}"),
                None => format!("!{path}"),
            });
        }
        if components.is_empty() {
            self.item.to_string()
        } else {
            format!("{}[{}]", self.item, components.join(","))
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GlobalTask {
    ReloadConfig,
    HeapDump,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Diagnostic {
    Plugins,
    Listeners,
    SyncLoads,
}

pub trait PaperCommandHost {
    fn plugins(&self) -> Vec<PluginInfo> {
        Vec::new()
    }
    fn version(&mut self, _sender: SenderHandle) -> Result<Component, CommandError> {
        unavailable("version data")
    }
    fn tick_times(&self) -> [[f64; 3]; 3] {
        [[0.0; 3]; 3]
    }
    fn region_health(&self, _sender: SenderHandle) -> Result<Vec<Component>, CommandError> {
        unavailable("region health")
    }
    fn worlds(&self) -> Vec<WorldInfo> {
        Vec::new()
    }
    fn players(&self, _visible_to: Option<SenderHandle>) -> Vec<PlayerInfo> {
        Vec::new()
    }
    fn player_sender(&self, _sender: SenderHandle) -> Option<PlayerInfo> {
        None
    }
    /// Hosts with Java regex support can also accept Paper's advanced patterns.
    fn entity_filter(&self, value: &Key, filter: &str) -> Result<bool, CommandError> {
        Ok(matches_filter(value.as_str(), filter))
    }

    fn entities(&self, _world: WorldHandle) -> Result<Vec<EntityInfo>, CommandError> {
        unavailable("entity snapshots")
    }
    fn world_mobcaps(&self, _world: WorldHandle) -> Result<(u32, Vec<Mobcap>), CommandError> {
        unavailable("world mobcaps")
    }
    fn player_mobcaps(&self, _player: EntityHandle) -> Result<Option<Vec<Mobcap>>, CommandError> {
        unavailable("player mobcaps")
    }
    fn main_hand(&self, _player: EntityHandle) -> Result<ItemSnapshot, CommandError> {
        unavailable("player inventory")
    }
    fn listener_names(&self) -> Vec<String> {
        Vec::new()
    }
    fn listeners(&self, _class: &str) -> Result<ListenerLookup, CommandError> {
        unavailable("listeners")
    }
    fn sync_loads_enabled(&self) -> bool {
        false
    }
    fn clear_sync_loads(&mut self) -> Result<(), CommandError> {
        unavailable("sync load data")
    }
    fn diagnostic_contents(&self, _kind: Diagnostic) -> Result<String, CommandError> {
        unavailable("diagnostic data")
    }
    fn write_diagnostic(
        &mut self,
        _kind: Diagnostic,
        _contents: &str,
    ) -> Result<String, CommandError> {
        unavailable("diagnostic writer")
    }

    /// Use the Canvas global-region queue. The host invokes the provided task
    /// operations there and handles broadcasts to the original sender.
    fn queue_global(
        &mut self,
        _task: GlobalTask,
        _sender: SenderHandle,
    ) -> Result<(), CommandError> {
        unavailable("global-region queue")
    }

    fn broadcast(
        &mut self,
        _sender: SenderHandle,
        _message: Component,
    ) -> Result<(), CommandError> {
        unavailable("administrative broadcast")
    }
    fn reload_config_and_increment_count(&mut self) -> Result<(), CommandError> {
        unavailable("config reload")
    }
    fn dump_heap(&mut self) -> Result<Option<String>, CommandError> {
        unavailable("process heap dump")
    }
}

fn unavailable<T>(name: &'static str) -> Result<T, CommandError> {
    Err(CommandError::Unavailable(name))
}

fn paper(host: &mut dyn CommandHost) -> Result<&mut dyn PaperCommandHost, CommandError> {
    host.paper()
        .ok_or(CommandError::Unavailable("Paper diagnostics"))
}

pub fn run_global_task(
    host: &mut dyn PaperCommandHost,
    task: GlobalTask,
    sender: SenderHandle,
) -> Result<(), CommandError> {
    let message = match task {
        GlobalTask::ReloadConfig => {
            host.broadcast(
                sender,
                "Please note that this command is not supported and may cause issues.".into(),
            )?;
            host.broadcast(
                sender,
                "If you encounter any issues please use the /stop command to restart your server."
                    .into(),
            )?;
            host.reload_config_and_increment_count()?;
            "Paper config reload complete.".into()
        }
        GlobalTask::HeapDump => {
            host.broadcast(sender, "Writing JVM heap data...".into())?;
            host.dump_heap()?.map_or_else(
                || "Failed to write heap dump, see server log for details".into(),
                |path| format!("Heap dump saved to {path}"),
            )
        }
    };
    host.broadcast(sender, message.into())
}

pub fn install_canvas_commands(commands: &mut PaperCommands) -> Result<(), CommandError> {
    install_version_and_plugins(commands)?;
    for name in ["paper", "tps"] {
        let node = if name == "paper" {
            paper_node()
        } else {
            CommandNode::literal("tps")
                .permission("bukkit.command.tps")
                .executes(|host, context| {
                    let sender = context.source.sender(host)?;
                    let messages = paper(host)?.region_health(sender)?;
                    for message in messages {
                        context.source.send_reply(host, message)?;
                    }
                    Ok(1)
                })
        };
        commands.put_bukkit_node(node.copy_literal(format!("paper:{name}")), None, true)?;
        commands.put_bukkit_node(node, None, false)?;
    }
    Ok(())
}

pub fn install_version_and_plugins(commands: &mut PaperCommands) -> Result<(), CommandError> {
    let version = CommandNode::literal("version")
        .permission("bukkit.command.version")
        .executes(server_version)
        .then(
            CommandNode::argument("plugin", ArgumentType::Word)
                .executes(plugin_version)
                .suggests(|host, _, prefix| {
                    Ok(paper(host)?
                        .plugins()
                        .into_iter()
                        .map(|plugin| plugin.name)
                        .filter(|name| starts_with(name, prefix))
                        .collect())
                }),
        );
    let plugins = CommandNode::literal("plugins")
        .permission("bukkit.command.plugins")
        .executes(list_plugins);
    for (node, description, aliases) in [
        (
            version,
            "Gets the version of this server including any plugins in use",
            &["ver", "about"][..],
        ),
        (
            plugins,
            "Gets a list of plugins running on the server",
            &["pl"][..],
        ),
    ] {
        commands.register_internal(
            None,
            "bukkit",
            Some("Paper".into()),
            node,
            Some(description.into()),
            aliases,
        )?;
    }
    Ok(())
}

/// Upstream Paper registers this node in its default setup. Canvas omits it.
pub fn mspt_node() -> CommandNode {
    CommandNode::literal("mspt")
        .permission("bukkit.command.mspt")
        .executes(|host, context| {
            let times = paper(host)?.tick_times();
            context.source.send_reply(
                host,
                "Server tick times (avg/min/max) from last 5s, 10s, 1m:",
            )?;
            let times = times.map(|[avg, min, max]| format!("{avg:.1}/{min:.1}/{max:.1}"));
            context
                .source
                .send_reply(host, format!("◴ {}", times.join(", ")))?;
            Ok(1)
        })
}

fn server_version(
    host: &mut dyn CommandHost,
    context: &CommandContext<'_>,
) -> Result<i32, CommandError> {
    let sender = context.source.sender(host)?;
    let version = paper(host)?.version(sender)?;
    context.source.send_reply(host, version)?;
    Ok(1)
}

fn plugin_version(
    host: &mut dyn CommandHost,
    context: &CommandContext<'_>,
) -> Result<i32, CommandError> {
    let query = context.text("plugin").unwrap_or_default().to_lowercase();
    let plugins = paper(host)?.plugins();
    let plugin = plugins
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(&query))
        .or_else(|| {
            plugins
                .iter()
                .find(|p| p.name.to_lowercase().contains(&query))
        });
    if let Some(plugin) = plugin {
        let mut message = vec![
            format!("{} version ", plugin.name).into(),
            Component::Decorated {
                text: plugin.version.clone(),
                color: Some(0x55ff55),
                hover: Some("Click to copy".into()),
                click: Some(Click::Copy(plugin.version.clone())),
            },
        ];
        if let Some(description) = &plugin.description {
            message.push(format!("\n{description}").into());
        }
        if let Some(site) = &plugin.website {
            message.push("\nWebsite: ".into());
            message.push(Component::Decorated {
                text: site.clone(),
                color: Some(0x55ff55),
                hover: None,
                click: Some(Click::OpenUrl(site.clone())),
            });
        }
        if !plugin.authors.is_empty() {
            let title = if plugin.authors.len() == 1 {
                "Author"
            } else {
                "Authors"
            };
            message.push(format!("\n{title}: {}", format_names(&plugin.authors)).into());
        }
        if !plugin.contributors.is_empty() {
            message.push(format!("\nContributors: {}", format_names(&plugin.contributors)).into());
        }
        context
            .source
            .send_reply(host, Component::Sequence(message))?;
    } else {
        context.source.send_reply(
            host,
            Component::Sequence(vec![
                "This server is not running any plugin by that name.\n".into(),
                Component::Decorated {
                    text: "Use /plugins to get a list of plugins.".into(),
                    color: None,
                    hover: None,
                    click: Some(Click::Suggest("/plugins".into())),
                },
            ]),
        )?;
    }
    Ok(1)
}

fn format_names(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [single] => single.clone(),
        [first, last] => format!("{first} and {last}"),
        many => {
            if let Some((last, rest)) = many.split_last() {
                format!("{}, and {last}", rest.join(", "))
            } else {
                String::new()
            }
        }
    }
}

fn list_plugins(
    host: &mut dyn CommandHost,
    context: &CommandContext<'_>,
) -> Result<i32, CommandError> {
    let mut groups = [BTreeMap::new(), BTreeMap::new()];
    for plugin in paper(host)?.plugins() {
        groups[usize::from(!plugin.paper)].insert(plugin.name.to_lowercase(), plugin);
    }
    let total = groups.iter().map(BTreeMap::len).sum::<usize>();
    context
        .source
        .send_reply(host, format!("Server Plugins ({total}):"))?;
    let show_group_counts = groups.iter().all(|plugins| !plugins.is_empty());
    for (group, heading) in groups.into_iter().zip(["Paper Plugins", "Bukkit Plugins"]) {
        if group.is_empty() {
            continue;
        }
        let count = group.len();
        let heading = if show_group_counts {
            format!("{heading} ({count}):")
        } else {
            format!("{heading}:")
        };
        context.source.send_reply(host, heading)?;
        let plugins: Vec<_> = group.into_values().collect();
        for (index, row) in plugins.chunks(10).enumerate() {
            let indent = if index == 0 { " - " } else { " " };
            let mut line = vec![indent.into()];
            for (index, plugin) in row.iter().enumerate() {
                if index != 0 {
                    line.push(", ".into());
                }
                line.push(Component::Decorated {
                    text: plugin.name.clone(),
                    color: Some(if plugin.enabled { 0x55ff55 } else { 0xff5555 }),
                    hover: None,
                    click: Some(Click::Run(format!("/version {}", plugin.name))),
                });
            }
            context.source.send_reply(host, Component::Sequence(line))?;
        }
    }
    Ok(1)
}

pub const PAPER_SUBCOMMANDS: &[&str] = &[
    "heap",
    "entity",
    "reload",
    "version",
    "dumpplugins",
    "syncloadinfo",
    "dumpitem",
    "mobcaps",
    "playermobcaps",
    "dumplisteners",
];

const PAPER_PERMISSION: &str = "bukkit.command.paper";

fn can_use(host: &dyn CommandHost, sender: SenderHandle, label: &str) -> bool {
    host.has_permission(sender, PAPER_PERMISSION)
        || host.has_permission(sender, &format!("{PAPER_PERMISSION}.{label}"))
}

fn starts_with(value: &str, prefix: &str) -> bool {
    value.to_lowercase().starts_with(&prefix.to_lowercase())
}

fn paper_node() -> CommandNode {
    CommandNode::literal("paper")
        .requires(|host, source| {
            host.is_null_source(source.0)
                || source.sender(host).is_ok_and(|sender| {
                    PAPER_SUBCOMMANDS
                        .iter()
                        .any(|label| can_use(host, sender, label))
                })
        })
        .executes_with_dispatcher(paper_execute)
        .then(
            CommandNode::argument("args", ArgumentType::GreedyString)
                .executes_with_dispatcher(paper_execute)
                .suggests(paper_suggest),
        )
}

fn subcommand(label: &str) -> Option<&'static str> {
    if label.eq_ignore_ascii_case("ver") {
        return Some("version");
    }
    PAPER_SUBCOMMANDS
        .iter()
        .copied()
        .find(|name| label.eq_ignore_ascii_case(name))
}

fn paper_execute(
    dispatcher: &PaperCommands,
    host: &mut dyn CommandHost,
    context: &CommandContext<'_>,
) -> Result<i32, CommandError> {
    let sender = context.source.sender(host)?;
    let args: Vec<_> = context
        .text("args")
        .unwrap_or_default()
        .split(' ')
        .filter(|arg| !arg.is_empty())
        .collect();
    let Some((label, args)) = args
        .split_first()
        .and_then(|(label, args)| subcommand(label).map(|name| (name, args)))
    else {
        context.source.send_failure(
            host,
            format!("Usage: /paper [{}]", PAPER_SUBCOMMANDS.join(" | ")),
        )?;
        return Ok(1);
    };
    if !can_use(host, sender, label) {
        context
            .source
            .send_failure(host, "You do not have permission to use this command.")?;
        return Ok(1);
    }
    match label {
        "reload" => paper(host)?.queue_global(GlobalTask::ReloadConfig, sender)?,
        "heap" => paper(host)?.queue_global(GlobalTask::HeapDump, sender)?,
        "version" => match dispatcher.dispatch("version", context.source, host) {
            Ok(_) | Err(CommandError::UnknownCommand) => {}
            Err(CommandError::Permission) => context
                .source
                .send_failure(host, "You do not have permission to use this command.")?,
            Err(error) => return Err(error),
        },
        "entity" => entity_list(host, context.source, sender, args)?,
        "mobcaps" | "playermobcaps" => {
            mobcaps(host, context.source, sender, label == "playermobcaps", args)?
        }
        "dumpitem" => {
            let server = paper(host)?;
            if let Some(player) = server.player_sender(sender) {
                let item = server
                    .main_hand(player.handle)?
                    .definition(args.first() == Some(&"all"));
                context.source.send_reply(host, item.clone())?;
                context.source.send_reply(
                    host,
                    Component::copy(
                        "Click to copy item definition to clipboard for use with /give",
                        item,
                    ),
                )?;
            } else {
                context
                    .source
                    .send_reply(host, "Only players can use this command")?;
            }
        }
        "dumpplugins" => write_diagnostic(host, context.source, Diagnostic::Plugins)?,
        "dumplisteners" if args.first() == Some(&"tofile") => {
            write_diagnostic(host, context.source, Diagnostic::Listeners)?
        }
        "dumplisteners" => dump_listeners(host, context.source, args.first().copied())?,
        "syncloadinfo" => {
            let server = paper(host)?;
            if !server.sync_loads_enabled() {
                context.source.send_failure(host, "This command requires the server startup flag '-Dpaper.debug-sync-loads=true' to be set.")?;
            } else if args
                .first()
                .is_some_and(|arg| arg.eq_ignore_ascii_case("clear"))
            {
                server.clear_sync_loads()?;
                context.source.send_reply(host, "Sync load data cleared.")?;
            } else {
                write_diagnostic(host, context.source, Diagnostic::SyncLoads)?;
            }
        }
        _ => {}
    }
    Ok(1)
}

fn dump_listeners(
    host: &mut dyn CommandHost,
    source: PaperCommandSourceStack,
    class: Option<&str>,
) -> Result<(), CommandError> {
    let Some(class) = class else {
        return source.send_failure(host, "Usage: /paper dumplisteners tofile|<className>");
    };
    match paper(host)?.listeners(class)? {
        ListenerLookup::ClassMissing => {
            source.send_failure(host, format!("Unable to find a class named '{class}'. Make sure to use the fully qualified name."))?;
        }
        ListenerLookup::HandlerListMissing => {
            source.send_failure(
                host,
                format!("Class '{class}' does not have a valid getHandlerList method."),
            )?;
        }
        ListenerLookup::Found(listeners) if listeners.is_empty() => {
            source.send_reply(
                host,
                format!("{class} does not have any registered listeners."),
            )?;
        }
        ListenerLookup::Found(listeners) => {
            source.send_reply(host, format!("Listeners for {class}:"))?;
            for listener in &listeners {
                let hover = format!(
                    "Priority: {} ({})\nListener: {}\nExecutor: {}\nIgnoring cancelled: {}",
                    listener.priority,
                    listener.priority_slot,
                    listener.listener,
                    listener.executor,
                    listener.ignoring_cancelled,
                );
                source.send_reply(
                    host,
                    Component::Decorated {
                        text: format!("{} ({})", listener.plugin, listener.listener_class),
                        color: Some(0x55ff55),
                        hover: Some(hover),
                        click: None,
                    },
                )?;
            }
            source.send_reply(host, format!("Total listeners: {}", listeners.len()))?;
        }
    }
    Ok(())
}

fn write_diagnostic(
    host: &mut dyn CommandHost,
    source: PaperCommandSourceStack,
    kind: Diagnostic,
) -> Result<(), CommandError> {
    let server = paper(host)?;
    let contents = if kind == Diagnostic::Listeners {
        let mut output = String::new();
        for class in server.listener_names() {
            if let ListenerLookup::Found(listeners) = server.listeners(&class)?
                && !listeners.is_empty()
            {
                output.push_str(&class);
                output.push('\n');
                for listener in listeners {
                    output.push_str(" - ");
                    output.push_str(&listener.debug_description);
                    output.push('\n');
                }
            }
        }
        output
    } else {
        server.diagnostic_contents(kind)?
    };
    let file = server.write_diagnostic(kind, &contents)?;
    source.send_reply(
        host,
        Component::copy(
            format!("Successfully wrote diagnostic information to {file}"),
            file,
        ),
    )
}

fn paper_suggest(
    host: &mut dyn CommandHost,
    context: &CommandContext<'_>,
    text: &str,
) -> Result<Vec<String>, CommandError> {
    let sender = context.source.sender(host)?;
    let args: Vec<_> = text.split(' ').collect();
    if args.len() <= 1 {
        return Ok(PAPER_SUBCOMMANDS
            .iter()
            .filter(|label| starts_with(label, text) && can_use(host, sender, label))
            .map(|label| (*label).into())
            .collect());
    }
    let Some(label) = subcommand(args[0]) else {
        return Ok(Vec::new());
    };
    let prefix = args.last().copied().unwrap_or_default();
    let candidates: Vec<String> = match (label, args.len()) {
        ("dumpitem", 2) => vec!["all".into()],
        ("syncloadinfo", 2) => vec!["clear".into()],
        ("entity", 2) => vec!["help".into(), "list".into()],
        ("entity", 3) if args[1].eq_ignore_ascii_case("list") => {
            let keys = entity_types(host);
            let permitted = |key: &&Key| {
                starts_with(key.as_str(), prefix) && can_use(host, sender, key.as_str())
            };
            let exact: Vec<_> = keys.iter().filter(permitted).map(Key::to_string).collect();
            return if exact.is_empty() {
                Ok(keys
                    .iter()
                    .filter(|key| {
                        key.as_str()
                            .split_once(':')
                            .is_some_and(|(_, path)| starts_with(path, prefix))
                    })
                    .map(Key::to_string)
                    .collect())
            } else {
                Ok(exact)
            };
        }
        ("mobcaps", 2) => std::iter::once("*".into())
            .chain(paper(host)?.worlds().into_iter().map(|w| w.key.to_string()))
            .collect(),
        ("entity", 4) if args[1].eq_ignore_ascii_case("list") => paper(host)?
            .worlds()
            .into_iter()
            .map(|w| w.key.to_string())
            .collect(),
        ("playermobcaps", 2) => paper(host)?
            .players(Some(sender))
            .into_iter()
            .map(|p| p.name)
            .collect(),
        ("dumplisteners", 2) => {
            return Ok(std::iter::once("tofile".into())
                .chain(paper(host)?.listener_names())
                .filter(|name| name.to_lowercase().contains(&prefix.to_lowercase()))
                .collect());
        }
        _ => Vec::new(),
    };
    Ok(candidates
        .into_iter()
        .filter(|value| starts_with(value, prefix) && can_use(host, sender, value))
        .collect())
}

fn entity_types(host: &dyn CommandHost) -> Vec<Key> {
    host.registries()
        .and_then(|access| access.registry(RegistryId::ENTITY_TYPE).ok())
        .map(|registry| {
            registry
                .entries()
                .iter()
                .map(|entry| entry.key.key.clone())
                .collect()
        })
        .unwrap_or_default()
}

fn entity_list(
    host: &mut dyn CommandHost,
    source: PaperCommandSourceStack,
    sender: SenderHandle,
    args: &[&str],
) -> Result<(), CommandError> {
    const USAGE: &str = "Usage: /paper entity list [filter] [world]";
    if !args
        .first()
        .is_some_and(|arg| arg.eq_ignore_ascii_case("list"))
    {
        return source.send_failure(host, "Use /paper entity list [filter] [world] to get entity info that matches the optional filter.");
    }
    let pattern = args.get(1).copied().unwrap_or("*");
    let entity_types = entity_types(host);
    let server = paper(host)?;
    let mut names = BTreeSet::new();
    for kind in entity_types {
        if server.entity_filter(&kind, pattern)? {
            names.insert(kind);
        }
    }
    if names.is_empty() {
        source.send_failure(
            host,
            "Invalid filter, does not match any entities. Use /paper entity list for a proper list",
        )?;
        return source.send_failure(host, USAGE);
    }
    let worlds = server.worlds();
    let selected = if let Some(name) = args.get(2) {
        let key = Key::parse(name).ok();
        worlds.iter().find(|world| Some(&world.key) == key.as_ref())
    } else {
        let player = server.player_sender(sender);
        worlds.iter().find(|world| {
            player
                .as_ref()
                .is_some_and(|player| world.handle == player.world)
        })
    };
    let Some(world) = selected else {
        if let Some(name) = args.get(2) {
            source.send_failure(
                host,
                format!("Could not load world for {name}. Please select a valid world."),
            )?;
        } else {
            source.send_failure(host, "Please specify the key of a world")?;
            source.send_failure(host, "To do so without a filter, specify '*' as the filter")?;
        }
        return source.send_failure(host, USAGE);
    };
    let entities = server.entities(world.handle)?;
    let mut counts: BTreeMap<_, (usize, usize)> = BTreeMap::new();
    let mut chunks: BTreeMap<_, (usize, bool)> = BTreeMap::new();
    let mut all_non_ticking = 0usize;
    for entity in &entities {
        all_non_ticking += usize::from(!entity.entity_ticking);
        if !names.contains(&entity.kind) {
            continue;
        }
        let (total, non_ticking) = counts.entry(&entity.kind).or_default();
        *total += 1;
        *non_ticking += usize::from(!entity.entity_ticking);
        if names.len() == 1 {
            let (count, ticking) = chunks.entry(entity.chunk).or_default();
            *count += 1;
            *ticking = entity.chunk_ticking;
        }
    }
    if counts.is_empty() {
        return source.send_failure(host, "No entities found.");
    }
    if names.len() == 1 {
        if let Some((kind, (total, non_ticking))) = counts.first_key_value() {
            source.send_reply(
                host,
                format!(
                    "Entity: {kind} Total Ticking: {}, Total Non-Ticking: {non_ticking}",
                    total - non_ticking
                ),
            )?;
        }
        let mut by_chunk: Vec<_> = chunks.into_iter().collect();
        by_chunk
            .sort_by_key(|([x, z], (count, _))| (std::cmp::Reverse(*count), format!("[{x}, {z}]")));
        for ([x, z], (count, ticking)) in by_chunk.into_iter().take(10) {
            let state = if ticking { "Ticking" } else { "Non-Ticking" };
            let (block_x, block_z) = (i64::from(x) * 16 + 8, i64::from(z) * 16 + 8);
            let command = format!(
                "/minecraft:execute as @s in {} run tp {block_x} 128 {block_z}",
                world.command_name
            );
            source.send_reply(
                host,
                Component::run(format!("  {count}: {x}, {z} ({state})"), command),
            )?;
        }
    } else {
        let total: usize = counts.values().map(|(count, _)| count).sum();
        let ticking = total as i128 - all_non_ticking as i128;
        source.send_reply(
            host,
            format!("Total Ticking: {ticking}, Total Non-Ticking: {all_non_ticking}"),
        )?;
        let mut counts: Vec<_> = counts.into_iter().collect();
        counts.sort_by_key(|(kind, (count, _))| (std::cmp::Reverse(*count), *kind));
        for (kind, (count, non_ticking)) in counts {
            source.send_reply(
                host,
                format!("  {} ({non_ticking}) : {kind}", count - non_ticking),
            )?;
        }
        source.send_reply(
            host,
            "* First number is ticking entities, second number is non-ticking entities",
        )?;
    }
    Ok(())
}

fn matches_filter(value: &str, pattern: &str) -> bool {
    // Java expands '*' to zero or more characters and '?' to an optional character.
    let mut matched = vec![false; value.len() + 1];
    matched[0] = true;
    for token in pattern.bytes() {
        let mut next = vec![false; matched.len()];
        if matches!(token, b'*' | b'?') {
            next[0] = matched[0];
        }
        for (index, ch) in value.bytes().enumerate() {
            next[index + 1] = match token {
                b'*' => matched[index + 1] || next[index],
                b'?' => matched[index + 1] || matched[index],
                b'.' => matched[index],
                literal => literal == ch && matched[index],
            };
        }
        matched = next;
    }
    matched[value.len()]
}

fn mobcaps(
    host: &mut dyn CommandHost,
    source: PaperCommandSourceStack,
    sender: SenderHandle,
    player: bool,
    args: &[&str],
) -> Result<(), CommandError> {
    if args.len() > 1 {
        return source.send_failure(host, "Too many arguments!");
    }
    let server = paper(host)?;
    if player {
        let player = match args.first() {
            Some(name) => server
                .players(None)
                .into_iter()
                .find(|player| player.name.eq_ignore_ascii_case(name)),
            None => server.player_sender(sender),
        };
        let Some(player) = player else {
            let message = args.first().map_or_else(
                || "Must specify a player! ex: '/paper playermobcaps playerName'".into(),
                |name| format!("Could not find player named '{name}'"),
            );
            return source.send_failure(host, message);
        };
        let Some(caps) = server.player_mobcaps(player.handle)? else {
            return source.send_failure(
                host,
                "Use '/paper mobcaps' for worlds where per-player mob spawning is disabled.",
            );
        };
        source.send_reply(host, format!("Mobcaps for player: {}", player.name))?;
        return source.send_reply(host, format_caps(&caps));
    }
    let mut worlds = server.worlds();
    match args.first() {
        Some(&"*") => {}
        Some(name) => {
            let key = Key::parse(name).ok();
            worlds.retain(|world| Some(&world.key) == key.as_ref());
            if worlds.is_empty() {
                return source.send_failure(host, format!("'{name}' is not a valid world!"));
            }
        }
        None => {
            let Some(player) = server.player_sender(sender) else {
                return source.send_failure(
                    host,
                    "Must specify a world! ex: '/paper mobcaps minecraft:overworld'",
                );
            };
            worlds.retain(|world| world.handle == player.world);
        }
    }
    let mut reports = Vec::new();
    for world in worlds {
        let (chunks, caps) = server.world_mobcaps(world.handle)?;
        reports.push((world.key, chunks, caps));
    }
    for (world, chunks, caps) in reports {
        source.send_reply(
            host,
            format!("Mobcaps for world: {world} ({chunks} spawnable chunks)"),
        )?;
        source.send_reply(host, format_caps(&caps))?;
    }
    Ok(())
}

fn format_caps(caps: &[Mobcap]) -> String {
    caps.iter()
        .map(|cap| {
            let display = cap
                .limit
                .map_or_else(|| "n/a".into(), |limit| format!("{}/{limit}", cap.count));
            format!("  {}: {display}", cap.category)
        })
        .collect::<Vec<_>>()
        .join("\n")
}
