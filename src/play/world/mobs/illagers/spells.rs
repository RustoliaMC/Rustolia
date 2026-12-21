use super::*;

const SUMMON: u8 = 1;
const FANGS: u8 = 2;
const WOLOLO: u8 = 3;

impl Goals<'_> {
    pub(super) fn evoker(
        &mut self,
        mob: &mut Mob,
        chunks: &Chunks,
        enemy: Option<Target>,
    ) -> io::Result<Steering> {
        for delay in &mut mob.brain.casting.cooldown {
            *delay = (*delay - 1).max(0);
        }
        let full = select(mob);
        if full && mob.brain.casting.ticks == 0 {
            mob.brain.casting.spell = 0;
            mob.brain.casting.sheep = None;
            self.begin_spell(mob, enemy);
        }
        if mob.brain.casting.ticks > 0 {
            let spell = mob.brain.casting.spell;
            let look = if spell == WOLOLO {
                self.nearby(mob.pose.chunk())
                    .find(|m| Some(m.id) == mob.brain.casting.sheep)
                    .map(target)
            } else {
                enemy
            };
            if let Some(t) = look {
                mob.face_player(t, false);
            }
            mob.brain.path.clear();
            mob.brain.target = None;
            mob.brain.pursuing = false;
            // SpellcasterUseSpellGoal does not opt into every tick updates.
            // Its adjusted warning timer runs on selector ticks. Casting
            // duration and the per-spell intervals are ordinary game ticks.
            if look.is_none() {
                mob.brain.casting.warmup = 0;
            }
            if full && mob.brain.casting.warmup > 0 {
                mob.brain.casting.warmup -= 1;
                if mob.brain.casting.warmup == 0
                    && let Some(t) = look
                    && self.approve(mob, chunks)
                {
                    match spell {
                        SUMMON => self.summon(mob, chunks)?,
                        FANGS => self.sim.cast_fangs(mob, t.pos, chunks, self.live)?,
                        WOLOLO => {
                            self.red.insert(t.id);
                        }
                        _ => unreachable!(),
                    }
                    self.sim.play_sound(
                        "minecraft:entity.evoker.cast_spell",
                        5,
                        mob.pose.pos,
                        1.,
                        1.,
                    );
                }
            }
            mob.brain.casting.ticks -= 1;
            return Ok(IDLE);
        }
        // AvoidEntityGoal runs between casts. Hand a loaded destination to
        // the same supported ground pathfinder as other walking enemies.
        let pos = mob.pose.pos;
        let danger = self
            .players
            .iter()
            .copied()
            .filter(|p| p.vulnerable && distance(pos, p.pos) < 64. && self.visible(mob, eye(*p)))
            .min_by(|a, b| distance(pos, a.pos).total_cmp(&distance(pos, b.pos)));
        if danger.is_none()
            && let Some(step) = self.avoid_creaking(mob)
        {
            return Ok(step);
        }
        mob.brain.avoid_target = None;
        mob.brain.avoiding = false;
        mob.brain.pursuing = danger.is_some();
        let goal = danger.map(|p| {
            let dx = pos[0] - p.pos[0];
            let dz = pos[2] - p.pos[2];
            let scale = 8. / dx.hypot(dz).max(0.01);
            ([pos[0] + scale * dx, pos[1], pos[2] + scale * dz], eye(p))
        });
        Ok(mob.steer(&self.sim.registry, self.block, self.players, goal))
    }

    fn begin_spell(&self, mob: &mut Mob, enemy: Option<Target>) {
        let [summon, fangs, wololo] = mob.brain.casting.cooldown;
        let mut random = mob.brain.rng();
        let next = if enemy.is_some() {
            let summon = summon == 0 && {
                let vexes = self
                    .nearby(mob.pose.chunk())
                    .chain(&self.summons)
                    .filter(|m| m.kind == Kind::Vex && distance(m.pose.pos, mob.pose.pos) <= 256.)
                    .take(8)
                    .count();
                random.next_bounded(8) + 1 > vexes as i32
            };
            if summon {
                SUMMON
            } else if fangs == 0 {
                FANGS
            } else {
                0
            }
        } else if wololo == 0 && self.sim.clock.rules().mob_griefing {
            let mut bounds = mob.body(mob.pose.pos);
            bounds.min[1] -= 4.;
            bounds.max[1] += 4.;
            let sheep = self
                .nearby(mob.pose.chunk())
                .filter(|m| {
                    m.kind == Kind::Sheep
                        && m.wool_color == 11
                        && m.pose.pos[1] < bounds.max[1]
                        && m.pose.pos[1] + m.dimensions()[1] > bounds.min[1]
                        && distance(m.pose.pos, mob.pose.pos) <= 256.
                        && self.visible(mob, m.eyes())
                })
                .map(|m| m.id)
                .collect::<Vec<_>>();
            if sheep.is_empty() {
                0
            } else {
                mob.brain.casting.sheep =
                    Some(sheep[random.next_bounded(sheep.len() as i32) as usize]);
                WOLOLO
            }
        } else {
            0
        };
        mob.brain.random = random.state().seed;
        let (ticks, interval, sound) = match next {
            SUMMON => (100, 340, "minecraft:entity.evoker.prepare_summon"),
            FANGS => (40, 100, "minecraft:entity.evoker.prepare_attack"),
            WOLOLO => (60, 140, "minecraft:entity.evoker.prepare_wololo"),
            _ => return,
        };
        let casting = &mut mob.brain.casting;
        casting.spell = next;
        casting.ticks = ticks;
        casting.warmup = if next == WOLOLO { 20 } else { 10 };
        casting.cooldown[usize::from(next - 1)] = interval;
        self.sim.play_sound(sound, 5, mob.pose.pos, 1., 1.);
    }

    pub(super) fn approve(&self, mob: &Mob, chunks: &Chunks) -> bool {
        let Some(handler) = &self.sim.spell_events else {
            return true;
        };
        let Some(owner) = self.sim.owner.upgrade() else {
            return false;
        };
        let Some(chunk) = chunks
            .get(&mob.pose.chunk())
            .filter(|c| c.editable && !c.copied)
        else {
            return false;
        };
        let spell = match mob.brain.casting.spell {
            SUMMON => "SUMMON_VEX",
            FANGS => "FANGS",
            WOLOLO => "WOLOLO",
            4 => "DISAPPEAR",
            5 => "BLINDNESS",
            _ => return false,
        };
        let chunk = chunk.chunk.read().unwrap().clone();
        handler(events::SpellEvent {
            entity: mob.id,
            mob: crate::play::HitMob {
                kind: mob.kind.id(),
                uuid: mob.uuid,
                pose: mob.pose,
                health: mob.health,
            },
            spell,
            chunk,
            owner,
        })
    }

    fn summon(&mut self, mob: &mut Mob, chunks: &Chunks) -> io::Result<()> {
        let mut random = mob.brain.rng();
        let [x, y, z] = mob.pose.pos.map(|n| n.floor() as i32);
        for _ in 0..3 {
            let a = x - 2 + random.next_bounded(5);
            let c = z - 2 + random.next_bounded(5);
            let life = 20 * (30 + random.next_bounded(90));
            let key = ChunkPos::new(a >> 4, c >> 4);
            let Some(chunk) = chunks
                .get(&key)
                .filter(|ch| ch.editable && !ch.copied && self.live.owns(key))
            else {
                continue;
            };
            let pos = [f64::from(a) + 0.5, f64::from(y + 1), f64::from(c) + 0.5];
            let mut vex = self.sim.spawn(Kind::Vex, pos, false)?;
            vex.brain.vex.origin = Some([a, y + 1, c]);
            vex.brain.vex.life = Some(life);
            vex.brain.vex.owner = Some(mob.uuid);
            if self
                .sim
                .approve_creature(&vex, events::CreatureSpawnReason::Spell, || {
                    chunk.chunk.read().unwrap().clone()
                })
            {
                self.summons.push(vex);
            }
        }
        mob.brain.random = random.state().seed;
        Ok(())
    }
}
