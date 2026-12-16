//! Canvas help dialogs use direct holders, so command descriptions and
//! permissions can be filtered per viewer without changing the registry.
use super::*;
use crate::nbt::{Compound, Tag};

const BACK: &str = "canvas:help";
const SHOW_DIALOG: u32 = 143;

fn text(s: &str) -> Tag {
    Tag::String(s.into())
}

fn title(label: &str) -> Tag {
    let value = format!("CanvasMC - {label}");
    let mut title = Compound::new();
    title.insert("text", text(""));
    title.insert("bold", Tag::Byte(1));
    let letters = value
        .chars()
        .enumerate()
        .map(|(i, c)| {
            let mut letter = Compound::new();
            let t = i as f32 / (value.len() - 1) as f32;
            let channel = |start: f32, end: f32| (start + (end - start) * t).round() as u8;
            let color = format!(
                "#{:02x}{:02x}{:02x}",
                channel(99., 255.),
                channel(91., 92.),
                channel(255., 207.)
            );
            letter.insert("text", text(&c.to_string()));
            letter.insert("color", text(&color));
            Tag::Compound(letter)
        })
        .collect();
    title.insert("extra", Tag::List(letters));
    Tag::Compound(title)
}

fn button(label: &str, hint: &str, width: i32, action: Option<(&str, &str, Tag)>) -> Tag {
    let mut data = Compound::new();
    data.insert("label", text(label));
    if !hint.is_empty() {
        data.insert("tooltip", text(hint));
    }
    data.insert("width", Tag::Int(width));
    if let Some((kind, key, value)) = action {
        let mut click = Compound::new();
        click.insert("type", text(kind));
        click.insert(key, value);
        data.insert("action", Tag::Compound(click));
    }
    Tag::Compound(data)
}

fn dialog(title: Tag, lines: Vec<Tag>, buttons: Vec<Tag>, columns: i32) -> Tag {
    let mut data = Compound::new();
    data.insert("type", text("minecraft:multi_action"));
    data.insert("title", title);
    data.insert("pause", Tag::Byte(0));
    if !lines.is_empty() {
        data.insert(
            "body",
            Tag::List(
                lines
                    .into_iter()
                    .map(|line| {
                        let mut body = Compound::new();
                        body.insert("type", text("minecraft:plain_message"));
                        body.insert("contents", line);
                        Tag::Compound(body)
                    })
                    .collect(),
            ),
        );
    }
    data.insert("columns", Tag::Int(columns));
    data.insert("actions", Tag::List(buttons));
    Tag::Compound(data)
}

fn navigation(buttons: &mut Vec<Tag>, width: i32) {
    buttons.push(button(
        "Go back",
        "Go back to the main menu",
        width,
        Some(("minecraft:custom", "id", text(BACK))),
    ));
    buttons.push(button("Exit menu", "", width, None));
}

fn links() -> Tag {
    let mut buttons = Vec::new();
    for (name, url, hint) in [
        (
            "Discord",
            "https://canvasmc.io/discord/",
            "Click to open the discord server invite",
        ),
        (
            "Website",
            "https://canvasmc.io/",
            "Click to open our website",
        ),
        (
            "Source",
            "https://github.com/CraftCanvasMC/Canvas/",
            "Click to open the CanvasMC source repository",
        ),
        (
            "Issues",
            "https://github.com/CraftCanvasMC/Canvas/issues/",
            "Click to open our issues page on our repository",
        ),
        (
            "Docs",
            "https://docs.canvasmc.io/canvas/introduction/",
            "Click to open Canvas' documentation",
        ),
        (
            "Modrinth",
            "https://modrinth.com/organization/canvasmc/",
            "Click to open Canvas' Modrinth org",
        ),
    ] {
        buttons.push(button(
            name,
            hint,
            80,
            Some(("minecraft:open_url", "url", text(url))),
        ));
    }
    navigation(&mut buttons, 100);
    dialog(
        title("Links"),
        vec![text(
            "This is a list of all CanvasMCs important links. If you need support, join the CanvasMC discord server, linked below, and ask there. Do not ask in Paper's discord server!",
        )],
        buttons,
        2,
    )
}

fn description(name: &str) -> &'static str {
    match name {
        "regionbar" => "Toggles or modifies the region bar display for one or more players.",
        // RegionDataCommand defines metadata, but Canvas does not register the stub.
        "regiondata" => "Allows accessing and profiling region data",
        "tick" => "Allows modifying the server-wide, or schedule handle specific tick states",
        "mobcaps" => "Allows modifying the mob caps of the server transiently",
        "worlddistance" => "Gets or sets the view/simulation distance for a specific world.",
        "setmaxplayers" => "Sets the maximum number of players allowed on this server.",
        "reload" => "Reloads the CanvasMC configuration",
        _ => "No description provided for this sub command.",
    }
}

fn details(name: &str, permission: &str) -> Tag {
    let standalone = name != "reload";
    let command = if standalone {
        format!("/{name}")
    } else {
        format!("/canvas {name}")
    };
    let mut buttons = vec![
        button(
            "Copy command",
            "Copies the base command to the clipboard",
            120,
            Some(("minecraft:copy_to_clipboard", "value", text(&command))),
        ),
        button(
            "Copy permission node",
            "Copies the permission node to the clipboard",
            120,
            Some(("minecraft:copy_to_clipboard", "value", text(permission))),
        ),
    ];
    navigation(&mut buttons, 120);
    if !standalone {
        buttons.push(button(
            "Execute command",
            "Executes the sub command",
            120,
            Some(("minecraft:run_command", "command", text(&command))),
        ));
    }
    let class = if standalone {
        "You are able to use this outside of \"/canvas\""
    } else {
        "This is strictly only a Canvas sub command"
    };
    let mut title = format!("{name} Command");
    title[..1].make_ascii_uppercase();
    dialog(
        text(&title),
        vec![
            text(description(name)),
            text(&format!("PERMISSION: {permission}")),
            text(class),
        ],
        buttons,
        2,
    )
}

pub(in crate::play) fn console(commands: CommandSet) -> String {
    let mut lines = String::from("----Canvas Commands----\n");
    for (name, kind, _) in crate::commands::canvas::ROOTS {
        if name != "help" && commands.contains(kind) {
            lines.push_str(&format!("- /{name}\n"));
        }
    }
    lines
}

fn menu(commands: CommandSet) -> Tag {
    let mut buttons = vec![button(
        "Useful links",
        "A list of useful links for CanvasMC",
        155,
        Some(("minecraft:show_dialog", "dialog", links())),
    )];
    for (name, kind, permission) in crate::commands::canvas::ROOTS {
        if name != "help" && commands.contains(kind) {
            buttons.push(button(
                name,
                description(name),
                140,
                Some(("minecraft:show_dialog", "dialog", details(name, permission))),
            ));
        }
    }
    dialog(title("Help"), Vec::new(), buttons, 1)
}

pub(in crate::play::game) fn show(
    session: &mut Session<'_>,
    commands: CommandSet,
) -> io::Result<()> {
    if !commands.contains(CommandKind::CanvasHelp) {
        return Ok(());
    }
    let mut body = vec![0];
    body.extend(crate::nbt::write_network(&menu(commands)).map_err(io::Error::other)?);
    session.conn.send(SHOW_DIALOG, &body)
}

#[test]
fn diagnostics_regiondata_matches_the_unregistered_canvas_stub() {
    let source = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/canvas-server/src/main/java/io/canvasmc/canvas/subcommands/RegionDataCommand.java"
    ));
    let registrations = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/canvas-server/src/main/java/io/canvasmc/canvas/GlobalConfiguration.java"
    ));
    let name = "regiondata";
    assert_eq!(
        description(name),
        "Allows accessing and profiling region data"
    );
    assert!(source.contains(&format!("return \"{name}\";")));
    assert!(source.contains(&format!("return \"{}\";", description(name))));
    assert!(source.contains("return base;"));
    assert!(registrations.contains("// RegionDataCommand.class"));

    let commands = CommandSet::all();
    assert!(
        crate::commands::canvas::ROOTS
            .iter()
            .all(|root| root.0 != name)
    );
    let tree = commands.tree();
    assert!(!tree.windows(name.len()).any(|node| node == name.as_bytes()));
    let Tag::Compound(menu) = menu(commands) else {
        panic!("expected Canvas help dialog");
    };
    let Some(Tag::List(buttons)) = menu.get("actions") else {
        panic!("expected help buttons");
    };
    let labels = buttons
        .iter()
        .filter_map(|button| match button {
            Tag::Compound(fields) => fields.get("label"),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(labels.contains(&&text("tick")));
    assert!(!labels.contains(&&text(name)));
}

pub(in crate::play::game) fn click(session: &mut Session<'_>, mut data: &[u8]) -> io::Result<()> {
    if crate::protocol::read_string(&mut data, 32767)? == BACK && data == [0] {
        let commands = session.input_commands(true)?;
        show(session, commands)?;
    }
    Ok(())
}
