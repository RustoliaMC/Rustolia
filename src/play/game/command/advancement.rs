//! Resolve one immutable selection for the whole command. Each recipient
//! mutates its own progress and awards rewards on its own player connection.
use super::{Player, Session, mailbox, team};
use crate::advancements::{Advancements, Definition};
use crate::commands::AdvancementScope;
use crate::nbt::Tag;
use crate::play::dimensions::Worlds;
use std::collections::HashMap;
use std::io;
use std::sync::Arc;
use team::{Arg, Reply, argument_error, failure, string};

pub(super) fn catalog(worlds: Option<&Worlds>) -> Option<Arc<Advancements>> {
    worlds?.primary().active_advancements()
}

pub(in crate::play) struct Selection {
    grant: bool,
    ids: Vec<String>,
    criterion: Option<String>,
    single: Option<Arg>,
    quiet: bool,
}

fn label(definition: &Definition) -> Arg {
    Arg(definition.name.clone(), definition.name_plain.clone())
}

fn number(n: usize) -> Arg {
    Arg(Tag::Int(n as i32), n.to_string())
}

// AdvancementCommands.getAdvancements collects the immediate parent first,
// then its ancestors, then the target and a depth-first walk of its children.
fn selected(tree: &Advancements, scope: &AdvancementScope) -> Result<Vec<String>, Reply> {
    use AdvancementScope::*;
    let id = match scope {
        Everything => return Ok(tree.definitions().map(|d| d.id.clone()).collect()),
        From(id) | Through(id) | Until(id) | Only(id, _) => id,
    };
    let Some(target) = tree.get(id) else {
        return Err(argument_error(
            "advancement.advancementNotFound",
            vec![string(id)],
            format!("Unknown advancement: {id}"),
        ));
    };
    if let Only(_, Some(key)) = scope
        && !target.criteria.contains(key)
    {
        return Err(argument_error(
            "commands.advancement.criterionNotFound",
            vec![target.name.clone(), string(key)],
            format!(
                "The advancement {} does not contain the criterion '{key}'",
                target.name_plain
            ),
        ));
    }
    let mut ids = vec![];
    if target.attached && matches!(scope, Until(_) | Through(_)) {
        let mut node = target;
        while let Some(parent) = node.parent.as_deref().and_then(|name| tree.get(name)) {
            ids.push(parent.id.clone());
            node = parent;
        }
    }
    ids.push(id.clone());
    if target.attached && matches!(scope, From(_) | Through(_)) {
        let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
        for node in tree.definitions() {
            if node.attached
                && let Some(parent) = &node.parent
            {
                children.entry(parent).or_default().push(&node.id);
            }
        }
        let mut stack = vec![id.as_str()];
        while let Some(current) = stack.pop() {
            if current != id.as_str() {
                ids.push(current.to_owned());
            }
            if let Some(next) = children.get(current) {
                stack.extend(next.iter().rev().copied());
            }
        }
    }
    Ok(ids)
}

pub(in crate::play) fn action(
    worlds: &Worlds,
    grant: bool,
    scope: AdvancementScope,
) -> Result<mailbox::Action, Reply> {
    let tree = catalog(Some(worlds)).ok_or_else(|| failure("Advancements are unavailable"))?;
    let ids = selected(&tree, &scope)?;
    let single = if let [id] = ids.as_slice() {
        tree.get(id).map(label)
    } else {
        None
    };
    let quiet = grant && matches!(scope, AdvancementScope::Everything);
    let criterion = match scope {
        AdvancementScope::Only(_, key) => key,
        _ => None,
    };
    Ok(mailbox::Action::Advancement(Arc::new(Selection {
        grant,
        ids,
        criterion,
        single,
        quiet,
    })))
}

impl Selection {
    fn reply(&self, target: Arg, many: bool, changed: bool) -> Reply {
        let (verb, past, preposition, condition) = if self.grant {
            ("grant", "Granted", "to", "already have")
        } else {
            ("revoke", "Revoked", "from", "don't have")
        };
        let players = if many { " players" } else { "" };
        let mut args = vec![];
        let (key, object, pronoun) = if let Some(Arg(name, plain)) = &self.single {
            let (kind, text) = if let Some(criterion) = &self.criterion {
                args.push(Arg(string(criterion), criterion.clone()));
                ("criterion", "criterion '%s' of advancement %s")
            } else {
                (
                    "one",
                    if changed {
                        "the advancement %s"
                    } else {
                        "advancement %s"
                    },
                )
            };
            args.push(Arg(name.clone(), plain.clone()));
            (kind, text, "it")
        } else {
            args.push(number(self.ids.len()));
            ("many", "%s advancements", "them")
        };
        args.push(target);
        let recipients = if many { "many" } else { "one" };
        if changed {
            team::translated(
                &format!("commands.advancement.{verb}.{key}.to.{recipients}.success"),
                &format!("{past} {object} {preposition} %s{players}"),
                args,
            )
        } else {
            // AbstractCommandExecution sends exceptions from onComplete
            // through CommandSyntaxException.getMessage().
            let pattern = format!(
                "Couldn't {verb} {object} {preposition} %s{players} as they {condition} {pronoun}"
            );
            let mut parts = pattern.split("%s");
            let mut text = parts.next().unwrap().to_string();
            for Arg(_, value) in args {
                text.push_str(&value);
                text.push_str(parts.next().expect("advancement feedback placeholder"));
            }
            failure(text)
        }
    }
}

pub(super) struct Tracker {
    selection: Arc<Selection>,
    recipients: usize,
    changed: usize,
    first: Option<Reply>,
}

impl Tracker {
    pub(super) fn new(selection: Arc<Selection>) -> Self {
        Self {
            selection,
            recipients: 0,
            changed: 0,
            first: None,
        }
    }

    pub(super) fn track(&mut self, reply: Reply) {
        self.recipients += 1;
        self.changed += usize::from(!reply.failed);
        if self.recipients == 1 || (!reply.failed && self.changed == 1) {
            self.first = Some(reply);
        }
    }

    pub(super) fn finish(self) -> Reply {
        if self.recipients == 1 || self.changed == 1 {
            return self.first.expect("single advancement recipient");
        }
        let n = if self.changed > 0 {
            self.changed
        } else {
            self.recipients
        };
        self.selection.reply(number(n), true, self.changed > 0)
    }
}

impl Player {
    pub(super) fn advancement_command(
        &mut self,
        session: &mut Session<'_>,
        source: &super::execute::Source,
        target: &str,
        grant: bool,
        scope: AdvancementScope,
    ) -> io::Result<()> {
        let Some(worlds) = session.worlds else {
            return session.command_reply(failure("Advancements are unavailable"));
        };
        match action(worlds, grant, scope) {
            Ok(action) => self.selected_command(session, source, target, action),
            Err(error) => session.command_reply(error),
        }
    }

    pub(super) fn apply_advancement(
        &mut self,
        session: &mut Session<'_>,
        selection: Arc<Selection>,
        receipt: Option<mailbox::Receipt>,
    ) -> io::Result<()> {
        let slot = session.slot;
        let at = session.view.center;
        let entity = slot.entity_handle();
        let attached = slot.on_owner(&session.world.live, move || {
            entity.while_attached(at, || ())
        })?;
        let reply = if attached.is_none() || self.advancements.is_none() {
            mailbox::missing_player()
        } else {
            // Once begun, the command is a single owner action. Do not start
            // awarding recipes or experience for an abandoned remote request.
            if receipt.as_ref().is_some_and(|r| !r.pending()) {
                return Ok(());
            }
            if selection.quiet {
                self.flush_advancements(session, true)?;
            }
            let mut changed = false;
            for id in &selection.ids {
                // Action.GRANT counts a whole incomplete advancement even if
                // every award is vetoed. Explicit criteria use award's result.
                if selection.grant && selection.criterion.is_none() {
                    changed |= self.advancements.as_ref().is_some_and(|p| !p.done(id));
                }
                changed |= self.change_advancement(
                    session,
                    id,
                    selection.criterion.as_deref(),
                    selection.grant,
                )?;
            }
            if selection.quiet {
                self.flush_advancements(session, false)?;
            }
            let player = team::member(&slot.name, true, session.time.teams().by_member(&slot.name));
            selection.reply(player, false, changed)
        };
        if let Some(receipt) = receipt {
            receipt.accept(reply, || {});
            Ok(())
        } else {
            session.command_reply(reply)
        }
    }
}
