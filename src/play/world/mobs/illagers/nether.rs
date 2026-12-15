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

impl Goals<'_> {
    fn repellent(&self, kind: Kind, pos: Point) -> Option<Point> {
        let [x, y, z] = pos.map(|a| a.floor() as i32);
        let mut nearest = None;
        let mut radius = usize::MAX;
        for dx in -8i32..=8 {
            for dz in -8i32..=8 {
                for dy in -4i32..=4 {
                    let d = dx.unsigned_abs() as usize
                        + dy.unsigned_abs() as usize
                        + dz.unsigned_abs() as usize;
                    if d >= radius {
                        continue;
                    }
                    let Some(state) = (self.block)(x + dx, y + dy, z + dz)
                        .and_then(|id| self.sim.registry.block_state(id))
                    else {
                        continue;
                    };
                    let avoid = match (kind, state.name.as_str()) {
                        (Kind::Piglin, "minecraft:soul_campfire") => {
                            state.pairs().any(|p| p == ("lit", "true"))
                        }
                        (
                            Kind::Piglin,
                            "minecraft:soul_torch"
                            | "minecraft:soul_fire"
                            | "minecraft:soul_wall_torch"
                            | "minecraft:soul_lantern",
                        ) => true,
                        (
                            Kind::Hoglin,
                            "minecraft:warped_fungus"
                            | "minecraft:nether_portal"
                            | "minecraft:respawn_anchor",
                        ) => true,
                        _ => false,
                    };
                    if avoid {
                        nearest = Some([x + dx, y + dy, z + dz].map(|v| f64::from(v) + 0.5));
                        radius = d;
                    }
                }
            }
        }
        nearest
    }

    /// Prioritize anger and visible nemeses. A player wearing even one
    /// piece of golden armor is safe from idle piglins, never brutes.
    fn nether_prey(&self, mob: &mut Mob) -> Option<Target> {
        let kind = mob.kind;
        let baby = mob.baby();
        let n = mob.nether.as_ref()?;
        if kind == Kind::Piglin && baby
            || kind == Kind::Hoglin
                && (n.pacified > 0 || mob.in_love > 0 || mob.brain.mate.is_some())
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
                (Kind::Piglin, Kind::WitherSkeleton) => 1,
                (Kind::PiglinBrute, Kind::WitherSkeleton) => 2,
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
        &self,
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
        let n = mob.nether.as_mut().unwrap();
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
        if matches!(kind, Kind::Piglin | Kind::Hoglin)
            && (mob.ticks <= 1 || mob.ticks.wrapping_add(mob.id) % 20 == 0)
        {
            n.repellent = self.repellent(kind, pos);
            if n.repellent.is_some() && kind == Kind::Hoglin {
                n.pacified = 200
            }
        }
        if mob.hurt_ticks == 9
            && let Some(id) = mob.attacker
            && let Some(attacker) = decisions.resolve(id)
        {
            let player = self.sim.players.piglin_player(id);
            let attacker_mob = self.nearby(mob.pose.chunk()).find(|m| m.id == id);
            if kind == Kind::Piglin {
                if player.is_some() {
                    n.disabled = 400
                }
                n.offhand = None;
                n.admiring = 0;
                n.dancing = 0;
            }
            if baby && matches!(kind, Kind::Piglin | Kind::Hoglin) {
                n.flee = Some((attacker.pos, 100));
            } else {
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
        if kind == Kind::Piglin && mob.nether.as_ref().unwrap().offhand.is_some() {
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
        let mut goal = family;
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
            if let Some((from, _)) = flee {
                goal = Some(away(pos, from, 10.));
            } else if let Some(repel) = n.repellent.filter(|p| distance(pos, *p) < 64.) {
                goal = Some(away(pos, repel, 8.));
            } else if kind == Kind::Piglin {
                if let Some(at) = gold.wanted(mob, |p| self.visible(mob, p)) {
                    goal = Some((at, at))
                }
            } else if let Some(home) = n.home {
                let home = home.map(|v| f64::from(v) + 0.5);
                if distance(pos, home) > 25. {
                    goal = Some((home, home));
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
