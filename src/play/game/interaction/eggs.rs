use super::*;
use crate::mobs::Kind as MobKind;
use crate::play::world::spawner_egg::Reply;
use crate::registry::CollisionBox;

enum Target {
    Spawn([f64; 3], [i32; 3]),
    Spawner(Arc<crate::chunk::ChunkData>),
}

fn egg_target(
    session: &Session<'_>,
    stack: &Item,
    against: [i32; 3],
    face: usize,
) -> Option<(MobKind, Target)> {
    if stack.spawn_egg_name().is_err() || crate::menu::metadata(session.registry, stack).is_err() {
        return None;
    }
    let kind = MobKind::from_id(stack.id.strip_suffix("_spawn_egg")?)?;
    let [x, y, z] = against;
    let chunk = session.view.chunk(ChunkPos::new(x >> 4, z >> 4))?;
    let clicked = chunk.block(x, y, z)?;
    if *clicked.name() == "minecraft:spawner" {
        return Some((kind, Target::Spawner(chunk)));
    }
    if *clicked.name() == "minecraft:trial_spawner" {
        return None;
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
            Target::Spawner(_) => (against, "minecraft:block_change"),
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
            Target::Spawn(pos, _) => {
                match session
                    .world
                    .summon_egg_stack(&session.view, kind.id(), pos, stack, None)
                {
                    Ok(_) => Reply::Changed,
                    Err(error) if error.kind() == io::ErrorKind::InvalidData => Reply::Denied,
                    Err(error) => return Err(error),
                }
            }
        };
        if !matches!(reply, Reply::Changed) {
            if matches!(reply, Reply::Disabled) {
                use crate::nbt::{Compound, Tag};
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
