//! ServerRecipeBook counts display variants, not parent keys. Multiple
//! targets share a resolved selection in RecipeManager order.
use super::{Player, Session, World, mailbox, team};
use crate::nbt::Tag;
use crate::play::game::recipe_book::displays;
use std::{io, sync::Arc};
use team::{Arg, Reply, failure, string};

pub(super) fn names(world: &World) -> impl Iterator<Item = &str> {
    world
        .registry
        .as_deref()
        .and_then(|r| r.entries("minecraft:recipe"))
        .unwrap_or_default()
        .iter()
        .map(String::as_str)
        .filter(move |name| !displays(world, name).is_empty())
}

pub(in crate::play) fn action(
    world: &World,
    give: bool,
    recipe: Option<String>,
) -> Result<mailbox::Action, Reply> {
    let names = if let Some(recipe) = recipe {
        if displays(world, &recipe).is_empty() {
            return Err(team::argument_error(
                "recipe.notFound",
                vec![string(&recipe)],
                format!("Unknown recipe: {recipe}"),
            ));
        }
        vec![recipe]
    } else {
        let mut names: Vec<_> = names(world).map(str::to_owned).collect();
        names.sort_unstable_by_key(|name| displays(world, name)[0].id);
        names
    };
    Ok(mailbox::Action::Recipe(give, names.into()))
}

fn unchanged(give: bool) -> Reply {
    failure(if give {
        "No new recipes were learned"
    } else {
        "No recipes could be forgotten"
    })
}

fn number(n: i32) -> Arg {
    Arg(Tag::Int(n), n.to_string())
}

fn success(give: bool, total: i32, recipient: Arg, multiple: bool) -> Reply {
    let (action, text) = if give {
        ("give", "Unlocked %s recipe(s) for %s")
    } else {
        ("take", "Took %s recipe(s) from %s")
    };
    let (kind, suffix) = if multiple {
        ("multiple", " players")
    } else {
        ("single", "")
    };
    let mut reply = team::translated(
        &format!("commands.recipe.{action}.success.{kind}"),
        &format!("{text}{suffix}"),
        [number(total), recipient],
    );
    reply.value = total;
    reply
}

pub(super) struct Tracker {
    give: bool,
    players: i32,
    total: i32,
    first: Option<Reply>,
}
impl Tracker {
    pub(super) fn new(give: bool) -> Self {
        Self {
            give,
            players: 0,
            total: 0,
            first: None,
        }
    }
    pub(super) fn track(&mut self, reply: Reply) {
        if !reply.failed {
            self.players += 1;
            self.total = self.total.wrapping_add(reply.value);
            if self.players == 1 {
                self.first = Some(reply);
            }
        }
    }
    pub(super) fn finish(self) -> Reply {
        match self.players {
            0 => unchanged(self.give),
            1 => self.first.expect("single recipe recipient"),
            n => success(self.give, self.total, number(n), true),
        }
    }
}

impl Player {
    pub(super) fn apply_recipes(
        &mut self,
        session: &mut Session<'_>,
        give: bool,
        names: Arc<[String]>,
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
        } else {
            if receipt.as_ref().is_some_and(|r| !r.pending()) {
                return Ok(());
            }
            // The limited-crafting menu caches a monotonically growing set by
            // length. Refresh any pending discoveries before removing keys.
            if !give {
                self.refresh_crafting_limit(session)?;
            }
            let count = if give {
                self.award_displays(session, names.iter().map(String::as_str))?
            } else {
                self.take_displays(session, &names)?
            };
            if count == 0 {
                unchanged(give)
            } else {
                self.refresh_crafting_limit(session)?;
                let member =
                    team::member(&slot.name, true, session.time.teams().by_member(&slot.name));
                success(give, count as i32, member, false)
            }
        };
        if let Some(receipt) = receipt {
            receipt.accept(reply, || {});
            Ok(())
        } else {
            session.command_reply(reply)
        }
    }
}
