//! Commands for the primary world's data pack repository.
use super::{
    World,
    team::{Arg, Reply, failure, string, translated, translation},
};
use crate::{
    commands::{DataPackCommand, PackPosition},
    datapack::{Placement, pack_id, pack_list, place_pack},
    nbt::{Compound, Tag},
};
use std::io;

pub(in crate::play) fn run(world: &World, command: DataPackCommand) -> Reply {
    use DataPackCommand::*;
    match command {
        ListEnabled => {
            let enabled = world.enabled_datapacks();
            if enabled == ["vanilla"] {
                vanilla_list()
            } else {
                Reply::plain(pack_list("Enabled", &enabled))
            }
        }
        List | ListAvailable => {
            let packs = match world.pack_selection() {
                Ok(packs) => packs,
                Err(error) => return failure(error.to_string()),
            };
            let available = pack_list("Available", &packs.available);
            if matches!(command, List) {
                let enabled = pack_list("Enabled", &packs.enabled);
                Reply::plain(format!("{enabled}\n{available}"))
            } else {
                Reply::plain(available)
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
                let placement = match &position {
                    PackPosition::First => Placement::First,
                    PackPosition::Last => Placement::Last,
                    PackPosition::Before(anchor) => Placement::Before(anchor),
                    PackPosition::After(anchor) => Placement::After(anchor),
                };
                place_pack(&mut packs.enabled, &id, placement)?;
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

pub(in crate::play) fn commands(
    world: &World,
    commands: crate::commands::CommandSet,
) -> crate::commands::CommandSet {
    use crate::commands::CommandKind::{DataPack, Reload};
    if world.datapack_management && commands.contains(DataPack) {
        commands.with(Reload)
    } else {
        commands
    }
}

#[test]
fn compatibility_registers_only_enabled_pack_listing() {
    use crate::commands::{Command, CommandKind, CommandSet};

    let commands = CommandSet::all();
    let registry = crate::registry::terrain_registry(&[]);
    for input in ["datapack list", "datapack list enabled"] {
        assert_eq!(
            commands.parse(input, [0.; 3], &registry),
            Ok(Command::DataPack(DataPackCommand::ListEnabled))
        );
    }
    for input in [
        "datapack list available",
        "datapack enable demo",
        "datapack disable demo",
        "datapack create demo",
        "reload",
        "execute run reload",
        "execute run datapack enable demo",
    ] {
        assert!(
            commands.parse(input, [0.; 3], &registry).is_err(),
            "{input}"
        );
    }
    let tree = commands.tree();
    let has = |bytes: &[u8], node: &str| {
        bytes
            .windows(node.len() + 1)
            .any(|part| part[0] as usize == node.len() && &part[1..] == node.as_bytes())
    };
    assert!(has(&tree, "datapack"));
    assert!(has(&tree, "enabled"));
    assert!(!has(&tree, "available"));
    assert!(!has(
        &CommandSet::only(&[CommandKind::DataPack]).tree(),
        "reload"
    ));
    assert!(!has(
        &commands.suggestions(1, "/datapack en", &registry),
        "enable"
    ));
    let extension = commands.with(CommandKind::Reload);
    assert_eq!(
        extension.parse("reload", [0.; 3], &registry),
        Ok(Command::Reload)
    );
    assert!(has(&extension.tree(), "available"));
    assert!(has(
        &extension.suggestions(1, "/datapack en", &registry),
        "enable"
    ));
}

#[test]
fn console_pack_commands_require_opt_in_for_mutation() -> io::Result<()> {
    use crate::play::{LocalServer, PlaySettings};
    use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
    use std::sync::Arc;

    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let settings = PlaySettings {
        datapack_management: false,
        ..PlaySettings::default()
    };
    let server = LocalServer::with_settings(root.path(), 0, registry, settings)?;
    let list = server.world_command("datapack list")?;
    assert_eq!(list, server.world_command("datapack list enabled")?);
    assert!(list.contains("vanilla"));
    for input in [
        "datapack list available",
        "datapack reload",
        "datapack disable vanilla",
        "reload",
        "execute run reload",
    ] {
        assert!(server.world_command(input).is_err(), "{input}");
    }
    server.shutdown()
}
