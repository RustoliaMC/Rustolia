use super::*;
use crate::commands::{Command, CommandKind, CommandSet, DispatchError, ScoreSuggestions};
pub(in crate::play) mod admin;
pub(in crate::play) mod advancement;
pub(in crate::play) mod attribute;
pub(in crate::play) mod border;
pub(in crate::play) mod bossbar;
pub(in crate::play) mod canvas;
mod clear;
pub(in crate::play) mod data;
pub(in crate::play) mod datapack;
mod effect;
mod enchant;
pub(in crate::play) mod execute;
mod experience;
pub(in crate::play) mod fill;
pub(in crate::play) mod forceload;
pub(in crate::play) mod functions;
mod give;
pub(in crate::play) mod item;
pub(in crate::play) mod locate;
pub(in crate::play) mod mailbox;
pub(in crate::play) mod message;
pub(in crate::play) mod particles;
#[cfg(test)]
mod permission_tests;
mod permissions;
pub(in crate::play) mod raid;
pub(in crate::play) mod random;
pub(in crate::play) mod recipe;
mod regionbar;
pub(in crate::play) mod scoreboard;
pub(in crate::play) mod server;
pub(in crate::play) mod sounds;
pub(in crate::play) mod spawnpoint;
pub(in crate::play) mod spread;
pub(in crate::play) mod tags;
pub(in crate::play) mod targets;
pub(in crate::play) mod team;
mod title;
pub(in crate::play) mod vanilla;

// EntityArgument.getPlayers runs before GiveCommand checks the quantity.
// Rejection happens before the recipient's owner or mailbox is involved.
pub(in crate::play) fn give_limit_error(
    error: DispatchError<'_>,
    registry: &RegistrySnapshot,
    found: impl FnOnce(&str) -> bool,
) -> Option<team::Reply> {
    let DispatchError::GiveLimit {
        target,
        item,
        maximum,
    } = error
    else {
        return None;
    };
    if !found(target) {
        return Some(mailbox::missing_player());
    }
    let (display, label) = registry.item_display(item)?;
    Some(team::argument_error(
        "commands.give.failed.toomanyitems",
        vec![crate::nbt::Tag::Int(maximum), display],
        format!("Can't give more than {maximum} of {label}"),
    ))
}

/// Server-scoped vanilla commands the console cannot service directly. Each
/// reports why instead of reaching the player-only command runtime.
pub(in crate::play) fn console_server_command(command: Command) -> io::Result<String> {
    let reply = match command {
        Command::Dialog(_) => team::failure("A player is required to run this command here"),
        Command::Test(_) => team::failure("GameTest execution is unavailable in this server world"),
        _ => team::failure("Server command runtime is unavailable from the console"),
    };
    reply.console()
}

/// Current TPS and MSPT budget for `/tps`.
pub(in crate::play) fn tps_line(rate: crate::tick::TickRate) -> String {
    let mspt = rate.interval_ns() as f64 / 1.0e6;
    format!("TPS: {:.2}, MSPT: {mspt:.2}", rate.tps())
}

/// Aliases of the plugin listing command.
fn is_plugins_label(body: &str) -> bool {
    matches!(body, "plugins" | "pl" | "bukkit:plugins" | "bukkit:pl")
}

/// Optional Bukkit command provider. Arguments exclude the leading slash.
/// The provider receives the current player entity ID on its owner thread.
/// None delegates to native commands, while an empty list is a handled
/// request with no lines to send. Check permissions on every request.
pub type PluginCommands = Arc<dyn Fn(i32, PluginCommand) -> Option<Vec<String>> + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginCommand {
    Roots,
    /// Transform the permitted protocol tree on the owner's command bridge.
    /// The binary response stays separate from text replies and suggestions.
    Tree {
        packet: Arc<[u8]>,
        response: Arc<std::sync::OnceLock<Vec<u8>>>,
    },
    Help,
    Execute(String),
    Suggest(String),
    Permissions(Vec<&'static str>),
}

// A Bukkit callback runs on a tick worker, often while the connection is
// waiting for its reply. Native commands must run back on that connection.
// Key the bounded sender by server and login, never by reusable player name.
type Login = (usize, i32);
static DISPATCHERS: Mutex<BTreeMap<Login, mpsc::SyncSender<String>>> = Mutex::new(BTreeMap::new());

pub(super) struct NativeCommands {
    login: Login,
    requests: mpsc::Receiver<String>,
}

impl NativeCommands {
    pub(super) fn register(slot: &Slot) -> Self {
        let login = (Arc::as_ptr(&slot.roster.limits) as usize, slot.id);
        let (tx, requests) = mpsc::sync_channel(mailbox::CAPACITY);
        DISPATCHERS.lock().unwrap().insert(login, tx);
        Self { login, requests }
    }
}

impl Drop for NativeCommands {
    fn drop(&mut self) {
        DISPATCHERS.lock().unwrap().remove(&self.login);
    }
}

impl PlayerEntities {
    /// Accept a native command for the current login. The connection resolves
    /// its source and rechecks permissions immediately before execution.
    pub fn dispatch_command(&self, id: i32, input: String) -> bool {
        if !crate::commands::function_command_root(&input)
            || input.contains(['\n', '\r', '\0'])
            || input.encode_utf16().count()
                > crate::protocol_game::ServerboundCommandSuggestionPacket::COMMAND_LIMIT
            || self.plugin_player_uuid(id).is_none()
        {
            return false;
        }
        let login = (Arc::as_ptr(&self.limits) as usize, id);
        DISPATCHERS
            .lock()
            .unwrap()
            .get(&login)
            .is_some_and(|sender| sender.try_send(input).is_ok())
    }
}

/// Match the dedicated command requirements. The local spawn shortcut
/// is available alongside public help, messaging and trigger.
pub(in crate::play) fn available(world: &World, level: Option<u8>, regionbar: bool) -> CommandSet {
    use CommandKind::*;
    if level.is_some_and(|level| level < 2) {
        let mut commands = CommandSet::only(&[Spawn, Help, Message, Emote, TeamMessage, Trigger]);
        if regionbar {
            commands = commands.with(RegionBar);
        }
        if level == Some(1) {
            commands = commands
                .with(List)
                .with(Random)
                .with(RandomValue)
                .with(RandomRoll)
                .with(RandomReset);
        }
        return commands;
    }
    let mut commands = CommandSet::only(&[
        Teleport,
        Execute,
        Clone,
        Fill,
        FillBiome,
        Place,
        ForceLoad,
        SpreadPlayers,
        Spawn,
        Help,
        List,
        Message,
        Emote,
        TeamMessage,
        SetBlock,
        Tag,
        WorldBorder,
        Random,
        RandomReset,
        RandomValue,
        RandomRoll,
        Particle,
        Kill,
        Damage,
        Rotate,
        Ride,
        Spectate,
        Swing,
        PostEffect,
        Waypoint,
        Say,
        Seed,
        Locate,
        TimeQuery,
        TimeSet,
        GameMode,
        DefaultGameMode,
        Version,
        GameRule,
        Weather,
        Give,
        Item,
        Loot,
        Attribute,
        Data,
        DataPack,
        Function,
        Schedule,
        Return,
        Dialog,
        FetchProfile,
        Test,
        Difficulty,
        Stopwatch,
        Summon,
        Team,
        Advancement,
        BossBar,
        SpawnPoint,
        Scoreboard,
        Trigger,
        SetWorldSpawn,
        Clear,
        Effect,
        Enchant,
        Experience,
        PlaySound,
        StopSound,
        TellRaw,
        Title,
        Raid,
        Recipe,
        RegionBar,
    ]);
    if level.is_none_or(|n| n >= 3) {
        commands = commands
            .with(Debug)
            .with(Op)
            .with(Deop)
            .with(Kick)
            .with(Transfer)
            .with(IdleTimeout)
            .with(Ban)
            .with(BanList)
            .with(Pardon)
            .with(Whitelist)
            .with(BanIp)
            .with(PardonIp);
        commands = commands
            .with(MobCaps)
            .with(SetMaxPlayers)
            .with(WorldDistance)
            .with(RegionTick)
            .with(CanvasHelp)
            .with(CanvasReload);
    }
    commands = commands.with_save_commands(level);
    if level.is_none_or(|level| level >= 4) {
        commands = commands.with(Stop).with(Perf);
    }
    if !world.dev_commands || level.is_some_and(|level| level < 3) {
        commands = commands.without(Raid);
    }
    if !regionbar && level.is_some_and(|level| level < 3) {
        commands = commands.without(RegionBar);
    }
    let recipes = world.active_recipes();
    if recipes.crafting.as_ref().is_none_or(|book| {
        book.displays().is_empty() && book.station_displays().is_empty()
    }) && recipes.cooking.as_ref().is_none_or(|tables| tables.displays().is_empty())
    {
        commands = commands.without(Recipe);
    }
    if world.anvils.is_none() {
        commands = commands.without(Enchant);
    }
    if world.seed().is_none() {
        commands = commands.without(Seed);
    }
    if world.copied() && !world.in_place_java() {
        commands = commands
            .without(Summon)
            .without(ForceLoad)
            .without(Fill)
            .without(FillBiome)
            .without(Place)
            .without(Clone);
    }
    datapack::commands(world, commands)
}

pub(super) fn send_level(conn: &mut Socket, id: i32, level: u8) -> io::Result<()> {
    let mut event = id.to_be_bytes().to_vec();
    event.push(24 + level); // EntityEvent.PERMISSION_LEVEL_ALL through OWNERS
    conn.send(crate::armor::ENTITY_EVENT, &event)
}

pub(super) fn for_mounts(
    mut commands: CommandSet,
    worlds: Option<&crate::play::dimensions::Worlds>,
) -> CommandSet {
    if advancement::catalog(worlds).is_none() {
        commands = commands.without(CommandKind::Advancement);
    }
    if commands.contains(CommandKind::SaveAll) && !server::player_saves_enabled(worlds) {
        commands = commands.without(CommandKind::SaveAll);
    }
    commands
}

pub(super) fn suggestion_request(
    mut data: &[u8],
    can_use_long_commands: bool,
) -> io::Result<(i32, Option<&str>)> {
    use crate::protocol_game::ServerboundCommandSuggestionPacket as Suggestion;

    let id = varint(&mut data, 5)? as i32;
    let bytes = varint(&mut data, 5)? as usize;
    let (text, rest) = data
        .split_at_checked(bytes)
        .ok_or_else(|| invalid("truncated suggestion string"))?;
    end(rest)?;
    let limit = if can_use_long_commands {
        Suggestion::COMMAND_LIMIT
    } else {
        Suggestion::CHAT_LIMIT
    };
    let text = std::str::from_utf8(text).map_err(|_| invalid("invalid UTF-8"))?;
    Ok((
        id,
        (bytes <= limit * 3 && text.encode_utf16().count() <= limit).then_some(text),
    ))
}

#[cfg(test)]
#[test]
fn command_refresh_is_scoped_to_the_requested_login() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let roster = Roster::default();
    let login = |name: &str, id| {
        roster
            .reserve(
                &world,
                &Profile {
                    name: name.into(),
                    id: [id; 16],
                    properties: Vec::new(),
                },
            )
            .map(Option::unwrap)
    };
    let target = login("Target", 1)?;
    let other = login("Other", 2)?;
    let players = roster.entities();
    assert!(players.refresh_commands(target.id));
    assert!(target.take_command_refresh());
    assert!(!target.take_command_refresh());
    assert!(!other.take_command_refresh());
    let retired = target.id;
    drop(target);
    assert!(!players.refresh_commands(retired));
    assert!(!other.take_command_refresh());
    drop(other);
    executor.shutdown().unwrap();
    Ok(())
}

#[cfg(test)]
#[test]
fn command_suggestion_limits_count_utf16_units_and_preserve_request_id() {
    use crate::protocol_game::ServerboundCommandSuggestionPacket as Suggestion;

    fn request(input: &str) -> Vec<u8> {
        let mut packet = Vec::new();
        put_varint(&mut packet, 17);
        put_string(&mut packet, input);
        packet
    }

    let input = format!("/{}", "🎮".repeat(128));
    let packet = request(&input);
    assert_eq!(
        suggestion_request(&packet, true).unwrap(),
        (17, Some(input.as_str()))
    );
    assert_eq!(suggestion_request(&packet, false).unwrap(), (17, None));

    let limit = "a".repeat(Suggestion::COMMAND_LIMIT);
    assert!(
        suggestion_request(&request(&limit), true)
            .unwrap()
            .1
            .is_some()
    );
    let mut packet = request(&format!("{limit}a"));
    assert_eq!(suggestion_request(&packet, true).unwrap(), (17, None));
    packet.pop();
    assert!(suggestion_request(&packet, true).is_err());
}

impl Session<'_> {
    // Packet-only game mode and gamerule gates use native levels.
    pub(super) fn commands(&self) -> CommandSet {
        for_mounts(
            available(self.world, self.slot.operator_level(), false),
            self.worlds,
        )
    }

    fn send_tree(&mut self, commands: CommandSet, roots: &[String], joined: bool) -> io::Result<()> {
        let packet = commands.tree_with_plugins(roots);
        if joined && self.plugin_commands.is_some() {
            let packet: Arc<[u8]> = packet.into();
            let response = Arc::new(std::sync::OnceLock::new());
            self.plugin(PluginCommand::Tree {
                packet: packet.clone(),
                response: response.clone(),
            })?;
            self.conn.send(16, response.get().map_or(packet.as_ref(), Vec::as_slice))?;
        } else {
            self.conn.send(16, &packet)?;
        }
        self.sent_commands = commands;
        Ok(())
    }

    fn permissions_changed(&self, commands: CommandSet) -> bool {
        self.sent_commands != commands
    }

    // Recheck after command rewrites and on completion requests. The last
    // advertised tree is only a hint for suppressing duplicate packets.
    pub(super) fn input_commands(&mut self, joined: bool) -> io::Result<CommandSet> {
        let commands = self.permitted(self.slot.operator_level(), joined)?;
        if joined && self.permissions_changed(commands) {
            let roots = self.plugin(PluginCommand::Roots)?.unwrap_or_default();
            self.send_tree(commands, &roots, joined)?;
        }
        Ok(commands)
    }

    pub(super) fn refresh_permissions(&mut self, joined: bool) -> io::Result<()> {
        let level = self.slot.operator_level();
        if level != self.sent_level {
            self.send_permissions(level, joined)?;
        }
        Ok(())
    }

    pub(super) fn resend_permissions(&mut self) -> io::Result<()> {
        self.send_permissions(self.slot.operator_level(), true)
    }

    fn send_permissions(&mut self, level: Option<u8>, joined: bool) -> io::Result<()> {
        let commands = self.permitted(level, joined)?;
        let roots = if joined {
            self.plugin(PluginCommand::Roots)?.unwrap_or_default()
        } else {
            Vec::new()
        };
        // The unconfigured local lab grants the entire command set.
        send_level(self.conn, self.slot.id, level.unwrap_or(4))?;
        self.send_tree(commands, &roots, joined)?;
        self.sent_level = level;
        Ok(())
    }

    fn plugin(&self, request: PluginCommand) -> io::Result<Option<Vec<String>>> {
        let Some(provider) = self.plugin_commands.cloned() else {
            return Ok(None);
        };
        let id = self.slot.id;
        self.slot
            .on_owner(&self.world.live, move || provider(id, request))
    }

    pub(super) fn send_plugin_commands(&mut self) -> io::Result<()> {
        let roots = self.plugin(PluginCommand::Roots)?.unwrap_or_default();
        let commands = self.permitted(self.slot.operator_level(), true)?;
        // Send events can also filter a purely native tree with no plugin roots.
        if self.plugin_commands.is_some() || self.permissions_changed(commands) {
            self.send_tree(commands, &roots, true)?;
        }
        Ok(())
    }

    pub(super) fn empty_suggestions(&mut self, id: i32) -> io::Result<()> {
        self.packet_diagnostics
            .rejected(PacketOutcome::Ignored, "command suggestion length");
        let mut payload = Vec::new();
        put_varint(&mut payload, id as u32 as usize);
        payload.extend([0, 0, 0]);
        self.conn.send(15, &payload)
    }

    pub(super) fn suggest(&mut self, id: i32, input: &str, joined: bool) -> io::Result<()> {
        let commands = self.input_commands(joined)?;
        let body = input.strip_prefix('/').unwrap_or(input);
        let extra = if joined && self.plugin_commands.is_some() {
            match body.split_once(' ') {
                None => self.plugin(PluginCommand::Roots)?,
                Some((name, _)) if commands.plugin_label(&name.to_ascii_lowercase()) => {
                    self.plugin(PluginCommand::Suggest(body.to_owned()))?
                }
                _ => None,
            }
        } else {
            None
        };
        let profiles = if extra.is_none() {
            admin::suggestions(commands, &self.slot.roster, body)
        } else {
            None
        };
        let packet = match extra {
            Some(values) => commands.suggestions_with_plugins(id, input, self.registry, &values),
            None if profiles.is_some() => {
                let prefix = body.rsplit(' ').next().unwrap_or_default();
                commands.entity_tag_suggestions(
                    id,
                    input,
                    prefix,
                    profiles.as_deref().unwrap_or_default(),
                )
            }
            None if commands.contains(CommandKind::Random)
                && match body.split(' ').collect::<Vec<_>>().as_slice() {
                    ["random", "reset", _] => commands.contains(CommandKind::RandomReset),
                    ["random", "value", _, _] => commands.contains(CommandKind::RandomValue),
                    ["random", "roll", _, _] => commands.contains(CommandKind::RandomRoll),
                    _ => false,
                } =>
            {
                let prefix = body.rsplit(' ').next().unwrap_or_default();
                let mut names = self.world.sequence_names();
                if body.starts_with("random reset ") {
                    names.push("*".to_owned());
                }
                commands.entity_tag_suggestions(id, input, prefix, &names)
            }
            None if commands.contains(CommandKind::DataPack)
                && commands.contains(CommandKind::Reload)
                && let Some((action, prefix)) = body
                    .strip_prefix("datapack ")
                    .and_then(|args| args.split_once(' '))
                && matches!(action, "enable" | "disable")
                && !prefix.contains(' ') =>
            {
                let world = self
                    .worlds
                    .map_or(self.world, |worlds| worlds.primary().as_ref());
                let names = world.pack_selection().map_or_else(
                    |_| Vec::new(),
                    |packs| {
                        let ids = if action == "enable" {
                            packs.available
                        } else {
                            packs.enabled
                        };
                        ids.into_iter()
                            .filter(|id| id != "vanilla")
                            .map(|id| format!("{id:?}"))
                            .collect()
                    },
                );
                commands.entity_tag_suggestions(id, input, prefix, &names)
            }
            None if let Some(prefix) = [
                (CommandKind::Function, "function "),
                (CommandKind::Schedule, "schedule function "),
                (CommandKind::Debug, "debug function "),
            ]
            .into_iter()
            .find_map(|(kind, root)| {
                commands
                    .contains(kind)
                    .then(|| body.strip_prefix(root))
                    .flatten()
            }) && !prefix.contains(' ') =>
            {
                let library = self.world.function_library();
                let names = library
                    .functions()
                    .keys()
                    .map(ToString::to_string)
                    .chain(library.tag_names().map(|id| format!("#{id}")))
                    .collect::<Vec<_>>();
                commands.entity_tag_suggestions(id, input, prefix, &names)
            }
            None if commands.contains(CommandKind::Schedule)
                && let Some(prefix) = body.strip_prefix("schedule clear ")
                && !prefix.contains(' ') =>
            {
                let names = self
                    .vanilla
                    .map_or_else(Vec::new, vanilla::Runtime::scheduled_ids);
                commands.entity_tag_suggestions(id, input, prefix, &names)
            }
            None if commands.contains(CommandKind::Advancement)
                && body.starts_with("advancement ") =>
            {
                advancement::catalog(self.worlds).and_then(|tree| {
                    commands.advancement_suggestions(id, input, &self.slot.names(), &tree)
                })
            }
            None if commands.private_message(body) => {
                let mut names = self.slot.names();
                if message::selectors(self)? {
                    names.extend(["@a".to_owned(), "@s".to_owned()]);
                }
                commands.suggestions_with_teams(id, input, self.registry, &[], &names)
            }
            None if commands.contains(CommandKind::Recipe) && body.starts_with("recipe ") => {
                commands.recipe_suggestions(
                    id,
                    input,
                    &self.slot.names(),
                    self.world.active_recipes().names().into_iter(),
                )
            }
            None if commands.contains(CommandKind::Tag)
                && body.starts_with("tag ")
                && body.contains(" remove ") =>
            {
                let mut rest = &body[4..];
                let names = tags::suggest(self, &mut rest);
                commands.entity_tag_suggestions(id, input, rest, &names)
            }
            None if commands.contains(CommandKind::Data) && body.starts_with("data ") => {
                let ids = self
                    .worlds
                    .map(|worlds| worlds.command_storage.names())
                    .unwrap_or_default();
                commands.storage_suggestions(id, input, &ids, &self.slot.names(), self.registry)
            }
            None if (commands.contains(CommandKind::Execute) && body.starts_with("execute "))
                || (commands.contains(CommandKind::Clone) && body.starts_with("clone ")) =>
            {
                commands.execute_suggestions(
                    id,
                    input,
                    self.registry,
                    &self.slot.names(),
                    self.world.login_dimensions(),
                )
            }
            None if commands.canvas_input(body)
                || (commands.contains(CommandKind::SpawnPoint)
                    && body.starts_with("spawnpoint "))
                || (commands.contains(CommandKind::SpreadPlayers)
                    && body.starts_with("spreadplayers "))
                || (commands.contains(CommandKind::Particle) && body.starts_with("particle "))
                || (commands.contains(CommandKind::PlaySound)
                    && body.starts_with("playsound "))
                || (commands.contains(CommandKind::StopSound)
                    && body.starts_with("stopsound "))
                || (commands.contains(CommandKind::TellRaw) && body.starts_with("tellraw "))
                || (commands.contains(CommandKind::Title) && body.starts_with("title "))
                || (commands.contains(CommandKind::Effect) && body.starts_with("effect "))
                || (commands.contains(CommandKind::Clear) && body.starts_with("clear "))
                || (commands.contains(CommandKind::Loot) && body.starts_with("loot "))
                || (commands.contains(CommandKind::Item) && body.starts_with("item "))
                || (commands.contains(CommandKind::Give) && body.starts_with("give "))
                || (commands.contains(CommandKind::Teleport)
                    && (body.starts_with("teleport ") || body.starts_with("tp ")))
                || (commands.contains(CommandKind::Enchant) && body.starts_with("enchant "))
                || (commands.contains(CommandKind::Experience)
                    && (body.starts_with("experience ") || body.starts_with("xp "))) =>
            {
                commands.suggestions_with_teams(id, input, self.registry, &[], &self.slot.names())
            }
            None if commands.contains(CommandKind::BossBar) && body.starts_with("bossbar ") => {
                let ids = self.boss_events.ids();
                commands.suggestions_with_bossbars(
                    id,
                    input,
                    self.registry,
                    &ids,
                    &self.slot.names(),
                )
            }
            None if commands.contains(CommandKind::Trigger) && body.starts_with("trigger ") => {
                commands.suggestions_with_scoreboard(
                    id,
                    input,
                    self.registry,
                    ScoreSuggestions {
                        triggers: &self.time.objectives().triggers(&self.slot.name, true),
                        ..ScoreSuggestions::default()
                    },
                )
            }
            None if commands.contains(CommandKind::Scoreboard)
                && body.starts_with("scoreboard ") =>
            {
                let board = self.time.objectives();
                let players = self.slot.names();
                let enable = ScoreSuggestions::enable_target(body)
                    .map(|holder| {
                        let name = if holder == "@s" {
                            &self.slot.name
                        } else {
                            players
                                .iter()
                                .find(|p| p.eq_ignore_ascii_case(holder))
                                .map_or(holder, String::as_str)
                        };
                        board.triggers(name, false)
                    })
                    .unwrap_or_default();
                commands.suggestions_with_scoreboard(
                    id,
                    input,
                    self.registry,
                    ScoreSuggestions {
                        objectives: &board.names(),
                        players: &players,
                        enable: &enable,
                        ..ScoreSuggestions::default()
                    },
                )
            }
            None if commands.contains(CommandKind::Team) && body.starts_with("team ") => {
                let names: Vec<_> = self
                    .time
                    .teams()
                    .all()
                    .iter()
                    .map(|team| team.name.clone())
                    .collect();
                commands.suggestions_with_teams(
                    id,
                    input,
                    self.registry,
                    &names,
                    &self.slot.names(),
                )
            }
            None if commands.contains(CommandKind::Stopwatch) && body.starts_with("stopwatch ") => {
                let saved = self.time.stopwatch_snapshot();
                commands.suggestions_with_stopwatches(
                    id,
                    input,
                    self.registry,
                    saved.iter().flat_map(|snapshot| snapshot.names()),
                )
            }
            None => commands.suggestions_if_any(id, input, self.registry),
        };
        if let Some(packet) = packet {
            self.conn.send(15, &packet)?;
        }
        Ok(())
    }

    pub(super) fn message(&mut self, text: &str) -> io::Result<()> {
        self.system_message(crate::nbt::Tag::String(text.into()))
    }

    fn success(&mut self, text: &str) -> io::Result<()> {
        self.command_success(crate::nbt::Tag::String(text.into()), Some(text))
    }

    pub(super) fn command_success(
        &mut self,
        component: crate::nbt::Tag,
        text: Option<&str>,
    ) -> io::Result<()> {
        use crate::nbt::{Compound, Tag};

        let rules = self.command_feedback.as_ref()
            .and_then(|(dimension, _)| self.resolve_world(dimension.id()))
            .and_then(|world| world.time.as_ref())
            .unwrap_or(self.level_time)
            .rules();
        if let Some((_, name)) = &self.command_feedback {
            let (broadcast, log) = rules.admin_feedback(false);
            if log {
                let rendered;
                let text = if let Some(text) = text {
                    text
                } else {
                    rendered = crate::chat::ComponentSerialization::from_nbt(&component)
                        .map_or_else(|_| String::new(), |text| text.get_string());
                    &rendered
                };
                crate::util_runtime::eventlog::log_info(&format!("[{name}: {text}]"));
            }
            if broadcast {
                let mut admin = Compound::new();
                admin.insert("translate", Tag::String("chat.type.admin".into()));
                admin.insert("color", Tag::String("gray".into()));
                admin.insert("italic", Tag::Byte(1));
                admin.insert("with", Tag::List(vec![Tag::String(name.as_str().into()), component.clone()]));
                if let Ok(mut packet) = crate::nbt::write_network(&Tag::Compound(admin)) {
                    packet.push(0);
                    self.slot.roster.announce_admin_component(self.slot.id, packet, self.permissions);
                }
            }
        }
        if rules.send_command_feedback {
            self.system_message(component)?;
        }
        Ok(())
    }

    pub(super) fn system_message(&mut self, component: crate::nbt::Tag) -> io::Result<()> {
        let mut payload = crate::nbt::write_network(&component).map_err(io::Error::other)?;
        self.send_system_message(&mut payload)
    }

    fn send_system_message(&mut self, payload: &mut Vec<u8>) -> io::Result<()> {
        if self.slot.chat_visibility() == roster::ChatVisibility::Hidden {
            return Ok(());
        }
        payload.push(0);
        self.conn.send(124, payload)
    }
}

fn function_commands(world: &World, session: &Session<'_>) -> CommandSet {
    for_mounts(
        available(world, Some(world.function_permission_level), false),
        session.worlds,
    )
    .without(CommandKind::Reload)
}

impl Player {
    pub(super) fn change_mode(
        &mut self,
        mode: GameMode,
        session: &mut Session<'_>,
        switcher: bool,
    ) -> io::Result<()> {
        let cause = if switcher {
            GameModeCause::Switcher
        } else {
            GameModeCause::Command
        };
        let reply = self
            .apply_game_mode(mode, session, cause)?
            .unwrap_or_else(|| mailbox::mode::own(mode));
        session.command_reply(reply)
    }

    pub(super) fn apply_game_mode(
        &mut self,
        mode: GameMode,
        session: &mut Session<'_>,
        cause: GameModeCause,
    ) -> io::Result<Option<team::Reply>> {
        if mode == self.abilities.mode {
            return Ok(Some(team::Reply::plain(String::new())));
        }
        let event = session.control(PlayerControl::GameMode {
            from: self.abilities.mode,
            to: mode,
            cause,
        })?;
        if event.cancelled {
            return Ok(Some(team::Reply::plain(event.command.unwrap_or_default())));
        }
        self.commit_game_mode(mode, session)?;
        Ok(None)
    }

    fn commit_game_mode(&mut self, mode: GameMode, session: &mut Session<'_>) -> io::Result<()> {
        let near_ground = self.abilities.flying
            && mode == GameMode::Creative
            && self.near_ground(&session.view, session.registry)?;
        if !self.abilities.change_mode(mode, near_ground) {
            session.publish(self);
            return Ok(());
        }
        if mode == GameMode::Creative {
            self.attack.impulse.clear();
        }
        if mode != GameMode::Spectator {
            self.stop_camera(session, true)?;
        }
        self.mining = None;
        let abilities = self.abilities.packet();
        session.conn.send(65, &abilities)?;
        tracking::mode(session.conn, session.slot.profile_id, mode)?;
        let mut event = vec![3];
        event.extend(f32::from(mode.id()).to_be_bytes());
        session.conn.send(39, &event)?;
        if mode == GameMode::Spectator {
            self.release_shoulders(session)?;
        }
        session.conn.send(65, &abilities)?;
        session.refresh(self)
    }

    pub(super) fn command(&mut self, session: &mut Session<'_>, mut data: &[u8]) -> io::Result<()> {
        let input = crate::protocol::read_string(
            &mut data,
            crate::protocol_game::ServerboundCommandSuggestionPacket::COMMAND_LIMIT,
        )?;
        end(data)?;
        self.execute_command(session, input)
    }

    pub(super) fn execute_command(
        &mut self,
        session: &mut Session<'_>,
        input: &str,
    ) -> io::Result<()> {
        if !session.validate_chat_text(input)? {
            return Ok(());
        }
        let reply = if session.controls.is_some() {
            session.control(PlayerControl::Command(format!("/{input}")))?
        } else {
            ControlReply::default()
        };
        if reply.cancelled {
            return Ok(());
        }
        let input = match reply.command.as_deref() {
            Some(command) => {
                let Some(body) = command.strip_prefix('/') else {
                    return Ok(());
                };
                if body.encode_utf16().count()
                    > crate::protocol_game::ServerboundCommandSuggestionPacket::COMMAND_LIMIT
                    || body.contains(['\n', '\r', '\0'])
                {
                    return Ok(());
                }
                if body != input {
                    session.chat.rewritten();
                }
                body
            }
            None => input,
        };
        self.execute_player_input(session, input, None)
    }

    pub(super) fn execute_sign_command(
        &mut self,
        session: &mut Session<'_>,
        input: &str,
        pos: [i32; 3],
    ) -> io::Result<()> {
        self.execute_player_input(session, input, Some(pos))
    }

    fn execute_player_input(
        &mut self,
        session: &mut Session<'_>,
        input: &str,
        sign: Option<[i32; 3]>,
    ) -> io::Result<()> {
        let commands = if sign.is_some() {
            session.permitted(Some(2), true)?
        } else {
            session.input_commands(true)?
        };
        let trimmed = input.strip_prefix('/').unwrap_or(input).trim();
        let trimmed = trimmed.to_ascii_lowercase();
        let operator = session.slot.operator_level().is_none_or(|level| level >= 2);
        if operator && is_plugins_label(&trimmed) {
            let lines = session
                .plugin(PluginCommand::Execute("plugins".into()))?
                .unwrap_or_else(|| vec!["Rust plugins (0):".into()]);
            for text in lines {
                session.message(&text)?;
            }
            return Ok(());
        }
        if operator && trimmed == "tps" {
            let text = tps_line(session.world.live.tick_rate());
            return session.message(&text);
        }
        if session.plugin_commands.is_some() {
            let body = input.strip_prefix('/').unwrap_or(input);
            let label = body
                .split(' ')
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            if commands.plugin_label(&label)
                && let Some(lines) = session.plugin(PluginCommand::Execute(body.to_owned()))?
            {
                for text in lines {
                    session.message(&text)?;
                }
                return Ok(());
            }
        }
        // Preprocessing and plugin execution are safe on the current owner.
        // Never run a native movement command against an unconfirmed pose.
        if self.waiting {
            return Ok(());
        }
        let mut run = functions::Run::default();
        if let Some(pos) = sign {
            let source = execute::Source::sign(self, session, pos);
            self.execute_native_from(session, input, commands, &mut run, source)
        } else {
            self.execute_native_command(session, input, commands, &mut run)
        }
    }

    pub(super) fn poll_native_commands(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        if self.waiting || self.dead() || session.slot.kick_message().is_some() {
            return Ok(());
        }
        if let Some(queue) = &session.native_commands
            && let Ok(input) = queue.requests.try_recv()
        {
            let commands = session.input_commands(true)?;
            // Bukkit.dispatchCommand is not a second client packet. It must
            // neither fire another preprocess event nor reuse signed arguments.
            self.execute_native_command(session, &input, commands, &mut functions::Run::default())?;
        }
        Ok(())
    }

    pub(super) fn run_datapack_function(
        &mut self,
        session: &mut Session<'_>,
        call: crate::commands::FunctionCall,
        run: &mut functions::Run,
    ) -> io::Result<usize> {
        let _depth = functions::RewardDepth::enter()?;
        let source = execute::Source::player(self, session);
        self.run_datapack_at(session, call, run, &source)
    }

    fn run_datapack_at(
        &mut self,
        session: &mut Session<'_>,
        call: crate::commands::FunctionCall,
        run: &mut functions::Run,
        source: &execute::Source,
    ) -> io::Result<usize> {
        let world = source
            .world(session)
            .ok_or_else(|| io::Error::other("Command dimension is not mounted"))?;
        let _scope = run.scope(world.time.as_ref().unwrap_or(session.level_time).rules());
        run.with_frames(|run| {
            let lines =
                functions::instantiate(&world.function_library(), call, session.worlds, run)?;
            let mut queue = functions::Queue::new();
            queue.function(
                lines,
                (source.clone(), function_commands(world, session)),
                run,
            );
            self.drain_native(session, run, &mut queue, false)
        })
    }

    fn execute_native_command(
        &mut self,
        session: &mut Session<'_>,
        input: &str,
        commands: CommandSet,
        run: &mut functions::Run,
    ) -> io::Result<()> {
        let source = execute::Source::player(self, session);
        self.execute_native_from(session, input, commands, run, source)
    }

    fn execute_native_from(
        &mut self,
        session: &mut Session<'_>,
        input: &str,
        commands: CommandSet,
        run: &mut functions::Run,
        source: execute::Source,
    ) -> io::Result<()> {
        let _scope = run.scope(session.level_time.rules());
        let mut queue = functions::Queue::new();
        queue.command(input.into(), (source, commands));
        match run.with_frames(|run| self.drain_native(session, run, &mut queue, true)) {
            Ok(_) => Ok(()),
            Err(error)
                if error
                    .get_ref()
                    .is_some_and(|cause| cause.is::<functions::CommandLimit>()) =>
            {
                session.command_reply(team::failure(error.to_string()))
            }
            Err(error) => Err(error),
        }
    }

    fn drain_native(
        &mut self,
        session: &mut Session<'_>,
        run: &mut functions::Run,
        queue: &mut functions::Queue<(execute::Source, CommandSet)>,
        feedback: bool,
    ) -> io::Result<usize> {
        let mut count = 0;
        while let Some(work) = queue.next(run)? {
            match work {
                functions::Work::Command(input, (source, commands)) => {
                    self.execute_native_at(session, &input, commands, run, &source, queue)?;
                }
                functions::Work::Store(stores) => {
                    for store in stores {
                        store.write((&*session).into(), run.result);
                    }
                }
                functions::Work::FunctionDone(executed) => {
                    count = executed;
                    if feedback {
                        session.message(&format!("Executed {count} function commands"))?;
                    }
                }
            }
        }
        session.command_result = run.result;
        Ok(count)
    }

    fn execute_native_at(
        &mut self,
        session: &mut Session<'_>,
        input: &str,
        commands: CommandSet,
        run: &mut functions::Run,
        source: &execute::Source,
        queue: &mut functions::Queue<(execute::Source, CommandSet)>,
    ) -> io::Result<()> {
        session.command_result = Some(1);
        let coordinates = source.coordinates(session);
        let command = match commands.parse_for_dispatch(input, coordinates, session.registry) {
            Ok(command) => command,
            Err(error) => {
                session.command_result = None;
                run.result = None;
                queue.store_result(source.clone().take_stores());
                if let DispatchError::GiveLimit { target, .. } = error
                    && target.starts_with('@')
                    && !run.is_nested()
                    && !source.sign
                    && !message::selectors(session)?
                {
                    return session.command_reply(team::argument_error(
                        "argument.entity.selector.not_allowed",
                        vec![],
                        "Selector not allowed".into(),
                    ));
                }
                if let Some(reply) = give_limit_error(error, session.registry, |target| {
                    !source.select(session, target, true).is_empty()
                }) {
                    return session.command_reply(reply);
                }
                return session.message(&error.plain().to_string());
            }
        };
        if (command.uses_selector(input) || command.has_context_selector())
            && !run.is_nested()
            && !source.sign
            && !message::selectors(session)?
        {
            run.result = None;
            return session.command_reply(team::argument_error(
                "argument.entity.selector.not_allowed",
                Vec::new(),
                "Selector not allowed".into(),
            ));
        }
        let deferred = matches!(
            command,
            Command::Return(_)
                | Command::Function(_)
                | Command::Execute(crate::commands::execute::Execute {
                    run: crate::commands::execute::Run::Command { .. },
                    ..
                })
        );
        let mut source = source.clone();
        if !matches!(command, Command::Execute(_)) {
            queue.store_result(source.take_stores());
        } else {
            run.result = None;
        }
        let feedback = (!source.sign && !run.is_nested() && command.broadcasts_admin_success())
            .then(|| {
                (
                    source.level,
                    source.label().unwrap_or_else(|| session.slot.name.clone()),
                )
            });
        let previous = std::mem::replace(&mut session.command_feedback, feedback);
        let pending = session.command_replies.len();
        let result = self.dispatch_native_command(session, command, commands, run, &source, queue);
        for reply in session.command_replies.iter_mut().skip(pending) {
            reply.admin_feedback = session.command_feedback.clone();
        }
        session.command_feedback = previous;
        if result.is_err() {
            run.result = None;
        } else if !deferred {
            run.result = session.command_result;
        }
        result
    }

    fn dispatch_native_command(
        &mut self,
        session: &mut Session<'_>,
        command: Command,
        commands: CommandSet,
        run: &mut functions::Run,
        source: &execute::Source,
        queue: &mut functions::Queue<(execute::Source, CommandSet)>,
    ) -> io::Result<()> {
        let Some(world) = source.world(session) else {
            return session.command_reply(team::failure("Command dimension is not mounted"));
        };
        let command =
            match execute::bind_actor(command, source, (&*session).into(), Some(session.slot.id)) {
                Ok(command) => command,
                Err(reply) => return session.command_reply(reply),
            };
        if !matches!(
            command,
            Command::Return(_) | Command::Function(_) | Command::Execute(_)
        ) {
            run.cost()?;
        }
        match command {
            Command::Return(action) => {
                queue.returning(action, (source.clone(), commands), run);
                Ok(())
            }
            command @ (Command::Stop
            | Command::Schedule(_)
            | Command::Dialog(_)
            | Command::FetchProfile(_)
            | Command::Debug(_)
            | Command::Perf(_)
            | Command::Test(_)) => self.vanilla_command(session, command, source, run),
            Command::Version => {
                for reply in server::version() {
                    session.system_message(reply.component)?;
                }
                Ok(())
            }
            action @ (Command::AutoSave(_) | Command::IdleTimeout(_)) => {
                let reply =
                    server::execute(session.world, session.time, &session.slot.roster, action);
                session.command_reply(reply)
            }
            Command::SaveAll { flush } => server::save_all(session, flush),
            Command::Admin(request) => admin::player(session, source, *request),
            Command::DataPack(request) => {
                let world = session
                    .worlds
                    .map_or(session.world, |worlds| worlds.primary().as_ref());
                session.command_reply(datapack::run(world, request))
            }
            Command::Reload => {
                let world = session
                    .worlds
                    .map_or(session.world, |worlds| worlds.primary().as_ref());
                session.command_reply(datapack::reload(world))
            }
            Command::Function(call) => {
                match functions::instantiate(&world.function_library(), call, session.worlds, run) {
                    Ok(lines) => queue.function(
                        lines,
                        (source.clone(), function_commands(world, session)),
                        run,
                    ),
                    Err(error) => {
                        run.result = None;
                        return session.command_reply(team::failure(error.to_string()));
                    }
                }
                Ok(())
            }
            Command::Data(request) => data::player(self, session, source, *request),
            Command::Loot(request) => item::loot::player(self, session, source, *request),
            Command::Item(request) => item::player(self, session, *request),
            Command::Attribute(request) => attribute::player(self, session, source, *request),
            Command::Clone(request) => fill::clone_player(source.level, *request, session),
            Command::Fill(request) => fill::player(source.level, request, session),
            Command::Place(request) => fill::player_place(source.level, request, session),
            Command::FillBiome(request) => fill::player_biome(source.level, request, session),
            Command::ForceLoad(request) => {
                forceload::player(source.level, source.pos, request, session)
            }
            Command::Execute(command) => {
                use crate::commands::execute::Run;
                match command.run {
                    run_command @ (Run::Command { .. } | Run::Test) => {
                        let input = match run_command {
                            Run::Command { input, .. } => Some(input),
                            _ => None,
                        };
                        match execute::redirect(
                            (&*session).into(),
                            source,
                            &command.contexts,
                            input,
                            run,
                            queue,
                            |source| (source, commands),
                        ) {
                            Ok(None) => Ok(()),
                            Ok(Some(reply)) => session.command_reply(reply),
                            Err(reply) => {
                                run.result = None;
                                session.command_reply(reply)
                            }
                        }
                    }
                    Run::Teleport {
                        target,
                        destination,
                    } => {
                        run.cost()?;
                        execute::teleport(
                            self,
                            session,
                            source,
                            execute::legacy_teleport(target, destination),
                        )
                    }
                    legacy => {
                        run.cost()?;
                        match execute::resolve(
                            world,
                            &session.slot.roster,
                            source.name().map(|name| {
                                (
                                    name,
                                    PlayerLocation {
                                        pos: source.pos,
                                        rotation: source.rotation,
                                    },
                                )
                            }),
                            crate::commands::execute::Execute {
                                run: legacy,
                                ..command
                            },
                        ) {
                            Ok(execute::Resolved::Teleport(target, action)) => {
                                self.target_command(session, &target, action)
                            }
                            Ok(execute::Resolved::Clone(level, request)) => {
                                fill::clone_player(level, *request, session)
                            }
                            Ok(execute::Resolved::Fill(level, request)) => {
                                fill::player(level, request, session)
                            }
                            Ok(execute::Resolved::FillBiome(level, request)) => {
                                fill::player_biome(level, request, session)
                            }
                            Ok(execute::Resolved::Place(level, request)) => {
                                fill::player_place(level, request, session)
                            }
                            Ok(execute::Resolved::ForceLoad(level, origin, request)) => {
                                forceload::player(level, origin, request, session)
                            }
                            Ok(execute::Resolved::Spawn(level, change)) => {
                                let Some(world) = session.resolve_world(level.id()) else {
                                    return session.command_reply(team::failure(
                                        "Spawn dimension is not mounted",
                                    ));
                                };
                                change.apply(self, world, session)
                            }
                            Err(reply) => session.command_reply(reply),
                        }
                    }
                }
            }
            Command::TeleportTargets(request) => execute::teleport(self, session, source, request),
            Command::TeleportTo {
                target,
                destination,
            } => execute::teleport(
                self,
                session,
                source,
                crate::commands::execute::Teleport {
                    target,
                    destination: crate::commands::execute::TeleportDestination::Entity(destination),
                },
            ),
            Command::Teleport(_) | Command::Spawn
                if source.level != session.world.dimension()
                    || source.id() != Some(session.slot.id) =>
            {
                let pos = match command {
                    Command::Teleport(pos) => pos,
                    _ => world.spawn().pos,
                };
                execute::teleport(
                    self,
                    session,
                    source,
                    crate::commands::execute::Teleport {
                        target: None,
                        destination: crate::commands::execute::TeleportDestination::Position(
                            crate::commands::execute::Position::World {
                                values: pos,
                                relative: [false; 3],
                            },
                            None,
                            None,
                        ),
                    },
                )
            }
            Command::Teleport(_) | Command::Spawn => {
                let target = match command {
                    Command::Teleport(pos) => pos,
                    _ => world.spawn().pos,
                };
                if !allowed(target) {
                    return session
                        .command_reply(team::failure("Destination outside world bounds"));
                }
                self.controlled_teleport(
                    session,
                    PlayerLocation {
                        pos: target,
                        rotation: self.pose.rotation,
                    },
                    TeleportCause::Command,
                )?;
                Ok(())
            }
            Command::Difficulty(requested) => {
                let level_time = world.time.as_ref().unwrap_or(session.level_time);
                let reply = level_time.difficulty_command(world, source.id(), requested)?;
                if reply.changed() && std::ptr::eq(world, session.world) {
                    session.level_time.poll_difficulty(&mut session.cursor);
                    session.send_difficulty_changes()?;
                }
                if reply.failed() {
                    session.system_message(reply.component())
                } else {
                    session.command_success(reply.component(), None)
                }
            }
            Command::Clear {
                target,
                item,
                max_count,
            } => self.selected_command(
                session,
                source,
                &target,
                mailbox::Action::Clear(item, max_count),
            ),
            Command::Effect { target, action } => self.selected_command(
                session,
                source,
                &target,
                mailbox::Action::Effect(action, source.id()),
            ),
            Command::Enchant {
                target,
                enchantment,
                level,
            } => self.selected_command(
                session,
                source,
                &target,
                mailbox::Action::Enchant(enchantment, level),
            ),
            Command::Experience {
                target,
                action,
                unit,
            } => self.selected_command(
                session,
                source,
                &target,
                mailbox::Action::Experience(action, unit),
            ),
            Command::SetWorldSpawn { pos, rotation } => {
                spawnpoint::Change::World(pos, rotation.resolve(source.rotation))
                    .apply(self, world, session)
            }
            Command::SpawnPoint {
                target,
                pos,
                rotation,
            } => spawnpoint::Change::Personal(
                Some(source.select(session, target.as_deref().unwrap_or("@s"), true)),
                pos,
                rotation.resolve(source.rotation),
            )
            .apply(self, world, session),
            Command::CanvasHelp => canvas::help::show(session, commands),
            Command::CanvasReload => canvas::reload(session),
            Command::Canvas(request) => {
                let reply = canvas::run(
                    session.worlds,
                    world,
                    session.time,
                    &session.slot.roster.limits,
                    Some(source.pos),
                    request,
                );
                session.command_reply(reply)
            }
            Command::RegionBar {
                bar,
                target,
                placement,
            } => self.target_command(
                session,
                target.as_deref().unwrap_or("@s"),
                mailbox::Action::RegionBar(bar, placement),
            ),
            Command::Advancement {
                target,
                grant,
                scope,
            } => self.advancement_command(session, source, &target, grant, scope),
            Command::Sound { target, action } => {
                let request = sounds::request(action, source.level);
                self.selected_command(session, source, target.as_deref().unwrap_or("@s"), request)
            }
            Command::Message { target, message } => {
                message::player(session, source, &target, &message)
            }
            Command::TellRaw { target, message } => {
                let sender = source.name().map(str::to_owned);
                self.selected_command(
                    session,
                    source,
                    &target,
                    mailbox::Action::TellRaw(std::sync::Arc::new(message), sender),
                )
            }
            Command::Title { target, action } => {
                let sender = source.name().map(str::to_owned);
                self.selected_command(
                    session,
                    source,
                    &target,
                    mailbox::Action::Title(std::sync::Arc::new(action), sender),
                )
            }
            Command::Raid(action) => raid::player(self, session, action),
            Command::Recipe {
                target,
                give,
                recipe,
            } => match recipe::action(session.world, give, recipe) {
                Ok(action) => self.selected_command(session, source, &target, action),
                Err(error) => session.command_reply(error),
            },
            Command::BossBar(action) => session.bossbar(action, source),
            Command::Team(action) => session.team(action),
            Command::Scoreboard(action) => session.scoreboard(action, run.is_nested()),
            Command::Trigger { objective, action } => session.trigger(source, objective, action),
            Command::Stopwatch(action) => {
                let reply = session.time.stopwatch(session.world, action)?;
                if reply.failed() || session.level_time.rules().send_command_feedback {
                    session.system_message(reply.component())?;
                }
                Ok(())
            }
            Command::Summon { entity, pos } => {
                use crate::nbt::{Compound, Tag};
                let pos = entity.position(pos, source.rotation);
                if !allowed(pos) {
                    return session
                        .command_reply(team::failure("Summon position outside world bounds"));
                }
                let block = pos.map(|c| c.floor() as i32);
                let key = crate::region::ChunkPos::new(block[0] >> 4, block[2] >> 4);
                let remote;
                let view =
                    if std::ptr::eq(world, session.world) && session.view.chunk(key).is_some() {
                        &session.view
                    } else {
                        if !world.access().is_chunk_loaded(key.x, key.z) {
                            return session
                                .command_reply(team::failure("Summon position is not loaded"));
                        }
                        remote = world.watch(key)?.0;
                        &remote
                    };
                if let Err(error) = world.summon_command(view, &entity, pos) {
                    return session.message(&error.to_string());
                }
                let mut feedback = Compound::new();
                feedback.insert("translate", Tag::String("commands.summon.success".into()));
                feedback.insert("with", Tag::List(vec![entity.display_name()]));
                session.command_success(Tag::Compound(feedback), None)
            }
            Command::Give {
                target,
                item,
                count,
            } => self.selected_command(
                session,
                source,
                &target,
                mailbox::Action::Give(Box::new(item), count),
            ),
            Command::Particle(request) => {
                let Some(worlds) = session.worlds else {
                    return session.command_reply(mailbox::missing_player());
                };
                let reply = particles::execute(
                    worlds,
                    world,
                    &session.slot.roster,
                    source.id(),
                    source.pos,
                    source.rotation,
                    *request,
                );
                session.command_reply(reply)
            }
            Command::Random(request) => {
                let sender = source.actor.as_ref().map(|actor| {
                    actor.player.as_deref().map_or_else(
                        || {
                            let label = actor.label();
                            session
                                .resolve_world(actor.dimension.id())
                                .and_then(|level| level.selector_mob(actor.actor))
                                .and_then(|mob| {
                                    let name = mob.custom_name?;
                                    Some(team::Arg(
                                        mob.custom_name_component
                                            .filter(|(original, _)| *original == name)
                                            .map_or_else(|| team::string(&name), |(_, tag)| tag),
                                        name,
                                    ))
                                })
                                .unwrap_or(label)
                        },
                        |name| team::member(name, true, session.time.teams().by_member(name)),
                    )
                });
                use crate::commands::random::RandomCommand;
                let service = match &request {
                    RandomCommand::Draw { sequence: None, .. } => world,
                    _ => session.worlds.map_or(world, |worlds| worlds.primary()),
                };
                let reply = random::execute(service, &session.slot.roster, sender, request);
                session.command_reply(reply)
            }
            Command::WorldBorder(request) => {
                let reply = border::execute(
                    world,
                    world.time.as_ref().unwrap_or(session.level_time),
                    world,
                    request,
                );
                session.command_reply(reply)
            }
            Command::EntityTag(request) => {
                let Some(worlds) = session.worlds else {
                    return session.command_reply(mailbox::missing_entity());
                };
                let reply = tags::run(
                    worlds,
                    world,
                    &session.slot.roster,
                    source.id(),
                    source.pos,
                    *request,
                );
                session.command_reply(reply)
            }
            Command::Harm(request) => mailbox::harm::player(self, session, source, *request),
            Command::View(request) => mailbox::view::player(self, session, source, *request),
            Command::WaypointList => session.command_reply(mailbox::view::list_waypoints(
                world,
                &session.slot.roster,
                source.id(),
            )),
            Command::Say(text) => {
                message::broadcast(session, source, "minecraft:say_command", &text)
            }
            Command::Emote(text) => {
                message::broadcast(session, source, "minecraft:emote_command", &text)
            }
            Command::TeamMessage(text) => message::to_team(session, source, &text),
            Command::List | Command::ListUuids => {
                let reply = admin::list(session, matches!(command, Command::ListUuids));
                session.command_reply(reply)
            }
            Command::Help => {
                let mut usage = commands.usage().join("\n");
                if let Some(lines) = session.plugin(PluginCommand::Help)? {
                    for line in lines {
                        usage.push('\n');
                        usage.push_str(&line);
                    }
                }
                session.success(&usage)
            }
            Command::SpreadPlayers(request) => spread::player(session, source, request),
            Command::LocateBiome { biome, origin } if source.level != session.world.dimension() => {
                let reply = locate::biome::console(world, biome, origin)
                    .map_or_else(|error| team::failure(error.to_string()), team::Reply::plain);
                session.command_reply(reply)
            }
            Command::LocateBiome { biome, origin } => locate::biome::player(session, biome, origin),
            Command::Locate { structure, origin } => {
                session.command_reply(locate::execute(world, &structure, origin))
            }
            Command::LocatePoi { poi, origin } => {
                session.command_reply(locate::poi(world, session.registry, &poi, origin))
            }

            Command::Seed => match world.seed() {
                Some(seed) => session.success(&format!("Seed: [{seed}]")),
                None => session.command_reply(team::failure("This world has no seed")),
            },
            Command::TimeQuery(crate::commands::TimeQuery::GameTime) => {
                let ticks = world
                    .time
                    .as_ref()
                    .unwrap_or(session.level_time)
                    .game_time();
                session.command_result = Some(ticks.rem_euclid(i64::from(i32::MAX)) as i32);
                session.success(&format!("The time is {ticks}"))
            }
            Command::TimeQuery(_) | Command::TimeSet(_) | Command::TimeMarker(_) => {
                let dimension = source.level;
                let Some(clock) = dimension.default_clock() else {
                    let id = dimension.id();
                    let error = team::argument_error(
                        "commands.time.no_default_clock",
                        vec![team::string(id)],
                        format!("There is no default clock in dimension {id}"),
                    );
                    return session.system_message(error.component);
                };
                // Use the sender's dimension to select the clock, even
                // when the global owner stores and ticks that clock.
                let (manager, owner) = match session.cursor.manager.as_ref() {
                    Some(server) => (
                        server,
                        session
                            .resolve_world(OVERWORLD)
                            .ok_or_else(|| invalid("shared clock owner is unavailable"))?,
                    ),
                    None => (world.time.as_ref().unwrap_or(session.level_time), world),
                };
                if let Command::TimeQuery(kind) = command {
                    return match manager.query_clock(clock, kind) {
                        Ok(ticks) => {
                            session.command_result = Some(ticks as i32);
                            session.success(&format!("The time is {ticks}"))
                        }
                        Err(error) => session.command_reply(team::failure(error.to_string())),
                    };
                }
                match manager.set_clock(owner, clock, command) {
                    Ok(ticks) => {
                        session.sync_time()?;
                        session.success(&format!("Set the time to {ticks}"))
                    }
                    Err(error) => session.system_message(time::global_failure(error.to_string())),
                }
            }
            Command::Weather(weather, duration) => {
                let level_time = world.time.as_ref().unwrap_or(session.level_time);
                if let Err(error) = level_time.set_weather(world, weather, duration) {
                    return session.message(&error.to_string());
                }
                if std::ptr::eq(world, session.world) {
                    session.sync_time()?;
                }
                let mut component = crate::nbt::Compound::new();
                component.insert(
                    "translate",
                    crate::nbt::Tag::String(weather.translation_key().into()),
                );
                session.command_success(crate::nbt::Tag::Compound(component), None)
            }
            Command::SetBlock { pos, state } => set_block(
                session,
                world,
                pos,
                state,
                crate::commands::SetBlockMode::Replace,
                None,
            ),
            Command::SetBlockWith {
                pos,
                state,
                mode,
                data,
            } => set_block(session, world, pos, state, mode, data.map(|data| *data)),
            Command::GameRule(rule, value) => {
                session.game_rule_command(rule, value)?;
                if value.is_none() {
                    session.command_result =
                        Some(session.level_time.rules().get(rule).command_result());
                }
                Ok(())
            }
            Command::GameModeTargets(mode, selector) => {
                mailbox::mode::player(self, session, mode, *selector)
            }
            Command::DefaultGameMode(mode) => {
                let reply = mailbox::mode::set_default(
                    session.world,
                    &session.slot.roster,
                    session.time,
                    mode,
                );
                session.command_reply(reply)
            }
            Command::GameMode(mode) => self.change_mode(mode, session, false),
        }
    }
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn give_limit_preserves_display_and_resolves_target_first() -> io::Result<()> {
    use crate::nbt::Tag;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let roster = Roster::default();
    let commands = CommandSet::only(&[CommandKind::Give]);
    for (input, item, cap, label) in [
        ("/give @s stone 6401", "stone", 6400, "[Stone]"),
        ("give alex minecraft:egg[] 1601", "egg", 1600, "[Egg]"),
        (
            "give @s diamond_sword 101",
            "diamond_sword",
            100,
            "[Diamond Sword]",
        ),
        ("give Alex air 101", "air", 100, "[Air]"),
    ] {
        let error = commands
            .parse_for_dispatch(input, [0.; 3], &registry)
            .unwrap_err();
        assert_eq!(
            commands.parse(input, [0.; 3], &registry).unwrap_err(),
            error.plain()
        );
        let reply = give_limit_error(error, &registry, |name| {
            name == "@s" || name.eq_ignore_ascii_case("Alex")
        })
        .unwrap();
        let id = registry
            .id("minecraft:item", &format!("minecraft:{item}"))
            .unwrap();
        let (display, _) = registry.item_display(id).unwrap();
        let message = team::translation(
            "commands.give.failed.toomanyitems",
            vec![Tag::Int(cap), display],
        );
        let Tag::Compound(root) = &reply.component else {
            panic!("missing command error")
        };
        assert_eq!(root.get("color"), Some(&team::string("red")));
        assert_eq!(
            root.get("extra"),
            Some(&Tag::List(vec![Tag::Compound(message)]))
        );
        assert_eq!(
            reply.console().unwrap_err().to_string(),
            format!("Can't give more than {cap} of {label}")
        );
        let missing = give_limit_error(error, &registry, |name| {
            roster.command_target(name).is_some()
        })
        .unwrap();
        assert_eq!(
            missing.console().unwrap_err().to_string(),
            "No player was found"
        );
    }
    for input in [
        "give @s stone 2147483648",
        "give @s stone +6401",
        "give @s unknown 6401",
    ] {
        let error = commands
            .parse_for_dispatch(input, [0.; 3], &registry)
            .unwrap_err();
        assert!(
            give_limit_error(error, &registry, |name| name == "@s"
                || name.eq_ignore_ascii_case("Alex"))
            .is_none()
        );
    }
    Ok(())
}

fn set_block(
    session: &mut Session<'_>,
    world: &World,
    pos: [i32; 3],
    state: crate::chunk::BlockState,
    mode: crate::commands::SetBlockMode,
    data: Option<crate::nbt::Compound>,
) -> io::Result<()> {
    let local = Some((session.world, &session.view));
    match change_block(world, session.registry, local, pos, state, mode, data) {
        Ok(message) => {
            session.flush()?;
            session.success(&message)
        }
        Err(error) => session.command_reply(team::failure(error.to_string())),
    }
}

pub(in crate::play) fn change_block(
    world: &World,
    registry: &RegistrySnapshot,
    local: Option<(&World, &crate::play::world::View)>,
    pos: [i32; 3],
    state: crate::chunk::BlockState,
    mode: crate::commands::SetBlockMode,
    data: Option<crate::nbt::Compound>,
) -> io::Result<String> {
    use crate::commands::{SetBlockMode, data::Selector};
    let Some(metadata) = registry.chunk_metadata(&state) else {
        return Err(io::Error::other("Unknown block state"));
    };
    if !world.dimension().build_range().contains(&pos[1])
        || [pos[0], pos[2]]
            .iter()
            .any(|p| !(-30_000_000..30_000_000).contains(p))
    {
        return Err(io::Error::other("That position is out of this world"));
    }
    let apply_batch = |state,
                       data: Option<crate::nbt::Compound>,
                       mode,
                       destroy: Option<&crate::chunk::BlockState>|
     -> io::Result<bool> {
        let mut request =
            crate::commands::strict_fill(pos, state, registry).map_err(io::Error::other)?;
        request.data = data.map(Box::new);
        request.mode = mode;
        let result = if let Some(old) = destroy {
            world.destroy_and_set_block(request, old)
        } else {
            world.fill(request)
        };
        result
            .map(|count| count != 0)
            .map_err(|error| {
                let reply = fill::feedback(Err(error), false);
                reply.console().unwrap_err()
            })
    };
    if mode == SetBlockMode::Strict {
        if !apply_batch(state, data, crate::commands::FillMode::Strict, None)? {
            return Err(io::Error::other("Could not set the block"));
        }
    } else {
        let key = crate::region::ChunkPos::new(pos[0] >> 4, pos[2] >> 4);
        let remote;
        let view = if let Some((_, view)) =
            local.filter(|(level, view)| std::ptr::eq(world, *level) && view.chunk(key).is_some())
        {
            view
        } else {
            if local.is_some() && !world.access().is_chunk_loaded(key.x, key.z) {
                return Err(io::Error::other("That position is not loaded"));
            }
            remote = world.watch(key)?.0;
            &remote
        };
        let Some(old) = view.block(pos) else {
            return Err(io::Error::other("That position is not loaded"));
        };
        let old_air = registry
            .chunk_metadata(&old)
            .is_some_and(|meta| meta.is_air);
        if mode == SetBlockMode::Keep && !old_air {
            return Err(io::Error::other("Could not set the block"));
        }
        let needs_batch = |state: &crate::chunk::BlockState| {
            registry
                .chunk_metadata(state)
                .is_some_and(|meta| meta.has_block_entity)
                && !world.supports_container(state)
        };
        if needs_batch(&old)
            || needs_batch(&state)
            || (mode != SetBlockMode::Destroy && metadata.has_block_entity && data.is_some())
        {
            let destroy = (mode == SetBlockMode::Destroy && !old_air).then_some(&old);
            let drops = destroy.map(|_| {
                world
                    .roll_block_loot(pos, None, false)
                    .map(|(_, items)| items)
                    .unwrap_or_default()
            });
            let fill_mode = if mode == SetBlockMode::Keep {
                crate::commands::FillMode::Keep
            } else {
                crate::commands::FillMode::Replace
            };
            if !apply_batch(state, data, fill_mode, destroy)? {
                return Err(io::Error::other("Could not set the block"));
            }
            if let Some(drops) = drops {
                world.drop_stacks(
                    view,
                    None,
                    crate::play::world::ground::Source::Block(pos),
                    drops,
                )?;
            }
            let [x, y, z] = pos;
            return Ok(format!("Changed the block at {x}, {y}, {z}"));
        }
        let changed = match mode {
            SetBlockMode::Keep => {
                world.update_debug_stick_block(view, pos, old.clone(), state.clone())
            }
            SetBlockMode::Destroy if !old_air => {
                let air = crate::chunk::BlockState::new("minecraft:air");
                let drops = world
                    .roll_block_loot(pos, None, false)
                    .map(|(_, items)| items)
                    .unwrap_or_default();
                if !world.update_debug_stick_block(view, pos, old.clone(), air.clone())? {
                    Ok(false)
                } else {
                    world.drop_stacks(
                        view,
                        None,
                        crate::play::world::ground::Source::Block(pos),
                        drops,
                    )?;
                    if metadata.is_air {
                        Ok(true)
                    } else {
                        world.update_debug_stick_block(view, pos, air, state.clone())
                    }
                }
            }
            _ => world.set_block(view, pos, state.clone()),
        };
        let changed = changed?;
        let mut data_changed = false;
        if metadata.has_block_entity
            && (changed || old == state)
            && let Some(data) = data
        {
            match world.block_data(pos, move |fields| {
                Ok(Selector::merge_compound(fields, &data))
            }) {
                Ok(changed) => data_changed = changed,
                Err(error) => return Err(io::Error::other(error.to_string())),
            }
        }
        if !changed && !data_changed {
            return Err(io::Error::other("Could not set the block"));
        }
    }
    let [x, y, z] = pos;
    Ok(format!("Changed the block at {x}, {y}, {z}"))
}

#[test]
fn player_selector_dispatch_filters_before_delivery_and_honors_execute_origin() -> io::Result<()> {
    use crate::play::{LocalServer, PlaySettings, Profile, transport::Transport};
    use crate::protocol::Connection;
    use std::sync::Arc;
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let settings = PlaySettings::default();
    let server = LocalServer::with_settings(root.path(), 0, registry.clone(), settings.clone())?;
    {
        let world = &server.world;
        let (view, _) = world.watch(world.spawn().chunk())?;
        let login = |name: &str, id, dx| -> io::Result<_> {
            let slot = server
                .roster
                .reserve(
                    world,
                    &Profile {
                        name: name.into(),
                        id: [id; 16],
                        properties: vec![],
                    },
                )?
                .unwrap();
            let mut pose = world.spawn();
            pose.pos[0] += dx;
            slot.stage(
                pose,
                Default::default(),
                crate::properties::GameMode::Survival,
                Default::default(),
            );
            Ok(slot)
        };
        let sender = login("Sender", 1, 0.)?;
        let far = login("Far", 2, 4.)?;
        let near = login("Near", 3, 1.)?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while server.roster.snapshots().len() < 3 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(server.roster.snapshots().len(), 3);
        let mut conn = Connection::new(Transport::Memory(io::Cursor::default()));
        let mut session = Session::new(
            &mut conn,
            &registry,
            world,
            &sender,
            &server.time,
            &settings,
            view,
        );
        session.worlds = Some(&server.worlds);
        let mut player = Player {
            pose: world.spawn(),
            ..Default::default()
        };
        let mut run = |input| {
            player.execute_native_command(
                &mut session,
                input,
                CommandSet::all(),
                &mut functions::Run::default(),
            )
        };
        run("execute positioned ~4 ~ ~ run xp add @p 1 levels")?;
        assert!(matches!(
            far.command_requests.try_recv(),
            Ok(mailbox::Request::Target(mailbox::Action::Experience(..), _))
        ));
        assert!(near.command_requests.try_recv().is_err());
        run("clear @a[name=!Sender]")?;
        for slot in [&far, &near] {
            assert!(matches!(
                slot.command_requests.try_recv(),
                Ok(mailbox::Request::Target(mailbox::Action::Clear(..), _))
            ));
        }
        server.world_command("msg @a[name=Near] private")?;
        assert!(matches!(
            near.command_requests.try_recv(),
            Ok(mailbox::Request::Whisper(_))
        ));
        assert!(far.command_requests.try_recv().is_err());
        server.world_command("spawnpoint @a[name=Far] 1 65 2")?;
        let mut point = None;
        near.receive_spawnpoint(&mut point, false);
        assert!(point.is_none());
        far.receive_spawnpoint(&mut point, false);
        assert_eq!(point.unwrap().pos, [1, 65, 2]);
    }
    server.shutdown()
}

#[cfg(test)]
fn with_command_players(
    prepare: impl FnOnce(&std::path::Path) -> io::Result<()>,
    test: impl FnOnce(
        &crate::play::LocalServer,
        &mut Player,
        &mut Session<'_>,
        &mut Player,
        &mut Session<'_>,
    ) -> io::Result<()>,
) -> io::Result<()> {
    use crate::play::{LocalServer, PlaySettings, Profile, transport::Transport};
    use crate::protocol::Connection;
    use std::sync::Arc;

    let root = tempfile::tempdir()?;
    prepare(root.path())?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let settings = PlaySettings::default();
    let server = LocalServer::with_settings(root.path(), 0, registry.clone(), settings.clone())?;
    {
        let world = &server.world;
        let login = |name: &str, id: u8, offset: f64| -> io::Result<_> {
            let profile = Profile {
                name: name.into(),
                id: [id; 16],
                properties: Vec::new(),
            };
            let slot = server.roster.reserve(world, &profile)?.unwrap();
            let mut player = Player {
                pose: world.spawn(),
                ..Default::default()
            };
            player.pose.pos[0] += offset;

            let mut equipment = crate::play::roster::Equipment::default();
            if id == 2 {
                let mut pick = crate::player_data::Item::new("diamond_pickaxe", 1)?;
                pick.set_enchantment("silk_touch", 1, &registry)?;
                equipment[0] = Some(pick.clone());
                player.inventory[player.selected] = Some(pick);
            }
            slot.stage(
                player.pose,
                equipment,
                GameMode::Survival,
                Default::default(),
            );
            Ok((slot, player))
        };
        let (sender, mut player) = login("Sender", 1, 0.)?;
        let (alex, mut remote) = login("Alex", 2, 4.)?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while server.roster.snapshots().len() < 2 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(server.roster.snapshots().len(), 2);

        let mut connection = Connection::new(Transport::Memory(io::Cursor::default()));
        let mut remote_connection = Connection::new(Transport::Memory(io::Cursor::default()));
        let (view, _) = world.watch(player.pose.chunk())?;
        let (remote_view, _) = world.watch(remote.pose.chunk())?;
        let mut session = Session::new(
            &mut connection,
            &registry,
            world,
            &sender,
            &server.time,
            &settings,
            view,
        );
        let mut remote_session = Session::new(
            &mut remote_connection,
            &registry,
            world,
            &alex,
            &server.time,
            &settings,
            remote_view,
        );
        let runtime = vanilla::Runtime::default();
        session.vanilla = Some(&runtime);
        session.worlds = Some(&server.worlds);
        remote_session.worlds = Some(&server.worlds);

        test(
            &server,
            &mut player,
            &mut session,
            &mut remote,
            &mut remote_session,
        )?;
    }
    server.shutdown()
}

#[cfg(test)]
fn dispatch_test_command(
    player: &mut Player,
    session: &mut Session<'_>,
    input: &str,
) -> io::Result<()> {
    player.execute_native_command(
        session,
        input,
        CommandSet::all(),
        &mut functions::Run::default(),
    )
}

#[test]
fn execute_as_routes_trigger_transfer_dialog_and_data_source_to_executor() -> io::Result<()> {
    with_command_players(
        |_| Ok(()),
        |server, player, session, alex, alex_session| {
            server.world_command("scoreboard objectives add relay trigger")?;
            server.world_command("scoreboard players enable Sender relay")?;
            server.world_command("scoreboard players enable Alex relay")?;
            dispatch_test_command(player, session, "execute as Alex run trigger relay set 7")?;
            let board = server.time.objectives();
            assert_eq!(board.score("Alex", "relay"), Some(7));
            assert_eq!(board.score("Sender", "relay"), Some(0));
            assert!(board.primed("Sender", "relay"));

            dispatch_test_command(player, session, "execute as Alex run transfer example.org")?;
            assert!(matches!(
                alex_session.slot.command_requests.try_recv(),
                Ok(mailbox::Request::TransferServer(_))
            ));
            assert!(session.slot.command_requests.try_recv().is_err());

            dispatch_test_command(player, session, "execute as Alex run dialog clear @s")?;
            assert!(
                matches!(alex_session.slot.command_requests.try_recv(), Ok(mailbox::Request::Dialog(id, 142, _)) if id == alex_session.slot.profile_id)
            );

            dispatch_test_command(
                player,
                session,
                "execute as Alex run data modify storage demo:actor item set from entity @s SelectedItem.id",
            )?;
            alex.poll_commands(alex_session)?;
            player.poll_commands(session)?;
            assert_eq!(
                server.worlds.data_source("demo:actor")?.get("item"),
                Some(&crate::nbt::Tag::String("minecraft:diamond_pickaxe".into()))
            );
            Ok(())
        },
    )
}

#[test]
fn execute_entity_operations_use_transformed_origin_rotation_and_hands() -> io::Result<()> {
    with_command_players(
        |root| {
            crate::datapack::tests::write_pack(
                root,
                "demo",
                None,
                &[(
                    "demo/loot_table/held.json",
                    r#"{
                "type":"minecraft:fishing",
                "pools":[{"rolls":1,"entries":[{"type":"minecraft:item","name":"minecraft:glass"}],
                "conditions":[{"condition":"minecraft:match_tool","predicate":{"items":"minecraft:diamond_pickaxe"}}]}]
            }"#,
                )],
            )
        },
        |_server, player, session, alex, alex_session| {
            dispatch_test_command(
                player,
                session,
                "execute positioned ~4 ~ ~ run attribute @n minecraft:scale base set 2",
            )?;
            alex.poll_commands(alex_session)?;
            player.poll_commands(session)?;
            assert_eq!(alex.attributes.base(crate::attributes::Key::Scale, 1.), 2.);
            assert_eq!(
                player.attributes.base(crate::attributes::Key::Scale, 1.),
                1.
            );

            dispatch_test_command(
                player,
                session,
                "execute as Alex rotated 90 0 run rotate @s ~10 ~",
            )?;
            alex.poll_commands(alex_session)?;
            player.poll_commands(session)?;
            assert_eq!(alex.pose.rotation, [100., 0.]);

            dispatch_test_command(
                player,
                session,
                "execute as Alex run loot give @s fish demo:held ~ ~ ~ mainhand",
            )?;
            alex.poll_commands(alex_session)?;
            player.poll_commands(session)?;
            assert!(
                alex.inventory
                    .iter()
                    .flatten()
                    .any(|item| item.id == "minecraft:glass")
            );
            assert!(
                !player
                    .inventory
                    .iter()
                    .flatten()
                    .any(|item| item.id == "minecraft:glass")
            );
            Ok(())
        },
    )
}

#[test]
fn admin_feedback_routes_success_and_gates_log_independently() -> io::Result<()> {
    with_command_players(
        |_| Ok(()),
        |server, player, session, alex, alex_session| {
            use crate::gamerules::{Rule, Value};

            static PERMISSIONS: std::sync::OnceLock<crate::play::PlayerPermissions> =
                std::sync::OnceLock::new();
            session.permissions = Some(PERMISSIONS.get_or_init(|| {
                std::sync::Arc::new(|_, node| Some(node == "minecraft.admin.command_feedback"))
            }));
            let rules = || session.level_time.rules();
            assert_eq!(rules().admin_feedback(false), (true, true));
            server.world_command("gamerule log_admin_commands false")?;
            assert_eq!(rules().admin_feedback(false), (true, false));
            server.world_command("gamerule command_block_output false")?;
            assert_eq!(rules().admin_feedback(true), (false, false));
            assert_eq!(rules().admin_feedback(false), (true, false));

            dispatch_test_command(player, session, "gamerule pvp false")?;
            let recipient = alex_session.slot;
            let received = &recipient.announcements;
            let packet = received.recv_timeout(std::time::Duration::from_secs(5)).map_err(io::Error::other)?;
            assert_eq!(packet.last(), Some(&0));
            let crate::nbt::Tag::Compound(message) =
                crate::nbt::read_network(&packet[..packet.len() - 1], Default::default())
                    .map_err(io::Error::other)?
            else {
                panic!("missing admin component");
            };
            assert_eq!(message.get("translate"), Some(&team::string("chat.type.admin")));
            assert!(session.slot.announcements.try_recv().is_err());
            assert!(alex_session.slot.command_requests.try_recv().is_err());

            dispatch_test_command(player, session, "gamerule pvp")?;
            dispatch_test_command(player, session, "gamerule pvp false")?;
            assert!(received.recv_timeout(std::time::Duration::from_millis(150)).is_err());

            server.world_command("gamerule send_command_feedback false")?;
            server.world_command("gamerule log_admin_commands true")?;
            assert_eq!(session.level_time.rules().admin_feedback(false), (false, true));
            dispatch_test_command(player, session, "gamerule pvp true")?;
            assert_eq!(session.level_time.rules().get(Rule::Pvp), Value::Bool(true));
            assert!(received.recv_timeout(std::time::Duration::from_millis(150)).is_err());

            server.world_command("gamerule send_command_feedback true")?;
            dispatch_test_command(player, session, "xp add Alex 1 levels")?;
            alex.poll_commands(alex_session)?;
            player.poll_commands(session)?;
            received.recv_timeout(std::time::Duration::from_secs(5)).map_err(io::Error::other)?;
            Ok(())
        },
    )
}

#[test]
fn live_commands_share_level_rules_across_execute_and_function_calls() -> io::Result<()> {
    with_command_players(
        |root| {
            crate::datapack::tests::write_pack(
                root,
                "demo",
                None,
                &[
                    (
                        "demo/function/chain.mcfunction",
                        "execute as @a run function demo:leaf\n",
                    ),
                    (
                        "demo/function/leaf.mcfunction",
                        "scoreboard players add @s visits 1\n",
                    ),
                    (
                        "demo/function/recur.mcfunction",
                        "scoreboard players add #recursion visits 1\nfunction demo:recur\n",
                    ),
                ],
            )
        },
        |server, player, session, _, _| {
            server.world_command("scoreboard objectives add visits dummy")?;
            server.world_command("gamerule max_command_forks 3")?;
            server.world_command("gamerule max_command_sequence_length 4")?;
            dispatch_test_command(player, session, "function demo:chain")?;
            let visits = || {
                let board = server.time.objectives();
                board.score("Alex", "visits").unwrap_or(0)
                    + board.score("Sender", "visits").unwrap_or(0)
            };
            assert_eq!(visits(), 1);

            server.world_command("gamerule max_command_forks 2")?;
            server.world_command("gamerule max_command_sequence_length 100")?;
            dispatch_test_command(player, session, "function demo:chain")?;
            assert_eq!(visits(), 1);
            dispatch_test_command(player, session, "function demo:recur")?;
            assert_eq!(
                server.time.objectives().score("#recursion", "visits"),
                Some(50)
            );
            assert!(
                server
                    .world_command("execute positioned ~ ~ ~ run function demo:recur")
                    .unwrap_err()
                    .to_string()
                    .contains("execution limit")
            );
            assert_eq!(
                server.time.objectives().score("#recursion", "visits"),
                Some(99)
            );

            server.world_command("gamerule max_command_forks 0")?;
            dispatch_test_command(
                player,
                session,
                "execute as @s run scoreboard players add Sender visits 1",
            )?;
            assert_eq!(visits(), 1);
            server.world_command("gamerule max_command_sequence_length 0")?;
            dispatch_test_command(player, session, "scoreboard players add Sender visits 1")?;
            assert_eq!(visits(), 2);
            Ok(())
        },
    )
}

#[test]
fn console_execute_as_delivers_give_to_the_selected_player() -> io::Result<()> {
    with_command_players(
        |_| Ok(()),
        |server, _, _, alex, session| {
            std::thread::scope(|scope| {
                let worlds = &server.worlds;
                let roster = &server.roster;
                let time = &server.time;
                let job = scope.spawn(move || {
                    crate::play::LocalServer::execute_console_command(
                        worlds,
                        roster,
                        time,
                        "execute as Alex run give @s minecraft:stone 2",
                    )
                });
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                while !job.is_finished() && std::time::Instant::now() < deadline {
                    alex.poll_commands(session)?;
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                assert!(job.join().unwrap()?.contains("Alex"));
                assert!(
                    alex.inventory
                        .iter()
                        .flatten()
                        .any(|item| item.id == "minecraft:stone" && item.count == 2)
                );
                Ok(())
            })
        },
    )
}

#[test]
fn trusted_sign_source_resolves_from_the_sign_and_keeps_the_clicking_player() -> io::Result<()> {
    with_command_players(
        |_| Ok(()),
        |_server, player, session, remote, _| {
            player.waiting = false;
            let sign = remote.pose.pos.map(|v| v.floor() as i32);
            let source = execute::Source::sign(player, session, sign);
            assert_eq!(source.pos, sign.map(|value| f64::from(value) + 0.5));
            assert_eq!(source.rotation, [0.; 2]);
            assert_eq!(source.actor.unwrap().actor.id, session.slot.id);
            player.execute_sign_command(session, "give @s diamond", sign)?;
            assert!(
                player
                    .inventory
                    .iter()
                    .flatten()
                    .any(|item| item.id == "minecraft:diamond")
            );
            assert!(
                !remote
                    .inventory
                    .iter()
                    .flatten()
                    .any(|item| item.id == "minecraft:diamond")
            );
            Ok(())
        },
    )
}

#[test]
fn execute_in_uses_target_level_services_and_execute_as_attributes_random_roll() -> io::Result<()> {
    use crate::level::MountedJava;
    use crate::play::dimensions::{Mounted, Worlds};
    use crate::properties::Difficulty;
    use std::sync::Arc;

    let root = tempfile::tempdir()?;
    let java = tempfile::tempdir()?;
    crate::play::world::tests::java_world(java.path());
    let directory = java.path().join("DIM-1");
    let region = directory.join("region");
    std::fs::create_dir_all(&region)?;
    let key = ChunkPos::new(0, 0);
    let chunk = crate::chunk::ChunkData::new_flat(
        key,
        0,
        BuiltinDimension::Nether.sections(),
        &[],
        "minecraft:nether_wastes",
    )
    .map_err(io::Error::other)?;
    crate::storage::write_new_chunks(
        &region,
        key.into(),
        &[chunk],
        crate::storage::Compression::Gzip,
        124,
    )?;

    let settings = PlaySettings::default();
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let mut roster = Roster::default();
    roster.configure_limit(
        8,
        Some(root.path()),
        (
            crate::config::DEFAULT_SPAWN_CAPS,
            crate::config::DEFAULT_SPAWN_TICKS,
        ),
    );
    let (mut home, executor) = World::configured(root.path(), &settings)?;
    let time = time::Time::start(root.path(), &registry, &home, None)?;
    home.time = Some(time.clone());
    home.difficulty = Some(Arc::new(crate::difficulty::SavedDifficulty::open_level(
        root.path(),
        BuiltinDimension::Overworld,
        (Difficulty::Normal, false),
        false,
    )?));
    let mut worlds = Worlds::open(
        (home, executor),
        root.path(),
        root.path(),
        &registry,
        &settings,
        &roster,
        None,
    )?;
    let mount = MountedJava::primary(java.path())?
        .dimension(BuiltinDimension::Nether)?
        .unwrap();
    let (mut nether, nether_executor) = World::open_java(mount, &settings)?;
    nether.difficulty = Some(Arc::new(crate::difficulty::SavedDifficulty::open_level(
        &directory,
        BuiltinDimension::Nether,
        (Difficulty::Normal, false),
        false,
    )?));
    let nether_time = time.mount(&directory, &registry, &nether, &settings)?;
    nether.time = Some(nether_time.clone());
    nether.share_random_sequences(worlds.primary());
    Arc::get_mut(&mut worlds).unwrap().levels.push(Mounted {
        world: Arc::new(nether),
        settings: settings.clone(),
        directory,
    });
    let home = worlds.primary();
    let nether = &worlds.get(BuiltinDimension::Nether).unwrap().world;
    let (view, _) = home.watch(home.spawn().chunk())?;
    let (_nether_view, _) = nether.watch(nether.spawn().chunk())?;

    let login = |world: &World, name: &str, id| -> io::Result<_> {
        let slot = roster
            .reserve(
                world,
                &Profile {
                    name: name.into(),
                    id: [id; 16],
                    properties: vec![],
                },
            )?
            .unwrap();
        slot.stage(
            world.spawn(),
            Default::default(),
            GameMode::Survival,
            Default::default(),
        );
        let mut icon = crate::protocol::waypoint::Icon::default();
        icon.revision = 1;
        slot.remember_waypoint(&icon);
        Ok(slot)
    };
    let sender = login(home, "Sender", 1)?;
    let alex = login(home, "Alex", 2)?;
    let nether_player = login(nether, "NetherPlayer", 3)?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while roster.snapshots().len() < 3 && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(roster.snapshots().len(), 3);

    let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, home, &sender, &time, &settings, view);
    session.worlds = Some(&worlds);
    let mut player = Player {
        pose: home.spawn(),
        ..Default::default()
    };
    let home_border = home.border_at(time.game_time()).size;
    dispatch_test_command(
        &mut player,
        &mut session,
        "execute in the_nether run worldborder set 250",
    )?;
    dispatch_test_command(
        &mut player,
        &mut session,
        "execute in the_nether run difficulty hard",
    )?;
    dispatch_test_command(
        &mut player,
        &mut session,
        "execute in the_nether run weather rain 200",
    )?;
    assert_eq!(nether.border_at(nether_time.game_time()).size, 250.);
    assert_eq!(home.border_at(time.game_time()).size, home_border);
    assert_eq!(nether.difficulty(Difficulty::Normal).0, Difficulty::Hard);
    assert_eq!(home.difficulty(Difficulty::Normal).0, Difficulty::Normal);
    assert!(nether_time.access(nether).weather().unwrap().raining);
    assert!(!time.access(home).weather().unwrap().raining);

    dispatch_test_command(&mut player, &mut session, "waypoint list")?;
    assert_eq!(session.command_result, Some(2));
    dispatch_test_command(
        &mut player,
        &mut session,
        "execute in the_nether run waypoint list",
    )?;
    assert_eq!(session.command_result, Some(1));

    dispatch_test_command(
        &mut player,
        &mut session,
        "execute in the_nether run random reset demo:shared",
    )?;
    assert!(home.sequence_names().iter().any(|id| id == "demo:shared"));
    while sender.announcements.try_recv().is_ok() {}
    dispatch_test_command(
        &mut player,
        &mut session,
        "execute as Alex in the_nether run random roll 1..5",
    )?;
    let packet = sender
        .announcements
        .recv_timeout(std::time::Duration::from_secs(2))
        .map_err(io::Error::other)?;
    let crate::nbt::Tag::Compound(message) =
        crate::nbt::read_network(&packet[..packet.len() - 1], Default::default())
            .map_err(io::Error::other)?
    else {
        panic!("expected a random roll announcement");
    };
    assert_eq!(
        message.get("translate"),
        Some(&team::string("commands.random.roll"))
    );
    let Some(crate::nbt::Tag::List(args)) = message.get("with") else {
        panic!("missing roll arguments");
    };
    assert_eq!(args[0], team::member("Alex", true, None).0);

    drop(session);
    drop((sender, alex, nether_player));
    worlds.stop_transfers()?;
    for mut executor in worlds.executors() {
        executor.take().unwrap().shutdown().unwrap();
    }
    nether_executor.shutdown().unwrap();
    Ok(())
}
