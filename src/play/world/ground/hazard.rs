//! Item contact callbacks run on the same owner that moved the stack,
//! with a short-lived snapshot of the relevant block and no ground lock.
use super::*;
use crate::drops::hazard::Environment;
use crate::random::RandomSource;

pub(super) struct Contacts<'a> {
    pub ground: &'a Ground,
    pub chunks: &'a Chunks,
    pub climate: Option<&'a mobs::Simulation>,
    pub cauldrons: mobs::cauldrons::Batch,
    rain: std::cell::OnceCell<bool>,
    terrain: HashMap<ChunkPos, Arc<ChunkData>>,
}

impl<'a> Contacts<'a> {
    pub(super) fn new(
        ground: &'a Ground,
        chunks: &'a Chunks,
        climate: Option<&'a mobs::Simulation>,
    ) -> Self {
        Self {
            ground,
            chunks,
            climate,
            cauldrons: Default::default(),
            rain: std::cell::OnceCell::new(),
            terrain: HashMap::new(),
        }
    }
}

impl Environment for Contacts<'_> {
    fn column(&self, item: &GroundItem, column: crate::drops::contact::Column) -> io::Result<bool> {
        let Some(sim) = self.climate else {
            return Ok(true);
        };
        farming::bubble::inside(sim, self.chunks, column, || {
            crate::play::PlateEntity::Item(Box::new(item.clone()))
        })
    }

    fn active(&self, cell: ChunkPos) -> bool {
        self.ground.copied.is_none() && self.chunks.contains_key(&cell)
    }

    fn event(
        &self,
        item: &GroundItem,
        action: u8,
        mut cause: &'static str,
        damage: f32,
        pos: Option<[i32; 3]>,
    ) -> Option<f32> {
        let Some(sim) = self.climate else {
            return Some(damage);
        };
        let Some(handler) = &sim.ground_damage_events else {
            return Some(damage);
        };
        let owner = sim.owner.upgrade()?;
        let cell = pos.map_or_else(|| item.chunk(), |[x, _, z]| ChunkPos::new(x >> 4, z >> 4));
        if !owner.owns(cell) || !owner.owns(item.chunk()) {
            return None;
        }
        let chunk = match self.cauldrons.current(cell) {
            Some(current) => current.clone(),
            None => self.chunks.get(&cell)?.chunk.read().unwrap().clone(),
        };
        if matches!(
            cause,
            "minecraft:water_cauldron" | "minecraft:powder_snow_cauldron"
        ) {
            let [x, y, z] = pos?;
            let state = chunk.block(x, y, z)?;
            // An earlier item can have emptied this cauldron or melted
            // its remaining powder snow into water in this same tick.
            if *state.name() == "minecraft:water_cauldron" {
                cause = "minecraft:water_cauldron";
            } else if *state.name() != "minecraft:powder_snow_cauldron" {
                return None;
            }
        }
        handler(GroundDamageEvent {
            item: item.clone(),
            action,
            cause,
            damage,
            pos,
            owner,
            chunk,
            drop: None,
        })
    }

    fn lower(
        &mut self,
        item: &GroundItem,
        pos: [i32; 3],
        sweep: crate::registry::CollisionBox,
    ) -> io::Result<bool> {
        let Some(sim) = self.climate else {
            return Ok(false);
        };
        self.cauldrons.lower(sim, self.chunks, pos, sweep, || {
            events::CauldronSource::Item(Box::new(item.clone()))
        })
    }

    fn raining(&mut self, item: &GroundItem) -> bool {
        let Some(sim) = self.climate else {
            return false;
        };
        if !*self.rain.get_or_init(|| sim.clock.climate().1.is_raining()) {
            return false;
        }
        for pos in xp::nearby(self.chunks, item.chunk()) {
            self.terrain
                .entry(pos)
                .or_insert_with(|| self.chunks.get(&pos).unwrap().chunk.read().unwrap().clone());
        }
        let [x, y, z] = item.pos().map(|n| n.floor() as i32);
        let top = item.bounds().max[1].floor() as i32;
        sim.raining_at(&self.terrain, [x, y, z])
            || (top != y && sim.raining_at(&self.terrain, [x, top, z]))
    }

    fn sound(&self, item: &GroundItem, extinguish: bool) {
        const AMBIENT: u8 = 8;
        if let Some(sim) = self.climate {
            let mut rng = XoroshiroRandomSource::new(
                i64::from_be_bytes(item.uuid()[8..].try_into().unwrap())
                    ^ i64::from(item.tracking_pose().ticks),
            );
            let (cue, volume, pitch) = if extinguish {
                (
                    "minecraft:entity.generic.extinguish_fire",
                    0.7,
                    1.6 + (rng.next_float() - rng.next_float()) * 0.4,
                )
            } else {
                (
                    "minecraft:entity.generic.burn",
                    0.4,
                    2. + rng.next_float() * 0.4,
                )
            };
            sim.play_sound(cue, AMBIENT, item.pos(), volume, pitch);
        }
    }
}
