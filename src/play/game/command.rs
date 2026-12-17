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
    roster: &Roster,
    source: Option<&str>,
) -> Option<team::Reply> {
    let DispatchError::GiveLimit {
        target,
        item,
        maximum,
    } = error
    else {
        return None;
    };
    if !source.is_some_and(|sender| target == "@s" || target.eq_ignore_ascii_case(sender))
        && roster.command_target(target).is_none()
    {
        return Some(mailbox::missing_player());
    }
    let (display, label) = registry.item_display(item)?;
    Some(team::argument_error(
        "commands.give.failed.toomanyitems",
        vec![crate::nbt::Tag::Int(maximum), display],
        format!("Can't give more than {maximum} of {label}"),
    ))
}

/// Optional Bukkit command provider. Arguments exclude the leading slash.
/// The provider receives the current player entity ID on its owner thread.
/// None delegates to native commands, while an empty list is a handled
/// request with no lines to send. Check permissions on every request.
pub type PluginCommands = Arc<dyn Fn(i32, PluginCommand) -> Option<Vec<String>> + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginCommand {
    Roots,
    Help,
    Execute(String),
    Suggest(String),
    Permissions(Vec<&'static str>),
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
        Reload,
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
    if world
        .recipes
        .as_ref()
        .is_none_or(|book| book.displays().is_empty())
        && world
            .furnaces()
            .is_none_or(|tables| tables.displays().is_empty())
    {
        commands = commands.without(Recipe);
    }
    if world.anvils.is_none() {
        commands = commands.without(Enchant);
    }
    if world.seed().is_none() {
        commands = commands.without(Seed);
    }
    if world.copied() {
        commands = commands
            .without(Summon)
            .without(ForceLoad)
            .without(Fill)
            .without(FillBiome)
            .without(Place)
            .without(Clone);
    }
    commands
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

    fn send_tree(&mut self, commands: CommandSet, roots: &[String]) -> io::Result<()> {
        self.conn.send(16, &commands.tree_with_plugins(roots))?;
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
            self.send_tree(commands, &roots)?;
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
        self.send_tree(commands, &roots)?;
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
        if !roots.is_empty() || self.permissions_changed(commands) {
            self.send_tree(commands, &roots)?;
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
                    recipe::names(self.world),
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
        if self.level_time.rules().send_command_feedback {
            self.message(text)?;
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

    fn apply_game_mode(
        &mut self,
        mode: GameMode,
        session: &mut Session<'_>,
        cause: GameModeCause,
    ) -> io::Result<Option<team::Reply>> {
        if mode == self.abilities.mode {
            return Ok(Some(team::Reply::plain(String::new())));
        }
        let near_ground = self.abilities.flying
            && mode == GameMode::Creative
            && self.near_ground(&session.view, session.registry)?;
        let event = session.control(PlayerControl::GameMode {
            from: self.abilities.mode,
            to: mode,
            cause,
        })?;
        if event.cancelled || !self.abilities.change_mode(mode, near_ground) {
            return Ok(Some(team::Reply::plain(event.command.unwrap_or_default())));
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
        session.refresh(self)?;
        Ok(None)
    }

    pub(super) fn command(&mut self, session: &mut Session<'_>, mut data: &[u8]) -> io::Result<()> {
        let input = crate::protocol::read_string(&mut data, 256)?;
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
                if body.encode_utf16().count() > 256 || body.contains(['\n', '\r', '\0']) {
                    return Ok(());
                }
                if body != input {
                    session.chat.rewritten();
                }
                body
            }
            None => input,
        };
        let commands = session.input_commands(true)?;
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
        self.execute_native_command(session, input, commands, &mut functions::Run::default())
    }

    pub(super) fn run_datapack_function(
        &mut self,
        session: &mut Session<'_>,
        call: crate::commands::FunctionCall,
        run: &mut functions::Run,
    ) -> io::Result<usize> {
        let library = session.world.function_library();
        let lines = functions::lines(&library, call, session.worlds, run)?;
        let commands = for_mounts(available(session.world, Some(2), false), session.worlds)
            .without(CommandKind::DataPack)
            .without(CommandKind::Reload);
        run.dispatch(&lines, |line, run| {
            self.execute_native_command(session, line, commands, run)
        })
    }

    fn execute_native_command(
        &mut self,
        session: &mut Session<'_>,
        input: &str,
        commands: CommandSet,
        run: &mut functions::Run,
    ) -> io::Result<()> {
        session.command_result = Some(1);
        let command = match commands.parse_for_dispatch(input, self.pose.pos, session.registry) {
            Ok(command) => command,
            Err(error) => {
                session.command_result = None;
                run.result = None;
                if let Some(reply) = give_limit_error(
                    error,
                    session.registry,
                    &session.slot.roster,
                    Some(&session.slot.name),
                ) {
                    return session.command_reply(reply);
                }
                return session.message(&error.plain().to_string());
            }
        };
        if command.uses_selector(input) && !run.is_nested() && !message::selectors(session)? {
            run.result = None;
            return session.command_reply(team::argument_error(
                "argument.entity.selector.not_allowed",
                Vec::new(),
                "Selector not allowed".into(),
            ));
        }
        let keeps_result = matches!(command, Command::Return(_) | Command::Function(_));
        let result = self.dispatch_native_command(session, command, commands, run);
        if result.is_err() {
            run.result = None;
        } else if !keeps_result {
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
    ) -> io::Result<()> {
        match command {
            command @ (Command::Stop
            | Command::Schedule(_)
            | Command::Return(_)
            | Command::Dialog(_)
            | Command::FetchProfile(_)
            | Command::Debug(_)
            | Command::Perf(_)
            | Command::Test(_)) => self.vanilla_command(session, command, commands, run),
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
            Command::Admin(request) => admin::player(session, self.pose.pos, *request),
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
            Command::Function(call) if run.is_nested() => {
                self.run_datapack_function(session, call, run).map(|_| ())
            }
            Command::Function(call) => match self.run_datapack_function(session, call, run) {
                Ok(count) => session.message(&format!("Executed {count} function commands")),
                Err(error) => {
                    run.result = None;
                    session.message(&error.to_string())
                }
            },
            Command::Data(request) => data::player(self, session, *request),
            Command::Loot(request) => item::loot::player(self, session, *request),
            Command::Item(request) => item::player(self, session, *request),
            Command::Attribute(request) => attribute::player(self, session, *request),
            Command::Clone(request) => {
                fill::clone_player(session.world.dimension(), *request, session)
            }
            Command::Fill(request) => fill::player(session.world.dimension(), request, session),
            Command::Place(request) => {
                fill::player_place(session.world.dimension(), request, session)
            }
            Command::FillBiome(request) => {
                fill::player_biome(session.world.dimension(), request, session)
            }
            Command::ForceLoad(request) => {
                forceload::player(session.world.dimension(), self.pose.pos, request, session)
            }
            Command::Execute(command) => {
                match execute::resolve(
                    session.world,
                    &session.slot.roster,
                    Some((&session.slot.name, self.pose.into())),
                    command,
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
                    Ok(execute::Resolved::Place(level, request)) => {
                        fill::player_place(level, request, session)
                    }
                    Ok(execute::Resolved::FillBiome(level, request)) => {
                        fill::player_biome(level, request, session)
                    }
                    Ok(execute::Resolved::ForceLoad(level, origin, request)) => {
                        forceload::player(level, origin, request, session)
                    }
                    Ok(execute::Resolved::Spawn(level, change)) => {
                        let Some(world) = session.resolve_world(level.id()) else {
                            return session.message("Spawn dimension is not mounted");
                        };
                        change.apply(self, world, session)
                    }
                    Err(reply) => session.command_reply(reply),
                }
            }
            Command::TeleportTo {
                target,
                destination,
            } => {
                let action = if destination == "@s"
                    || destination.eq_ignore_ascii_case(&session.slot.name)
                {
                    mailbox::Action::Teleport(
                        Some(session.slot.name.clone()),
                        session.slot.dimension(),
                        self.pose.into(),
                    )
                } else if let Some(action) = session.slot.roster.teleport_destination(&destination)
                {
                    action
                } else {
                    return session.command_reply(mailbox::missing_entity());
                };
                self.target_command(session, target.as_deref().unwrap_or("@s"), action)
            }
            Command::Teleport(_) | Command::Spawn => {
                let target = match command {
                    Command::Teleport(pos) => pos,
                    _ => session.world.spawn().pos,
                };
                if !allowed(target) {
                    return session.message("Destination outside world bounds");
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
                let reply = session.time.difficulty_command(
                    session.world,
                    Some(session.slot.id),
                    requested,
                )?;
                if reply.changed() {
                    session.time.poll_difficulty(&mut session.cursor);
                    session.send_difficulty_changes()?;
                }
                if reply.failed() || session.level_time.rules().send_command_feedback {
                    session.system_message(reply.component())?;
                }
                Ok(())
            }
            Command::Clear {
                target,
                item,
                max_count,
            } => self.target_command(session, &target, mailbox::Action::Clear(item, max_count)),
            Command::Effect { target, action } => self.target_command(
                session,
                &target,
                mailbox::Action::Effect(action, Some(session.slot.id)),
            ),
            Command::Enchant {
                target,
                enchantment,
                level,
            } => self.target_command(
                session,
                &target,
                mailbox::Action::Enchant(enchantment, level),
            ),
            Command::Experience {
                target,
                action,
                unit,
            } => self.target_command(session, &target, mailbox::Action::Experience(action, unit)),
            Command::SetWorldSpawn { pos, rotation } => spawnpoint::Change::World(
                pos,
                rotation.resolve(self.pose.rotation),
            )
            .apply(self, session.world, session),
            Command::SpawnPoint {
                target,
                pos,
                rotation,
            } => spawnpoint::Change::Personal(target, pos, rotation.resolve(self.pose.rotation))
                .apply(self, session.world, session),
            Command::CanvasHelp => canvas::help::show(session, commands),
            Command::CanvasReload => canvas::reload(session),
            Command::Canvas(request) => {
                let reply = canvas::run(
                    session.worlds,
                    session.world,
                    session.time,
                    &session.slot.roster.limits,
                    Some(self.pose.pos),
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
            } => self.advancement_command(session, &target, grant, scope),
            Command::Sound { target, action } => {
                let request = sounds::request(action, session.world.dimension());
                self.target_command(session, target.as_deref().unwrap_or("@s"), request)
            }
            Command::Message { target, message } => message::player(session, &target, &message),
            Command::TellRaw { target, message } => {
                let source = session.slot.name.clone();
                self.target_command(
                    session,
                    &target,
                    mailbox::Action::TellRaw(std::sync::Arc::new(message), Some(source)),
                )
            }
            Command::Title { target, action } => {
                let source = session.slot.name.clone();
                self.target_command(
                    session,
                    &target,
                    mailbox::Action::Title(std::sync::Arc::new(action), Some(source)),
                )
            }
            Command::Raid(action) => raid::player(self, session, action),
            Command::Recipe {
                target,
                give,
                recipe,
            } => match recipe::action(session.world, give, recipe) {
                Ok(action) => self.target_command(session, &target, action),
                Err(error) => session.command_reply(error),
            },
            Command::BossBar(action) => session.bossbar(action),
            Command::Team(action) => session.team(action),
            Command::Scoreboard(action) => session.scoreboard(action, run.is_nested()),
            Command::Trigger { objective, action } => session.trigger(objective, action),
            Command::Stopwatch(action) => {
                let reply = session.time.stopwatch(session.world, action)?;
                if reply.failed() || session.level_time.rules().send_command_feedback {
                    session.system_message(reply.component())?;
                }
                Ok(())
            }
            Command::Summon { entity, pos } => {
                use crate::nbt::{Compound, Tag};
                let pos = entity.position(pos, self.pose.rotation);
                if !allowed(pos) || session.view.block(pos.map(|c| c.floor() as i32)).is_none() {
                    return session.message("Summon position outside loaded world bounds");
                }
                if let Err(error) = session.world.summon_command(&session.view, &entity, pos) {
                    return session.message(&error.to_string());
                }
                if !session.level_time.rules().send_command_feedback {
                    return Ok(());
                }
                let mut feedback = Compound::new();
                feedback.insert("translate", Tag::String("commands.summon.success".into()));
                feedback.insert("with", Tag::List(vec![entity.display_name()]));
                session.system_message(Tag::Compound(feedback))
            }
            Command::Give {
                target,
                item,
                count,
            } => self.target_command(
                session,
                &target,
                mailbox::Action::Give(Box::new(item), count),
            ),
            Command::Particle(request) => {
                let Some(worlds) = session.worlds else {
                    return session.command_reply(mailbox::missing_player());
                };
                let reply = particles::execute(
                    worlds,
                    session.world,
                    &session.slot.roster,
                    Some(session.slot.id),
                    self.pose.pos,
                    self.pose.rotation,
                    *request,
                );
                session.command_reply(reply)
            }
            Command::Random(request) => {
                let name = &session.slot.name;
                let source = team::member(name, true, session.time.teams().by_member(name));
                let reply =
                    random::execute(session.world, &session.slot.roster, Some(source), request);
                session.command_reply(reply)
            }
            Command::WorldBorder(request) => {
                let reply = border::execute(
                    session.world,
                    session.level_time,
                    session.resolve_world(OVERWORLD).unwrap_or(session.world),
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
                    session.world,
                    &session.slot.roster,
                    Some(session.slot.id),
                    self.pose.pos,
                    *request,
                );
                session.command_reply(reply)
            }
            Command::Harm(request) => mailbox::harm::player(self, session, *request),
            Command::View(request) => mailbox::view::player(self, session, *request),
            Command::WaypointList => session.command_reply(mailbox::view::list_waypoints(
                session.world,
                &session.slot.roster,
                Some(session.slot.id),
            )),
            Command::Say(text) => message::broadcast(session, "minecraft:say_command", &text),
            Command::Emote(text) => message::broadcast(session, "minecraft:emote_command", &text),
            Command::TeamMessage(text) => message::to_team(session, &text),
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
            Command::SpreadPlayers(request) => spread::player(session, request),
            Command::LocateBiome { biome, origin } => locate::biome::player(session, biome, origin),
            Command::Locate { structure, origin } => {
                session.command_reply(locate::execute(session.world, &structure, origin))
            }
            Command::Seed => session.success(&format!("Seed: [{}]", session.world.seed().unwrap())),
            Command::TimeQuery(crate::commands::TimeQuery::GameTime) => {
                let ticks = session.level_time.game_time();
                session.command_result = Some(ticks.rem_euclid(i64::from(i32::MAX)) as i32);
                session.success(&format!("The time is {ticks}"))
            }
            Command::TimeQuery(_) | Command::TimeSet(_) | Command::TimeMarker(_) => {
                let dimension = session.world.dimension();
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
                    None => (session.level_time, session.world),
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
                if let Err(error) = session.level_time.set_weather(
                    session.resolve_world(OVERWORLD).unwrap_or(session.world),
                    weather,
                    duration,
                ) {
                    return session.message(&error.to_string());
                }
                session.sync_time()?;
                if !session.level_time.rules().send_command_feedback {
                    return Ok(());
                }
                let mut component = crate::nbt::Compound::new();
                component.insert(
                    "translate",
                    crate::nbt::Tag::String(weather.translation_key().into()),
                );
                session.system_message(crate::nbt::Tag::Compound(component))
            }
            Command::SetBlock { pos, state } => {
                if session
                    .registry
                    .chunk_metadata(&state)
                    .is_none_or(|m| m.has_block_entity && !session.world.supports_container(&state))
                {
                    return session.message("Block entity placement is unavailable");
                }
                if !session.world.set_block(&session.view, pos, state)? {
                    return session.message("Could not set the block");
                }
                session.flush()?;
                let [x, y, z] = pos;
                session.success(&format!("Changed the block at {x}, {y}, {z}"))
            }
            Command::GameRule(rule, value) => session.game_rule_command(rule, value),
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
        let reply = give_limit_error(error, &registry, &roster, Some("Alex")).unwrap();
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
        let missing = give_limit_error(error, &registry, &roster, None).unwrap();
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
        assert!(give_limit_error(error, &registry, &roster, Some("Alex")).is_none());
    }
    Ok(())
}
