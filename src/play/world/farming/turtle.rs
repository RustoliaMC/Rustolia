//! TurtleEggBlock. One random tick advances the whole clutch. The block
//! disappears even if plugins reject every individual hatchling.
use super::*;
use crate::mobs::Kind;
use crate::random::RandomSource;

pub(in crate::play) const EGGS: &str = "minecraft:turtle_egg";

pub(in crate::play) fn count(state: &BlockState) -> u8 {
    state
        .property("eggs")
        .and_then(|s| s.to_string_lossy().parse().ok())
        .unwrap_or(1)
}

fn sand(patch: &Patch<'_>, pos: Pos) -> bool {
    patch
        .block(offset(pos, 0))
        .is_some_and(|s| Kind::turtle_sand(s.name()))
}

fn sound(sim: &mobs::Simulation, pos: Pos, name: &str, volume: f32, roll: f32) {
    sim.play_sound(
        name,
        4,
        pos.map(|v| f64::from(v) + 0.5),
        volume,
        0.9 + roll * 0.2,
    );
}

pub(in crate::play::world) fn break_sound(sim: &mobs::Simulation, pos: Pos) {
    let roll = precipitation::with_level_random(|r| Ok(r.next_float())).unwrap_or(0.5);
    sound(sim, pos, "minecraft:entity.turtle.egg_break", 0.7, roll);
}

/// Both egg collision shapes are seven pixels tall. Check the actual
/// supporting column when only the edge of the entity landed on the egg.
pub(in crate::play) fn support(
    registry: &crate::registry::RegistrySnapshot,
    body: crate::registry::CollisionBox,
    pos: [f64; 3],
    old: [f64; 3],
    block: &dyn Fn(i32, i32, i32) -> Option<u32>,
) -> Option<Pos> {
    if (pos[1] - pos[1].floor() - 7. / 16.).abs() > 1e-6 {
        return None;
    }
    let at @ [x, y, z] = trample::support(registry, body, pos, old, block)?;
    (registry.block_state(block(x, y, z)?)?.name == EGGS).then_some(at)
}

pub(in crate::play::world) enum Contact {
    Step([bool; 2]),
    Destroy,
}

pub(in crate::play::world) fn touch(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    flow: Option<&liquid::Simulation>,
    pos: Pos,
    entity: crate::play::PlateEntity,
    contact: Contact,
) -> io::Result<bool> {
    let key = cell(pos);
    let Some(owner) = sim.owner.upgrade().filter(|o| o.owns(key)) else {
        return Ok(false);
    };
    let mut changed = false;
    let [x, y, z] = pos;
    // fallOn and stepOn roll independently. Read the clutch again each time.
    let odds = match contact {
        Contact::Step([fall, walk]) => [if fall { 3 } else { 0 }, if walk { 100 } else { 0 }],
        Contact::Destroy => [1, 0],
    };
    for odds in odds {
        if odds == 0 {
            continue;
        }
        let Some(loaded) = chunks.get(&key).filter(|c| {
            c.editable && (!c.copied || ground.in_place_java) && c.writing.strong_count() == 0
        }) else {
            break;
        };
        let chunk = loaded.chunk.read().unwrap().clone();
        let Some(old) = chunk.block(x, y, z).filter(|s| *s.name() == EGGS).cloned() else {
            break;
        };
        if odds != 1 && !precipitation::with_level_random(|r| Ok(r.next_bounded(odds) == 0))? {
            continue;
        }
        if let Some(handler) = &sim.plate_events
            && !handler(crate::play::PlateEvent {
                owner: owner.clone(),
                chunk,
                entity: entity.clone(),
                inside: false,
                pos,
            })
        {
            continue;
        }
        let mut patch = Patch::new(sim, chunks, ground);
        let eggs = count(&old);
        let next = if eggs == 1 || matches!(contact, Contact::Destroy) {
            BlockState::new("minecraft:air")
        } else {
            old.clone().with_property("eggs", (eggs - 1).to_string())
        };
        if patch.set(pos, next)? {
            break_sound(sim, pos);
            if matches!(contact, Contact::Step(_))
                && let Some(id) = patch.registry.block_id(&old)
            {
                patch.batch.events.push((pos, 2001, id));
            }
            patch
                .finish(chunks)?
                .publish(sim, chunks, ground, flow, None)?;
            changed = true;
        }
    }
    Ok(changed)
}

impl World {
    pub(in crate::play) fn step_turtle_eggs(
        &self,
        view: &View,
        actor: &roster::Slot,
        pos: Pos,
        attempts: [bool; 2],
    ) -> io::Result<()> {
        if (self.copied() && !self.in_place_java())
            || self.ground.get().is_none()
            || self.mobs.get().is_none()
        {
            return Ok(());
        }
        let simulation = self.mobs.clone();
        let liquid = self.liquid.clone();
        let entity = crate::play::PlateEntity::Player(actor.id);
        self.ground_call(view, Some(actor), move |ground, chunks, claim| {
            touch(
                simulation.get().unwrap(),
                chunks,
                ground,
                liquid.get(),
                pos,
                entity,
                Contact::Step(attempts),
            )?;
            claim.respond(())
        })
    }
}

pub(super) fn random_tick(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    // gameplay/turtle_egg_hatch_chance has constant easing in day.json.
    let chance = if patch.sim.dimension == crate::level::BuiltinDimension::Overworld
        && (21062..21905).contains(&patch.sim.clock.climate().0)
    {
        1.
    } else {
        0.002
    };
    if random.next_float() >= chance || !sand(patch, pos) {
        return Ok(());
    }
    let hatch = state
        .property("hatch")
        .and_then(|s| s.to_string_lossy().parse::<u8>().ok())
        .unwrap_or(0);
    if hatch < 2 {
        let next = state
            .clone()
            .with_property("hatch", (hatch + 1).to_string());
        if frost::form(patch, pos, state.clone(), next, None)? {
            patch
                .batch
                .vibrations
                .push((pos, "minecraft:block_change", None));
            sound(
                patch.sim,
                pos,
                "minecraft:entity.turtle.egg_crack",
                0.7,
                random.next_float(),
            );
        }
        return Ok(());
    }
    let air = BlockState::new("minecraft:air");
    if patch.allow_decay(pos, state, Some(air.clone())) && patch.set(pos, air)? {
        patch
            .batch
            .vibrations
            .push((pos, "minecraft:block_destroy", None));
        sound(
            patch.sim,
            pos,
            "minecraft:entity.turtle.egg_hatch",
            0.7,
            random.next_float(),
        );
        let chunk = &patch.terrain[&cell(pos)];
        for i in 0..count(state) {
            if let Some(id) = patch.registry.block_id(state) {
                patch.batch.events.push((pos, 2001, id));
            }
            if let Some(baby) = patch.sim.turtle_hatchling(chunk, pos, i)? {
                patch.batch.block_spawns.push(baby);
            }
        }
    }
    Ok(())
}

pub(in crate::play::world) fn lay(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    flow: Option<&liquid::Simulation>,
    source: (i32, crate::play::HitMob),
    pos: Pos,
    eggs: i32,
) -> io::Result<()> {
    if !(1..=4).contains(&eggs) {
        return Ok(());
    }
    let key = cell(pos);
    let Some(owner) = sim.owner.upgrade().filter(|o| o.owns(key)) else {
        return Ok(());
    };
    let mut patch = Patch::new(sim, chunks, ground);
    let Some(old) = patch.block(pos).filter(|s| patch.registry.is_air(s)) else {
        return Ok(());
    };
    if !sand(&patch, pos) || patch.writing.contains(&key) {
        return Ok(());
    }
    let new = BlockState::new(EGGS)
        .with_property("eggs", eggs.to_string())
        .with_property("hatch", "0");
    if let Some(handler) = &sim.entity_change_block_events
        && !handler(crate::play::EntityChangeBlockEvent {
            source: crate::play::EntityChangeSource::Mob(source.0, source.1),
            default_cancelled: false,
            old,
            new: new.clone(),
            pos,
            owner,
            chunk: patch.terrain[&key].clone(),
        })
    {
        return Ok(());
    }
    if patch.set(pos, new)? {
        let pitch = precipitation::with_level_random(|level| Ok(level.next_float()))?;
        sound(sim, pos, "minecraft:entity.turtle.lay_egg", 0.3, pitch);
        patch.batch.events.push((pos, 2012, 15));
        patch
            .finish(chunks)?
            .publish(sim, chunks, ground, flow, None)?;
    }
    Ok(())
}
