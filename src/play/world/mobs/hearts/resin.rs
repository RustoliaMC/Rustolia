use super::*;
use crate::protocol::{Packet, put_varint};

fn middle(body: crate::registry::CollisionBox) -> [f64; 3] {
    std::array::from_fn(|i| (body.min[i] + body.max[i]) * 0.5)
}

impl Simulation {
    fn heart_trails(&self, pos: Pos, mob: &Mob, towards: bool, count: usize) -> io::Result<()> {
        let Some(id) = self
            .registry
            .id("minecraft:particle_type", "minecraft:trail")
        else {
            return Ok(());
        };
        let body = mob.body(mob.pose.pos);
        let color = if towards { 16545810i32 } else { 6250335i32 };
        farming::precipitation::with_level_random(|rng| {
            for _ in 0..count {
                let mut source = std::array::from_fn(|i| {
                    body.min[i] + rng.next_double() * (body.max[i] - body.min[i])
                });
                let mut target = pos.map(|n| f64::from(n) + rng.next_double());
                if towards {
                    std::mem::swap(&mut source, &mut target);
                }
                let mut payload = Vec::with_capacity(84);
                put_varint(&mut payload, id as usize);
                for d in target {
                    payload.extend(d.to_be_bytes());
                }
                payload.extend(color.to_be_bytes());
                put_varint(&mut payload, (rng.next_bounded(40) + 10) as usize);
                payload.extend([1, 1]);
                for d in source {
                    payload.extend(d.to_be_bytes());
                }
                payload.extend([0; 24]);
                payload.extend([1, 0]);
                self.players.broadcast(
                    source,
                    512.,
                    Packet {
                        id: PlayerEntities::LEVEL_PARTICLES,
                        payload,
                    },
                );
            }
            Ok(())
        })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Keep owner-local state and inputs explicit at the simulation call site"
    )]
    pub(super) fn resin_response(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        pos: Pos,
        c: &mut Clock,
        mob: Option<&Mob>,
        state: &BlockState,
    ) -> io::Result<()> {
        // The heart already resolved the UUID on this owner. Check the
        // leash every tick, before emitting resin or tracking a new strike.
        if let Some(m) = mob
            && !Mob::within_heart(m.pose.pos, pos)
        {
            if let Some(live) = self.owner.upgrade() {
                self.remove_protector(&live, pos, m.uuid, true);
                c.uuid = None;
                c.strikes = 0;
                c.emitter = 0;
                c.stuck = 0;
                c.last = None;
            }
            return Ok(());
        }
        if let Some(m) = mob
            && m.creaking_resin != c.strikes
        {
            c.strikes = m.creaking_resin;
            if c.emitter == 0 {
                self.heart_trails(pos, m, false, 20)?;
                if state
                    .property("creaking_heart_state")
                    .is_some_and(|s| *s == "awake")
                {
                    farming::spread_resin(self, chunks, ground, flow, pos)?;
                }
                c.emitter = 100;
                c.target = middle(m.body(m.pose.pos));
            }
        }
        if c.emitter == 0 {
            return Ok(());
        }
        if c.emitter > 50
            && let Some(m) = mob
        {
            self.heart_trails(pos, m, true, 1)?;
            self.heart_trails(pos, m, false, 1)?;
        }
        if c.emitter.is_multiple_of(10) {
            if let Some(m) = mob {
                c.target = middle(m.body(m.pose.pos));
            }
            let amount = f64::from(0.2f32 + 0.8 * f32::from(100 - c.emitter) / 100.);
            let heart = center(pos);
            let sound_pos = std::array::from_fn(|i| {
                ((heart[i] - c.target[i]) * amount + c.target[i]).floor() + 0.5
            });
            self.play_sound(
                "minecraft:block.creaking_heart.hurt",
                4,
                sound_pos,
                f32::from(c.emitter) / 200. + 0.5,
                1.,
            );
        }
        c.emitter -= 1;
        Ok(())
    }
}
