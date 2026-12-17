//! Commands with an explicit permission level accept either that level or
//! a Bukkit grant. Roots with Brigadier's default requirement use Bukkit
//! directly, even for operators. Redirects inherit the destination node.
use super::{CommandKind, CommandSet, PluginCommand, Session, available, for_mounts};
use CommandKind::*;
use std::io;

type Node = (CommandKind, &'static str);
const BUKKIT: &[Node] = &[
    (Help, "minecraft.command.help"),
    (List, "minecraft.command.list"),
    (Emote, "minecraft.command.me"),
    (Message, "minecraft.command.msg"),
    (TeamMessage, "minecraft.command.teammsg"),
    (Trigger, "minecraft.command.trigger"),
    (Random, "minecraft.command.random"),
    (RandomReset, "minecraft.command.random.reset"),
    (RandomRoll, "minecraft.command.random.sequence.roll"),
    (RandomValue, "minecraft.command.random.sequence.value"),
];

macro_rules! roots {
    ($($kind:ident => $key:literal),* $(,)?) => {
        &[$(($kind,concat!("minecraft.command.",$key))),*]
    };
}

const LEVELLED: &[Node] = roots![
    Op=>"op",Deop=>"deop",Kick=>"kick",Transfer=>"transfer",
    IdleTimeout=>"setidletimeout",SaveOn=>"save-on",SaveOff=>"save-off",Version=>"version",
    BanIp=>"ban-ip",PardonIp=>"pardon-ip",Pardon=>"pardon",Ban=>"ban",BanList=>"banlist",Whitelist=>"whitelist",
    Schedule=>"schedule",Return=>"return",Dialog=>"dialog",FetchProfile=>"fetchprofile",
    Debug=>"debug",Perf=>"perf",Test=>"test",
    Advancement=>"advancement", Attribute=>"attribute",BossBar=>"bossbar", Clear=>"clear",
    Clone=>"clone",Damage=>"damage",Data=>"data",DataPack=>"datapack",
    DefaultGameMode=>"defaultgamemode",Difficulty=>"difficulty",Effect=>"effect",Enchant=>"enchant",
    Execute=>"execute",Experience=>"experience",Fill=>"fill",FillBiome=>"fillbiome",Place=>"place",ForceLoad=>"forceload",
    GameMode=>"gamemode",GameRule=>"gamerule",Give=>"give",Item=>"item",Loot=>"loot",Kill=>"kill",
    Locate=>"locate",Particle=>"particle",PlaySound=>"playsound",Raid=>"raid",Recipe=>"recipe",
    Ride=>"ride",Rotate=>"rotate",Spectate=>"spectate",Swing=>"swing",
    PostEffect=>"posteffect",Waypoint=>"waypoint",
    Say=>"say",Scoreboard=>"scoreboard",Seed=>"seed",SetBlock=>"setblock",SetWorldSpawn=>"setworldspawn",
    SpawnPoint=>"spawnpoint",SpreadPlayers=>"spreadplayers",StopSound=>"stopsound",Stopwatch=>"stopwatch",
    Summon=>"summon",Tag=>"tag",Team=>"team",Teleport=>"teleport",TellRaw=>"tellraw",
    TimeQuery=>"time",Title=>"title",Weather=>"weather",WorldBorder=>"worldborder",
];

impl Session<'_> {
    pub(in crate::play::game) fn permitted(
        &self,
        level: Option<u8>,
        joined: bool,
    ) -> io::Result<CommandSet> {
        let mut commands = for_mounts(available(self.world, level, false), self.worlds);
        let Some(provider) = self
            .permissions
            .cloned()
            .filter(|_| joined && level.is_some())
        else {
            return Ok(commands);
        };
        let supported = for_mounts(available(self.world, None, false), self.worlds);
        let nodes: Vec<_> = BUKKIT
            .iter()
            .copied()
            .chain(
                LEVELLED
                    .iter()
                    .copied()
                    .chain(crate::commands::canvas::ROOTS.map(|(_, kind, key)| (kind, key)))
                    .filter(|(kind, _)| !commands.contains(*kind)),
            )
            .filter(|(kind, _)| supported.contains(*kind))
            .collect();
        let id = self.slot.id;
        self.slot.require_location(self.view.center)?;
        let bridge = self.plugin_commands.cloned();
        let decisions = self.slot.on_owner(&self.world.live, move || {
            // One JVM crossing per request. Individual callbacks remain
            // supported for hosts without a batch command bridge.
            if let Some(bridge) = bridge
                && let Some(values) = bridge(
                    id,
                    PluginCommand::Permissions(nodes.iter().map(|(_, key)| *key).collect()),
                )
                && values.len() == nodes.len()
            {
                return nodes
                    .into_iter()
                    .zip(values)
                    .map(|((kind, _), s)| (kind, Some(s == "true")))
                    .collect::<Vec<_>>();
            }
            nodes
                .into_iter()
                .map(|(kind, key)| (kind, provider(id, key)))
                .collect()
        })?;
        for (kind, decision) in decisions {
            match decision {
                Some(true) => {
                    commands = commands.with(kind);
                    if kind == TimeQuery {
                        commands = commands.with(TimeSet)
                    }
                }
                Some(false) => commands = commands.without(kind),
                None => {}
            }
        }
        if !commands.contains(Random) {
            commands = commands
                .without(RandomReset)
                .without(RandomRoll)
                .without(RandomValue)
        }
        Ok(commands)
    }
}
