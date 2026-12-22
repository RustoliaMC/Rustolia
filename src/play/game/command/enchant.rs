//! EnchantCommand validates and edits a private copy on the current
//! entity owner. Publish only after the sender accepts the result.
use super::{Player, Session, mailbox::Receipt, team};
use crate::enchantments::command::{self, Error};
use crate::nbt::Tag;
use std::io;
use team::{Arg, argument_error, failure, string, translation};

pub(super) const RETIRED: &str = "Nothing changed. Targets either have no item in their hands or the enchantment could not be applied";

fn title(id: &str) -> String {
    match id {
        "binding_curse" => "Curse of Binding".into(),
        "vanishing_curse" => "Curse of Vanishing".into(),
        _ => id
            .split('_')
            .map(|word| {
                let mut label = word.to_owned();
                if !matches!(word, "of" | "the") && !word.is_empty() {
                    label[..1].make_ascii_uppercase();
                }
                label
            })
            .collect::<Vec<_>>()
            .join(" "),
    }
}

fn full_name(id: &str, level: i32, vanilla_max: i32) -> Arg {
    let path = id.strip_prefix("minecraft:").unwrap_or(id);
    let mut description = translation(&format!("enchantment.minecraft.{path}"), vec![]);
    description.insert(
        "color",
        string(if command::is_curse(id) { "red" } else { "gray" }),
    );
    let mut text = title(path);
    if level != 1 || vanilla_max != 1 {
        let key = format!("enchantment.level.{level}");
        description.insert(
            "extra",
            Tag::List(vec![string(" "), Tag::Compound(translation(&key, vec![]))]),
        );
        text.push(' ');
        let roman = ["I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X"];
        text.push_str(match level {
            1..=10 => roman[(level - 1) as usize],
            _ => &key,
        });
    }
    Arg(Tag::Compound(description), text)
}

fn registered_name(
    enchantment: &crate::enchantment_system::Enchantment,
    id: &str,
    level: i32,
    curse: bool,
) -> Result<Arg, Error> {
    let name = enchantment.full_name(level, curse);
    let text = match (
        &enchantment.description.contents,
        id.strip_prefix("minecraft:"),
    ) {
        (crate::chat::ComponentContents::Translatable(description), Some(path))
            if description.key.strip_prefix("enchantment.minecraft.") == Some(path)
                && description.args.is_empty()
                && description.fallback.is_none()
                && enchantment.description.siblings.is_empty() =>
        {
            full_name(id, level, enchantment.max_level()).1
        }
        _ => name.get_string(),
    };
    let nbt = crate::chat::ComponentSerialization::to_nbt(&name).map_err(|_| Error::Invalid)?;
    Ok(Arg(nbt, text))
}

type Stack = crate::player_data::Item;

fn prepare(
    world: &super::World,
    id: String,
    level: i32,
) -> impl FnOnce(Option<Stack>) -> Result<(Stack, Arg), Error> + Send + 'static {
    let tables = world.anvils.clone();
    let registry = world.registry.clone();
    let settings = world
        .reload
        .current()
        .as_deref()
        .map_or(&world.enchant_command, |s| &s.enchant_command)
        .clone();
    move |mut next| {
        let tables = tables.as_deref().ok_or(Error::Invalid)?;
        let registry = registry.as_deref().ok_or(Error::Invalid)?;
        let definitions = registry
            .enchantment_definitions()
            .map_err(|_| Error::Invalid)?;
        command::apply_with_definitions(
            tables,
            registry,
            &definitions,
            &settings,
            next.as_mut(),
            &id,
            level,
        )?;
        let name = if let Some(definition) = definitions.get(&id) {
            let curse = registry
                .id(crate::enchantments::REGISTRY, &id)
                .is_some_and(|id| {
                    registry
                        .tag_ids(crate::enchantments::REGISTRY, "minecraft:curse")
                        .is_ok_and(|tag| tag.is_some_and(|members| members.contains(&id)))
                });
            registered_name(definition, &id, level, curse)?
        } else {
            let max = command::vanilla_max_level(tables, &id).ok_or(Error::Invalid)?;
            full_name(&id, level, max)
        };
        Ok((next.ok_or(Error::Itemless)?, name))
    }
}

fn rejected(error: Error, level: i32, label: Arg) -> team::Reply {
    match error {
        Error::Level(max) => argument_error(
            "commands.enchant.failed.level",
            vec![Tag::Int(level), Tag::Int(max)],
            format!(
                "{level} is higher than the maximum level of {max} supported by that enchantment"
            ),
        ),
        Error::Itemless => failure(format!("{} is not holding any item", label.1)),
        Error::Incompatible(item) => failure(format!("{item} cannot support that enchantment")),
        Error::Invalid => failure("Cannot enchant this item with the loaded data"),
    }
}

pub(super) fn entity(
    world: &super::World,
    target: &super::targets::Target,
    id: String,
    level: i32,
) -> team::Reply {
    let access = world.access();
    let actor = target.actor;
    let apply = prepare(world, id, level);
    let result = crate::play::roster::Slot::on_region(&world.live, actor.chunk(), move || {
        if !access
            .plugin_entities(actor.id)
            .iter()
            .any(|view| view.uuid == actor.uuid)
        {
            return None;
        }
        let held = access.plugin_get_mob_equipment(actor.id, 0).ok()?;
        match apply(held) {
            Err(error) => Some(Err(error)),
            Ok((item, name)) => access
                .plugin_set_mob_equipment(actor.id, 0, Some(item))
                .ok()?
                .then_some(Ok(name)),
        }
    });
    match result {
        Ok(Some(Ok(name))) => team::translated(
            "commands.enchant.success.single",
            "Applied enchantment %s to %s's item",
            [name, target.label()],
        ),
        Ok(Some(Err(error))) => rejected(error, level, target.label()),
        _ => failure(RETIRED),
    }
}

impl Player {
    pub(super) fn apply_enchant(
        &mut self,
        session: &mut Session<'_>,
        id: String,
        level: i32,
        receipt: Option<Receipt>,
    ) -> io::Result<()> {
        let world = session.world;
        let slot = session.slot;
        let entity = slot.entity_handle();
        let at = session.view.center;
        let apply = prepare(world, id, level);
        let next = self.inventory[self.selected].clone();
        // The connection cannot switch slots while this owner validates the
        // staged item. A rejected task leaves the authoritative stack intact.
        let result = slot.on_owner(&world.live, move || {
            entity.while_attached(at, || apply(next))
        })?;
        let mut old = None;
        let player = || team::member(&slot.name, true, session.time.teams().by_member(&slot.name));
        let reply = match result {
            None => failure(RETIRED),
            Some(Err(error)) => rejected(error, level, player()),
            Some(Ok((item, name))) => {
                if Some(&item) != self.inventory[self.selected].as_ref() {
                    old = self.inventory[self.selected].replace(item);
                }
                // A formerly mergeable carried stack may no longer fit on
                // disconnect. Never publish an inventory we cannot save.
                if old.is_some()
                    && self.has_transient_items()
                    && self.settled_inventory(session.registry).is_err()
                {
                    self.inventory[self.selected] = old.take();
                    failure("Return carried items before enchanting")
                } else {
                    team::translated(
                        "commands.enchant.success.single",
                        "Applied enchantment %s to %s's item",
                        [name, player()],
                    )
                }
            }
        };
        let changed = old.is_some();
        if let Some(receipt) = receipt {
            if !receipt.accept(reply, || {
                if changed {
                    self.inventory[self.selected] = old;
                }
            }) {
                return Ok(());
            }
        } else {
            session.command_reply(reply)?;
        }
        if changed {
            session.publish(self);
            self.force_held_slot(session, self.selected)?;
        }
        Ok(())
    }
}

#[test]
fn enchant_feedback_uses_the_registered_description() -> io::Result<()> {
    use crate::{components::NbtValues, enchantment_system::Enchantments};
    let registry = Enchantments::bootstrap(&NbtValues)?;
    let mut definition = registry.get(Enchantments::SHARPNESS).unwrap().clone();
    let stock = registered_name(&definition, Enchantments::SHARPNESS, 2, false).unwrap();
    assert_eq!(stock.1, "Sharpness II");
    definition.description = crate::chat::Component::literal("Honed");
    definition.definition.max_level = 1;
    let custom = registered_name(&definition, "example:honed", 1, false).unwrap();
    assert_eq!(custom.1, "Honed");
    Ok(())
}
