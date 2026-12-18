//! Built-in commands and host-supplied help and plugin metadata.
use super::{
    Command, CommandCall, CommandException, CommandExecutor, CommandLocation, CommandResult,
    TabCompleter, starts_with_ignore_case,
};

pub trait BukkitCommand: CommandExecutor + TabCompleter {}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PluginDescription {
    pub name: String,
    pub version: String,
    pub enabled: bool,
    pub provides: Vec<String>,
    pub description: Option<String>,
    pub website: Option<String>,
    pub authors: Vec<String>,
    pub contributors: Vec<String>,
}
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct HelpTopic {
    pub name: String,
    pub short_text: String,
    pub text: String,
    pub permission: Option<String>,
}
impl HelpTopic {
    fn can_see(&self, call: &CommandCall<'_>) -> bool {
        self.permission
            .as_deref()
            .is_none_or(|permission| call.sender.has_permission(permission))
    }
}
fn builtin(
    name: &str,
    executor: impl BukkitCommand + 'static,
    description: &str,
    usage: &str,
    aliases: &[&str],
    permission: &str,
) -> Command {
    let mut command = Command::new(name, executor);
    command.bukkit_fallback = true;
    command.description = description.into();
    command.usage = usage.into();
    command.permission = Some(permission.into());
    command.set_aliases(aliases.iter().map(|alias| (*alias).into()).collect());
    command
}

pub struct HelpCommand;
pub struct PluginsCommand;
pub struct ReloadCommand;
pub struct TimingsCommand;
pub struct VersionCommand;
macro_rules! builtin_impl {
    ($($command:ident),+) => {$(
        impl BukkitCommand for $command {}
        impl CommandExecutor for $command {
            fn on_command(&self, command: &Command, call: &mut CommandCall<'_>) -> CommandResult<bool> {
                if command.test_permission(call.sender, call.server) { self.run(command, call)?; }
                Ok(true)
            }
            fn tab_completer(&self) -> Option<&dyn TabCompleter> { Some(self) }
        }
        impl TabCompleter for $command {
            fn on_tab_complete(&self, _: &Command, call: &mut CommandCall<'_>, _: Option<&CommandLocation>) -> CommandResult<Option<Vec<String>>> {
                Ok(Some(self.suggest(call)))
            }
        }
    )+};
}
builtin_impl!(
    HelpCommand,
    PluginsCommand,
    ReloadCommand,
    TimingsCommand,
    VersionCommand
);

impl HelpCommand {
    pub fn command() -> Command {
        builtin(
            "help",
            Self,
            "Shows the help menu",
            "/help <pageNumber>\n/help <topic>\n/help <topic> <pageNumber>",
            &["?"],
            "bukkit.command.help",
        )
    }
    fn run(&self, _: &Command, call: &mut CommandCall<'_>) -> CommandResult<()> {
        let (args, page) = match call.args.split_last() {
            Some((last, args)) if !last.is_empty() && last.bytes().all(|b| b.is_ascii_digit()) => {
                let radix = if last.starts_with('0') { 8 } else { 10 };
                (
                    args,
                    i32::from_str_radix(last, radix).unwrap_or(1).max(1) as usize,
                )
            }
            _ => (call.args, 1),
        };
        let query = args.join(" ");
        let topics = call.server.help_topics();
        let exact = topics.iter().find(|topic| topic.name == query).or_else(|| {
            topics
                .iter()
                .find(|topic| topic.name.strip_prefix('/') == Some(query.as_str()))
        });
        let (name, body) = if let Some(topic) = exact.filter(|topic| topic.can_see(call)) {
            (topic.name.as_str(), topic.text.clone())
        } else if exact.is_none() && !query.trim_start_matches('/').is_empty() {
            let search: Vec<_> = query.trim_start_matches('/').encode_utf16().collect();
            let limit = search.len() / 5 + 3;
            let mut possible: Vec<_> = topics
                .iter()
                .filter(|topic| {
                    let partial: Vec<_> = topic
                        .name
                        .trim_start_matches('/')
                        .encode_utf16()
                        .take(search.len())
                        .collect();
                    partial.len() == search.len()
                        && topic
                            .name
                            .trim_start_matches('/')
                            .chars()
                            .next()
                            .map(|c| c.to_lowercase().to_string())
                            == query
                                .trim_start_matches('/')
                                .chars()
                                .next()
                                .map(|c| c.to_lowercase().to_string())
                        && distance(&search, &partial) < limit
                        && topic.can_see(call)
                })
                .collect();
            possible.sort_by_cached_key(|topic| topic.name.to_lowercase());
            if possible.is_empty() {
                call.sender.send_message(&format!("§cNo help for {query}"));
                return Ok(());
            }
            let lines: Vec<_> = possible
                .iter()
                .map(|topic| format!("{}: {}", topic.name, topic.short_text))
                .collect();
            (
                "Search",
                format!(
                    "Search for: {}\n{}",
                    query.trim_start_matches('/'),
                    lines.join("\n")
                ),
            )
        } else {
            call.sender.send_message(&format!("§cNo help for {query}"));
            return Ok(());
        };
        let (height, width) = if call.sender.is_console() {
            (usize::MAX, usize::MAX)
        } else {
            (9, 55)
        };
        let mut lines = Vec::new();
        for line in body.split('\n') {
            let mut current = String::new();
            for word in line.split(' ') {
                if !current.is_empty() && current.chars().count() + word.chars().count() + 1 > width
                {
                    lines.push(std::mem::take(&mut current));
                }
                if !current.is_empty() {
                    current.push(' ');
                }
                current.push_str(word);
            }
            lines.push(current);
        }
        let pages = lines.len().div_ceil(height);
        let page = page.min(pages);
        let mut header = format!("--------- Help: {name} ");
        if pages > 1 {
            header.push_str(&format!("({page}/{pages}) "));
        }
        header.push_str(&"-".repeat(55usize.saturating_sub(header.encode_utf16().count())));
        call.sender.send_message(&header);
        for line in lines.iter().skip((page - 1) * height).take(height) {
            call.sender.send_message(line);
        }
        Ok(())
    }
    fn suggest(&self, call: &CommandCall<'_>) -> Vec<String> {
        let [prefix] = call.args else {
            return Vec::new();
        };
        call.server
            .help_topics()
            .into_iter()
            .filter(|topic| topic.can_see(call))
            .map(|topic| {
                topic
                    .name
                    .strip_prefix('/')
                    .unwrap_or(&topic.name)
                    .to_owned()
            })
            .filter(|name| name.starts_with(prefix))
            .collect()
    }
}

fn distance(a: &[u16], b: &[u16]) -> usize {
    let limit = a.len() + b.len();
    let mut matrix = vec![vec![limit; b.len() + 2]; a.len() + 2];
    for i in 0..=a.len() {
        matrix[i + 1][1] = i;
    }
    for j in 0..=b.len() {
        matrix[1][j + 1] = j;
    }
    let mut last_row = std::collections::HashMap::new();
    for (row, left) in a.iter().enumerate() {
        let i = row + 1;
        let mut last_column = 0;
        for (column, right) in b.iter().enumerate() {
            let j = column + 1;
            let previous_row = *last_row.get(right).unwrap_or(&0);
            let previous_column = last_column;
            let equal = left == right;
            if equal {
                last_column = j;
            }
            matrix[i + 1][j + 1] = (matrix[i][j] + usize::from(!equal))
                .min(matrix[i][j + 1] + 1)
                .min(matrix[i + 1][j] + 1)
                .min(
                    matrix[previous_row][previous_column]
                        + (i - previous_row - 1)
                        + 1
                        + (j - previous_column - 1),
                );
        }
        last_row.insert(left, i);
    }
    matrix[a.len() + 1][b.len() + 1]
}

impl PluginsCommand {
    pub fn command(name: &str) -> Command {
        builtin(
            name,
            Self,
            "Gets a list of plugins running on the server",
            "/plugins",
            &["pl"],
            "bukkit.command.plugins",
        )
    }
    fn run(&self, _: &Command, call: &mut CommandCall<'_>) -> CommandResult<()> {
        let plugins = call.server.plugins();
        let names: Vec<_> = plugins
            .iter()
            .map(|plugin| {
                let color = if plugin.enabled { "§a" } else { "§c" };
                let mut display = format!("{color}{}", plugin.name);
                if !plugin.provides.is_empty() {
                    display.push_str(&format!(" ({})", plugin.provides.join(", ")));
                }
                display
            })
            .collect();
        call.sender.send_message(&format!(
            "Plugins ({}): {}",
            names.len(),
            names.join("§f, ")
        ));
        Ok(())
    }
    fn suggest(&self, _: &CommandCall<'_>) -> Vec<String> {
        Vec::new()
    }
}

impl ReloadCommand {
    pub const RELOADING_DISABLED_MESSAGE: &str =
        "A lifecycle event handler has been registered which makes reloading plugins not possible";
    pub fn command(name: &str) -> Command {
        builtin(
            name,
            Self,
            "Reloads the server configuration and plugins",
            "/reload [permissions|commands|confirm]",
            &["rl"],
            "bukkit.command.reload",
        )
    }
    fn run(&self, command: &Command, call: &mut CommandCall<'_>) -> CommandResult<()> {
        let mut confirmed = call.server.reload_confirmed();
        if let [argument] = call.args {
            match argument.to_ascii_lowercase().as_str() {
                "permissions" => {
                    call.server.reload_permissions();
                    Command::broadcast_command_message(
                        call,
                        "§aPermissions successfully reloaded.",
                        true,
                    );
                    return Ok(());
                }
                "commands" => {
                    let message = if call.server.reload_command_aliases() {
                        "§aCommand aliases successfully reloaded."
                    } else {
                        "§cAn error occurred while trying to reload command aliases."
                    };
                    Command::broadcast_command_message(call, message, true);
                    return Ok(());
                }
                "confirm" => confirmed = true,
                _ => {
                    Command::broadcast_command_message(
                        call,
                        &format!("§cUsage: {}", command.usage),
                        true,
                    );
                    return Ok(());
                }
            }
        }
        if !confirmed {
            Command::broadcast_command_message(
                call,
                "§cAre you sure you wish to reload your server? This command will be removed soon. Doing so may cause bugs and memory leaks. It is recommended to restart instead of using /bukkit:reload. To confirm, please type §e/bukkit:reload confirm",
                true,
            );
            return Ok(());
        }
        Command::broadcast_command_message(
            call,
            "§cPlease note that this command is not supported, may cause issues when using some plugins, and will be removed soon.",
            true,
        );
        Command::broadcast_command_message(
            call,
            "§cIf you encounter any issues please use the /stop command to restart your server.",
            true,
        );
        if let Err(error) = call.server.reload() {
            if error == CommandException::Execution(Self::RELOADING_DISABLED_MESSAGE.into()) {
                Command::broadcast_command_message(
                    call,
                    &format!("§c{}", Self::RELOADING_DISABLED_MESSAGE),
                    true,
                );
                return Ok(());
            }
            return Err(error);
        }
        Command::broadcast_command_message(call, "§aReload complete.", true);
        Ok(())
    }
    fn suggest(&self, _: &CommandCall<'_>) -> Vec<String> {
        vec!["permissions".into(), "commands".into()]
    }
}

impl TimingsCommand {
    pub fn command(name: &str) -> Command {
        builtin(
            name,
            Self,
            "Manages Spigot Timings data to see performance of the server.",
            "/timings <reset|report|on|off|verbon|verboff>",
            &[],
            "bukkit.command.timings",
        )
    }
    fn run(&self, _: &Command, call: &mut CommandCall<'_>) -> CommandResult<()> {
        call.sender.send_message("[!] The timings profiler is in no-op mode and will be fully removed in a later update.\n    We recommend migrating to the spark profiler.\n    For more information please visit: https://github.com/PaperMC/Paper/discussions/10565");
        Ok(())
    }
    fn suggest(&self, call: &CommandCall<'_>) -> Vec<String> {
        let [prefix] = call.args else {
            return Vec::new();
        };
        ["report", "reset", "on", "off", "paste", "verbon", "verboff"]
            .into_iter()
            .filter(|word| starts_with_ignore_case(word, prefix))
            .map(str::to_owned)
            .collect()
    }
}

impl VersionCommand {
    pub fn command(name: &str) -> Command {
        builtin(
            name,
            Self,
            "Gets the version of this server including any plugins in use",
            "/version [plugin name]",
            &["ver", "about"],
            "bukkit.command.version",
        )
    }
    fn run(&self, _: &Command, call: &mut CommandCall<'_>) -> CommandResult<()> {
        if call.args.is_empty() {
            call.sender.send_message(&call.server.version_message());
            return Ok(());
        }
        let name = call.args.join(" ");
        let plugins = call.server.plugins();
        if let Some(plugin) = plugins.iter().find(|plugin| plugin.name == name) {
            describe(plugin, call);
        } else {
            let name = name.to_lowercase();
            let mut found = false;
            for plugin in plugins
                .iter()
                .filter(|plugin| plugin.name.to_lowercase().contains(&name))
            {
                describe(plugin, call);
                found = true;
            }
            if !found {
                call.sender.send_messages(&[
                    "This server is not running any plugin by that name.",
                    "Use /plugins to get a list of plugins.",
                ]);
            }
        }
        Ok(())
    }
    fn suggest(&self, call: &CommandCall<'_>) -> Vec<String> {
        let [prefix] = call.args else {
            return Vec::new();
        };
        call.server
            .plugins()
            .into_iter()
            .map(|plugin| plugin.name)
            .filter(|name| starts_with_ignore_case(name, prefix))
            .collect()
    }
}
fn describe(plugin: &PluginDescription, call: &mut CommandCall<'_>) {
    call.sender
        .send_message(&format!("§a{}§f version §a{}", plugin.name, plugin.version));
    if let Some(text) = &plugin.description {
        call.sender.send_message(text);
    }
    if let Some(site) = &plugin.website {
        call.sender.send_message(&format!("Website: §a{site}"));
    }
    for (label, names) in [
        (
            if plugin.authors.len() == 1 {
                "Author"
            } else {
                "Authors"
            },
            &plugin.authors,
        ),
        ("Contributors", &plugin.contributors),
    ] {
        if let Some((last, rest)) = names.split_last() {
            let names = if rest.is_empty() {
                last.clone()
            } else {
                format!("{}§f and §a{last}", rest.join("§f, §a"))
            };
            call.sender.send_message(&format!("{label}: §a{names}"));
        }
    }
}
