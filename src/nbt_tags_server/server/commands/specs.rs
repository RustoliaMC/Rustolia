//! Executable Brigadier paths and their resolved argument types.

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Permission {
    Everyone,
    Moderators,
    Gamemasters,
    Admins,
    Owners,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Argument {
    String,
    Word,
    GreedyString,
    Bool,
    Integer { min: i32, max: i32 },
    Float,
    Uuid,
    LoadedBlockPos,
    Entity,
    Player,
    Players,
    Dialog,
    FloatProvider,
    IntProvider,
    Functions,
    TrimPattern,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Segment {
    Literal(&'static str),
    Argument(&'static str, Argument),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Handler {
    ChaseFollow,
    ChaseLead,
    ChaseStop,
    ComputeFloat,
    ComputeInt,
    DebugStart,
    DebugStop,
    DebugFunction,
    DebugConfig,
    DebugUnconfig,
    DebugConfigDialog,
    DebugMobSpawn,
    DebugPath,
    DialogShow,
    DialogClear,
    FetchName,
    FetchId,
    FetchEntity,
    JfrStart,
    JfrStop,
    PerfStart,
    PerfStop,
    Publish,
    Unpublish,
    ServerPackPush,
    ServerPackPop,
    SpawnAllArmorTrims,
    SpawnArmorTrim,
    WardenClear,
    WardenSet,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommandSpec {
    pub permission: Permission,
    pub path: &'static [Segment],
    pub handler: Handler,
}

use Argument::*;
use Handler::*;
use Permission::*;
use Segment::{Argument as Arg, Literal as Lit};

macro_rules! spec {
    ($permission:ident, $handler:ident, $($node:expr),+) => {
        CommandSpec { permission: $permission, path: &[$($node),+], handler: $handler }
    };
}

const FOLLOW_PORT: Argument = Integer { min: 1, max: 65535 };
const LEAD_PORT: Argument = Integer {
    min: 1024,
    max: 65535,
};
const PUBLISH_PORT: Argument = Integer { min: 0, max: 65535 };
const WARNING: Argument = Integer { min: 0, max: 4 };

pub const MOB_CATEGORIES: &[&str] = &[
    "monster",
    "creature",
    "ambient",
    "axolotls",
    "underground_water_creature",
    "water_creature",
    "water_ambient",
    "misc",
];

pub const SPECS: &[CommandSpec] = &[
    spec!(Owners, ChaseFollow, Lit("chase"), Lit("follow")),
    spec!(
        Owners,
        ChaseFollow,
        Lit("chase"),
        Lit("follow"),
        Arg("host", String)
    ),
    spec!(
        Owners,
        ChaseFollow,
        Lit("chase"),
        Lit("follow"),
        Arg("host", String),
        Arg("port", FOLLOW_PORT)
    ),
    spec!(Owners, ChaseLead, Lit("chase"), Lit("lead")),
    spec!(
        Owners,
        ChaseLead,
        Lit("chase"),
        Lit("lead"),
        Arg("bind_address", String)
    ),
    spec!(
        Owners,
        ChaseLead,
        Lit("chase"),
        Lit("lead"),
        Arg("bind_address", String),
        Arg("port", LEAD_PORT)
    ),
    spec!(Owners, ChaseStop, Lit("chase"), Lit("stop")),
    spec!(
        Gamemasters,
        ComputeFloat,
        Lit("compute"),
        Lit("default"),
        Lit("float"),
        Arg("provider", FloatProvider)
    ),
    spec!(
        Gamemasters,
        ComputeFloat,
        Lit("compute"),
        Lit("default"),
        Lit("float"),
        Arg("provider", FloatProvider),
        Arg("scale", Float)
    ),
    spec!(
        Gamemasters,
        ComputeInt,
        Lit("compute"),
        Lit("default"),
        Lit("integer"),
        Arg("provider", IntProvider)
    ),
    spec!(
        Gamemasters,
        ComputeFloat,
        Lit("compute"),
        Lit("block"),
        Arg("computePos", LoadedBlockPos),
        Lit("float"),
        Arg("provider", FloatProvider)
    ),
    spec!(
        Gamemasters,
        ComputeFloat,
        Lit("compute"),
        Lit("block"),
        Arg("computePos", LoadedBlockPos),
        Lit("float"),
        Arg("provider", FloatProvider),
        Arg("scale", Float)
    ),
    spec!(
        Gamemasters,
        ComputeInt,
        Lit("compute"),
        Lit("block"),
        Arg("computePos", LoadedBlockPos),
        Lit("integer"),
        Arg("provider", IntProvider)
    ),
    spec!(
        Gamemasters,
        ComputeFloat,
        Lit("compute"),
        Lit("entity"),
        Arg("computeTarget", Entity),
        Lit("float"),
        Arg("provider", FloatProvider)
    ),
    spec!(
        Gamemasters,
        ComputeFloat,
        Lit("compute"),
        Lit("entity"),
        Arg("computeTarget", Entity),
        Lit("float"),
        Arg("provider", FloatProvider),
        Arg("scale", Float)
    ),
    spec!(
        Gamemasters,
        ComputeInt,
        Lit("compute"),
        Lit("entity"),
        Arg("computeTarget", Entity),
        Lit("integer"),
        Arg("provider", IntProvider)
    ),
    spec!(Admins, DebugStart, Lit("debug"), Lit("start")),
    spec!(Admins, DebugStop, Lit("debug"), Lit("stop")),
    spec!(
        Admins,
        DebugFunction,
        Lit("debug"),
        Lit("function"),
        Arg("name", Functions)
    ),
    spec!(
        Admins,
        DebugConfig,
        Lit("debugconfig"),
        Lit("config"),
        Arg("target", Player)
    ),
    spec!(
        Admins,
        DebugUnconfig,
        Lit("debugconfig"),
        Lit("unconfig"),
        Arg("target", Uuid)
    ),
    spec!(
        Admins,
        DebugConfigDialog,
        Lit("debugconfig"),
        Lit("dialog"),
        Arg("target", Uuid),
        Arg("dialog", Dialog)
    ),
    spec!(
        Gamemasters,
        DebugMobSpawn,
        Lit("debugmobspawning"),
        Lit("monster"),
        Arg("at", LoadedBlockPos)
    ),
    spec!(
        Gamemasters,
        DebugMobSpawn,
        Lit("debugmobspawning"),
        Lit("creature"),
        Arg("at", LoadedBlockPos)
    ),
    spec!(
        Gamemasters,
        DebugMobSpawn,
        Lit("debugmobspawning"),
        Lit("ambient"),
        Arg("at", LoadedBlockPos)
    ),
    spec!(
        Gamemasters,
        DebugMobSpawn,
        Lit("debugmobspawning"),
        Lit("axolotls"),
        Arg("at", LoadedBlockPos)
    ),
    spec!(
        Gamemasters,
        DebugMobSpawn,
        Lit("debugmobspawning"),
        Lit("underground_water_creature"),
        Arg("at", LoadedBlockPos)
    ),
    spec!(
        Gamemasters,
        DebugMobSpawn,
        Lit("debugmobspawning"),
        Lit("water_creature"),
        Arg("at", LoadedBlockPos)
    ),
    spec!(
        Gamemasters,
        DebugMobSpawn,
        Lit("debugmobspawning"),
        Lit("water_ambient"),
        Arg("at", LoadedBlockPos)
    ),
    spec!(
        Gamemasters,
        DebugMobSpawn,
        Lit("debugmobspawning"),
        Lit("misc"),
        Arg("at", LoadedBlockPos)
    ),
    spec!(
        Gamemasters,
        DebugPath,
        Lit("debugpath"),
        Arg("to", LoadedBlockPos)
    ),
    spec!(
        Gamemasters,
        DialogShow,
        Lit("dialog"),
        Lit("show"),
        Arg("targets", Players),
        Arg("dialog", Dialog)
    ),
    spec!(
        Gamemasters,
        DialogClear,
        Lit("dialog"),
        Lit("clear"),
        Arg("targets", Players)
    ),
    spec!(
        Gamemasters,
        FetchName,
        Lit("fetchprofile"),
        Lit("name"),
        Arg("name", GreedyString)
    ),
    spec!(
        Gamemasters,
        FetchId,
        Lit("fetchprofile"),
        Lit("id"),
        Arg("id", Uuid)
    ),
    spec!(
        Gamemasters,
        FetchEntity,
        Lit("fetchprofile"),
        Lit("entity"),
        Arg("entity", Entity)
    ),
    spec!(Owners, JfrStart, Lit("jfr"), Lit("start")),
    spec!(Owners, JfrStop, Lit("jfr"), Lit("stop")),
    spec!(Owners, PerfStart, Lit("perf"), Lit("start")),
    spec!(Owners, PerfStop, Lit("perf"), Lit("stop")),
    spec!(Owners, Publish, Lit("publish")),
    spec!(Owners, Publish, Lit("publish"), Arg("allowCommands", Bool)),
    spec!(
        Owners,
        Publish,
        Lit("publish"),
        Arg("allowCommands", Bool),
        Arg("port", PUBLISH_PORT)
    ),
    spec!(Owners, Unpublish, Lit("unpublish")),
    spec!(
        Gamemasters,
        ServerPackPush,
        Lit("serverpack"),
        Lit("push"),
        Arg("url", String)
    ),
    spec!(
        Gamemasters,
        ServerPackPush,
        Lit("serverpack"),
        Lit("push"),
        Arg("url", String),
        Arg("uuid", Uuid)
    ),
    spec!(
        Gamemasters,
        ServerPackPush,
        Lit("serverpack"),
        Lit("push"),
        Arg("url", String),
        Arg("uuid", Uuid),
        Arg("hash", Word)
    ),
    spec!(
        Gamemasters,
        ServerPackPop,
        Lit("serverpack"),
        Lit("pop"),
        Arg("uuid", Uuid)
    ),
    spec!(
        Gamemasters,
        SpawnAllArmorTrims,
        Lit("spawn_armor_trims"),
        Lit("*_lag_my_game")
    ),
    spec!(
        Gamemasters,
        SpawnArmorTrim,
        Lit("spawn_armor_trims"),
        Arg("pattern", TrimPattern)
    ),
    spec!(
        Gamemasters,
        WardenClear,
        Lit("warden_spawn_tracker"),
        Lit("clear")
    ),
    spec!(
        Gamemasters,
        WardenSet,
        Lit("warden_spawn_tracker"),
        Lit("set"),
        Arg("warning_level", WARNING)
    ),
];

/// Flags used by the pinned server when registering its command tree.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CanvasCommandSelection {
    pub dedicated: bool,
    pub integrated: bool,
    pub debug_dev_commands: bool,
    pub running_in_ide: bool,
}

impl CanvasCommandSelection {
    pub fn includes(self, handler: Handler) -> bool {
        let dev = self.debug_dev_commands || self.running_in_ide;
        match handler {
            DialogShow | DialogClear | FetchName | FetchId | FetchEntity => true,
            Publish | Unpublish => self.integrated,
            DebugConfig | DebugUnconfig | DebugConfigDialog => dev && self.dedicated,
            DebugMobSpawn | DebugPath | ServerPackPush | ServerPackPop | SpawnAllArmorTrims
            | SpawnArmorTrim | WardenClear | WardenSet => dev,
            ChaseFollow | ChaseLead | ChaseStop | ComputeFloat | ComputeInt | DebugStart
            | DebugStop | DebugFunction | JfrStart | JfrStop | PerfStart | PerfStop => false,
        }
    }

    pub fn specs(self) -> impl Iterator<Item = &'static CommandSpec> {
        SPECS.iter().filter(move |spec| self.includes(spec.handler))
    }
}
