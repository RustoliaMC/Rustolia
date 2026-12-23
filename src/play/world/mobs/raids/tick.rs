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
        if redstone_time % 20 == 0 {
            self.detach_expired(live);
        }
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

    fn detach_expired(&self, live: &TickWorld) {
        let _checkpoint = self.rewards.read().unwrap();
        let mut all = self.raids.lock().unwrap();
        if all.pending_detach.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut all.pending_detach);
        let mut state = self.state.lock().unwrap();
        for (&key, group) in &mut state.by_chunk {
            for index in 0..group.len() {
                let mob = &group[index];
                let Some(member) = mob.brain.raid else { continue };
                if pending.get(&mob.uuid) != Some(&member.id) {
                    continue;
                }
                if live.owns(key) {
                    Arc::make_mut(group)[index].brain.raid = None;
                } else {
                    all.pending_detach.insert(mob.uuid, member.id);
                }
            }
        }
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
    fn expired(&self, mob: &Mob, registered: bool, sites: &[Pos], outside: &mut u8) -> bool {
        let pos = mob.pose.pos.map(|v| v.floor() as i32);
        if !mob.kind.raider() || mob.health <= 0. || dist(self.center, pos) >= 12_544. {
            return true;
        }
        if mob.ticks <= 600 {
            return false;
        }
        if !registered {
            return true;
        }
        if mob.brain.no_action_time > 2400 && !village::is_village(sites, pos) {
            *outside = outside.saturating_add(1);
        }
        *outside >= 30
    }

    fn reconcile(&mut self, sim: &Simulation, chunks: &Chunks, live: &TickWorld, sites: &[Pos]) {
        let _checkpoint = sim.rewards.read().unwrap();
        let mut all = sim.raids.lock().unwrap();
        let mut state = sim.state.lock().unwrap();
        let mut previous = std::mem::take(&mut self.tracked);
        // The dimension's resident index also contains dormant columns. Walk
        // beyond the wave search square so a teleport cannot leave a raid ID
        // or a leader attached to an otherwise unreachable mob.
        for (&key, group) in &mut state.by_chunk {
            for index in 0..group.len() {
                let mob = &group[index];
                if !mob.brain.raid.is_some_and(|member| member.id == self.id) {
                    continue;
                }
                let mut tracked = previous.remove(&mob.uuid).unwrap_or_default();
                let local = live.owns(key);
                let registered = mob.pose.chunk() == key && (!local || chunks.contains_key(&key));
                let pending = all.pending_detach.get(&mob.uuid) == Some(&self.id);
                if pending || self.expired(mob, registered, sites, &mut tracked.outside) {
                    if !pending {
                        self.total = (self.total - mob.health.max(0.)).max(0.);
                    }
                    if local {
                        all.pending_detach.remove(&mob.uuid);
                        // Wave leadership lives in RaidMember. A patrol
                        // captain keeps its banner and patrol identity.
                        Arc::make_mut(group)[index].brain.raid = None;
                    } else {
                        all.pending_detach.insert(mob.uuid, self.id);
                    }
                } else {
                    tracked.health = mob.health;
                    self.tracked.insert(mob.uuid, tracked);
                }
            }
        }
        // The reservation is still a source resident until landing commits.
        let mut pending = Vec::new();
        sim.portals.snapshot(&mut pending);
        for mob in pending.iter().flat_map(|group| group.iter()) {
            if mob.health > 0. && mob.brain.raid.is_some_and(|member| member.id == self.id) {
                let mut tracked = previous.remove(&mob.uuid).unwrap_or_default();
                tracked.health = mob.health;
                self.tracked.insert(mob.uuid, tracked);
            }
        }
        // A removal or dimension change leaves no resident to detach. Death
        // already cost the wave that health and must not shrink its total.
        for (uuid, tracked) in previous {
            if !state.removed.iter().any(|m| m.uuid == uuid && m.health <= 0.)
                && all.pending_detach.get(&uuid) != Some(&self.id)
            {
                self.total = (self.total - tracked.health).max(0.);
            }
        }
        // Checkpoints must see the reduced denominator with the detached mobs.
        if let Some(raid) = all.raids.get_mut(&self.id) {
            raid.total = self.total;
        }
    }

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

        self.tick_wave(sim, chunks, live, &sites)
    }

    fn tick_wave(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        live: &TickWorld,
        sites: &[Pos],
    ) -> io::Result<()> {
        if self.ticks % 20 == 0 {
            self.reconcile(sim, chunks, live, sites);
        }
        // The eight-chunk owner claim contains the entire 112-block
        // sphere, including after relocate. No foreign member can hold it.
        let members = self.members(sim, live);
        self.remaining = members.len() as i32;
        if !members.is_empty() {
            let mut health = 0.;
            for (_, mob, ..) in &members {
                self.tracked.entry(mob.uuid).or_default().health = mob.health;
                health += mob.health;
            }
            self.progress = (health / self.total.max(1.)).clamp(0., 1.);
            return Ok(());
        }
        self.progress = 0.;
        if self.more_waves() {
            if self.cooldown == 0 && self.groups > 0 {
                self.cooldown = 300;
                return Ok(());
            }
            if self.cooldown > 0 {
                let search = match self.spawn {
                    Some(pos) => !self.cached_spawn_valid(sim, chunks, live, pos),
                    None => self.cooldown % 5 == 0,
                };
                if search {
                    self.spawn = self.find_spawn(sim, chunks, live, sites, 8)?;
                }
                self.cooldown -= 1;
                self.progress = (300 - self.cooldown) as f32 / 300.;
                if self.cooldown > 0 {
                    return Ok(());
                }
            }
            let mut pos = self.spawn.take();
            if let Some(cached) = pos
                && !self.cached_spawn_valid(sim, chunks, live, cached)
            {
                pos = None;
            }
            for _ in 0..6 {
                if pos.is_some() {
                    break;
                }
                pos = self.find_spawn(sim, chunks, live, sites, 20)?;
            }
            if let Some(spawn) = pos {
                self.started = true;
                self.spawn_wave(sim, chunks, live, spawn)?;
                sim.raid_horn(self.id, spawn, reward_random()?.next_long());
            } else {
                self.stop(sim, chunks, live, "UNSPAWNABLE");
            }
        } else if self.started {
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

#[test]
fn stranded_wave_leader_releases_the_bar_and_final_wave() -> io::Result<()> {
    alerts::owner_test(false, |sim, live, chunks, key| {
        let center = [40, 64, 40];
        let mut raid = Raid::new(center, Difficulty::Normal);
        raid.id = 7;
        raid.started = true;
        raid.groups = raid.waves;
        raid.cooldown = 0;
        raid.total = 24.;
        let member = RaidMember {
            id: 7,
            wave: raid.groups,
            leader: true,
        };
        let mut leader = sim.spawn(Kind::Pillager, [40.5, 176., 40.5], false)?;
        leader.brain.raid = Some(member);
        leader.brain.patrol_leader = true;
        leader.health = 8.;
        let mut survivor = sim.spawn(Kind::Vindicator, [40.5, 64., 40.5], false)?;
        survivor.brain.raid = Some(RaidMember {
            leader: false,
            ..member
        });
        survivor.health = 8.;
        let id = survivor.id;
        {
            let mut state = sim.state.lock().unwrap();
            state.insert(leader);
            state.insert(survivor);
        }
        raid.ticks = 19;
        raid.tick_wave(sim, chunks, live, &[center])?;
        assert_eq!(raid.remaining, 2);
        raid.ticks = 20;
        raid.tick_wave(sim, chunks, live, &[center])?;
        assert_eq!((raid.remaining, raid.total, raid.progress), (1, 16., 0.5));
        {
            let mut state = sim.state.lock().unwrap();
            let mobs = Arc::make_mut(state.by_chunk.get_mut(&key).unwrap());
            assert!(!mobs.iter().any(|mob| mob.leads_wave(member)));
            let survivor = mobs.iter_mut().find(|m| m.id == id).unwrap();
            survivor.pose.pos[1] = 184.;
        }
        raid.ticks = 40;
        raid.tick_wave(sim, chunks, live, &[center])?;
        assert_eq!((raid.remaining, raid.total, raid.progress), (0, 8., 0.));
        assert_eq!(raid.post, 1);
        assert!(raid.tracked.is_empty());
        assert!(raid.members(sim, live).is_empty());
        for tick in 41..=80 {
            raid.ticks = tick;
            raid.tick_wave(sim, chunks, live, &[center])?;
        }
        assert!(raid.status == RaidStatus::Victory);
        assert_eq!(raid.total, 8.);
        Ok(())
    })
}

#[test]
fn inactive_raider_counts_only_eligible_outside_checks() -> io::Result<()> {
    alerts::owner_test(false, |sim, live, chunks, _| {
        let center = [40, 64, 40];
        let mut raid = Raid::new(center, Difficulty::Normal);
        raid.id = 5;
        raid.groups = 1;
        raid.total = 12.;
        raid.cooldown = 0;
        let mut mob = sim.spawn(Kind::Pillager, [40.5, 175.9, 40.5], false)?;
        mob.health = 12.;
        mob.brain.raid = Some(RaidMember {
            id: 5,
            wave: 1,
            leader: false,
        });
        mob.brain.no_action_time = 2401;
        mob.ticks = 600;
        let mut outside = 0;
        assert!(!raid.expired(&mob, false, &[center], &mut outside));
        mob.ticks += 1;
        assert!(raid.expired(&mob, false, &[center], &mut outside));
        assert!(!raid.expired(&mob, true, &[[40, 175, 40]], &mut outside));
        mob.brain.no_action_time = 2400;
        assert!(!raid.expired(&mob, true, &[center], &mut outside));
        assert_eq!(outside, 0);
        mob.brain.no_action_time += 1;
        let uuid = mob.uuid;
        sim.state.lock().unwrap().insert(mob);
        for check in 1..=29 {
            raid.ticks = check * 20;
            raid.tick_wave(sim, chunks, live, &[center])?;
            assert_eq!(raid.remaining, 1);
        }
        raid.ticks += 20;
        raid.tick_wave(sim, chunks, live, &[center, [40, 175, 40]])?;
        assert_eq!(raid.tracked[&uuid].outside, 29);
        raid.ticks += 20;
        raid.tick_wave(sim, chunks, live, &[center])?;
        assert_eq!((raid.remaining, raid.cooldown, raid.total), (0, 300, 0.));
        assert!(raid.tracked.is_empty());
        Ok(())
    })
}

#[test]
fn removed_raider_reduces_total_once_but_death_preserves_damage() -> io::Result<()> {
    alerts::owner_test(false, |sim, live, chunks, key| {
        let center = [40, 64, 40];
        let mut raid = Raid::new(center, Difficulty::Normal);
        raid.id = 8;
        raid.groups = 1;
        raid.cooldown = 0;
        raid.total = 40.;
        let mut missing = sim.spawn(Kind::Pillager, [40.5, 64., 40.5], false)?;
        let mut killed = sim.spawn(Kind::Vindicator, [41.5, 64., 40.5], false)?;
        for mob in [&mut missing, &mut killed] {
            mob.brain.raid = Some(RaidMember {
                id: 8,
                wave: 1,
                leader: false,
            });
            mob.health = 10.;
            mob.ticks = 601;
            sim.state.lock().unwrap().insert(mob.clone());
        }
        raid.ticks = 20;
        raid.tick_wave(sim, chunks, live, &[center])?;
        assert_eq!(raid.remaining, 2);
        {
            let mut state = sim.state.lock().unwrap();
            Arc::make_mut(state.by_chunk.get_mut(&key).unwrap())
                .retain(|mob| mob.id != missing.id && mob.id != killed.id);
            killed.health = 0.;
            state.removed.push_back(killed);
        }
        raid.ticks = 40;
        raid.tick_wave(sim, chunks, live, &[center])?;
        assert_eq!((raid.total, raid.remaining, raid.cooldown), (30., 0, 300));
        raid.reconcile(sim, chunks, live, &[center]);
        assert_eq!(raid.total, 30.);
        Ok(())
    })
}
