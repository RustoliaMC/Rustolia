//! DaylightDetectorBlock.tickEntity samples raw sky light on the region's
//! 20-tick clock. Inverting the detector also samples immediately.
use super::super::point_light::{Light, direct_sky};
use super::*;
use crate::chunk::DAYLIGHT;
use crate::level::BuiltinDimension;
use crate::nbt::Tag;
use crate::redstone::music;

impl Queue {
    pub(in crate::play::world) fn detector_change(&mut self) {
        self.daylight = None;
    }
}

fn discover(data: &ChunkData) -> Box<[Pos]> {
    let mut devices = Vec::new();
    if let Ok(entries) = data.block_entities() {
        for tag in entries {
            let Tag::Compound(fields) = tag else { continue };
            if !matches!(fields.get("id"), Some(Tag::String(id)) if *id == DAYLIGHT) {
                continue;
            }
            let (Some(&Tag::Int(x)), Some(&Tag::Int(y)), Some(&Tag::Int(z))) =
                (fields.get("x"), fields.get("y"), fields.get("z"))
            else {
                continue;
            };
            let pos = [x, y, z];
            if chunk(pos) == data.pos() && data.find_block_entity_id(pos, DAYLIGHT).is_ok() {
                devices.push(pos);
            }
        }
    }
    devices.into_boxed_slice()
}

// Timelines.OVERWORLD_DAY interpolates between the two noon keyframes
// with EasingType.symmetricCubicBezier(0.362F,0.241F). Keep the float
// rounding and Newton steps used by the pinned environment implementation.
fn solar_factor(day: i32) -> f32 {
    use std::f32::consts::{PI, TAU};
    let x = (day - 6000).rem_euclid(24000) as f32 / 24000.;
    let coefficients = |v: f32| (3. * v - 3. * (1. - v) + 1., -6. * v + 3. * (1. - v), 3. * v);
    let (a, b, c) = coefficients(0.362);
    let mut t = x;
    for _ in 0..4 {
        let error = ((a * t + b) * t + c) * t - x;
        if error.abs() < 1e-5 {
            break;
        }
        let slope = (3. * a * t + 2. * b) * t + c;
        t -= (error / slope).clamp(-0.25, 0.25);
    }
    let (a, b, c) = coefficients(0.241);
    let mut angle = ((a * t + b) * t + c) * t * 360. * (PI / 180.);
    let offset = if angle < PI { 0. } else { TAU };
    angle += (offset - angle) * 0.2;
    crate::physics::sin_cos_radians(angle).1
}

fn sky_level(chunks: &Chunks, registry: &RegistrySnapshot, pos @ [x, y, z]: Pos) -> io::Result<u8> {
    let key = chunk(pos);
    let data = chunks[&key].chunk.read().unwrap().clone();
    if let Some(level) = data.sky_light(x, y, z) {
        return Ok(level);
    }
    if y >= direct_sky(&data, registry, x, y, z).sky {
        return Ok(15);
    }
    // A roof can admit lateral light from the next owned chunk. No
    // tickets are granted by this read, even on an unloaded seam.
    let mut terrain = HashMap::with_capacity(9);
    for cx in key.x - 1..=key.x + 1 {
        for cz in key.z - 1..=key.z + 1 {
            let cell = ChunkPos::new(cx, cz);
            if let Some(loaded) = chunks.get(&cell).filter(|c| c.editable) {
                terrain.insert(cell, loaded.chunk.read().unwrap().clone());
            }
        }
    }
    Light::default()
        .sample(&terrain, registry, pos)
        .map(|l| l.0)
}

impl Simulation {
    pub(super) fn invert_detector(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        pos: Pos,
        state: &crate::registry::BlockState,
        player: i32,
    ) -> io::Result<bool> {
        let Some(holder) = self.mobs.upgrade() else {
            return Ok(false);
        };
        let Some(sim) = holder.get() else {
            return Ok(false);
        };
        let loaded = chunks.get_mut(&chunk(pos)).unwrap();
        if !matches!(
            loaded
                .chunk
                .read()
                .unwrap()
                .find_block_entity_id(pos, DAYLIGHT),
            Ok(Some(_))
        ) {
            return Ok(false);
        }
        self.write(loaded, pos, music::invert(&self.registry, state))?;
        self.apply(chunks, ground, &[Action::Shape(pos)], None)?;
        self.game_event(
            chunks,
            pos.map(|n| f64::from(n) + 0.5),
            "minecraft:block_change",
            Some(player),
        );
        self.detector_power(chunks, ground, sim, pos)?;
        Ok(true)
    }

    pub(super) fn tick_detectors(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        sim: &mobs::Simulation,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        let mut due = Vec::new();
        for &key in chunks.ticking_keys().iter() {
            let Some(loaded) = chunks.visible.get_mut(&key) else {
                continue;
            };
            if !loaded.editable || !self.allows_chunk(loaded) || loaded.writing.strong_count() != 0
            {
                continue;
            }
            let group = loaded
                .circuit
                .daylight
                .get_or_insert_with(|| discover(&loaded.chunk.read().unwrap()));
            if !group.is_empty()
                && live.owns(key)
                && live.tick_readiness(key).is_some_and(|s| {
                    matches!(
                        s.status,
                        FullChunkStatus::BlockTicking | FullChunkStatus::EntityTicking
                    )
                })
            {
                due.extend_from_slice(group);
            }
        }
        for pos in due {
            self.detector_power(chunks, ground, sim, pos)?;
        }
        Ok(())
    }

    fn detector_power(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        sim: &mobs::Simulation,
        pos: Pos,
    ) -> io::Result<()> {
        let Some(id) = self.read(chunks, pos) else {
            return Ok(());
        };
        let Some(state) = self.registry.block_state(id).filter(|s| s.name == DAYLIGHT) else {
            return Ok(());
        };
        let sky = if sim.dimension.skylight() {
            sky_level(chunks, &self.registry, pos)?
        } else {
            0
        };
        let (light, factor) = if sim.dimension == BuiltinDimension::Overworld {
            let (day, levels) = sim.clock.climate();
            let dark = crate::mobs::sky_darkening(day, levels.rain, levels.thunder);
            (sky.saturating_sub(dark), solar_factor(day))
        } else {
            (sky, 1.)
        };
        let inverted = state.pairs().any(|p| p == ("inverted", "true"));
        let target = if inverted {
            15 - light
        } else {
            (light as f32 * factor).round().clamp(0., 15.) as u8
        };
        let old = state
            .pairs()
            .find(|(k, _)| *k == "power")
            .and_then(|(_, v)| v.parse().ok())
            .unwrap_or(0);
        if old != target {
            let current = self.dispatch(chunks, &Batch::default(), pos, old, target);
            if (0..=15).contains(&current) && current != i32::from(old) {
                let next = music::power(&self.registry, state, current as u8);
                self.write(chunks.get_mut(&chunk(pos)).unwrap(), pos, next)?;
                self.notify(chunks, ground, pos, Some(id))?;
            }
        }
        Ok(())
    }
}
