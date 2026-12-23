//! Nether brain activities using the same active-region sensors as illagers.
use super::super::nether::Pickups;
use super::*;
use crate::drops::GroundItem;

fn away(at: Point, from: Point, range: f64) -> (Point, Point) {
    let [x, y, z] = at;
    let (dx, dz) = (x - from[0], z - from[2]);
    let scale = range / dx.hypot(dz).max(1.);
    ([x + dx * scale, y, z + dz * scale], from)
}

fn nearest_repellent(pos: Point, mut matches: impl FnMut([i32; 3]) -> bool) -> Option<Point> {
    let [x, y, z] = pos.map(|a| a.floor() as i32);
    // BlockPos.withinManhattan visits distance shells, with positive Z
    // followed by negative Z for each X/Y pair.
    for distance in 0i32..=20 {
        let horizontal = distance.min(8);
        for dx in -horizontal..=horizontal {
            let vertical = (distance - dx.abs()).min(4);
            for dy in -vertical..=vertical {
                let dz = distance - dx.abs() - dy.abs();
                if dz > 8 {
                    continue;
                }
                let point = [x + dx, y + dy, z + dz];
                if matches(point) {
                    return Some(point.map(|n| f64::from(n) + 0.5));
                }
                if dz != 0 {
                    let point = [x + dx, y + dy, z - dz];
                    if matches(point) {
                        return Some(point.map(|n| f64::from(n) + 0.5));
                    }
                }
            }
        }
    }
    None
}

fn hoglin_retreat(pos: Point, from: Point, range: f64) -> Option<(Point, Point)> {
    if distance(pos, from) >= range * range {
        return None;
    }
    if pos[0] == from[0] && pos[2] == from[2] {
        return Some(([pos[0] + range, pos[1], pos[2]], from));
    }
    Some(away(pos, from, range))
}

fn nemesis(kind: Kind) -> bool {
    matches!(kind, Kind::WitherSkeleton | Kind::Wither)
}

// Both partners have moved by publication. Recheck eligibility before
// acquiring the single seat, and publish the rider in the mount's column.
pub(super) fn mount_babies(next: &mut HashMap<ChunkPos, Vec<Mob>>, rides: Vec<(i32, i32)>) {
    for (id, mount) in rides {
        let Some((key, index)) = next.iter().find_map(|(&key, group)| {
            group
                .iter()
                .position(|m| {
                    m.id == id
                        && m.kind == Kind::Piglin
                        && m.baby()
                        && m.hurt_ticks == 0
                        && m.brain.boarding_cooldown == 0
                })
                .map(|i| (key, i))
        }) else {
            continue;
        };
        let mut rider = next.get_mut(&key).unwrap().remove(index);
        if let Some(boar) = next.values_mut().flatten().find(|m| {
            m.id == mount
                && m.kind == Kind::Hoglin
                && m.baby()
                && m.hurt_ticks == 0
                && distance(m.pose.pos, rider.pose.pos) < 1.
        }) && boar.mount_command(&mut rider)
        {
            rider.brain.path.clear();
            rider.brain.target = None;
            next.entry(rider.pose.chunk()).or_default().push(rider);
        } else {
            next.get_mut(&key).unwrap().insert(index, rider);
        }
    }
}

impl Goals<'_> {
    fn ride_goal(&mut self, mob: &mut Mob) -> Option<(Point, Point)> {
        let pos = mob.pose.pos;
        let state = mob.nether.as_ref()?;
        let busy =
            state.flee.is_some() || state.offhand.is_some() || mob.hurt_ticks > 0 || !mob.baby();
        if let Some((id, ticks)) = state.ride {
            let mount = self
                .nearby(mob.pose.chunk())
                .find(|m| {
                    m.id == id
                        && m.kind == Kind::Hoglin
                        && m.baby()
                        && m.hurt_ticks == 0
                        && distance(pos, m.pose.pos) < 64.
                        && m.mob_passenger().is_none_or(|r| r == mob.id)
                })
                .map(|m| (m.pose.pos, m.eyes()));
            if !busy
                && ticks > 1
                && let Some(goal) = mount
            {
                mob.nether.as_mut()?.ride = Some((id, ticks - 1));
                if mob.brain.mob_mount.is_none() && distance(pos, goal.0) < 1. {
                    self.rides.push((mob.id, id));
                }
                return Some(goal);
            }
            mob.nether.as_mut()?.ride = None;
            if mob.brain.mob_mount == Some(id) {
                mob.brain.mob_mount = None;
                mob.brain.boarding_cooldown = 60;
            }
            mob.brain.target = None;
            mob.brain.path.clear();
            return None;
        }
        // A saved passenger can outlive the transient RIDE_TARGET memory.
        if let Some(id) = mob.brain.mob_mount
            && self
                .nearby(mob.pose.chunk())
                .any(|m| m.id == id && m.kind == Kind::Hoglin)
        {
            mob.brain.mob_mount = None;
            mob.brain.boarding_cooldown = 60;
        }
        if busy || mob.brain.mob_mount.is_some() || mob.brain.boarding_cooldown > 0 {
            return None;
        }
        let boar = self
            .nearby(mob.pose.chunk())
            .filter(|m| {
                m.kind == Kind::Hoglin
                    && m.baby()
                    && m.mob_passenger().is_none()
                    && m.hurt_ticks == 0
                    && distance(pos, m.pose.pos) < 64.
                    && self.visible(mob, m.eyes())
            })
            .min_by(|a, b| distance(pos, a.pose.pos).total_cmp(&distance(pos, b.pose.pos)))?;
        let mut random = mob.brain.rng();
        let state = mob.nether.as_mut()?;
        if state.ride_delay == 0 {
            state.ride_delay = random.next_int_inclusive(200, 800) as u16;
        }
        state.ride_delay -= 1;
        if state.ride_delay == 0 {
            state.ride = Some((boar.id, random.next_int_inclusive(200, 600) as u16));
        }
        mob.brain.random = random.state().seed;
        state.ride.map(|_| (boar.pose.pos, boar.eyes()))
    }

    fn repellent(&self, kind: Kind, pos: Point) -> Option<Point> {
        nearest_repellent(pos, |[x, y, z]| {
            let Some(state) =
                (self.block)(x, y, z).and_then(|id| self.sim.registry.block_state(id))
            else {
                return false;
            };
            if kind == Kind::Hoglin {
                return crate::mobs::Nether::hoglin_repellent(&state.name);
            }
            match state.name.as_str() {
                "minecraft:soul_campfire" => state.pairs().any(|p| p == ("lit", "true")),
                "minecraft:soul_torch"
                | "minecraft:soul_fire"
                | "minecraft:soul_wall_torch"
                | "minecraft:soul_lantern" => true,
                _ => false,
            }
        })
    }

    fn hoglin_neighbors(&self, mob: &Mob) -> (Option<Point>, bool) {
        let pos = mob.pose.pos;
        let mut hoglins = 1;
        let mut piglins = 0;
        let mut nearest = None;
        let mut nearest_distance = f64::INFINITY;
        for other in self.nearby(mob.pose.chunk()) {
            let range = distance(pos, other.pose.pos);
            if other.id == mob.id
                || !matches!(other.kind, Kind::Hoglin | Kind::Piglin)
                || other.baby()
                || range > 256.
                || !self.visible(mob, other.eyes())
            {
                continue;
            }
            if other.kind == Kind::Hoglin {
                hoglins += 1;
            } else {
                piglins += 1;
                if range < nearest_distance {
                    nearest_distance = range;
                    nearest = Some(other.pose.pos);
                }
            }
        }
        (nearest, piglins > hoglins)
    }

    /// Prioritize anger and visible nemeses. A player wearing even one
    /// piece of golden armor is safe from idle piglins, never brutes.
    fn nether_prey(&self, mob: &mut Mob) -> Option<Target> {
        let kind = mob.kind;
        let baby = mob.baby();
        let n = mob.nether.as_ref()?;
        if kind == Kind::Piglin && baby
            || kind == Kind::Hoglin
                && (n.repellent.is_some()
                    || n.pacified > 0
                    || mob.in_love > 0
                    || mob.brain.mate.is_some())
        {
            return None;
        }
        let range = if kind == Kind::PiglinBrute { 12. } else { 16. };
        let teams = self.sim.clock.teams();
        let team = teams.by_member(&format_uuid(mob.uuid));
        let allied = |id: &str| {
            team.is_some_and(|t| teams.by_member(id).is_some_and(|u| std::ptr::eq(t, u)))
        };
        let mut best = None;
        let mut order = (u8::MAX, f64::INFINITY);
        let mut consider = |target: Target, rank: u8, ignore_sight: bool| {
            let d = distance(mob.pose.pos, target.pos);
            if d > range * range || (rank, d) >= order {
                return;
            }
            let seen = self.visible(mob, eye(target));
            if !ignore_sight && !seen {
                return;
            }
            best = Some((target, seen));
            order = (rank, d);
        };
        for &p in self.players {
            if !p.vulnerable
                || distance(mob.pose.pos, p.pos) > range * range
                || self.sim.players.shot_player(p.id, self.live).is_none()
                || team.is_some()
                    && self
                        .sim
                        .players
                        .mob_target_name(p.id)
                        .is_none_or(|s| allied(&s))
            {
                continue;
            }
            let Some((uuid, safe)) = self.sim.players.piglin_player(p.id) else {
                continue;
            };
            let angry =
                n.angry_at == Some(uuid) || (n.anger > 0 && self.sim.clock.rules().universal_anger);
            if kind == Kind::Piglin && safe && !angry {
                continue;
            }
            consider(
                p,
                if angry {
                    0
                } else if kind == Kind::Piglin {
                    2
                } else {
                    1
                },
                angry,
            );
        }
        let mut piglins = 0;
        let mut hoglins = 0;
        for other in self.nearby(mob.pose.chunk()) {
            if other.id == mob.id
                || other.invulnerable
                || distance(mob.pose.pos, other.pose.pos) > range * range
                || team.is_some() && allied(&format_uuid(other.uuid))
            {
                continue;
            }
            let angry = n.angry_at == Some(other.uuid);
            let rank = match (kind, other.kind) {
                (Kind::Piglin | Kind::PiglinBrute, Kind::Piglin | Kind::PiglinBrute) => {
                    if !other.baby() {
                        piglins += 1;
                    }
                    continue;
                }
                (Kind::Zoglin, Kind::Zoglin | Kind::Creeper) => continue,
                (Kind::Hoglin, Kind::Hoglin) => continue,
                _ if angry => 0,
                (Kind::Zoglin, _) => 1,
                (Kind::Piglin, foe) if nemesis(foe) => 1,
                (Kind::PiglinBrute, foe) if nemesis(foe) => 2,
                (Kind::Piglin, Kind::Hoglin) if !other.baby() => {
                    hoglins += 1;
                    if n.hunted > 0
                        || n.cannot_hunt
                        || other.nether.as_ref().is_none_or(|s| s.cannot_hunt)
                    {
                        continue;
                    }
                    3
                }
                _ => continue,
            };
            consider(target(other), rank, angry);
        }
        let (t, seen) = best?;
        if order.0 == 3 {
            if hoglins > piglins + 1 {
                return None;
            }
            let mut rng = mob.brain.rng();
            let n = mob.nether.as_mut().unwrap();
            n.hunted = rng.next_int_inclusive(600, 2400);
            mob.brain.random = rng.state().seed;
            n.angry_at = self
                .nearby(mob.pose.chunk())
                .find(|m| m.id == t.id)
                .map(|m| m.uuid);
            n.anger = 600;
        }
        mob.brain.unseen_ticks = if seen {
            0
        } else {
            mob.brain.unseen_ticks.saturating_add(1)
        };
        Some(t)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Keep owner-local state and inputs explicit at the simulation call site"
    )]
    pub(in crate::play::world::mobs) fn nether_tick(
        &mut self,
        mob: &mut Mob,
        chunks: &Chunks,
        decisions: &targeting::Decisions<'_>,
        family: Option<(Point, Point)>,
        gold: &mut Pickups,
        ground: &ground::Ground,
        drops: &mut Vec<GroundItem>,
    ) -> io::Result<Steering> {
        let kind = mob.kind;
        let baby = mob.baby();
        let pos = mob.pose.pos;
        let previous = mob.brain.prey;
        let sense = mob.ticks <= 1 || mob.ticks.wrapping_add(mob.id) % 20 == 0;
        let neighbors =
            (kind == Kind::Hoglin && !baby && sense).then(|| self.hoglin_neighbors(mob));
        let hit = mob.attacker.filter(|_| mob.hurt_ticks == 9);
        if kind == Kind::Piglin
            && let Some(overflow) = self.sim.piglin_admiration(mob, hit.is_some())
        {
            drops.extend(ground.prepare(chunks, ground::Source::Mob(pos), vec![overflow])?);
        }
        let n = mob.nether.as_mut().unwrap();
        if let Some((piglin, outnumbered)) = neighbors {
            n.nearest_adult_piglin = piglin;
            n.piglins_outnumber_hoglins = outnumbered;
            if !outnumbered {
                n.flee = None;
            }
        }
        n.hoglin_returning_home = false;
        n.anger = (n.anger - 1).max(0);
        if n.anger == 0 {
            n.angry_at = None
        }
        n.disabled = (n.disabled - 1).max(0);
        n.hunted = (n.hunted - 1).max(0);
        n.dancing = (n.dancing - 1).max(0);
        n.pacified = (n.pacified - 1).max(0);
        n.flee = n
            .flee
            .and_then(|(from, t)| (t > 1).then_some((from, t - 1)));
        if matches!(kind, Kind::Piglin | Kind::Hoglin) && sense {
            n.repellent = self.repellent(kind, pos);
        }
        if kind == Kind::Hoglin && n.repellent.is_some() {
            n.pacified = 200;
        }
        if let Some(id) = hit
            && let Some(attacker) = decisions.resolve(id)
        {
            let player = self.sim.players.piglin_player(id);
            let attacker_mob = self.nearby(mob.pose.chunk()).find(|m| m.id == id);
            if kind == Kind::Piglin {
                if player.is_some() {
                    n.disabled = 400
                }
                n.dancing = 0;
            }
            if baby && matches!(kind, Kind::Piglin | Kind::Hoglin) {
                let mut random = mob.brain.rng();
                let ticks = if kind == Kind::Hoglin {
                    random.next_int_inclusive(100, 400)
                } else {
                    100
                };
                mob.brain.random = random.state().seed;
                n.flee = Some((attacker.pos, ticks));
            } else if kind != Kind::Hoglin
                || attacker_mob.is_none_or(|m| {
                    m.kind != Kind::Hoglin && (m.kind != Kind::Piglin || n.flee.is_none())
                })
            {
                n.pacified = 0;
                n.angry_at = player.map(|p| p.0).or_else(|| attacker_mob.map(|m| m.uuid));
                if n.angry_at.is_some() {
                    n.anger = if matches!(kind, Kind::Hoglin | Kind::Zoglin) {
                        200
                    } else {
                        600
                    };
                }
            }
        }
        if kind == Kind::Piglin
            && baby
            && sense
            && n.flee.is_none()
            && let Some(threat) = self
                .nearby(mob.pose.chunk())
                .filter(|m| {
                    nemesis(m.kind)
                        && distance(pos, m.pose.pos) <= 256.
                        && self.visible(mob, m.eyes())
                })
                .min_by(|a, b| distance(pos, a.pose.pos).total_cmp(&distance(pos, b.pose.pos)))
        {
            let mut random = mob.brain.rng();
            mob.nether.as_mut().unwrap().flee =
                Some((threat.pose.pos, random.next_int_inclusive(100, 140)));
            mob.brain.random = random.state().seed;
        }
        // NearestVisibleZombified takes precedence over anger.
        if kind == Kind::Piglin
            && let Some(threat) = self
                .nearby(mob.pose.chunk())
                .filter(|m| {
                    matches!(m.kind, Kind::ZombifiedPiglin | Kind::Zoglin)
                        && distance(m.pose.pos, pos) < 36.
                        && self.visible(mob, m.eyes())
                })
                .min_by(|a, b| distance(a.pose.pos, pos).total_cmp(&distance(b.pose.pos, pos)))
        {
            mob.nether.as_mut().unwrap().flee = Some((threat.pose.pos, 100));
        }
        let ride = if kind == Kind::Piglin && (baby || mob.nether.as_ref().unwrap().ride.is_some())
        {
            self.ride_goal(mob)
        } else {
            None
        };
        if kind == Kind::Piglin && mob.nether.as_ref().unwrap().offhand.is_some() {
            mob.stop_spear();
            let nearest = self
                .players
                .iter()
                .filter(|p| distance(pos, p.pos) < 256. && self.visible(mob, eye(**p)))
                .min_by(|a, b| distance(a.pos, pos).total_cmp(&distance(b.pos, pos)))
                .copied();
            let n = mob.nether.as_mut().unwrap();
            if n.admiring == 119 && !mob.silent {
                self.sim
                    .play_sound("minecraft:entity.piglin.admiring_item", 5, pos, 1., 1.);
            }
            n.admiring = (n.admiring - 1).max(0);
            if n.admiring == 0 {
                self.sim
                    .barter(chunks, ground, mob, nearest.map(|p| p.pos), drops)?;
            }
            if let Some(t) = nearest {
                mob.face_player(t, false)
            }
            return Ok(IDLE);
        }
        mob.brain.attack_delay = (mob.brain.attack_delay - 1).max(0);
        let flee = mob.nether.as_ref().unwrap().flee;
        let prey = if flee.is_none() {
            self.nether_prey(mob)
        } else {
            None
        };
        mob.brain.prey = prey.map(|t| t.id);
        let prey = decisions.opponent(mob, previous, prey);
        mob.brain.pursuing = prey.is_some();
        if previous != mob.brain.prey {
            mob.brain.path.clear();
            mob.brain.target = None;
        }
        if let Some(enemy) = prey {
            let mut random = mob.brain.rng();
            if let Some(goal) = mob.spear_goal(enemy, &mut random) {
                mob.brain.random = random.state().seed;
                let step = mob.steer(&self.sim.registry, self.block, &[], Some(goal));
                mob.face_player(enemy, false);
                return Ok(step);
            }
        } else {
            mob.stop_spear();
        }
        let mut goal = ride.or(family);
        let mut strike = None;
        let mut shoot = false;
        let attack_damage = mob.melee_damage();
        let dimensions = mob.dimensions();
        let n = mob.nether.as_mut().unwrap();
        if let Some(enemy) = prey {
            let crossbow = n
                .weapon
                .as_ref()
                .is_some_and(|s| s.id == "minecraft:crossbow");
            let seen = mob.brain.unseen_ticks == 0;
            goal = Some((enemy.pos, eye(enemy)));
            if crossbow {
                let d = distance(pos, enemy.pos);
                if seen && d <= 64. {
                    goal = (d < 25.).then(|| away(pos, enemy.pos, 3.));
                    n.charge -= 1;
                    if !n.charging && n.charge <= 0 {
                        if n.charge == 0 {
                            shoot = true;
                            n.charge = -1;
                        } else {
                            n.charging = true;
                            n.charge = 25;
                            self.sim.play_sound(
                                "minecraft:item.crossbow.loading_start",
                                7,
                                pos,
                                0.5,
                                1.,
                            );
                        }
                    } else if n.charging && n.charge == 12 {
                        self.sim.play_sound(
                            "minecraft:item.crossbow.loading_middle",
                            7,
                            pos,
                            0.5,
                            1.,
                        );
                    } else if n.charging && n.charge <= 0 {
                        n.charging = false;
                        let mut rng = mob.brain.rng();
                        n.charge = 20 + rng.next_bounded(20);
                        mob.brain.random = rng.state().seed;
                        self.sim
                            .play_sound("minecraft:item.crossbow.loading_end", 5, pos, 1., 1.);
                    }
                } else if n.charging {
                    n.charge = 0;
                    n.charging = false;
                }
            } else {
                let boar = matches!(kind, Kind::Hoglin | Kind::Zoglin);
                let mut hit = Strike {
                    dimensions,
                    kind,
                    target: enemy.id,
                    source: mob.id,
                    uuid: mob.uuid,
                    pose: mob.pose,
                    health: mob.health,
                    burning: false,
                    armed: n.weapon.is_some(),
                    trial_knockback: false,
                    baby_zombie: boar && baby,
                    damage: attack_damage,
                };
                if seen && hit.in_reach(&enemy.body) {
                    goal = None;
                    if mob.brain.attack_delay == 0 {
                        mob.brain.attack_delay = if !boar {
                            20
                        } else if baby {
                            15
                        } else {
                            40
                        };
                        if boar {
                            hit.damage = if baby {
                                (0.5 + mob.effects.attack_damage_modifier()).max(0.) as f32
                            } else if hit.damage >= 1. {
                                farming::precipitation::with_level_random(|r| {
                                    Ok(hit.damage * 0.5 + r.next_bounded(hit.damage as i32) as f32)
                                })?
                            } else {
                                hit.damage
                            };
                            n.attacks = n.attacks.wrapping_add(1);
                            if !mob.silent {
                                self.sim.play_sound(
                                    if kind == Kind::Hoglin {
                                        "minecraft:entity.hoglin.attack"
                                    } else {
                                        "minecraft:entity.zoglin.attack"
                                    },
                                    5,
                                    pos,
                                    1.,
                                    1.,
                                );
                            }
                        } else if kind == Kind::Piglin
                            && n.weapon
                                .as_ref()
                                .is_some_and(|s| s.id == "minecraft:golden_sword")
                        {
                            hit.damage = (8. + mob.effects.attack_damage_modifier()).max(0.) as f32;
                        }
                        strike = Some(hit);
                    }
                }
            }
            if goal.is_none() {
                mob.brain.path.clear();
                mob.brain.target = None;
            }
            if shoot {
                self.sim
                    .play_sound("minecraft:item.crossbow.shoot", 5, pos, 1., 1.);
                self.sim.mob_projectile(chunks, self.live, mob, enemy)?;
            }
        } else {
            n.charging = false;
            n.charge = 0;
            let mut home = n.home.map(|home| (home, 5));
            if kind == Kind::Hoglin {
                home = mob.home_restriction.or(home);
            }
            if let Some((from, _)) = flee {
                goal = if kind == Kind::Hoglin {
                    hoglin_retreat(pos, from, 15.).or(goal)
                } else {
                    Some(away(pos, from, 10.))
                };
            } else if let Some(repel) = n.nearby_repellent(pos) {
                goal = if kind == Kind::Hoglin {
                    hoglin_retreat(pos, repel, 8.).or(goal)
                } else {
                    Some(away(pos, repel, 8.))
                };
            } else if kind == Kind::Hoglin
                && !baby
                && goal.is_none()
                && let Some(retreat) = n
                    .nearest_adult_piglin
                    .and_then(|point| hoglin_retreat(pos, point, 8.))
            {
                goal = Some(retreat);
            } else if kind == Kind::Piglin && ride.is_none() {
                if let Some(at) = gold.wanted(mob, |p| self.visible(mob, p)) {
                    goal = Some((at, at))
                }
            } else if let Some((home, radius)) = home {
                let center = [
                    f64::from(home[0]) + 0.5,
                    f64::from(home[1]),
                    f64::from(home[2]) + 0.5,
                ];
                let outside = if kind == Kind::Hoglin && mob.home_restriction.is_some() {
                    distance(pos.map(f64::floor), home.map(f64::from)) >= f64::from(radius).powi(2)
                } else {
                    distance(pos, home.map(|v| f64::from(v) + 0.5)) > f64::from(radius).powi(2)
                };
                if outside {
                    n.hoglin_returning_home = kind == Kind::Hoglin;
                    goal = Some((center, center));
                }
            }
        }
        let (input, jump, _) = mob.steer(&self.sim.registry, self.block, &[], goal);
        if let Some(enemy) = prey {
            mob.face_player(enemy, false);
        }
        Ok((input, jump, strike))
    }
}

#[test]
fn hoglin_finds_each_repellent_and_steers_away_from_the_nearest() {
    use crate::mobs::Nether;

    let pos = [0.5, 64.5, 0.5];
    for block in [
        "minecraft:warped_fungus",
        "minecraft:potted_warped_fungus",
        "minecraft:nether_portal",
        "minecraft:respawn_anchor",
    ] {
        let mut memory = Nether {
            repellent: nearest_repellent(pos, |point| {
                let name = match point {
                    [2, 64, 0] => block,
                    [-5, 64, 0] => "minecraft:warped_fungus",
                    _ => "minecraft:crimson_fungus",
                };
                Nether::hoglin_repellent(name)
            }),
            ..Default::default()
        };
        assert_eq!(memory.repellent, Some([2.5, 64.5, 0.5]));
        let from = memory.nearby_repellent(pos).unwrap();
        let (destination, _) = hoglin_retreat(pos, from, 8.).unwrap();
        assert!(distance(destination, from) > distance(pos, from));
        assert!(destination[0] < pos[0]);
        assert!(hoglin_retreat(destination, from, 8.).is_none());
        memory.repellent = nearest_repellent(pos, |_| false);
        assert_eq!(memory.repellent, None);
    }
    assert!(hoglin_retreat(pos, pos, 8.).is_some());
}

#[test]
fn baby_piglin_seat_is_exclusive_and_expires_when_hoglin_is_hurt() -> io::Result<()> {
    assert!(nemesis(Kind::Wither) && nemesis(Kind::WitherSkeleton));
    assert!(!nemesis(Kind::Skeleton));
    alerts::with_owner(|sim, live, _, key| {
        let mut rider = sim.spawn(Kind::Piglin, [40., 64., 40.], false)?;
        let mut boar = sim.spawn(Kind::Hoglin, [40.5, 64., 40.], false)?;
        rider.nether.as_mut().unwrap().baby = true;
        rider.nether.as_mut().unwrap().ride_delay = 1;
        boar.age = -200;
        let groups = [(key, Arc::new(vec![boar.clone()]))];
        let air = sim.registry.default_block_state("minecraft:air");
        let block = |_, _, _| air;
        let mut goals = Goals::new(sim, live, &groups, &[], &block);
        assert!(goals.ride_goal(&mut rider).is_some());
        goals.ride_goal(&mut rider);
        let mut next = HashMap::from([(key, vec![boar.clone(), rider])]);
        goals.finish(&mut next);
        let mut rider = next.get_mut(&key).unwrap().pop().unwrap();
        assert_eq!(rider.brain.mob_mount, Some(boar.id));
        boar.hurt_ticks = 9;
        let groups = [(key, Arc::new(vec![boar]))];
        let mut goals = Goals::new(sim, live, &groups, &[], &block);
        assert!(goals.ride_goal(&mut rider).is_none());
        assert!(rider.brain.mob_mount.is_none());
        assert!(rider.nether.unwrap().ride.is_none());
        Ok(())
    })
}
