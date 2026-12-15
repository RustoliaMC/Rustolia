//! EvokerAttackSpellGoal creates stationary fang entities. Each has its own
//! countdown, so a spell can finish after the evoker dies or moves away.
use super::*;
use std::f32::consts::PI;
mod saved;

const TYPE: &str = "minecraft:evoker_fangs";
const LIFE: u8 = 22;

#[derive(Clone, Copy)]
pub(in crate::play) struct Fang {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pose: EntityPose,
    pub owner: [u8; 16],
    pub warmup: i32,
    age: i32,
    life: u8,
}

impl Fang {
    pub(in crate::play) fn attack_ticks(&self) -> u8 {
        LIFE - self.life
    }
}

impl World {
    pub(in crate::play) fn fang_snapshot(&self, view: TrackingView<'_>) -> Vec<Fang> {
        let Some(sim) = self.mobs.get() else {
            return Vec::new();
        };
        sim.fangs
            .lock()
            .unwrap()
            .iter()
            .filter(|f| view.visible(f.pose.chunk()))
            .copied()
            .collect()
    }
}

impl Simulation {
    pub(super) fn cast_fangs(
        &self,
        caster: &Mob,
        target: [f64; 3],
        chunks: &Chunks,
        live: &TickWorld,
    ) -> io::Result<()> {
        let [x, y, z] = caster.pose.pos;
        let [tx, ty, tz] = target;
        let heading = crate::mobs::aim_radians(tz - z, tx - x) as f32;
        let bottom = y.min(ty).floor() as i32 - 1;
        let top = (y.max(ty) + 1.).floor() as i32;
        let mut cast = Vec::with_capacity(16);
        let mut place = |angle: f32, reach: f64, warmup: i32| -> io::Result<()> {
            let (sin, cos) = crate::physics::sin_cos_radians(angle);
            let x = x + f64::from(cos) * reach;
            let z = z + f64::from(sin) * reach;
            let cell = [x.floor() as i32, z.floor() as i32];
            let key = ChunkPos::new(cell[0] >> 4, cell[1] >> 4);
            let Some(loaded) = chunks
                .get(&key)
                .filter(|c| c.editable && !c.copied && live.owns(key))
            else {
                return Ok(());
            };
            let Some(y) = self.fang_floor(loaded, cell, bottom, top) else {
                return Ok(());
            };
            let mut uuid = [0; 16];
            getrandom::fill(&mut uuid).map_err(io::Error::other)?;
            uuid[6] = (uuid[6] & 15) | 64;
            uuid[8] = (uuid[8] & 63) | 128;
            let fang = Fang {
                id: self.allocate()?,
                uuid,
                pose: EntityPose {
                    pos: [x, y, z],
                    rotation: [angle * (180. / PI), 0.],
                    ..Default::default()
                },
                owner: caster.uuid,
                warmup,
                age: 0,
                life: LIFE,
            };
            if let Some(handler) = &self.fang_spawn_events {
                let Some(owner) = self.owner.upgrade() else {
                    return Ok(());
                };
                let chunk = loaded.chunk.read().unwrap().clone();
                if !handler(events::FangSpawnEvent {
                    id: fang.id,
                    uuid: fang.uuid,
                    pose: fang.pose,
                    caster: caster.id,
                    mob: crate::play::HitMob {
                        kind: caster.kind.id(),
                        uuid: caster.uuid,
                        pose: caster.pose,
                        health: caster.health,
                    },
                    delay: warmup,
                    chunk,
                    owner,
                }) {
                    return Ok(());
                }
            }
            cast.push(fang);
            Ok(())
        };
        if (tx - x).powi(2) + (ty - y).powi(2) + (tz - z).powi(2) < 9. {
            for i in 0..5 {
                place(heading + i as f32 * PI * 0.4, 1.5, 0)?;
            }
            for i in 0..8 {
                let angle = heading + i as f32 * PI * 2. / 8. + (std::f64::consts::TAU / 5.) as f32;
                place(angle, 2.5, 3)?;
            }
        } else {
            for i in 0..16 {
                place(heading, 1.25 * f64::from(i + 1), i)?;
            }
        }
        self.fangs.lock().unwrap().extend(cast);
        Ok(())
    }

    // The sturdy upper face is on the block below the candidate. The
    // collision height of the candidate itself raises fangs on partial blocks.
    fn fang_floor(&self, loaded: &Loaded, [x, z]: [i32; 2], bottom: i32, top: i32) -> Option<f64> {
        let bounds = self.dimension.build_range();
        let chunk = loaded.chunk.read().unwrap();
        for y in (bottom.max(bounds.start + 1)..=top.min(bounds.end)).rev() {
            let below = self.registry.chunk_metadata(chunk.block(x, y - 1, z)?)?;
            if below.sturdy_faces & 2 != 0 {
                let offset = if y == bounds.end {
                    0.
                } else {
                    self.registry
                        .chunk_metadata(chunk.block(x, y, z)?)?
                        .collision
                        .iter()
                        .map(|shape| shape.max[1])
                        .fold(0., f64::max)
                };
                return Some(f64::from(y) + offset);
            }
        }
        None
    }

    pub(in crate::play::world) fn tick_fangs(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        if self.fangs.lock().unwrap().is_empty() {
            return Ok(());
        }
        let _checkpoint = self.rewards.read().unwrap();
        let mut attacks = Vec::new();
        self.fangs.lock().unwrap().retain_mut(|fang| {
            let key = fang.pose.chunk();
            if !chunks.contains_key(&key)
                || !live
                    .tick_readiness(key)
                    .is_some_and(|status| status.status == FullChunkStatus::EntityTicking)
            {
                return true;
            }
            fang.age = fang.age.saturating_add(1);
            fang.warmup = fang.warmup.saturating_sub(1);
            if fang.warmup < 0 {
                if fang.warmup == -8 {
                    attacks.push(*fang);
                }
                if fang.life == 0 {
                    return false;
                }
                fang.life -= 1;
            }
            true
        });
        for fang in attacks {
            self.fang_damage(&fang, chunks, live, ground)?;
        }
        Ok(())
    }
}
