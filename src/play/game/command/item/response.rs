//! CommandResponseTracker counts holders with successful SlotAccess.set,
//! including writes of equal stacks. Single-holder feedback counts slots.
use super::super::give::item_description;
use super::*;
use crate::nbt::Tag;
use team::{Arg, count, translated};

fn known(edit: &Edit, registry: &RegistrySnapshot) -> Option<Arg> {
    if edit.known {
        item_description(registry, edit.items[0].as_ref())
    } else {
        None
    }
}

pub(super) fn block(edit: &Edit, registry: &RegistrySnapshot, pos: [i32; 3], n: usize) -> Reply {
    let [x, y, z] = pos.map(|i| Arg(Tag::Int(i), i.to_string()));
    let mut reply = if let Some(item) = known(edit, registry) {
        translated(
            "commands.item.block.replace.success.known_item",
            "Replaced %s slot(s) at %s, %s, %s with %s",
            [count(n), x, y, z, item],
        )
    } else if edit.mode == Mode::Modify {
        translated(
            "commands.item.block.modify.success",
            "Modified %s slot(s) at %s, %s, %s",
            [count(n), x, y, z],
        )
    } else {
        translated(
            "commands.item.block.replace.success",
            "Replaced %s slot(s) at %s, %s, %s",
            [count(n), x, y, z],
        )
    };
    reply.value = n as i32;
    reply
}

pub(super) fn entity(edit: &Edit, registry: &RegistrySnapshot, name: Arg, n: usize) -> Reply {
    let mut reply = if let Some(item) = known(edit, registry) {
        translated(
            "commands.item.entity.replace.success.single.known_item",
            "Replaced %s slot(s) on %s with %s",
            [count(n), name, item],
        )
    } else if edit.mode == Mode::Modify {
        translated(
            "commands.item.entity.modify.success.single",
            "Modified %s slot(s) on %s",
            [count(n), name],
        )
    } else {
        translated(
            "commands.item.entity.replace.success.single",
            "Replaced %s slot(s) on %s",
            [count(n), name],
        )
    };
    reply.value = n as i32;
    reply
}

pub(in crate::play::game::command) struct Results {
    first: Option<Reply>,
    entities: usize,
    total: i32,
    known: Option<Arg>,
    modify: bool,
}

impl Results {
    pub(super) fn new(edit: &Edit, registry: &RegistrySnapshot) -> Self {
        Self {
            first: None,
            entities: 0,
            total: 0,
            known: known(edit, registry),
            modify: edit.mode == Mode::Modify,
        }
    }

    pub(super) fn track(&mut self, reply: Reply) {
        if !reply.failed {
            self.entities += 1;
            self.total += reply.value;
        }
        if self.first.as_ref().is_none_or(|r| r.failed) {
            self.first = Some(reply);
        }
    }

    pub(super) fn finish(self) -> Reply {
        if self.entities <= 1 {
            return self.first.unwrap_or_else(mailbox::missing_entity);
        }
        let mut reply = if let Some(item) = self.known {
            translated(
                "commands.item.entity.replace.success.multiple.known_item",
                "Replaced slot(s) on %s entities with %s",
                [count(self.entities), item],
            )
        } else if self.modify {
            translated(
                "commands.item.entity.modify.success.multiple",
                "Modified slot(s) on %s entities",
                [count(self.entities)],
            )
        } else {
            translated(
                "commands.item.entity.replace.success.multiple",
                "Replaced slot(s) on %s entities",
                [count(self.entities)],
            )
        };
        reply.value = self.total;
        reply
    }
}
