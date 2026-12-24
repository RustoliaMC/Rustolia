//! Commands available in the local creative world. A single filter controls
//! the advertised tree, accepted commands, usage lines and tab completions.
//! The caller supplies the authoritative position and handles permissions,
//! world bounds and effects. Parsing does not touch live world state.
//!
//! This is a subset of the pinned command tree. It uses an unsigned greedy
//! string for local /say. /team and /scoreboard accept @s. Player and entity
//! arguments use the shared selector parser.

use crate::command_args::coordinates::CoordinateSource;

pub mod admin;
mod advancement;
pub mod attribute;
mod block;
mod border;
mod bossbar;
pub mod particle;
pub mod random;
pub use block::SetBlockMode;
pub(crate) use block::strict_fill;
pub use border::BorderCommand;
mod clear;
#[path = "console/data.rs"]
pub mod data;
mod effect;
pub mod execute;
mod experience;
mod fill;
mod fillbiome;
mod forceload;
mod give;
mod harm;
mod place;
pub mod tags;
pub mod view;
pub use harm::Harm;
pub(crate) mod canvas;
pub mod item;
pub(crate) mod locate;
pub mod loot;
mod raid;
pub use canvas::{Admin as CanvasCommand, Change as CanvasChange, Handle as TickHandle};
mod regionbar;
mod scoreboard;
mod selection;
mod sound;
mod spawnpoint;
mod spread;
mod suggest;
mod summon;
mod team;
mod title;
mod tree;

pub use advancement::AdvancementScope;
pub use bossbar::{BossBarCommand, BossBarOption, BossBarQuery};
pub(crate) use clear::read_predicate as read_clear_predicate;
pub use effect::EffectAction;
pub use experience::{ExperienceAction, ExperienceUnit};
pub use fill::{CloneBlocks, CloneMode, Fill, FillMode};
pub use fillbiome::FillBiome;
pub use forceload::{Column, ForceLoad};
pub(crate) use give::DispatchError;
pub(crate) use give::components::normalize_item_components;
pub use place::{Place, PlaceKind};
pub use raid::RaidCommand;
pub(crate) use raid::{RaidResult, debug_commands};
pub use regionbar::RegionBar;
pub(crate) use scoreboard::ScoreCriterion;
pub use scoreboard::{ScoreOperation, ScoreSuggestions, ScoreboardCommand, TriggerAction};
pub use sound::{SoundAction, SoundSource};
pub use spawnpoint::SpawnRotation;
pub use spread::Spread;
pub use summon::SummonEntity;
pub(crate) use team::{TEAM_COLLISION, TEAM_COLORS, TEAM_VISIBILITY};
pub use team::{TeamCommand, TeamOption};
pub use title::{TitleAction, TitlePosition};

use crate::chunk::BlockState;
use crate::gamerules::{Rule, Value};
use crate::properties::Difficulty;
pub use crate::properties::GameMode;
use crate::registry::RegistrySnapshot;
use crate::weather::Weather;
use std::fmt;

pub mod vanilla;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandKind {
    Teleport,
    Spawn,
    Summon,
    List,
    Message,
    Emote,
    TeamMessage,
    Tag,
    Kill,
    Damage,
    Say,
    TimeQuery,
    TimeSet,
    GameMode,
    DefaultGameMode,
    GameRule,
    Give,
    SetBlock,
    Seed,
    Weather,
    Stopwatch,
    Difficulty,
    Team,
    SpawnPoint,
    Scoreboard,
    SetWorldSpawn,
    Effect,
    Enchant,
    Experience,
    Clear,
    PlaySound,
    StopSound,
    TellRaw,
    Title,
    Trigger,
    Advancement,
    BossBar,
    Recipe,
    RegionBar,
    SetMaxPlayers,
    MobCaps,
    CanvasHelp,
    CanvasReload,
    RegionTick,
    WorldDistance,
    Op,
    Deop,
    Kick,
    Ban,
    Pardon,
    BanList,
    BanIp,
    PardonIp,
    Whitelist,
    IdleTimeout,
    SaveOn,
    SaveOff,
    SaveAll,
    Version,
    Transfer,
    Particle,
    Random,
    RandomReset,
    RandomRoll,
    RandomValue,
    WorldBorder,
    Locate,
    Execute,
    SpreadPlayers,
    ForceLoad,
    Fill,
    FillBiome,
    Place,
    Clone,
    Data,
    DataPack,
    Reload,
    Function,
    Raid,
    Item,
    Loot,
    Attribute,
    Ride,
    Rotate,
    Spectate,
    Swing,
    PostEffect,
    Waypoint,
    Stop,
    Schedule,
    Return,
    Dialog,
    FetchProfile,
    Debug,
    Perf,
    Test,
    Help,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StopwatchCommand {
    Create(String),
    Query(String, f64),
    Restart(String),
    Remove(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeQuery {
    Time,
    GameTime,
    Day,
    DayRepetition,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ClockAction {
    QueryTime,
    QueryTimeline { id: String, repetition: bool },
    Set(i32),
    SetMarker(String),
    Add(i32),
    Pause(bool),
    Rate(f32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackPosition {
    First,
    Last,
    Before(String),
    After(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DataPackCommand {
    List,
    ListEnabled,
    ListAvailable,
    Enable {
        name: String,
        position: PackPosition,
    },
    Disable(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Stop,
    Schedule(vanilla::Schedule),
    Return(vanilla::Return),
    Dialog(vanilla::Dialog),
    FetchProfile(vanilla::ProfileQuery),
    Debug(vanilla::Debug),
    Perf(bool),
    Test(crate::gametest::TestCommand),
    Teleport([f64; 3]),
    Execute(execute::Execute),
    SpreadPlayers(Spread),
    ForceLoad(ForceLoad),
    Fill(Fill),
    FillBiome(FillBiome),
    Place(Place),
    Clone(Box<CloneBlocks>),
    Data(Box<data::Request>),
    Item(Box<item::Request>),
    Loot(Box<loot::Request>),
    Attribute(Box<attribute::Request>),
    View(Box<view::Request>),
    WaypointList,
    DataPack(DataPackCommand),
    Reload,
    Function(FunctionCall),
    TeleportTo {
        target: Option<String>,
        destination: String,
    },
    TeleportTargets(execute::Teleport),
    Spawn,
    SpawnPoint {
        target: Option<String>,
        pos: [i32; 3],
        rotation: SpawnRotation,
    },
    SetWorldSpawn {
        pos: [i32; 3],
        rotation: SpawnRotation,
    },
    Summon {
        entity: SummonEntity,
        pos: [f64; 3],
    },
    List,
    ListUuids,
    Message {
        target: String,
        message: String,
    },
    EntityTag(Box<tags::Request>),
    Admin(Box<admin::Request>),
    Particle(Box<particle::Particle>),
    Random(random::RandomCommand),
    WorldBorder(BorderCommand),
    Harm(Box<Harm>),
    Say(String),
    Emote(String),
    TeamMessage(String),
    TimeQuery(TimeQuery),
    TimeSet(i32),
    TimeMarker(&'static str),
    Clock {
        clock: Option<String>,
        action: ClockAction,
    },
    Sound {
        target: Option<String>,
        action: SoundAction,
    },
    TellRaw {
        target: String,
        message: crate::nbt::Tag,
    },
    Title {
        target: String,
        action: TitleAction,
    },
    Trigger {
        objective: String,
        action: TriggerAction,
    },
    Weather(Weather, Option<i32>),
    Stopwatch(StopwatchCommand),
    Advancement {
        target: String,
        grant: bool,
        scope: AdvancementScope,
    },
    BossBar(BossBarCommand),
    Raid(RaidCommand),
    Recipe {
        give: bool,
        target: String,
        /// None denotes the learnable recipe wildcard.
        recipe: Option<String>,
    },
    CanvasHelp,
    CanvasReload,
    Canvas(CanvasCommand),
    RegionBar {
        bar: RegionBar,
        /// None selects the command source's player.
        target: Option<String>,
        /// None toggles visibility without changing placement.
        placement: Option<crate::player_data::BarPlacement>,
    },
    Team(TeamCommand),
    Scoreboard(ScoreboardCommand),
    Difficulty(Option<Difficulty>),
    Clear {
        target: String,
        /// The item predicate expression. None matches any stack.
        item: Option<String>,
        /// -1 means unlimited. Zero counts matches without removing them.
        max_count: i32,
    },
    Effect {
        target: String,
        action: EffectAction,
    },
    Enchant {
        target: String,
        enchantment: String,
        level: i32,
    },
    Experience {
        target: String,
        action: ExperienceAction,
        unit: ExperienceUnit,
    },
    GameMode(GameMode),
    GameModeTargets(GameMode, Box<PlayerSelector>),
    DefaultGameMode(GameMode),
    IdleTimeout(i32),
    AutoSave(bool),
    SaveAll {
        flush: bool,
    },
    Version,
    GameRule(Rule, Option<Value>),
    Give {
        target: String,
        /// The validated one-count template. Air has an empty prototype.
        item: Option<crate::player_data::Item>,
        count: u32,
    },
    SetBlock {
        pos: [i32; 3],
        state: BlockState,
    },
    SetBlockWith {
        pos: [i32; 3],
        state: BlockState,
        mode: SetBlockMode,
        data: Option<Box<crate::nbt::Compound>>,
    },
    Seed,
    LocatePoi {
        poi: String,
        origin: [i32; 3],
    },
    LocateBiome {
        biome: String,
        origin: [i32; 3],
    },
    Locate {
        structure: String,
        origin: [i32; 3],
    },
    Help,
    ContextualHelp(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandError(&'static str);

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for CommandError {}

const UNKNOWN: CommandError = CommandError("Unknown or incomplete command");
const COORDINATES: CommandError = CommandError("Expected three world coordinates");
const STOPWATCH_ACTIONS: [&str; 4] = ["create", "query", "restart", "remove"];
const DIFFICULTIES: [(&str, Difficulty); 4] = [
    ("peaceful", Difficulty::Peaceful),
    ("easy", Difficulty::Easy),
    ("normal", Difficulty::Normal),
    ("hard", Difficulty::Hard),
];
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerSelector(pub(crate) data::Selector);

impl PlayerSelector {
    fn prefix(args: &str, multiple: bool) -> Result<(&str, &str), CommandError> {
        let mut tail = args;
        Self::read(&mut tail, multiple)?;
        Ok((args[..args.len() - tail.len()].trim_end_matches(' '), tail))
    }

    fn single(args: &mut &str) -> Result<Self, CommandError> {
        Self::read(args, false)
    }
    pub(crate) fn parse(args: &mut &str) -> Result<Self, CommandError> {
        Self::read(args, true)
    }
    fn read(args: &mut &str, multiple: bool) -> Result<Self, CommandError> {
        let selector = data::Selector::read_entities(args, multiple).map_err(|_| UNKNOWN)?;
        if !selector.players_only() && !matches!(selector, data::Selector::Uuid(_)) {
            return Err(CommandError("Only players may be affected by this command"));
        }
        Ok(Self(selector))
    }
}

const MODES: &[(&str, GameMode)] = &[
    ("survival", GameMode::Survival),
    ("creative", GameMode::Creative),
    ("adventure", GameMode::Adventure),
    ("spectator", GameMode::Spectator),
];
const MARKERS: &[(&str, i32)] = &[
    ("minecraft:day", 1000),
    ("minecraft:noon", 6000),
    ("minecraft:night", 13000),
    ("minecraft:midnight", 18000),
];
const WEATHER: [(&str, Weather); 3] = [
    ("clear", Weather::Clear),
    ("rain", Weather::Rain),
    ("thunder", Weather::Thunder),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandSet(u128);

impl Default for CommandSet {
    fn default() -> Self {
        Self::all()
    }
}

impl CommandSet {
    pub const fn all() -> Self {
        // The regular dispatcher excludes development-only commands.
        Self((1 << (CommandKind::Help as u32 + 1)) - 1)
            .without(CommandKind::Raid)
            .without(CommandKind::Reload)
    }

    pub(crate) const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    pub fn only(kinds: &[CommandKind]) -> Self {
        Self(kinds.iter().fold(0, |bits, &kind| bits | 1 << kind as u32))
    }

    #[must_use]
    pub(crate) const fn with(self, kind: CommandKind) -> Self {
        Self(self.0 | 1 << kind as u32)
    }

    pub(crate) fn with_save_commands(self, level: Option<u8>) -> Self {
        use CommandKind::{SaveAll, SaveOff, SaveOn};
        if level.is_none_or(|level| level >= 4) {
            self.with(SaveOn).with(SaveOff).with(SaveAll)
        } else {
            self
        }
    }

    #[must_use]
    pub const fn without(self, kind: CommandKind) -> Self {
        Self(self.0 & !(1 << kind as u32))
    }

    pub const fn contains(self, kind: CommandKind) -> bool {
        self.0 & (1 << kind as u32) != 0
    }

    /// Built-in names stay reserved even when currently filtered out.
    pub(crate) fn plugin_label(self, name: &str) -> bool {
        !name.is_empty()
            && name != "reload"
            && !name.strip_prefix("minecraft:").is_some_and(|name| tree::ROOTS.contains(&name))
            && name.len() <= 128
            && (!tree::ROOTS.contains(&name)
                || (name == "raid" && !self.contains(CommandKind::Raid)))
            && name.bytes().all(|b| {
                b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || matches!(b, b':' | b'-' | b'_' | b'.' | b'+')
            })
    }

    fn plugin_roots(self, labels: &[String]) -> impl Iterator<Item = &str> {
        labels
            .iter()
            .map(String::as_str)
            .filter(move |name| self.plugin_label(name))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .take(1000)
    }

    pub fn usage(self) -> Vec<&'static str> {
        use CommandKind::*;
        [
            (Advancement, "/advancement <grant|revoke> <@s|@a|player> <only|from|until|through|everything> [advancement] [criterion]"),
            (Attribute, "/attribute <target> <attribute> <get|base|modifier> ..."),
            (BossBar, "/bossbar <add|remove|list|set|get> ..."),
            (Clear, "/clear [@s|player] [item|#tag|*] [maxCount]"),
            (Clone, "/clone [from <dimension>] <begin> <end> [to <dimension>] <destination> [strict] [replace|masked|filtered <filter>] [force|move|normal]"),
            (Data, "/data <get|merge|modify|remove> <entity|block|storage> <target> ..."),
            (DataPack, if self.contains(Reload) {
                "/datapack <list [enabled|available]|enable <name> [first|last|before <pack>|after <pack>]|disable <name>>"
            } else {
                "/datapack list [enabled]"
            }),
            (Difficulty, "/difficulty [peaceful|easy|normal|hard]"),
            (
                Effect,
                "/effect <clear|give> [targets] [effect] [seconds|infinite] [amplifier] [hideParticles]",
            ),
            (Enchant, "/enchant <@s|player> <enchantment> [level]"),
            (Execute, "/execute [<modifier>|<condition>] ... run <command>"),
            (
                Experience,
                "/experience <add|set|query> <@s|player> [amount] [points|levels]",
            ),
            (Fill,"/fill <from> <to> <block> [replace [filter]|keep|outline|hollow|strict|destroy]"),
            (FillBiome, "/fillbiome <from> <to> <biome> [replace <filter>]"),
            (ForceLoad,"/forceload <add|remove|query> [<x> <z> [<x> <z>]]"),
            (ForceLoad,"/forceload remove all"),
            (GameMode, "/gamemode <gamemode> [target]"),
            (DefaultGameMode, "/defaultgamemode <gamemode>"),
            (IdleTimeout, "/setidletimeout <minutes>"),
            (SaveOn, "/save-on"),
            (SaveOff, "/save-off"),
            (SaveAll, "/save-all [flush]"),
            (Version, "/version"),
            (GameRule, "/gamerule <rule> [value]"),
            (Give, "/give <targets> <item> [count]"),
            (Help, "/help"),
            (Item, "/item <replace|fill|override|modify> <entity|block> <target> <slots> ..."),
            (List, "/list [uuids]"),
            (Locate, "/locate structure <structure>"),
            (Locate, "/locate (biome|poi) <id|#tag>"),
            (Loot, "/loot <give|insert|replace|spawn> <target> ... <fish|loot|kill|mine> ..."),
            (Emote, "/me <action>"),
            (TeamMessage, "/teammsg <message>"),
            (TeamMessage, "/tm <message>"),
            (Message, "/msg <targets> <message>"),
            (Message, "/tell <targets> <message>"),
            (Message, "/w <targets> <message>"),
            (PlaySound,"/playsound <sound> [source] [targets] [x y z] [volume] [pitch] [minVolume]"),
            (Raid, "/raid <start|stop|check|sound|spawnleader|setomen|glow> ..."),
            (Recipe, "/recipe <give|take> <@s|@a|player> <recipe|*>"),
            (Reload, "/reload"),
            (Function, "/function <id|#tag> [with <compound|storage id [path]>]"),
            (
                RegionBar,
                "/regionbar <tps_bar|ram_bar> [players] [action_bar|boss_bar]",
            ),
            (RegionTick, "/tick <query|rate|pause|play|walk|sprint|freeze|step|unsuspend> ..."),
            (SetMaxPlayers, "/setmaxplayers <count> [persist]"),
            (MobCaps, "/mobcaps <get|set|reset> <category> [value]"),
            (WorldDistance, "/worlddistance <view|simulation> <dimension> <get|set|unset> [distance]"),
            (Tag, "/tag <targets> <add|remove|list> [name]"),
            (Op,"/op <targets>"),
            (Deop,"/deop <targets>"),
            (Ban,"/ban <targets> [reason]"),
            (Pardon,"/pardon <targets>"),
            (BanList,"/banlist [players|ips]"),
            (BanIp,"/ban-ip <target> [reason]"),
            (PardonIp,"/pardon-ip <target>"),
            (Kick,"/kick <targets> [reason]"),
            (Transfer,"/transfer <hostname> [port] [players]"),
            (Whitelist,"/whitelist <on|off|add|remove|list|reload> [targets]"),
            (Place, "/place <feature|jigsaw|structure|template> ..."),
            (Particle, "/particle <name> [pos] [delta speed count] [force|normal] [viewers]"),
            (Random, "/random <value|roll> <range> [sequence]"),
            (RandomReset, "/random reset <sequence|*> [seed] [includeWorldSeed] [includeSequenceId]"),
            (WorldBorder, "/worldborder <get|set|add|center|damage|warning> ..."),
            (Kill, "/kill [targets]"),
            (Ride, "/ride <target> <mount <vehicle>|dismount>"),
            (Rotate, "/rotate <target> <yaw pitch|facing x y z|facing entity target [eyes|feet]>"),
            (PostEffect, "/posteffect <add|remove|list|clear> <players> [posteffect]"),
            (Waypoint, "/waypoint <list|modify <waypoint> <color|style> ...>"),
            (Spectate, "/spectate [target] [player]"),
            (Swing, "/swing [targets] [mainhand|offhand] [none|whack|stab] [duration]"),
            (Damage, "/damage <target> <amount> [damageType] [at <location>|by <entity> [from <cause>]]"),
            (Say, "/say <message>"),
            (Scoreboard, "/scoreboard <objectives|players> ..."),
            (Seed, "/seed"),
            (SetBlock, "/setblock <x> <y> <z> <block>[{nbt}] [replace|destroy|keep|strict]"),
            (
                SetWorldSpawn,
                "/setworldspawn [<x> <y> <z> [<yaw> <pitch>]]",
            ),
            (Spawn, "/spawn"),
            (
                SpawnPoint,
                "/spawnpoint [targets] [<x> <y> <z>] [<yaw> <pitch>]",
            ),
            (SpreadPlayers,"/spreadplayers <x> <z> <spreadDistance> <maxRange> [under <maxHeight>] <respectTeams> <targets>"),
            (StopSound,"/stopsound <targets> [source|*] [sound]"),
            (
                Stopwatch,
                "/stopwatch <create|query|restart|remove> <id> [scale]",
            ),
            (Summon, "/summon <entity> [<x> <y> <z> [nbt]]"),
            (Team, "/team <list|add|remove|join|leave|modify> ..."),
            (Teleport, "/teleport [player] <x> <y> <z>"),
            (Teleport, "/teleport [player] <destination>"),
            (Teleport, "/tp [player] <x> <y> <z>"),
            (Teleport, "/tp [player] <destination>"),
            (TellRaw, "/tellraw <@s|@a|player> <message>"),
            (TimeSet, "/time [of <clock>] set <time|timemarker>"),
            (TimeSet, "/time [of <clock>] add <time>"),
            (TimeSet, "/time [of <clock>] <pause|resume|rate <rate>>"),
            (TimeQuery, "/time query gametime"),
            (TimeQuery, "/time [of <clock>] query <time|timeline [repetition]>"),
            (Title, "/title <@s|@a|player> <clear|reset|title|subtitle|actionbar|times> ..."),
            (Trigger, "/trigger <objective> [add|set <value>]"),
            (Weather, "/weather <clear|rain|thunder> [duration]"),
            (
                Experience,
                "/xp <add|set|query> <@s|player> [amount] [points|levels]",
            ),
            (Stop, "/stop"),
            (
                Schedule,
                "/schedule <function <id|#tag> <time> [append|replace]|clear <id>>",
            ),
            (Return, "/return <value|fail|run <command>>"),
            (Dialog, "/dialog <show|clear> <targets> [dialog]"),
            (FetchProfile, "/fetchprofile <name|id|entity> <profile>"),
            (Debug, "/debug <start|stop|function <name>>"),
            (Perf, "/perf <start|stop>"),
            (Test, "/test <run|runall|clearall|pos|locate> ..."),
        ]
        .into_iter()
        .filter_map(|(kind, line)| self.contains(kind).then_some(line))
        .collect()
    }

    /// Parse the body of a command packet or one slash-prefixed command.
    /// Relative coordinates are resolved here, using the invoking player's
    /// position. As in Vec3Argument, absolute integer X and Z are centered.
    pub fn parse(
        self,
        input: &str,
        origin: [f64; 3],
        registry: &RegistrySnapshot,
    ) -> Result<Command, CommandError> {
        self.parse_for_dispatch(input, origin, registry)
            .map_err(DispatchError::plain)
    }

    pub(crate) fn parse_for_dispatch<'a>(
        self,
        input: &'a str,
        source: impl Into<CoordinateSource>,
        registry: &RegistrySnapshot,
    ) -> Result<Command, DispatchError<'a>> {
        self.parse_bounded(input, source.into(), registry, 0)
    }

    fn parse_bounded<'a>(
        self,
        input: &'a str,
        source: CoordinateSource,
        registry: &RegistrySnapshot,
        depth: usize,
    ) -> Result<Command, DispatchError<'a>> {
        let origin = source.position;
        if depth >= execute::MAX_DEPTH {
            return Err(CommandError("Command nesting limit exceeded").into());
        }
        let body = input.strip_prefix('/').unwrap_or(input);
        let (root, args) = body.split_once(' ').unwrap_or((body, ""));
        let root = root
            .strip_prefix("minecraft:")
            .filter(|name| !name.contains(':'))
            .unwrap_or(root);
        let limit = if root == "summon" {
            32_767
        } else {
            crate::protocol_game::ServerboundCommandSuggestionPacket::COMMAND_LIMIT
        };
        if body.encode_utf16().count() > limit || body.contains(['\n', '\r', '\0']) {
            return Err(CommandError("Invalid command text").into());
        }
        let (root, args) = if root == "canvas" {
            match self.canvas_child(args) {
                Some(CommandKind::CanvasHelp) => return Ok(Command::CanvasHelp),
                Some(CommandKind::CanvasReload) => return Ok(Command::CanvasReload),
                _ => {}
            }
            let (child, rest) = args.split_once(' ').ok_or(UNKNOWN)?;
            if matches!(child, "help" | "reload") {
                return Err(UNKNOWN.into());
            }
            self.canvas_child(child).ok_or(UNKNOWN)?;
            (child, rest)
        } else {
            (root, args)
        };
        let kind = self.root_kind(root).ok_or(UNKNOWN)?;
        match kind {
            CommandKind::Stop
            | CommandKind::Schedule
            | CommandKind::Dialog
            | CommandKind::FetchProfile
            | CommandKind::Debug
            | CommandKind::Perf
            | CommandKind::Test => vanilla::parse(kind, args),
            CommandKind::Return => {
                let action = vanilla::parse_return(args)?;
                if let vanilla::Return::Run(nested) = &action {
                    let nested = nested.strip_prefix("minecraft:").unwrap_or(nested);
                    if let Err(DispatchError::Syntax(error)) =
                        self.parse_bounded(nested, source, registry, depth + 1)
                    {
                        return Err(error.into());
                    }
                }
                Ok(Command::Return(action))
            }
            CommandKind::PlaySound => sound::play(args, origin),
            CommandKind::StopSound => sound::stop(args),
            CommandKind::Message => {
                let (target, message) = PlayerSelector::prefix(args, true)?;
                if message.is_empty() {
                    return Err(UNKNOWN.into());
                }
                Ok(Command::Message {
                    target: target.into(),
                    message: message.into(),
                })
            }
            CommandKind::TellRaw => title::tellraw(args),
            CommandKind::Title => title::parse(args),
            CommandKind::Raid => raid::parse(args).map(Command::Raid),
            CommandKind::Recipe => parse_recipe(args),
            CommandKind::RegionBar => regionbar::parse(root, args),
            CommandKind::RegionTick
            | CommandKind::SetMaxPlayers
            | CommandKind::MobCaps
            | CommandKind::WorldDistance => canvas::parse(kind, args),
            CommandKind::Advancement => advancement::parse(args),
            CommandKind::BossBar if !body.ends_with(' ') => {
                bossbar::parse(args).map(Command::BossBar)
            }
            CommandKind::SpawnPoint if !body.ends_with(' ') => spawnpoint::parse(args, source),
            CommandKind::SetWorldSpawn if !body.ends_with(' ') => {
                let (pos, rotation) =
                    spawnpoint::destination((!args.is_empty()).then_some(args), source)?;
                Ok(Command::SetWorldSpawn { pos, rotation })
            }
            CommandKind::DataPack => {
                parse_datapack(args, self.contains(CommandKind::Reload)).map(Command::DataPack)
            }
            CommandKind::Function => FunctionCall::parse(args).map(Command::Function),
            CommandKind::Reload if args.is_empty() => Ok(Command::Reload),
            CommandKind::Data => data::parse(args)
                .map(|request| Command::Data(Box::new(request)))
                .map_err(|_| CommandError(data::USAGE)),
            CommandKind::Loot => loot::parse(args, source, registry),
            CommandKind::Item => item::parse(args, source, registry),
            CommandKind::Attribute => attribute::parse(args, registry),
            CommandKind::Ride
            | CommandKind::Rotate
            | CommandKind::Spectate
            | CommandKind::Swing
            | CommandKind::PostEffect
            | CommandKind::Waypoint => view::parse(kind, args, origin),
            CommandKind::Difficulty if body == root => Ok(Command::Difficulty(None)),
            CommandKind::Difficulty => DIFFICULTIES
                .into_iter()
                .find_map(|(name, level)| {
                    (args == name).then_some(Command::Difficulty(Some(level)))
                })
                .ok_or(UNKNOWN),
            CommandKind::IdleTimeout
                if args.bytes().all(|b| b.is_ascii_digit()) || args == "-0" =>
            {
                args.parse().map(Command::IdleTimeout).map_err(|_| UNKNOWN)
            }
            CommandKind::SaveOn | CommandKind::SaveOff if args.is_empty() => {
                Ok(Command::AutoSave(kind == CommandKind::SaveOn))
            }
            CommandKind::SaveAll if matches!(args, "" | "flush") => Ok(Command::SaveAll {
                flush: args == "flush",
            }),
            CommandKind::Version if args.is_empty() => Ok(Command::Version),
            CommandKind::Help if args.is_empty() => Ok(Command::Help),
            CommandKind::Help => Ok(Command::ContextualHelp(args.into())),
            CommandKind::List if args.is_empty() => Ok(Command::List),
            CommandKind::List if args == "uuids" => Ok(Command::ListUuids),
            CommandKind::Clone if !body.ends_with(' ') => CloneBlocks::parse(args, registry)?
                .resolve(source)
                .map(|request| Command::Clone(Box::new(request))),
            CommandKind::Fill => fill::parse(args, registry)?
                .resolve(source)
                .map(Command::Fill),
            CommandKind::Place => place::parse(args)?.resolve(source).map(Command::Place),
            CommandKind::FillBiome => fillbiome::parse(args, registry)?
                .resolve(source)
                .map(Command::FillBiome),
            CommandKind::ForceLoad => forceload::parse(args).map(Command::ForceLoad),
            CommandKind::SpreadPlayers => spread::parse(args, origin),
            CommandKind::Locate => locate::parse(args, origin),
            CommandKind::Seed if args.is_empty() => Ok(Command::Seed),
            CommandKind::Spawn if args.is_empty() => Ok(Command::Spawn),
            CommandKind::Summon => summon::parse(args, origin, registry),
            CommandKind::Emote if !args.is_empty() => Ok(Command::Emote(args.to_owned())),
            CommandKind::TeamMessage if !args.is_empty() => {
                Ok(Command::TeamMessage(args.to_owned()))
            }
            CommandKind::Op
            | CommandKind::Deop
            | CommandKind::Ban
            | CommandKind::BanList
            | CommandKind::BanIp
            | CommandKind::PardonIp
            | CommandKind::Pardon
            | CommandKind::Whitelist
            | CommandKind::Kick
            | CommandKind::Transfer => admin::parse(kind, args),
            CommandKind::Particle => particle::parse(args, origin, registry),
            CommandKind::Random => random::parse(args, self),
            CommandKind::WorldBorder => border::parse(args, origin),
            CommandKind::Tag => tags::parse(args),
            CommandKind::Kill | CommandKind::Damage => {
                harm::parse(args, kind == CommandKind::Kill, origin, registry)
            }
            CommandKind::Say if !args.is_empty() => Ok(Command::Say(args.to_owned())),
            CommandKind::Give => return give::parse(args, registry),
            CommandKind::Clear if !body.ends_with(' ') => clear::parse(args, registry),
            CommandKind::Effect => effect::parse(args, registry),
            CommandKind::Enchant => parse_enchant(args, registry),
            CommandKind::Experience => experience::parse(args),
            CommandKind::Scoreboard => scoreboard::parse(args, registry).map(Command::Scoreboard),
            CommandKind::Team => team::parse(args).map(Command::Team),
            CommandKind::GameRule => {
                let (id, value) = args
                    .split_once(' ')
                    .map_or((args, None), |(id, raw)| (id, Some(raw)));
                let rule = Rule::by_id(id).ok_or(CommandError("Unknown game rule"))?;
                let value = value
                    .map(|raw| rule.parse(raw))
                    .transpose()
                    .map_err(|_| CommandError("Invalid game rule value"))?;
                Ok(Command::GameRule(rule, value))
            }
            CommandKind::GameMode | CommandKind::DefaultGameMode => {
                let (raw, mut tail) = args.split_once(' ').unwrap_or((args, ""));
                let mode = MODES
                    .iter()
                    .find_map(|&(name, mode)| (name == raw).then_some(mode))
                    .ok_or(CommandError("Invalid game mode"))?;
                if tail.is_empty() {
                    Ok(if kind == CommandKind::DefaultGameMode {
                        Command::DefaultGameMode(mode)
                    } else {
                        Command::GameMode(mode)
                    })
                } else if kind == CommandKind::GameMode {
                    let who = PlayerSelector::parse(&mut tail)?;
                    if tail.is_empty() {
                        Ok(Command::GameModeTargets(mode, Box::new(who)))
                    } else {
                        Err(UNKNOWN)
                    }
                } else {
                    Err(UNKNOWN)
                }
            }
            CommandKind::Execute if !body.ends_with(' ') => {
                return execute::parse(self, args, origin, registry, depth);
            }
            CommandKind::Teleport => execute::teleport(args, origin),
            CommandKind::SetBlock => block::set(args, source, registry),
            CommandKind::TimeQuery | CommandKind::TimeSet => self.parse_time(args, registry),
            CommandKind::Stopwatch => parse_stopwatch(args),
            CommandKind::Trigger => scoreboard::trigger(args),
            CommandKind::Weather => parse_weather(args),
            _ => Err(UNKNOWN),
        }
        .map_err(DispatchError::Syntax)
    }

    pub(crate) fn private_message(self, input: &str) -> bool {
        let body = input.strip_prefix('/').unwrap_or(input);
        body.split_once(' ')
            .is_some_and(|(root, _)| self.root_kind(root) == Some(CommandKind::Message))
    }

    /// MessageArgument signs the exact input range before selector expansion.
    pub(crate) fn signable_message(self, input: &str) -> Option<(&'static str, &str)> {
        let mut body = input.strip_prefix('/').unwrap_or(input);
        loop {
            let (root, args) = body.split_once(' ')?;
            let args = args.trim_start_matches(' ');
            if args.is_empty() {
                return None;
            }
            return match self.root_kind(root)? {
                CommandKind::Message => {
                    let (_, text) = PlayerSelector::prefix(args, true).ok()?;
                    (!text.is_empty()).then_some(("message", text))
                }
                CommandKind::BanIp => {
                    let (_, text) = args.split_once(' ')?;
                    (!text.is_empty()).then_some(("reason", text))
                }
                CommandKind::Kick | CommandKind::Ban => {
                    let mut reason = args;
                    PlayerSelector::parse(&mut reason).ok()?;
                    (!reason.is_empty()).then_some(("reason", reason))
                }
                CommandKind::Say | CommandKind::TeamMessage => Some(("message", args)),
                CommandKind::Emote => Some(("action", args)),
                CommandKind::Execute => {
                    body = args
                        .strip_prefix("run ")
                        .or_else(|| args.split_once(" run ").map(|(_, tail)| tail))?;
                    continue;
                }
                _ => None,
            };
        }
    }

    fn root_kind(self, name: &str) -> Option<CommandKind> {
        use CommandKind::*;
        let kind = match name {
            "stop" => Stop,
            "schedule" => Schedule,
            "return" => Return,
            "dialog" => Dialog,
            "fetchprofile" => FetchProfile,
            "debug" => Debug,
            "perf" => Perf,
            "test" => Test,
            "advancement" => Advancement,
            "bossbar" => BossBar,
            "playsound" => PlaySound,
            "stopsound" => StopSound,
            "tellraw" => TellRaw,
            "title" => Title,
            "raid" => Raid,
            "recipe" => Recipe,
            "canvas" => {
                return canvas::ROOTS
                    .into_iter()
                    .map(|(_, k, _)| k)
                    .find(|k| self.contains(*k));
            }
            "canvas:regionbar" | "regionbar" => RegionBar,
            "canvas:tick" | "tick" => RegionTick,
            "canvas:mobcaps" | "mobcaps" => MobCaps,
            "canvas:setmaxplayers" | "setmaxplayers" => SetMaxPlayers,
            "canvas:worlddistance" | "worlddistance" => WorldDistance,
            "clear" => Clear,
            "clone" => Clone,
            "data" => Data,
            "datapack" => DataPack,
            "reload" => Reload,
            "function" => Function,
            "item" => Item,
            "loot" => Loot,
            "attribute" => Attribute,
            "difficulty" => Difficulty,
            "effect" => Effect,
            "enchant" => Enchant,
            "execute" => Execute,
            "experience" | "xp" => Experience,
            "fill" => Fill,
            "fillbiome" => FillBiome,
            "place" => Place,
            "forceload" => ForceLoad,
            "gamemode" => GameMode,
            "defaultgamemode" => DefaultGameMode,
            "setidletimeout" => IdleTimeout,
            "save-on" => SaveOn,
            "save-off" => SaveOff,
            "save-all" => SaveAll,
            "version" => Version,
            "gamerule" => GameRule,
            "give" => Give,
            "help" => Help,
            "list" => List,
            "msg" | "tell" | "w" => Message,
            "me" => Emote,
            "teammsg" | "tm" => TeamMessage,
            "locate" => Locate,
            "op" => Op,
            "deop" => Deop,
            "kick" => Kick,
            "ban" => Ban,
            "banlist" => BanList,
            "ban-ip" => BanIp,
            "pardon-ip" => PardonIp,
            "pardon" => Pardon,
            "whitelist" => Whitelist,
            "transfer" => Transfer,
            "particle" => Particle,
            "random" => Random,
            "worldborder" => WorldBorder,
            "tag" => Tag,
            "kill" => Kill,
            "rotate" => Rotate,
            "ride" => Ride,
            "posteffect" => PostEffect,
            "waypoint" => Waypoint,
            "spectate" => Spectate,
            "swing" => Swing,
            "damage" => Damage,
            "say" => Say,
            "scoreboard" => Scoreboard,
            "seed" => Seed,
            "setblock" => SetBlock,
            "setworldspawn" => SetWorldSpawn,
            "spawn" => Spawn,
            "spawnpoint" => SpawnPoint,
            "spreadplayers" => SpreadPlayers,
            "stopwatch" => Stopwatch,
            "summon" => Summon,
            "team" => Team,
            "tp" | "teleport" => Teleport,
            "time" if self.contains(TimeSet) => TimeSet,
            "time" => TimeQuery,
            "trigger" => Trigger,
            "weather" => Weather,
            _ => return None,
        };
        self.contains(kind).then_some(kind)
    }

    fn parse_time(self, args: &str, registry: &RegistrySnapshot) -> Result<Command, CommandError> {
        use crate::clocks::{CLOCKS, DAY, TIMELINES};

        let resource = |kind, raw| {
            let id = block::qualified(raw);
            registry
                .id(kind, &id)
                .is_some()
                .then_some(id)
                .ok_or(UNKNOWN)
        };
        let (clock, args) = if let Some(args) = args.strip_prefix("of ") {
            let (clock, args) = args.split_once(' ').ok_or(UNKNOWN)?;
            (Some(resource(CLOCKS, clock)?), args)
        } else {
            (None, args)
        };
        let (verb, value) = args.split_once(' ').unwrap_or((args, ""));
        let action = match verb {
            "query" if self.contains(CommandKind::TimeQuery) => match value {
                "gametime" if clock.is_none() => {
                    return Ok(Command::TimeQuery(TimeQuery::GameTime));
                }
                "time" if clock.is_none() => return Ok(Command::TimeQuery(TimeQuery::Time)),
                "time" => ClockAction::QueryTime,
                _ => {
                    let (raw, repetition) = match value.split_once(' ') {
                        Some((raw, "repetition")) => (raw, true),
                        None => (value, false),
                        _ => return Err(UNKNOWN),
                    };
                    let id = resource(TIMELINES, raw)?;
                    if clock.is_none() && id == DAY {
                        return Ok(Command::TimeQuery(if repetition {
                            TimeQuery::DayRepetition
                        } else {
                            TimeQuery::Day
                        }));
                    }
                    ClockAction::QueryTimeline { id, repetition }
                }
            },
            _ if !self.contains(CommandKind::TimeSet) => return Err(UNKNOWN),
            "set" => {
                if let Some(ticks) =
                    time_number(value).and_then(|(number, unit)| time_ticks(number, unit).ok())
                {
                    if ticks < 0 {
                        return Err(CommandError("Time cannot be negative"));
                    }
                    if clock.is_none() {
                        return Ok(Command::TimeSet(ticks));
                    }
                    ClockAction::Set(ticks)
                } else {
                    let id = stopwatch_id(value)
                        .filter(|_| !value.is_empty())
                        .ok_or(UNKNOWN)?;
                    if clock.is_none()
                        && let Some((marker, _)) = MARKERS.iter().find(|(name, _)| *name == id)
                    {
                        return Ok(Command::TimeMarker(marker));
                    }
                    ClockAction::SetMarker(id)
                }
            }
            "add" => {
                let (number, unit) = time_number(value).ok_or(UNKNOWN)?;
                ClockAction::Add(time_ticks(number, unit)?)
            }
            "pause" | "resume" if args == verb => ClockAction::Pause(verb == "pause"),
            "rate" if value.chars().all(numeric) => ClockAction::Rate(
                value
                    .parse()
                    .ok()
                    .filter(|value| (1.0e-5..=1000.).contains(value))
                    .ok_or(UNKNOWN)?,
            ),
            _ => return Err(UNKNOWN),
        };
        Ok(Command::Clock { clock, action })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FunctionCall {
    pub id: crate::data_core::Identifier,
    pub tag: bool,
    pub arguments: FunctionArguments,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FunctionArguments {
    None,
    Compound(crate::nbt::Compound),
    Storage { id: String, path: Option<String> },
}

impl FunctionCall {
    fn parse(input: &str) -> Result<Self, CommandError> {
        const USAGE: CommandError =
            CommandError("Usage: /function <id|#tag> [with <compound|storage id [path]>]");
        let (target, tail) = input.split_once(' ').unwrap_or((input, ""));
        let tag = target.starts_with('#');
        let id = crate::data_core::Identifier::parse(target.strip_prefix('#').unwrap_or(target))
            .map_err(|_| USAGE)?;
        let tail = tail.trim();
        let arguments = if tail.is_empty() {
            FunctionArguments::None
        } else {
            let args = tail.strip_prefix("with ").unwrap_or(tail).trim_start();
            if let Some(storage) = args.strip_prefix("storage ") {
                let storage = storage.trim_start();
                let (id, path) = storage.split_once(' ').unwrap_or((storage, ""));
                let id = crate::data_core::Identifier::parse(id)
                    .map_err(|_| USAGE)?
                    .to_string();
                let path = path.trim();
                if !path.is_empty() {
                    data::validate_path(path).map_err(|_| USAGE)?;
                }
                FunctionArguments::Storage {
                    id,
                    path: (!path.is_empty()).then(|| path.into()),
                }
            } else {
                FunctionArguments::Compound(crate::nbt::snbt::compound(args).map_err(|_| USAGE)?)
            }
        };
        Ok(Self { id, tag, arguments })
    }
}

pub(crate) fn function_command_root(input: &str) -> bool {
    let root = input.split_ascii_whitespace().next().unwrap_or_default();
    CommandSet::all()
        .root_kind(root.strip_prefix("minecraft:").unwrap_or(root))
        .is_some()
}

fn parse_datapack(args: &str, management: bool) -> Result<DataPackCommand, CommandError> {
    use DataPackCommand::*;
    if !management {
        return match args {
            "list" | "list enabled" => Ok(ListEnabled),
            _ => Err(UNKNOWN),
        };
    }
    let (action, rest) = args.split_once(' ').unwrap_or((args, ""));
    let rest = rest.trim_start();
    match (action, rest) {
        ("list", "") => Ok(List),
        ("list", "enabled") => Ok(ListEnabled),
        ("list", "available") => Ok(ListAvailable),
        ("enable" | "disable", rest) => {
            let (name, rest) = pack_argument(rest)?;
            if action == "disable" {
                return if rest.is_empty() {
                    Ok(Disable(name))
                } else {
                    Err(UNKNOWN)
                };
            }
            let position = match rest {
                "" | "last" => PackPosition::Last,
                "first" => PackPosition::First,
                _ => {
                    let (side, anchor) = rest.split_once(' ').ok_or(UNKNOWN)?;
                    let (anchor, tail) = pack_argument(anchor.trim_start())?;
                    match (side, tail) {
                        ("before", "") => PackPosition::Before(anchor),
                        ("after", "") => PackPosition::After(anchor),
                        _ => return Err(UNKNOWN),
                    }
                }
            };
            Ok(Enable { name, position })
        }
        _ => Err(UNKNOWN),
    }
}

fn pack_argument(input: &str) -> Result<(String, &str), CommandError> {
    if let Some(quote @ ('"' | '\'')) = input.chars().next() {
        let mut name = String::new();
        let mut escaped = false;
        for (offset, c) in input[1..].char_indices() {
            if escaped {
                if c != quote && c != '\\' {
                    return Err(UNKNOWN);
                }
                name.push(c);
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == quote {
                let rest = &input[offset + 2..];
                if name.is_empty() || (!rest.is_empty() && !rest.starts_with(' ')) {
                    return Err(UNKNOWN);
                }
                return Ok((name, rest.trim()));
            } else {
                name.push(c);
            }
        }
        return Err(UNKNOWN);
    }
    let end = input.find(' ').unwrap_or(input.len());
    if end == 0 || input[..end].contains(['"', '\'']) {
        return Err(UNKNOWN);
    }
    Ok((input[..end].to_owned(), input[end..].trim()))
}

fn parse_enchant(args: &str, registry: &RegistrySnapshot) -> Result<Command, CommandError> {
    let (target, rest) = execute::target_prefix(args, true)?;
    let (name, level) = rest.split_once(' ').unwrap_or((rest, "1"));
    let enchantment = block::qualified(name);
    if registry
        .id(crate::enchantments::REGISTRY, &enchantment)
        .is_none()
    {
        return Err(CommandError("Unknown enchantment"));
    }
    // EnchantCommand checks the configured maximum only during execution.
    let level = level
        .parse::<i32>()
        .ok()
        .filter(|&n| n >= 0 && !level.starts_with('+'))
        .ok_or(CommandError("Expected a non-negative enchantment level"))?;
    Ok(Command::Enchant {
        target: target.to_owned(),
        enchantment,
        level,
    })
}

fn summon_entity(name: &str, registry: &RegistrySnapshot) -> Option<String> {
    let entity = block::qualified(name);
    registry.id("minecraft:entity_type", &entity)?;
    crate::play::can_summon(&entity).then_some(entity)
}

/// Identifier.read allows the default namespace and an empty path. A
/// namespace consisting of two dots is explicitly disallowed.
pub(crate) fn stopwatch_id(raw: &str) -> Option<String> {
    let id = block::qualified(raw);
    let (namespace, path) = id.split_once(':')?;
    let valid = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b);
    // Paper bounds saved identifiers using ByteBufUtil.utf8MaxBytes.
    if id.len() > u16::MAX as usize / 3
        || namespace == ".."
        || !namespace.bytes().all(valid)
        || !path.bytes().all(|b| b == b'/' || valid(b))
    {
        return None;
    }
    Some(id)
}

fn parse_recipe(args: &str) -> Result<Command, CommandError> {
    let (action, rest) = args.split_once(' ').ok_or(UNKNOWN)?;
    let (target, key) = PlayerSelector::prefix(rest, true)?;
    if key.is_empty() {
        return Err(UNKNOWN);
    }
    let give = match action {
        "give" => true,
        "take" => false,
        _ => return Err(UNKNOWN),
    };
    let recipe = if key == "*" {
        None
    } else {
        Some(stopwatch_id(key).ok_or(UNKNOWN)?)
    };
    Ok(Command::Recipe {
        give,
        target: target.into(),
        recipe,
    })
}

fn parse_stopwatch(args: &str) -> Result<Command, CommandError> {
    let (action, args) = args.split_once(' ').ok_or(UNKNOWN)?;
    if args.is_empty() {
        return Err(UNKNOWN);
    }
    let (name, scale) = args
        .split_once(' ')
        .map_or((args, None), |(id, value)| (id, Some(value)));
    let id = stopwatch_id(name).ok_or(CommandError("Invalid stopwatch ID"))?;
    Ok(Command::Stopwatch(match (action, scale) {
        ("create", None) => StopwatchCommand::Create(id),
        ("restart", None) => StopwatchCommand::Restart(id),
        ("remove", None) => StopwatchCommand::Remove(id),
        ("query", None) => StopwatchCommand::Query(id, 1.0),
        ("query", Some(value)) if value.chars().all(numeric) => {
            let scale = value
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or(CommandError("Invalid stopwatch scale"))?;
            StopwatchCommand::Query(id, scale)
        }
        _ => return Err(UNKNOWN),
    }))
}

/// Arguments after the weather literal. The world's random source chooses
/// the duration on the global owner when it is omitted.
fn parse_weather(args: &str) -> Result<Command, CommandError> {
    let (name, value) = args
        .split_once(' ')
        .map_or((args, None), |(name, value)| (name, Some(value)));
    let (_, weather) = WEATHER
        .into_iter()
        .find(|&(key, _)| key == name)
        .ok_or(UNKNOWN)?;
    let Some(value) = value else {
        return Ok(Command::Weather(weather, None));
    };
    let (number, unit) = time_number(value).ok_or(CommandError("Expected a duration"))?;
    let ticks = time_ticks(number, unit)?;
    if ticks < 1 {
        return Err(CommandError("Weather duration must be at least one tick"));
    }
    Ok(Command::Weather(weather, Some(ticks)))
}

fn time_ticks(number: f32, unit: &str) -> Result<i32, CommandError> {
    let factor = match unit {
        "d" => 24_000.,
        "s" => 20.,
        "t" | "" => 1.,
        _ => return Err(CommandError("Invalid time unit")),
    };
    // Math.round(float) rounds ties toward positive infinity.
    Ok((f64::from(number * factor) + 0.5).floor() as i32)
}

fn numeric(c: char) -> bool {
    c.is_ascii_digit() || c == '.' || c == '-'
}

fn time_number(value: &str) -> Option<(f32, &str)> {
    let split = value.find(|c| !numeric(c)).unwrap_or(value.len());
    let (number, unit) = value.split_at(split);
    Some((number.parse().ok()?, unit))
}

fn coordinates(
    input: &str,
    origin: [f64; 3],
    block: bool,
) -> Result<([f64; 3], &str), CommandError> {
    position_components(input, origin, block, !block)
}

fn position_components(
    input: &str,
    origin: [f64; 3],
    block: bool,
    center: bool,
) -> Result<([f64; 3], &str), CommandError> {
    let mut fields = input.splitn(4, ' ');
    let mut point = [0.; 3];
    for i in 0..3 {
        let field = fields.next().ok_or(COORDINATES)?;
        let relative = field.starts_with('~');
        let number = field.strip_prefix('~').unwrap_or(field);
        if !number.chars().all(numeric) {
            return Err(COORDINATES);
        }
        let value = if relative && number.is_empty() {
            0.0
        } else if block && !relative {
            f64::from(number.parse::<i32>().map_err(|_| COORDINATES)?)
        } else {
            number.parse::<f64>().map_err(|_| COORDINATES)?
        };
        point[i] = if relative {
            origin[i] + value
        } else if center && i != 1 && !number.contains('.') {
            value + 0.5
        } else {
            value
        };
        if !point[i].is_finite() {
            return Err(COORDINATES);
        }
    }
    Ok((point, fields.next().unwrap_or("")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datapack_and_reload_subcommands() {
        use DataPackCommand::*;
        let registry = crate::registry::terrain_registry(&[]);
        let commands = CommandSet::all().with(CommandKind::Reload);
        let enable = |position| Enable {
            name: "file/demo".into(),
            position,
        };
        for (input, request) in [
            ("/datapack list", List),
            ("/datapack list enabled", ListEnabled),
            ("datapack list available", ListAvailable),
            ("datapack disable file/demo", Disable("file/demo".into())),
            ("datapack enable file/demo", enable(PackPosition::Last)),
            ("datapack enable file/demo last", enable(PackPosition::Last)),
            (
                "datapack enable file/demo first",
                enable(PackPosition::First),
            ),
            (
                "datapack enable file/demo before vanilla",
                enable(PackPosition::Before("vanilla".into())),
            ),
            (
                r#"datapack enable "file/test pack" after "file/other pack""#,
                Enable {
                    name: "file/test pack".into(),
                    position: PackPosition::After("file/other pack".into()),
                },
            ),
        ] {
            assert_eq!(
                commands.parse(input, [0.0; 3], &registry),
                Ok(Command::DataPack(request))
            );
        }
        assert_eq!(
            commands.parse("/reload", [0.0; 3], &registry),
            Ok(Command::Reload)
        );
        assert_eq!(
            commands.parse("/canvas reload", [0.0; 3], &registry),
            Ok(Command::CanvasReload)
        );
        for input in [
            "datapack list extra",
            "datapack enable foo before",
            "datapack enable foo first x",
            "datapack disable",
            "datapack disable foo first",
            "reload config",
        ] {
            assert!(
                commands.parse(input, [0.0; 3], &registry).is_err(),
                "{input}"
            );
        }
        let filtered = commands.without(CommandKind::Reload);
        assert!(filtered.parse("reload", [0.0; 3], &registry).is_err());
    }

    #[test]
    fn save_all_parses_only_the_optional_flush_literal() {
        let registry = crate::registry::terrain_registry(&[]);
        let commands = CommandSet::all();
        for (input, flush) in [("save-all", false), ("/save-all flush", true)] {
            assert_eq!(
                commands.parse(input, [0.0; 3], &registry),
                Ok(Command::SaveAll { flush })
            );
        }
        for input in ["save-all bogus", "save-all flush extra"] {
            assert!(commands.parse(input, [0.0; 3], &registry).is_err());
        }
    }

    #[test]
    fn save_all_tree_requires_operator_level_four() {
        let registry = crate::registry::terrain_registry(&[]);
        let commands = CommandSet::only(&[CommandKind::Help]);
        for (level, allowed) in [(3, false), (4, true)] {
            let commands = commands.with_save_commands(Some(level));
            let tree = commands.tree();
            for literal in [b"save-all".as_slice(), b"flush".as_slice()] {
                assert_eq!(
                    tree.windows(literal.len()).any(|node| node == literal),
                    allowed
                );
            }
            assert_eq!(
                commands
                    .parse("save-all flush", [0.0; 3], &registry)
                    .is_ok(),
                allowed,
            );
        }
    }

    #[test]
    fn coordinate_forms_and_centering() {
        let origin = [40.5, 64., 40.5];
        assert_eq!(
            coordinates("-1 0 2", origin, false).unwrap().0,
            [-0.5, 0., 2.5]
        );
        assert_eq!(
            coordinates("-1.0 0 2.0", origin, false).unwrap().0,
            [-1., 0., 2.]
        );
        assert_eq!(
            coordinates("~-.6 ~ ~1.5 stone", origin, true).unwrap(),
            ([39.9, 64., 42.], "stone")
        );
        assert!(coordinates("1.1 2 3", origin, true).is_err());
        for bad in ["1 2", "^ ^ ^", "NaN 0 1", "~+1 2 3", "1 1e3 2", "1 ~- 0"] {
            assert!(coordinates(bad, origin, false).is_err(), "{bad}");
        }
    }

    #[test]
    fn marker_values_and_java_tick_rounding() {
        let set = CommandSet::all();
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap();
        for &(marker, _) in MARKERS {
            for input in [marker, marker.strip_prefix("minecraft:").unwrap()] {
                assert_eq!(
                    set.parse_time(&format!("set {input}"), &registry),
                    Ok(Command::TimeMarker(marker))
                );
            }
        }
        for (input, expected) in [
            ("1.5d", 36000),
            ("1.25s", 25),
            ("-.5t", 0),
            ("2.5", 3),
            ("2.49t", 2),
        ] {
            assert_eq!(
                set.parse_time(&format!("set {input}"), &registry),
                Ok(Command::TimeSet(expected))
            );
        }
        for invalid in [
            "add 1m",
            "set -1",
            "add 1e2",
            "set dawn extra",
            "query daytime",
        ] {
            assert!(set.parse_time(invalid, &registry).is_err(), "{invalid}");
        }
        assert!(
            set.without(CommandKind::TimeSet)
                .parse_time("set noon", &registry)
                .is_err()
        );
        assert_eq!(
            set.parse_time("query day repetition", &registry),
            Ok(Command::TimeQuery(TimeQuery::DayRepetition))
        );
    }
}

#[cfg(test)]
mod command_argument_regressions {
    use super::*;

    #[test]
    fn player_arguments_consume_whole_selectors_and_preserve_arity() -> std::io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let commands = CommandSet::all();
        let parse = |s: &str| commands.parse(s, [0.; 3], &registry);
        let selector = r#"@e[type=minecraft:player,name="Alex Smith",limit=1]"#;
        for template in [
            "give % diamond",
            "clear % * 0",
            "xp query % points",
            "experience add % 1 levels",
            "msg % hello there",
            "w % hello",
            "tell % hello",
            "recipe give % *",
            "advancement revoke % everything",
            "title % clear",
            "tellraw % \"hi\"",
            "playsound test master % ~ ~ ~",
            "stopsound % * test",
            "bossbar set test players %",
            "spawnpoint % ~ ~ ~",
        ] {
            let line = template.replace('%', selector);
            assert!(parse(&line).is_ok(), "{line} {:?}", parse(&line));
            assert!(
                parse(&template.replace('%', "@e[type=cow]")).is_err(),
                "{template}"
            );
        }
        assert_eq!(
            commands.signable_message(&format!("msg {selector} hello there")),
            Some(("message", "hello there"))
        );
        for line in [
            "xp add @a 5",
            "xp query @p levels",
            "clear @r",
            "clear @a[distance=..3]",
            "title 00000000-0000-4000-8000-000000000001 clear",
        ] {
            assert!(parse(line).is_ok(), "{line}");
        }
        for line in [
            "xp query @a points",
            "clear @e",
            "give @e stone",
            "title @a[limit=0] clear",
            "stopsound @a[",
            "msg @p",
        ] {
            assert!(parse(line).is_err(), "{line}");
        }
        Ok(())
    }

    #[test]
    fn entity_commands_preserve_collection_selectors() -> std::io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let parse = |s: &str| CommandSet::all().parse(s, [0.; 3], &registry);
        for line in [
            "effect give @e[type=minecraft:cow] minecraft:speed 30",
            "effect clear @e[type=!player]",
            "enchant @e[type=minecraft:zombie] minecraft:sharpness 1",
            "spreadplayers 0 0 5 100 under 100 false @e[type=minecraft:pig]",
            r#"spreadplayers ~ ~ 0 10 true @e[name="Test Pig"]"#,
        ] {
            assert!(parse(line).is_ok(), "{line} {:?}", parse(line));
        }
        for line in [
            "effect clear @e[",
            "spreadplayers 0 0 5 100 false @e extra",
            "enchant @x sharpness",
        ] {
            assert!(parse(line).is_err(), "{line}");
        }
        Ok(())
    }

    #[test]
    fn local_block_positions_follow_rotation_and_eye_anchor() -> std::io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let source = CoordinateSource::command([0.25, 64.5, -0.75], [90., 0.], 1.62);
        let parse = |s: &str| {
            CommandSet::all()
                .parse_for_dispatch(s, source, &registry)
                .map_err(DispatchError::plain)
        };
        assert!(matches!(
            parse("setblock ^ ^ ^3 minecraft:stone"),
            Ok(Command::SetBlock {
                pos: [-3, 66, -1],
                ..
            })
        ));
        assert!(matches!(
            parse("fill ^-1 ^ ^2 ^1 ^2 ^4 minecraft:glass"),
            Ok(Command::Fill(Fill {
                from: [-2, 66, -2],
                to: [-4, 68, 0],
                ..
            }))
        ));
        assert!(matches!(
            parse("fillbiome ^ ^ ^ ^ ^ ^3 plains"),
            Ok(Command::FillBiome(FillBiome {
                from: [0, 66, -1],
                to: [-3, 66, -1],
                ..
            }))
        ));
        assert!(matches!(
            parse("place feature oak ^ ^ ^3"),
            Ok(Command::Place(Place {
                pos: [-3, 66, -1],
                ..
            }))
        ));
        assert!(matches!(
            parse("spawnpoint @p ^ ^ ^3"),
            Ok(Command::SpawnPoint {
                pos: [-3, 66, -1],
                ..
            })
        ));
        assert!(matches!(
            parse("setblock ~-0.5 ~ ~ stone"),
            Ok(Command::SetBlock {
                pos: [-1, 64, -1],
                ..
            })
        ));
        for invalid in ["^ ~ ^", "0 ^ ^", "^ ^ 3", "^ ^ ^3oops", "1.5 64 0"] {
            assert!(parse(&format!("setblock {invalid} stone")).is_err());
        }
        Ok(())
    }
}
