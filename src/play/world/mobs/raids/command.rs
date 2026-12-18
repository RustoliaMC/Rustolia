//! Operator actions run on the same owner as Raid.tick. The console has
//! a spawn location but no player for getPlayerOrException.
use super::*;
use crate::commands::RaidCommand;

impl World {
    pub(in crate::play) fn raid_command(
        &self,
        actor: Option<(&View, &roster::Slot, i32)>,
        pos: [f64; 3],
        action: RaidCommand,
    ) -> io::Result<RaidResult> {
        use RaidCommand::*;
        if actor.is_none() && !matches!(action, Sound { .. } | SpawnLeader) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "A player is required to run this command here",
            ));
        }
        if matches!(action, Sound { local: false }) {
            return Ok(RaidResult::Silent);
        }
        let origin = pos.map(|v| v.floor() as i32);
        if let (Start(level), Some((view, slot, omen))) = (action, actor) {
            return self.begin_raid(view, slot, origin, omen, Some(level));
        }
        if self.mobs.get().is_none() || self.ground.get().is_none() {
            return Ok(match action {
                Sound { .. } | Glow => RaidResult::Silent,
                SpawnLeader => RaidResult::NoCaptain,
                _ => RaidResult::Missing,
            });
        }
        let source = cell(origin);
        let spawn;
        let (view, slot) = match actor {
            Some((view, slot, _)) => (view, Some(slot)),
            None => {
                spawn = self.watch(source)?.0;
                (&spawn, None)
            }
        };
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        self.ground_call(view, slot, move |_, chunks, claim| {
            let sim = simulation.get().unwrap();
            match action {
                Sound { .. } => {
                    // The local horn differs from the wave's raid-wide broadcast.
                    let seed =
                        farming::precipitation::with_level_random(|random| Ok(random.next_long()))?;
                    claim.respond(RaidResult::Silent)?;
                    sim.sound_at(
                        "minecraft:event.raid.horn",
                        6,
                        [pos[0] + 5., pos[1], pos[2]],
                        2.,
                        1.,
                        seed,
                    );
                    return Ok(());
                }
                SpawnLeader => {
                    let Some(loaded) = chunks
                        .get(&source)
                        .filter(|c| sim.gameplay_editable(c) && live.owns(source))
                    else {
                        return claim.respond(RaidResult::NoCaptain);
                    };
                    if !sim.allowed(Kind::Pillager) {
                        return claim.respond(RaidResult::NoCaptain);
                    }
                    let mut mob = sim.spawn(Kind::Pillager, pos, false)?;
                    mob.brain.patrol_leader = true;
                    if let Some(pillager) = mob.pillager.as_mut() {
                        pillager.leader = true;
                        pillager.patrolling = true;
                    }
                    let approved =
                        sim.approve_creature(&mob, events::CreatureSpawnReason::Default, || {
                            loaded.chunk.read().unwrap().clone()
                        });
                    return claim.commit(|| {
                        // addFreshEntityWithPassengers has no return value.
                        if approved {
                            sim.state.lock().unwrap().insert(mob);
                        }
                        Ok(RaidResult::Captain)
                    });
                }
                _ => {}
            }
            let raid = sim
                .raids
                .lock()
                .unwrap()
                .nearest(origin, Some(&live))
                .cloned();
            let Some(raid) = raid else {
                return claim.respond(if action == Glow {
                    RaidResult::Silent
                } else {
                    RaidResult::Missing
                });
            };
            match action {
                Check => {
                    let members = raid.members(sim, &live);
                    claim.respond(RaidResult::Status {
                        groups: raid.groups,
                        omen: raid.omen,
                        mobs: members.len(),
                        health: members.iter().map(|(_, m, _, _)| m.health).sum(),
                        total: raid.total,
                    })
                }
                Glow => {
                    let members = raid.members(sim, &live);
                    claim.commit(|| {
                        let mut state = sim.state.lock().unwrap();
                        for (id, member, _, _) in members {
                            let Some(mob) =
                                state
                                    .by_chunk
                                    .get_mut(&member.pose.chunk())
                                    .and_then(|group| {
                                        Arc::make_mut(group)
                                            .iter_mut()
                                            .find(|m| m.id == id && m.uuid == member.uuid)
                                    })
                            else {
                                continue;
                            };
                            mob.effects.give(
                                crate::effects::Kind::Glowing,
                                crate::effects::Details {
                                    duration: 1000,
                                    amplifier: 1,
                                    ambient: false,
                                    visible: true,
                                    icon: true,
                                },
                            )?;
                        }
                        Ok(RaidResult::Silent)
                    })
                }
                Stop | SetOmen(_) => claim.commit(|| {
                    let mut all = sim.raids.lock().unwrap();
                    let Some(current) = all.raids.get_mut(&raid.id) else {
                        return Ok(RaidResult::Missing);
                    };
                    if let SetOmen(level) = action {
                        if level > 5 {
                            return Ok(RaidResult::TooHigh(5));
                        }
                        Ok(RaidResult::Changed(std::mem::replace(
                            &mut current.omen,
                            level,
                        )))
                    } else {
                        // The next normal tick detaches the raiders and removes the entry.
                        current.active = false;
                        current.status = RaidStatus::Stopped;
                        Ok(RaidResult::Stopped)
                    }
                }),
                Start(_) | Sound { .. } | SpawnLeader => unreachable!(),
            }
        })
    }
}
