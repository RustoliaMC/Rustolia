//! SmallFireball. Damage and ignition use distinct events: cancelling a
//! Projectile.onHitBlock response does not veto the subsequent BlockIgniteEvent.
use super::*;
use crate::play::{HitMob, SmallFireballEvent};
use crate::thrown::{Hit, Kind as ProjectileKind, Thrown};

#[derive(Clone, Debug, PartialEq)]
pub struct FireballHit {
    pub id: i32,
    pub uuid: [u8; 16],
    pub owner: i32,
    pub shooter: [u8; 16],
    pub pose: EntityPose,
    pub ticks: i32,
    pub left_shooter: bool,
    pub incendiary: bool,
    /// None identifies a SmallFireball. LargeFireball.explosionPower is
    /// distinct from the acceleration power shared by both projectiles.
    pub power: Option<i8>,
    pub wither: Option<bool>,
    pub spawn: bool,
    pub explosion: bool,
    pub player_name: Option<Arc<str>>,
    pub shooter_mob: Option<HitMob>,
}

impl FireballHit {
    pub(in crate::play) fn player(&self) -> bool {
        self.owner > 0 && self.shooter_mob.is_none()
    }

    pub(in crate::play) fn wither_effect(
        difficulty: Difficulty,
    ) -> Option<crate::effects::Details> {
        let duration = match difficulty {
            Difficulty::Normal => 200,
            Difficulty::Hard => 800,
            _ => return None,
        };
        Some(crate::effects::Details {
            duration,
            amplifier: 1,
            ambient: false,
            visible: true,
            icon: true,
        })
    }

    fn from_shot(shot: &Thrown, shooter: [u8; 16], incendiary: bool, mob: Option<&Mob>) -> Self {
        Self {
            id: shot.id,
            uuid: shot.uuid,
            owner: mob.map_or(0, |b| b.id),
            shooter,
            pose: shot.pose,
            ticks: shot.ticks,
            left_shooter: shot.left_owner,
            incendiary,
            spawn: false,
            wither: match shot.kind {
                ProjectileKind::WitherSkull { dangerous } => Some(dangerous),
                _ => None,
            },
            power: match shot.kind {
                ProjectileKind::WitherSkull { .. } => Some(1),
                ProjectileKind::LargeFireball { power, .. } => Some(power),
                _ => None,
            },
            explosion: false,
            player_name: None,
            shooter_mob: mob.map(|m| HitMob {
                uuid: m.uuid,
                kind: m.kind.id(),
                pose: m.pose,
                health: m.health,
            }),
        }
    }
}

impl Simulation {
    pub(super) fn launch_fireball(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        mob: &Mob,
        volley: crate::mobs::Volley,
    ) -> io::Result<()> {
        self.launch_hurting_projectile(chunks, live, mob, volley, None)
    }

    pub(super) fn launch_hurting_projectile(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        mob: &Mob,
        volley: crate::mobs::Volley,
        skull: Option<bool>,
    ) -> io::Result<()> {
        let [x, _, z] = volley.pos.map(|v| v.floor() as i32);
        let key = ChunkPos::new(x >> 4, z >> 4);
        let Some(cell) = chunks
            .get(&key)
            .filter(|c| c.editable && !c.copied && live.owns(key))
        else {
            return Ok(());
        };
        if mob.kind == Kind::Blaze && !mob.silent {
            cell.effects
                .level_event_data(mob.pose.pos.map(|v| v.floor() as i32), 1018, 0);
        }
        let incendiary = skull.is_none() && self.clock.rules().mob_griefing;
        let mut shot = Thrown::small_fireball(self.allocate()?, mob.id, volley, incendiary)?;
        if let Some(dangerous) = skull {
            shot.kind = ProjectileKind::WitherSkull { dangerous };
        } else if mob.kind == Kind::Ghast {
            shot.kind = ProjectileKind::LargeFireball {
                incendiary,
                power: mob.brain.ghast.power,
                reflected: false,
            };
        }
        if let Some(callback) = &self.small_fireball_events {
            let Some(owner) = self.owner.upgrade() else {
                return Ok(());
            };
            let chunk = cell.chunk.read().unwrap().clone();
            if !callback(SmallFireballEvent {
                projectile: FireballHit::from_shot(&shot, mob.uuid, incendiary, Some(mob)),
                chunk,
                owner,
            }) {
                return Ok(());
            }
        }
        let mut flight = thrown::Flight::new(shot, mob.uuid);
        // tick_shots follows mob AI. Entity additions join the next entity tick.
        flight.pending_launch = true;
        let mut shots = self.shots.lock().unwrap();
        Arc::make_mut(shots.entry(key).or_default()).push(flight);
        Ok(())
    }

    pub(super) fn fireball_hit(&self, shot: &Thrown, shooter: [u8; 16]) -> Option<FireballHit> {
        let (incendiary, kind, reflected) = match shot.kind {
            ProjectileKind::SmallFireball { incendiary } => (incendiary, Kind::Blaze, false),
            ProjectileKind::WitherSkull { .. } => (false, Kind::Wither, false),
            ProjectileKind::LargeFireball {
                incendiary,
                reflected,
                ..
            } => (incendiary, Kind::Ghast, reflected),
            _ => return None,
        };
        let owner = self.owner.upgrade()?;
        if reflected {
            let mut hit = FireballHit::from_shot(shot, shooter, incendiary, None);
            if self.players.shot_player(shot.owner, &owner) == Some(shooter)
                && let Some(name) = self.players.operator_name(shot.owner, shooter)
            {
                hit.owner = shot.owner;
                hit.player_name = Some(name.into());
            }
            return Some(hit);
        }
        // Only expose a local, living shooter. A projectile can outlive its
        // owner or cross a region boundary in flight.
        let center = shot.pose.chunk();
        let groups = if matches!(kind, Kind::Ghast | Kind::Wither) {
            // The shoot goal can select a player up to 64 blocks away.
            // Include the adjacent columns a moving shooter can reach.
            let state = self.state.lock().unwrap();
            (-5..=5)
                .flat_map(|dx| (-5..=5).map(move |dz| ChunkPos::new(center.x + dx, center.z + dz)))
                .filter_map(|key| state.by_chunk.get(&key).cloned())
                .collect()
        } else {
            self.mob_snapshot(center)
        };
        let mob = groups.iter().flat_map(|g| g.iter()).find(|m| {
            m.id == shot.owner
                && m.kind == kind
                && m.uuid == shooter
                && m.health > 0.
                && owner.owns(m.pose.chunk())
        });
        Some(FireballHit::from_shot(shot, shooter, incendiary, mob))
    }

    pub(super) fn finish_fireball(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        contact: Hit,
        hit: FireballHit,
    ) -> io::Result<()> {
        match contact {
            Hit::Block(source, face) if hit.incendiary && hit.power.is_none() => {
                let pos = crate::redstone::offset(source, face);
                self.ignite_fireball(chunks, ground, flow, source, pos, hit)?;
            }
            Hit::Entity(id) if (FIRST_ID..END_ID).contains(&id) => {
                if self
                    .hit_stand(
                        chunks,
                        live,
                        ground,
                        id,
                        crate::play::StandCause::Fireball(&hit),
                    )?
                    .is_some()
                {
                    return Ok(());
                }
                let mut victim = None;
                self.area_targets(chunks, live, hit.pose.chunk(), |pos, index, mob| {
                    if mob.id == id {
                        victim = Some(Impact {
                            pos,
                            index,
                            mob: mob.clone(),
                            sequence: mob.damage_sequence,
                        });
                    }
                });
                if let Some(mut impact) = victim {
                    let [x, _, z] = hit.pose.motion;
                    let owner = (hit.owner > 0).then_some(hit.owner);
                    let push = |mob: &mut Mob| sweep::push(mob, [x, z]);
                    let hurt = if hit.wither.is_some() {
                        impact
                            .mob
                            .hurt_wither_skull(&self.registry, owner, hit.id, push)
                    } else if hit.power.is_some() {
                        impact.mob.hurt_large_fireball(
                            &self.registry,
                            owner,
                            hit.id,
                            hit.player(),
                            push,
                        )
                    } else {
                        impact
                            .mob
                            .hurt_small_fireball(&self.registry, owner, hit.id, push)
                    };
                    if hurt {
                        impact.mob.record_direct(
                            hit.id,
                            if hit.wither.is_some() {
                                "minecraft:wither_skull"
                            } else if hit.power.is_some() {
                                "minecraft:fireball"
                            } else {
                                "minecraft:small_fireball"
                            },
                            hit.pose.pos,
                        );
                        if hit.player() {
                            impact.mob.kill_credit = Some((hit.shooter, 100));
                        }
                        let skull = hit.wither.is_some();
                        if skull
                            && impact.mob.health > 0.
                            && splash::can_affect(impact.mob.kind, "minecraft:wither")
                            && let Some(effect) = FireballHit::wither_effect(self.difficulty())
                        {
                            impact
                                .mob
                                .effects
                                .give(crate::effects::Kind::Wither, effect)?;
                        }
                        let killed = (skull && owner.is_some() && impact.mob.health <= 0.)
                            .then(|| impact.mob.clone());
                        self.publish_area_impacts(chunks, ground, vec![impact])?;
                        if let Some(victim) = killed {
                            let dead = self
                                .state
                                .lock()
                                .unwrap()
                                .by_chunk
                                .get(&victim.pose.chunk())
                                .is_some_and(|group| {
                                    group
                                        .iter()
                                        .any(|m| m.uuid == victim.uuid && m.health <= 0.)
                                });
                            if dead {
                                self.heal_skull_owner(chunks, &hit);
                                self.wither_rose(chunks, live, ground, flow, &victim)?;
                            }
                        }
                    }
                }
            }
            Hit::Entity(id) => self.players.fireball_hit(live, id, hit),
            _ => {}
        }
        Ok(())
    }

    pub(super) fn explode_fireball(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        mut shot: FireballHit,
    ) -> io::Result<()> {
        let Some(power) = shot.power else {
            return Ok(());
        };
        let Some(owner) = self.owner.upgrade() else {
            return Ok(());
        };
        let key = shot.pose.chunk();
        let Some(cell) = chunks
            .get(&key)
            .filter(|c| c.editable && !c.copied && owner.owns(key))
        else {
            return Ok(());
        };
        let (radius, fire) = if let Some(prime) = &self.fireball_prime_events {
            let chunk = cell.chunk.read().unwrap().clone();
            let Some(approved) = prime(SmallFireballEvent {
                projectile: shot.clone(),
                chunk,
                owner,
            }) else {
                return Ok(());
            };
            approved
        } else {
            (f32::from(power), shot.incendiary)
        };
        // Match the two-column owner limit used for creeper explosions.
        if !(0.0..=16.).contains(&radius) {
            return Ok(());
        }
        shot.explosion = true;
        let source = farming::blast::BlastSource::Fireball {
            shot: &shot,
            radius,
            fire,
            terrain: self.clock.rules().mob_griefing,
            visual: true,
        };
        farming::blast::explode(self, chunks, ground, flow, shot.pose.pos, source)
    }
}

impl Simulation {
    pub(super) fn blaze_attack(
        &self,
        mob: &mut Mob,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        players: &[crate::mobs::Target],
        decisions: &targeting::Decisions<'_>,
    ) -> (
        ([f32; 2], bool, Option<crate::mobs::Strike>),
        Option<crate::mobs::Volley>,
    ) {
        let filter = |source: &Mob, old, proposed, reason| {
            let next = decisions.decide(source, old, proposed, reason)?;
            Some(next.filter(|t| decisions.combat_target(source, t.id).is_some()))
        };
        // Only a recent hit or a retained target may introduce a mob to
        // BlazeAttackGoal. Ordinary acquisition is still player-only.
        let select = mob.ticks <= 1 || mob.ticks.wrapping_add(mob.id) & 1 == 0;
        let hurt = mob
            .attacker
            .filter(|_| select && mob.hurt_ticks >= 8)
            .and_then(|id| decisions.combat_target(mob, id));
        let resident = hurt.or_else(|| {
            mob.brain
                .prey
                .filter(|id| (FIRST_ID..END_ID).contains(id))
                .and_then(|id| decisions.combat_target(mob, id))
        });
        if let Some(t) = resident {
            return mob.blaze_attack(&self.registry, block, &[t], &filter);
        }
        let eligible;
        let players = if !players.is_empty()
            && self
                .clock
                .teams()
                .by_member(&crate::play::operators::format_uuid(mob.uuid))
                .is_some()
        {
            eligible = players
                .iter()
                .copied()
                .filter(|t| !decisions.allied(mob, t.id))
                .collect::<Vec<_>>();
            &eligible[..]
        } else {
            players
        };
        mob.blaze_attack(&self.registry, block, players, &filter)
    }
}

#[test]
fn blaze_hurt_alert_reaches_visible_idle_blazes_and_keeps_mob_prey() -> io::Result<()> {
    alerts::with_owner(|sim, live, chunks, key| {
        let skeleton = sim.spawn(Kind::Skeleton, [42., 64., 40.], false)?;
        let mut blaze = sim.spawn(Kind::Blaze, [40., 64., 40.], false)?;
        let prior = blaze.clone();
        blaze.attacker = Some(skeleton.id);
        blaze.hurt_ticks = 9;
        let terrain = HashMap::from([(key, chunks[&key].chunk.read().unwrap().clone())]);
        let groups = [(key, Arc::new(vec![skeleton.clone()]))];
        let decisions = targeting::Decisions::new(sim, live, &terrain, &[], &groups);
        let air = sim.registry.default_block_state("minecraft:air");
        let stone = sim.registry.default_block_state("minecraft:stone");
        let block = |x, _, _| if x == 38 { stone } else { air };
        sim.blaze_attack(&mut blaze, &block, &[], &decisions);
        assert!(blaze.brain.retaliating);
        let mut batch = alerts::Batch::default();
        batch.observe(&prior, &blaze);
        let mut next = HashMap::<_, Vec<Mob>>::new();
        for x in [44., 36., 45., 72., 94.] {
            let mut ally = sim.spawn(Kind::Blaze, [x, 64., 40.], false)?;
            if x == 45. {
                ally.brain.prey = Some(7);
            }
            next.entry(ally.pose.chunk()).or_default().push(ally);
        }
        batch.publish(sim, &mut next, &decisions, &block);
        assert_eq!(next[&key][1].brain.prey, None);
        assert_eq!(next[&key][2].brain.prey, Some(7));
        assert_eq!(next[&ChunkPos::new(4, 2)][0].brain.prey, Some(skeleton.id));
        assert_eq!(next[&ChunkPos::new(5, 2)][0].brain.prey, None);
        let ally = &mut next.get_mut(&key).unwrap()[0];
        sim.blaze_attack(ally, &block, &[], &decisions);
        assert_eq!(ally.brain.prey, Some(skeleton.id));
        assert!(ally.brain.blaze_charged);
        Ok(())
    })
}

#[test]
fn blaze_player_alert_rejects_creative_spectator_and_scoreboard_teammates() -> io::Result<()> {
    use crate::play::time::teams::TeamAction;
    alerts::owner_test(true, |sim, live, chunks, key| {
        let players = sim.players.mob_targets();
        assert_eq!(players.len(), 2);
        let survival = players.iter().find(|p| p.vulnerable).unwrap();
        let creative = players.iter().find(|p| !p.vulnerable).unwrap();
        let terrain = HashMap::from([(key, chunks[&key].chunk.read().unwrap().clone())]);
        let decisions = targeting::Decisions::new(sim, live, &terrain, &players, &[]);
        assert!(decisions.resolve(creative.id).is_none());
        let mut source = sim.spawn(Kind::Blaze, [40., 64., 40.], false)?;
        let prior = source.clone();
        let friend = sim.spawn(Kind::Blaze, [39., 64., 40.], false)?;
        let other = sim.spawn(Kind::Blaze, [41., 64., 40.], false)?;
        for action in [
            TeamAction::Add("red".into(), None),
            TeamAction::Join("red".into(), "Viewer0".into()),
            TeamAction::Join(
                "red".into(),
                crate::play::operators::format_uuid(friend.uuid),
            ),
        ] {
            sim.clock.change_team(&sim.clock.teams(), action)?.unwrap();
        }
        source.attacker = Some(survival.id);
        source.hurt_ticks = 9;
        let block = |_, _, _| sim.registry.default_block_state("minecraft:air");
        sim.blaze_attack(&mut source, &block, &players, &decisions);
        let mut batch = alerts::Batch::default();
        batch.observe(&prior, &source);
        let mut next = HashMap::from([(key, vec![friend, other])]);
        batch.publish(sim, &mut next, &decisions, &block);
        assert_eq!(next[&key][0].brain.prey, None);
        assert_eq!(next[&key][1].brain.prey, Some(survival.id));
        Ok(())
    })
}
