//! TrialSpawnerState and OminousItemSpawner. The hovering entity ticks
//! independently of the originating block, including after it deactivates.
use super::*;
use crate::player_data::Item;
use crate::random::RandomSource;
use crate::thrown::Thrown;

mod saved;

type Pos = [i32; 3];
type Point = [f64; 3];
type Candidate = (Point, f32);
const TYPE: &str = "minecraft:ominous_item_spawner";

#[derive(Clone)]
pub(in crate::play) struct Spawner {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pose: EntityPose,
    pub item: Item,
    age: i32,
    ticks: i32,
    delay: i32,
}

// getDispensingItems caches the loot table result for this block entity.
// Counts remain weights until the selected stack is copied with count one.
pub(super) type Cache = HashMap<Pos, (Weak<Snapshot>, Arc<[Item]>)>;

fn center(pos: Pos) -> Point {
    pos.map(|v| f64::from(v) + 0.5)
}

fn cell([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

impl World {
    pub(in crate::play) fn ominous_snapshot<'a>(
        &self,
        area: impl Into<TrackingView<'a>>,
    ) -> Vec<Spawner> {
        let view = area.into();
        let Some(sim) = self.mobs.get() else {
            return Vec::new();
        };
        sim.ominous
            .lock()
            .unwrap()
            .iter()
            .filter(|s| view.visible(s.pose.chunk()))
            .cloned()
            .collect()
    }
}

impl Simulation {
    fn supports_ominous(&self, item: &Item) -> bool {
        match item.id.as_str() {
            "minecraft:arrow" => crate::thrown::coating::valid(item, self.potions.as_deref()),
            "minecraft:lingering_potion" => {
                item.potion().is_some()
                    && crate::thrown::Kind::Lingering.supports(item, self.potions.as_deref())
            }
            "minecraft:fire_charge" | "minecraft:wind_charge" => !item.has_components(),
            _ => false,
        }
    }

    fn dispensing_items(&self, pos: Pos, loaded: &Loaded) -> io::Result<Arc<[Item]>> {
        let current = Arc::downgrade(&loaded.chunk);
        if let Some((column, items)) = self.dispensing.lock().unwrap().get(&pos)
            && column.ptr_eq(&current)
        {
            return Ok(items.clone());
        }
        let [x, y, z] = pos;
        let coarse = [
            (x as f32 / 30.).floor() as i32,
            (y as f32 / 20.).floor() as i32,
            (z as f32 / 30.).floor() as i32,
        ];
        let seed = self
            .seed
            .wrapping_add(crate::protocol::pack_position(coarse));
        let Some(world) = self.gateway_world.get().and_then(Weak::upgrade) else {
            return Ok(Arc::from([]));
        };
        let items: Arc<[Item]> = world.treasure.ominous_items(seed, &self.registry)?.into();
        let mut cache = self.dispensing.lock().unwrap();
        cache.retain(|_, (chunk, _)| chunk.strong_count() > 0);
        cache.insert(pos, (current, items.clone()));
        Ok(items)
    }

    fn ominous_target(
        &self,
        pos: Pos,
        range: i32,
        players: &[[u8; 16]],
        mobs: &[[u8; 16]],
        random: &mut impl RandomSource,
    ) -> Option<Candidate> {
        let [x, y, z] = center(pos);
        let nearby = |[a, b, c]: Point| {
            (a - x) * (a - x) + (b - y) * (b - y) + (c - z) * (c - z) <= f64::from(range).powi(2)
        };
        let online = self.players.trial_all_players();
        let mut candidates = Vec::new();
        for id in players {
            if let Some(p) = online
                .iter()
                .find(|p| p.uuid == *id && !p.creative && nearby(p.pos))
            {
                candidates.push((p.pos, (p.body.max[1] - p.body.min[1]) as f32));
            }
        }
        if candidates.is_empty() {
            return None;
        }
        if random.next_boolean() {
            // A mob draw with no nearby living tracked mobs fails this tick.
            candidates.clear();
            let groups = self.mob_snapshot(cell(pos));
            for id in mobs {
                if let Some(m) = groups
                    .iter()
                    .flat_map(|v| v.iter())
                    .find(|m| m.uuid == *id && m.health > 0. && nearby(m.pose.pos))
                {
                    let body = m.body(m.pose.pos);
                    candidates.push((m.pose.pos, (body.max[1] - body.min[1]) as f32));
                }
            }
        }
        match candidates.len() {
            0 => None,
            1 => Some(candidates[0]),
            count => Some(candidates[random.next_bounded(count as i32) as usize]),
        }
    }

    // ClipContext.Block.VISUAL usually uses the empty-context collision
    // shape. Transparent blocks and bars have no visual obstruction.
    fn ominous_position(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        (start, height): Candidate,
        random: &mut impl RandomSource,
    ) -> Option<Point> {
        let mut end = start;
        end[1] += f64::from(height + 2. + random.next_bounded(4) as f32);
        let key = cell(start.map(|v| v.floor() as i32));
        let loaded = chunks.get(&key)?;
        if !live.owns(key)
            || !loaded.editable
            || loaded.copied
            || loaded.writing.strong_count() != 0
        {
            return None;
        }
        let chunk = loaded.chunk.read().unwrap();
        let visual = |[x, y, z]: Pos| {
            let state = chunk.block(x, y, z)?;
            let name = state.name().to_string_lossy();
            if name == "minecraft:glass"
                || name.ends_with("_glass")
                || name.ends_with("glass_pane")
                || name.ends_with("_bars")
                || name.ends_with("copper_grate")
                || name == "minecraft:powder_snow"
            {
                return self.registry.default_block_state("minecraft:air");
            }
            if name == "minecraft:soul_sand" || name == "minecraft:mud" {
                return self.registry.default_block_state("minecraft:stone");
            }
            if name == "minecraft:snow" {
                let layers = state
                    .property("layers")
                    .map(|value| value.to_string_lossy().parse::<u8>())
                    .transpose()
                    .ok()?
                    .unwrap_or(1);
                if layers >= 8 {
                    return self.registry.default_block_state("minecraft:stone");
                }
                // Snow's collision shape is one layer shorter than its visual shape.
                return self
                    .registry
                    .block_state_id("minecraft:snow", &[("layers", &(layers + 1).to_string())]);
            }
            self.registry.block_id(state)
        };
        let hit = crate::targeting::clip_path(&self.registry, start, end, visual)?;
        let [x, y, z] = hit.map_or_else(|| end.map(|v| v.floor() as i32), |hit| hit.pos);
        self.registry
            .chunk_metadata(chunk.block(x, y - 1, z)?)?
            .collision
            .is_empty()
            .then(|| center([x, y - 1, z]))
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::play::world) fn ominous_item(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        pos: Pos,
        range: i32,
        players: &[[u8; 16]],
        mobs: &[[u8; 16]],
        ready: bool,
    ) -> io::Result<bool> {
        let Some(loaded) = chunks.get(&cell(pos)).filter(|c| c.editable && !c.copied) else {
            return Ok(false);
        };
        let items = self.dispensing_items(pos, loaded)?;
        farming::precipitation::with_level_random(|random| {
            let total: i32 = items.iter().map(|item| i32::from(item.count)).sum();
            if total == 0 {
                return Ok(false);
            }
            // WeightedList.getRandom precedes the cooldown check in ACTIVE.
            let mut index = random.next_bounded(total);
            if !ready {
                return Ok(false);
            }
            let Some(target) = self.ominous_target(pos, range, players, mobs, random) else {
                return Ok(false);
            };
            let Some(point) = self.ominous_position(chunks, live, target, random) else {
                return Ok(false);
            };
            let mut item = items
                .iter()
                .find(|item| {
                    index -= i32::from(item.count);
                    index < 0
                })
                .unwrap()
                .clone();
            item.count = 1;
            if !self.supports_ominous(&item) {
                return Ok(false);
            }
            let mut uuid = [0; 16];
            getrandom::fill(&mut uuid).map_err(io::Error::other)?;
            uuid[6] = (uuid[6] & 15) | 64;
            uuid[8] = (uuid[8] & 63) | 128;
            let spawner = Spawner {
                id: self.allocate()?,
                uuid,
                pose: EntityPose {
                    pos: point,
                    ..Default::default()
                },
                item,
                age: 0,
                ticks: 0,
                delay: random.next_int_inclusive(60, 120),
            };
            self.ominous.lock().unwrap().push(spawner);
            let pitch = (random.next_float() - random.next_float()) * 0.2 + 1.;
            self.play_sound(
                "minecraft:block.trial_spawner.spawn_item_begin",
                4,
                point,
                1.,
                pitch,
            );
            Ok(true)
        })
    }

    pub(in crate::play::world) fn tick_ominous(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
    ) -> io::Result<()> {
        if self.ominous.lock().unwrap().is_empty() {
            return Ok(());
        }
        // Publish the release and launch under one checkpoint barrier. Hold
        // no resident, projectile, terrain or roster locks during callbacks.
        let _checkpoint = self.rewards.read().unwrap();
        let mut warn = Vec::new();
        let mut due = Vec::new();
        self.ominous.lock().unwrap().retain_mut(|s| {
            let key = s.pose.chunk();
            if !chunks.contains_key(&key)
                || !live
                    .tick_readiness(key)
                    .is_some_and(|status| status.status == FullChunkStatus::EntityTicking)
            {
                return true;
            }
            s.age = s.age.wrapping_add(1);
            s.ticks += 1;
            if s.ticks == s.delay - 36 {
                warn.push(s.pose.pos);
            }
            if s.ticks >= s.delay {
                due.push(s.clone());
                return false;
            }
            true
        });
        for point in warn {
            self.play_sound(
                "minecraft:block.trial_spawner.about_to_spawn_item",
                6,
                point,
                1.,
                1.,
            );
        }
        for spawner in due {
            let key = spawner.pose.chunk();
            let loaded = &chunks[&key];
            let pos = spawner.pose.pos.map(|v| v.floor() as i32);
            let sound = match spawner.item.id.as_str() {
                "minecraft:fire_charge" => Some(1018),
                "minecraft:wind_charge" => Some(1051),
                _ => None,
            };
            if let Some(sound) = sound {
                loaded.effects.level_event_data(pos, sound, 0);
            }
            let shot = farming::precipitation::with_level_random(|random| {
                Thrown::ominous(
                    self.allocate()?,
                    spawner.id,
                    spawner.pose.pos,
                    spawner.item,
                    random,
                )
            })?;
            if self.wind_launch(chunks, &shot, None) {
                let mut shots = self.shots.lock().unwrap();
                Arc::make_mut(shots.entry(key).or_default())
                    .push(thrown::Flight::new(shot, spawner.uuid));
            }
            loaded.effects.level_event_data(pos, 3021, 1);
        }
        Ok(())
    }
}
