//! ClientboundCommandsPacket. Entries are numbered by breadth-first traversal.
//! Parser IDs are pinned to ArgumentTypeInfos in protocol 777.

use super::{
    CommandKind, CommandSet, DIFFICULTIES, Rule, STOPWATCH_ACTIONS, WEATHER, bossbar, effect,
    experience, scoreboard, team,
};
use crate::protocol::{put_string, put_varint};

pub(super) const ROOTS: &[&str] = &[
    "stop",
    "schedule",
    "return",
    "dialog",
    "fetchprofile",
    "debug",
    "perf",
    "test",
    "advancement",
    "attribute",
    "ban",
    "banlist",
    "ban-ip",
    "pardon-ip",
    "bossbar",
    "canvas",
    "canvas:mobcaps",
    "canvas:regionbar",
    "canvas:tick",
    "canvas:setmaxplayers",
    "canvas:worlddistance",
    "clear",
    "clone",
    "damage",
    "data",
    "datapack",
    "defaultgamemode",
    "deop",
    "difficulty",
    "effect",
    "enchant",
    "execute",
    "experience",
    "fill",
    "function",
    "fillbiome",
    "forceload",
    "gamemode",
    "gamerule",
    "give",
    "help",
    "item",
    "kick",
    "kill",
    "list",
    "locate",
    "loot",
    "me",
    "mobcaps",
    "msg",
    "teammsg",
    "tm",
    "tell",
    "w",
    "op",
    "pardon",
    "particle",
    "place",
    "playsound",
    "posteffect",
    "recipe",
    "reload",
    "regionbar",
    "ride",
    "rotate",
    "say",
    "scoreboard",
    "seed",
    "save-on",
    "save-off",
    "save-all",
    "setidletimeout",
    "version",
    "setblock",
    "setmaxplayers",
    "setworldspawn",
    "spawn",
    "spawnpoint",
    "spectate",
    "spreadplayers",
    "stopsound",
    "stopwatch",
    "summon",
    "swing",
    "tag",
    "team",
    "teleport",
    "tp",
    "tellraw",
    "tick",
    "time",
    "title",
    "transfer",
    "trigger",
    "waypoint",
    "weather",
    "whitelist",
    "random",
    "worldborder",
    "worlddistance",
    "raid",
    "xp",
];

const EXEC: u8 = 4;
const REDIRECT: u8 = 8;
const CUSTOM: u8 = 16;
const RESTRICTED: u8 = 32;

#[derive(Default)]
struct Node<'a> {
    flags: u8,
    parent: usize,
    root: usize,
    children: Vec<usize>,
    redirect: Option<usize>,
    name: &'a str,
    parser: Option<u8>,
    bounds: Option<(i32, i32)>,
}

fn time_child(nodes: &mut Vec<Node<'_>>, index: usize, commands: CommandSet) {
    match nodes[index].name {
        "clock" | "time" if nodes[index].flags & EXEC == 0 => {
            if commands.contains(CommandKind::TimeSet) {
                add(nodes, index, "set", 0, None);
                add(nodes, index, "add", 0, None);
                add(nodes, index, "pause", EXEC, None);
                add(nodes, index, "resume", EXEC, None);
                add(nodes, index, "rate", 0, None);
            }
            if commands.contains(CommandKind::TimeQuery) {
                add(nodes, index, "query", 0, None);
            }
            if nodes[index].root == index {
                add(nodes, index, "of", 0, None);
            }
        }
        "of" => {
            add(nodes, index, "clock", 0, Some(46));
        }
        "set" => {
            add(nodes, index, "time", EXEC, Some(43));
            add(nodes, index, "timemarker", EXEC | CUSTOM, Some(36));
        }
        "add" => {
            let time = add(nodes, index, "time", EXEC, Some(43));
            nodes[time].bounds = Some((i32::MIN, i32::MAX));
        }
        "rate" if nodes[index].parser.is_none() => {
            add(nodes, index, "rate", EXEC, Some(1));
        }
        "query" => {
            add(nodes, index, "time", EXEC, None);
            add(nodes, index, "timeline", EXEC | CUSTOM, Some(46));
            if nodes[index].root == nodes[index].parent {
                add(nodes, index, "gametime", EXEC, None);
            }
        }
        "timeline" => {
            add(nodes, index, "repetition", EXEC, None);
        }
        _ => {}
    }
}

fn add<'a>(
    nodes: &mut Vec<Node<'a>>,
    parent: usize,
    name: &'a str,
    flags: u8,
    parser: Option<u8>,
) -> usize {
    let index = nodes.len();
    nodes[parent].children.push(index);
    nodes.push(Node {
        name,
        parent,
        root: if parent == 0 {
            index
        } else {
            nodes[parent].root
        },
        parser,
        flags: flags | if parser.is_some() { 2 } else { 1 },
        ..Node::default()
    });
    index
}

fn vanilla_branch(nodes: &mut Vec<Node<'_>>, index: usize) -> bool {
    let root = nodes[index].root;
    let name = nodes[root].name;
    if !matches!(
        name,
        "stop" | "schedule" | "return" | "dialog" | "fetchprofile" | "debug" | "perf" | "test"
    ) {
        return false;
    }
    if index != root {
        return true;
    }
    let int = |nodes: &mut Vec<Node<'_>>, parent, name, min| {
        let argument = add(nodes, parent, name, EXEC, Some(3));
        nodes[argument].bounds = Some((min, i32::MAX));
        argument
    };
    match name {
        "schedule" => {
            let function = add(nodes, root, "function", 0, None);
            let id = add(nodes, function, "function", CUSTOM, Some(37));
            let time = add(nodes, id, "time", EXEC, Some(43));
            add(nodes, time, "append", EXEC, None);
            add(nodes, time, "replace", EXEC, None);
            let clear = add(nodes, root, "clear", 0, None);
            add(nodes, clear, "function", EXEC | CUSTOM, Some(36));
        }
        "return" => {
            int(nodes, root, "value", i32::MIN);
            add(nodes, root, "fail", EXEC, None);
            let run = add(nodes, root, "run", REDIRECT, None);
            nodes[run].redirect = Some(0);
        }
        "dialog" => {
            let show = add(nodes, root, "show", 0, None);
            let targets = add(nodes, show, "targets", 0, Some(6));
            add(nodes, targets, "dialog", EXEC, Some(58));
            let clear = add(nodes, root, "clear", 0, None);
            add(nodes, clear, "targets", EXEC, Some(6));
        }
        "fetchprofile" => {
            for (name, parser) in [("name", 5), ("id", 61), ("entity", 6)] {
                let branch = add(nodes, root, name, 0, None);
                add(nodes, branch, name, EXEC, Some(parser));
            }
        }
        "debug" | "perf" => {
            add(nodes, root, "start", EXEC, None);
            add(nodes, root, "stop", EXEC, None);
            if name == "debug" {
                let function = add(nodes, root, "function", RESTRICTED, None);
                add(nodes, function, "name", EXEC | CUSTOM, Some(37));
            }
        }
        "test" => {
            let run = add(nodes, root, "run", 0, None);
            let tests = add(nodes, run, "tests", EXEC | CUSTOM, Some(48));
            test_retry_nodes(nodes, tests, true);
            let multiple = add(nodes, root, "runmultiple", 0, None);
            let tests = add(nodes, multiple, "tests", EXEC | CUSTOM, Some(48));
            int(nodes, tests, "amount", i32::MIN);
            for action in ["runthese", "runclosest", "runthat"] {
                let branch = add(nodes, root, action, EXEC, None);
                test_retry_nodes(nodes, branch, false);
            }
            let failed = add(nodes, root, "runfailed", EXEC, None);
            let required = add(nodes, failed, "onlyRequiredTests", EXEC, Some(0));
            test_retry_nodes(nodes, failed, true);
            test_retry_nodes(nodes, required, true);
            for action in [
                "resetclosest",
                "resetthese",
                "resetthat",
                "clearthat",
                "clearthese",
                "stop",
                "runall",
            ] {
                add(nodes, root, action, EXEC, None);
            }
            let clear = add(nodes, root, "clearall", EXEC, None);
            int(nodes, clear, "radius", i32::MIN);
            let pos = add(nodes, root, "pos", EXEC, None);
            add(nodes, pos, "var", EXEC, Some(5));
            for action in ["locate", "verify"] {
                let branch = add(nodes, root, action, 0, None);
                add(nodes, branch, "tests", EXEC | CUSTOM, Some(48));
            }
            let create = add(nodes, root, "create", 0, None);
            let id = add(nodes, create, "id", EXEC, Some(36));
            let width = int(nodes, id, "width", i32::MIN);
            let height = int(nodes, width, "height", i32::MIN);
            nodes[height].flags &= !EXEC;
            int(nodes, height, "depth", i32::MIN);
        }
        _ => {}
    }
    true
}

fn test_retry_nodes(nodes: &mut Vec<Node<'_>>, parent: usize, configurable: bool) {
    let times = add(nodes, parent, "numberOfTimes", EXEC, Some(3));
    nodes[times].bounds = Some((0, i32::MAX));
    let until = add(nodes, times, "untilFailed", EXEC, Some(0));
    if configurable {
        let rotation = add(nodes, until, "rotationSteps", EXEC, Some(3));
        nodes[rotation].bounds = Some((i32::MIN, i32::MAX));
        let rows = add(nodes, rotation, "testsPerRow", EXEC, Some(3));
        nodes[rows].bounds = Some((i32::MIN, i32::MAX));
    }
}

fn place_child(nodes: &mut Vec<Node<'_>>, index: usize, parent: &str) {
    match (parent, nodes[index].name) {
        (_, "place") => {
            for branch in ["feature", "jigsaw", "structure", "template"] {
                add(nodes, index, branch, 0, None);
            }
        }
        ("place", "feature") => {
            add(nodes, index, "feature", EXEC, Some(59));
        }
        ("place", "jigsaw") => {
            add(nodes, index, "pool", 0, Some(47));
        }
        ("place", "structure") => {
            add(nodes, index, "structure", EXEC, Some(47));
        }
        ("place", "template") => {
            add(nodes, index, "template", EXEC | CUSTOM, Some(36));
        }
        (_, "pool") => {
            add(nodes, index, "target", 0, Some(36));
        }
        (_, "target") => {
            let child = add(nodes, index, "max_depth", EXEC, Some(3));
            nodes[child].bounds = Some((1, 20));
        }
        (_, "max_depth") => {
            add(nodes, index, "position", EXEC, Some(8));
        }
        (_, "feature" | "structure" | "template") => {
            add(nodes, index, "pos", EXEC, Some(8));
        }
        ("template", "pos") => {
            add(nodes, index, "rotation", EXEC, Some(50));
        }
        (_, "rotation") => {
            add(nodes, index, "mirror", EXEC, Some(49));
        }
        (_, "mirror") => {
            add(nodes, index, "integrity", EXEC, Some(1));
        }
        (_, "integrity") => {
            let child = add(nodes, index, "seed", EXEC, Some(3));
            nodes[child].bounds = Some((i32::MIN, i32::MAX));
        }
        (_, "seed") => {
            add(nodes, index, "strict", EXEC, None);
        }
        _ => {}
    }
}

fn sound_child(nodes: &mut Vec<Node<'_>>, index: usize, play: bool) {
    let key = nodes[index].name;
    let source = super::sound::SOURCES.contains(&key);
    match (play, key) {
        (true, "playsound") | (false, "*") => {
            add(nodes, index, "sound", EXEC | CUSTOM, Some(36));
        }
        (false, _) if source => {
            add(nodes, index, "sound", EXEC | CUSTOM, Some(36));
        }
        (true, "sound") | (false, "targets") => {
            if !play {
                add(nodes, index, "*", 0, None);
            }
            for channel in super::sound::SOURCES {
                add(nodes, index, channel, EXEC, None);
            }
        }
        (false, "stopsound") => {
            add(nodes, index, "targets", EXEC, Some(6));
        }
        (true, _) if source => {
            add(nodes, index, "targets", EXEC, Some(6));
        }
        (true, "targets") => {
            add(nodes, index, "pos", EXEC, Some(10));
        }
        (true, "pos") => {
            add(nodes, index, "volume", EXEC, Some(1));
        }
        (true, "volume") => {
            add(nodes, index, "pitch", EXEC, Some(1));
        }
        (true, "pitch") => {
            add(nodes, index, "minVolume", EXEC, Some(1));
        }
        _ => {}
    }
}

fn spread_child(nodes: &mut Vec<Node<'_>>, index: usize) {
    match nodes[index].name {
        "spreadplayers" => {
            add(nodes, index, "center", 0, Some(11));
        }
        "center" => {
            add(nodes, index, "spreadDistance", 0, Some(1));
        }
        "spreadDistance" => {
            add(nodes, index, "maxRange", 0, Some(1));
        }
        "maxRange" => {
            add(nodes, index, "respectTeams", 0, Some(0));
            add(nodes, index, "under", 0, None);
        }
        "under" => {
            let height = add(nodes, index, "maxHeight", 0, Some(3));
            nodes[height].bounds = Some((i32::MIN, i32::MAX));
        }
        "maxHeight" => {
            add(nodes, index, "respectTeams", 0, Some(0));
        }
        "respectTeams" => {
            add(nodes, index, "targets", EXEC, Some(6));
        }
        _ => {}
    }
}

fn effect_child(nodes: &mut Vec<Node<'_>>, index: usize) {
    let parent = nodes[index].parent;
    match nodes[index].name {
        "effect" if parent == 0 => {
            add(nodes, index, "clear", EXEC, None);
            add(nodes, index, "give", 0, None);
        }
        name @ ("clear" | "give") => {
            add(
                nodes,
                index,
                "targets",
                if name == "clear" { EXEC } else { 0 },
                Some(6),
            );
        }
        "targets" => {
            add(nodes, index, "effect", EXEC, Some(46));
        }
        "effect" if nodes[nodes[parent].parent].name == "give" => {
            let seconds = add(nodes, index, "seconds", EXEC, Some(3));
            nodes[seconds].bounds = Some((1, effect::MAX_SECONDS));
            add(nodes, index, "infinite", EXEC, None);
        }
        "seconds" | "infinite" => {
            let amplifier = add(nodes, index, "amplifier", EXEC, Some(3));
            nodes[amplifier].bounds = Some((0, i32::from(u8::MAX)));
        }
        "amplifier" => {
            add(nodes, index, "hideParticles", EXEC, Some(0));
        }
        _ => {}
    }
}

fn bossbar_child(nodes: &mut Vec<Node<'_>>, index: usize) {
    use crate::protocol::boss::{Color, Overlay};
    let parent = nodes[index].parent;
    let name = nodes[index].name;
    match (nodes[parent].name, name) {
        (_, "bossbar") => {
            for action in bossbar::ACTIONS {
                add(
                    nodes,
                    index,
                    action,
                    if action == "list" { EXEC } else { 0 },
                    None,
                );
            }
        }
        ("bossbar", "add" | "remove" | "set" | "get") => {
            let flags = match name {
                "add" => 0,
                "remove" => EXEC | CUSTOM,
                _ => CUSTOM,
            };
            add(nodes, index, "id", flags, Some(36));
        }
        ("add", "id") => {
            add(nodes, index, "name", EXEC, Some(18));
        }
        ("get", "id") => {
            for field in bossbar::QUERIES {
                add(nodes, index, field, EXEC, None);
            }
        }
        ("set", "id") => {
            for option in bossbar::OPTIONS {
                add(
                    nodes,
                    index,
                    option,
                    if option == "players" { EXEC } else { 0 },
                    None,
                );
            }
        }
        // The id argument and several option names recur in add and get.
        ("id", _) if nodes[nodes[parent].parent].name == "set" => match name {
            "name" => {
                add(nodes, index, name, EXEC, Some(18));
            }
            "color" => {
                for color in Color::ALL {
                    add(nodes, index, color.name(), EXEC, None);
                }
            }
            "style" => {
                for style in Overlay::ALL {
                    add(nodes, index, style.name(), EXEC, None);
                }
            }
            "value" | "max" => {
                let arg = add(nodes, index, name, EXEC, Some(3));
                nodes[arg].bounds = Some((i32::from(name == "max"), i32::MAX));
            }
            "visible" => {
                add(nodes, index, name, EXEC, Some(0));
            }
            "players" => {
                add(nodes, index, "targets", EXEC, Some(6));
            }
            _ => {}
        },
        _ => {}
    }
}

// Called as the breadth-first traversal reaches a child of the root
// literal "team" or of the argument "team" in its modify branch.
fn team_child(nodes: &mut Vec<Node<'_>>, index: usize) {
    match nodes[index].name {
        "list" | "remove" | "join" => {
            add(nodes, index, "team", EXEC, Some(33));
        }
        "add" => {
            add(nodes, index, "team", EXEC, Some(5));
        }
        "modify" => {
            add(nodes, index, "team", 0, Some(33));
        }
        "leave" => {
            add(nodes, index, "members", EXEC | CUSTOM, Some(31));
        }
        "displayName" | "prefix" | "suffix" => {
            let name = nodes[index].name;
            add(nodes, index, name, EXEC, Some(18));
        }
        "color" => {
            add(nodes, index, "reset", EXEC, None);
            add(nodes, index, "value", EXEC, Some(16));
        }
        "friendlyFire" | "seeFriendlyInvisibles" => {
            add(nodes, index, "allowed", EXEC, Some(0));
        }
        "nametagVisibility" | "deathMessageVisibility" => {
            for name in ["never", "hideForOtherTeams", "hideForOwnTeam", "always"] {
                add(nodes, index, name, EXEC, None);
            }
        }
        "collisionRule" => {
            for name in ["never", "pushOwnTeam", "pushOtherTeams", "always"] {
                add(nodes, index, name, EXEC, None);
            }
        }
        _ => {}
    }
}

// The two branches share action and argument names with other commands.
// Expand only the current level so packet indices retain Brigadier order.
fn scoreboard_child(nodes: &mut Vec<Node<'_>>, index: usize) {
    let parent = nodes[index].parent;
    let action = nodes[parent].name;
    match nodes[index].name {
        "scoreboard" => {
            add(nodes, index, "objectives", 0, None);
            add(nodes, index, "players", 0, None);
        }
        "objectives" | "players" => {
            let actions = if nodes[index].name == "objectives" {
                scoreboard::OBJECTIVES.as_slice()
            } else {
                scoreboard::PLAYERS.as_slice()
            };
            for &name in actions {
                add(
                    nodes,
                    index,
                    name,
                    if name == "list" { EXEC } else { 0 },
                    None,
                );
            }
        }
        name if action == "players" => {
            let arg = if matches!(name, "list" | "get") {
                "target"
            } else {
                "targets"
            };
            let flags = if matches!(name, "list" | "reset") {
                EXEC
            } else {
                0
            };
            add(nodes, index, arg, flags | CUSTOM, Some(31));
        }
        "add" => {
            add(nodes, index, "objective", 0, Some(5));
        }
        "remove" | "slot" => {
            add(nodes, index, "objective", EXEC, Some(24));
        }
        "setdisplay" => {
            add(nodes, index, "slot", EXEC, Some(30));
        }
        "targets" if action == "operation" => {
            add(nodes, index, "targetObjective", 0, Some(24));
        }
        "targetObjective" => {
            add(nodes, index, "operation", 0, Some(26));
        }
        "operation" => {
            add(nodes, index, "source", CUSTOM, Some(31));
        }
        "source" => {
            add(nodes, index, "sourceObjective", EXEC, Some(24));
        }
        "target" | "targets" if action != "list" => {
            let flags = match action {
                "get" | "reset" => EXEC,
                "enable" => EXEC | CUSTOM,
                _ => 0,
            };
            add(nodes, index, "objective", flags, Some(24));
        }
        "objective" if action == "add" => {
            add(nodes, index, "criteria", EXEC, Some(25));
        }
        "criteria" => {
            add(nodes, index, "displayName", EXEC, Some(18));
        }
        "objective" if nodes[index].flags & EXEC == 0 => {
            let min = if nodes[nodes[parent].parent].name == "set" {
                i32::MIN
            } else {
                0
            };
            let score = add(nodes, index, "score", EXEC, Some(3));
            nodes[score].bounds = Some((min, i32::MAX));
        }
        _ => {}
    }
}

fn attribute_child(nodes: &mut Vec<Node<'_>>, index: usize) {
    let parent = nodes[nodes[index].parent].name;
    match (nodes[index].name, parent) {
        ("attribute", "") => {
            add(nodes, index, "target", 0, Some(6));
        }
        ("target", _) => {
            add(nodes, index, "attribute", 0, Some(46));
        }
        ("attribute", "target") => {
            add(nodes, index, "get", EXEC, None);
            add(nodes, index, "base", 0, None);
            add(nodes, index, "modifier", 0, None);
        }
        ("base", _) => {
            add(nodes, index, "set", 0, None);
            add(nodes, index, "get", EXEC, None);
            add(nodes, index, "reset", EXEC, None);
        }
        ("set", _) => {
            add(nodes, index, "value", EXEC, Some(2));
        }
        ("modifier", _) => {
            for name in ["add", "remove", "value"] {
                add(nodes, index, name, 0, None);
            }
        }
        ("value", "modifier") => {
            add(nodes, index, "get", 0, None);
        }
        ("add", _) => {
            add(nodes, index, "id", 0, Some(36));
        }
        ("remove", _) | ("get", "value") => {
            add(nodes, index, "id", EXEC | CUSTOM, Some(36));
        }
        ("id", "add") => {
            add(nodes, index, "value", 0, Some(2));
        }
        ("value", "id") => {
            for name in crate::attributes::OPERATIONS {
                add(nodes, index, name, EXEC, None);
            }
        }
        ("id", "get") | ("get", _) => {
            add(nodes, index, "scale", EXEC, Some(2));
        }
        _ => {}
    }
}

fn loot_child(nodes: &mut Vec<Node<'_>>, index: usize) {
    let name = nodes[index].name;
    let parent = nodes[nodes[index].parent].name;
    match (name, parent) {
        ("loot", "") => {
            for dest in super::loot::DESTINATIONS {
                add(nodes, index, dest, 0, None);
            }
        }
        ("replace", _) => {
            add(nodes, index, "entity", 0, None);
            add(nodes, index, "block", 0, None);
        }
        ("entity", _) => {
            add(nodes, index, "entities", 0, Some(6));
        }
        ("block" | "insert" | "spawn", _) => {
            add(
                nodes,
                index,
                "targetPos",
                0,
                Some(if name == "spawn" { 10 } else { 8 }),
            );
        }
        ("give", _) => {
            add(nodes, index, "players", 0, Some(6));
        }
        ("entities", _) | ("targetPos", "block") => {
            add(nodes, index, "slot", 0, Some(34));
        }
        ("players" | "targetPos" | "slot" | "count", _) => {
            for kind in super::loot::SOURCES {
                add(nodes, index, kind, 0, None);
            }
            if name == "slot" {
                let n = add(nodes, index, "count", 0, Some(3));
                nodes[n].bounds = Some((0, i32::MAX));
            }
        }
        ("kill", _) => {
            add(nodes, index, "target", EXEC, Some(6));
        }
        ("fish" | "loot", _) => {
            add(
                nodes,
                index,
                "loot_table",
                if name == "loot" { EXEC } else { 0 },
                Some(52),
            );
        }
        ("loot_table", "fish") | ("mine", _) => {
            add(nodes, index, "pos", EXEC, Some(8));
        }
        ("pos", _) => {
            add(nodes, index, "tool", EXEC, Some(14));
            add(nodes, index, "mainhand", EXEC, None);
            add(nodes, index, "offhand", EXEC, None);
        }
        _ => {}
    }
}

fn item_child(nodes: &mut Vec<Node<'_>>, index: usize) {
    let parent = nodes[index].parent;
    match (nodes[index].name, nodes[parent].name) {
        ("item", "") => {
            for name in super::item::ACTIONS {
                add(nodes, index, name, 0, None);
            }
        }
        ("replace" | "fill" | "override" | "modify" | "from", _) => {
            add(nodes, index, "entity", 0, None);
            add(nodes, index, "block", 0, None);
        }
        (access @ ("entity" | "block"), action) => {
            let name = if action == "from" { "source" } else { "target" };
            add(
                nodes,
                index,
                name,
                0,
                Some(if access == "entity" { 6 } else { 8 }),
            );
        }
        ("target", _) => {
            add(nodes, index, "slots", 0, Some(57));
        }
        ("source", _) => {
            add(nodes, index, "sourceSlots", EXEC, Some(57));
        }
        ("sourceSlots", _) => {
            add(nodes, index, "modifier", EXEC, Some(54));
        }
        ("slots", _) => {
            if nodes[nodes[nodes[parent].parent].parent].name == "modify" {
                add(nodes, index, "modifier", EXEC, Some(54));
            } else {
                add(nodes, index, "from", 0, None);
                add(nodes, index, "with", 0, None);
            }
        }
        ("with", _) => {
            add(nodes, index, "item", EXEC, Some(14));
        }
        ("item", "with") => {
            let count = add(nodes, index, "count", EXEC, Some(3));
            nodes[count].bounds = Some((1, 99));
        }
        _ => {}
    }
}

fn data_child(nodes: &mut Vec<Node<'_>>, index: usize) {
    let parent = nodes[index].parent;
    match nodes[index].name {
        "data" => {
            for action in ["merge", "get", "remove", "modify"] {
                add(nodes, index, action, 0, None);
            }
        }
        "merge" | "remove" | "modify" | "get" if nodes[parent].name == "data" => {
            add(nodes, index, "entity", 0, None);
            add(nodes, index, "block", 0, None);
            add(nodes, index, "storage", 0, None);
        }
        "storage" | "entity" | "block" => {
            let action = nodes[parent].name;
            let source = matches!(action, "from" | "string");
            let name = if source { "source" } else { "target" };
            let flags = if source || action == "get" { EXEC } else { 0 };
            if nodes[index].name == "entity" {
                add(nodes, index, name, flags, Some(6));
            } else if nodes[index].name == "block" {
                add(nodes, index, name, flags, Some(8));
            } else {
                add(nodes, index, name, flags | CUSTOM, Some(36));
            }
        }
        "target" => match nodes[nodes[parent].parent].name {
            "merge" => {
                add(nodes, index, "nbt", EXEC, Some(21));
            }
            "get" | "remove" => {
                add(nodes, index, "path", EXEC, Some(23));
            }
            "modify" => {
                add(nodes, index, "targetPath", 0, Some(23));
            }
            _ => {}
        },
        "path" if nodes[nodes[nodes[parent].parent].parent].name == "get" => {
            add(nodes, index, "scale", EXEC, Some(2));
        }
        "targetPath" => {
            for op in ["insert", "prepend", "append", "set", "merge"] {
                add(nodes, index, op, 0, None);
            }
        }
        "insert" => {
            let i = add(nodes, index, "index", 0, Some(3));
            nodes[i].bounds = Some((i32::MIN, i32::MAX));
        }
        "index" | "prepend" | "append" | "set" | "merge" => {
            add(nodes, index, "from", 0, None);
            add(nodes, index, "string", 0, None);
            add(nodes, index, "value", 0, None);
        }
        "from" | "string" => {
            add(nodes, index, "entity", 0, None);
            add(nodes, index, "block", 0, None);
            add(nodes, index, "storage", 0, None);
        }
        "source" => {
            add(nodes, index, "sourcePath", EXEC, Some(23));
        }
        "sourcePath" if nodes[nodes[nodes[parent].parent].parent].name == "string" => {
            let start = add(nodes, index, "start", EXEC, Some(3));
            nodes[start].bounds = Some((i32::MIN, i32::MAX));
        }
        "start" => {
            let end = add(nodes, index, "end", EXEC, Some(3));
            nodes[end].bounds = Some((i32::MIN, i32::MAX));
        }
        "value" if nodes[index].parser.is_none() => {
            add(nodes, index, "value", EXEC, Some(22));
        }
        _ => {}
    }
}

fn clone_child(nodes: &mut Vec<Node<'_>>, index: usize) {
    match nodes[index].name {
        "clone" | "sourceDimension" => {
            add(nodes, index, "begin", 0, Some(8));
            if nodes[index].name == "clone" {
                add(nodes, index, "from", 0, None);
            }
        }
        "from" => {
            add(nodes, index, "sourceDimension", 0, Some(41));
        }
        "begin" => {
            add(nodes, index, "end", 0, Some(8));
        }
        "end" | "targetDimension" => {
            add(nodes, index, "destination", EXEC, Some(8));
            if nodes[index].name == "end" {
                add(nodes, index, "to", 0, None);
            }
        }
        "to" => {
            add(nodes, index, "targetDimension", 0, Some(41));
        }
        "destination" | "strict" => {
            add(nodes, index, "replace", EXEC, None);
            add(nodes, index, "masked", EXEC, None);
            add(nodes, index, "filtered", 0, None);
            if nodes[index].name == "destination" {
                add(nodes, index, "strict", EXEC, None);
            }
        }
        "filtered" => {
            add(nodes, index, "filter", EXEC, Some(13));
        }
        "filter" | "replace" | "masked" => {
            for mode in ["force", "move", "normal"] {
                add(nodes, index, mode, EXEC, None);
            }
        }
        _ => {}
    }
}

fn execute_branch(nodes: &mut Vec<Node<'_>>, root: usize) {
    let run = add(nodes, root, "run", REDIRECT, None);
    nodes[run].redirect = Some(0);
    let redirect = |nodes: &mut Vec<Node<'_>>, parent, name: &'static str, parser, flags| {
        let node = add(nodes, parent, name, REDIRECT | flags, parser);
        nodes[node].redirect = Some(root);
    };
    for name in ["as", "at"] {
        let step = add(nodes, root, name, 0, None);
        redirect(nodes, step, "targets", Some(6), 0);
    }
    for (name, arg, parser) in [
        ("in", "dimension", 41),
        ("positioned", "pos", 10),
        ("rotated", "rot", 29),
        ("align", "axes", 32),
        ("anchored", "anchor", 38),
        ("facing", "pos", 10),
    ] {
        let step = add(nodes, root, name, 0, None);
        redirect(nodes, step, arg, Some(parser), 0);
        if matches!(name, "positioned" | "rotated") {
            let as_ = add(nodes, step, "as", 0, None);
            redirect(nodes, as_, "targets", Some(6), 0);
        }
        if name == "positioned" {
            let over = add(nodes, step, "over", 0, None);
            redirect(nodes, over, "heightmap", Some(51), 0);
        }
        if name == "facing" {
            let entity = add(nodes, step, "entity", 0, None);
            let target = add(nodes, entity, "targets", 0, Some(6));
            redirect(nodes, target, "anchor", Some(38), 0);
        }
    }
    let summon = add(nodes, root, "summon", 0, None);
    redirect(nodes, summon, "entity", Some(46), 0);
    let on = add(nodes, root, "on", 0, None);
    for &(name, _) in super::execute::RELATIONS {
        redirect(nodes, on, name, None, 0);
    }
    let store = add(nodes, root, "store", 0, None);
    for mode in ["result", "success"] {
        let mode = add(nodes, store, mode, 0, None);
        let score = add(nodes, mode, "score", 0, None);
        let holder = add(nodes, score, "targets", CUSTOM, Some(31));
        redirect(nodes, holder, "objective", Some(24), 0);
        let bossbar = add(nodes, mode, "bossbar", 0, None);
        let id = add(nodes, bossbar, "id", CUSTOM, Some(36));
        redirect(nodes, id, "value", None, 0);
        redirect(nodes, id, "max", None, 0);
        for (name, argument, parser, flags) in [
            ("block", "targetPos", 8, 0),
            ("entity", "target", 6, 0),
            ("storage", "target", 36, CUSTOM),
        ] {
            let destination = add(nodes, mode, name, 0, None);
            let target = add(nodes, destination, argument, flags, Some(parser));
            let path = add(nodes, target, "path", 0, Some(23));
            for &number in super::execute::StoreNumber::NAMES {
                let number = add(nodes, path, number, 0, None);
                redirect(nodes, number, "scale", Some(2), 0);
            }
        }
    }
    for name in ["if", "unless"] {
        let condition = add(nodes, root, name, 0, None);
        let block = add(nodes, condition, "block", 0, None);
        let pos = add(nodes, block, "pos", 0, Some(8));
        redirect(nodes, pos, "block", Some(13), EXEC);
        let loaded = add(nodes, condition, "loaded", 0, None);
        redirect(nodes, loaded, "pos", Some(8), EXEC);
        let biome = add(nodes, condition, "biome", 0, None);
        let biome_pos = add(nodes, biome, "pos", 0, Some(8));
        redirect(nodes, biome_pos, "biome", Some(44), EXEC);
        let predicate = add(nodes, condition, "predicate", 0, None);
        redirect(nodes, predicate, "predicate", Some(53), EXEC);
        let items = add(nodes, condition, "items", 0, None);
        let items_entity = add(nodes, items, "entity", 0, None);
        let holders = add(nodes, items_entity, "entities", 0, Some(6));
        let items_block = add(nodes, items, "block", 0, None);
        let holder_pos = add(nodes, items_block, "pos", 0, Some(8));
        for holder in [holders, holder_pos] {
            let slots = add(nodes, holder, "slots", 0, Some(35));
            redirect(nodes, slots, "item_predicate", Some(15), EXEC);
        }
        let entity = add(nodes, condition, "entity", 0, None);
        redirect(nodes, entity, "entities", Some(6), EXEC);
        let dimension = add(nodes, condition, "dimension", 0, None);
        redirect(nodes, dimension, "dimension", Some(41), EXEC);
        let stopwatch = add(nodes, condition, "stopwatch", 0, None);
        let id = add(nodes, stopwatch, "id", 0, Some(36));
        redirect(nodes, id, "range", Some(40), EXEC);
        let score = add(nodes, condition, "score", 0, None);
        let holder = add(nodes, score, "target", CUSTOM, Some(31));
        let objective = add(nodes, holder, "targetObjective", 0, Some(24));
        for op in ["<", "<=", "=", ">=", ">"] {
            let comparison = add(nodes, objective, op, 0, None);
            let source = add(nodes, comparison, "source", CUSTOM, Some(31));
            redirect(nodes, source, "sourceObjective", Some(24), EXEC);
        }
        let matches = add(nodes, objective, "matches", 0, None);
        redirect(nodes, matches, "range", Some(39), EXEC);
    }
}

fn teleport_branch(nodes: &mut Vec<Node<'_>>, root: usize) {
    let direct = add(nodes, root, "location", EXEC, Some(10));
    add(nodes, root, "destination", EXEC, Some(6));
    let targets = add(nodes, root, "targets", 0, Some(6));
    let explicit = add(nodes, targets, "location", EXEC, Some(10));
    add(nodes, targets, "destination", EXEC, Some(6));
    for location in [direct, explicit] {
        add(nodes, location, "rotation", EXEC, Some(29));
        let facing = add(nodes, location, "facing", 0, None);
        let entity = add(nodes, facing, "entity", 0, None);
        let target = add(nodes, entity, "facingEntity", EXEC, Some(6));
        add(nodes, target, "facingAnchor", EXEC, Some(38));
        add(nodes, facing, "facingLocation", EXEC, Some(10));
    }
}

impl CommandSet {
    /// Payload for play packet 16, excluding ID, framing and compression.
    pub fn tree(self) -> Vec<u8> {
        self.tree_with_plugins(&[])
    }

    /// Additional permitted Bukkit labels accept no arguments or a greedy
    /// string. The plugin's own completer supplies argument suggestions.
    pub fn tree_with_plugins(self, labels: &[String]) -> Vec<u8> {
        let aliases: Vec<_> = ROOTS.iter()
            .filter(|name| !name.contains(':') && self.root_kind(name).is_some())
            .map(|name| format!("minecraft:{name}"))
            .collect();
        let nodes = self.nodes(labels, &aliases);
        Self::encode_tree(&nodes)
    }

    pub(crate) fn contextual_usage(self, path: &str) -> Option<String> {
        let nodes = self.nodes(&[], &[]);
        let mut words = path.split_ascii_whitespace();
        let root = words.next()?;
        let canonical = root.strip_prefix("minecraft:").unwrap_or(root);
        let mut node = *nodes[0].children.iter().find(|&&id| nodes[id].name == canonical)?;
        let mut prefix = format!("/{root}");
        for word in words {
            let parent = nodes[node].redirect.unwrap_or(node);
            node = *nodes[parent].children.iter().find(|&&id| {
                nodes[id].parser.is_none() && nodes[id].name == word
            })?;
            prefix.push(' ');
            prefix.push_str(word);
        }
        let parent = nodes[node].redirect.unwrap_or(node);
        let mut usage = Vec::new();
        if nodes[node].flags & EXEC != 0 {
            usage.push(prefix.clone());
        }
        for &child in &nodes[parent].children {
            let child = &nodes[child];
            usage.push(if child.parser.is_some() {
                format!("{prefix} <{}>", child.name)
            } else {
                format!("{prefix} {}", child.name)
            });
        }
        (!usage.is_empty()).then(|| usage.join("\n"))
    }

    fn nodes<'a>(self, labels: &'a [String], aliases: &'a [String]) -> Vec<Node<'a>> {
        let mut nodes = vec![Node::default()];
        let mut message = None;
        let mut team_message = None;
        let mut teleport = None;
        let mut experience_root = None;
        for &name in ROOTS.iter().filter(|&&name| self.root_kind(name).is_some()) {
            let flags = match name {
                "list" | "help" | "spawn" => EXEC,
                "msg" | "me" | "teammsg" | "trigger" => 0,
                "tell" | "w" | "tm" => REDIRECT,
                "banlist" | "kill" | "spectate" | "swing" | "clear" | "difficulty" | "seed"
                | "spawnpoint" | "setworldspawn" => EXEC | RESTRICTED,
                "stop" | "save-on" | "save-off" | "save-all" | "version" | "reload" => {
                    EXEC | RESTRICTED
                }
                "tp" | "xp" => REDIRECT | RESTRICTED,
                _ => RESTRICTED,
            };
            let i = add(&mut nodes, 0, name, flags, None);
            match name {
                "msg" => message = Some(i),
                "teammsg" => team_message = Some(i),
                "tm" => nodes[i].redirect = team_message,
                "tell" | "w" => nodes[i].redirect = message,
                "teleport" => teleport = Some(i),
                "tp" => nodes[i].redirect = teleport,
                "experience" => experience_root = Some(i),
                "xp" => nodes[i].redirect = experience_root,
                _ => {}
            }
        }

        let first_plugin = nodes.len();
        for name in self.plugin_roots(labels) {
            add(&mut nodes, 0, name, EXEC, None);
        }
        let after_plugins = nodes.len();
        let mut index = 1;
        while index < nodes.len() {
            if (first_plugin..after_plugins).contains(&index) {
                add(&mut nodes, index, "args", EXEC | CUSTOM, Some(5));
                index += 1;
                continue;
            }
            match nodes[nodes[index].root].name {
                "time" => {
                    time_child(&mut nodes, index, self);
                    index += 1;
                    continue;
                }
                "execute" | "teleport" | "setblock" => {
                    if nodes[index].root == index {
                        match nodes[index].name {
                            "execute" => execute_branch(&mut nodes, index),
                            "teleport" => teleport_branch(&mut nodes, index),
                            "setblock" => {
                                let pos = add(&mut nodes, index, "pos", 0, Some(8));
                                let block = add(&mut nodes, pos, "block", EXEC, Some(12));
                                for mode in ["replace", "destroy", "keep", "strict"] {
                                    add(&mut nodes, block, mode, EXEC, None);
                                }
                            }
                            _ => unreachable!(),
                        }
                    }
                    index += 1;
                    continue;
                }
                _ => {}
            }
            if vanilla_branch(&mut nodes, index) {
                index += 1;
                continue;
            }
            let parent = nodes[nodes[index].parent].name;
            match nodes[index].name {
                "function" if nodes[index].parent == 0 => {
                    let name = add(&mut nodes, index, "name", EXEC | CUSTOM, Some(37));
                    add(&mut nodes, name, "arguments", EXEC, Some(21));
                    let with = add(&mut nodes, name, "with", 0, None);
                    add(&mut nodes, with, "arguments", EXEC, Some(21));
                    let storage = add(&mut nodes, with, "storage", 0, None);
                    let source = add(&mut nodes, storage, "source", EXEC | CUSTOM, Some(36));
                    add(&mut nodes, source, "path", EXEC, Some(23));
                }
                "datapack" if nodes[index].parent == 0 => {
                    let list = add(&mut nodes, index, "list", EXEC, None);
                    add(&mut nodes, list, "enabled", EXEC, None);
                    if !self.contains(CommandKind::Reload) {
                        index += 1;
                        continue;
                    }
                    add(&mut nodes, list, "available", EXEC, None);
                    let enable = add(&mut nodes, index, "enable", 0, None);
                    let pack = add(&mut nodes, enable, "pack", EXEC | CUSTOM, Some(5));
                    for position in ["first", "last"] {
                        add(&mut nodes, pack, position, EXEC, None);
                    }
                    for position in ["before", "after"] {
                        let relative = add(&mut nodes, pack, position, 0, None);
                        add(&mut nodes, relative, "relative", EXEC | CUSTOM, Some(5));
                    }
                    let disable = add(&mut nodes, index, "disable", 0, None);
                    add(&mut nodes, disable, "pack", EXEC | CUSTOM, Some(5));
                }
                "save-all" if nodes[index].parent == 0 => {
                    add(&mut nodes, index, "flush", EXEC, None);
                }
                "setidletimeout" if nodes[index].parent == 0 => {
                    let arg = add(&mut nodes, index, "minutes", EXEC, Some(3));
                    nodes[arg].bounds = Some((0, i32::MAX));
                }
                _ if matches!(
                    nodes[nodes[index].root].name,
                    "op" | "deop"
                        | "kick"
                        | "ban"
                        | "banlist"
                        | "ban-ip"
                        | "pardon-ip"
                        | "pardon"
                        | "transfer"
                        | "whitelist"
                ) =>
                {
                    match nodes[index].name {
                        "op" | "deop" | "ban" | "pardon" | "add" | "remove" => {
                            add(&mut nodes, index, "targets", EXEC | CUSTOM, Some(7));
                        }
                        "kick" => {
                            add(&mut nodes, index, "targets", EXEC | CUSTOM, Some(6));
                        }
                        "targets" if matches!(parent, "kick" | "ban") => {
                            add(&mut nodes, index, "reason", EXEC, Some(20));
                        }
                        "banlist" => {
                            add(&mut nodes, index, "players", EXEC, None);
                            add(&mut nodes, index, "ips", EXEC, None);
                        }
                        "ban-ip" | "pardon-ip" => {
                            add(&mut nodes, index, "target", EXEC | CUSTOM, Some(5));
                        }
                        "target" if parent == "ban-ip" => {
                            add(&mut nodes, index, "reason", EXEC, Some(20));
                        }
                        "whitelist" => {
                            for verb in ["on", "off", "list", "reload"] {
                                add(&mut nodes, index, verb, EXEC, None);
                            }
                            for verb in ["add", "remove"] {
                                add(&mut nodes, index, verb, 0, None);
                            }
                        }
                        "transfer" => {
                            add(&mut nodes, index, "hostname", EXEC, Some(5));
                        }
                        "hostname" => {
                            let child = add(&mut nodes, index, "port", EXEC, Some(3));
                            nodes[child].bounds = Some((1, 65535));
                        }
                        "port" => {
                            add(&mut nodes, index, "players", EXEC | CUSTOM, Some(6));
                        }
                        _ => {}
                    }
                }
                _ if nodes[nodes[index].root].name == "place" => {
                    place_child(&mut nodes, index, parent)
                }
                _ if nodes[nodes[index].root].name == "particle" => match nodes[index].name {
                    "particle" => {
                        add(&mut nodes, index, "name", EXEC | CUSTOM, Some(27));
                    }
                    "name" => {
                        add(&mut nodes, index, "pos", EXEC, Some(10));
                    }
                    "pos" => {
                        add(&mut nodes, index, "delta", 0, Some(10));
                    }
                    "delta" => {
                        add(&mut nodes, index, "speed", 0, Some(1));
                    }
                    "speed" => {
                        let child = add(&mut nodes, index, "count", EXEC, Some(3));
                        nodes[child].bounds = Some((0, i32::MAX));
                    }
                    "count" => {
                        add(&mut nodes, index, "force", EXEC, None);
                        add(&mut nodes, index, "normal", EXEC, None);
                    }
                    "force" | "normal" => {
                        add(&mut nodes, index, "viewers", EXEC, Some(6));
                    }
                    _ => {}
                },
                _ if nodes[nodes[index].root].name == "random" => {
                    let named = self.contains(if parent == "roll" {
                        CommandKind::RandomRoll
                    } else {
                        CommandKind::RandomValue
                    });
                    match nodes[index].name {
                        "random" => {
                            add(&mut nodes, index, "value", 0, None);
                            add(&mut nodes, index, "roll", 0, None);
                            if self.contains(CommandKind::RandomReset) {
                                add(&mut nodes, index, "reset", 0, None);
                            }
                        }
                        "value" | "roll" => {
                            add(&mut nodes, index, "range", EXEC, Some(39));
                        }
                        "range" if named => {
                            add(&mut nodes, index, "sequence", EXEC | CUSTOM, Some(36));
                        }
                        "reset" => {
                            add(&mut nodes, index, "*", EXEC, None);
                            add(&mut nodes, index, "sequence", EXEC | CUSTOM, Some(36));
                        }
                        "*" | "sequence" if parent == "reset" => {
                            let seed = add(&mut nodes, index, "seed", EXEC, Some(3));
                            nodes[seed].bounds = Some((i32::MIN, i32::MAX));
                        }
                        "seed" => {
                            add(&mut nodes, index, "includeWorldSeed", EXEC, Some(0));
                        }
                        "includeWorldSeed" => {
                            add(&mut nodes, index, "includeSequenceId", EXEC, Some(0));
                        }
                        _ => {}
                    }
                }
                _ if nodes[nodes[index].root].name == "worldborder" => match nodes[index].name {
                    "worldborder" => {
                        for name in ["add", "set", "center", "damage", "get", "warning"] {
                            add(
                                &mut nodes,
                                index,
                                name,
                                if name == "get" { EXEC } else { 0 },
                                None,
                            );
                        }
                    }
                    "set" | "add" => {
                        add(&mut nodes, index, "distance", EXEC, Some(2));
                    }
                    "distance" if matches!(parent, "set" | "add") => {
                        add(&mut nodes, index, "time", EXEC, Some(43));
                    }
                    "center" => {
                        add(&mut nodes, index, "pos", EXEC, Some(11));
                    }
                    "damage" => {
                        add(&mut nodes, index, "amount", 0, None);
                        add(&mut nodes, index, "buffer", 0, None);
                    }
                    "amount" => {
                        add(&mut nodes, index, "damagePerBlock", EXEC, Some(1));
                    }
                    "buffer" => {
                        add(&mut nodes, index, "distance", EXEC, Some(1));
                    }
                    "warning" => {
                        add(&mut nodes, index, "distance", 0, None);
                        add(&mut nodes, index, "time", 0, None);
                    }
                    "distance" if parent == "warning" => {
                        let child = add(&mut nodes, index, "distance", EXEC, Some(3));
                        nodes[child].bounds = Some((0, i32::MAX));
                    }
                    "time" if parent == "warning" => {
                        add(&mut nodes, index, "time", EXEC, Some(43));
                    }
                    _ => {}
                },
                _ if nodes[nodes[index].root].name == "tag" => match nodes[index].name {
                    "tag" => {
                        add(&mut nodes, index, "targets", 0, Some(6));
                    }
                    "targets" => {
                        add(&mut nodes, index, "add", 0, None);
                        add(&mut nodes, index, "remove", 0, None);
                        add(&mut nodes, index, "list", EXEC, None);
                    }
                    "add" => {
                        add(&mut nodes, index, "name", EXEC, Some(5));
                    }
                    "remove" => {
                        add(&mut nodes, index, "name", EXEC | CUSTOM, Some(5));
                    }
                    _ => {}
                },
                _ if nodes[nodes[index].root].name == "kill" => {
                    if nodes[index].name == "kill" {
                        add(&mut nodes, index, "targets", EXEC, Some(6));
                    }
                }
                _ if nodes[nodes[index].root].name == "posteffect" => match nodes[index].name {
                    "posteffect" if index == nodes[index].root => {
                        for name in ["add", "clear", "list", "remove"] {
                            add(&mut nodes, index, name, 0, None);
                        }
                    }
                    "add" | "remove" => {
                        add(&mut nodes, index, "targets", 0, Some(6));
                    }
                    "clear" => {
                        add(&mut nodes, index, "targets", EXEC, Some(6));
                    }
                    "list" => {
                        add(&mut nodes, index, "target", EXEC, Some(6));
                    }
                    "targets" if parent != "clear" => {
                        add(&mut nodes, index, "posteffect", EXEC | CUSTOM, Some(36));
                    }
                    _ => {}
                },
                _ if nodes[nodes[index].root].name == "waypoint" => match nodes[index].name {
                    "waypoint" if index == nodes[index].root => {
                        add(&mut nodes, index, "list", EXEC, None);
                        add(&mut nodes, index, "modify", 0, None);
                    }
                    "modify" => {
                        add(&mut nodes, index, "waypoint", 0, Some(6));
                    }
                    "waypoint" => {
                        add(&mut nodes, index, "color", 0, None);
                        add(&mut nodes, index, "style", 0, None);
                    }
                    "color" if parent == "waypoint" => {
                        add(&mut nodes, index, "color", EXEC, Some(16));
                        add(&mut nodes, index, "hex", 0, None);
                        add(&mut nodes, index, "reset", EXEC, None);
                    }
                    "hex" => {
                        add(&mut nodes, index, "color", EXEC, Some(17));
                    }
                    "style" if parent == "waypoint" => {
                        add(&mut nodes, index, "reset", EXEC, None);
                        add(&mut nodes, index, "set", 0, None);
                    }
                    "set" => {
                        add(&mut nodes, index, "style", EXEC, Some(36));
                    }
                    _ => {}
                },
                _ if nodes[nodes[index].root].name == "ride" => match nodes[index].name {
                    "ride" => {
                        add(&mut nodes, index, "target", 0, Some(6));
                    }
                    "target" => {
                        add(&mut nodes, index, "mount", 0, None);
                        add(&mut nodes, index, "dismount", EXEC, None);
                    }
                    "mount" => {
                        add(&mut nodes, index, "vehicle", EXEC, Some(6));
                    }
                    _ => {}
                },
                _ if nodes[nodes[index].root].name == "rotate" => match nodes[index].name {
                    "rotate" => {
                        add(&mut nodes, index, "target", 0, Some(6));
                    }
                    "target" => {
                        add(&mut nodes, index, "rotation", EXEC, Some(29));
                        add(&mut nodes, index, "facing", 0, None);
                    }
                    "facing" => {
                        add(&mut nodes, index, "entity", 0, None);
                        add(&mut nodes, index, "facingLocation", EXEC, Some(10));
                    }
                    "entity" => {
                        add(&mut nodes, index, "facingEntity", EXEC, Some(6));
                    }
                    "facingEntity" => {
                        add(&mut nodes, index, "facingAnchor", EXEC, Some(38));
                    }
                    _ => {}
                },
                _ if nodes[nodes[index].root].name == "spectate" => match nodes[index].name {
                    "spectate" => {
                        add(&mut nodes, index, "target", EXEC, Some(6));
                    }
                    "target" => {
                        add(&mut nodes, index, "player", EXEC, Some(6));
                    }
                    _ => {}
                },
                _ if nodes[nodes[index].root].name == "swing" => match nodes[index].name {
                    "swing" => {
                        add(&mut nodes, index, "targets", EXEC, Some(6));
                    }
                    "targets" => {
                        add(&mut nodes, index, "mainhand", EXEC, None);
                        add(&mut nodes, index, "offhand", EXEC, None);
                    }
                    "mainhand" | "offhand" => {
                        add(&mut nodes, index, "animation", EXEC, Some(60));
                    }
                    "animation" => {
                        let ticks = add(&mut nodes, index, "duration", EXEC, Some(43));
                        nodes[ticks].bounds = Some((1, i32::MAX));
                    }
                    _ => {}
                },
                _ if nodes[nodes[index].root].name == "damage" => match nodes[index].name {
                    "damage" => {
                        add(&mut nodes, index, "target", 0, Some(6));
                    }
                    "target" => {
                        add(&mut nodes, index, "amount", EXEC, Some(1));
                    }
                    "amount" => {
                        add(&mut nodes, index, "damageType", EXEC, Some(46));
                    }
                    "damageType" => {
                        add(&mut nodes, index, "at", 0, None);
                        add(&mut nodes, index, "by", 0, None);
                    }
                    "at" => {
                        add(&mut nodes, index, "location", EXEC, Some(10));
                    }
                    "by" => {
                        add(&mut nodes, index, "entity", EXEC, Some(6));
                    }
                    "entity" => {
                        add(&mut nodes, index, "from", 0, None);
                    }
                    "from" => {
                        add(&mut nodes, index, "cause", EXEC, Some(6));
                    }
                    _ => {}
                },
                // CanvasCommands.build constructs all three branches independently.
                _ if matches!(
                    nodes[nodes[index].root].name,
                    "canvas"
                        | "canvas:regionbar"
                        | "regionbar"
                        | "mobcaps"
                        | "canvas:mobcaps"
                        | "setmaxplayers"
                        | "canvas:setmaxplayers"
                        | "worlddistance"
                        | "canvas:worlddistance"
                        | "canvas:tick"
                        | "tick"
                ) =>
                {
                    match nodes[index].name {
                        "canvas" => {
                            for (name, kind, _) in super::canvas::ROOTS {
                                if self.contains(kind) {
                                    let flags = if matches!(name, "reload" | "help") {
                                        EXEC
                                    } else {
                                        0
                                    };
                                    add(&mut nodes, index, name, RESTRICTED | flags, None);
                                }
                            }
                        }
                        "tick" | "canvas:tick" => {
                            for verb in ["rate", "sprint", "walk", "pause", "play"] {
                                add(&mut nodes, index, verb, 0, None);
                            }
                            for verb in ["query", "freeze", "unsuspend", "step"] {
                                add(&mut nodes, index, verb, EXEC, None);
                            }
                        }
                        "rate" if matches!(parent, "tick" | "canvas:tick") => {
                            add(&mut nodes, index, "rate", EXEC, Some(1));
                        }
                        "sprint" => {
                            add(&mut nodes, index, "ticks", 0, Some(4));
                        }
                        "step" => {
                            let ticks = add(&mut nodes, index, "stepTicks", EXEC, Some(3));
                            nodes[ticks].bounds = Some((1, 100_000));
                            add(&mut nodes, index, "stop", EXEC, None);
                        }
                        "ticks" | "stepTicks" | "stop" | "walk" | "pause" | "play"
                        | "query" | "freeze" | "unsuspend" => {
                            add(&mut nodes, index, "handle", EXEC | CUSTOM, Some(5));
                        }
                        "mobcaps" | "canvas:mobcaps" => {
                            for verb in ["get", "set", "reset"] {
                                add(&mut nodes, index, verb, 0, None);
                            }
                        }
                        "get" | "set" | "reset" if parent != "dimension" => {
                            let flags = if nodes[index].name == "set" {
                                CUSTOM
                            } else {
                                CUSTOM | EXEC
                            };
                            add(&mut nodes, index, "category", flags, Some(5));
                        }
                        "category" if parent == "set" => {
                            let child = add(&mut nodes, index, "value", EXEC, Some(3));
                            nodes[child].bounds = Some((0, i32::MAX));
                        }
                        "setmaxplayers" | "canvas:setmaxplayers" => {
                            let child = add(&mut nodes, index, "count", EXEC, Some(3));
                            nodes[child].bounds = Some((0, i32::MAX));
                        }
                        "count" => {
                            add(&mut nodes, index, "persist", EXEC, Some(0));
                        }
                        "worlddistance" | "canvas:worlddistance" => {
                            add(&mut nodes, index, "type", CUSTOM, Some(5));
                        }
                        "type" if matches!(parent, "worlddistance" | "canvas:worlddistance") => {
                            add(&mut nodes, index, "dimension", 0, Some(41));
                        }
                        "dimension" => {
                            add(&mut nodes, index, "set", 0, None);
                            add(&mut nodes, index, "unset", EXEC, None);
                            add(&mut nodes, index, "get", EXEC, None);
                        }
                        "set" if parent == "dimension" => {
                            let child = add(&mut nodes, index, "distance", EXEC, Some(3));
                            nodes[child].bounds = Some((i32::MIN, i32::MAX));
                        }
                        "regionbar" | "canvas:regionbar" => {
                            add(&mut nodes, index, "type", EXEC | CUSTOM, Some(5));
                        }
                        "type" => {
                            add(&mut nodes, index, "players", EXEC, Some(6));
                        }
                        "players" => {
                            add(&mut nodes, index, "placement", EXEC | CUSTOM, Some(5));
                        }
                        _ => {}
                    }
                }
                _ if nodes[nodes[index].root].name == "advancement" => {
                    match (nodes[index].name, parent) {
                        ("advancement", "") => {
                            add(&mut nodes, index, "grant", 0, None);
                            add(&mut nodes, index, "revoke", 0, None);
                        }
                        ("grant" | "revoke", _) => {
                            add(&mut nodes, index, "targets", 0, Some(6));
                        }
                        ("targets", _) => {
                            for mode in super::advancement::MODES {
                                add(
                                    &mut nodes,
                                    index,
                                    mode,
                                    if mode == "everything" { EXEC } else { 0 },
                                    None,
                                );
                            }
                        }
                        ("only" | "from" | "until" | "through", _) => {
                            add(&mut nodes, index, "advancement", EXEC, Some(47));
                        }
                        ("advancement", "only") => {
                            add(&mut nodes, index, "criterion", EXEC | CUSTOM, Some(5));
                        }
                        _ => {}
                    }
                }
                _ if nodes[nodes[index].root].name == "raid" => match nodes[index].name {
                    "raid" if parent.is_empty() => {
                        for action in super::raid::ACTIONS {
                            let flags = match action {
                                "start" | "sound" | "setomen" => 0,
                                _ => EXEC,
                            };
                            add(&mut nodes, index, action, flags, None);
                        }
                    }
                    name @ ("start" | "setomen") => {
                        let key = if name == "start" { "omenlvl" } else { "level" };
                        let level = add(&mut nodes, index, key, EXEC, Some(3));
                        nodes[level].bounds = Some((0, i32::MAX));
                    }
                    "sound" => {
                        add(&mut nodes, index, "type", EXEC, Some(18));
                    }
                    _ => {}
                },
                _ if nodes[nodes[index].root].name == "recipe" => match nodes[index].name {
                    "recipe" if parent.is_empty() => {
                        add(&mut nodes, index, "give", 0, None);
                        add(&mut nodes, index, "take", 0, None);
                    }
                    "give" | "take" => {
                        add(&mut nodes, index, "targets", 0, Some(6));
                    }
                    "targets" => {
                        add(&mut nodes, index, "recipe", EXEC, Some(47));
                        add(&mut nodes, index, "*", EXEC, None);
                    }
                    _ => {}
                },
                _ if nodes[nodes[index].root].name == "playsound" => {
                    sound_child(&mut nodes, index, true)
                }
                _ if nodes[nodes[index].root].name == "stopsound" => {
                    sound_child(&mut nodes, index, false)
                }
                _ if matches!(nodes[nodes[index].root].name, "msg" | "tellraw") => {
                    match nodes[index].name {
                        "msg" | "tellraw" => {
                            add(&mut nodes, index, "targets", 0, Some(6));
                        }
                        "targets" => {
                            let argument = if parent == "msg" { 20 } else { 18 };
                            add(&mut nodes, index, "message", EXEC, Some(argument));
                        }
                        _ => {}
                    }
                }
                _ if nodes[nodes[index].root].name == "title" => {
                    match (nodes[index].name, parent) {
                        ("title", "") => {
                            add(&mut nodes, index, "targets", 0, Some(6));
                        }
                        ("targets", _) => {
                            for action in super::title::ACTIONS {
                                let flags = if matches!(action, "clear" | "reset") {
                                    EXEC
                                } else {
                                    0
                                };
                                add(&mut nodes, index, action, flags, None);
                            }
                        }
                        ("title" | "subtitle" | "actionbar", "targets") => {
                            add(&mut nodes, index, "title", EXEC, Some(18));
                        }
                        ("times", _) => {
                            add(&mut nodes, index, "fadeIn", 0, Some(43));
                        }
                        ("fadeIn", _) => {
                            add(&mut nodes, index, "stay", 0, Some(43));
                        }
                        ("stay", _) => {
                            add(&mut nodes, index, "fadeOut", EXEC, Some(43));
                        }
                        _ => {}
                    }
                }
                "datapack" => {
                    add(&mut nodes, index, "list", EXEC, None);
                }
                "list" if nodes[index].root == index => {
                    add(&mut nodes, index, "uuids", EXEC, None);
                }
                "list" if parent == "datapack" => {
                    add(&mut nodes, index, "enabled", EXEC, None);
                }
                _ if nodes[nodes[index].root].name == "data" => data_child(&mut nodes, index),
                _ if nodes[nodes[index].root].name == "loot" => loot_child(&mut nodes, index),
                _ if nodes[nodes[index].root].name == "item" => item_child(&mut nodes, index),
                _ if nodes[nodes[index].root].name == "attribute" => {
                    attribute_child(&mut nodes, index)
                }
                _ if nodes[nodes[index].root].name == "clone" => clone_child(&mut nodes, index),
                _ if nodes[nodes[index].root].name == "fillbiome" => match nodes[index].name {
                    "fillbiome" => {
                        add(&mut nodes, index, "from", 0, Some(8));
                    }
                    "from" => {
                        add(&mut nodes, index, "to", 0, Some(8));
                    }
                    "to" => {
                        add(&mut nodes, index, "biome", EXEC, Some(46));
                    }
                    "biome" => {
                        add(&mut nodes, index, "replace", 0, None);
                    }
                    "replace" => {
                        add(&mut nodes, index, "filter", EXEC, Some(44));
                    }
                    _ => {}
                },
                _ if nodes[nodes[index].root].name == "fill" => match nodes[index].name {
                    "fill" => {
                        add(&mut nodes, index, "from", 0, Some(8));
                    }
                    "from" => {
                        add(&mut nodes, index, "to", 0, Some(8));
                    }
                    "to" => {
                        add(&mut nodes, index, "block", EXEC, Some(12));
                    }
                    name @ ("block" | "filter") => {
                        for mode in ["outline", "hollow", "strict", "destroy"] {
                            add(&mut nodes, index, mode, EXEC, None);
                        }
                        if name == "block" {
                            add(&mut nodes, index, "replace", EXEC, None);
                            add(&mut nodes, index, "keep", EXEC, None);
                        }
                    }
                    "replace" => {
                        add(&mut nodes, index, "filter", EXEC, Some(13));
                    }
                    _ => {}
                },
                _ if nodes[nodes[index].root].name == "forceload" => match nodes[index].name {
                    "forceload" => {
                        add(&mut nodes, index, "add", 0, None);
                        add(&mut nodes, index, "remove", 0, None);
                        add(&mut nodes, index, "query", EXEC, None);
                    }
                    name @ ("add" | "remove") => {
                        add(&mut nodes, index, "from", EXEC, Some(9));
                        if name == "remove" {
                            add(&mut nodes, index, "all", EXEC, None);
                        }
                    }
                    "from" => {
                        add(&mut nodes, index, "to", EXEC, Some(9));
                    }
                    "query" => {
                        add(&mut nodes, index, "pos", EXEC, Some(9));
                    }
                    _ => {}
                },
                _ if nodes[nodes[index].root].name == "spreadplayers" => {
                    spread_child(&mut nodes, index)
                }
                "locate" => {
                    add(&mut nodes, index, "structure", 0, None);
                    add(&mut nodes, index, "biome", 0, None);
                    add(&mut nodes, index, "poi", 0, None);
                }
                "poi" if parent == "locate" => {
                    add(&mut nodes, index, "poi", EXEC, Some(44));
                }
                "biome" if parent == "locate" => {
                    add(&mut nodes, index, "biome", EXEC, Some(44));
                }
                "structure" if parent == "locate" => {
                    add(&mut nodes, index, "structure", EXEC, Some(45));
                }
                _ if nodes[nodes[index].root].name == "bossbar" => bossbar_child(&mut nodes, index),
                _ if nodes[nodes[index].root].name == "effect" => effect_child(&mut nodes, index),
                // Weather also has a clear literal. Give uses a different item parser.
                _ if nodes[nodes[index].root].name == "clear" => match nodes[index].name {
                    "clear" => {
                        add(&mut nodes, index, "targets", EXEC, Some(6));
                    }
                    "targets" => {
                        add(&mut nodes, index, "item", EXEC, Some(15));
                    }
                    "item" => {
                        let count = add(&mut nodes, index, "maxCount", EXEC, Some(3));
                        nodes[count].bounds = Some((0, i32::MAX));
                    }
                    _ => {}
                },
                _ if nodes[nodes[index].root].name == "trigger" => match nodes[index].name {
                    "trigger" => {
                        add(&mut nodes, index, "objective", EXEC | CUSTOM, Some(24));
                    }
                    "objective" => {
                        for action in scoreboard::TRIGGER_ACTIONS {
                            add(&mut nodes, index, action, 0, None);
                        }
                    }
                    "add" | "set" => {
                        let value = add(&mut nodes, index, "value", EXEC, Some(3));
                        nodes[value].bounds = Some((i32::MIN, i32::MAX));
                    }
                    _ => {}
                },
                _ if nodes[nodes[index].root].name == "scoreboard" => {
                    scoreboard_child(&mut nodes, index)
                }
                _ if nodes[nodes[index].root].name == "experience" => match nodes[index].name {
                    "experience" => {
                        for action in experience::ACTIONS {
                            add(&mut nodes, index, action, 0, None);
                        }
                    }
                    "add" | "set" | "query" => {
                        add(&mut nodes, index, "target", 0, Some(6));
                    }
                    "target" if parent != "query" => {
                        let min = if parent == "set" { 0 } else { i32::MIN };
                        let child = add(&mut nodes, index, "amount", EXEC, Some(3));
                        nodes[child].bounds = Some((min, i32::MAX));
                    }
                    "target" | "amount" => {
                        for unit in experience::UNITS {
                            add(&mut nodes, index, unit, EXEC, None);
                        }
                    }
                    _ => {}
                },
                "team" if nodes[index].parser.is_none() => {
                    for action in team::ACTIONS {
                        let flags = if action == "list" { EXEC } else { 0 };
                        add(&mut nodes, index, action, flags, None);
                    }
                }
                "team" if parent == "join" => {
                    add(&mut nodes, index, "members", EXEC | CUSTOM, Some(31));
                }
                "team" if parent == "add" => {
                    add(&mut nodes, index, "displayName", EXEC, Some(18));
                }
                "team" if parent == "modify" => {
                    for option in team::OPTIONS {
                        add(&mut nodes, index, option, 0, None);
                    }
                }
                _ if parent == "team" && nodes[index].parser.is_none() => {
                    team_child(&mut nodes, index)
                }
                "difficulty" => {
                    for (name, _) in DIFFICULTIES {
                        add(&mut nodes, index, name, EXEC, None);
                    }
                }
                "gamemode" | "defaultgamemode" if nodes[index].parser.is_none() => {
                    add(&mut nodes, index, "gamemode", EXEC, Some(42));
                }
                "gamemode" if parent == "gamemode" => {
                    add(&mut nodes, index, "target", EXEC, Some(6));
                }
                "gamerule" => {
                    // GameRuleMap uses an unordered key set. Keep the same
                    // short/qualified pair for each rule in stable ID order.
                    let mut rules = Rule::ALL.to_vec();
                    rules.sort_unstable_by_key(|rule| rule.id());
                    for rule in rules {
                        add(&mut nodes, index, rule.id(), EXEC, None);
                        add(&mut nodes, index, rule.identifier(), EXEC, None);
                    }
                }
                name if let Some(rule) = Rule::by_id(name) => {
                    let bounds = rule.bounds();
                    let parser = if bounds.is_some() { 3 } else { 0 };
                    let child = add(&mut nodes, index, "value", EXEC, Some(parser));
                    nodes[child].bounds = bounds;
                }
                "give" | "enchant" => {
                    add(&mut nodes, index, "targets", 0, Some(6));
                }
                "targets" if parent == "enchant" => {
                    add(&mut nodes, index, "enchantment", EXEC, Some(46));
                }
                "enchantment" => {
                    let level = add(&mut nodes, index, "level", EXEC, Some(3));
                    nodes[level].bounds = Some((0, i32::MAX));
                }
                "spawnpoint" => {
                    add(&mut nodes, index, "targets", EXEC, Some(6));
                }
                "targets" if parent == "spawnpoint" => {
                    add(&mut nodes, index, "pos", EXEC, Some(8));
                }
                "setworldspawn" => {
                    add(&mut nodes, index, "pos", EXEC, Some(8));
                }
                "pos" if matches!(parent, "targets" | "setworldspawn") => {
                    add(&mut nodes, index, "rotation", EXEC, Some(29));
                }
                "targets" => {
                    add(&mut nodes, index, "item", EXEC, Some(14));
                }
                "item" => {
                    let child = add(&mut nodes, index, "count", EXEC, Some(3));
                    nodes[child].bounds = Some((1, i32::MAX));
                }
                "me" => {
                    add(&mut nodes, index, "action", EXEC, Some(20));
                }
                "say" | "teammsg" => {
                    add(&mut nodes, index, "message", EXEC, Some(20));
                }
                "pos" if nodes[index].parser == Some(8) => {
                    add(&mut nodes, index, "block", EXEC, Some(12));
                }
                "help" if index == nodes[index].root => {
                    add(&mut nodes, index, "command", EXEC, Some(5));
                }
                "stopwatch" => {
                    for action in STOPWATCH_ACTIONS {
                        add(&mut nodes, index, action, 0, None);
                    }
                }
                action if parent == "stopwatch" => {
                    let flags = if action == "create" {
                        EXEC
                    } else {
                        EXEC | CUSTOM
                    };
                    add(&mut nodes, index, "id", flags, Some(36));
                }
                "id" if parent == "query" => {
                    add(&mut nodes, index, "scale", EXEC, Some(2));
                }
                "summon" => {
                    // Restrict suggestions to species this server can spawn.
                    add(&mut nodes, index, "entity", EXEC | CUSTOM, Some(46));
                }
                "entity" => {
                    add(&mut nodes, index, "pos", EXEC, Some(10));
                }
                "pos" if parent == "entity" => {
                    add(&mut nodes, index, "nbt", EXEC, Some(21));
                }

                "weather" => {
                    for (name, _) in WEATHER {
                        add(&mut nodes, index, name, EXEC, None);
                    }
                }
                "clear" | "rain" | "thunder" => {
                    let child = add(&mut nodes, index, "duration", EXEC, Some(43));
                    nodes[child].bounds = Some((1, i32::MAX));
                }
                _ => {}
            }
            index += 1;
        }

        for name in aliases {
            let original = name.strip_prefix("minecraft:").unwrap();
            let target = nodes[0].children.iter().copied()
                .find(|&id| nodes[id].name == original).unwrap();
            let flags = nodes[target].flags & (EXEC | RESTRICTED | REDIRECT);
            let redirect = nodes[target].redirect;
            let children = nodes[target].children.clone();
            let alias = add(&mut nodes, 0, name, flags, None);
            nodes[alias].redirect = redirect;
            nodes[alias].children = children;
        }
        nodes
    }

    fn encode_tree(nodes: &[Node<'_>]) -> Vec<u8> {
        let mut bytes = Vec::new();
        put_varint(&mut bytes, nodes.len());
        for node in nodes {
            bytes.push(node.flags);
            put_varint(&mut bytes, node.children.len());
            for &child in &node.children {
                put_varint(&mut bytes, child);
            }
            if let Some(id) = node.redirect {
                put_varint(&mut bytes, id);
            }
            if !node.name.is_empty() {
                put_string(&mut bytes, node.name);
            }
            if let Some(parser) = node.parser {
                bytes.push(parser);
                match parser {
                    1 if node.name == "rate" => {
                        bytes.push(3);
                        bytes.extend(crate::tick::TickRate::MIN.to_be_bytes());
                        bytes.extend(crate::tick::TickRate::MAX.to_be_bytes());
                    }
                    4 if node.name == "ticks" => {
                        bytes.push(3);
                        bytes.extend(0i64.to_be_bytes());
                        bytes.extend(100000i64.to_be_bytes());
                    }
                    1 if node.name == "rate" && nodes[node.root].name == "time" => {
                        bytes.push(3);
                        bytes.extend(1.0e-5f32.to_be_bytes());
                        bytes.extend(1000f32.to_be_bytes());
                    }
                    1 if matches!(node.name, "pitch" | "minVolume" | "integrity") => {
                        bytes.push(3);
                        bytes.extend(0f32.to_be_bytes());
                        bytes.extend(if node.name == "pitch" { 2f32 } else { 1f32 }.to_be_bytes());
                    }
                    1 => {
                        bytes.push(1); // minimum only
                        bytes.extend(
                            if node.name == "maxRange" { 1f32 } else { 0f32 }.to_be_bytes(),
                        );
                    }
                    2 if nodes[node.root].name == "worldborder" => {
                        let bound = crate::level::WorldBorder::MAX_SIZE;
                        bytes.push(3);
                        bytes.extend((-bound).to_be_bytes());
                        bytes.extend(bound.to_be_bytes());
                    }
                    2 => bytes.push(0), // unrestricted double
                    3 => {
                        let (min, max) = node.bounds.expect("integer limits");
                        let flags = (min != i32::MIN) as u8 | (((max != i32::MAX) as u8) << 1);
                        bytes.push(flags);
                        if flags & 1 != 0 {
                            bytes.extend(min.to_be_bytes());
                        }
                        if flags & 2 != 0 {
                            bytes.extend(max.to_be_bytes());
                        }
                    }
                    5 if matches!(
                        node.name,
                        "team" | "objective" | "type" | "placement" | "category"
                    ) =>
                    {
                        bytes.push(0)
                    } // single word
                    5 if matches!(nodes[node.root].name, "ban-ip" | "pardon-ip") => bytes.push(0),
                    5 if node.name == "hostname" || nodes[node.root].name == "datapack" => {
                        bytes.push(1)
                    }
                    5 if matches!(nodes[node.root].name, "tag" | "test") => bytes.push(0),
                    5 => bytes.push(2), // greedy phrase
                    6 if nodes[node.root].name == "loot" && node.name == "entities" => {
                        bytes.push(0)
                    }
                    6 if nodes[node.root].name == "loot" && node.name == "target" => bytes.push(1),
                    6 if matches!(nodes[node.root].name, "effect" | "enchant" | "item") => {
                        bytes.push(0)
                    } // entities()
                    6 if nodes[node.root].name == "execute" && node.name == "target" => bytes.push(1),
                    6 if matches!(nodes[node.root].name, "execute" | "spreadplayers") => {
                        bytes.push(0)
                    }
                    6 if nodes[node.root].name == "teleport" => {
                        bytes.push(u8::from(matches!(
                            node.name,
                            "destination" | "facingEntity"
                        )));
                    }
                    6 if matches!(nodes[node.root].name, "kill" | "tag" | "swing") => bytes.push(0),
                    6 if nodes[node.root].name == "spectate" && node.name == "player" => {
                        bytes.push(3)
                    }
                    6 if nodes[node.root].name == "posteffect" && node.name == "target" => {
                        bytes.push(3)
                    }
                    6 if nodes[node.root].name == "waypoint" => bytes.push(1),
                    6 if matches!(nodes[node.root].name, "spectate" | "rotate" | "ride") => {
                        bytes.push(1)
                    }
                    6 if matches!(nodes[node.root].name, "damage" | "fetchprofile") => {
                        bytes.push(1)
                    }
                    6 if matches!(nodes[node.root].name, "data" | "attribute") => bytes.push(1), // entity()
                    6 if nodes[node.parent].name == "query" => bytes.push(3), // player()
                    6 => bytes.push(2), // EntityArgument.players()
                    31 if nodes[node.root].name == "execute" => bytes.push(u8::from(node.name == "targets")),
                    31 => bytes.push(u8::from(node.name != "target")), // multiple holders
                    43 => bytes.extend(node.bounds.map_or(0, |(min, _)| min).to_be_bytes()),
                    44 if node.name == "poi" => put_string(&mut bytes, super::locate::POI),
                    44 => put_string(&mut bytes, super::locate::BIOME),
                    45 => put_string(&mut bytes, "minecraft:worldgen/structure"),
                    46 if node.name == "clock" => put_string(&mut bytes, crate::clocks::CLOCKS),
                    46 if node.name == "timeline" => {
                        put_string(&mut bytes, crate::clocks::TIMELINES)
                    }
                    46 if node.name == "biome" => put_string(&mut bytes, super::locate::BIOME),
                    46 if node.name == "damageType" => {
                        put_string(&mut bytes, super::harm::REGISTRY)
                    }
                    46 if node.name == "effect" => put_string(&mut bytes, effect::REGISTRY),
                    46 if node.name == "attribute" => {
                        put_string(&mut bytes, crate::attributes::REGISTRY)
                    }
                    46 if node.name == "enchantment" => {
                        put_string(&mut bytes, crate::enchantments::REGISTRY)
                    }
                    46 => put_string(&mut bytes, "minecraft:entity_type"),
                    47 if node.name == "pool" => {
                        put_string(&mut bytes, "minecraft:worldgen/template_pool")
                    }
                    47 if node.name == "structure" => {
                        put_string(&mut bytes, "minecraft:worldgen/structure")
                    }
                    47 if node.name == "recipe" => put_string(&mut bytes, "minecraft:recipe"),
                    48 => put_string(&mut bytes, "minecraft:test_instance"),
                    47 => put_string(&mut bytes, "minecraft:advancement"),
                    _ => {}
                }
                if node.flags & CUSTOM != 0 {
                    put_string(
                        &mut bytes,
                        if node.name == "sound" {
                            "minecraft:available_sounds"
                        } else if node.name == "posteffect" {
                            "minecraft:post_effects"
                        } else {
                            "minecraft:ask_server"
                        },
                    );
                }
            }
        }
        bytes.push(0); // root index
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vanilla_roots_have_protocol_777_argument_types_and_redirects() {
        let roots = [
            "stop",
            "schedule",
            "return",
            "dialog",
            "fetchprofile",
            "debug",
            "perf",
            "test",
        ];
        let kinds = [
            CommandKind::Stop,
            CommandKind::Schedule,
            CommandKind::Return,
            CommandKind::Dialog,
            CommandKind::FetchProfile,
            CommandKind::Debug,
            CommandKind::Perf,
            CommandKind::Test,
        ];
        let full = CommandSet::only(&kinds).tree();
        let hidden = CommandSet::only(&[]).tree_with_plugins(&roots.map(String::from));
        for name in roots {
            assert!(full.windows(name.len()).any(|word| word == name.as_bytes()));
            assert!(
                !hidden
                    .windows(name.len())
                    .any(|word| word == name.as_bytes())
            );
        }

        let mut nodes = vec![Node::default()];
        for root in roots {
            let index = add(&mut nodes, 0, root, RESTRICTED, None);
            assert!(vanilla_branch(&mut nodes, index));
        }
        let find = |path: &[&str]| {
            path.iter().fold(0, |parent, name| {
                *nodes[parent]
                    .children
                    .iter()
                    .find(|&&id| nodes[id].name == *name)
                    .unwrap()
            })
        };
        for (path, parser, flags) in [
            (&["schedule", "function", "function"][..], 37, CUSTOM),
            (&["schedule", "function", "function", "time"], 43, EXEC),
            (&["schedule", "clear", "function"], 36, EXEC | CUSTOM),
            (&["return", "value"], 3, EXEC),
            (&["dialog", "show", "targets"], 6, 0),
            (&["dialog", "show", "targets", "dialog"], 58, EXEC),
            (&["fetchprofile", "id", "id"], 61, EXEC),
            (&["debug", "function", "name"], 37, EXEC | CUSTOM),
            (&["test", "run", "tests"], 48, EXEC | CUSTOM),
        ] {
            let node = &nodes[find(path)];
            assert_eq!(node.parser, Some(parser));
            assert_eq!(node.flags, 2 | flags);
        }
        assert_eq!(nodes[find(&["return", "run"])].redirect, Some(0));
        for path in [&["perf", "stop"][..], &["test", "runall"], &["test", "pos"]] {
            assert_ne!(nodes[find(path)].flags & EXEC, 0);
        }
        assert!(
            full.windows(25)
                .any(|word| word == b"\x30\x17minecraft:test_instance")
        );
    }

    #[test]
    fn execute_store_destinations_redirect_to_execute() {
        let mut nodes = vec![Node::default()];
        let execute = add(&mut nodes, 0, "execute", RESTRICTED, None);
        execute_branch(&mut nodes, execute);
        let find = |parent: usize, name: &str| {
            *nodes[parent].children.iter().find(|&&id| nodes[id].name == name).unwrap()
        };
        let store = find(execute, "store");
        for mode in ["result", "success"] {
            let mode = find(store, mode);
            let target = find(find(mode, "score"), "targets");
            let objective = &nodes[find(target, "objective")];
            assert_eq!((objective.parser, objective.redirect), (Some(24), Some(execute)));
            let bar = find(find(mode, "bossbar"), "id");
            for field in ["value", "max"] {
                assert_eq!(nodes[find(bar, field)].redirect, Some(execute));
            }
            for (name, argument, parser) in [
                ("block", "targetPos", 8),
                ("entity", "target", 6),
                ("storage", "target", 36),
            ] {
                let target = find(find(mode, name), argument);
                assert_eq!(nodes[target].parser, Some(parser));
                let path = find(target, "path");
                for number in ["byte", "short", "int", "long", "float", "double"] {
                    let scale = &nodes[find(find(path, number), "scale")];
                    assert_eq!((scale.parser, scale.redirect), (Some(2), Some(execute)));
                }
            }
        }
    }

    #[test]
    fn contextual_help_follows_the_permitted_command_tree() {
        use CommandKind::*;
        let commands = CommandSet::only(&[Help, Execute]);
        let usage = commands.contextual_usage("execute positioned").unwrap();
        assert!(usage.contains("/execute positioned <pos>"));
        assert!(usage.contains("/execute positioned over"));
        assert!(commands.contextual_usage("minecraft:execute positioned").is_some());
        assert!(commands.contextual_usage("give").is_none());
        assert!(commands.contextual_usage("execute bogus").is_none());
        assert!(commands.tree().windows(17).any(|bytes| bytes == b"minecraft:execute"));
    }

    #[test]
    fn stopwatch_alias_remains_reserved_below_gamemaster() {
        use CommandKind::*;
        let public = CommandSet::only(&[Spawn, Help, List]);
        assert!(!public.plugin_label("stopwatch"));
        assert_eq!(
            public.tree_with_plugins(&["stopwatch".into(), "demo:stopwatch".into()]),
            public.tree_with_plugins(&["demo:stopwatch".into()])
        );
        assert!(public.plugin_label("demo:stopwatch"));
    }

    #[test]
    fn plugin_labels_cannot_replace_reserved_or_internal_nodes() {
        let local = CommandSet::only(&[CommandKind::Spawn]);
        let ordinary = local.tree();
        let hidden = [
            "bossbar",
            "canvas",
            "canvas:regionbar",
            "regionbar",
            "spawn",
            "spawnpoint",
            "setworldspawn",
            "scoreboard",
            "effect",
            "enchant",
            "experience",
            "xp",
            "seed",
            "difficulty",
            "team",
            "",
            "not a label",
            "Upper",
        ]
        .map(String::from);
        assert_eq!(local.tree_with_plugins(&hidden), ordinary);
        let labels = ["day", "set", "pos", "set", "demo:spawn"].map(String::from);
        let advertised = local.tree_with_plugins(&labels);
        // Root, spawn and its alias, and four distinct label + argument pairs.
        assert_eq!(advertised[0], 11);
        assert_eq!(
            advertised
                .windows(20)
                .filter(|w| *w == b"minecraft:ask_server")
                .count(),
            4
        );
        assert_eq!(
            advertised,
            local.tree_with_plugins(&["set", "day", "demo:spawn", "pos"].map(String::from))
        );
    }
}

#[test]
fn expanded_command_branches_keep_the_existing_default_roots() {
    let commands = CommandSet::default();
    let root_count = |commands: CommandSet| {
        ROOTS
            .iter()
            .filter(|name| commands.root_kind(name).is_some())
            .count()
    };
    assert_eq!(root_count(commands), 100);
    assert_eq!(commands.root_kind("reload"), None);
    let management = commands.with(CommandKind::Reload);
    assert_eq!(root_count(management), 101);
    assert_eq!(management.root_kind("reload"), Some(CommandKind::Reload));
    let commands = CommandSet::only(&[
        CommandKind::Execute,
        CommandKind::SetBlock,
        CommandKind::Locate,
    ]);
    let tree = commands.tree();
    for node in [
        "positioned",
        "rotated",
        "anchored",
        "passengers",
        "unless",
        "sourceObjective",
        "matches",
        "destroy",
        "keep",
        "strict",
        "minecraft:point_of_interest_type",
        "loaded",
        "predicate",
        "items",
        "over",
        "heightmap",
        "item_predicate",
        "summon",
    ] {
        assert!(
            tree.windows(node.len())
                .any(|entry| entry == node.as_bytes()),
            "{node}"
        );
    }
}
