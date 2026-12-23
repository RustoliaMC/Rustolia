//! MsgCommand sends two differently decorated messages. Neither is public
//! chat or command feedback, and a reconnect must never inherit a delivery.
use super::{Roster, Session, mailbox, team, time};
use crate::nbt::{Compound, Tag, write_network};
use crate::play::roster::ChatVisibility;
use crate::registry::RegistrySnapshot;
use std::io;
use std::sync::Arc;
use team::{Arg, string};

const DISGUISED_CHAT: u32 = 33;

pub(super) fn receive(session: &mut Session<'_>, packet: &[u8]) -> io::Result<()> {
    if session.slot.chat_visibility() == ChatVisibility::Full {
        session.conn.send(DISGUISED_CHAT, packet)?;
    }
    Ok(())
}

pub(super) fn selectors(session: &Session<'_>) -> io::Result<bool> {
    if session.slot.operator_level().is_none_or(|n| n >= 2) {
        return Ok(true);
    }
    let Some(provider) = session.permissions.cloned() else {
        return Ok(false);
    };
    let id = session.slot.id;
    session.slot.require_location(session.view.center)?;
    session.slot.on_owner(&session.world.live, move || {
        provider(id, "minecraft.command.selector") == Some(true)
    })
}

// MessageArgument resolves selectors in the message only for a source
// with the native selector permission. Bound repeated @a expansion.
pub(super) fn content(
    text: &str,
    source: Option<&str>,
    roster: &Roster,
    label: &impl Fn(&str) -> Arg,
) -> Option<Arg> {
    let mut budget = 1024usize;
    let mut read = 0;
    let mut fields = Compound::new();
    let mut extra = vec![];
    let mut plain = String::new();
    let mut players = None;
    for (start, _) in text.match_indices('@') {
        let Some(selector @ (b'a' | b's')) = text.as_bytes().get(start + 1).copied() else {
            continue;
        };
        if text.as_bytes().get(start + 2) == Some(&b'[') {
            continue;
        }
        let literal = &text[read..start];
        if extra.is_empty() {
            fields.insert("text", string(literal));
        } else if !literal.is_empty() {
            extra.push(string(literal));
        }
        plain.push_str(literal);
        let Arg(component, display) = if selector == b's' {
            source.map_or_else(|| Arg(string(""), String::new()), label)
        } else {
            let all = players.get_or_insert_with(|| roster.command_targets(None, "@a"));
            budget = budget.checked_sub(all.len())?;
            team::list(all.iter().map(|(name, _)| label(name)).collect())
        };
        extra.push(component);
        plain.push_str(&display);
        read = start + 2;
    }
    if extra.is_empty() {
        return Some(Arg(string(text), text.to_owned()));
    }
    if read < text.len() {
        extra.push(string(&text[read..]));
        plain.push_str(&text[read..]);
    }
    fields.insert("extra", Tag::List(extra));
    Some(Arg(Tag::Compound(fields), plain))
}

use crate::play::game::chat::bound;
use crate::protocol::chat::Delivery;

fn prepare(
    session: &mut Session<'_>,
    source: &super::execute::Source,
    text: &str,
) -> io::Result<Option<Delivery>> {
    let Some(message) = session.command_message(text)? else {
        return Ok(None);
    };
    let unsigned = if text.contains('@') && (source.sign || selectors(session)?) {
        let teams = session.time.teams();
        let label = |name: &str| team::member(name, true, teams.by_member(name));
        let Some(Arg(component, _)) =
            content(text, Some(&session.slot.name), &session.slot.roster, &label)
        else {
            session.command_reply(team::failure("Too many players in message"))?;
            return Ok(None);
        };
        if component == string(text) {
            None
        } else {
            Some(Arc::new(component))
        }
    } else {
        None
    };
    Ok(Some(Delivery {
        message,
        unsigned,
        bound: Arc::default(),
    }))
}

pub(super) fn player(
    session: &mut Session<'_>,
    source: &super::execute::Source,
    target: &str,
    text: &str,
) -> io::Result<()> {
    if target.starts_with('@') && !source.sign && !selectors(session)? {
        return session.command_reply(team::argument_error(
            "argument.entity.selector.not_allowed",
            vec![],
            "Selector not allowed".into(),
        ));
    }
    let slot = session.slot;
    let targets = source.select(session, target, true);
    if targets.is_empty() {
        return session.command_reply(mailbox::missing_player());
    }
    let Some(mut incoming) = prepare(session, source, text)? else {
        return Ok(());
    };
    let teams = session.time.teams();
    let label = |name: &str| team::member(name, true, teams.by_member(name)).0;
    let sender = label(&slot.name);
    incoming.bound = bound(
        session.registry,
        Some("minecraft:msg_command_incoming"),
        &sender,
        None,
    )?;
    for target in targets {
        let Some(name) = target.player else { continue };
        let id = target.actor.id;
        let mut outgoing = incoming.clone();
        outgoing.bound = bound(
            session.registry,
            Some("minecraft:msg_command_outgoing"),
            &sender,
            Some(&label(&name)),
        )?;
        slot.queue_chat(Some(slot.id), outgoing);
        slot.queue_chat(Some(id), incoming.clone());
    }
    Ok(())
}

pub(super) fn broadcast(
    session: &mut Session<'_>,
    source: &super::execute::Source,
    kind: &str,
    text: &str,
) -> io::Result<()> {
    let Some(mut delivery) = prepare(session, source, text)? else {
        return Ok(());
    };
    let name = &session.slot.name;
    let sender = team::member(name, true, session.time.teams().by_member(name)).0;
    delivery.bound = bound(session.registry, Some(kind), &sender, None)?;
    session.slot.queue_chat(None, delivery);
    Ok(())
}

pub(super) fn to_team(
    session: &mut Session<'_>,
    source: &super::execute::Source,
    text: &str,
) -> io::Result<()> {
    let slot = session.slot;
    let teams = session.time.teams();
    let Some(group) = teams.by_member(&slot.name) else {
        return session.command_reply(team::argument_error(
            "commands.teammsg.failed.noteam",
            vec![],
            "You are not on a team".into(),
        ));
    };
    let Some(mut delivery) = prepare(session, source, text)? else {
        return Ok(());
    };
    let sender = team::member(&slot.name, true, Some(group)).0;
    let mut label = team::label(group).0;
    if let Tag::Compound(fields) = &mut label {
        let mut hover = Compound::new();
        hover.insert("action", string("show_text"));
        hover.insert(
            "value",
            Tag::Compound(team::translation("chat.type.team.hover", vec![])),
        );
        fields.insert("hover_event", Tag::Compound(hover));
        let mut click = Compound::new();
        click.insert("action", string("suggest_command"));
        click.insert("command", string("/teammsg "));
        fields.insert("click_event", Tag::Compound(click));
    }
    let incoming = bound(
        session.registry,
        Some("minecraft:team_msg_command_incoming"),
        &sender,
        Some(&label),
    )?;
    let outgoing = bound(
        session.registry,
        Some("minecraft:team_msg_command_outgoing"),
        &sender,
        Some(&label),
    )?;
    for (id, name) in slot.roster.chat_targets(slot.id, "@a") {
        if id == slot.id {
            delivery.bound = outgoing.clone();
        } else if teams
            .by_member(&name)
            .is_some_and(|other| group.name == other.name)
        {
            delivery.bound = incoming.clone();
        } else {
            continue;
        }
        slot.queue_chat(Some(id), delivery.clone());
    }
    Ok(())
}

pub(in crate::play) fn console_emote(
    registry: &RegistrySnapshot,
    time: &time::Time,
    roster: &Roster,
    text: &str,
) -> io::Result<String> {
    console_send(registry, time, roster, None, text)
}

fn console_send(
    registry: &RegistrySnapshot,
    time: &time::Time,
    roster: &Roster,
    selected: Option<Vec<super::targets::Target>>,
    text: &str,
) -> io::Result<String> {
    let emote = selected.is_none();
    let targets = if let Some(selected) = selected {
        selected
            .into_iter()
            .filter_map(|target| {
                let name = target.player?;
                roster.selector_state(target.actor.id, target.actor.uuid)?;
                let inbox = roster.command_target(&name)?;
                Some((name, inbox))
            })
            .collect()
    } else {
        roster.command_targets(None, "@a")
    };
    if !emote && targets.is_empty() {
        return mailbox::missing_player().console();
    }
    let teams = time.teams();
    let label = |name: &str| team::member(name, true, teams.by_member(name));
    let Some(Arg(component, plain)) = content(text, None, roster, &label) else {
        return team::failure("Too many players in message").console();
    };
    let kind = if emote {
        "minecraft:emote_command"
    } else {
        "minecraft:msg_command_incoming"
    };
    let mut packet = write_network(&component).map_err(io::Error::other)?;
    packet.extend_from_slice(&bound(registry, Some(kind), &string("Server"), None)?.wire);
    let packet: Arc<[u8]> = packet.into();
    let mut lines = Vec::new();
    for (target, tx) in targets {
        if !emote {
            lines.push(format!("You whisper to {}: {plain}", label(&target).1));
        }
        if tx
            .try_send(mailbox::Request::Whisper(packet.clone()))
            .is_err()
        {
            return team::failure(format!("Could not deliver message to {target}")).console();
        }
    }
    if emote {
        Ok(format!("* Server {plain}"))
    } else {
        Ok(lines.join("\n"))
    }
}

pub(in crate::play) fn console(
    registry: &RegistrySnapshot,
    time: &time::Time,
    roster: &Roster,
    targets: Vec<super::targets::Target>,
    text: &str,
) -> io::Result<String> {
    console_send(registry, time, roster, Some(targets), text)
}
