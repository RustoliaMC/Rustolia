//! Commands for the primary world's data pack repository.
use super::{
    World,
    team::{Arg, Reply, failure, string, translated, translation},
};
use crate::{
    commands::{DataPackCommand, PackPosition},
    datapack::{pack_id, pack_list},
    nbt::{Compound, Tag},
};
use std::io;

pub(in crate::play) fn run(world: &World, command: DataPackCommand) -> Reply {
    use DataPackCommand::*;
    match command {
        List | ListEnabled | ListAvailable => {
            let packs = match world.pack_selection() {
                Ok(packs) => packs,
                Err(error) => return failure(error.to_string()),
            };
            let enabled = pack_list("Enabled", &packs.enabled);
            let available = pack_list("Available", &packs.available);
            match command {
                List => Reply::plain(format!("{enabled}\n{available}")),
                ListEnabled if packs.enabled == ["vanilla"] => vanilla_list(),
                ListEnabled => Reply::plain(enabled),
                _ => Reply::plain(available),
            }
        }
        Enable { name, position } => {
            let id = pack_id(&name);
            let result = world.reload_datapacks(|packs| {
                if packs.enabled.contains(&id) {
                    return Err(io::Error::other(format!(
                        "Data pack {id:?} is already enabled"
                    )));
                }
                if !packs.available.contains(&id) {
                    return Err(unknown(&id));
                }
                let index = match &position {
                    PackPosition::First => 0,
                    PackPosition::Last => packs.enabled.len(),
                    PackPosition::Before(anchor) | PackPosition::After(anchor) => {
                        let anchor = pack_id(anchor);
                        packs
                            .enabled
                            .iter()
                            .position(|id| id == &anchor)
                            .ok_or_else(|| {
                                io::Error::other(format!("Data pack {anchor:?} is not enabled"))
                            })?
                            + usize::from(matches!(position, PackPosition::After(_)))
                    }
                };
                packs.enabled.insert(index, id.clone());
                packs.disabled.retain(|pack| pack != &id);
                Ok(Some(id.clone()))
            });
            result.map_or_else(
                |error| failure(error.to_string()),
                |summary| Reply::plain(format!("Enabled data pack {id:?}\n{summary}")),
            )
        }
        Disable(name) => {
            let id = pack_id(&name);
            let result = world.reload_datapacks(|packs| {
                if id == "vanilla" {
                    return Err(io::Error::other("The vanilla data pack is required"));
                }
                let Some(index) = packs.enabled.iter().position(|pack| pack == &id) else {
                    return Err(if packs.available.contains(&id) {
                        io::Error::other(format!("Data pack {id:?} is already disabled"))
                    } else {
                        unknown(&id)
                    });
                };
                packs.enabled.remove(index);
                packs.disabled.push(id.clone());
                Ok(None)
            });
            result.map_or_else(
                |error| failure(error.to_string()),
                |summary| Reply::plain(format!("Disabled data pack {id:?}\n{summary}")),
            )
        }
    }
}

pub(in crate::play) fn reload(world: &World) -> Reply {
    world.reload_datapacks(|_| Ok(None)).map_or_else(
        |error| failure(format!("Data pack reload failed: {error}")),
        |summary| Reply::plain(format!("Reloaded data packs. {summary}")),
    )
}

fn unknown(id: &str) -> io::Error {
    io::Error::other(format!("Unknown data pack {id:?}"))
}

fn vanilla_list() -> Reply {
    // PackLocationInfo.createChatLink and PackSource.BUILT_IN
    let mut description = Compound::new();
    description.insert("text", string(""));
    description.insert(
        "extra",
        Tag::List(vec![
            Tag::Compound(translation("dataPack.vanilla.name", vec![])),
            string("\n"),
            Tag::Compound(translation("dataPack.vanilla.description", vec![])),
        ]),
    );
    let mut hover = Compound::new();
    hover.insert("action", string("show_text"));
    hover.insert("value", Tag::Compound(description));
    let mut label = translation(
        "pack.nameAndSource",
        vec![
            string("vanilla"),
            Tag::Compound(translation("pack.source.builtin", vec![])),
        ],
    );
    label.insert("color", string("gray"));
    let mut link = translation("chat.square_brackets", vec![Tag::Compound(label)]);
    link.insert("color", string("green"));
    link.insert("insertion", string("vanilla"));
    link.insert("hover_event", Tag::Compound(hover));
    translated(
        "commands.datapack.list.enabled.success",
        "There are %s data pack(s) enabled: %s",
        [
            Arg(Tag::Int(1), "1".into()),
            Arg(Tag::Compound(link), "[vanilla (built-in)]".into()),
        ],
    )
}
