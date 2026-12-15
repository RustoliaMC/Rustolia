//! Region-owned holders use the same checked snapshot and installation
//! path as /data. Only selected stacks are replaced in copied item records.
use super::super::data::entity_name;
use super::*;
use crate::nbt::{Compound, Tag};

#[derive(Clone, Copy)]
enum Layout {
    Container(u16),
    Equipment,
    Item(&'static str),
    None,
}

fn block_layout(fields: &Compound, rows: u8) -> Layout {
    let Some(Tag::String(id)) = fields.get("id") else {
        return Layout::None;
    };
    match id.to_string_lossy().as_str() {
        "minecraft:chest" | "minecraft:trapped_chest" | "minecraft:shulker_box" => {
            Layout::Container(27)
        }
        "minecraft:barrel" => Layout::Container(u16::from(rows) * 9),
        "minecraft:dispenser" | "minecraft:dropper" | "minecraft:crafter" => Layout::Container(9),
        "minecraft:furnace" | "minecraft:smoker" | "minecraft:blast_furnace" => {
            Layout::Container(3)
        }
        "minecraft:hopper" | "minecraft:brewing_stand" => Layout::Container(5),
        "minecraft:chiseled_bookshelf" => Layout::Container(6),
        "minecraft:decorated_pot" => Layout::Item("item"),
        _ => Layout::None,
    }
}

fn entity_layout(kind: &str) -> Layout {
    match kind {
        "minecraft:item" => Layout::Item("Item"),
        "minecraft:chest_minecart" | "minecraft:bamboo_chest_raft" => Layout::Container(27),
        "minecraft:hopper_minecart" => Layout::Container(5),
        id if id.ends_with("_chest_boat") => Layout::Container(27),
        "minecraft:armor_stand" => Layout::Equipment,
        id if crate::mobs::Kind::from_id(id).is_some() => Layout::Equipment,
        _ => Layout::None,
    }
}

fn equipment(id: u16) -> Option<&'static str> {
    match id {
        98 => Some("mainhand"),
        99 => Some("offhand"),
        100 => Some("feet"),
        101 => Some("legs"),
        102 => Some("chest"),
        103 => Some("head"),
        _ => None,
    }
}

fn stack(tag: &Tag, registry: &RegistrySnapshot) -> io::Result<Item> {
    let Tag::Compound(fields) = tag else {
        return Err(invalid("Invalid item"));
    };
    let item = Item::parse(fields)?;
    crate::menu::metadata(registry, &item)?;
    Ok(item)
}

fn slot(tag: &Tag) -> io::Result<u16> {
    let Tag::Compound(item) = tag else {
        return Err(invalid("Invalid stack"));
    };
    match item.get("Slot") {
        None => Ok(0),
        Some(Tag::Byte(n)) => Ok(u16::from(*n as u8)),
        _ => Err(invalid("Invalid container slot")),
    }
}

impl Layout {
    fn read(
        self,
        data: &Compound,
        slots: &Slots,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<(u16, Stack)>> {
        let mut out = Vec::new();
        match self {
            Self::Equipment => {
                let equipment_data = match data.get("equipment") {
                    Some(Tag::Compound(gear)) => Some(gear),
                    None => None,
                    _ => return Err(invalid("Unsupported equipment")),
                };
                for &id in &slots.ids {
                    if let Some(k) = equipment(id) {
                        let old = equipment_data
                            .and_then(|e| e.get(k))
                            .map(|tag| stack(tag, registry))
                            .transpose()?;
                        out.push((id, old));
                    }
                }
            }
            Self::Item(key) if slots.ids.contains(&0) => {
                let old = data.get(key).map(|tag| stack(tag, registry)).transpose()?;
                out.push((0, old));
            }
            Self::Container(n) => {
                if data.get("LootTable").is_some()
                    || data.get("Lock").is_some()
                    || data.get("lock").is_some()
                {
                    return Err(invalid("Unsupported locked or ungenerated container"));
                }
                let mut contents = vec![None; n as usize];
                match data.get("Items") {
                    None => {}
                    Some(Tag::List(items)) => {
                        for tag in items {
                            let dst = contents
                                .get_mut(slot(tag)? as usize)
                                .ok_or_else(|| invalid("Invalid container slot"))?;
                            if dst.is_some() {
                                return Err(invalid("Duplicate container slot"));
                            }
                            *dst = Some(stack(tag, registry)?);
                        }
                    }
                    _ => return Err(invalid("Invalid container")),
                }
                for &id in &slots.ids {
                    if let Some(stack) = contents.get_mut(id as usize) {
                        out.push((id, stack.take()));
                    }
                }
            }
            _ => {}
        }
        Ok(out)
    }

    fn write(
        self,
        data: &mut Compound,
        edit: &Edit,
        registry: &RegistrySnapshot,
    ) -> io::Result<(usize, Option<Reply>)> {
        let mut values = self.read(data, &edit.slots, registry)?;
        let old = values.clone();
        let reply = if let Some(loot) = &edit.loot {
            if let Some(block) = loot.block(edit, data, &mut values, registry)? {
                Some(block)
            } else {
                edit.select(&mut values, registry)?;
                Some(loot.entity(&values, registry))
            }
        } else {
            edit.select(&mut values, registry)?;
            None
        };
        let count = values.len();
        if values == old || count == 0 {
            return Ok((count, reply));
        }
        let changed = values.iter().filter(|v| !old.contains(v));
        match self {
            Self::Equipment => {
                let mut gear = match data.remove("equipment") {
                    Some(Tag::Compound(gear)) => gear,
                    _ => Compound::new(),
                };
                for (id, item) in changed {
                    let key = equipment(*id).ok_or_else(|| unknown(&edit.slots, false))?;
                    if let Some(stack) = item {
                        gear.insert(key, stack.compound(None));
                    } else {
                        gear.remove(key);
                    }
                }
                if !gear.is_empty() {
                    data.insert("equipment", Tag::Compound(gear));
                }
            }
            Self::Item(key) => {
                if let Some(stack) = &values[0].1 {
                    data.insert(key, stack.compound(None));
                } else {
                    data.remove(key);
                }
            }
            Self::Container(_) => {
                let mut items = match data.remove("Items") {
                    Some(Tag::List(items)) => items,
                    _ => Vec::new(),
                };
                for (id, item) in changed {
                    items.retain(|t| slot(t).ok() != Some(*id));
                    if let Some(stack) = item {
                        items.push(stack.compound(Some(*id as usize)));
                    }
                }
                items.sort_by_key(|t| slot(t).unwrap_or_default());
                data.insert("Items", Tag::List(items));
            }
            Self::None => return Err(unknown(&edit.slots, false)),
        }
        Ok((count, reply))
    }
}

fn container(fields: &Compound, rows: u8, pos: [i32; 3], source: bool) -> io::Result<Layout> {
    let layout = block_layout(fields, rows);
    if matches!(layout, Layout::None) {
        let side = if source { "Source" } else { "Target" };
        let [x, y, z] = pos;
        return Err(invalid(format!(
            "{side} position {x}, {y}, {z} is not a container"
        )));
    }
    Ok(layout)
}

impl Holder {
    pub(super) fn read(&self, worlds: &Worlds, slots: Arc<Slots>) -> io::Result<Vec<Stack>> {
        let world = self.level(worlds)?;
        let registry = world
            .registry
            .clone()
            .ok_or_else(|| invalid("Missing registry"))?;
        let rows = world.barrel_rows;
        let selected = match *self {
            Self::Block(_, pos) => world.block_data(pos, move |fields| {
                container(fields, rows, pos, true)?.read(fields, &slots, &registry)
            })?,
            Self::Entity(ref t) if mount::uses_slots(t.actor.kind, &slots) => {
                world.access_living(t.actor, false, move |mob| mount::read(mob, &slots))?
            }
            Self::Entity(ref t) => {
                let layout = entity_layout(t.actor.kind);
                if matches!(layout, Layout::None) {
                    return Ok(vec![]);
                }
                world.access_data(t.actor, move |fields| {
                    layout.read(fields, &slots, &registry)
                })?
            }
        };
        Ok(selected.into_iter().map(|(_, v)| v).collect())
    }

    pub(super) fn write(&self, worlds: &Worlds, edit: Arc<Edit>) -> io::Result<Reply> {
        let world = self.level(worlds)?;
        let registry = world
            .registry
            .clone()
            .ok_or_else(|| invalid("Missing registry"))?;
        let rows = world.barrel_rows;
        match *self {
            Self::Block(_, pos) => world.block_data(pos, move |fields| {
                let (n, reply) =
                    container(fields, rows, pos, false)?.write(fields, &edit, &registry)?;
                Ok(reply.unwrap_or_else(|| response::block(&edit, &registry, pos, n)))
            }),
            Self::Entity(ref t) if mount::uses_slots(t.actor.kind, &edit.slots) => {
                world.edit_mount_items(t.actor, move |mob| mount::write(mob, &edit, &registry))
            }
            Self::Entity(ref t) => {
                let id = t.actor.kind;
                let layout = entity_layout(id);
                if matches!(layout, Layout::None) {
                    if let Some(loot) = &edit.loot {
                        return Ok(loot.entity(&[], &registry));
                    }
                    return Err(unknown(&edit.slots, false));
                }
                world.access_data(t.actor, move |fields| {
                    let (n, reply) = layout.write(fields, &edit, &registry)?;
                    if let Some(reply) = reply {
                        return Ok(reply);
                    }
                    let name = match fields.get("CustomName") {
                        Some(Tag::String(name)) => {
                            team::Arg(Tag::String(name.clone()), name.to_string_lossy())
                        }
                        _ => entity_name(id),
                    };
                    Ok(response::entity(&edit, &registry, name, n))
                })
            }
        }
    }
}
