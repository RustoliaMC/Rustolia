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
            .values()
            .filter(|s| view.visible(s.pose.chunk()))
            .cloned()
            .collect()
    }
}

impl Simulation {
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
            if crate::drops::stack_limit(&item, &self.registry).is_err() {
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
            self.ominous
                .lock()
                .unwrap()
                .insert(spawner.id, spawner.pose.chunk(), spawner);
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
        chunks: &mut Chunks,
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
        self.ominous
            .lock()
            .unwrap()
            .retain_active(chunks, live, |key, s| {
                if !self.gameplay_editable(&chunks[&key]) {
                    return true;
                }
                s.age = s.age.wrapping_add(1);
                s.ticks = (s.ticks + 1).min(s.delay);
                if s.ticks == s.delay - 36 {
                    warn.push(s.pose.pos);
                }
                if s.ticks >= s.delay {
                    due.push(s.clone());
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
            let point = spawner.pose.pos;
            let key = spawner.pose.chunk();
            let loaded = &chunks[&key];
            let pos = point.map(|v| v.floor() as i32);
            if let Some((mut flight, sound)) = self.ominous_projectile(&spawner)? {
                // Only explicit ProjectileItem overrides play a dispense event.
                if sound != 1002 {
                    loaded.effects.level_event_data(pos, sound, 0);
                }
                // The mob launch helper only accepts a subset of ownerless
                // projectile kinds. Every spawner launch has the same event.
                let allowed = self.wind_launch_events.as_ref().is_none_or(|callback| {
                    let Some(owner) = self.owner.upgrade() else {
                        return false;
                    };
                    let shot = &flight.shot;
                    let chunk = loaded.chunk.read().unwrap().clone();
                    callback(crate::play::WindLaunchEvent {
                        id: shot.id,
                        uuid: shot.uuid,
                        pose: shot.pose,
                        item: shot.item.clone(),
                        shooter: None,
                        chunk,
                        owner,
                    })
                    .is_some_and(|edit| flight.shot.apply_launch(edit))
                });
                if allowed {
                    let mut shots = self.shots.lock().unwrap();
                    Arc::make_mut(shots.entry(key).or_default()).push(flight);
                }
            } else {
                let Some(world) = self.gateway_world.get().and_then(Weak::upgrade) else {
                    continue;
                };
                let Some(ground) = world.ground.get().filter(|g| g.writable_entities(key)) else {
                    continue;
                };
                let mut drops =
                    ground.prepare(chunks, ground::Source::Mob(point), vec![spawner.item])?;
                // ItemEntity's constructor leaves the pickup delay at zero.
                for drop in &mut drops {
                    drop.set_pickup_delay(0);
                }
                ground.publish(drops);
            }
            self.ominous.lock().unwrap().remove(&spawner.id);
            loaded.effects.level_event_data(pos, 3021, 1);
            if let Some(circuit) = self.circuit.upgrade()
                && let Some(power) = circuit.get()
            {
                power.game_event(chunks, point, "minecraft:entity_place", None);
            }
        }
        Ok(())
    }

    fn ominous_projectile(&self, spawner: &Spawner) -> io::Result<Option<(thrown::Flight, i32)>> {
        let Some(sound) = Thrown::dispense_sound(&spawner.item.id) else {
            return Ok(None);
        };
        let mut item = spawner.item.clone();
        item.count = 1;
        // A small fireball carries no stack components in its saved data.
        if item.id == "minecraft:fire_charge" {
            item = Item::new(&item.id, 1)?;
        }
        let mut shot = farming::precipitation::with_level_random(|random| {
            Thrown::ominous(self.allocate()?, spawner.id, spawner.pose.pos, item, random)
        })?;
        // Preserve the original stack if the projectile codec cannot represent it.
        if !shot.kind.supports(&shot.item, self.potions.as_deref())
            || self
                .registry
                .id("minecraft:entity_type", shot.kind.id())
                .is_none()
        {
            return Ok(None);
        }
        // The native checkpoint only encodes a spawner owner for plain
        // arrows. Use its weaponless dispenser form for the other arrows
        // once the spawner disappears. Java records support either form.
        let shooter = if !self.in_place_java
            && matches!(shot.kind, crate::thrown::Kind::Arrow(_))
            && shot.item.id != "minecraft:arrow"
        {
            shot.owner = 0;
            [0; 16]
        } else {
            spawner.uuid
        };
        Ok(Some((thrown::Flight::new(shot, shooter), sound)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::{CENTER, PearlSave};
    use decorations::tests::{summon, with_world};

    fn tick(world: &Arc<World>, count: usize) -> io::Result<()> {
        let owner = world.clone();
        world.call(CENTER, move |chunks| {
            let sim = owner.mobs.get().unwrap();
            for _ in 0..count {
                sim.tick_ominous(chunks, &owner.live)?;
            }
            Ok(())
        })?
    }

    #[test]
    fn ominous_item_spawner_launches_and_restores_dispenser_projectiles() -> io::Result<()> {
        let launches = Arc::new(Mutex::new(Vec::new()));
        let log = launches.clone();
        let settings = PlaySettings {
            wind_launch_events: Some(Arc::new(move |event| {
                assert!(event.shooter.is_none());
                log.lock().unwrap().push(event.item.id.clone());
                (event.item.id != "minecraft:brown_egg")
                    .then(|| crate::play::LaunchEdit::velocity(event.pose.motion))
            })),
            ..Default::default()
        };
        let root = tempfile::tempdir()?;
        let items = [
            "arrow",
            "fire_charge",
            "wind_charge",
            "lingering_potion",
            "snowball",
            "egg",
            "spectral_arrow",
            "experience_bottle",
            "firework_rocket",
            "tipped_arrow",
            "splash_potion",
            "brown_egg",
        ];
        with_world(&root, &settings, |world, view, _| {
            // Separate the trajectories so shots cannot strike the charges.
            for (index, item) in items.iter().enumerate() {
                let x = 34 + index;
                summon(
                    world,
                    view,
                    &format!(
                        r#"/summon ominous_item_spawner {x}.5 ~ ~ {{item:{{id:"{item}"}},spawn_item_after_ticks:60L}}"#
                    ),
                )?;
            }
            tick(world, 60)?;
            assert!(world.ominous_snapshot(CENTER).is_empty());
            assert_eq!(
                *launches.lock().unwrap(),
                items.map(|id| format!("minecraft:{id}"))
            );
            let shots = world.shot_snapshot(CENTER);
            assert_eq!(shots.len(), items.len() - 1);
            for (index, item) in items[..items.len() - 1].iter().enumerate() {
                let id = format!("minecraft:{item}");
                let shot = shots.iter().find(|s| s.item.id == id).unwrap();
                assert_eq!(shot.pose.pos, [34.5 + index as f64, 94., 40.5]);
                assert!(shot.pose.motion[1] < 0.);
            }
            assert!(world.drops(CENTER, 0).items.is_empty());
            world.save_ground_and_chunks(PearlSave::All)
        })?;
        with_world(&root, &settings, |world, _, _| {
            let owner = world.clone();
            world.call(CENTER, move |chunks| {
                owner.mobs.get().unwrap().tick_shots(
                    chunks,
                    &owner.live,
                    owner.ground.get().unwrap(),
                    None,
                )
            })??;
            let shots = world.shot_snapshot(CENTER);
            assert_eq!(shots.len(), items.len() - 1);
            assert!(shots.iter().all(|s| s.ticks == 1 && s.pose.pos[1] < 94.));
            Ok(())
        })
    }

    #[test]
    fn ominous_item_spawner_releases_saved_stack_and_projectile_once() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let settings = PlaySettings::default();
        let mut expected = Vec::new();
        with_world(&root, &settings, |world, view, _| {
            for item in [
                r#"{id:"diamond",count:4,components:{"minecraft:custom_name":"Prize"}}"#,
                r#"{id:"snowball",count:3}"#,
            ] {
                summon(
                    world,
                    view,
                    &format!(
                        "/summon ominous_item_spawner ~ ~ ~ {{item:{item},spawn_item_after_ticks:67L}}"
                    ),
                )?;
            }
            tick(world, 10)?;
            for s in world.ominous_snapshot(CENTER) {
                expected.push((s.uuid, s.item));
            }
            assert_eq!(expected.len(), 2);
            world.save_ground_and_chunks(PearlSave::All)
        })?;
        with_world(&root, &settings, |world, _, _| {
            let restored = world.ominous_snapshot(CENTER);
            assert_eq!(restored.len(), 2);
            for s in restored {
                assert_eq!((s.age, s.ticks, s.delay), (10, 0, 67));
                assert!(expected.contains(&(s.uuid, s.item)));
            }
            tick(world, 66)?;
            assert!(world.shot_snapshot(CENTER).is_empty());
            assert!(world.drops(CENTER, 0).items.is_empty());
            tick(world, 2)?;
            assert!(world.ominous_snapshot(CENTER).is_empty());
            let drops = world.drops(CENTER, 0);
            assert_eq!(drops.items.len(), 1);
            let drop = drops.items.values().next().unwrap();
            assert_eq!(drop.item(), Some(&expected[0].1));
            assert_eq!(drop.item().unwrap().count, 4);
            assert_eq!(drop.pickup_delay(), 0);
            assert_eq!(drop.pos(), [40.5, 94., 40.5]);
            let shots = world.shot_snapshot(CENTER);
            assert_eq!(shots.len(), 1);
            assert_eq!(shots[0].item, Item::new("snowball", 1)?);
            world.save_ground_and_chunks(PearlSave::All)
        })?;
        with_world(&root, &settings, |world, _, _| {
            assert!(world.ominous_snapshot(CENTER).is_empty());
            assert_eq!(world.drops(CENTER, 0).items.len(), 1);
            assert_eq!(world.shot_snapshot(CENTER).len(), 1);
            Ok(())
        })
    }
}
