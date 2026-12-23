use super::{
    Roster, Session, World, mailbox,
    targets::{self, Target},
    team,
};
use crate::auxiliary::EntityTags;
use crate::commands::{
    data::Selector,
    tags::{Action, Request},
};
use crate::play::dimensions::Worlds;
use std::collections::BTreeSet;
use team::{Arg, Reply, count, string, translated};

fn text(name: &str) -> Arg {
    Arg(string(name), name.to_owned())
}

enum Result {
    Changed,
    Listed(Vec<String>),
    Unchanged,
}

fn apply(tags: &mut EntityTags, action: &Action) -> Result {
    match action {
        Action::List => Result::Listed(tags.names().to_vec()),
        Action::Add(name) if tags.add(name) => Result::Changed,
        Action::Remove(name) if tags.remove(name) => Result::Changed,
        _ => Result::Unchanged,
    }
}

fn edit(worlds: &Worlds, roster: &Roster, t: &Target, action: Action) -> Option<Result> {
    let actor = t.actor;
    if t.player.is_some() {
        roster.command_tags(actor.id, actor.uuid, move |tags| apply(tags, &action))
    } else {
        let world = &worlds.get(t.dimension)?.world;
        world
            .access_data(actor, move |data| {
                let mut tags = EntityTags::read(data);
                let result = apply(&mut tags, &action);
                if matches!(result, Result::Changed) {
                    tags.write(data);
                }
                Ok(result)
            })
            .ok()
    }
}

pub(super) fn suggest(session: &Session<'_>, rest: &mut &str) -> Vec<String> {
    let Ok(selector) = Selector::read_entities(rest, true) else {
        return Vec::new();
    };
    let Some(name) = rest.strip_prefix("remove ") else {
        return Vec::new();
    };
    *rest = name;
    let Some(worlds) = session.worlds else {
        return Vec::new();
    };
    let roster = &session.slot.roster;
    let Some(sender) = roster
        .snapshots()
        .into_iter()
        .find(|p| p.id == session.slot.id)
    else {
        return Vec::new();
    };
    let mut all = BTreeSet::new();
    for t in targets::select(
        worlds,
        session.world,
        roster,
        Some(sender.id),
        sender.pos,
        &selector,
    ) {
        if let Some(tags) = tags_of(worlds, roster, &t) {
            all.extend(tags);
        }
    }
    all.into_iter().collect()
}

fn tags_of(worlds: &Worlds, roster: &Roster, t: &Target) -> Option<Vec<String>> {
    if t.player.is_some() {
        let (_, _, _, tags) = roster.selector_state(t.actor.id, t.actor.uuid)?;
        return Some(tags.lock().unwrap().names().to_vec());
    }
    worlds
        .get(t.dimension)?
        .world
        .selector_properties(t.actor)
        .map(|(_, _, tags)| tags.names().to_vec())
}

pub(in crate::play) fn run(
    worlds: &Worlds,
    world: &World,
    roster: &Roster,
    sender: Option<i32>,
    origin: [f64; 3],
    request: Request,
) -> Reply {
    let targets = targets::select(worlds, world, roster, sender, origin, &request.targets);
    if targets.is_empty() {
        return mailbox::missing_entity();
    }
    let mut all = BTreeSet::new();
    let mut affected = Vec::new();
    let mut value = 0;
    for target in &targets {
        match edit(worlds, roster, target, request.action.clone()) {
            Some(Result::Changed) => {
                affected.push(target);
                value += 1;
            }
            Some(Result::Listed(tags)) => {
                value += tags.len();
                affected.push(target);
                all.extend(tags);
            }
            _ => {}
        }
    }
    let single = affected.len() == 1;
    let label = || {
        if single {
            affected[0].label()
        } else {
            count(affected.len())
        }
    };
    let mut reply = match request.action {
        Action::List if affected.is_empty() => return mailbox::missing_entity(),
        Action::List if all.is_empty() && single => translated(
            "commands.tag.list.single.empty",
            "%s has no tags",
            [label()],
        ),
        Action::List if all.is_empty() => translated(
            "commands.tag.list.multiple.empty",
            "There are no tags on the %s entities",
            [label()],
        ),
        Action::List => {
            let tags = team::list(all.iter().map(|name| text(name)).collect());
            let args = [label(), count(all.len()), tags];
            if single {
                translated(
                    "commands.tag.list.single.success",
                    "%s has %s tag(s): %s",
                    args,
                )
            } else {
                translated(
                    "commands.tag.list.multiple.success",
                    "The %s entities have %s total tag(s): %s",
                    args,
                )
            }
        }
        Action::Add(_) if affected.is_empty() => team::argument_error(
            "commands.tag.add.failed",
            vec![],
            "Target either already has the tag or has too many tags".into(),
        ),
        Action::Remove(_) if affected.is_empty() => team::argument_error(
            "commands.tag.remove.failed",
            vec![],
            "Target does not have this tag".into(),
        ),
        Action::Add(name) if single => translated(
            "commands.tag.add.success.single",
            "Added tag '%s' to %s",
            [text(&name), label()],
        ),
        Action::Add(name) => translated(
            "commands.tag.add.success.multiple",
            "Added tag '%s' to %s entities",
            [text(&name), label()],
        ),
        Action::Remove(name) if single => translated(
            "commands.tag.remove.success.single",
            "Removed tag '%s' from %s",
            [text(&name), label()],
        ),
        Action::Remove(name) => translated(
            "commands.tag.remove.success.multiple",
            "Removed tag '%s' from %s entities",
            [text(&name), label()],
        ),
    };
    reply.value = value.min(i32::MAX as usize) as i32;
    reply
}

#[test]
fn decoration_and_tnt_tags_are_shared_with_data_and_selectors() -> std::io::Result<()> {
    use crate::commands::{Command, CommandSet};

    super::with_command_players(
        |_| Ok(()),
        |_, player, session, _, _| {
            let worlds = session.worlds.unwrap();
            let world = session.world;
            let roster = &session.slot.roster;
            let origin = player.pose.pos;
            for (kind, fields, property) in [
                ("item_frame", "{Fixed:1b,Facing:2b}", "Facing"),
                ("glow_item_frame", "{Fixed:1b,Facing:3b}", "Facing"),
                ("tnt", "{fuse:30000s}", "fuse"),
                ("end_crystal", "{ShowBottom:1b}", "ShowBottom"),
                ("cushion", "{}", "color"),
            ] {
                let input = format!("summon {kind} ~ ~ ~ {fields}");
                let Command::Summon { entity, pos } = CommandSet::all()
                    .parse(&input, origin, session.registry)
                    .unwrap()
                else {
                    panic!("expected summon");
                };
                let id = world.summon_command(&session.view, &entity, pos)?;
                let select = |tag: &str| {
                    let input = format!("@e[type=minecraft:{kind},tag={tag}]");
                    targets::console(worlds, world, roster, origin, &input, false)
                        .into_iter()
                        .find(|target| target.actor.id == id)
                };
                let target = select("!protected").unwrap();
                let change = |action| edit(worlds, roster, &target, action);
                assert!(matches!(
                    change(Action::Add("protected".into())),
                    Some(Result::Changed)
                ));
                assert!(select("protected").is_some());
                assert!(select("!protected").is_none());
                assert!(matches!(
                    change(Action::List), Some(Result::Listed(tags)) if tags == ["protected"]
                ));
                world.access_data(target.actor, move |data| {
                    assert!(data.get(property).is_some(), "{kind}");
                    assert!(data.get("UUID").is_some());
                    assert_eq!(EntityTags::read(data).names(), ["protected"]);
                    Ok(())
                })?;
                assert!(matches!(
                    change(Action::Remove("protected".into())),
                    Some(Result::Changed)
                ));
                assert!(select("protected").is_none());
                assert!(select("!protected").is_some());
            }
            Ok(())
        },
    )
}
