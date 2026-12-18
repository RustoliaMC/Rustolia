//! Command registration paths and dispatch for already-resolved command arguments.
//! The runtime owns world, global, and entity scheduling and packet delivery.

mod operations;
mod specs;
pub use super::level::Vec3;
pub use operations::*;
pub use specs::*;

use super::super::resources::Identifier;

pub type BlockPos = [i32; 3];

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Click {
    Copy(String),
    Run(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Link {
    pub label: String,
    pub click: Click,
    pub hover: Option<&'static str>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Message {
    pub text: String,
    pub translated: bool,
    pub args: Vec<String>,
    pub links: Vec<Link>,
}

impl Message {
    pub fn literal(value: impl Into<String>) -> Self {
        Self {
            text: value.into(),
            translated: false,
            args: Vec::new(),
            links: Vec::new(),
        }
    }

    pub fn translated(key: impl Into<String>, args: Vec<String>) -> Self {
        Self {
            text: key.into(),
            translated: true,
            args,
            links: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Feedback {
    pub message: Message,
    pub failure: bool,
    pub broadcast: bool,
}

impl Feedback {
    pub fn success(message: Message, broadcast: bool) -> Self {
        Self {
            message,
            failure: false,
            broadcast,
        }
    }
    pub fn failure(message: Message) -> Self {
        Self {
            message,
            failure: true,
            broadcast: false,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommandError(pub Message);

impl CommandError {
    pub fn key(key: &'static str) -> Self {
        Self(Message::translated(key, vec![]))
    }
    pub fn literal(message: impl Into<String>) -> Self {
        Self(Message::literal(message))
    }
}

impl std::fmt::Display for CommandError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(&self.0.text)
    }
}

impl std::error::Error for CommandError {}

/// Individual parsed nodes, with coordinates/selectors/providers resolved by the caller.
#[derive(Debug)]
pub enum Input {
    Literal(String),
    Text(String),
    Bool(bool),
    Integer(i32),
    Float(f32),
    Uuid(EntityId),
    Block(BlockPos),
    Entity(EntityId),
    Player(Player),
    Players(Vec<Player>),
    Resource {
        id: Option<Identifier>,
        value: String,
    },
}

impl Input {
    fn matches(&self, segment: Segment) -> bool {
        use Argument::*;
        match (self, segment) {
            (Self::Literal(actual), Segment::Literal(expected)) => actual == expected,
            (Self::Text(_), Segment::Argument(_, String | Word | GreedyString))
            | (Self::Bool(_), Segment::Argument(_, Bool))
            | (Self::Uuid(_), Segment::Argument(_, Uuid))
            | (Self::Block(_), Segment::Argument(_, LoadedBlockPos))
            | (Self::Entity(_), Segment::Argument(_, Entity))
            | (Self::Player(_), Segment::Argument(_, Player))
            | (
                Self::Resource { .. },
                Segment::Argument(
                    _,
                    Dialog | FloatProvider | IntProvider | Functions | TrimPattern,
                ),
            ) => true,
            (Self::Float(value), Segment::Argument(_, Float)) => value.is_finite(),
            (Self::Players(players), Segment::Argument(_, Players)) => !players.is_empty(),
            (Self::Integer(value), Segment::Argument(_, Integer { min, max })) => {
                (min..=max).contains(value)
            }
            _ => false,
        }
    }
}

struct Matched<'a> {
    spec: &'static CommandSpec,
    input: &'a [Input],
}

impl<'a> Matched<'a> {
    fn argument(&self, name: &str) -> Option<&'a Input> {
        self.spec
            .path
            .iter()
            .zip(self.input)
            .find_map(|(segment, input)| {
                matches!(segment, Segment::Argument(arg, _) if *arg == name).then_some(input)
            })
    }

    fn require(&self, name: &str) -> Result<&'a Input, CommandError> {
        self.argument(name)
            .ok_or_else(|| CommandError::key("command.unknown.argument"))
    }

    fn text(&self, name: &str) -> Option<&'a str> {
        match self.argument(name) {
            Some(Input::Text(value)) => Some(value),
            _ => None,
        }
    }

    fn integer(&self, name: &str) -> Option<i32> {
        match self.argument(name) {
            Some(Input::Integer(value)) => Some(*value),
            _ => None,
        }
    }

    fn literal(&self, position: usize) -> &'static str {
        match self.spec.path.get(position) {
            Some(Segment::Literal(value)) => value,
            _ => "",
        }
    }

    fn loot_context(&self) -> LootContextSource {
        match (self.argument("computePos"), self.argument("computeTarget")) {
            (Some(Input::Block(pos)), _) => LootContextSource::Block(*pos),
            (_, Some(Input::Entity(entity))) => LootContextSource::Entity(*entity),
            _ => LootContextSource::Default,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChaseMode {
    Following,
    Leading,
}

pub const CHASE_DIMENSIONS: &[(&str, &str)] = &[
    ("o", "minecraft:overworld"),
    ("n", "minecraft:the_nether"),
    ("e", "minecraft:the_end"),
];
pub const CHASE_INTERVAL_MS: u64 = 100;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PathOutcome {
    DifferentLevel,
    Missing,
    Unreachable,
    Reached,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProfileQuery {
    Name(String),
    Id(EntityId),
    Entity(EntityId),
}

#[derive(Debug)]
pub enum ProfileResult {
    Missing(String),
    SerializationFailed(String),
    Found {
        argument: String,
        profile_snbt: String,
        component_snbt: String,
    },
}

pub fn profile_feedback(query: &ProfileQuery, result: ProfileResult) -> Feedback {
    let key = match query {
        ProfileQuery::Name(_) => "name",
        ProfileQuery::Id(_) => "id",
        ProfileQuery::Entity(_) => "entity",
    };
    match result {
        ProfileResult::Missing(argument) => Feedback::failure(Message::translated(
            if key == "entity" {
                "commands.fetchprofile.no_profile".into()
            } else {
                format!("commands.fetchprofile.{key}.failure")
            },
            vec![argument],
        )),
        ProfileResult::SerializationFailed(error) => Feedback::failure(Message::translated(
            "commands.fetchprofile.failed_to_serialize",
            vec![error],
        )),
        ProfileResult::Found {
            argument,
            profile_snbt,
            component_snbt,
        } => {
            let mut message = Message::translated(
                format!("commands.fetchprofile.{key}.success"),
                vec![argument],
            );
            message.links = vec![
                Link {
                    label: "commands.fetchprofile.copy_component".into(),
                    click: Click::Copy(profile_snbt.clone()),
                    hover: None,
                },
                Link {
                    label: "commands.fetchprofile.give_item".into(),
                    click: Click::Run(format!(
                        "give @s minecraft:player_head[profile={profile_snbt}]"
                    )),
                    hover: None,
                },
                Link {
                    label: "commands.fetchprofile.summon_mannequin".into(),
                    click: Click::Run(format!(
                        "summon minecraft:mannequin ~ ~ ~ {{profile:{profile_snbt}}}"
                    )),
                    hover: None,
                },
                Link {
                    label: "commands.fetchprofile.copy_text".into(),
                    click: Click::Copy(component_snbt),
                    hover: None,
                },
            ];
            Feedback::success(message, false)
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum ConfigAction<'a> {
    Switch(&'a Player),
    Return(EntityId),
    ShowDialog { target: EntityId, dialog: &'a str },
}

#[derive(Clone, Copy, Debug)]
pub enum PlayerAction<'a> {
    ShowDialog(&'a str),
    ClearDialog,
    Warden(WardenAction),
}

/// Server-facing operations. Queued world operations run on the owning region; configuration,
/// profiles and broadcasts use the server's global executor where required by the operation.
pub trait CommandRuntime {
    fn permission(&self) -> Permission;
    fn has_permission(&self, required: Permission) -> bool {
        self.permission() >= required
    }
    fn feedback(&mut self, feedback: Feedback);
    fn source_player(&self) -> Option<Player>;
    fn chase_mode(&self) -> Option<ChaseMode>;
    fn start_chase(&mut self, mode: ChaseMode, host: &str, port: u16, interval_ms: u64) -> bool;
    fn stop_chase(&mut self, mode: ChaseMode);

    fn compute_float(
        &mut self,
        source: LootContextSource,
        provider: &str,
    ) -> Result<Result<f32, String>, CommandError>;
    fn compute_integer(
        &mut self,
        source: LootContextSource,
        provider: &str,
    ) -> Result<Result<i32, String>, CommandError>;
    fn is_return_run(&self) -> bool;
    fn is_tracing(&self) -> bool;
    /// Enqueues the selected functions with a tracer and gamemaster permission ceiling.
    fn trace_functions(
        &mut self,
        reference: &str,
        max_permission: Permission,
    ) -> Result<i32, CommandError>;
    /// Switch returns false for a retired player scheduler. Return and ShowDialog queue a lookup.
    fn queue_config(&mut self, action: ConfigAction<'_>) -> bool;
    fn queue_mob_spawn(
        &mut self,
        category: &'static str,
        at: BlockPos,
    ) -> Result<i32, CommandError>;
    fn source_is_mob(&self) -> bool;
    fn queue_path(
        &mut self,
        target: BlockPos,
        completed: fn(PathOutcome) -> Result<Feedback, CommandError>,
    ) -> Result<i32, CommandError>;
    fn queue_player_actions(
        &mut self,
        targets: &[Player],
        action: PlayerAction<'_>,
        feedback_key: &'static str,
    ) -> Result<i32, CommandError>;
    fn queue_profile(&mut self, query: ProfileQuery) -> Result<i32, CommandError>;
    fn start_jfr(&mut self) -> bool;
    /// Returns the normalized displayed and absolute paths.
    fn stop_jfr(&mut self) -> Result<(String, String), String>;
    fn running_in_ide(&self) -> bool;
    fn is_published(&self) -> bool;
    fn published_port(&self) -> Option<u16>;
    fn available_port(&mut self) -> u16;
    fn publish_lan(&mut self, allow_commands: bool, port: u16) -> bool;
    fn unpublish(&mut self) -> bool;
    fn broadcast_resource_pack(&mut self, packet: PackPacket);
    fn queue_armor_trims(
        &mut self,
        player: &Player,
        pattern: Option<&Identifier>,
    ) -> Result<i32, CommandError>;
}

fn success(runtime: &mut impl CommandRuntime, key: &str, args: Vec<String>, broadcast: bool) {
    runtime.feedback(Feedback::success(Message::translated(key, args), broadcast));
}

fn chase(runtime: &mut impl CommandRuntime, command: &Matched<'_>) -> i32 {
    let active = runtime.chase_mode();
    if command.spec.handler == Handler::ChaseStop {
        if let Some(mode) = active {
            runtime.stop_chase(mode);
            runtime.feedback(Feedback::success(
                Message::literal(match mode {
                    ChaseMode::Following => "You have now stopped chasing",
                    ChaseMode::Leading => "You are no longer being chased",
                }),
                false,
            ));
        }
        return 0;
    }

    if let Some(active) = active {
        runtime.feedback(Feedback::failure(Message::literal(match active {
            ChaseMode::Following => "You are already chasing someone. Stop it using /chase stop",
            ChaseMode::Leading => "Chase server is already running. Stop it using /chase stop",
        })));
        return 0;
    }

    let (mode, host) = if command.spec.handler == Handler::ChaseLead {
        (
            ChaseMode::Leading,
            command.text("bind_address").unwrap_or("0.0.0.0"),
        )
    } else {
        (
            ChaseMode::Following,
            command.text("host").unwrap_or("localhost"),
        )
    };
    let port = command.integer("port").unwrap_or(10000) as u16;
    let started = runtime.start_chase(mode, host, port, CHASE_INTERVAL_MS);
    let feedback = match mode {
        ChaseMode::Leading if !started => Feedback::failure(Message::literal(format!(
            "Failed to start chase server on port {port}"
        ))),
        ChaseMode::Leading => Feedback::success(
            Message::literal(format!(
                "Chase server is now running on port {port}. Clients can follow you using /chase follow <ip> <port>"
            )),
            false,
        ),
        ChaseMode::Following => Feedback::success(
            Message::literal(format!(
                "You are now chasing {host}:{port}. If that server does '/chase lead' then you will automatically go to the same position. Use '/chase stop' to stop chasing."
            )),
            false,
        ),
    };
    runtime.feedback(feedback);
    0
}

fn publish(runtime: &mut impl CommandRuntime, command: &Matched<'_>) -> Result<i32, CommandError> {
    let port = command
        .integer("port")
        .map_or_else(|| runtime.available_port(), |port| port as u16);
    if runtime.is_published()
        && let Some(published) = runtime.published_port()
    {
        return Err(CommandError(Message::translated(
            "commands.publish.alreadyPublished.lan",
            vec![published.to_string()],
        )));
    }
    let allow = matches!(command.argument("allowCommands"), Some(Input::Bool(true)));
    if !runtime.publish_lan(allow, port) {
        return Err(CommandError::key("commands.publish.failed"));
    }
    let mut message = Message::translated("commands.publish.started.lan", vec![port.to_string()]);
    message.links.push(Link {
        label: port.to_string(),
        click: Click::Copy(port.to_string()),
        hover: Some("chat.copy.click"),
    });
    runtime.feedback(Feedback::success(message, true));
    Ok(i32::from(port))
}

pub fn path_feedback(result: PathOutcome) -> Result<Feedback, CommandError> {
    match result {
        PathOutcome::DifferentLevel | PathOutcome::Missing => {
            Err(CommandError::literal("Path not found"))
        }
        PathOutcome::Unreachable => Err(CommandError::literal("Target not reached")),
        PathOutcome::Reached => Ok(Feedback::success(Message::literal("Made path"), true)),
    }
}

/// Matches the registered path, enforces permission, and executes its handler.
pub fn dispatch(runtime: &mut impl CommandRuntime, input: &[Input]) -> Result<i32, CommandError> {
    dispatch_registered(runtime, input, SPECS.iter())
}

pub fn dispatch_canvas(
    runtime: &mut impl CommandRuntime,
    input: &[Input],
    selection: CanvasCommandSelection,
) -> Result<i32, CommandError> {
    dispatch_registered(runtime, input, selection.specs())
}

fn dispatch_registered(
    runtime: &mut impl CommandRuntime,
    input: &[Input],
    mut specs: impl Iterator<Item = &'static CommandSpec>,
) -> Result<i32, CommandError> {
    let spec = specs
        .find(|spec| {
            spec.path.len() == input.len()
                && spec
                    .path
                    .iter()
                    .zip(input)
                    .all(|(segment, input)| input.matches(*segment))
        })
        .ok_or_else(|| CommandError::key("command.unknown.command"))?;
    if !runtime.has_permission(spec.permission) {
        return Err(CommandError::key("command.unknown.command"));
    }
    let command = Matched { spec, input };
    let invalid = || CommandError::key("command.unknown.argument");
    match spec.handler {
        Handler::ChaseFollow | Handler::ChaseLead | Handler::ChaseStop => {
            Ok(chase(runtime, &command))
        }
        Handler::ComputeFloat | Handler::ComputeInt => {
            let Input::Resource { id, value } = command.require("provider")? else {
                return Err(invalid());
            };
            let source = command.loot_context();
            let (number, message) = if spec.handler == Handler::ComputeFloat {
                let scale = match command.argument("scale") {
                    Some(Input::Float(value)) => *value,
                    _ => 1.0,
                };
                compute_float(id.as_ref(), runtime.compute_float(source, value)?, scale)?
            } else {
                compute_integer(id.as_ref(), runtime.compute_integer(source, value)?)?
            };
            runtime.feedback(Feedback::success(message, false));
            Ok(number)
        }
        Handler::DebugStart | Handler::DebugStop | Handler::PerfStart | Handler::PerfStop => Ok(0),
        Handler::DebugFunction => {
            if runtime.is_return_run() {
                return Err(CommandError::key("commands.debug.function.noReturnRun"));
            }
            if runtime.is_tracing() {
                return Err(CommandError::key("commands.debug.function.noRecursion"));
            }
            let Input::Resource { value, .. } = command.require("name")? else {
                return Err(invalid());
            };
            runtime.trace_functions(value, Permission::Gamemasters)
        }
        Handler::DebugConfig => {
            let Input::Player(player) = command.require("target")? else {
                return Err(invalid());
            };
            if !runtime.queue_config(ConfigAction::Switch(player)) {
                runtime.feedback(Feedback::failure(Message::literal(
                    "Target player scheduler is retired, cannot switch to config mode",
                )));
                return Ok(0);
            }
            Ok(1)
        }
        Handler::DebugUnconfig | Handler::DebugConfigDialog => {
            let Input::Uuid(target) = command.require("target")? else {
                return Err(invalid());
            };
            let action = if spec.handler == Handler::DebugUnconfig {
                ConfigAction::Return(*target)
            } else {
                let Input::Resource { value, .. } = command.require("dialog")? else {
                    return Err(invalid());
                };
                ConfigAction::ShowDialog {
                    target: *target,
                    dialog: value,
                }
            };
            runtime.queue_config(action);
            Ok(1)
        }
        Handler::DebugMobSpawn => {
            let Input::Block(pos) = command.require("at")? else {
                return Err(invalid());
            };
            runtime.queue_mob_spawn(command.literal(1), *pos)
        }
        Handler::DebugPath => {
            let Input::Block(target) = command.require("to")? else {
                return Err(invalid());
            };
            if !runtime.source_is_mob() {
                return Err(CommandError::literal("Source is not a mob"));
            }
            runtime.queue_path(*target, path_feedback)
        }
        Handler::DialogShow | Handler::DialogClear => {
            let Input::Players(players) = command.require("targets")? else {
                return Err(invalid());
            };
            let (action, key) = if spec.handler == Handler::DialogShow {
                let Input::Resource { value, .. } = command.require("dialog")? else {
                    return Err(invalid());
                };
                (PlayerAction::ShowDialog(value), "commands.dialog.show")
            } else {
                (PlayerAction::ClearDialog, "commands.dialog.clear")
            };
            runtime.queue_player_actions(players, action, key)
        }
        Handler::FetchName => runtime.queue_profile(ProfileQuery::Name(
            command.text("name").ok_or_else(invalid)?.to_owned(),
        )),
        Handler::FetchId => {
            let Input::Uuid(id) = command.require("id")? else {
                return Err(invalid());
            };
            runtime.queue_profile(ProfileQuery::Id(*id))
        }
        Handler::FetchEntity => {
            let Input::Entity(entity) = command.require("entity")? else {
                return Err(invalid());
            };
            runtime.queue_profile(ProfileQuery::Entity(*entity))
        }
        Handler::JfrStart => {
            if !runtime.start_jfr() {
                return Err(CommandError::key("commands.jfr.start.failed"));
            }
            success(runtime, "commands.jfr.started", vec![], false);
            Ok(1)
        }
        Handler::JfrStop => {
            let (display, absolute) = runtime.stop_jfr().map_err(|error| {
                CommandError(Message::translated("commands.jfr.dump.failed", vec![error]))
            })?;
            let clipboard = if runtime.is_published() && !runtime.running_in_ide() {
                display.clone()
            } else {
                absolute
            };
            let mut message = Message::translated("commands.jfr.stopped", vec![display.clone()]);
            message.links.push(Link {
                label: display,
                click: Click::Copy(clipboard),
                hover: Some("chat.copy.click"),
            });
            runtime.feedback(Feedback::success(message, false));
            Ok(1)
        }
        Handler::Publish => publish(runtime, &command),
        Handler::Unpublish => {
            if !runtime.unpublish() {
                return Err(CommandError::key("commands.unpublish.notPublished"));
            }
            success(runtime, "commands.unpublish.success", vec![], true);
            Ok(1)
        }
        Handler::ServerPackPush => {
            let url = command.text("url").ok_or_else(invalid)?;
            let uuid = match command.argument("uuid") {
                Some(Input::Uuid(uuid)) => Some(*uuid),
                _ => None,
            };
            runtime.broadcast_resource_pack(push_pack(
                url.to_owned(),
                uuid,
                command.text("hash").map(str::to_owned),
            ));
            Ok(0)
        }
        Handler::ServerPackPop => {
            let Input::Uuid(uuid) = command.require("uuid")? else {
                return Err(invalid());
            };
            runtime.broadcast_resource_pack(PackPacket::Pop(*uuid));
            Ok(0)
        }
        Handler::SpawnAllArmorTrims | Handler::SpawnArmorTrim => {
            let player = runtime
                .source_player()
                .ok_or_else(|| CommandError::key("permissions.requires.player"))?;
            let pattern = if spec.handler == Handler::SpawnArmorTrim {
                let Input::Resource { id: Some(id), .. } = command.require("pattern")? else {
                    return Err(invalid());
                };
                Some(id)
            } else {
                None
            };
            runtime.queue_armor_trims(&player, pattern)
        }
        Handler::WardenClear | Handler::WardenSet => {
            let player = runtime
                .source_player()
                .ok_or_else(|| CommandError::key("permissions.requires.player"))?;
            let (action, key) = if spec.handler == Handler::WardenClear {
                (
                    WardenAction::Clear,
                    "commands.warden_spawn_tracker.clear.success",
                )
            } else {
                (
                    WardenAction::Set(command.integer("warning_level").ok_or_else(invalid)?),
                    "commands.warden_spawn_tracker.set.success",
                )
            };
            runtime.queue_player_actions(&[player], PlayerAction::Warden(action), key)
        }
    }
}
