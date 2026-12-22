//! Retain only the small set of possible Enderman/Endermite opponents.
//! Their melee actions use the ordinary pathing, reach and damage timers,
//! but are settled on the owner before publishing the new chunk groups.
use super::*;
use crate::registry::CollisionBox;

#[derive(Clone, Copy)]
struct Opponent {
    target: Target,
    uuid: [u8; 16],
}

impl Opponent {
    fn of(mob: &Mob) -> Self {
        Self {
            uuid: mob.uuid,
            target: Target {
                id: mob.id,
                pos: mob.pose.pos,
                eye: mob.eyes()[1],
                body: mob.body(mob.pose.pos),
                vulnerable: true,
                lures: 0,
                tempt_range: 0.,
            },
        }
    }
}

pub(in crate::play::world::mobs) struct Hunt<'a> {
    pub(super) players: &'a [Target],
    mites: Vec<Opponent>,
    hunters: Vec<Opponent>,
}

impl<'a> Hunt<'a> {
    pub(in crate::play::world::mobs) fn new(
        groups: &[(ChunkPos, Arc<Vec<Mob>>)],
        players: &'a [Target],
    ) -> Self {
        let living = || {
            groups
                .iter()
                .flat_map(|(_, members)| members.iter())
                .filter(|mob| mob.health > 0.)
        };
        let mites: Vec<_> = living()
            .filter(|m| m.kind == Kind::Endermite)
            .map(Opponent::of)
            .collect();
        let hunters = if mites.is_empty() {
            Vec::new()
        } else {
            living()
                .filter(|m| m.kind == Kind::Enderman)
                .map(Opponent::of)
                .collect()
        };
        Self {
            players,
            mites,
            hunters,
        }
    }

    pub(super) fn mite(&self, id: Option<i32>) -> Option<(Target, [u8; 16])> {
        self.mites
            .iter()
            .find(|e| Some(e.target.id) == id)
            .map(|e| (e.target, e.uuid))
    }

    pub(super) fn select(&self, look: &Look<'_>, mob: &mut Mob) -> Option<(Target, [u8; 16])> {
        let visible = |mob: &Mob, p: Target| {
            crate::targeting::clear_path(
                &look.sim.registry,
                mob.eyes(),
                [p.pos[0], p.eye, p.pos[2]],
                |[x, y, z]| (look.block)(x, y, z),
            ) == Some(true)
        };
        let attacker = mob.uuid;
        let allied = |uuid| {
            let teams = look.sim.clock.teams();
            let name = crate::play::operators::format_uuid(attacker);
            teams.by_member(&name).is_some_and(|team| {
                teams
                    .by_member(&crate::play::operators::format_uuid(uuid))
                    .is_some_and(|other| std::ptr::eq(team, other))
            })
        };
        if let Some((p, uuid)) = self.mite(mob.brain.prey)
            && look.reachable(mob, p)
            && !allied(uuid)
        {
            mob.brain.unseen_ticks = if visible(mob, p) {
                0
            } else {
                mob.brain.unseen_ticks + 1
            };
            if mob.brain.unseen_ticks <= 30 {
                return Some((p, uuid));
            }
        }
        if mob.brain.prey.is_some() {
            clear_target(mob);
        }
        // NearestAttackableTargetGoal(Endermite.class,true,false) draws
        // reducedTickDelay(10) even when there is no Endermite in range.
        let mut rng = mob.brain.rng();
        let search = rng.next_bounded(5) == 0;
        mob.brain.random = rng.state().seed;
        if !search {
            return None;
        }
        let entry = self
            .mites
            .iter()
            .filter(|e| look.reachable(mob, e.target) && !allied(e.uuid) && visible(mob, e.target))
            .min_by(|a, b| {
                distance_sq(mob.eyes(), a.target.pos)
                    .total_cmp(&distance_sq(mob.eyes(), b.target.pos))
            })?;
        mob.brain.prey = Some(entry.target.id);
        mob.brain.enderman.target_change_time = mob.ticks;
        mob.brain.unseen_ticks = 0;
        Some((entry.target, entry.uuid))
    }

    pub(in crate::play::world::mobs) fn retaliation(&self, mob: &Mob) -> Option<Target> {
        let id = if mob.hurt_ticks >= 8 {
            mob.attacker
        } else {
            mob.brain.prey
        }?;
        self.hunters
            .iter()
            .find(|e| e.target.id == id)
            .map(|e| e.target)
    }

    pub(in crate::play::world::mobs) fn resolve(
        &self,
        chunks: &Chunks,
        sim: &Simulation,
        next: &mut HashMap<ChunkPos, Vec<Mob>>,
        strikes: &mut Vec<Strike>,
        deaths: &mut Vec<Mob>,
        silverfish: &mut Vec<Mob>,
    ) -> io::Result<()> {
        if self.mites.is_empty() || strikes.is_empty() {
            return Ok(());
        }
        let mut melee = Vec::new();
        strikes.retain(|strike| {
            let pair = match strike.kind {
                Kind::Enderman => &self.mites,
                Kind::Endermite => &self.hunters,
                _ => return true,
            };
            if let Some(enemy) = pair.iter().find(|e| e.target.id == strike.target) {
                melee.push((*strike, enemy.uuid));
                false
            } else {
                true
            }
        });
        for (hit, uuid) in melee {
            let Some(victim) = next
                .values_mut()
                .flatten()
                .find(|mob| mob.id == hit.target && mob.uuid == uuid && mob.health > 0.)
            else {
                continue;
            };
            let [x, _, z] = victim.pose.pos;
            let push = sweep::push(victim, [x - hit.pose.pos[0], z - hit.pose.pos[2]]);
            let prior = victim.damage_sequence;
            if !victim.hurt_by_mob(&sim.registry, hit.damage, push, hit.source) {
                continue;
            }
            sim.hurt_effects(chunks, victim, prior, silverfish)?;
            if victim.health <= 0. {
                deaths.push(victim.clone());
                for entry in next
                    .values_mut()
                    .flatten()
                    .filter(|m| m.kind == Kind::Enderman && m.brain.enderman.angry_at == Some(uuid))
                {
                    forget(entry);
                }
            }
        }
        Ok(())
    }
}

fn forget(mob: &mut Mob) {
    clear_target(mob);
    mob.brain.enderman.angry_at = None;
    mob.brain.enderman.anger_end = -1;
}

impl World {
    /// ServerPlayer.tellNeutralMobsThatIDied uses the unit cell inflated
    /// by 32 horizontally and 10 vertically, including across chunk seams.
    pub(in crate::play) fn forgive_neutral_mobs(
        &self,
        center: ChunkPos,
        pos: [f64; 3],
        player: [u8; 16],
    ) -> io::Result<()> {
        let simulation = self.mobs.clone();
        let [x, y, z] = pos.map(f64::floor);
        let area = CollisionBox {
            min: [x - 32., y - 10., z - 32.],
            max: [x + 33., y + 11., z + 33.],
        };
        self.call(center, move |chunks| {
            let Some(sim) = simulation.get() else { return };
            let mut state = sim.state.lock().unwrap();
            let affected = |mob: &Mob| {
                ((mob.kind == Kind::Enderman && mob.brain.enderman.angry_at == Some(player))
                    || (mob.kind == Kind::ZombifiedPiglin
                        && mob.brain.piglin.angry_at == Some(player))
                    || (mob.kind == Kind::Wolf && mob.wolf.angry_at == Some(player))
                    || (mob.kind == Kind::IronGolem && mob.golem.angry_at == Some(player))
                    || (mob.kind == Kind::Bee && mob.bee.angry_at == Some(player)))
                    && area.intersects_entity(&mob.body(mob.pose.pos))
            };
            for key in chunks.keys() {
                if let Some(group) = state.by_chunk.get_mut(key)
                    && group.iter().any(affected)
                {
                    for mob in Arc::make_mut(group).iter_mut().filter(|m| affected(m)) {
                        if mob.kind == Kind::Bee {
                            mob.calm_bee();
                        } else if mob.kind == Kind::ZombifiedPiglin {
                            piglin::forget(mob);
                        } else if matches!(mob.kind, Kind::Wolf | Kind::IronGolem) {
                            wolf::calm(mob);
                        } else {
                            forget(mob);
                        }
                    }
                }
            }
        })
    }
}

#[test]
fn death_forgives_only_matching_nearby_zombified_piglins() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(root.path(), TickRate::default())?;
    let roster = Roster::default();
    world.registry = Some(registry.clone());
    world.install_ground(
        root.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(root.path(), &registry, &world, None)?);
    world.install_mobs(
        root.path(),
        registry,
        roster.entities(),
        &PlaySettings::default(),
        false,
    )?;
    let key = ChunkPos::new(2, 2);
    let (_view, _) = world.watch(key)?;
    world
        .live
        .control(key)
        .unwrap()
        .post(crate::tick::Action::Pause)
        .unwrap();
    let sim = world.mobs.get().unwrap();
    let mut ids = Vec::new();
    for (y, uuid) in [(64., [1; 16]), (64., [2; 16]), (76., [1; 16])] {
        let mut mob = sim.spawn(Kind::ZombifiedPiglin, [40., y, 40.], false)?;
        mob.brain.piglin.angry_at = Some(uuid);
        mob.brain.piglin.anger_end = 500;
        mob.brain.prey = Some(25);
        ids.push(mob.id);
        sim.state.lock().unwrap().insert(mob);
    }
    world.forgive_neutral_mobs(key, [40., 64., 40.], [1; 16])?;
    let groups = sim.mob_snapshot(key);
    for (i, id) in ids.into_iter().enumerate() {
        let mob = groups
            .iter()
            .flat_map(|g| g.iter())
            .find(|m| m.id == id)
            .unwrap();
        assert_eq!(mob.brain.piglin.angry_at.is_none(), i == 0);
        assert_eq!(mob.brain.prey.is_none(), i == 0);
        assert_eq!(mob.brain.piglin.anger_end == -1, i == 0);
    }
    executor.shutdown().unwrap();
    Ok(())
}
