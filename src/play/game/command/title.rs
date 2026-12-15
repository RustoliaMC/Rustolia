//! Clientbound title packets are independent of chat visibility. Canvas
//! resolves the component on each target with that player as score wildcard.
use super::{Player, Session, mailbox, team};
use crate::commands::{TitleAction, TitlePosition};
use crate::nbt::{self, Compound, Tag};
use std::{io, sync::Arc};
use team::{Arg, Reply, string};

fn feedback(action: &TitleAction, target: Arg, multiple: bool) -> Reply {
    let (key, text) = match action {
        TitleAction::Clear => ("cleared", "Cleared titles for %s"),
        TitleAction::Reset => ("reset", "Reset title options for %s"),
        TitleAction::Times(_) => ("times", "Changed title display times for %s"),
        TitleAction::Show(kind, _) => match kind {
            TitlePosition::Title => ("show.title", "Showing new title for %s"),
            TitlePosition::Subtitle => ("show.subtitle", "Showing new subtitle for %s"),
            TitlePosition::ActionBar => ("show.actionbar", "Showing new actionbar title for %s"),
        },
    };
    let (kind, suffix) = if multiple {
        ("multiple", " players")
    } else {
        ("single", "")
    };
    team::translated(
        &format!("commands.title.{key}.{kind}"),
        &format!("{text}{suffix}"),
        [target],
    )
}

pub(super) struct Tracker {
    action: Arc<TitleAction>,
    count: usize,
    first: Option<Reply>,
}

impl Tracker {
    pub(super) fn new(action: Arc<TitleAction>) -> Self {
        Self {
            action,
            count: 0,
            first: None,
        }
    }

    pub(super) fn track(&mut self, reply: Reply) {
        if !reply.failed {
            self.count += 1;
            if self.count == 1 {
                self.first = Some(reply);
            }
        } else if self.first.is_none() {
            self.first = Some(reply);
        }
    }

    pub(super) fn finish(self) -> Reply {
        if self.count <= 1 {
            self.first.unwrap_or_else(mailbox::missing_player)
        } else {
            feedback(&self.action, team::count(self.count), true)
        }
    }
}

fn score(session: &Session<'_>, source: Option<&str>, data: &Compound) -> Option<Tag> {
    let (Some(Tag::String(name)), Some(Tag::String(objective))) =
        (data.get("name"), data.get("objective"))
    else {
        return None;
    };
    let name = name.to_string_lossy();
    let owner = match name.as_str() {
        "*" => session.slot.name.as_str(),
        "@s" => source.unwrap_or("@s"),
        name => name,
    };
    let value = session
        .time
        .objectives()
        .score(owner, &objective.to_string_lossy());
    Some(string(&value.map(|n| n.to_string()).unwrap_or_default()))
}

fn selector(
    session: &Session<'_>,
    source: Option<&str>,
    pattern: &str,
    budget: &mut usize,
) -> Option<Tag> {
    let teams = session.time.teams();
    let label = |name: &str| team::member(name, true, teams.by_member(name));
    if pattern == "@s" {
        return Some(source.map_or_else(|| string(""), |name| label(name).0));
    }
    let players = session.slot.names();
    if pattern == "@a" {
        // Bound repeated expansion of the global player list per recipient.
        *budget = budget.checked_sub(players.len())?;
        return Some(team::list(players.iter().map(|name| label(name)).collect()).0);
    }
    Some(
        players
            .iter()
            .find(|name| name.eq_ignore_ascii_case(pattern))
            .map_or_else(|| string(""), |name| label(name).0),
    )
}

fn resolve(
    session: &Session<'_>,
    source: Option<&str>,
    tag: &mut Tag,
    budget: &mut usize,
) -> Option<()> {
    let Tag::Compound(fields) = tag else {
        return Some(());
    };
    for field in ["extra", "with"] {
        if let Some(Tag::List(children)) = fields.get_mut(field) {
            for child in children {
                resolve(session, source, child, budget)?;
            }
        }
    }
    let value = if let Some(Tag::Compound(data)) = fields.remove("score") {
        score(session, source, &data)?
    } else if let Some(Tag::String(pattern)) = fields.remove("selector") {
        selector(session, source, &pattern.to_string_lossy(), budget)?
    } else {
        return Some(());
    };
    if fields.is_empty() {
        *tag = value;
        return Some(());
    }
    let mut output = match value {
        Tag::String(_) => [("text", value)].into_iter().collect::<Compound>(),
        Tag::Compound(component) => component,
        _ => return None,
    };
    for (key, child) in fields.iter() {
        if *key == "extra"
            && let Tag::List(more) = child
            && let Some(Tag::List(list)) = output.get_mut("extra")
        {
            list.extend_from_slice(more);
        } else {
            output.insert(key.clone(), child.clone());
        }
    }
    *tag = Tag::Compound(output);
    Some(())
}

fn resolved(session: &Session<'_>, source: Option<&str>, content: &Tag) -> Option<Vec<u8>> {
    let mut text = content.clone();
    let mut budget = 1024;
    resolve(session, source, &mut text, &mut budget)?;
    let bytes = nbt::write_network(&text).ok()?;
    (bytes.len() <= 262_144).then_some(bytes)
}

pub(super) fn tellraw(
    session: &mut Session<'_>,
    message: Arc<Tag>,
    source: Option<String>,
    receipt: Option<mailbox::Receipt>,
) -> io::Result<()> {
    // TellRawCommand targets active connections directly, regardless of
    // command feedback. The receiver's system chat visibility still applies.
    let reply = if let Some(mut bytes) = resolved(session, source.as_deref(), &message) {
        if receipt.as_ref().is_some_and(|r| !r.pending()) {
            return Ok(());
        }
        session.send_system_message(&mut bytes)?;
        Reply::plain(String::new())
    } else {
        team::failure("Chat component is too large")
    };
    if let Some(receipt) = receipt {
        receipt.accept(reply, || {});
        Ok(())
    } else {
        session.command_reply(reply)
    }
}

fn packet(
    session: &Session<'_>,
    action: &TitleAction,
    source: Option<&str>,
) -> Option<(u32, Vec<u8>)> {
    Some(match action {
        TitleAction::Clear => (14, vec![0]),
        TitleAction::Reset => (14, vec![1]),
        TitleAction::Times(ticks) => (
            117,
            ticks.iter().copied().flat_map(i32::to_be_bytes).collect(),
        ),
        TitleAction::Show(kind, content) => {
            let bytes = resolved(session, source, content)?;
            let id = match kind {
                TitlePosition::ActionBar => 89,
                TitlePosition::Subtitle => 114,
                TitlePosition::Title => 116,
            };
            (id, bytes)
        }
    })
}

impl Player {
    pub(super) fn apply_title(
        &mut self,
        session: &mut Session<'_>,
        action: Arc<TitleAction>,
        source: Option<String>,
        receipt: Option<mailbox::Receipt>,
    ) -> io::Result<()> {
        let slot = session.slot;
        let at = session.view.center;
        let entity = slot.entity_handle();
        let attached = slot.on_owner(&session.world.live, move || {
            entity.while_attached(at, || ())
        })?;
        let reply = if attached.is_none() {
            mailbox::missing_player()
        } else if let Some((id, bytes)) = packet(session, &action, source.as_deref()) {
            if receipt.as_ref().is_some_and(|r| !r.pending()) {
                return Ok(());
            }
            session.conn.send(id, &bytes)?;
            feedback(
                &action,
                team::member(&slot.name, true, session.time.teams().by_member(&slot.name)),
                false,
            )
        } else {
            team::failure("Title component is too large")
        };
        if let Some(receipt) = receipt {
            receipt.accept(reply, || {});
            Ok(())
        } else {
            session.command_reply(reply)
        }
    }
}
