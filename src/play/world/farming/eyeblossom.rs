//! EyeblossomBlock and FlowerPotBlock share the Overworld transition.
//! Only free-standing flowers schedule nearby flowers of their old type.
use super::*;
use crate::protocol::{Packet, put_varint};
use crate::random::RandomSource;

const POT_OPEN: &str = "minecraft:potted_open_eyeblossom";
const POT_CLOSED: &str = "minecraft:potted_closed_eyeblossom";
const OPEN: &str = "minecraft:open_eyeblossom";
pub(super) const CLOSED: &str = "minecraft:closed_eyeblossom";

pub(super) fn scheduled(name: &str) -> bool {
    matches!(name, OPEN | CLOSED)
}

pub(super) fn ticks(state: &BlockState) -> bool {
    *state.name() == OPEN
        || *state.name() == CLOSED
        || *state.name() == POT_OPEN
        || *state.name() == POT_CLOSED
}

pub(super) struct Bloom {
    pos: Pos,
    opening: bool,
    short: bool,
    lifetime: f64,
    velocity: [f64; 3],
}

pub(super) fn tick(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
    short: bool,
) -> io::Result<()> {
    if patch.sim.dimension != crate::level::BuiltinDimension::Overworld {
        return Ok(());
    }
    let opening = (12600..23401).contains(&patch.sim.clock.climate().0);
    let potted = *state.name() == POT_OPEN || *state.name() == POT_CLOSED;
    if opening == (*state.name() == OPEN || *state.name() == POT_OPEN)
        || !patch.terrain[&cell(pos)].bed_space(pos)
    {
        return Ok(());
    }
    let next = match (potted, opening) {
        (true, true) => POT_OPEN,
        (true, false) => POT_CLOSED,
        (false, true) => OPEN,
        (false, false) => CLOSED,
    };
    let index = patch.batch.edits.len();
    if patch.set(pos, BlockState::new(next))? {
        patch.batch.notify_neighbors.push(index);
        patch
            .batch
            .vibrations
            .push((pos, "minecraft:block_change", None));
        patch.batch.blooms.push(Bloom {
            pos,
            opening,
            short,
            lifetime: 0.5 + random.next_double(),
            velocity: [
                random.next_double() - 0.5,
                random.next_double() + 1.0,
                random.next_double() - 0.5,
            ],
        });
        if !potted {
            let old = if opening { CLOSED } else { OPEN };
            for dz in -3..=3 {
                for dy in -2..=2 {
                    for dx in -3..=3 {
                        let at = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
                        if !patch.writing.contains(&cell(at))
                            && patch.block(at).is_some_and(|s| *s.name() == old)
                        {
                            let distance = f64::from(dx * dx + dy * dy + dz * dz).sqrt();
                            let delay = random.next_int_inclusive(
                                (distance * 5.) as i32,
                                (distance * 10.) as i32,
                            );
                            patch.batch.plant_ticks.push((at, old, delay));
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

impl Bloom {
    pub(super) fn send(self, sim: &mobs::Simulation, chunks: &Chunks) {
        let (color, sound) = match (self.opening, self.short) {
            (true, false) => (16545810i32, "minecraft:block.eyeblossom.open_long"),
            (true, true) => (16545810i32, "minecraft:block.eyeblossom.open"),
            (false, false) => (6250335i32, "minecraft:block.eyeblossom.close_long"),
            (false, true) => (6250335i32, "minecraft:block.eyeblossom.close"),
        };
        if let Some(id) = sim
            .registry
            .id("minecraft:particle_type", "minecraft:trail")
        {
            // TrailParticleOption.STREAM_CODEC precedes the normal
            // ClientboundLevelParticlesPacket fields.
            let center = self.pos.map(|v| f64::from(v) + 0.5);
            let mut payload = Vec::with_capacity(84);
            put_varint(&mut payload, id as usize);
            for (c, v) in center.into_iter().zip(self.velocity) {
                payload.extend((c + v * self.lifetime).to_be_bytes());
            }
            payload.extend(color.to_be_bytes());
            put_varint(&mut payload, (20. * self.lifetime) as usize);
            payload.extend([0, 0]);
            for c in center {
                payload.extend(c.to_be_bytes());
            }
            payload.extend([0; 24]); // zero spread and velocity
            payload.extend([1, 0]); // one particle, default randomization
            sim.players.broadcast(
                center,
                32.,
                Packet {
                    id: PlayerEntities::LEVEL_PARTICLES,
                    payload,
                },
            );
        }
        if let Some(id) = sim.registry.id("minecraft:sound_event", sound) {
            chunks[&cell(self.pos)]
                .effects
                .block_sound(self.pos, id, 1., 1., None);
        }
    }
}
