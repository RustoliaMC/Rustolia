//! ComposterBlock.addLayer is shared by players, villagers and automation.
//! An approved zero-layer result still uses one item and produces event 1500.
use super::*;
use crate::chunk_wire::ChunkIds;
use crate::hopper::compost;
use crate::player_data::Item;
use crate::random::RandomSource;

type Pos = [i32; 3];

pub(super) enum Actor {
    Player(i32, [u8; 16]),
    Villager(i32, events::HitMob),
}

impl Actor {
    pub(super) fn approves(
        &self,
        sim: &mobs::Simulation,
        chunk: &Arc<ChunkData>,
        pos: Pos,
        old: u8,
        new: u8,
    ) -> bool {
        let Some(handler) = &sim.entity_change_block_events else {
            return true;
        };
        let Some(owner) = sim.owner.upgrade() else {
            return false;
        };
        handler(events::EntityChangeBlockEvent {
            source: match self {
                Self::Player(_, uuid) => events::EntityChangeSource::Player(*uuid),
                Self::Villager(id, mob) => events::EntityChangeSource::Mob(*id, mob.clone()),
            },
            default_cancelled: false,
            pos,
            old: compost::state(old),
            new: compost::state(new),
            chunk: chunk.clone(),
            owner,
        })
    }
}

pub(super) fn layer(
    sim: Option<&mobs::Simulation>,
    chunk: &Arc<ChunkData>,
    pos: Pos,
    level: u8,
    item: &Item,
    actor: Option<&Actor>,
) -> io::Result<Option<u8>> {
    let Some(weight) = compost::chance(&item.id).filter(|_| level < 7 && item.count > 0) else {
        return Ok(None);
    };
    // The level-zero dispatch and constant provider consume no random draw.
    let mut layers = i32::from(
        level == 0
            || weight == 100
            || farming::precipitation::with_level_random(|rng| Ok(rng.next_bounded(100) < weight))?,
    );
    if let Some(sim) = sim
        && let Some(handler) = &sim.compost_events
    {
        let Some(owner) = sim.owner.upgrade() else {
            return Ok(None);
        };
        match handler(events::CompostEvent {
            pos,
            item: item.clone(),
            layers,
            actor: actor.map(|a| match a {
                Actor::Player(id, _) => (*id, None),
                Actor::Villager(id, mob) => (*id, Some(mob.clone())),
            }),
            chunk: chunk.clone(),
            owner,
        }) {
            Some(n) => layers = n,
            None if actor.is_some() => return Ok(None),
            // CompostItemEvent without a source is not cancellable.
            None => {}
        }
    }
    if layers <= 0 {
        return Ok(Some(level));
    }
    let next = i32::from(level).wrapping_add(layers).clamp(0, 7) as u8;
    if let (Some(sim), Some(actor)) = (sim, actor)
        && !actor.approves(sim, chunk, pos, level, next)
    {
        return Ok(None);
    }
    Ok(Some(next))
}

pub(super) fn extract(
    ground: &ground::Ground,
    chunks: &Chunks,
    pos: Pos,
) -> io::Result<Vec<crate::drops::GroundItem>> {
    ground.prepare(
        chunks,
        ground::Source::Mob(jukebox::drop_origin(pos)?),
        vec![Item::new("minecraft:bone_meal", 1)?],
    )
}

pub(super) fn sound(loaded: &Loaded, registry: &RegistrySnapshot, pos: Pos, name: &str) {
    if let Some(id) = registry.id("minecraft:sound_event", name) {
        loaded.effects.block_sound(pos, id, 1., 1., None);
    }
}

pub(super) fn ready(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    power: &circuit::Simulation,
    pos @ [x, y, z]: Pos,
) -> io::Result<()> {
    let key = ChunkPos::new(x >> 4, z >> 4);
    let Some(loaded) = chunks
        .get_mut(&key)
        .filter(|l| l.editable && !l.copied && l.writing.strong_count() == 0)
    else {
        return Ok(());
    };
    let mut data = loaded.chunk.write().unwrap();
    if data.block(x, y, z).and_then(compost::level) != Some(7) {
        return Ok(());
    }
    let new = compost::state(8);
    let old = Arc::make_mut(&mut data)
        .set_block(x, y, z, new.clone())
        .map_err(io::Error::other)?;
    drop(data);
    sim.dirty.mark(key, loaded);
    loaded.broadcast(pos, &old, &new, false);
    sound(
        loaded,
        &sim.registry,
        pos,
        "minecraft:block.composter.ready",
    );
    power.notify(chunks, ground, pos, sim.registry.block_id(&old))
}

impl World {
    pub(in crate::play) fn use_composter(
        &self,
        view: &View,
        slot: &roster::Slot,
        pos @ [x, y, z]: Pos,
        level: u8,
        item: Option<&Item>,
    ) -> io::Result<bool> {
        let center = view.center;
        let key = ChunkPos::new(x >> 4, z >> 4);
        if self.save.is_copy() || !visible(center, key) || self.ground.get().is_none() {
            return Ok(false);
        }
        let (id, uuid) = (slot.id, slot.profile_id);
        let live = self.live.clone();
        let mobs = self.mobs.clone();
        let circuits = self.circuit.clone();
        let protection = self.spawn_protection.clone();
        let item = item.cloned();
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let (Some(loaded), Some(sim), Some(power)) =
                (chunks.get(&key), mobs.get(), circuits.get())
            else {
                return claim.respond(false);
            };
            if !loaded.editable
                || loaded.copied
                || loaded.writing.strong_count() != 0
                || protection.is_some_and(|p| p.applies(pos, uuid))
                || sim.players.shot_player(id, &live) != Some(uuid)
                || sim
                    .players
                    .block_user(id, Some(center), pos, 1.)
                    .is_none_or(|mode| mode == GameMode::Spectator)
            {
                return claim.respond(false);
            }
            let chunk = loaded.chunk.read().unwrap().clone();
            if chunk.block(x, y, z).and_then(compost::level) != Some(level) {
                return claim.respond(false);
            }
            let (next, drops) = match item {
                Some(item) => {
                    let actor = Actor::Player(id, uuid);
                    let Some(n) = layer(Some(sim), &chunk, pos, level, &item, Some(&actor))? else {
                        return claim.respond(false);
                    };
                    (n, Vec::new())
                }
                None if level == 8 => (0, extract(ground, chunks, pos)?),
                _ => return claim.respond(false),
            };
            let state = compost::state(next);
            let mut edited = chunk.clone();
            if next != level {
                Arc::make_mut(&mut edited)
                    .set_block(x, y, z, state.clone())
                    .map_err(io::Error::other)?;
            }
            let loaded = chunks.get_mut(&key).unwrap();
            let old = compost::state(level);
            let mut applied = false;
            claim.commit(|| {
                let mut published = loaded.chunk.write().unwrap();
                if !Arc::ptr_eq(&published, &chunk) || loaded.writing.strong_count() != 0 {
                    return Ok(false);
                }
                if next != level {
                    *published = edited;
                    drop(published);
                    sim.dirty.mark(key, loaded);
                    loaded.broadcast(pos, &old, &state, false);
                }
                if !drops.is_empty() {
                    ground.publish(drops);
                }
                applied = true;
                Ok(true)
            })?;
            if applied {
                if level == 8 {
                    sound(
                        loaded,
                        &sim.registry,
                        pos,
                        "minecraft:block.composter.empty",
                    );
                } else {
                    loaded
                        .effects
                        .level_event_data(pos, 1500, u32::from(next != level));
                }
                if next != level {
                    power.notify(chunks, ground, pos, sim.registry.block_id(&old))?;
                    power.block_event(chunks, pos, "minecraft:block_change", uuid, &state);
                }
            }
            Ok(())
        })
    }
}
