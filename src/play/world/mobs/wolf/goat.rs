//! GoatAi selects RAM before LONG_JUMP. Preparation can track a moving
//! target, whereas a committed charge keeps the original block edge.
use super::*;
use crate::drops::GroundItem;
use crate::mobs::{Ram, Strike};

type Cell = [i32; 3];
type Steering = ([f32; 2], bool, Option<Strike>);
const STOP: Steering = ([0.; 2], false, None);

fn cell(pos: Point) -> Cell {
    pos.map(|x| x.floor() as i32)
}

fn center([x, y, z]: Cell) -> Point {
    [x as f64 + 0.5, y as f64, z as f64 + 0.5]
}

fn face(mob: &mut Mob, dx: f64, dz: f64) {
    let yaw = crate::mobs::aim_degrees(dz, dx) - 90.;
    mob.pose.rotation = [yaw, 0.];
    mob.brain.head_yaw = yaw;
    mob.brain.body_yaw = yaw;
}

fn cancel_ram(mob: &mut Mob) {
    let goat = mob.goat.as_mut().unwrap();
    goat.ram_cooldown = if goat.screaming { 100 } else { 600 };
    if goat.ram.take().is_some() {
        mob.brain.path.clear();
        mob.brain.target = None;
    }
}

fn finish_ram(mob: &mut Mob) -> io::Result<()> {
    let goat = mob.goat.as_mut().unwrap();
    goat.ram = None;
    goat.ram_cooldown = crate::play::world::farming::precipitation::with_level_random(|rng| {
        Ok(if goat.screaming {
            rng.next_int_inclusive(100, 300)
        } else {
            rng.next_int_inclusive(600, 6000)
        })
    })?;
    mob.brain.path.clear();
    mob.brain.target = None;
    Ok(())
}

impl Pack<'_> {
    fn ram_target(&self, mob: &Mob, existing: Option<i32>, contact: bool) -> Option<Target> {
        let body = mob.body(mob.pose.pos);
        let mut best = None;
        let mut distance_limit = 16. * 16.;
        let mut consider = |p: Target| {
            let d = distance(mob.pose.pos, p.pos);
            if p.vulnerable
                && existing.is_none_or(|id| p.id == id)
                && d < distance_limit
                && (!contact || body.intersects_entity(&p.body))
                && self.local(p)
                && self.observed(mob, p)
            {
                best = Some(p);
                distance_limit = d;
            }
        };
        for &p in self.players {
            consider(p);
        }
        for (key, group) in self.groups {
            if !self.live.owns(*key) {
                continue;
            }
            for other in group.iter() {
                if other.kind != Kind::Goat
                    && !other.invulnerable
                    && other.health > 0.
                    && distance(mob.pose.pos, other.pose.pos) < 256.
                {
                    consider(super::combat::candidate(other));
                }
            }
        }
        best
    }

    fn ram_open(&self, [x, y, z]: Cell) -> bool {
        if !self.live.owns(ChunkPos::new(x >> 4, z >> 4)) {
            return false;
        }
        let meta = |y| (self.block)(x, y, z).and_then(|id| self.sim.registry.block_metadata(id));
        meta(y - 1).is_some_and(|s| !s.has_fluid && s.collision.iter().any(|b| b.max[1] == 1.))
            && [y, y + 1]
                .into_iter()
                .all(|h| meta(h).is_some_and(|s| !s.has_fluid && s.collision.is_empty()))
    }

    fn ram_start(&self, mob: &Mob, target: Target, age: u16) -> Option<Ram> {
        let dest = cell(target.pos);
        if !self.ram_open(dest) {
            return None;
        }
        let mut starts = Vec::with_capacity(4);
        for [dx, dz] in [[0, -1], [1, 0], [0, 1], [-1, 0]] {
            let mut start = dest;
            for _ in 0..7 {
                let next = [start[0] + dx, start[1], start[2] + dz];
                if !self.ram_open(next) {
                    break;
                }
                start = next;
            }
            if (start[0] - dest[0]).abs() + (start[2] - dest[2]).abs() >= 4 {
                starts.push(start);
            }
        }
        let origin = cell(mob.pose.pos).map(f64::from);
        starts.sort_by(|a, b| {
            distance(origin, a.map(f64::from)).total_cmp(&distance(origin, b.map(f64::from)))
        });
        let start = starts
            .into_iter()
            .find(|&at| mob.reaches_poi(&self.sim.registry, self.block, at, 0))?;
        Some(Ram {
            target: target.id,
            cell: dest,
            start,
            age,
            lowered: 0,
        })
    }

    fn breaking_block(&self, mob: &Mob) -> bool {
        let [vx, _, vz] = mob.pose.motion;
        let len = vx.hypot(vz);
        if len < 1e-4 {
            return false;
        }
        let [x, y, z] = mob.pose.pos;
        let [x, y, z] = cell([x + vx / len, y, z + vz / len]);
        self.live.owns(ChunkPos::new(x >> 4, z >> 4))
            && [y, y + 1].into_iter().any(|h| {
                (self.block)(x, h, z)
                    .and_then(|id| self.sim.registry.block_state(id))
                    .is_some_and(|s| {
                        matches!(
                            s.name.as_str(),
                            "minecraft:stone"
                                | "minecraft:packed_ice"
                                | "minecraft:iron_ore"
                                | "minecraft:coal_ore"
                                | "minecraft:copper_ore"
                                | "minecraft:emerald_ore"
                                | "minecraft:acacia_log"
                                | "minecraft:birch_log"
                                | "minecraft:oak_log"
                                | "minecraft:jungle_log"
                                | "minecraft:spruce_log"
                                | "minecraft:dark_oak_log"
                                | "minecraft:pale_oak_log"
                                | "minecraft:mangrove_log"
                                | "minecraft:cherry_log"
                                | "minecraft:poplar_log"
                        )
                    })
            })
    }

    fn snap_horn(
        &self,
        mob: &mut Mob,
        ground: &ground::Ground,
        drops: &mut Vec<GroundItem>,
    ) -> io::Result<()> {
        if mob.baby() {
            return Ok(());
        }
        let mut rng = mob.brain.rng();
        let Some(stack) = mob.goat.as_mut().unwrap().drop_horn(mob.uuid, &mut rng)? else {
            return Ok(());
        };
        let delta = [
            -0.2f32 + 0.4 * rng.next_float(),
            0.3 + (0.7 - 0.3) * rng.next_float(),
            -0.2 + 0.4 * rng.next_float(),
        ];
        mob.brain.random = rng.state().seed;
        for mut item in
            ground.prepare(self.chunks, ground::Source::Mob(mob.pose.pos), vec![stack])?
        {
            // Goat supplies its own ItemEntity with default zero pickup delay.
            item.dispensed(delta.map(f64::from));
            if self.sim.carrier_event(self.chunks, mob, &item, true, 0) {
                drops.push(item);
                self.sim
                    .play_sound("minecraft:entity.goat.horn_break", 6, mob.pose.pos, 1., 1.);
            }
        }
        Ok(())
    }

    fn charge(
        &self,
        mob: &mut Mob,
        mut ram: Ram,
        ground: &ground::Ground,
        drops: &mut Vec<GroundItem>,
    ) -> io::Result<Steering> {
        let dx = f64::from((ram.cell[0] - ram.start[0]).signum());
        let dz = f64::from((ram.cell[2] - ram.start[2]).signum());
        let [x, _, z] = center(ram.cell);
        let rx = x + dx * 0.5 - mob.pose.pos[0];
        let rz = z + dz * 0.5 - mob.pose.pos[2];
        face(mob, rx, rz);
        let screaming = mob.goat.as_ref().unwrap().screaming;
        let sound = if screaming {
            "minecraft:entity.goat.screaming.ram_impact"
        } else {
            "minecraft:entity.goat.ram_impact"
        };
        if let Some(p) = self.ram_target(mob, None, true) {
            let bonus = 0.25
                * (mob.effects.level(crate::effects::Kind::Speed)
                    - mob.effects.level(crate::effects::Kind::Slowness)) as f32;
            let power = (mob.movement_speed() * 1.65).clamp(0.2, 3.) + bonus;
            // The shared melee delivery halves the attack knockback attribute.
            let impulse = f64::from(power) * if mob.baby() { 2. } else { 5. };
            mob.goat.as_mut().unwrap().impulse = impulse;
            let strike = Strike {
                source: mob.id,
                uuid: mob.uuid,
                kind: mob.kind,
                pose: mob.pose,
                health: mob.health,
                dimensions: mob.dimensions(),
                target: p.id,
                damage: mob.melee_damage(),
                burning: false,
                armed: false,
                trial_knockback: false,
                baby_zombie: false,
            };
            finish_ram(mob)?;
            self.sim.play_sound(sound, 6, mob.pose.pos, 1., 1.);
            return Ok(([0.; 2], false, Some(strike)));
        }
        if self.breaking_block(mob) {
            self.sim.play_sound(sound, 6, mob.pose.pos, 1., 1.);
            self.snap_horn(mob, ground, drops)?;
        } else if ram.age < 200 && dx * rx + dz * rz > 0. && rx.hypot(rz) > 0.25 {
            ram.age += 1;
            mob.goat.as_mut().unwrap().ram = Some(ram);
            return Ok(([0., 1.], false, None));
        }
        finish_ram(mob)?;
        Ok(STOP)
    }

    fn prepare_ram(&self, mob: &mut Mob) -> Option<Steering> {
        let prev = mob.goat.as_ref()?.ram;
        let age = prev.map_or(0, |r| r.age + 1);
        if age >= 160 {
            return None;
        }
        let target = self.ram_target(mob, prev.map(|r| r.target), false)?;
        let mut ram = match prev {
            Some(plan) if plan.cell == cell(target.pos) => Ram { age, ..plan },
            _ => self.ram_start(mob, target, age)?,
        };
        if cell(mob.pose.pos) != ram.start {
            ram.lowered = 0;
            mob.goat.as_mut()?.ram = Some(ram);
            return Some(mob.steer(
                &self.sim.registry,
                self.block,
                self.players,
                Some((center(ram.start), target.pos)),
            ));
        }
        mob.brain.path.clear();
        mob.brain.target = None;
        face(
            mob,
            target.pos[0] - mob.pose.pos[0],
            target.pos[2] - mob.pose.pos[2],
        );
        ram.lowered += 1;
        if ram.lowered >= 20 {
            ram.age = 0;
            let cue = if mob.goat.as_ref()?.screaming {
                "minecraft:entity.goat.screaming.prepare_ram"
            } else {
                "minecraft:entity.goat.prepare_ram"
            };
            self.sim.play_sound(cue, 6, mob.pose.pos, 1., 1.);
        }
        mob.goat.as_mut()?.ram = Some(ram);
        Some(STOP)
    }

    fn goat_jump(&self, mob: &mut Mob, fish: &fish::Schools<'_>, busy: bool) -> bool {
        let wet = mob
            .immersion(&self.sim.registry, self.block)
            .into_iter()
            .any(|v| v > 0.);
        let mut rng = mob.brain.rng();
        let goat = mob.goat.as_mut().unwrap();
        if goat.airborne {
            if !wet && !mob.pose.grounded {
                return true;
            }
            goat.airborne = false;
            goat.jump_cooldown = rng.next_int_inclusive(600, 1200);
            mob.brain.random = rng.state().seed;
            self.sim
                .play_sound("minecraft:entity.goat.step", 6, mob.pose.pos, 2., 1.);
            return false;
        }
        if goat.jump_cooldown > 0 {
            return false;
        }
        if busy
            || wet
            || !mob.pose.grounded
            || goat
                .launch
                .is_some_and(|(start, _, _)| distance(mob.pose.pos, start) > 1e-6)
        {
            if goat.launch.take().is_some() {
                goat.jump_cooldown = rng.next_int_inclusive(600, 1200) / 2;
                mob.brain.random = rng.state().seed;
            }
            return false;
        }
        if let Some((origin, v, t)) = goat.launch {
            if t < 39 {
                goat.launch = Some((origin, v, t + 1));
                return true;
            }
            goat.launch = None;
            goat.airborne = true;
            mob.pose.grounded = false;
            mob.pose.motion = v;
            mob.brain.impulse_revision = mob.brain.impulse_revision.wrapping_add(1);
            let cue = if goat.screaming {
                "minecraft:entity.goat.screaming.long_jump"
            } else {
                "minecraft:entity.goat.long_jump"
            };
            self.sim.play_sound(cue, 6, mob.pose.pos, 1., 1.);
            return true;
        }
        goat.airborne = true;
        let velocity = fish.jump_target(mob, &mut rng);
        mob.goat.as_mut().unwrap().airborne = false;
        if let Some(v) = velocity {
            face(mob, v[0], v[2]);
            mob.brain.path.clear();
            mob.goat.as_mut().unwrap().launch = Some((mob.pose.pos, v, 0));
        } else {
            mob.goat.as_mut().unwrap().jump_cooldown = rng.next_int_inclusive(600, 1200) / 2;
        }
        mob.brain.random = rng.state().seed;
        velocity.is_some()
    }

    pub(in crate::play::world::mobs) fn goat(
        &self,
        mob: &mut Mob,
        goal: Option<(Point, Point)>,
        fish: &fish::Schools<'_>,
        ground: &ground::Ground,
        drops: &mut Vec<GroundItem>,
    ) -> io::Result<Steering> {
        let g = mob.goat.as_mut().unwrap();
        g.jump_cooldown = (g.jump_cooldown - 1).max(0);
        g.ram_cooldown = (g.ram_cooldown - 1).max(0);
        let busy = mob.brain.panic > 0 || mob.brain.tempted.is_some() || mob.brain.mate.is_some();
        if !g.airborne && g.ram_cooldown == 0 {
            if !busy {
                g.launch = None;
                if let Some(ram) = g.ram
                    && ram.lowered >= 20
                {
                    return self.charge(mob, ram, ground, drops);
                }
                if let Some(steering) = self.prepare_ram(mob) {
                    return Ok(steering);
                }
            }
            cancel_ram(mob);
        }
        if self.goat_jump(mob, fish, busy) {
            return Ok(STOP);
        }
        Ok(mob.steer(&self.sim.registry, self.block, self.players, goal))
    }
}
