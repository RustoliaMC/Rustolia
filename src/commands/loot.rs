//! LootCommand. The destination and the source are parsed independently.
//! Roll a source once, even if the destination addresses several players.
mod inline;
use super::{
    Command, CommandError, PlayerSelector, RegistrySnapshot, block,
    data::Selector,
    fill::BlockPosition,
    give::components,
    item::{self, Target},
    particle::Point,
    stopwatch_id,
};
use crate::{
    loot::{archaeology, gift::Gift, treasure::ChestTable, trial},
    player_data::Item,
};

pub const USAGE: &str = "loot <give|insert|replace|spawn> <target> ... <fish|loot|kill|mine> ...";
const INVALID: CommandError = CommandError(USAGE);
pub(super) const DESTINATIONS: [&str; 4] = ["replace", "insert", "give", "spawn"];
pub(super) const SOURCES: [&str; 4] = ["fish", "loot", "kill", "mine"];

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub(crate) destination: Destination,
    pub(crate) source: Source,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Destination {
    Replace(Target, u16, Option<usize>),
    Insert([i32; 3]),
    Give(PlayerSelector),
    Spawn(Point),
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Source {
    Fish(Table, [i32; 3], Tool),
    Table(Table),
    Kill(Selector),
    Mine([i32; 3], Tool),
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Table {
    Named(String),
    Inline(inline::Table),
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Tool {
    Empty,
    Item(Box<Item>),
    Held(bool),
}

pub(crate) fn tables() -> impl Iterator<Item = String> {
    ChestTable::all()
        .map(|t| t.key().to_owned())
        .chain(Gift::all().map(|g| format!("minecraft:gameplay/hero_of_the_village/{}_gift", g.0)))
        .chain(
            trial::SPAWNER_TABLES
                .into_iter()
                .chain(archaeology::TABLES)
                .chain([
                    trial::vault::NORMAL,
                    trial::vault::OMINOUS,
                    "minecraft:empty",
                    "minecraft:gameplay/fishing",
                    "minecraft:gameplay/fishing/fish",
                    "minecraft:gameplay/fishing/junk",
                    "minecraft:gameplay/fishing/treasure",
                    "minecraft:gameplay/piglin_bartering",
                    "minecraft:gameplay/panda_sneeze",
                    "minecraft:spawners/trial_chamber/items_to_drop_when_ominous",
                ])
                .map(str::to_owned),
        )
}

fn pos(input: &mut &str, origin: [f64; 3]) -> Result<[i32; 3], CommandError> {
    let (pos, rest) = BlockPosition::parse(input)?;
    *input = rest.trim_start_matches(' ');
    pos.resolve(origin)
}
fn table(input: &mut &str, registry: &RegistrySnapshot) -> Result<Table, CommandError> {
    if input.starts_with('{') {
        let Ok((crate::nbt::Tag::Compound(fields), rest)) = crate::nbt::snbt::prefix(input) else {
            return Err(INVALID);
        };
        if !rest.is_empty() && !rest.starts_with(' ') {
            return Err(INVALID);
        }
        *input = rest.trim_start_matches(' ');
        return inline::Table::parse(fields, registry).map(Table::Inline);
    }
    let key = item::word(input);
    if key.is_empty() {
        return Err(INVALID);
    }
    stopwatch_id(key).map(Table::Named).ok_or(INVALID)
}
fn tool(input: &str, registry: &RegistrySnapshot) -> Result<Tool, CommandError> {
    Ok(match input {
        "" | "air" | "minecraft:air" => Tool::Empty,
        "mainhand" => Tool::Held(false),
        "offhand" => Tool::Held(true),
        _ => {
            let (id, patch, tail) = components::parse(input, registry)?;
            if !tail.is_empty() {
                return Err(INVALID);
            }
            Tool::Item(Box::new(components::item(
                &block::qualified(id),
                &patch,
                registry,
            )?))
        }
    })
}
pub(super) fn parse(
    mut args: &str,
    origin: [f64; 3],
    registry: &RegistrySnapshot,
) -> Result<Command, CommandError> {
    let destination = match item::word(&mut args) {
        "give" => Destination::Give(PlayerSelector::parse(&mut args)?),
        "insert" => Destination::Insert(pos(&mut args, origin)?),
        "spawn" => {
            let (point, tail) = Point::parse(args, origin, true)?;
            args = tail.trim_start_matches(' ');
            Destination::Spawn(point)
        }
        "replace" => {
            let (target, slots) = item::target(&mut args, origin)?;
            let [id] = slots.ids.as_slice() else {
                return Err(INVALID);
            };
            let count = if args.starts_with(|c: char| c.is_ascii_digit()) {
                Some(item::word(&mut args).parse::<i32>().map_err(|_| INVALID)? as usize)
            } else {
                None
            };
            Destination::Replace(target, *id, count)
        }
        _ => return Err(INVALID),
    };
    let source = match item::word(&mut args) {
        "kill" => {
            let target = Selector::read(&mut args).map_err(|_| INVALID)?;
            if !args.is_empty() {
                return Err(INVALID);
            }
            Source::Kill(target)
        }
        "loot" => {
            let name = table(&mut args, registry)?;
            if !args.is_empty() {
                return Err(INVALID);
            }
            Source::Table(name)
        }
        "fish" => Source::Fish(
            table(&mut args, registry)?,
            pos(&mut args, origin)?,
            tool(args, registry)?,
        ),
        "mine" => Source::Mine(pos(&mut args, origin)?, tool(args, registry)?),
        _ => return Err(INVALID),
    };
    Ok(Command::Loot(Box::new(Request {
        destination,
        source,
    })))
}
