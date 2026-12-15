//! The insomnia spawner draws once per region, then once per eligible
//! player. It is independent of the ordinary monster cap and floor check.
use super::*;
use crate::level::BuiltinDimension;
use crate::mobs::SpawnOrigin;
use crate::play::world::farming::precipitation::with_level_random;

impl Simulation {
    pub(in crate::play::world) fn tick_phantom_spawner(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
    ) -> io::Result<()> {
        let cfg = self.phantoms;
        let difficulty = self.difficulty();
        if !self.populate
            || difficulty == Difficulty::Peaceful
            || self.dimension != BuiltinDimension::Overworld
            || cfg.max_seconds <= 0
            || cfg.insomnia_ticks < 0
            || cfg.min_seconds < 0
            || cfg.min_seconds > cfg.max_seconds
            || cfg.max_seconds > i32::MAX / 20
        {
            return Ok(());
        }
        let rules = self.clock.rules();
        if !rules.spawn_mobs || !rules.spawn_monsters || !rules.spawn_phantoms {
            return Ok(());
        }
        chunks.phantom_spawn_delay = chunks.phantom_spawn_delay.saturating_sub(1);
        if chunks.phantom_spawn_delay > 0 {
            return Ok(());
        }
        chunks.phantom_spawn_delay += with_level_random(|r| {
            Ok((cfg.min_seconds + r.next_bounded(cfg.max_seconds - cfg.min_seconds + 1)) * 20)
        })?;
        let (day, weather) = self.clock.climate();
        if crate::mobs::sky_darkening(day, weather.rain, weather.thunder) < 5 {
            return Ok(());
        }
        let Some(owner) = self.owner.upgrade() else {
            return Ok(());
        };
        let effective = self.clock.effective_difficulty(difficulty);
        for player in self.players.mob_targets() {
            let [x, y, z] = player.pos.map(|v| v.floor() as i32);
            let key = ChunkPos::new(x >> 4, z >> 4);
            if !live.owns(key) || y < self.sea_level || cfg.skip_creative && !player.vulnerable {
                continue;
            }
            let Some(source) = chunks.get(&key) else {
                continue;
            };
            if point_light::direct_sky(&source.chunk.read().unwrap(), &self.registry, x, y, z).sky
                > y
            {
                continue;
            }
            let Some((uuid, rest)) = self.players.phantom_rest(player.id) else {
                continue;
            };
            let Some(pos @ [sx, sy, sz]) = with_level_random(|rng| {
                if effective <= rng.next_float() * 3. || rng.next_bounded(rest) < cfg.insomnia_ticks
                {
                    return Ok(None);
                }
                let sy = y + 20 + rng.next_bounded(15);
                Ok(Some([
                    x - 10 + rng.next_bounded(21),
                    sy,
                    z - 10 + rng.next_bounded(21),
                ]))
            })?
            else {
                continue;
            };
            let key = ChunkPos::new(sx >> 4, sz >> 4);
            if !live.owns(key)
                || !game::allowed(pos.map(f64::from))
                || !self.dimension.build_range().contains(&sy)
            {
                continue;
            }
            let Some(loaded) = chunks
                .get(&key)
                .filter(|c| c.editable && !c.copied && c.writing.strong_count() == 0)
            else {
                continue;
            };
            let chunk = loaded.chunk.read().unwrap().clone();
            let Some(id) = (match chunk.block(sx, sy, sz) {
                Some(state) => self.registry.block_id(state),
                None => self.registry.default_block_state("minecraft:air"),
            }) else {
                continue;
            };
            if !self
                .registry
                .block_state(id)
                .zip(self.registry.block_metadata(id))
                .is_some_and(|(s, m)| population::empty("phantom", s, m))
            {
                continue;
            }
            let count = with_level_random(|r| Ok(1 + r.next_bounded(difficulty as i32 + 1)))?;
            for _ in 0..count {
                if let Some(event) = &self.phantom_events {
                    match event(crate::play::PhantomEvent {
                        player: player.id,
                        pos,
                        chunk: chunk.clone(),
                        owner: owner.clone(),
                    }) {
                        Some(true) => {}
                        Some(false) => continue,
                        None => break,
                    }
                }
                let p = [f64::from(sx) + 0.5, f64::from(sy), f64::from(sz) + 0.5];
                let mut mob = self.spawn(Kind::Phantom(0), p, false)?;
                mob.spawn_origin = Some(SpawnOrigin::Natural);
                mob.phantom.as_mut().unwrap().spawning_entity = Some(uuid);
                let mut rng = mob.brain.rng();
                let _ = rng.triangle(0., 0.11485000000000001);
                mob.gear.left = rng.next_float() < 0.05;
                mob.brain.random = rng.state().seed;
                if self
                    .approve_creature(&mob, events::CreatureSpawnReason::Natural, || chunk.clone())
                {
                    self.state.lock().unwrap().insert(mob);
                }
            }
        }
        Ok(())
    }
}
