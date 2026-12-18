use super::*;
use crate::commands::{Command, CommandSet};
use crate::mobs::Kind as MobKind;
use crate::nbt::{Compound, Tag};
use crate::play::world::spawner_egg::Reply;
use crate::protocol::invalid;
use crate::registry::CollisionBox;

enum Target {
    Spawn([f64; 3], [i32; 3]),
    Spawner(Arc<crate::chunk::ChunkData>),
    TrialSpawner(Arc<crate::chunk::ChunkData>),
}

/// The entity fields carried by a spawn egg. A plain egg (or one with only
/// a name) keeps the ordinary egg path and yields `None`. Any other stack
/// with `minecraft:entity_data` yields the fields minus identity, position
/// and motion; the summon path then validates every remaining field.
fn egg_data(stack: &Item, kind: MobKind) -> io::Result<Option<Compound>> {
    let Some(data) = stack.components().get(Item::ENTITY_DATA) else {
        stack.spawn_egg_name()?;
        return Ok(None);
    };
    let Tag::Compound(data) = data else {
        return Err(invalid("invalid spawn egg entity data"));
    };
    let name = stack.custom_name();
    if stack.count == 0
        || stack.components().iter().any(|(key, _)| {
            *key != Item::ENTITY_DATA
                && !(*key == crate::anvil::CUSTOM_NAME && name.is_some())
                && !crate::consumption::custom::use_only(&key.to_string_lossy())
        })
        || name
            .as_deref()
            .is_some_and(|name| crate::anvil::filter_name(name).as_deref() != Some(name))
    {
        return Err(invalid("unsupported spawn egg components"));
    }
    let mut data = data.clone();
    if let Some(id) = data.get("id")
        && !matches!(id, Tag::String(id) if *id == kind.id())
    {
        return Err(invalid("spawn egg entity data names another mob"));
    }
    for key in ["id", "Pos", "Motion", "Rotation", "UUID"] {
        data.remove(key);
    }
    if let Some(name) = name
        && data.get("CustomName").is_none()
    {
        data.insert("CustomName", Tag::String(name.as_str().into()));
    }
    Ok(Some(data))
}

fn summon_with_data(
    session: &Session<'_>,
    kind: MobKind,
    pos: [f64; 3],
    data: Compound,
) -> io::Result<()> {
    let input = format!("/summon {} ~ ~ ~", kind.id());
    let Ok(Command::Summon { mut entity, .. }) =
        CommandSet::all().parse(&input, pos, session.registry)
    else {
        return Err(invalid("unsupported spawn egg mob"));
    };
    entity.data = Some(Box::new(data));
    session
        .world
        .summon_command(&session.view, &entity, pos)
        .map(|_| ())
}

fn egg_target(
    session: &Session<'_>,
    stack: &Item,
    against: [i32; 3],
    face: usize,
) -> Option<(MobKind, Target)> {
    let kind = MobKind::from_id(stack.id.strip_suffix("_spawn_egg")?)?;
    if egg_data(stack, kind).is_err() || crate::menu::metadata(session.registry, stack).is_err() {
        return None;
    }
    let [x, y, z] = against;
    let chunk = session.view.chunk(ChunkPos::new(x >> 4, z >> 4))?;
    let clicked = chunk.block(x, y, z)?;
    if *clicked.name() == "minecraft:spawner" {
        return Some((kind, Target::Spawner(chunk)));
    }
    if *clicked.name() == "minecraft:trial_spawner" {
        return Some((kind, Target::TrialSpawner(chunk)));
    }
    let meta = session.registry.chunk_metadata(clicked)?;
    if meta.is_air || meta.dynamic_shape {
        return None;
    }
    let spawn = if meta.collision.is_empty() {
        against
    } else {
        std::array::from_fn(|i| against[i] + FACES[face][i])
    };
    let moved_up = spawn != against && face == 1;
    let [x, y, z] = spawn.map(f64::from);

    // EntityType.getYOffset starts one block above the spawn cell. Only an
    // upward offset lets the mob settle into the clicked cell as well.
    let bounds = CollisionBox {
        min: [x, if moved_up { y - 1. } else { y }, z],
        max: [x + 1., y + 1., z + 1.],
    };
    let shapes = super::super::motion::obstacles(&session.view, session.registry, bounds).ok()?;
    let body = kind.body([x + 0.5, y + 1., z + 0.5]);
    let fall = if moved_up { -2. } else { -1. };
    let offset = 1. + crate::physics::collide(body, [0., fall, 0.], &shapes)[1];
    Some((kind, Target::Spawn([x + 0.5, y + offset, z + 0.5], spawn)))
}

impl Player {
    pub(super) fn use_spawn_egg(
        &mut self,
        session: &mut Session<'_>,
        against: [i32; 3],
        hand: u32,
        face: usize,
    ) -> io::Result<bool> {
        let index = match hand {
            0 => self.selected,
            1 => 40,
            _ => return Ok(false),
        };
        let Some(stack) = self.inventory[index].as_ref() else {
            return Ok(false);
        };
        if self.waiting
            || self.dead()
            || self.has_transient_items()
            || !self.abilities.mode.may_build()
            || !self.in_reach(against)
            || session.spawn_protected(against)
            || (session.world.copied() && !session.world.in_place_java())
        {
            self.force_held_slot(session, index)?;
            return Ok(false);
        }
        let Some((kind, target)) = egg_target(session, stack, against, face) else {
            self.force_held_slot(session, index)?;
            return Ok(false);
        };
        let (origin, event) = match &target {
            Target::Spawner(_) | Target::TrialSpawner(_) => (against, "minecraft:block_change"),
            Target::Spawn(_, origin) => (*origin, "minecraft:entity_place"),
        };
        let reply = match target {
            Target::Spawner(chunk) => session.world.configure_spawner(
                &session.view,
                against,
                chunk,
                session.slot.profile_id,
                kind,
            )?,
            Target::TrialSpawner(chunk) => session.world.configure_trial_spawner(
                &session.view,
                against,
                chunk,
                session.slot.profile_id,
                kind,
            )?,
            Target::Spawn(pos, _) => {
                let spawned = match egg_data(stack, kind) {
                    Ok(None) => session
                        .world
                        .summon_egg_stack(&session.view, kind.id(), pos, stack, None)
                        .map(|_| ()),
                    Ok(Some(data)) => summon_with_data(session, kind, pos, data),
                    Err(error) => Err(error),
                };
                match spawned {
                    Ok(()) => Reply::Changed,
                    Err(error) if error.kind() == io::ErrorKind::InvalidData => Reply::Denied,
                    Err(error) => return Err(error),
                }
            }
        };
        if !matches!(reply, Reply::Changed) {
            if matches!(reply, Reply::Disabled) {
                let mut message = Compound::new();
                message.insert(
                    "translate",
                    Tag::String("advMode.notEnabled.spawner".into()),
                );
                session.system_message(Tag::Compound(message))?;
            }
            self.force_held_slot(session, index)?;
            return Ok(false);
        }
        self.finish_egg(session, index, origin, event, true)?;
        Ok(true)
    }

    fn finish_egg(
        &mut self,
        session: &mut Session<'_>,
        index: usize,
        origin: [i32; 3],
        event: &'static str,
        on_block: bool,
    ) -> io::Result<()> {
        // ServerPlayerGameMode.useItemOn restores the creative stack even
        // when SpawnEggItem shrinks it directly after changing a spawner.
        self.finish_placement(session, index, on_block)?;
        session.world.player_game_event(
            session.slot.id,
            origin.map(|v| f64::from(v) + 0.5),
            event,
        )?;
        self.swing_interaction(session, index == 40, true)
    }

    // SpawnEggItem.use targets the first source liquid without draining
    // it. Unlike useOn this path skips the EntityType ground offset.
    pub(in crate::play::game) fn use_liquid_spawn_egg(
        &mut self,
        session: &mut Session<'_>,
        index: usize,
    ) -> io::Result<bool> {
        let Some(stack) = self.inventory[index].as_ref() else {
            return Ok(false);
        };
        let Some(kind) = stack
            .id
            .strip_suffix("_spawn_egg")
            .and_then(MobKind::from_id)
        else {
            return Ok(false);
        };
        let Some(table) = session.targeting else {
            return Ok(true);
        };
        let mut eye = self.pose.pos;
        eye[1] += self.geometry().eye();
        let reach = self.block_range();
        let Some(hit) = table.cast(eye, self.pose.rotation, reach, true, |p| {
            session.registry.block_id(&session.view.block(p)?)
        }) else {
            return Ok(true);
        };
        if !session
            .registry
            .block_state(hit.state)
            .is_some_and(|s| matches!(s.name.as_str(), "minecraft:water" | "minecraft:lava"))
        {
            return Ok(true);
        }
        if self.waiting
            || self.has_transient_items()
            || self.life.active.is_some()
            || !self.abilities.mode.may_build()
            || session.spawn_protected(hit.pos)
            || (session.world.copied() && !session.world.in_place_java())
            || crate::menu::metadata(session.registry, stack).is_err()
        {
            self.force_held_slot(session, index)?;
            return Ok(true);
        }
        let [x, y, z] = hit.pos.map(f64::from);
        match session.world.summon_egg_stack(
            &session.view,
            kind.id(),
            [x + 0.5, y, z + 0.5],
            stack,
            Some(hit),
        ) {
            Ok(_) => self.finish_egg(session, index, hit.pos, "minecraft:entity_place", false)?,
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                self.force_held_slot(session, index)?
            }
            Err(error) => return Err(error),
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn egg(components: &str) -> Item {
        let snbt =
            format!(r#"{{id:"minecraft:cow_spawn_egg",count:1,components:{{{components}}}}}"#);
        Item::parse(&crate::nbt::snbt::compound(&snbt).unwrap()).unwrap()
    }

    #[test]
    fn plain_and_named_eggs_keep_the_ordinary_path() {
        let cow = MobKind::from_id("minecraft:cow").unwrap();
        assert_eq!(egg_data(&egg(""), cow).unwrap(), None);
        assert_eq!(
            egg_data(&egg(r#""minecraft:custom_name":"Maple""#), cow).unwrap(),
            None
        );
    }

    #[test]
    fn entity_data_is_carried_without_identity_or_position() {
        let cow = MobKind::from_id("minecraft:cow").unwrap();
        let stack = egg(
            r#""minecraft:custom_name":"Maple","minecraft:entity_data":{id:"minecraft:cow",
            Age:-24000,NoAI:1b,Silent:1b,Invulnerable:1b,CustomNameVisible:1b,Health:4f,
            Variant:"minecraft:warm",Pos:[1d,2d,3d],Motion:[0d,0d,0d],UUID:[I;1,2,3,4],
            ExtraNbt:{note:"kept"}}"#,
        );
        let data = egg_data(&stack, cow).unwrap().unwrap();
        for key in ["id", "Pos", "Motion", "UUID"] {
            assert!(data.get(key).is_none(), "{key}");
        }
        assert_eq!(data.get("Age"), Some(&Tag::Int(-24000)));
        assert_eq!(data.get("NoAI"), Some(&Tag::Byte(1)));
        assert_eq!(
            data.get("Variant"),
            Some(&Tag::String("minecraft:warm".into()))
        );
        assert_eq!(data.get("CustomName"), Some(&Tag::String("Maple".into())));
        assert!(matches!(data.get("ExtraNbt"), Some(Tag::Compound(_))));
    }

    #[test]
    fn entity_data_for_another_mob_is_rejected() {
        let cow = MobKind::from_id("minecraft:cow").unwrap();
        let stack = egg(r#""minecraft:entity_data":{id:"minecraft:pig"}"#);
        assert!(egg_data(&stack, cow).is_err());
        let stack =
            egg(r#""minecraft:entity_data":{Age:1},"minecraft:enchantment_glint_override":1b"#);
        assert!(egg_data(&stack, cow).is_err());
    }
}
