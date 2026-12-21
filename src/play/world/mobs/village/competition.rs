//! Arbitrate against one snapshot before movement. Ticket transfers must
//! be visible to both villagers regardless of their order in the tick.
use super::*;

#[derive(Default)]
pub(super) struct Change {
    forget_job: bool,
    forget_home: bool,
    forget_potential: bool,
    receive: Option<Pos>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Claim {
    Job,
    Potential,
    Home,
}

impl Village {
    pub(in crate::play::world::mobs) fn arbitrate(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        groups: &[Group],
        block: &Read<'_>,
    ) {
        if self.tickets.is_empty() {
            return;
        }
        self.compete(
            groups,
            |pos| acquire::present(chunks, pos),
            |other, site| {
                other.reaches_poi(
                    &sim.registry,
                    block,
                    site.pos,
                    site.kind.valid_range.max(1) as u32,
                )
            },
        );
    }

    fn compete(
        &mut self,
        groups: &[Group],
        site_at: impl Fn(Pos) -> Option<Site>,
        reachable: impl Fn(&Mob, Site) -> bool,
    ) {
        let mut claims = std::collections::BTreeMap::<Pos, Vec<(&Mob, Claim)>>::new();
        let mut workers = nearby::Cells::default();
        for mob in groups
            .iter()
            .flat_map(|(_, group)| group.iter())
            .filter(|m| m.kind == Kind::Villager && m.health > 0.)
        {
            let v = &mob.villager;
            for (pos, claim) in [
                (v.job, Claim::Job),
                (v.potential_job, Claim::Potential),
                (v.home, Claim::Home),
            ] {
                if let Some(pos) = pos {
                    claims.entry(pos).or_default().push((mob, claim));
                }
            }
            if !mob.baby()
                && !mob.no_ai
                && v.job.is_none()
                && v.potential_job.is_none()
                && !matches!(v.profession, NONE | NITWIT)
                && v.ai.sleeping.is_none()
            {
                workers.insert(mob.pose.pos, mob);
            }
        }
        for (pos, entries) in claims {
            // Leave uncontested validation to ValidateNearbyPoi. In particular,
            // a distant or unloaded workstation cannot invalidate a memory.
            if let [(holder, claim)] = entries.as_slice()
                && (*claim != Claim::Potential || holder.villager.profession != NONE)
            {
                continue;
            }
            let Some(site) = site_at(pos).filter(|s| s.kind.max_tickets == 1) else {
                continue;
            };
            // PoiCompetitorScan keeps the highest-XP professional. Prefer
            // an actual sleeper for a bed, then use a stable tie break.
            let winner = entries
                .iter()
                .copied()
                .filter(|(mob, claim)| {
                    let v = &mob.villager;
                    match claim {
                        Claim::Home => site.kind.id == HOME,
                        Claim::Job => site.kind.id == v.profession,
                        Claim::Potential => {
                            !mob.baby()
                                && v.job.is_none()
                                && site.kind.id != HOME
                                && (v.profession == NONE || v.profession == site.kind.id)
                        }
                    }
                })
                .max_by_key(|(mob, claim)| {
                    let v = &mob.villager;
                    (
                        v.ai.sleeping == Some(pos),
                        *claim == Claim::Job,
                        v.profession == site.kind.id,
                        if *claim == Claim::Home { 0 } else { v.xp },
                        std::cmp::Reverse(mob.id),
                    )
                });
            for (mob, claim) in entries {
                if winner.is_some_and(|(other, c)| other.id == mob.id && c == claim) {
                    continue;
                }
                let change = self.changes.entry(mob.id).or_default();
                match claim {
                    Claim::Job => change.forget_job = true,
                    Claim::Home => change.forget_home = true,
                    Claim::Potential => change.forget_potential = true,
                }
                self.release(pos);
            }
            // YieldJobSite transfers the existing ticket without freeing it
            // for a third villager or assigning two sites to one worker.
            let Some((holder, Claim::Potential)) = winner else {
                continue;
            };
            if holder.villager.profession != NONE {
                continue;
            }
            let distance = |m: &Mob| {
                (0..3)
                    .map(|i| (holder.pose.pos[i] - m.pose.pos[i]).powi(2))
                    .sum::<f64>()
            };
            let worker = workers
                .around(holder.pose.pos, 16.)
                .copied()
                .filter(|m| {
                    m.villager.profession == site.kind.id
                        && distance(m) <= 256.
                        && self.changes.get(&m.id).is_none_or(|c| c.receive.is_none())
                })
                .filter(|m| reachable(m, site))
                .min_by(|a, b| distance(a).total_cmp(&distance(b)).then(a.id.cmp(&b.id)));
            if let Some(worker) = worker {
                self.changes.entry(holder.id).or_default().forget_potential = true;
                self.changes.entry(worker.id).or_default().receive = Some(pos);
            }
        }
    }

    pub(in crate::play::world::mobs) fn apply_claims(&mut self, mob: &mut Mob) {
        let Some(change) = self.changes.remove(&mob.id) else {
            return;
        };
        let v = &mut mob.villager;
        if change.forget_job {
            v.job = None;
        }
        if change.forget_home {
            v.home = None;
        }
        if change.forget_potential {
            v.potential_job = None;
            v.ai.plan().assigned = None;
        }
        mob.brain.path.clear();
        mob.brain.target = None;
        mob.brain.look_target = None;
        if let Some(pos) = change.receive {
            v.potential_job = Some(pos);
            v.ai.plan().assigned = Some(self.now);
            mob.brain.look_target = Some(center(pos));
        }
    }
}

#[test]
fn contested_work_and_bed_keep_one_ticket_and_yield_only_to_reachable_workers() -> io::Result<()> {
    let job = [2, 64, 2];
    let bed = [4, 64, 2];
    let site = |pos| {
        Some(Site {
            pos,
            kind: PoiType::get(if pos == bed { HOME } else { "farmer" }).unwrap(),
            occupied: pos == bed,
        })
    };
    let mut villagers = (1..=4)
        .map(|id| Mob::new(id, Kind::Villager, Default::default(), false))
        .collect::<io::Result<Vec<_>>>()?;
    for mob in &mut villagers {
        mob.villager.profession = "minecraft:farmer";
    }
    villagers[0].villager.profession = NONE;
    villagers[0].villager.potential_job = Some(job);
    villagers[0].villager.home = Some(bed);
    villagers[1].villager.home = Some(bed);
    villagers[1].villager.ai.sleeping = Some(bed);
    let mut village = Village {
        tickets: memory_tickets(villagers.iter()),
        ..Default::default()
    };
    village.compete(
        &[(ChunkPos::new(0, 0), Arc::new(villagers.clone()))],
        site,
        |m, _| m.id == 4,
    );
    for mob in villagers.iter_mut().rev() {
        village.apply_claims(mob);
    }
    assert_eq!(villagers[0].villager.home, None);
    assert_eq!(villagers[1].villager.home, Some(bed));
    assert_eq!(villagers[0].villager.potential_job, None);
    assert_eq!(villagers[3].villager.potential_job, Some(job));
    assert_eq!(village.tickets, HashMap::from([(bed, 1), (job, 1)]));
    villagers[2].villager.job = Some(job);
    villagers[3].villager.job = Some(job);
    villagers[3].villager.potential_job = None;
    villagers[3].villager.xp = 8;
    villagers[0].villager.potential_job = Some(job);
    village.tickets = memory_tickets(villagers.iter());
    village.compete(
        &[(ChunkPos::new(0, 0), Arc::new(villagers.clone()))],
        site,
        |_, _| true,
    );
    for mob in &mut villagers {
        village.apply_claims(mob);
    }
    assert_eq!(villagers[0].villager.potential_job, None);
    assert_eq!(villagers[2].villager.job, None);
    assert_eq!(villagers[3].villager.job, Some(job));
    assert_eq!(village.tickets, memory_tickets(villagers.iter()));
    assert_eq!(village.tickets[&job], 1);
    Ok(())
}
