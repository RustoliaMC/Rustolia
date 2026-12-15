use super::*;
use crate::nbt::{Compound, Tag};
use crate::player_data::PostEffects;
use team::{Arg, string};

fn text(label: &str) -> Arg {
    Arg(string(label), label.into())
}

pub(super) fn post(effects: &mut PostEffects, action: &Post, label: Arg) -> Reply {
    if effects.opaque {
        return failure("Unsupported saved post effects");
    }
    match action {
        Post::List => {
            let mut result = if effects.ids.is_empty() {
                translated(
                    "commands.posteffect.list.empty",
                    "Player %s does not have any post effects",
                    [label],
                )
            } else {
                translated(
                    "commands.posteffect.list.success",
                    "Player %s has %s post effects: %s",
                    [
                        label,
                        team::count(effects.ids.len()),
                        text(&effects.ids.join(", ")),
                    ],
                )
            };
            result.value = effects.ids.len() as i32;
            return result;
        }
        Post::Add(id) => {
            if effects.ids.contains(id) {
                return failure("Player already has the specified post effect");
            }
            if !effects.fits(id) {
                return failure("Post effect list exceeds packet limit");
            }
            effects.ids.push(id.clone());
        }
        Post::Remove(id) => {
            let Some(index) = effects.ids.iter().position(|v| v == id) else {
                return failure("Player does not have the specified post effect");
            };
            effects.ids.remove(index);
        }
        Post::Clear => {
            if effects.ids.is_empty() {
                return failure("Player does not have any post effects to remove");
            }
            effects.ids.clear();
        }
    }
    effects.dirty = true;
    success(action, label, false)
}

pub(super) fn success(action: &Post, label: Arg, multiple: bool) -> Reply {
    let (verb, pattern, args) = match action {
        Post::Add(id) => ("add", "Added post effect %s to %s", vec![text(id), label]),
        Post::Remove(id) => (
            "remove",
            "Removed post effect %s from %s",
            vec![text(id), label],
        ),
        Post::Clear => ("clear", "Removed all post effects from %s", vec![label]),
        Post::List => unreachable!(),
    };
    let (suffix, end) = if multiple {
        ("multiple", " players")
    } else {
        ("single", "")
    };
    translated(
        &format!("commands.posteffect.{verb}.success.{suffix}"),
        &format!("{pattern}{end}"),
        args,
    )
}

pub(super) fn modified(edit: &IconEdit) -> Reply {
    let mut reply = match edit {
        IconEdit::Style(_) => translated(
            "commands.waypoint.modify.style",
            "Waypoint style changed",
            [],
        ),
        IconEdit::Color(None) => translated(
            "commands.waypoint.modify.color.reset",
            "Reset waypoint color",
            [],
        ),
        IconEdit::Hex(_) | IconEdit::Color(Some(_)) => {
            let (label, color) = match edit {
                IconEdit::Color(Some(index)) => {
                    let name = crate::commands::TEAM_COLORS[*index as usize].to_owned();
                    (name.clone(), name)
                }
                IconEdit::Hex(value) => {
                    let hex = format!("{:06X}", value & 0xffffff);
                    (hex.clone(), format!("#{hex}"))
                }
                _ => unreachable!(),
            };
            let mut data = Compound::new();
            data.insert("text", string(&label));
            data.insert("color", string(&color));
            translated(
                "commands.waypoint.modify.color",
                "Waypoint color is now %s",
                [Arg(Tag::Compound(data), label)],
            )
        }
    };
    reply.value = 0;
    reply
}

fn entry(Arg(label, name): Arg, dimension: &str, position: [f64; 3], color: Option<i32>) -> Arg {
    let mut data = match label {
        Tag::Compound(c) => c,
        literal => {
            let mut c = Compound::new();
            c.insert("text", literal);
            c
        }
    };
    let [x, y, z] = position.map(|n| n.floor() as i32);
    let mut click = Compound::new();
    click.insert("action", string("suggest_command"));
    click.insert(
        "command",
        string(&format!("/execute in {dimension} run tp @s {x} {y} {z}")),
    );
    data.insert("click_event", Tag::Compound(click));
    let mut hover = Compound::new();
    hover.insert("action", string("show_text"));
    hover.insert(
        "value",
        Tag::Compound(team::translation("chat.coordinates.tooltip", vec![])),
    );
    data.insert("hover_event", Tag::Compound(hover));
    data.insert(
        "color",
        string(&format!("#{:06X}", color.unwrap_or(-1) & 0xffffff)),
    );
    Arg(Tag::Compound(data), name)
}

pub(in crate::play) fn list_waypoints(
    world: &World,
    roster: &Roster,
    sender: Option<i32>,
) -> Reply {
    let dimension = world.dimension().id();
    let mut labels = Vec::new();
    for (name, pos, color) in roster.waypoints(world.dimension(), sender) {
        labels.push(entry(
            team::member(&name, true, None),
            dimension,
            pos,
            color,
        ));
    }
    for source in world.mob_waypoints(true).iter() {
        let arg = if let Some(name) = &source.name {
            text(name)
        } else {
            let name = source
                .kind
                .trim_start_matches("minecraft:")
                .replace('_', " ");
            Arg(
                Tag::Compound(team::translation(
                    &format!("entity.{}", source.kind.replace(':', ".")),
                    vec![],
                )),
                name,
            )
        };
        labels.push(entry(arg, dimension, source.pose.pos, source.icon.color));
    }
    let count = labels.len();
    let mut reply = if count == 0 {
        translated(
            "commands.waypoint.list.empty",
            "No waypoints in %s",
            [text(dimension)],
        )
    } else {
        translated(
            "commands.waypoint.list.success",
            "%s waypoint(s) in %s: %s",
            [team::count(count), text(dimension), team::list(labels)],
        )
    };
    reply.value = count as i32;
    reply
}
