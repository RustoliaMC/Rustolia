//! ServerLevel.levelEvent and Canvas's extra sugar cane and wart particles.
use super::*;
use crate::protocol::{Packet, pack_position, put_varint};

pub(super) fn level(players: &PlayerEntities, pos: [i32; 3], event: i32, data: u32) {
    level_except(players, pos, event, data, None);
}

pub(super) fn level_except(
    players: &PlayerEntities,
    pos: Pos,
    event: i32,
    data: u32,
    except: Option<i32>,
) {
    let mut payload = event.to_be_bytes().to_vec();
    payload.extend(pack_position(pos).to_be_bytes());
    payload.extend(data.to_be_bytes());
    payload.push(0); // local event
    players.broadcast_except(pos.map(f64::from), 64., Packet { id: 47, payload }, except);
}

pub(super) fn happy(players: &PlayerEntities, registry: &RegistrySnapshot, pos: [i32; 3]) {
    let Some(id) = registry.id("minecraft:particle_type", "minecraft:happy_villager") else {
        return;
    };
    let center = pos.map(|n| f64::from(n) + 0.5);
    particle(players, id, center, [0.25, 0.25, 0.25, 0., 0., 0.], 10);
}

pub(super) fn mud(patch: &Patch<'_>, loaded: &Loaded, pos: Pos) -> io::Result<()> {
    let splash = patch
        .registry
        .id("minecraft:sound_event", "minecraft:entity.generic.splash")
        .ok_or_else(|| invalid("missing mud sound"))?;
    loaded.effects.block_sound(pos, splash, 1., 1., None);
    mud_splash(patch.sim, loaded, pos)
}

pub(super) fn mud_splash(sim: &mobs::Simulation, loaded: &Loaded, pos: Pos) -> io::Result<()> {
    use crate::random::RandomSource;
    let empty = sim
        .registry
        .id("minecraft:sound_event", "minecraft:item.bottle.empty")
        .ok_or_else(|| invalid("missing mud sound"))?;
    let id = sim
        .registry
        .id("minecraft:particle_type", "minecraft:splash")
        .ok_or_else(|| invalid("missing splash particle"))?;
    let [x, y, z] = pos.map(f64::from);
    precipitation::with_level_random(|random| {
        for _ in 0..5 {
            let origin = [x + random.next_double(), y + 1., z + random.next_double()];
            particle(&sim.players, id, origin, [0., 0., 0., 1., 1., 1.], 1);
        }
        Ok(())
    })?;
    loaded.effects.block_sound(pos, empty, 1., 1., None);
    Ok(())
}

pub(in crate::play::world) fn particle(
    players: &PlayerEntities,
    id: u32,
    center: [f64; 3],
    motion: [f32; 6],
    count: usize,
) {
    let mut payload = Vec::with_capacity(56);
    put_varint(&mut payload, id as usize);
    let packet = crate::protocol::particle::packet(payload, false, center, motion, count);
    players.broadcast(center, 32., packet);
}
