//! LootCommand shares player owner leases, in-flight receipts and menu
//! settlement with ItemCommands. Its result counts successful stacks, not
//! holders or individual items.
use super::super::{execute, give::item_description};
use super::*;
use crate::commands::loot::{Destination, Request as LootRequest, Source as LootSource, Tool};
use crate::menu::Inventory;
use crate::nbt::{Compound, Tag};
use team::{Arg, count, translated};

pub(in crate::play::game::command) struct Results {
    table: Option<String>,
    total: usize,
    first: Option<Reply>,
    error: Option<Reply>,
}

impl Results {
    pub(super) fn track(&mut self, reply: Reply) {
        if reply.failed {
            if self.error.is_none() {
                self.error = Some(reply);
            }
        } else {
            self.total = self.total.saturating_add(reply.value.max(0) as usize);
            if reply.value > 0 && self.first.is_none() {
                self.first = Some(reply);
            }
        }
    }

    pub(super) fn finish(self) -> Reply {
        if self.total == 1
            && let Some(reply) = self.first
        {
            return reply;
        }
        if self.total == 0
            && let Some(error) = self.error
        {
            return error;
        }
        multiple(self.total, self.table.as_deref())
    }
}

fn table_arg(id: &str) -> Arg {
    Arg(Tag::String(id.into()), id.into())
}

fn multiple(n: usize, table: Option<&str>) -> Reply {
    let mut reply = if let Some(key) = table {
        translated(
            "commands.drop.success.multiple_with_table",
            "Dropped %s items from loot table %s",
            [count(n), table_arg(key)],
        )
    } else {
        translated(
            "commands.drop.success.multiple",
            "Dropped %s items",
            [count(n)],
        )
    };
    reply.value = n as i32;
    reply
}

fn report<'a>(
    mut accepted: impl Iterator<Item = Option<&'a Item>>,
    table: Option<&str>,
    registry: &RegistrySnapshot,
) -> Reply {
    let Some(first) = accepted.next() else {
        return multiple(0, table);
    };
    let more = accepted.count();
    if more != 0 {
        return multiple(1 + more, table);
    }
    let n = count(first.map_or(0, |stack| usize::from(stack.count)));
    let Some(name) = item_description(registry, first) else {
        return multiple(1, table);
    };
    if let Some(key) = table {
        translated(
            "commands.drop.success.single_with_table",
            "Dropped %s %s from loot table %s",
            [n, name, table_arg(key)],
        )
    } else {
        translated("commands.drop.success.single", "Dropped %s %s", [n, name])
    }
}

/// Entity slot ids past the last horse slot do not exist. A very large
/// count must not allocate or loop over the gap.
fn entity_replace_slots(start: u16, count: usize) -> Vec<u16> {
    (start..515).take(count).collect()
}

/// The container slots `loot replace block` writes: `count` slots from
/// `start`, never past the end of the container.
fn block_replace_range(start: usize, count: usize, len: usize) -> std::ops::Range<usize> {
    start..len.min(start.saturating_add(count))
}

pub(super) struct Assignment {
    table: Option<String>,
    action: Action,
}
enum Action {
    Give,
    Entity,
    Block {
        range: Option<(u16, usize)>,
        brewing: Option<Arc<crate::brewing::Brewing>>,
        furnaces: Option<Arc<crate::furnace::Furnaces>>,
    },
}

impl Assignment {
    pub(super) fn entity(&self, slots: &[(u16, Stack)], registry: &RegistrySnapshot) -> Reply {
        report(
            slots.iter().map(|(_, item)| item.as_ref()),
            self.table.as_deref(),
            registry,
        )
    }

    pub(super) fn player(
        &self,
        edit: &Edit,
        inventory: &Inventory,
        selected: usize,
        creative: bool,
        slots: &mut Vec<(u16, Stack)>,
        registry: &RegistrySnapshot,
    ) -> io::Result<Reply> {
        if !matches!(self.action, Action::Give) {
            edit.select(slots, registry)?;
            return Ok(self.entity(slots, registry));
        }
        let mut staged = inventory.clone();
        let mut accepted = Vec::new();
        for item in edit.items.iter().flatten() {
            // Inventory.add can move part of a stack without returning true.
            // It silently discards the remainder for infinite materials.
            if crate::drops::give(item, &mut staged, selected, registry)? == 0 || creative {
                accepted.push(Some(item));
            }
        }
        for (id, (before, after)) in inventory.iter().zip(staged).enumerate() {
            if *before != after {
                slots.push((if id == 40 { 99 } else { id as u16 }, after));
            }
        }
        Ok(report(
            accepted.into_iter(),
            self.table.as_deref(),
            registry,
        ))
    }

    pub(super) fn block(
        &self,
        edit: &Edit,
        data: &Compound,
        slots: &mut [(u16, Stack)],
        registry: &RegistrySnapshot,
    ) -> io::Result<Option<Reply>> {
        let Action::Block {
            range,
            brewing,
            furnaces,
        } = &self.action
        else {
            return Ok(None);
        };
        let Some(Tag::String(id)) = data.get("id") else {
            return Err(invalid("Missing container identity"));
        };
        let name = id.to_string_lossy();
        let same = |a: &Item, b: &Item| a.id == b.id && a.components() == b.components();
        let disabled = |slot: u16| matches!(data.get("disabled_slots"),Some(Tag::IntArray(set)) if set.contains(&i32::from(slot)));
        let can_place = |slots: &[(u16, Stack)],
                         i: usize,
                         stack: Option<&Item>|
         -> io::Result<bool> {
            let (id, old) = &slots[i];
            Ok(match name.as_str() {
                "minecraft:shulker_box" => !stack.is_some_and(Item::is_shulker_box),
                "minecraft:chiseled_bookshelf" => {
                    old.is_none()
                        && stack.is_some_and(|s| crate::chunk::Shelf::accepts(s, registry))
                }
                "minecraft:brewing_stand" => {
                    let b = brewing
                        .as_ref()
                        .ok_or_else(|| invalid("Missing brewing recipes"))?;
                    stack.is_some_and(|s| match *id {
                        4 => b.is_fuel(s),
                        3 => b.is_reagent(s),
                        _ => old.is_none() && b.is_bottle(s),
                    })
                }
                "minecraft:crafter" => {
                    if disabled(*id) {
                        false
                    } else if let Some(current) = old {
                        current.count < crate::drops::stack_limit(current, registry)?
                            && !slots[i + 1..].iter().any(|(j, v)| {
                                !disabled(*j)
                                    && v.as_ref()
                                        .is_none_or(|v| v.count < current.count && same(v, current))
                            })
                    } else {
                        true
                    }
                }
                _ if let Some(kind) = crate::furnace::FurnaceKind::from_block(&name) => match *id {
                    2 => false,
                    1 => stack.is_some_and(|s| {
                        furnaces.as_ref().is_some_and(|f| f.fuel(kind, s).is_some())
                            || (s.id == "minecraft:bucket"
                                && old.as_ref().is_none_or(|v| v.id != "minecraft:bucket"))
                    }),
                    _ => true,
                },
                _ => true,
            })
        };
        let mut accepted = Vec::new();
        if let Some((start, n)) = *range {
            let start = usize::from(start);
            if start >= slots.len() {
                return Err(unknown(&edit.slots, false));
            }
            for i in block_replace_range(start, n, slots.len()) {
                let item = edit.items.get(i - start).and_then(Option::as_ref);
                if can_place(slots, i, item)? {
                    slots[i].1 = item.cloned();
                    accepted.push(item);
                }
            }
        } else {
            for source in edit.items.iter().flatten() {
                let limit = crate::drops::stack_limit(source, registry)?;
                let mut left = source.count;
                let mut changed = false;
                for i in 0..slots.len() {
                    if !can_place(slots, i, Some(source))? {
                        continue;
                    }
                    if let Some(old) = &mut slots[i].1 {
                        if old.count <= limit && same(source, old) {
                            let moved = left.min(limit - old.count);
                            old.count += moved;
                            left -= moved;
                            // Canvas marks even a zero-space matching merge.
                            changed = true;
                            if left == 0 {
                                break;
                            }
                        }
                    } else {
                        let mut item = source.clone();
                        item.count = left;
                        slots[i].1 = Some(item);
                        changed = true;
                        break;
                    }
                }
                if changed {
                    accepted.push(Some(source));
                }
            }
        }
        Ok(Some(report(
            accepted.into_iter(),
            self.table.as_deref(),
            registry,
        )))
    }
}

struct LootContext<'a> {
    worlds: &'a Worlds,
    world: &'a World,
    origin: [f64; 3],
    spawn: &'a dyn Fn(crate::commands::particle::Point) -> [f64; 3],
    roster: &'a Roster,
    time: Option<&'a crate::play::time::Time>,
    actor: Option<&'a targets::Target>,
    select: &'a dyn Fn(&crate::commands::data::Selector, bool) -> Vec<targets::Target>,
    held: &'a dyn Fn(bool) -> io::Result<Stack>,
}

impl LootContext<'_> {
    fn holders(&self, target: &Target) -> io::Result<Vec<Holder>> {
        let holders = match target {
            Target::Block(pos) => vec![Holder::Block(self.world.dimension(), *pos)],
            Target::Entity(selector) => (self.select)(selector, false)
                .into_iter()
                .map(Holder::Entity)
                .collect(),
        };
        if holders.is_empty() {
            return Err(invalid("No entity was found"));
        }
        Ok(holders)
    }

    fn datapack(
        &self,
        table: &crate::commands::loot::Table,
        fishing: Option<([i32; 3], Option<&Item>)>,
    ) -> Option<io::Result<Vec<Item>>> {
        execute::command_loot(
            self.world,
            self.roster,
            self.time,
            self.actor
                .map(|target| (target, target.world(Some(self.worlds), self.world))),
            table,
            self.origin,
            fishing,
        )
    }

    fn player_actor(&self) -> bool {
        self.actor.is_some_and(|actor| actor.player.is_some())
    }

    fn roll(&self, source: LootSource) -> io::Result<(Option<String>, Vec<Item>)> {
        let tool = |tool: Tool| -> io::Result<Stack> {
            Ok(match tool {
                Tool::Empty => None,
                Tool::Item(stack) => Some(*stack),
                Tool::Held(offhand) => (self.held)(offhand)?,
            })
        };
        let (key, items) = match source {
            LootSource::Table(key) => {
                if let Some(items) = self.datapack(&key, None) {
                    return Ok((None, items?));
                }
                return Ok((
                    None,
                    self.world.roll_named_loot(
                        &key,
                        self.origin.map(|v| v.floor() as i32),
                        false,
                    )?,
                ));
            }
            LootSource::Fish(key, pos, hand) => {
                let tool = tool(hand)?;
                let items = self
                    .datapack(&key, Some((pos, tool.as_ref())))
                    .unwrap_or_else(|| self.world.roll_named_loot(&key, pos, true));
                return Ok((None, items?));
            }
            LootSource::Mine(pos, hand) => {
                self.world
                    .roll_block_loot(pos, tool(hand)?.as_ref(), self.player_actor())?
            }
            LootSource::Kill(target) => {
                let holders = self.holders(&Target::Entity(target))?;
                let [holder @ Holder::Entity(t)] = holders.as_slice() else {
                    return Err(invalid("Only one entity is allowed"));
                };
                if t.player.is_some() || crate::mobs::Kind::from_id(t.actor.kind).is_none() {
                    return Err(invalid(format!(
                        "Entity {} has no loot table",
                        t.actor.kind
                    )));
                }
                let level = holder.level(self.worlds)?;
                let looting = (self.held)(false)
                    .unwrap_or_default()
                    .map_or(0, |stack| stack.enchantment("minecraft:looting"));
                level.roll_mob_loot(t.actor, self.player_actor(), looting)?
            }
        };
        Ok((Some(key), items))
    }

    fn assign(&self, request: LootRequest) -> io::Result<(Results, Jobs)> {
        let registry = self
            .world
            .registry
            .as_deref()
            .ok_or_else(|| invalid("Missing item registry"))?;
        let (table, items) = self.roll(request.source)?;
        let mut results = Results {
            table: table.clone(),
            total: 0,
            first: None,
            error: None,
        };
        let mut jobs = Vec::new();
        // Normalize overstacked loot against the item's effective limit.
        // Never commit any member of a batch if it cannot be represented.
        let mut drops = Vec::new();
        for mut item in items {
            let limit = item
                .metadata(registry)
                .ok_or_else(|| invalid("Unknown dropped item"))?
                .max_stack_size;
            if limit == 0 {
                return Err(invalid("Invalid stack limit"));
            }
            while item.count > limit {
                let mut split = item.clone();
                split.count = limit;
                crate::drops::stack_limit(&split, registry)?;
                drops.push(split);
                item.count -= limit;
            }
            if item.count > 0 {
                crate::drops::stack_limit(&item, registry)?;
                drops.push(item);
            }
        }
        let block = |range| Action::Block {
            range,
            brewing: self.world.brewing().cloned(),
            furnaces: self.world.furnaces().cloned(),
        };
        let mut slots = Slots {
            name: String::new(),
            ids: Vec::new(),
        };
        let (holders, action) = match request.destination {
            Destination::Give(selector) => {
                let players = (self.select)(&selector.0, true)
                    .into_iter()
                    .map(Holder::Entity)
                    .collect::<Vec<_>>();
                if players.is_empty() {
                    return Err(invalid("No player was found"));
                }
                (players, Action::Give)
            }
            Destination::Spawn(point) => {
                let reply = report(drops.iter().map(Some), table.as_deref(), registry);
                self.world.spawn_loot((self.spawn)(point), drops)?;
                results.track(reply);
                return Ok((results, jobs));
            }
            Destination::Insert(pos) => {
                slots.ids = (0..54).collect();
                (
                    vec![Holder::Block(self.world.dimension(), pos)],
                    block(None),
                )
            }
            Destination::Replace(target, start, count) => {
                let n = count.unwrap_or(drops.len());
                slots.name = start.to_string();
                let action = if matches!(target, Target::Block(_)) {
                    slots.ids = (0..54).collect();
                    block(Some((start, n)))
                } else {
                    // SlotAccess is absent past the last horse slot. A very
                    // large count must not allocate or loop over the gap.
                    slots.ids = entity_replace_slots(start, n);
                    Action::Entity
                };
                (self.holders(&target)?, action)
            }
        };
        let edit = Arc::new(Edit {
            slots,
            mode: Mode::Override,
            items: drops.into_iter().map(Some).collect(),
            modifier: vec![],
            known: false,
            loot: Some(Assignment { table, action }),
        });
        for holder in holders {
            if let Some((id, name)) = holder.player() {
                jobs.push((name.into(), Task::Write(id, edit.clone())));
            } else {
                results.track(
                    holder
                        .write(self.worlds, edit.clone())
                        .unwrap_or_else(|e| failure(e.to_string())),
                );
            }
        }
        Ok((results, jobs))
    }
}

pub(in crate::play::game::command) fn player(
    player: &mut Player,
    session: &mut Session<'_>,
    source: &execute::Source,
    request: LootRequest,
) -> io::Result<()> {
    let Some(worlds) = session.worlds else {
        return session.command_reply(failure("World unavailable"));
    };
    let Some(world) = source.world(session) else {
        return session.command_reply(failure("World unavailable"));
    };
    let context = LootContext {
        worlds,
        world,
        origin: source.pos,
        spawn: &|point| point.resolve(source.anchored(session), source.rotation),
        roster: &session.slot.roster,
        time: Some(session.time),
        actor: source.actor.as_ref(),
        select: &|selector, players| source.select_arg(session, selector, players),
        held: &|offhand| held_item(player, session, source, offhand),
    };
    match context.assign(request) {
        Ok((results, jobs)) => mailbox::items(player, session, Stage::Loot(results), jobs),
        Err(error) => session.command_reply(failure(error.to_string())),
    }
}

fn held_item(
    player: &Player,
    session: &Session<'_>,
    source: &execute::Source,
    offhand: bool,
) -> io::Result<Stack> {
    let actor = source.actor.as_ref().ok_or_else(no_actor)?;
    let hand = usize::from(offhand);
    if actor.player.is_some() {
        if actor.actor.id == session.slot.id && actor.actor.uuid == session.slot.profile_id {
            return Ok(player.inventory[if offhand { 40 } else { player.selected }].clone());
        }
        return session
            .slot
            .roster
            .entities_for(actor.dimension)
            .loot_player(actor.actor.uuid)
            .filter(|player| player.id == actor.actor.id)
            .map(|player| player.equipment[hand].clone())
            .ok_or_else(no_actor);
    }
    if actor.actor.kind == "minecraft:armor_stand" {
        let slots = Arc::new(Slots {
            name: String::new(),
            ids: vec![98 + hand as u16],
        });
        return Holder::Entity(actor.clone())
            .read(session.worlds.ok_or_else(no_actor)?, slots)
            .map(|mut items| items.pop().flatten());
    }
    let world = actor
        .world(session.worlds, session.world)
        .ok_or_else(no_actor)?;
    if crate::mobs::Kind::from_id(actor.actor.kind).is_some() {
        return world.access_living(actor.actor, false, move |mob| Ok(mob.equipped_item(hand)));
    }
    Err(no_actor())
}

fn no_actor() -> io::Error {
    invalid("An entity is required to run this command here")
}

pub(in crate::play) fn console(
    worlds: &Worlds,
    world: &World,
    roster: &Roster,
    source: crate::command_args::coordinates::CoordinateSource,
    request: LootRequest,
) -> io::Result<String> {
    let origin = source.position;
    let [pitch, yaw] = source.rotation;
    let spawn_origin = source.anchor.apply(origin, source.eye_height);
    let context = LootContext {
        worlds,
        world,
        origin,
        spawn: &|point| point.resolve(spawn_origin, [yaw, pitch]),
        roster,
        time: world.time.as_ref(),
        actor: None,
        select: &|selector, players| {
            targets::select_in(Some(worlds), world, roster, None, origin, selector, players)
        },
        held: &|_| Err(no_actor()),
    };
    let (mut results, jobs) = context.assign(request)?;
    mailbox::console_items(roster, jobs, |r| results.track(r));
    results.finish().console()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entity_replace_is_clamped_to_existing_slots() {
        assert_eq!(entity_replace_slots(0, 0), Vec::<u16>::new());
        assert_eq!(entity_replace_slots(98, 2), [98, 99]);
        assert_eq!(entity_replace_slots(510, 100), [510, 511, 512, 513, 514]);
        assert_eq!(entity_replace_slots(515, 4), Vec::<u16>::new());
        assert_eq!(entity_replace_slots(0, usize::MAX).len(), 515);
    }

    #[test]
    fn block_replace_never_leaves_the_container() {
        assert_eq!(block_replace_range(0, 3, 27), 0..3);
        assert_eq!(block_replace_range(25, 10, 27), 25..27);
        assert_eq!(block_replace_range(2, usize::MAX, 27), 2..27);
        assert!(block_replace_range(30, 1, 27).is_empty());
        assert!(block_replace_range(5, 0, 27).is_empty());
    }
}

#[test]
fn fishing_table_checks_executor_and_effective_tool_on_each_roll() -> io::Result<()> {
    use crate::commands::{Command, CommandSet};
    use crate::play::game::command::with_command_players;

    with_command_players(
        |root| crate::datapack::tests::write_pack(root, "demo", None, &[(
            "demo/loot_table/tool.json",
            r#"{
                "type":"minecraft:fishing",
                "pools":[{"rolls":1,"conditions":[
                    {"condition":"minecraft:entity_properties","entity":"this","predicate":{"minecraft:entity_type":"minecraft:player"}},
                    {"condition":"minecraft:match_tool","predicate":{
                        "items":"minecraft:diamond_pickaxe",
                        "predicates":{"minecraft:enchantments":[{"enchantments":"minecraft:silk_touch","levels":{"min":1}}]}
                    }}
                ],"entries":[{"type":"minecraft:item","name":"minecraft:glass"}]},
                {"rolls":1,"conditions":[
                    {"condition":"minecraft:entity_properties","entity":"this","predicate":{
                        "minecraft:entity_type":"minecraft:item_frame",
                        "minecraft:entity_tags":{"all_of":["fisher"]}
                    }}
                ],"entries":[{"type":"minecraft:item","name":"minecraft:cod"}]}]
            }"#,
        )]),
        |_, player, session, _, _| {
            let source = execute::Source::player(player, session);
            let mut pick = Item::new("diamond_pickaxe", 1)?;
            pick.set_enchantment("silk_touch", 1, session.registry)?;
            player.inventory[40] = Some(pick);
            let roll = |tool: &str, actor: Option<&targets::Target>| -> io::Result<Vec<Item>> {
                let input = format!("loot give @s fish demo:tool ~ ~ ~{tool}");
                let Command::Loot(request) = CommandSet::all()
                    .parse(&input, source.pos, session.registry)
                    .unwrap()
                else {
                    panic!("expected loot");
                };
                let context = LootContext {
                    worlds: session.worlds.unwrap(),
                    world: session.world,
                    origin: source.pos,
                    spawn: &|_| unreachable!(),
                    roster: &session.slot.roster,
                    time: None,
                    actor,
                    select: &|_, _| unreachable!(),
                    held: &|offhand| held_item(player, session, &source, offhand),
                };
                Ok(context.roll(request.source)?.1)
            };
            let explicit = " diamond_pickaxe[enchantments={silk_touch:1}]";
            let expected = vec![Item::new("glass", 1)?];
            let actor = source.actor.as_ref();
            assert_eq!(roll(" offhand", actor)?, expected);
            assert_eq!(roll(explicit, actor)?, expected);
            assert!(roll(" mainhand", actor)?.is_empty());
            assert!(roll(" diamond_pickaxe", actor)?.is_empty());
            assert!(roll("", actor)?.is_empty());
            assert!(roll(explicit, None)?.is_empty());

            let input = "summon item_frame ~ ~ ~ {Fixed:1b,Tags:[fisher]}";
            let Command::Summon { entity, pos } = CommandSet::all()
                .parse(input, source.pos, session.registry)
                .unwrap()
            else {
                panic!("expected summon");
            };
            let id = session.world.summon_command(&session.view, &entity, pos)?;
            let frame = targets::console(
                session.worlds.unwrap(),
                session.world,
                &session.slot.roster,
                source.pos,
                "@e[type=minecraft:item_frame,tag=fisher]",
                false,
            )
            .into_iter()
            .find(|target| target.actor.id == id)
            .unwrap();
            assert_eq!(roll(explicit, Some(&frame))?, [Item::new("cod", 1)?]);
            session.world.access_data(frame.actor, |fields| {
                fields.remove("Tags");
                Ok(())
            })?;
            assert!(roll(explicit, Some(&frame))?.is_empty());
            Ok(())
        },
    )
}

#[test]
fn inline_loot_uses_pack_tags_references_composition_functions_and_context() -> io::Result<()> {
    use crate::commands::{Command, CommandSet};
    use crate::play::game::command::with_command_players;

    with_command_players(
        |root| {
            crate::datapack::tests::write_pack(
                root,
                "demo",
                None,
                &[
                    (
                        "demo/tags/item/gems.json",
                        r#"{"values":["minecraft:diamond"]}"#,
                    ),
                    (
                        "demo/loot_table/gems.json",
                        r##"{
                "pools":[{"rolls":1,"entries":[{"type":"minecraft:tag","items":"#demo:gems","expand":true}]}]
            }"##,
                    ),
                ],
            )
        },
        |_, player, session, _, _| {
            let source = execute::Source::player(player, session);
            let context = LootContext {
                worlds: session.worlds.unwrap(),
                world: session.world,
                origin: source.pos,
                spawn: &|_| unreachable!(),
                roster: &session.slot.roster,
                time: None,
                actor: source.actor.as_ref(),
                select: &|_, _| unreachable!(),
                held: &|offhand| held_item(player, session, &source, offhand),
            };
            let table = r#"{
                type:"minecraft:fishing",
                pools:[{rolls:1,conditions:[{condition:"minecraft:match_tool",predicate:{items:"minecraft:fishing_rod"}}],
                    entries:[{type:"minecraft:alternatives",children:[
                        {type:"minecraft:sequence",children:[
                            {type:"minecraft:group",children:[
                                {type:"minecraft:loot_table",value:"demo:gems",functions:[
                                    {function:"minecraft:set_count",count:3},
                                    {function:"minecraft:set_custom_data",tag:{marked:1b}}
                                ]}
                            ]}
                        ]},
                        {type:"minecraft:item",name:"minecraft:coal"}
                    ]}]
                }]
            }"#.replace('\n', " ");
            let roll = |destination, tool| -> io::Result<Vec<Item>> {
                let input = format!("loot {destination} fish {table} ~ ~ ~{tool}");
                let Command::Loot(request) = CommandSet::all()
                    .parse(&input, source.pos, session.registry)
                    .unwrap()
                else {
                    panic!("expected loot");
                };
                Ok(context.roll(request.source)?.1)
            };
            for destination in [
                "give @s",
                "spawn ~ ~ ~",
                "insert ~ ~ ~",
                "replace entity @s weapon.mainhand",
            ] {
                let items = roll(destination, " fishing_rod")?;
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].id, "minecraft:diamond");
                assert_eq!(items[0].count, 3);
                assert_eq!(
                    items[0].components().get("minecraft:custom_data"),
                    Some(&Tag::Compound(
                        [("marked", Tag::Byte(1))].into_iter().collect()
                    ))
                );
                assert!(roll(destination, "")?.is_empty());
            }
            Ok(())
        },
    )
}
