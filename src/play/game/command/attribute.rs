//! AttributeCommand. Resolve the selector once, and execute the edit on the
//! controlling player's connection or the selected living entity's owner.
use super::{Player, Roster, Session, World, mailbox, targets, team};
use crate::attributes::{Attributes, Key, Native};
use crate::commands::attribute::{Action, Request};
use crate::nbt::Tag;
use crate::play::dimensions::Worlds;
use std::io;
use team::{Arg, Reply, failure, translated};

#[derive(Clone)]
pub(in crate::play) struct Task {
    id: i32,
    key: Key,
    action: Action,
}

fn number(n: f64) -> Arg {
    Arg(Tag::Double(n.to_bits()), format!("{n:?}"))
}

fn modify(
    attributes: &mut Attributes,
    key: Key,
    native: &Native,
    action: Action,
    name: Arg,
) -> Reply {
    let path = key.id().trim_start_matches("minecraft:");
    let attr = Arg(
        Tag::Compound(team::translation(&format!("attribute.name.{path}"), vec![])),
        key.label().into(),
    );
    let found = |mut reply: Reply, n: f64, scale: f64| {
        reply.value = (n * scale) as i32;
        reply
    };
    let id_arg = |s: String| Arg(team::string(&s), s);
    let missing = |id: &str| {
        failure(format!(
            "Attribute {} for entity {} has no modifier {id}",
            attr.1, name.1
        ))
    };
    match action {
        Action::Value(scale) => {
            let value = attributes.value(key, native);
            found(
                translated(
                    "commands.attribute.value.get.success",
                    "The value of attribute %s for entity %s is %s",
                    [attr, name, number(value)],
                ),
                value,
                scale,
            )
        }
        Action::Base(scale) => {
            let base = attributes.base(key, native.base);
            found(
                translated(
                    "commands.attribute.base_value.get.success",
                    "The base value of attribute %s for entity %s is %s",
                    [attr, name, number(base)],
                ),
                base,
                scale,
            )
        }
        Action::Set(value) => {
            attributes.set(key, value);
            translated(
                "commands.attribute.base_value.set.success",
                "The base value for attribute %s for entity %s set to %s",
                [attr, name, number(value)],
            )
        }
        Action::Reset => {
            attributes.set(key, native.base);
            translated(
                "commands.attribute.base_value.reset.success",
                "The base value for attribute %s for entity %s reset to default %s",
                [attr, name, number(native.base)],
            )
        }
        Action::Add(modifier) => {
            let id = modifier.id.clone();
            if attributes.amount(key, native, &id).is_some() {
                return failure(format!(
                    "Modifier {id} is already present on attribute {} for entity {}",
                    attr.1, name.1
                ));
            }
            if !attributes.add(key, native.base, modifier) {
                return failure("Too many modifiers on this attribute");
            }
            translated(
                "commands.attribute.modifier.add.success",
                "Added modifier %s to attribute %s for entity %s",
                [id_arg(id), attr, name],
            )
        }
        Action::Remove(id) => {
            if !attributes.remove(key, &id) {
                return missing(&id);
            }
            translated(
                "commands.attribute.modifier.remove.success",
                "Removed modifier %s from attribute %s for entity %s",
                [id_arg(id), attr, name],
            )
        }
        Action::Modifier(id, scale) => {
            let Some(n) = attributes.amount(key, native, &id) else {
                return missing(&id);
            };
            found(
                translated(
                    "commands.attribute.modifier.value.get.success",
                    "The value of modifier %s on attribute %s for entity %s is %s",
                    [id_arg(id), attr, name, number(n)],
                ),
                n,
                scale,
            )
        }
    }
}

enum ResultTarget {
    Player(String, mailbox::Action),
    Completed(Reply),
}

fn select(
    worlds: &Worlds,
    resolve: impl FnOnce(&crate::commands::data::Selector) -> Vec<targets::Target>,
    request: Request,
) -> ResultTarget {
    let Request {
        target,
        key,
        action,
    } = request;
    let mut list = resolve(&target);
    if list.len() != 1 {
        return ResultTarget::Completed(mailbox::missing_entity());
    }
    let t = list.pop().unwrap();
    if let Some(name) = t.player {
        if !key.player() {
            return ResultTarget::Completed(failure(format!(
                "Entity {name} has no attribute {}",
                key.label()
            )));
        }
        return ResultTarget::Player(
            name,
            mailbox::Action::Attribute(Box::new(Task {
                id: t.actor.id,
                key,
                action,
            })),
        );
    }
    let Some(mount) = worlds.get(t.dimension) else {
        return ResultTarget::Completed(mailbox::missing_entity());
    };
    let label = t.label();
    if crate::mobs::Kind::from_id(t.actor.kind).is_none() {
        return ResultTarget::Completed(failure(format!(
            "{} is not a valid entity for this command",
            label.1
        )));
    }
    let reply = mount
        .world
        .access_attributes(t.actor, action.writes(), move |mob| {
            let name = mob
                .custom_name
                .as_ref()
                .map_or(label, |name| Arg(team::string(name), name.to_owned()));
            let Some(native) = mob.native_attribute(key) else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("Entity {} has no attribute {}", name.1, key.label()),
                ));
            };
            let reply = modify(&mut mob.attributes, key, &native, action, name);
            if reply.failed {
                return Err(reply.console().unwrap_err());
            }
            Ok(reply)
        })
        .unwrap_or_else(|e| failure(e.to_string()));
    ResultTarget::Completed(reply)
}

pub(super) fn player(
    player: &mut Player,
    session: &mut Session<'_>,
    source: &super::execute::Source,
    request: Request,
) -> io::Result<()> {
    let Some(worlds) = session.worlds else {
        return session.command_reply(failure("World unavailable"));
    };
    match select(
        worlds,
        |selector| source.select_arg(session, selector, false),
        request,
    ) {
        ResultTarget::Player(name, action) => player.target_command(session, &name, action),
        ResultTarget::Completed(reply) => session.command_reply(reply),
    }
}

pub(in crate::play) fn console(
    worlds: &Worlds,
    world: &World,
    roster: &Roster,
    origin: [f64; 3],
    request: Request,
) -> io::Result<String> {
    match select(
        worlds,
        |selector| targets::select(worlds, world, roster, None, origin, selector),
        request,
    ) {
        ResultTarget::Player(name, action) => mailbox::console(world, roster, &name, action),
        ResultTarget::Completed(reply) => reply.console(),
    }
}

pub(super) fn apply_player(
    player: &mut Player,
    session: &mut Session<'_>,
    task: Task,
    receipt: Option<mailbox::Receipt>,
) -> io::Result<()> {
    if receipt.as_ref().is_some_and(|r| !r.pending()) {
        return Ok(());
    }
    let slot = session.slot;
    let handle = slot.entity_handle();
    let at = session.view.center;
    let key = task.key;
    let mut next = player.attributes.clone();
    let native = player.live_attribute(key, session)?;
    let name = team::member(&slot.name, true, session.time.teams().by_member(&slot.name));
    let write = task.action.writes();
    let result = if task.id != slot.id {
        None
    } else {
        slot.on_owner(&session.world.live, move || {
            handle.while_attached(at, || {
                let reply = modify(&mut next, key, &native, task.action, name);
                (next, reply)
            })
        })?
    };
    let mut old = None;
    let reply = match result {
        Some((new, reply)) => {
            if write && !reply.failed {
                old = Some(std::mem::replace(&mut player.attributes, new));
            }
            reply
        }
        None => mailbox::missing_entity(),
    };
    let changed = old.is_some();
    if let Some(receipt) = receipt {
        if !receipt.accept(reply, || {
            if let Some(old) = old {
                player.attributes = old;
            }
        }) {
            return Ok(());
        }
    } else {
        session.command_reply(reply)?;
    }
    if changed {
        session.slot.remember_attributes(&player.attributes);
        player.attributes.cap_absorption(&mut player.life.effects);
        if key == Key::MaxHealth {
            player.life.state.health = player.life.state.health.min(player.max_health());
            player.sync_max_health(session)?;
            player.sync_health(session)?;
        }
        if key == Key::Scale {
            player.resolve_stance(session)?;
        }
        player.publish_attributes(session)?;
        session.publish(player);
    }
    Ok(())
}

pub(in crate::play::game) fn suggest(
    player: &Player,
    session: &mut Session<'_>,
    id: i32,
    input: &str,
) -> io::Result<()> {
    let commands = session.input_commands(true)?;
    let packet = commands.attribute_suggestions(
        id,
        input,
        &session.slot.names(),
        session.registry,
        |selector, key| {
            let Some(worlds) = session.worlds else {
                return Vec::new();
            };
            let slot = session.slot;
            let selected = targets::select(
                worlds,
                session.world,
                &slot.roster,
                Some(slot.id),
                player.pose.pos,
                &selector,
            );
            let [target] = selected.as_slice() else {
                return Vec::new();
            };
            if target.player.is_some() {
                if !key.player() {
                    return Vec::new();
                }
                if target.actor.id == slot.id {
                    return player
                        .live_attribute(key, session)
                        .map(|native| player.attributes.names(key, &native))
                        .unwrap_or_default();
                }
                return slot
                    .roster
                    .attribute_values(target.actor.id, target.actor.uuid)
                    .map(|a| a.names(key, &Native::new(0.)))
                    .unwrap_or_default();
            }
            let Some(mount) = worlds.get(target.dimension) else {
                return Vec::new();
            };
            mount
                .world
                .access_attributes(target.actor, false, move |m| {
                    Ok(m.native_attribute(key)
                        .map(|n| m.attributes.names(key, &n))
                        .unwrap_or_default())
                })
                .unwrap_or_default()
        },
    );
    if let Some(packet) = packet {
        session.conn.send(15, &packet)?
    }
    Ok(())
}
