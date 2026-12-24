//! Target goals share the owner snapshot with the follow goal. Resolve
//! strikes after movement so a victim cannot be overwritten by its own tick.
use super::*;
use crate::mobs::Strike;
mod infection;
use crate::play::operators::format_uuid;

fn apply_melee_effects(
    victim: &mut Mob,
    hit: &Strike,
    difficulty: crate::properties::Difficulty,
    effective: f32,
    fire: Option<i32>,
) -> io::Result<()> {
    if victim.health > 0. {
        if let Some(fire) = fire {
            victim.ignite(fire);
        }
        if let Some((effect, details)) = hit.melee_effect(difficulty, effective)
            && super::super::splash::can_affect(victim.kind, effect.name())
        {
            victim.effects.give_with_override(effect, details, None)?;
        }
    }
    Ok(())
}

fn stop(mob: &mut Mob) {
    if mob.brain.prey.take().is_some() {
        mob.brain.path.clear();
        mob.brain.target = None;
        mob.brain.pursuing = false;
        mob.brain.retaliating = false;
        mob.brain.unseen_ticks = 0;
    }
}

pub(in crate::play::world::mobs) fn calm(mob: &mut Mob) {
    stop(mob);
    if mob.kind == Kind::IronGolem {
        mob.golem.anger_end = -1;
        mob.golem.angry_at = None;
        return;
    }
    mob.wolf.anger_end = -1;
    mob.wolf.angry_at = None;
}

pub(super) fn candidate(mob: &Mob) -> Target {
    Target {
        id: mob.id,
        pos: mob.pose.pos,
        eye: mob.eyes()[1],
        body: mob.body(mob.pose.pos),
        vulnerable: true,
        lures: 0,
        tempt_range: 0.,
    }
}

fn wolf_prey(other: &Mob, animals: bool, turtles: bool, skeletons: bool) -> Option<u8> {
    match other.kind {
        Kind::Sheep | Kind::Rabbit | Kind::Fox if animals => Some(5),
        Kind::Turtle if turtles && other.baby() && !other.fish.in_water => Some(6),
        kind if skeletons && kind.skeleton_family() => Some(7),
        _ => None,
    }
}

fn protected_target(mob: &Mob, other: &Mob) -> bool {
    let wolf = mob.kind == Kind::Wolf && mob.wolf.owner.is_some();
    other.kind == Kind::Creeper
        || wolf && other.kind == Kind::Ghast
        || other.horse.tamed && (other.kind.equine() || wolf && other.kind.horse_family())
        || wolf && other.kind.nautilus() && (other.horse.tamed || other.horse.owner.is_some())
        || other.wolf.owner.is_some()
            && (other.kind != Kind::Wolf || other.wolf.owner == mob.wolf.owner)
}

fn owner_assist(
    combat: [Option<crate::play::roster::CombatMemory>; 2],
    seen: [Option<(i32, i64)>; 2],
    owner: i32,
    target: (i32, [u8; 16]),
) -> Option<(u8, i64)> {
    combat
        .into_iter()
        .zip(seen)
        .enumerate()
        .find_map(|(rank, (hit, seen))| {
            let hit = hit?;
            ((hit.id, hit.uuid) == target && seen != Some((owner, hit.tick)))
                .then_some((rank as u8, hit.tick))
        })
}

impl Pack<'_> {
    pub(in crate::play::world::mobs) fn opponent(
        &self,
        mob: &mut Mob,
        owner: Option<Target>,
    ) -> Option<Target> {
        let now = self.sim.clock.game_time();
        let golem = mob.kind == Kind::IronGolem;
        let bear = mob.kind == Kind::PolarBear;
        let ocelot = mob.kind == Kind::Ocelot;
        let range_sq = if bear { 400. } else { 256. };
        let (end, mut angry_at) = if golem {
            (mob.golem.anger_end, mob.golem.angry_at)
        } else {
            (mob.wolf.anger_end, mob.wolf.angry_at)
        };
        if end >= 0
            && (end <= now
                || angry_at.is_some_and(|id| self.sim.players.enderman_peaceful_player(id)))
        {
            calm(mob);
            angry_at = None;
        }
        if mob.kind == Kind::Wolf && mob.brain.avoiding {
            // Keep the escape route while dropping the combat target.
            mob.brain.prey = None;
            mob.brain.retaliating = false;
            mob.brain.unseen_ticks = 0;
            return None;
        }
        if mob.brain.panic > 0
            || mob.wolf.sitting
            || bear && mob.baby()
            || ocelot
                && (mob.cat.threat.is_some() || mob.cat.fleeing || mob.brain.tempted.is_some())
        {
            stop(mob);
            return None;
        }
        let select = mob.ticks <= 1 || mob.ticks.wrapping_add(mob.id) & 1 == 0;
        if !select && mob.brain.prey.is_none() {
            return None;
        }
        let tamed = mob.wolf.owner.is_some();
        let (hurt_by, attacked) = if mob.kind == Kind::Wolf && tamed {
            owner.map_or((None, None), |p| self.sim.players.wolf_owner_combat(p.id, now))
        } else {
            (None, None)
        };
        let guard = if mob.kind == Kind::Wolf && tamed {
            hurt_by.map(|hit| (hit.id, hit.uuid))
        } else {
            owner.and_then(|p| self.sim.players.owner_threat(p.id, now))
        };
        let cub_threat = (bear && mob.brain.retaliating && mob.brain.prey != mob.attacker)
            .then_some(mob.brain.prey)
            .flatten();
        let retaliate = (!ocelot && !(bear && mob.baby()) && mob.hurt_ticks >= 8)
            .then_some(mob.attacker)
            .flatten()
            .or(cub_threat);
        let mut rng = mob.brain.rng();
        let search_player = select && angry_at.is_some() && rng.next_bounded(5) == 0;
        let search_prey = mob.kind == Kind::Wolf && !tamed && select && rng.next_bounded(5) == 0;
        let search_baby_turtle =
            mob.kind == Kind::Wolf && !tamed && select && rng.next_bounded(5) == 0;
        let search_skeleton = mob.kind == Kind::Wolf && select && rng.next_bounded(5) == 0;
        let guard_cubs = bear && select && rng.next_bounded(10) == 0;
        let search_fox = bear && select && rng.next_bounded(5) == 0;
        let search_chicken = ocelot && select && rng.next_bounded(5) == 0;
        let search_turtle = ocelot && select && rng.next_bounded(5) == 0;
        let mut cub_bounds = mob.body(mob.pose.pos);
        for (axis, by) in [8., 4., 8.].into_iter().enumerate() {
            cub_bounds.min[axis] -= by;
            cub_bounds.max[axis] += by;
        }
        let mut cub_nearby = false;
        let search_enemy = golem && select && rng.next_bounded(3) == 0;
        // DefendVillageTargetGoal searches the golem's expanded bounds,
        // consulting only visible villagers, never unowned POI data.
        let mut village = mob.body(mob.pose.pos);
        for (axis, by) in [10., 8., 10.].into_iter().enumerate() {
            village.min[axis] -= by;
            village.max[axis] += by;
        }
        let mut witnesses = Vec::new();
        let visible = |to| {
            crate::targeting::clear_path(&self.sim.registry, mob.eyes(), to, |[x, y, z]| {
                (self.block)(x, y, z)
            }) == Some(true)
        };
        let teams = self.sim.clock.teams();
        let owner_name = owner.and_then(|p| {
            mob.wolf.owner
                .and_then(|uuid| self.sim.players.shooter_name(p.id, uuid))
                .or_else(|| self.sim.players.mob_target_name(p.id))
        });
        let pvp = mob.kind == Kind::Wolf && tamed && self.sim.clock.rules().pvp;
        let team = owner_name
            .as_deref()
            .and_then(|name| teams.by_member(name))
            .or_else(|| teams.by_member(&format_uuid(mob.uuid)));
        let ally = |name: &str| {
            team.is_some_and(|mine| {
                teams
                    .by_member(name)
                    .is_some_and(|other| std::ptr::eq(mine, other))
            })
        };
        let mut best: Option<(u8, f64, Target, [u8; 16])> = None;
        let mut offer = |rank: u8, d: f64, target: Target, uuid: [u8; 16]| {
            if best.is_none_or(|(order, dist, _, _)| rank < order || rank == order && d < dist) {
                best = Some((rank, d, target, uuid));
            }
        };

        // OwnerHurtByTargetGoal, OwnerHurtTargetGoal, HurtByTargetGoal.
        // Wild wolves hunt animals; both tame and wild wolves hunt skeletons.
        let cell = mob.pose.chunk();
        let radius = if bear { 2 } else { 1 };
        // No mob in any group can qualify on an idle selector pass.
        let inspect = bear
            || (golem && select && !mob.golem.player_created)
            || owner.is_some()
            || retaliate.is_some()
            || mob.brain.prey.is_some()
            || search_enemy
            || search_prey
            || search_baby_turtle
            || search_chicken
            || search_turtle
            || search_skeleton;
        for key in (-radius..=radius)
            .filter(|_| inspect)
            .flat_map(|z| (-radius..=radius).map(move |x| ChunkPos::new(cell.x + x, cell.z + z)))
        {
            let Ok(index) = self.groups.binary_search_by_key(&key, |(k, _)| *k) else {
                continue;
            };
            if !self
                .live
                .chunk_state(key)
                .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
            {
                continue;
            }
            for other in self.groups[index].1.iter() {
                if other.id == mob.id
                    || other.health <= 0.
                    || other.invulnerable
                    || protected_target(mob, other)
                {
                    continue;
                }
                if bear && other.kind == Kind::PolarBear && other.baby() {
                    cub_nearby |=
                        guard_cubs && cub_bounds.intersects_entity(&other.body(other.pose.pos));
                    continue;
                }
                if golem
                    && select
                    && !mob.golem.player_created
                    && other.kind == Kind::Villager
                    && other.villager.gossip.is_some()
                    && village.intersects_entity(&other.body(other.pose.pos))
                    && visible(other.eyes())
                {
                    witnesses.push(&other.villager);
                }
                let rank = if guard == Some((other.id, other.uuid)) {
                    0
                } else if other.hurt_ticks >= 8
                    && owner.is_some_and(|p| Some(p.id) == other.attacker)
                {
                    1
                } else if retaliate == Some(other.id) {
                    2
                } else if mob.brain.prey == Some(other.id) {
                    3
                } else if search_enemy && (other.kind.hostile() || other.kind == Kind::Shulker)
                    || search_fox && other.kind == Kind::Fox && visible(other.eyes())
                    || search_chicken && other.kind == Kind::Chicken
                {
                    5
                } else if search_turtle
                    && other.kind == Kind::Turtle
                    && other.baby()
                    && !other.fish.in_water
                {
                    6
                } else if let Some(priority) =
                    wolf_prey(other, search_prey, search_baby_turtle, search_skeleton)
                {
                    priority
                } else {
                    continue;
                };
                let d = distance(mob.pose.pos, other.pose.pos);
                if (d <= range_sq || cub_threat == Some(other.id))
                    && (team.is_none() || !ally(&format_uuid(other.uuid)))
                {
                    offer(rank, d, candidate(other), other.uuid);
                }
            }
        }
        if !ocelot
            && self.sim.difficulty() != Difficulty::Peaceful
            && !(golem && mob.golem.player_created)
        {
            for &p in self.players {
                if !p.vulnerable || !self.local(p) || owner.is_some_and(|o| o.id == p.id) {
                    continue;
                }
                let d = distance(p.pos, mob.pose.pos);
                if d > range_sq && cub_threat != Some(p.id) {
                    continue;
                }
                let protects = cub_nearby && d <= 100. && visible([p.pos[0], p.eye, p.pos[2]]);
                let defends = !witnesses.is_empty() && village.intersects_entity(&p.body);
                let owner_related = [hurt_by, attacked]
                    .into_iter()
                    .flatten()
                    .any(|hit| hit.id == p.id)
                    || mob.wolf.assisted_player == Some(p.id);
                if !defends
                    && !protects
                    && retaliate != Some(p.id)
                    && mob.brain.prey != Some(p.id)
                    && !search_player
                    && !owner_related
                {
                    continue;
                }
                let Some(uuid) = self.sim.players.shot_player(p.id, self.live) else {
                    continue;
                };
                let Some(name) = self.sim.players.mob_target_name(p.id) else {
                    continue;
                };
                let can_assist = owner_related
                    && pvp
                    && owner.is_some_and(|o| {
                        self.sim.players.plugin_team_relation(o.id, &name)
                            .is_none_or(|(friendly, teammate)| friendly != Some(false) || !teammate)
                    });
                let assist = owner.filter(|_| can_assist).and_then(|o| {
                    owner_assist(
                        [hurt_by, attacked],
                        mob.wolf.owner_combat_seen,
                        o.id,
                        (p.id, uuid),
                    )
                });
                let rank = if let Some((rank, _)) = assist {
                    rank
                } else if defends
                    && witnesses.iter().any(|v| v.reputation(uuid) <= -100)
                    && visible([p.pos[0], p.eye, p.pos[2]])
                {
                    0
                } else if retaliate == Some(p.id) {
                    2
                } else if protects || mob.brain.prey == Some(p.id) {
                    if mob.wolf.assisted_player == Some(p.id) && !can_assist {
                        continue;
                    }
                    3
                } else if search_player && mob.wolf.assisted_player != Some(p.id) {
                    4
                } else {
                    continue;
                };
                if mob.wolf.owner == Some(uuid)
                    || rank == 4
                        && (angry_at != Some(uuid)
                            || crate::targeting::clear_path(
                                &self.sim.registry,
                                mob.eyes(),
                                [p.pos[0], p.eye, p.pos[2]],
                                |[x, y, z]| (self.block)(x, y, z),
                            ) != Some(true))
                {
                    continue;
                }
                if !ally(&name) {
                    offer(rank, d, p, uuid);
                }
            }
        }
        let Some((rank, _, target, uuid)) = best else {
            mob.brain.random = rng.state().seed;
            stop(mob);
            return None;
        };
        if let Some(o) = owner
            && rank < 2
            && !(FIRST_ID..END_ID).contains(&target.id)
            && let Some((_, tick)) = owner_assist(
                [hurt_by, attacked],
                mob.wolf.owner_combat_seen,
                o.id,
                (target.id, uuid),
            )
        {
            mob.wolf.owner_combat_seen[usize::from(rank)] = Some((o.id, tick));
            mob.wolf.assisted_player = Some(target.id);
        } else if rank != 3 || mob.wolf.assisted_player != Some(target.id) {
            mob.wolf.assisted_player = None;
        }
        if mob.brain.prey != Some(target.id) {
            stop(mob);
            mob.brain.prey = Some(target.id);
            use crate::mobs::TargetReason;
            mob.brain.acquisition_reason = match rank {
                0 if golem => Some(TargetReason::DefendVillage),
                0 => Some(TargetReason::TargetAttackedOwner),
                1 => Some(TargetReason::OwnerAttackedTarget),
                _ => None,
            };
        }
        mob.brain.retaliating = rank == 2;
        if ocelot {
            mob.brain.random = rng.state().seed;
            return Some(target);
        }
        let end = if bear && angry_at == Some(uuid) {
            if (FIRST_ID..END_ID).contains(&target.id) {
                end
            } else {
                end.saturating_add(1)
            }
        } else {
            now.saturating_add(i64::from(rng.next_int_inclusive(400, 780)))
        };
        if golem {
            mob.golem.angry_at = Some(uuid);
            mob.golem.anger_end = end;
        } else {
            mob.wolf.angry_at = Some(uuid);
            mob.wolf.anger_end = end;
        }
        mob.brain.random = rng.state().seed;
        Some(target)
    }

    pub(in crate::play::world::mobs) fn resolve(
        &self,
        next: &mut HashMap<ChunkPos, Vec<Mob>>,
        strikes: &mut Vec<Strike>,
        deaths: &mut Vec<Mob>,
        silverfish: &mut Vec<Mob>,
    ) -> io::Result<Vec<[i32; 3]>> {
        let mut melee = Vec::new();
        strikes.retain(|hit| {
            let local = matches!(
                hit.kind,
                Kind::Wolf
                    | Kind::Fox
                    | Kind::Panda
                    | Kind::Ocelot
                    | Kind::PolarBear
                    | Kind::Goat
                    | Kind::Piglin
                    | Kind::PiglinBrute
                    | Kind::Hoglin
                    | Kind::Zoglin
                    | Kind::Ravager
                    | Kind::Warden
                    | Kind::IronGolem
                    | Kind::Zombie
                    | Kind::ZombieVillager
                    | Kind::Drowned
                    | Kind::Husk
                    | Kind::Rabbit
                    | Kind::Slime(_)
                    | Kind::MagmaCube(_)
                    | Kind::Skeleton
                    | Kind::WitherSkeleton
                    | Kind::Bogged
                    | Kind::Parched
                    | Kind::Stray
                    | Kind::Spider
                    | Kind::CaveSpider
                    | Kind::Vex
                    | Kind::Pillager
                    | Kind::Vindicator
            ) && (FIRST_ID..END_ID).contains(&hit.target);
            if local {
                melee.push(*hit);
            }
            !local
        });
        if melee.is_empty() {
            return Ok(Vec::new());
        }
        let mut infected = HashSet::new();
        let mut released = Vec::new();
        let positions: HashMap<_, _> = next
            .iter()
            .flat_map(|(&key, group)| {
                group
                    .iter()
                    .enumerate()
                    .map(move |(index, other)| (other.id, (key, index)))
            })
            .collect();
        for hit in melee {
            let (Some(&(origin, i)), Some(&(to, j))) =
                (positions.get(&hit.source), positions.get(&hit.target))
            else {
                continue;
            };
            let attacker = &next[&origin][i];
            if attacker.health <= 0. || attacker.uuid != hit.uuid {
                continue;
            }
            let knockback = attacker
                .goat
                .as_ref()
                .map(|g| g.impulse)
                .or_else(|| attacker.attack_knockback());
            let outnumbered = hit.kind == Kind::Hoglin
                && !hit.baby_zombie
                && attacker
                    .nether
                    .as_ref()
                    .is_some_and(|nether| nether.piglins_outnumber_hoglins);
            let wolf_owner = attacker.wolf.owner.filter(|_| attacker.kind == Kind::Wolf);
            let owner = attacker.wolf.owner.filter(|uuid| {
                self.online
                    .get_or_init(|| self.sim.players.shot_owners())
                    .contains_key(uuid)
            });
            let victim = &mut next.get_mut(&to).unwrap()[j];
            if victim.health <= 0. || !hit.in_reach(&victim.body(victim.pose.pos)) {
                continue;
            }
            let [x, _, z] = victim.pose.pos;
            if victim.kind.guardian() && !victim.brain.guardian.moving {
                let source = &mut next.get_mut(&origin).unwrap()[i];
                let prior = source.damage_sequence;
                let push = sweep::push(source, [hit.pose.pos[0] - x, hit.pose.pos[2] - z]);
                if source.hurt_by_thorns(&self.sim.registry, push, hit.target) {
                    self.sim
                        .play_sound("minecraft:enchant.thorns.hit", 5, source.pose.pos, 1., 1.);
                    self.sim
                        .hurt_effects(self.chunks, source, prior, silverfish)?;
                    if source.health <= 0. {
                        deaths.push(source.clone());
                    }
                }
            }
            let victim = &mut next.get_mut(&to).unwrap()[j];
            let push = sweep::push(victim, [x - hit.pose.pos[0], z - hit.pose.pos[2]]);
            let prior = victim.damage_sequence;
            let hit_landed = if hit.kind == Kind::Goat {
                victim.hurt_by_ram(&self.sim.registry, hit.damage, push, hit.source)
            } else {
                victim.hurt_by_strike(&self.sim.registry, &hit, push)
            };
            if !hit_landed && hit.kind != Kind::Goat {
                continue;
            }
            if hit_landed && victim.kind == Kind::Creaking && victim.creaking_home.is_some() {
                victim.attribute_creaking_hit(wolf_owner.map(Some), |uuid| {
                    self.online
                        .get_or_init(|| self.sim.players.shot_owners())
                        .contains_key(&uuid)
                });
                continue;
            }
            let cause = if hit.kind == Kind::Goat {
                "minecraft:mob_attack_no_aggro"
            } else {
                "minecraft:mob_attack"
            };
            let push_allowed = !crate::armor::tags::DamageTags::new(&self.sim.registry, cause)
                .has("minecraft:no_knockback");
            if push_allowed && matches!(hit.kind, Kind::Hoglin | Kind::Zoglin) && !hit.baby_zombie {
                let resistance = 1. - victim.knockback_scale();
                if resistance < knockback.unwrap_or(1.) {
                    let impulse =
                        hit.boar_push(victim.pose.pos, resistance, knockback.unwrap_or(1.))?;
                    for (v, extra) in victim.pose.motion.iter_mut().zip(impulse) {
                        *v += extra;
                    }
                    victim.brain.impulse_revision = victim.brain.impulse_revision.wrapping_add(1);
                }
            }
            let ordinary = if matches!(hit.kind, Kind::Ravager | Kind::Warden) {
                1.5
            } else {
                0.
            };
            let strength = (knockback.unwrap_or(ordinary) as f32
                + f32::from(u8::from(hit.trial_knockback)))
                * 0.5;
            if push_allowed && strength > 0. && !matches!(hit.kind, Kind::Hoglin | Kind::Zoglin) {
                ravager::bite_impulse(victim, hit.pose.rotation[0], f64::from(strength));
                if hit.kind != Kind::Goat {
                    let source = &mut next.get_mut(&origin).unwrap()[i];
                    source.pose.motion[0] *= 0.6;
                    source.pose.motion[2] *= 0.6;
                }
            }
            if !hit_landed {
                continue;
            }
            let difficulty = self.sim.difficulty();
            let effective = self.sim.clock.effective_difficulty(difficulty);
            let fire = if hit.burning && next[&to][j].health > 0. {
                let source = &mut next.get_mut(&origin).unwrap()[i];
                let mut rng = source.brain.rng();
                let ticks = Strike::zombie_ignition(effective, rng.next_float());
                source.brain.random = rng.state().seed;
                ticks
            } else {
                None
            };
            let victim = &mut next.get_mut(&to).unwrap()[j];
            if push_allowed && hit.kind == Kind::IronGolem && victim.knockback_scale() > 0. {
                victim.pose.motion[1] += f64::from(0.4f32) * victim.knockback_scale();
                victim.brain.impulse_revision = victim.brain.impulse_revision.wrapping_add(1);
            }
            if victim.kind == Kind::Villager {
                victim.villager.hurt_by(hit.uuid);
            }
            victim.record_direct(hit.source, hit.kind.id(), hit.pose.pos);
            if let Some(owner) = owner {
                victim.kill_credit = Some((owner, 100));
            }
            self.sim
                .hurt_effects(self.chunks, victim, prior, silverfish)?;
            apply_melee_effects(victim, &hit, difficulty, effective, fire)?;
            let retreat = (outnumbered && victim.kind == Kind::Piglin).then_some(victim.pose.pos);
            if victim.health <= 0. {
                let mut victim = victim.clone();
                let source = &mut next.get_mut(&origin).unwrap()[i];
                calm(source);
                if source.kind == Kind::Piglin && victim.kind == Kind::Hoglin {
                    let mut rng = source.brain.rng();
                    if rng.next_float() < 0.1 {
                        source.nether.as_mut().unwrap().dancing = 300;
                    }
                    source.brain.random = rng.state().seed;
                }
                if victim.kind == Kind::Villager && self.infects(source) {
                    self.sim.initialize_trades(&mut victim, self.chunks)?;
                    if self
                        .sim
                        .convert_at(&victim, self.chunks, next, hit.pose.pos)?
                    {
                        infected.insert(victim.id);
                        released.extend(victim.villager.ai.sleeping);
                        continue;
                    }
                }
                if victim.kind == Kind::Villager {
                    self.sim.tell_witnesses(next, &victim, hit.uuid, self.block);
                }
                deaths.push(victim);
            }
            if let Some(threat) = retreat {
                let source = &mut next.get_mut(&origin).unwrap()[i];
                let position = source.pose.pos;
                let eyes = source.eyes();
                source.start_hoglin_retreat(threat);
                for ally in next.values_mut().flatten().filter(|mob| {
                    mob.kind == Kind::Hoglin
                        && mob.id != hit.source
                        && mob.health > 0.
                        && !mob.no_ai
                        && !mob.baby()
                        && distance(position, mob.pose.pos) <= 256.
                }) {
                    if crate::targeting::clear_path(
                        &self.sim.registry,
                        eyes,
                        ally.eyes(),
                        |[x, y, z]| (self.block)(x, y, z),
                    ) == Some(true)
                    {
                        ally.start_hoglin_retreat(threat);
                    }
                }
            }
        }
        // Preserve precomputed indices until all strikes have resolved.
        if !infected.is_empty() {
            for group in next.values_mut() {
                group.retain(|mob| !infected.contains(&mob.id));
            }
        }
        Ok(released)
    }
}

impl Simulation {
    pub(in crate::play::world::mobs) fn wolf_shake(&self, mob: &mut Mob, wet: bool) {
        let Some(event) = mob.wolf_wetness(wet) else {
            return;
        };
        // Entity events drive the client's shake animation and splash particles.
        let mut payload = mob.id.to_be_bytes().to_vec();
        payload.push(event);
        self.players.broadcast(
            mob.pose.pos,
            64.,
            crate::protocol::Packet {
                id: crate::armor::ENTITY_EVENT,
                payload,
            },
        );
        if event == 8 && !mob.silent {
            let mut rng = mob.brain.rng();
            let pitch = (rng.next_float() - rng.next_float()) * 0.2 + 1.;
            mob.brain.random = rng.state().seed;
            self.play_sound("minecraft:entity.wolf.shake", 6, mob.pose.pos, 0.4, pitch);
        }
    }
}

#[test]
fn wolf_protects_ghasts_tamed_mounts_and_same_owner_wolves() -> io::Result<()> {
    let mut wolf = Mob::new(1, Kind::Wolf, Default::default(), false)?;
    wolf.wolf.owner = Some([1; 16]);
    for kind in [Kind::Ghast, Kind::Creeper] {
        let target = Mob::new(2, kind, Default::default(), false)?;
        assert!(protected_target(&wolf, &target));
    }
    for kind in [Kind::Horse, Kind::Llama, Kind::TraderLlama] {
        let mut target = Mob::new(2, kind, Default::default(), false)?;
        assert!(!protected_target(&wolf, &target));
        target.horse.tamed = true;
        assert!(protected_target(&wolf, &target));
    }
    for kind in [Kind::Nautilus, Kind::ZombieNautilus] {
        let mut target = Mob::new(2, kind, Default::default(), false)?;
        assert!(!protected_target(&wolf, &target));
        target.horse.owner = Some([2; 16]);
        assert!(protected_target(&wolf, &target));
    }
    let mut target = Mob::new(2, Kind::Wolf, Default::default(), false)?;
    target.wolf.owner = wolf.wolf.owner;
    assert!(protected_target(&wolf, &target));
    target.wolf.owner = Some([2; 16]);
    assert!(!protected_target(&wolf, &target));
    Ok(())
}

#[test]
fn wolf_wild_prey_and_skeleton_priority() -> io::Result<()> {
    for kind in [
        Kind::Sheep,
        Kind::Rabbit,
        Kind::Fox,
        Kind::Turtle,
        Kind::Skeleton,
        Kind::WitherSkeleton,
    ] {
        let mut other = Mob::new(1, kind, EntityPose::default(), false)?;
        if kind == Kind::Turtle {
            assert_eq!(wolf_prey(&other, true, true, true), None);
            other.age = -1;
        }
        assert_eq!(
            wolf_prey(&other, true, true, true),
            Some(if kind.skeleton_family() {
                7
            } else if kind == Kind::Turtle {
                6
            } else {
                5
            })
        );
        assert_eq!(
            wolf_prey(&other, false, false, true),
            kind.skeleton_family().then_some(7)
        );
    }
    Ok(())
}

#[cfg(test)]
mod melee_effect_tests {
    use super::*;
    use crate::effects::Kind as Effect;
    use crate::properties::Difficulty;

    #[test]
    fn melee_effects_match_player_proposals_on_susceptible_residents() -> io::Result<()> {
        for (kind, target, difficulty, effect, duration) in [
            (
                Kind::CaveSpider,
                Kind::Cow,
                Difficulty::Normal,
                Effect::Poison,
                140,
            ),
            (
                Kind::CaveSpider,
                Kind::Cow,
                Difficulty::Hard,
                Effect::Poison,
                300,
            ),
            (
                Kind::WitherSkeleton,
                Kind::Piglin,
                Difficulty::Normal,
                Effect::Wither,
                200,
            ),
            (
                Kind::Husk,
                Kind::Villager,
                Difficulty::Normal,
                Effect::Hunger,
                280,
            ),
        ] {
            let hit = Strike {
                kind,
                dimensions: [0.6, 1.95],
                damage: 3.,
                target: 1,
                source: 2,
                uuid: [2; 16],
                pose: Default::default(),
                health: 20.,
                burning: false,
                armed: false,
                trial_knockback: false,
                baby_zombie: false,
            };
            let mut victim = Mob::new(1, target, Default::default(), false)?;
            let player_effect = hit.melee_effect(difficulty, 2.5).unwrap();
            assert_eq!(
                (player_effect.0, player_effect.1.duration),
                (effect, duration)
            );
            apply_melee_effects(&mut victim, &hit, difficulty, 2.5, None)?;
            assert_eq!(
                victim.effects.get(effect).unwrap().current(),
                player_effect.1
            );
            if kind == Kind::CaveSpider {
                let mut spider = Mob::new(1, Kind::Spider, Default::default(), false)?;
                apply_melee_effects(&mut spider, &hit, difficulty, 2.5, None)?;
                assert!(spider.effects.get(effect).is_none());
            }
            if kind == Kind::Husk {
                let hit = Strike {
                    kind: Kind::Zombie,
                    burning: true,
                    ..hit
                };
                let fire = Strike::zombie_ignition(2.5, 0.2);
                assert_eq!(fire, Some(80));
                assert_eq!(Strike::zombie_ignition(2.5, 0.8), None);
                apply_melee_effects(&mut victim, &hit, difficulty, 2.5, fire)?;
                assert_eq!(victim.fire_ticks, 80);
            }
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn standing_wolves_assist_owners_in_player_combat() -> io::Result<()> {
    use crate::gamerules::{Rule, Value};
    use crate::mobs::TargetReason;
    use crate::play::roster::Pose;
    use crate::play::time::teams::TeamAction;
    use crate::properties::GameMode;

    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    let roster = Roster::default();
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    let clock = time::Time::start(dir.path(), &registry, &world, None)?;
    world.time = Some(clock.clone());
    world.install_mobs(
        dir.path(),
        registry,
        roster.entities(),
        &PlaySettings::default(),
        false,
    )?;
    let (_view, _) = world.watch(CENTER)?;
    let login = |name: &str, uuid: [u8; 16], x| -> io::Result<_> {
        let profile = crate::play::Profile {
            name: name.into(),
            id: uuid,
            properties: Vec::new(),
        };
        let slot = roster.reserve(&world, &profile)?.unwrap();
        slot.move_to(CENTER)?;
        slot.stage(
            Pose { pos: [x, 70., 40.], ..Default::default() },
            Default::default(),
            GameMode::Survival,
            Default::default(),
        );
        slot.set_mob_active(true);
        Ok(slot)
    };
    let owner = login("Owner", [1; 16], 41.)?;
    let attacker = login("Attacker", [2; 16], 45.)?;
    let target = login("Target", [3; 16], 43.)?;
    for _ in 0..60 {
        if roster.entities().mob_targets().len() == 3 {
            break;
        }
        world.call(CENTER, |_| ())?;
    }
    assert_eq!(roster.entities().mob_targets().len(), 3);
    let owner_id = owner.id;
    let owner_uuid = owner.profile_id;
    let pick = |sitting| -> io::Result<_> {
        let live = world.live.clone();
        let mobs = world.mobs.clone();
        world.call(CENTER, move |chunks| -> io::Result<_> {
            let sim = mobs.get().unwrap();
            let air = sim.registry.default_block_state("minecraft:air");
            let block = |_, _, _| air;
            let players = sim.players.mob_targets();
            let pack = Pack::new(sim, chunks, &live, &block, &players, &[]);
            let mut wolf = sim.spawn(Kind::Wolf, [40., 70., 40.], false)?;
            wolf.wolf.owner = Some(owner_uuid);
            wolf.wolf.sitting = sitting;
            let owned_by = players.iter().copied().find(|p| p.id == owner_id).unwrap();
            Ok(pack.opponent(&mut wolf, Some(owned_by))
                .map(|p| (p.id, wolf.brain.acquisition_reason)))
        })?
    };

    clock.edit_rules(&world, owner_id, vec![(Rule::Pvp, Value::Bool(true))], false)?;
    let tick = clock.game_time();
    target.record_owner_combat(
        Some((owner_id, owner_uuid)),
        Some((owner_id, owner_uuid)),
        tick,
        Some(false),
    );
    assert_eq!(
        pick(false)?,
        Some((target.id, Some(TargetReason::OwnerAttackedTarget)))
    );
    assert_eq!(pick(true)?, None);

    owner.record_owner_combat(
        Some((attacker.id, attacker.profile_id)), None, tick, Some(false),
    );
    assert_eq!(
        pick(false)?,
        Some((attacker.id, Some(TargetReason::TargetAttackedOwner)))
    );
    owner.record_owner_combat(None, None, tick, Some(true));
    assert_eq!(
        pick(false)?,
        Some((target.id, Some(TargetReason::OwnerAttackedTarget)))
    );

    for action in [
        TeamAction::Add("pack".into(), None),
        TeamAction::Join("pack".into(), "Owner".into()),
        TeamAction::Join("pack".into(), "Target".into()),
    ] {
        assert!(clock.change_team(&clock.teams(), action)?.is_some());
    }
    assert_eq!(pick(false)?, None);
    assert!(clock.change_team(&clock.teams(), TeamAction::Remove("pack".into()))?.is_some());

    clock.edit_rules(&world, owner_id, vec![(Rule::Pvp, Value::Bool(false))], false)?;
    assert_eq!(pick(false)?, None);
    drop((owner, attacker, target));
    executor.shutdown().unwrap();
    Ok(())
}
