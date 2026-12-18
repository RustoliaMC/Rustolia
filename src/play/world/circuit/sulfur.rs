//! PotentSulfurBlockEntity. Water depth caps the geyser height and seeds
//! the on/off cycle. A covered outlet suspends both stages of the timer.
use super::*;
use crate::nbt::Tag;
use crate::play::PlateEntity;
use crate::random::{PositionalRandomFactory, RandomSource, XoroshiroRandomSource};
use crate::redstone::sulfur::{ID, phase, set};
use crate::registry::CollisionBox;
use crate::targeting::{Targeting, clear_cells};

impl Queue {
    pub(in crate::play::world) fn sulfur_changed(&mut self) {
        self.sulfur = None;
    }
}

pub(super) fn scan(data: &ChunkData) -> Box<[Pos]> {
    let mut vents = Vec::new();
    if let Ok(entries) = data.block_entities() {
        for tag in entries {
            let Tag::Compound(c) = tag else { continue };
            if !matches!(c.get("id"),Some(Tag::String(id)) if *id == ID) {
                continue;
            }
            if let (Some(&Tag::Int(x)), Some(&Tag::Int(y)), Some(&Tag::Int(z))) =
                (c.get("x"), c.get("y"), c.get("z"))
            {
                let pos = [x, y, z];
                if chunk(pos) == data.pos() && data.potent_sulfur(pos).is_ok() {
                    vents.push(pos);
                }
            }
        }
    }
    vents.into_boxed_slice()
}

fn center(pos: Pos) -> [f64; 3] {
    pos.map(|v| f64::from(v) + 0.5)
}
fn floor(p: [f64; 3]) -> Pos {
    p.map(|v| v.floor() as i32)
}

pub(in crate::play::world) struct Exposure<'a> {
    pub bounds: CollisionBox,
    in_place_java: bool,
    pub limit: Option<f64>,
    pub affected: &'a dyn Fn([f64; 3]) -> bool,
    event: Option<(
        &'a crate::play::GeyserEvents,
        Arc<TickWorld>,
        Arc<ChunkData>,
    )>,
    pos: Pos,
    outlet: Pos,
}

impl Exposure<'_> {
    // Include adjacent chunks only when the entity's body can overlap
    // this volume. Never sample an inactive neighboring owner's entities.
    pub(in crate::play::world) fn cells<'a>(
        &self,
        live: &'a TickWorld,
        chunks: &'a Chunks,
        margin: f64,
    ) -> impl Iterator<Item = ChunkPos> + 'a {
        let [x, _, z] = self.bounds.min.map(|v| (v - margin).floor() as i32 >> 4);
        let [xx, _, zz] = self.bounds.max.map(|v| (v + margin).floor() as i32 >> 4);
        let in_place_java = self.in_place_java;
        (z..=zz)
            .flat_map(move |cz| (x..=xx).map(move |cx| ChunkPos::new(cx, cz)))
            .filter(move |p| {
                chunks.get(p).is_some_and(|l| {
                    l.editable && (!l.copied || in_place_java) && l.writing.strong_count() == 0
                }) && live.owns(*p)
            })
    }

    pub(in crate::play::world) fn launch(&self, entity: impl FnOnce() -> PlateEntity) {
        if let Some((send, owner, chunk)) = &self.event {
            send(crate::play::GeyserEvent {
                pos: self.pos,
                source: self.outlet,
                entity: entity(),
                owner: owner.clone(),
                chunk: chunk.clone(),
            });
        }
    }
}

impl Simulation {
    pub(super) fn sulfur_started(&self, chunks: &mut Chunks, pos: Pos, id: u32) {
        let Some(state) = self.registry.block_state(id) else {
            return;
        };
        let sound = match phase(state) {
            "continuous" => "minecraft:block.potent_sulfur.geyser_continuous_eruption",
            "erupting" => "minecraft:block.potent_sulfur.geyser_eruption",
            _ => return,
        };
        let loaded = &chunks[&chunk(pos)];
        if !self.allows_chunk(loaded) {
            return;
        }
        loaded.effects.block_event(&self.registry, pos, ID, 0, 0);
        if let Some(id) = self.registry.id("minecraft:sound_event", sound) {
            loaded.effects.block_sound(pos, id, 1., 1., None);
        }
        self.game_event(chunks, center(pos), "minecraft:block_activate", None);
    }

    fn is_water_source(&self, id: u32) -> bool {
        self.registry
            .block_metadata(id)
            .and_then(|m| self.registry.fluid_state(m.fluid_state))
            .is_some_and(|f| f.name == "minecraft:water")
    }

    fn passable(&self, id: u32) -> bool {
        self.registry
            .block_metadata(id)
            .is_some_and(|m| m.is_air || m.collision.is_empty())
            || self
                .registry
                .block_state(id)
                .is_some_and(|s| s.name == "minecraft:water")
    }

    fn outlet(&self, chunks: &Chunks, [x, y, z]: Pos) -> Option<Pos> {
        for dy in 1..=5 {
            let at = [x, y + dy, z];
            let id = self.read(chunks, at)?;
            if !self.passable(id) {
                return None;
            }
            if !self.is_water_source(id) {
                return (dy > 1).then_some(at);
            }
        }
        None
    }

    fn gas_reaches(&self, chunks: &Chunks, outlet: Pos, eye: [f64; 3]) -> bool {
        let mut from = center(outlet);
        if (0..3).map(|i| (from[i] - eye[i]).powi(2)).sum::<f64>() > 9.
            || !self
                .read(chunks, floor(eye))
                .is_some_and(|id| self.passable(id))
        {
            return false;
        }
        let mut to = eye;
        from[1] -= 1.;
        to[1] -= 1.;
        self.read(chunks, floor(to))
            .is_some_and(|id| self.is_water_source(id))
            && clear_cells(from, to, |p| {
                self.read(chunks, p).is_some_and(|id| {
                    self.registry.block_metadata(id).is_some_and(|m| {
                        Targeting::collision_ray(from, to, p, id, &m.collision).is_none()
                    })
                })
            })
    }

    pub(super) fn sulfur_tick(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        sim: &mobs::Simulation,
        ground: &ground::Ground,
        pos: Pos,
    ) -> io::Result<()> {
        let Some(id) = self.read(chunks, pos) else {
            return Ok(());
        };
        let Some(state) = self.registry.block_state(id).filter(|s| s.name == ID) else {
            return Ok(());
        };
        let phase = phase(state);
        let now = sim.clock.game_time();
        let launch = matches!(phase, "continuous" | "erupting");
        if !launch && (now % 10 != 0 || phase == "dry") {
            return Ok(());
        }
        let Some(outlet) = self.outlet(chunks, pos) else {
            return Ok(());
        };
        let water = outlet[1] - pos[1] - 1;
        let cell = chunk(pos);
        // A dormant vent still emits gas on the tick it activates. The
        // last tick of an eruption still launches before it shuts off.
        if now % 20 == 0 && phase == "dormant" {
            self.advance_sulfur(chunks, ground, pos, id, water, sim.seed)?;
        }
        let bounds = if launch {
            let [x, y, z] = pos;
            let height = (0..6 * water)
                .find(|i| {
                    !self
                        .read(chunks, [x, y + 1 + i, z])
                        .is_some_and(|n| self.passable(n))
                })
                .unwrap_or(6 * water);
            CollisionBox {
                min: [x, y + 1, z].map(f64::from),
                max: [x + 1, y + 1 + height, z + 1].map(f64::from),
            }
        } else {
            let [x, y, z] = outlet.map(f64::from);
            CollisionBox {
                min: [x - 2.5, y, z - 2.5],
                max: [x + 3.5, y + 1., z + 3.5],
            }
        };
        let event = sim
            .geyser_events
            .as_ref()
            .filter(|_| launch)
            .and_then(|send| {
                Some((
                    send,
                    self.owner.upgrade()?,
                    chunks[&cell].chunk.read().unwrap().clone(),
                ))
            });
        let affected = |eye| self.gas_reaches(chunks, outlet, eye);
        let vent = Exposure {
            in_place_java: self.in_place_java,
            bounds,
            limit: launch.then_some(f64::from(0.3_f32) + 0.1 * f64::from(water)),
            affected: &affected,
            event,
            pos,
            outlet,
        };
        sim.players
            .sulfur(live, cell, bounds, vent.limit, affected, |id| {
                vent.launch(|| PlateEntity::Player(id))
            });
        sim.sulfur(live, chunks, &vent)?;
        if launch {
            ground.geyser(live, chunks, &vent);
        }
        if now % 20 == 0 && phase == "erupting" {
            self.advance_sulfur(chunks, ground, pos, id, water, sim.seed)?;
        }
        Ok(())
    }

    fn advance_sulfur(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        pos: Pos,
        id: u32,
        water: i32,
        seed: i64,
    ) -> io::Result<()> {
        let state = self.registry.block_state(id).unwrap();
        let waiting = phase(state) == "dormant";
        let cell = chunk(pos);
        let loaded = chunks.get_mut(&cell).unwrap();
        let count = {
            let mut data = loaded.chunk.write().unwrap();
            let Ok(mut n) = data.potent_sulfur(pos) else {
                return Ok(());
            };
            if n <= 0 {
                let [x, y, z] = pos;
                let mut rng = XoroshiroRandomSource::new(seed ^ -904011478i64)
                    .fork_positional()
                    .at(x, y, z);
                n = if waiting {
                    10 * (water - 1) + rng.next_int_inclusive(15, 30)
                } else {
                    rng.next_int();
                    water - 1 + rng.next_int_inclusive(1, 2)
                };
            }
            Arc::make_mut(&mut data).set_sulfur_countdown(pos, n - 1)?;
            n - 1
        };
        self.dirty.mark(cell, loaded);
        if count == 0 {
            self.write(
                loaded,
                pos,
                set(
                    &self.registry,
                    state,
                    if waiting { "erupting" } else { "dormant" },
                ),
            )?;
            self.notify(chunks, ground, pos, Some(id))?;
            if !waiting {
                self.game_event(chunks, center(pos), "minecraft:block_deactivate", None);
            }
        }
        Ok(())
    }
}
