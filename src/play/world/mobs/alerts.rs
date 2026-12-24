//! HurtByTargetGoal.setAlertOthers, using only this owner’s active groups.
use super::*;
use crate::registry::CollisionBox;

#[derive(Default)]
pub(super) struct Batch(Vec<Alert>, Vec<(i32, CollisionBox)>);

struct Alert {
    kind: Kind,
    id: i32,
    pose: EntityPose,
    attacker: i32,
    owner: Option<[u8; 16]>,
    range: f64,
}

fn raider(kind: Kind) -> bool {
    kind.raider() || kind == Kind::Vex
}

fn responds(source: Kind, other: Kind) -> bool {
    source == other
        // HurtByTargetGoal queries the victim's runtime class and subclasses.
        || source == Kind::Zombie && other.zombie() && other != Kind::ZombifiedPiglin
        || raider(source) && raider(other)
        || matches!(source, Kind::Piglin | Kind::PiglinBrute)
            && matches!(other, Kind::Piglin | Kind::PiglinBrute)
}

// HurtByTargetGoal inflates the unit cube extending from the source position.
fn alert_area([x, y, z]: [f64; 3], range: f64) -> CollisionBox {
    CollisionBox {
        min: [x - range, y - 10., z - range],
        max: [x + 1. + range, y + 11., z + 1. + range],
    }
}

impl Batch {
    pub(super) fn observe(&mut self, prior: &Mob, mob: &Mob) {
        if mob.kind == Kind::ZombifiedPiglin && mob.brain.piglin.alert && mob.brain.prey.is_none() {
            self.1.push((mob.id, alert_area(mob.pose.pos, mob.follow_range())));
            return;
        }
        let attacker = match mob.kind {
            Kind::PolarBear if mob.baby() && mob.hurt_ticks == 9 => mob.attacker,
            Kind::Piglin | Kind::PiglinBrute | Kind::Hoglin if mob.hurt_ticks == 9 => mob.attacker,
            Kind::ZombifiedPiglin if mob.brain.piglin.alert => mob.brain.prey,
            Kind::Dolphin
                if mob.hurt_ticks == 9
                    && mob.brain.retaliating
                    && (!prior.brain.retaliating
                        || prior.brain.prey != mob.brain.prey
                        || mob.attacker == mob.brain.prey) =>
            {
                mob.brain.prey
            }
            kind if (kind.zombie() && kind != Kind::ZombifiedPiglin
                || raider(kind)
                || matches!(
                    kind,
                    Kind::Blaze | Kind::Silverfish | Kind::Endermite | Kind::Bee | Kind::Wolf
                ))
                && mob.brain.retaliating
                && (!prior.brain.retaliating
                    || prior.brain.prey != mob.brain.prey
                    || (kind == Kind::Blaze || kind.zombie() || raider(kind))
                        && mob.hurt_ticks == 9
                        && mob.attacker == mob.brain.prey) =>
            {
                mob.brain.prey
            }
            _ => None,
        };
        if let Some(attacker) = attacker {
            self.0.push(Alert {
                kind: mob.kind,
                id: mob.id,
                pose: mob.pose,
                attacker,
                owner: mob.wolf.owner,
                range: if mob.kind.zombie()
                    || raider(mob.kind)
                    || matches!(mob.kind, Kind::Blaze | Kind::Dolphin | Kind::PolarBear)
                {
                    mob.follow_range()
                } else {
                    16.
                },
            });
        }
    }

    pub(super) fn publish(
        self,
        sim: &Simulation,
        next: &mut HashMap<ChunkPos, Vec<Mob>>,
        decisions: &super::targeting::Decisions<'_>,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
    ) {
        for Alert {
            kind,
            id,
            pose,
            attacker,
            owner,
            range: r,
        } in self.0
        {
            let Some(candidate) = decisions.resolve(attacker) else {
                continue;
            };
            let bee_target = if kind == Kind::Bee {
                let Some(uuid) = sim
                    .players
                    .shot_owners()
                    .into_iter()
                    .find_map(|(uuid, id)| (id == attacker).then_some(uuid))
                else {
                    continue;
                };
                Some((uuid, sim.clock.game_time()))
            } else {
                None
            };
            let area = alert_area(pose.pos, r);
            let center = pose.chunk();
            // Include bodies straddling a column edge at the positive end of the box.
            let distance = ((r + 2.) / 16.0).ceil() as i32;
            for key in (-distance..=distance).flat_map(|z| {
                (-distance..=distance).map(move |x| ChunkPos::new(center.x + x, center.z + z))
            }) {
                let Some(group) = next.get_mut(&key) else {
                    continue;
                };
                for ally in group {
                    if ally.id == id
                        || ally.id == attacker
                        || !responds(kind, ally.kind)
                        || ally.no_ai
                        || ally.brain.unaware
                        || (ally.baby() && (ally.kind.nether() || kind == Kind::PolarBear))
                        || ally.health <= 0.
                        || ally.brain.prey.is_some()
                        || (kind == Kind::Wolf && ally.wolf.owner != owner)
                        || !area.intersects_entity(&ally.body(ally.pose.pos))
                    {
                        continue;
                    }
                    let eligible = |target: crate::mobs::Target| {
                        if kind == Kind::Dolphin {
                            return fish::dolphin::can_retaliate(ally, target.id, decisions);
                        }
                        if kind != Kind::Blaze {
                            return !decisions.allied(ally, target.id)
                                && !(raider(kind)
                                    && decisions
                                        .entity(target.id)
                                        .is_some_and(|m| raider(m.kind)));
                        }
                        decisions.combat_target(ally, target.id).is_some()
                            && crate::targeting::clear_path(
                                &sim.registry,
                                ally.eyes(),
                                [target.pos[0], target.eye, target.pos[2]],
                                |[x, y, z]| block(x, y, z),
                            ) == Some(true)
                    };
                    if !eligible(candidate) {
                        continue;
                    }
                    let Some(Some(selected)) = decisions.decide(
                        ally,
                        None,
                        Some(candidate),
                        crate::mobs::TargetReason::TargetAttackedNearbyEntity,
                    ) else {
                        continue;
                    };
                    let redirected = selected.id != attacker;
                    let attacker = selected.id;
                    if redirected && !eligible(selected) {
                        continue;
                    }
                    // Alerting sets a target, not hurt memory. The recipient
                    // must not alert another group or restart its wake timer.
                    if kind == Kind::ZombifiedPiglin {
                        super::piglin::target(ally, attacker);
                    } else if ally.kind.nether() {
                        let Some(uuid) = sim.players.shot_player(attacker, decisions.live) else {
                            continue;
                        };
                        let nether = ally.nether.as_mut().unwrap();
                        if nether.pacified > 0 {
                            continue;
                        }
                        nether.anger = if ally.kind == Kind::Hoglin { 200 } else { 600 };
                        nether.angry_at = Some(uuid);
                        ally.brain.prey = Some(attacker);
                    } else if let Some((uuid, now)) = bee_target {
                        let uuid = if redirected {
                            let Some(uuid) = sim.players.shot_player(attacker, decisions.live)
                            else {
                                continue;
                            };
                            uuid
                        } else {
                            uuid
                        };
                        ally.anger_bee(attacker, uuid, now);
                    } else {
                        ally.brain.prey = Some(attacker);
                    }
                    ally.brain.retaliating = kind == Kind::PolarBear;
                    ally.brain.unseen_ticks = 0;
                }
            }
        }
        // ResetUniversalAngerTargetGoal also resets allies already chasing someone.
        for (id, area) in self.1 {
            for ally in next.values_mut().flatten() {
                if ally.id != id
                    && ally.kind == Kind::ZombifiedPiglin
                    && ally.health > 0.
                    && area.intersects_entity(&ally.body(ally.pose.pos))
                {
                    sim.universal_anger(ally, decisions);
                }
            }
        }
    }
}

// These two selectors can now deliver melee contacts to a resident.
// Resolve after movement and before the remaining hits go to players.
pub(super) fn resolve_melee(
    sim: &Simulation,
    chunks: &Chunks,
    next: &mut HashMap<ChunkPos, Vec<Mob>>,
    strikes: &mut Vec<crate::mobs::Strike>,
    deaths: &mut Vec<Mob>,
    silverfish: &mut Vec<Mob>,
) -> io::Result<()> {
    sim.resident_spears(chunks, next, deaths, silverfish)?;
    for hit in strikes.extract_if(.., |hit| {
        matches!(hit.kind, Kind::Blaze | Kind::ZombifiedPiglin)
            && (FIRST_ID..END_ID).contains(&hit.target)
    }) {
        let nearby = || grid(hit.pose.chunk());
        if !nearby()
            .filter_map(|key| next.get(&key))
            .flatten()
            .any(|m| m.id == hit.source && m.uuid == hit.uuid && m.health > 0.)
        {
            continue;
        }
        for key in nearby() {
            let Some(victim) = next.get_mut(&key).and_then(|group| {
                group
                    .iter_mut()
                    .find(|m| m.id == hit.target && m.health > 0. && !m.invulnerable)
            }) else {
                continue;
            };
            if !hit.in_reach(&victim.body(victim.pose.pos)) {
                break;
            }
            let [x, _, z] = victim.pose.pos;
            let push = sweep::push(victim, [x - hit.pose.pos[0], z - hit.pose.pos[2]]);
            let prior = victim.damage_sequence;
            if victim.hurt_by_mob(&sim.registry, hit.damage, push, hit.source) {
                sim.hurt_effects(chunks, victim, prior, silverfish)?;
                if victim.health <= 0. {
                    deaths.push(victim.clone());
                }
            }
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn with_owner(
    test: impl FnOnce(&Simulation, &TickWorld, &Chunks, ChunkPos) -> io::Result<()> + Send + 'static,
) -> io::Result<()> {
    owner_test(false, test)
}

#[cfg(test)]
pub(super) fn owner_test(
    players: bool,
    test: impl FnOnce(&Simulation, &TickWorld, &Chunks, ChunkPos) -> io::Result<()> + Send + 'static,
) -> io::Result<()> {
    ground_test(players, move |sim, live, chunks, key, _| {
        test(sim, live, chunks, key)
    })
}

#[cfg(test)]
pub(super) fn ground_test(
    players: bool,
    test: impl FnOnce(&Simulation, &TickWorld, &Chunks, ChunkPos, &ground::Ground) -> io::Result<()>
    + Send
    + 'static,
) -> io::Result<()> {
    ground_test_with_anger(players, false, test)
}

#[cfg(test)]
pub(super) fn ground_test_with_anger(
    players: bool,
    universal: bool,
    test: impl FnOnce(&Simulation, &TickWorld, &Chunks, ChunkPos, &ground::Ground) -> io::Result<()>
    + Send
    + 'static,
) -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(root.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        root.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(root.path(), &registry, &world, None)?);
    if universal {
        use crate::gamerules::{Rule, Value};
        world.time.as_ref().unwrap().edit_rules(
            &world,
            -1,
            vec![(Rule::UniversalAnger, Value::Bool(true))],
            false,
        )?;
    }
    let roster = Roster::default();
    world.install_mobs(
        root.path(),
        registry,
        roster.entities(),
        &PlaySettings::default(),
        false,
    )?;
    let key = ChunkPos::new(2, 2);
    let (_watch, _) = world.watch(key)?;
    let mut slots = Vec::new();
    if players {
        use crate::properties::GameMode;
        let second = if universal { GameMode::Survival } else { GameMode::Creative };
        for (index, mode) in [GameMode::Survival, second, GameMode::Spectator]
            .into_iter()
            .enumerate()
        {
            let slot = roster
                .reserve(
                    &world,
                    &crate::play::Profile {
                        name: format!("Viewer{index}"),
                        id: [index as u8 + 1; 16],
                        properties: Vec::new(),
                    },
                )?
                .unwrap();
            slot.move_to(key)?;
            slot.stage(
                crate::play::roster::Pose {
                    pos: [42., 64., 40.],
                    ..Default::default()
                },
                Default::default(),
                mode,
                Default::default(),
            );
            slot.set_mob_active(true);
            slots.push(slot);
        }
        for _ in 0..60 {
            if roster.entities().mob_targets().len() == 2 {
                break;
            }
            world.call(key, |_| ())?;
        }
    }
    let live = world.live.clone();
    let mobs = world.mobs.clone();
    let ground = world.ground.clone();
    let result = world.call(key, move |chunks| {
        let _scope = live
            .tick_columns(
                live.owner(key).unwrap(),
                chunks.visible.iter().map(|(&key, _)| (key, ())),
                |_, (), _, _| {},
            )
            .unwrap();
        test(
            mobs.get().unwrap(),
            &live,
            chunks,
            key,
            ground.get().unwrap(),
        )
    })?;
    drop(slots);
    executor.shutdown().unwrap();
    result
}

#[test]
fn raiders_alert_other_classes_without_chaining_or_targeting_allies() -> io::Result<()> {
    with_owner(|sim, live, chunks, key| {
        let kinds = [
            Kind::Evoker,
            Kind::Vindicator,
            Kind::Pillager,
            Kind::Ravager,
            Kind::Illusioner,
            Kind::Vex,
        ];
        let attacker = sim.spawn(Kind::Skeleton, [40., 64., 40.], false)?;
        let groups = [(key, Arc::new(vec![attacker.clone()]))];
        let terrain = HashMap::from([(key, chunks[&key].chunk.read().unwrap().clone())]);
        let decisions = targeting::Decisions::new(sim, live, &terrain, &[], &groups);
        let air = sim.registry.default_block_state("minecraft:air");
        let block = |_, _, _| air;
        let goals = illagers::Goals::new(sim, live, &groups, &[], &block);
        for kind in kinds {
            let mut victim = sim.spawn(kind, [39., 64., 40.], false)?;
            let prior = victim.clone();
            victim.attacker = Some(attacker.id);
            victim.hurt_ticks = 9;
            assert_eq!(
                goals.enemy(&mut victim, &decisions).map(|t| t.id),
                Some(attacker.id)
            );
            let mut alerts = Batch::default();
            alerts.observe(&prior, &victim);
            let allies = kinds
                .into_iter()
                .map(|k| sim.spawn(k, [41., 64., 40.], false))
                .collect::<io::Result<Vec<_>>>()?;
            let mut next = HashMap::from([(key, allies)]);
            alerts.publish(sim, &mut next, &decisions, &block);
            for other in &next[&key] {
                assert_eq!(
                    other.brain.prey,
                    Some(attacker.id),
                    "{kind:?} -> {:?}",
                    other.kind
                );
                assert!(!other.brain.retaliating);
                assert_eq!(other.attacker, None);
            }
            let friends = [(key, Arc::new(next.remove(&key).unwrap()))];
            let local = targeting::Decisions::new(sim, live, &terrain, &[], &friends);
            let mut victim = prior;
            victim.hurt_ticks = 9;
            victim.attacker = Some(friends[0].1[0].id);
            let goals = illagers::Goals::new(sim, live, &friends, &[], &block);
            assert!(goals.enemy(&mut victim, &local).is_none());
        }
        Ok(())
    })
}

#[test]
fn zombie_revenge_alerts_idle_family_only_without_chaining() -> io::Result<()> {
    with_owner(|sim, live, chunks, key| {
        let attacker = sim.spawn(Kind::Skeleton, [40., 64., 40.], false)?;
        let groups = [(key, Arc::new(vec![attacker.clone()]))];
        let terrain = HashMap::from([(key, chunks[&key].chunk.read().unwrap().clone())]);
        let decisions = targeting::Decisions::new(sim, live, &terrain, &[], &groups);
        let mut zombie = sim.spawn(Kind::Zombie, [39., 64., 40.], false)?;
        let prior = zombie.clone();
        zombie.brain.retaliating = true;
        zombie.brain.prey = Some(attacker.id);
        let mut alerts = Batch::default();
        alerts.observe(&prior, &zombie);
        let mut allies = [
            Kind::Zombie,
            Kind::Husk,
            Kind::ZombieVillager,
            Kind::Drowned,
            Kind::ZombifiedPiglin,
            Kind::Zombie,
            Kind::Zombie,
        ]
        .map(|k| sim.spawn(k, [42., 64., 40.], false).unwrap());
        allies[5].brain.prey = Some(18);
        allies[6].pose.pos[1] += 15.;
        let mut next = HashMap::from([(key, allies.to_vec())]);
        alerts.publish(sim, &mut next, &decisions, &|_, _, _| None);
        for (i, ally) in next[&key].iter().enumerate() {
            assert_eq!(
                ally.brain.prey,
                match i {
                    0..=3 => Some(attacker.id),
                    5 => Some(18),
                    _ => None,
                }
            );
            let mut relay = Batch::default();
            relay.observe(&allies[i], ally);
            assert!(relay.0.is_empty());
        }
        Ok(())
    })
}

#[test]
fn lane_b_injured_cub_alerts_adults_in_the_inflated_box() -> io::Result<()> {
    let mut cub = Mob::new(1, Kind::PolarBear, Default::default(), false)?;
    cub.age = -100;
    cub.hurt_ticks = 9;
    cub.attacker = Some(3);
    let mut batch = Batch::default();
    batch.observe(&cub, &cub);
    let [alert] = batch.0.as_slice() else {
        panic!("expected an alert from the injured cub");
    };
    assert_eq!(alert.attacker, 3);
    let adult = Mob::new(2, Kind::PolarBear, Default::default(), false)?;
    let area = alert_area(alert.pose.pos, alert.range);
    let [x, y, z] = alert.pose.pos;
    assert!(!area.intersects_entity(&adult.body([x, y + 12., z])));
    assert!(area.intersects_entity(&adult.body([x + 19., y, z + 19.])));
    assert!(!area.intersects_entity(&adult.body([x + 23., y, z])));
    Ok(())
}
