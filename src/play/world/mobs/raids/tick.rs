//! Raids.tick and Raid.tick. A worker advances only the raids inside its
//! current claim, including the section buffer needed for a wave spawn.
use super::*;

impl Simulation {
    pub(in crate::play::world) fn tick_raids(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        redstone_time: i64,
    ) -> io::Result<()> {
        let enabled = self.clock.rules().raids;
        if enabled {
            self.recruit_raiders(chunks, live, redstone_time);
        }
        let snapshots: Vec<_> = {
            let all = self.raids.lock().unwrap();
            if all.raids.is_empty() {
                return Ok(());
            }
            all.raids.values().cloned().collect()
        };
        for mut raid in snapshots {
            if !live.owns_teleport_area(cell(raid.center)) {
                continue;
            }
            if !enabled {
                raid.status = RaidStatus::Stopped;
            }
            if raid.status != RaidStatus::Stopped {
                raid.tick(self, chunks, live)?;
            }
            let stopped = raid.status == RaidStatus::Stopped;
            if stopped {
                self.leave_raid(raid.id, chunks, live);
            }
            let mut all = self.raids.lock().unwrap();
            if stopped {
                all.raids.remove(&raid.id);
            } else if let Some(slot) = all.raids.get_mut(&raid.id) {
                // Preserve an award reported by a raider at a region boundary
                // while this owner was processing its wave.
                for &hero in &slot.heroes {
                    if !raid.heroes.contains(&hero) {
                        raid.heroes.push(hero);
                    }
                }
                *slot = raid;
            }
        }
        Ok(())
    }

    fn leave_raid(&self, id: i32, chunks: &Chunks, live: &TickWorld) {
        let local: Vec<_> = chunks
            .keys()
            .copied()
            .filter(|&pos| live.owns(pos))
            .collect();
        let mut state = self.state.lock().unwrap();
        for key in local {
            let Some(group) = state.by_chunk.get_mut(&key) else {
                continue;
            };
            let belongs = |mob: &Mob| mob.brain.raid.is_some_and(|r| r.id == id);
            if group.iter().any(belongs) {
                for mob in Arc::make_mut(group).iter_mut().filter(|m| belongs(m)) {
                    mob.brain.raid = None;
                }
            }
        }
    }
}

impl Raid {
    fn stop(&mut self, sim: &Simulation, chunks: &Chunks, live: &TickWorld, reason: &'static str) {
        self.dispatch(
            sim,
            chunks,
            self.members(sim, live),
            RaidAction::Stop(reason),
        );
        self.status = RaidStatus::Stopped;
        self.active = false;
    }

    fn relocate(&mut self, sites: &[Pos], live: &TickWorld) -> bool {
        if village::is_village(sites, self.center) {
            return true;
        }
        let [x, y, z] = self.center.map(|n| (n >> 4) * 16 + 8);
        let mut best = None;
        let mut distance = f64::INFINITY;
        for dz in -2..=2 {
            for dy in -2..=2 {
                for dx in -2..=2 {
                    let pos = [x + 16 * dx, y + 16 * dy, z + 16 * dz];
                    let d = dist(pos, self.center);
                    if d < distance
                        && village::is_village(sites, pos)
                        && live.owns_teleport_area(cell(pos))
                    {
                        best = Some(pos);
                        distance = d;
                    }
                }
            }
        }
        let Some(new_center) = best else { return false };
        self.center = new_center;
        true
    }

    fn tick(&mut self, sim: &Simulation, chunks: &Chunks, live: &TickWorld) -> io::Result<()> {
        if self.status != RaidStatus::Ongoing {
            self.celebration += 1;
            if self.celebration >= 600 {
                self.stop(sim, chunks, live, "FINISHED");
            }
            return Ok(());
        }
        self.active = chunks
            .get(&cell(self.center))
            .is_some_and(|c| sim.gameplay_editable(c));
        if sim.difficulty() == Difficulty::Peaceful {
            self.stop(sim, chunks, live, "PEACE");
            return Ok(());
        }
        if !self.active {
            return Ok(());
        }
        let sites = village::occupied_sites(sim, chunks, self.center);
        if !self.relocate(&sites, live) {
            if self.groups == 0 {
                self.stop(sim, chunks, live, "NOT_IN_VILLAGE");
            } else {
                self.status = RaidStatus::Loss;
                self.dispatch(
                    sim,
                    chunks,
                    self.members(sim, live),
                    RaidAction::Finish(vec![]),
                );
            }
            return Ok(());
        }
        self.ticks += 1;
        if self.ticks >= 48_000 {
            self.stop(sim, chunks, live, "TIMEOUT");
            return Ok(());
        }

        let members = self.members(sim, live);
        self.remaining = members.len() as i32;
        if !members.is_empty() {
            self.foreign_wait = 0;
            let health = members.iter().map(|(_, m, ..)| m.health).sum::<f32>();
            self.progress = (health / self.total.max(1.)).clamp(0., 1.);
            return Ok(());
        }
        // A raider that crossed into a neighbouring owner's region is still
        // part of the wave. Wait for it, but never longer than a minute so a
        // stranded raider cannot hold the raid forever.
        let foreign = self.foreign_alive(sim, live);
        if foreign > 0 && self.foreign_wait < 1200 {
            self.foreign_wait += 1;
            self.remaining = foreign;
            return Ok(());
        }
        self.foreign_wait = 0;
        if self.more_waves() {
            if self.cooldown == 0 && self.groups > 0 {
                self.cooldown = 300;
                return Ok(());
            }
            if self.cooldown > 0 {
                if self.spawn.map_or(self.cooldown % 5 == 0, |p| {
                    !self.ticking(sim, chunks, live, p)
                }) {
                    self.spawn = self.find_spawn(sim, chunks, live, &sites, 8)?;
                }
                self.cooldown -= 1;
                self.progress = (300 - self.cooldown) as f32 / 300.;
                if self.cooldown > 0 {
                    return Ok(());
                }
            }
            let mut pos = self
                .spawn
                .take()
                .filter(|&p| self.ticking(sim, chunks, live, p));
            for _ in 0..6 {
                if pos.is_some() {
                    break;
                }
                pos = self.find_spawn(sim, chunks, live, &sites, 20)?;
            }
            if let Some(spawn) = pos {
                self.started = true;
                self.spawn_wave(sim, chunks, live, spawn)?;
                sim.raid_horn(self.id, spawn, reward_random()?.next_long());
            } else {
                self.stop(sim, chunks, live, "UNSPAWNABLE");
            }
        } else if self.started {
            self.progress = 0.;
            if self.post < 40 {
                self.post += 1;
                return Ok(());
            }
            self.status = RaidStatus::Victory;
            let mut winners = Vec::new();
            for &uuid in &self.heroes {
                if let Some(id) = sim.players.raid_hero(uuid, self.omen.clamp(1, 5) as u8) {
                    sim.players.raid_won(uuid);
                    winners.push(id);
                }
            }
            self.dispatch(sim, chunks, members, RaidAction::Finish(winners));
        }
        Ok(())
    }
}
