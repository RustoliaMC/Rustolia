use super::*;
use crate::registry::CollisionBox;

#[derive(Clone, Copy)]
enum Exit {
    Normal,
    Emergency { player: Option<i32>, smoked: bool },
}

struct Door<'a> {
    pos: Pos,
    state: &'a BlockState,
    flower: Option<Pos>,
    exit: Exit,
}

#[derive(Default)]
struct Released {
    bees: Vec<Mob>,
    honey: Option<BlockState>,
}

impl Simulation {
    fn leave(
        &self,
        chunks: &Chunks,
        door: &Door<'_>,
        occupant: &Occupant,
        rng: &mut impl RandomSource,
        released: &mut Released,
    ) -> io::Result<bool> {
        let Door {
            pos,
            state,
            flower,
            exit,
        } = *door;
        if matches!(exit, Exit::Normal) && self.bees_stay_inside() {
            return Ok(false);
        }
        let [dx, dz] = match state
            .property("facing")
            .map(|p| p.to_string_lossy())
            .as_deref()
        {
            Some("south") => [0, 1],
            Some("west") => [-1, 0],
            Some("east") => [1, 0],
            _ => [0, -1],
        };
        let [x, y, z] = pos;
        let front = [x + dx, y, z + dz];
        // A missing front chunk cannot receive a new entity. Emergency
        // evacuation can still use the center of the home cell.
        let blocked = !chunks
            .get(&key(front))
            .filter(|c| writable(self, c))
            .is_some_and(|c| {
                let chunk = c.chunk.read().unwrap();
                chunk
                    .block(front[0], y, front[2])
                    .and_then(|s| self.registry.chunk_metadata(s))
                    .is_some_and(|b| b.collision.is_empty())
            });
        if blocked && matches!(exit, Exit::Normal) {
            return Ok(false);
        }

        let [cx, cy, cz] = center(pos);
        let mut bee = occupant.release(self.spawn(Kind::Bee, center(pos), false)?, pos)?;
        let [width, height] = bee.dimensions();
        let delta = if blocked { 0. } else { 0.55 + width / 2. };
        bee.pose.pos = [
            cx + delta * f64::from(dx),
            cy - height / 2.,
            cz + delta * f64::from(dz),
        ];
        let Some(dest) = chunks.get(&bee.pose.chunk()) else {
            return Ok(false);
        };
        if !game::allowed(bee.pose.pos)
            || !self.approve_creature(&bee, events::CreatureSpawnReason::Beehive, || {
                dest.chunk.read().unwrap().clone()
            })
        {
            return Ok(false);
        }
        if flower.is_some() && bee.bee.flower.is_none() && rng.next_float() < 0.9 {
            bee.bee.flower = flower;
        }
        // tickOccupants passes the same captured state to every occupant,
        // even if two nectar-bearing bees leave in a single tick.
        match exit {
            Exit::Normal if bee.bee.nectar => {
                bee.bee.nectar = false;
                bee.bee.crops = 0;
                let level = state
                    .property("honey_level")
                    .and_then(|s| s.to_string_lossy().parse::<u8>().ok())
                    .unwrap_or(0);
                if level < 5 {
                    let gain = if rng.next_bounded(100) == 0 { 2 } else { 1 };
                    let Some(base) = self.hive_state(state) else {
                        return Ok(false);
                    };
                    let updated =
                        base.with_property("honey_level", (level + gain).min(5).to_string());
                    let chunk = chunks[&key(pos)].chunk.read().unwrap().clone();
                    if self.approve_bee_change(&bee, pos, state, &updated, &chunk) {
                        released.honey = Some(updated);
                    }
                }
            }
            Exit::Emergency {
                player: Some(id),
                smoked,
            } => {
                if let Some(pose) = self.players.mob_targets().into_iter().find(|p| p.id == id)
                    && distance(pose.pos, bee.pose.pos) <= 16.
                {
                    if smoked {
                        bee.bee.cannot_enter = 400;
                    } else if let Some(owner) = self.owner.upgrade()
                        && let Some(uuid) = self.players.shot_player(id, &owner)
                    {
                        bee.anger_bee(id, uuid, self.clock.game_time());
                    }
                }
            }
            _ => {}
        }
        released.bees.push(bee);
        Ok(true)
    }

    fn publish_bees(
        &self,
        chunks: &mut Chunks,
        pos: Pos,
        hive: Option<&Hive>,
        released: Released,
    ) -> io::Result<()> {
        let [x, y, z] = pos;
        let loaded = chunks.get_mut(&key(pos)).unwrap();
        let mut changed = None;
        let count = released.bees.len();
        {
            let _checkpoint = self.rewards.read().unwrap();
            let mut state = self.state.lock().unwrap();
            if let Some(hive) = hive {
                let mut published = loaded.chunk.write().unwrap();
                let mut data = published.clone();
                Arc::make_mut(&mut data).set_hive(pos, hive)?;
                if let Some(new) = released.honey {
                    let old = data.block(x, y, z).unwrap().clone();
                    Arc::make_mut(&mut data)
                        .set_block(x, y, z, new.clone())
                        .map_err(io::Error::other)?;
                    changed = Some((old, new));
                }
                *published = data;
                drop(published);
                loaded.hives.invalidate();
                self.dirty.mark(key(pos), loaded);
            }
            for bee in released.bees {
                state.insert(bee);
            }
        }
        for _ in 0..count {
            self.play_sound("minecraft:block.beehive.exit", 4, center(pos), 1., 1.);
        }
        if let Some((old, new)) = changed {
            loaded.publish(pos, &old, &new);
            loaded.container_changed(pos);
        }
        Ok(())
    }

    pub(super) fn tick_entry(
        &self,
        chunks: &mut Chunks,
        entry: &mut Entry,
        rng: &mut impl RandomSource,
    ) -> io::Result<()> {
        let pos @ [x, y, z] = entry.pos;
        let Some(block) = chunks[&key(pos)]
            .chunk
            .read()
            .unwrap()
            .block(x, y, z)
            .cloned()
            .filter(|b| Hive::is_hive(&b.name().to_string_lossy()))
        else {
            entry.hive.bees.clear();
            return Ok(());
        };
        let fire = fire_near(chunks, pos);
        let exit = if fire {
            Exit::Emergency {
                player: None,
                smoked: false,
            }
        } else {
            Exit::Normal
        };
        let door = Door {
            pos,
            state: &block,
            flower: entry.hive.flower,
            exit,
        };
        let mut released = Released::default();
        let mut i = 0;
        while i < entry.hive.bees.len() {
            let bee = &mut entry.hive.bees[i];
            bee.ticks = bee.ticks.saturating_add(1);
            let due = entry.retries[i] > bee.minimum;
            entry.retries[i] = entry.retries[i].saturating_add(1);
            if fire || due {
                if self.leave(chunks, &door, bee, rng, &mut released)? {
                    entry.hive.bees.remove(i);
                    entry.retries.remove(i);
                    continue;
                }
                if due {
                    entry.retries[i] = bee.minimum / 2;
                }
            }
            i += 1;
        }
        if released.bees.is_empty() {
            let loaded = &chunks[&key(pos)];
            Arc::make_mut(&mut loaded.chunk.write().unwrap()).hive_clocks(pos, &entry.hive.bees)?;
            self.dirty.mark(key(pos), loaded);
        } else {
            self.publish_bees(chunks, pos, Some(&entry.hive), released)?;
        }
        if !entry.hive.bees.is_empty() && rng.next_double() < 0.005 {
            self.play_sound(
                "minecraft:block.beehive.work",
                4,
                [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5],
                1.,
                1.,
            );
        }
        Ok(())
    }

    fn anger_nearby(&self, chunks: &Chunks, pos: Pos, rng: &mut impl RandomSource) {
        let [x, y, z] = pos.map(f64::from);
        let area = CollisionBox {
            min: [x - 8., y - 6., z - 8.],
            max: [x + 9., y + 7., z + 9.],
        };
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let players: Vec<_> = self
            .players
            .mob_targets()
            .into_iter()
            .filter(|target| area.intersects_entity(&target.body))
            .filter_map(|target| {
                self.players
                    .shot_player(target.id, &owner)
                    .map(|uuid| (target.id, uuid))
            })
            .collect();
        if players.is_empty() {
            return;
        }
        let now = self.clock.game_time();
        let mut state = self.state.lock().unwrap();
        for x in (pos[0] - 9) >> 4..=(pos[0] + 9) >> 4 {
            for z in (pos[2] - 9) >> 4..=(pos[2] + 9) >> 4 {
                let key = ChunkPos::new(x, z);
                if !chunks.contains_key(&key) {
                    continue;
                }
                let Some(group) = state.by_chunk.get_mut(&key) else {
                    continue;
                };
                let eligible = |bee: &Mob| {
                    bee.kind == Kind::Bee
                        && bee.health > 0.
                        && bee.brain.prey.is_none()
                        && area.intersects_entity(&bee.body(bee.pose.pos))
                };
                if !group.iter().any(eligible) {
                    continue;
                }
                for bee in Arc::make_mut(group).iter_mut().filter(|m| eligible(m)) {
                    let (id, uuid) = players[rng.next_bounded(players.len() as i32) as usize];
                    bee.anger_bee(id, uuid, now);
                }
            }
        }
    }

    pub(in crate::play::world) fn harvest_hive(
        &self,
        chunks: &mut Chunks,
        pos @ [x, y, z]: Pos,
        player: Option<i32>,
        smoked: bool,
    ) -> io::Result<()> {
        if player.is_some() && smoked {
            return Ok(());
        }
        let Some(loaded) = chunks.get(&key(pos)).filter(|c| writable(self, c)) else {
            return Ok(());
        };
        let (mut hive, block) = {
            let data = loaded.chunk.read().unwrap();
            (data.hive(x, y, z)?, data.block(x, y, z).unwrap().clone())
        };
        if hive.bees.is_empty() {
            return Ok(());
        }
        let mut rng = random()?;
        if player.is_some() {
            self.anger_nearby(chunks, pos, &mut rng)
        }
        let door = Door {
            pos,
            state: &block,
            flower: hive.flower,
            exit: Exit::Emergency { player, smoked },
        };
        let mut released = Released::default();
        for occupant in std::mem::take(&mut hive.bees) {
            if !self.leave(chunks, &door, &occupant, &mut rng, &mut released)? {
                hive.bees.push(occupant);
            }
        }
        if released.bees.is_empty() {
            return Ok(());
        }
        self.publish_bees(chunks, pos, Some(&hive), released)
    }

    pub(in crate::play::world) fn broken_hive(
        &self,
        chunks: &mut Chunks,
        pos: Pos,
        old: &BlockState,
        hive: Hive,
        player: Option<i32>,
        smoked: bool,
    ) -> io::Result<()> {
        let mut rng = random()?;
        let door = Door {
            pos,
            state: old,
            flower: hive.flower,
            exit: Exit::Emergency { player, smoked },
        };
        let mut released = Released::default();
        for occupant in &hive.bees {
            self.leave(chunks, &door, occupant, &mut rng, &mut released)?;
        }
        self.publish_bees(chunks, pos, None, released)?;
        // Only BeehiveBlock.playerDestroy angers bees in the area.
        // Explosions release occupants without picking a nearby target.
        if player.is_some() {
            self.anger_nearby(chunks, pos, &mut rng);
        }
        Ok(())
    }
}
