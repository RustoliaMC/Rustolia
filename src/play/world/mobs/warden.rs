//! WardenAi: exposure to a vibration is independent of visibility. Seek
//! the disturbance first, then turn sustained anger into an attack target.
use super::*;
use crate::mobs::{Strike, Target, Warden};
use crate::play::{HitMob, operators::format_uuid};
use crate::random::RandomSource;

type Point = [f64; 3];
type Steering = ([f32; 2], bool, Option<Strike>);
const IDLE: Steering = ([0.; 2], false, None);

#[derive(Clone, Copy)]
pub(super) struct Noise {
    origin: Point,
    source: Option<i32>,
    event: &'static str,
    frequency: u8,
}

struct Suspect {
    actor: Target,
    uuid: [u8; 16],
    mob: Option<HitMob>,
    distance: f64,
}

fn hit(m: &Mob) -> HitMob {
    HitMob {
        uuid: m.uuid,
        pose: m.pose,
        health: m.health,
        kind: m.kind.id(),
    }
}
fn cell([x, _, z]: Point) -> ChunkPos {
    ChunkPos::new(x.floor() as i32 >> 4, z.floor() as i32 >> 4)
}
fn distance(a: Point, b: Point) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}
fn in_range(a: Point, b: Point, xz: f64, y: f64) -> bool {
    (a[1] - b[1]).abs() < y && (a[0] - b[0]).hypot(a[2] - b[2]) < xz
}

fn sniff_target(targets: &[Suspect]) -> Option<&Suspect> {
    targets
        .iter()
        .filter(|t| t.distance < 24. * 24.)
        .min_by(|a, b| {
            a.mob
                .is_some()
                .cmp(&b.mob.is_some())
                .then_with(|| a.distance.total_cmp(&b.distance))
        })
}

fn active<'a>(w: &Warden, targets: &'a [Suspect]) -> Option<&'a Suspect> {
    targets
        .iter()
        .filter(|t| w.anger_at(t.uuid) > 0)
        .max_by_key(|t| {
            let anger = w.anger_at(t.uuid);
            (anger >= 80, t.mob.is_none(), anger)
        })
}

impl Simulation {
    // Block and projectile callbacks can run inside a larger mob operation.
    // Do not acquire the entity state lock here or modify its published groups.
    pub(in crate::play::world) fn warden_vibration(
        &self,
        chunks: &Chunks,
        origin: Point,
        event: &'static str,
        player: Option<i32>,
    ) {
        let key = cell(origin);
        if !chunks.contains_key(&key) {
            return;
        }
        let frequency = circuit::frequency(event);
        if frequency == 0
            && !matches!(
                event,
                "minecraft:shriek" | "minecraft:sculk_sensor_tendrils_clicking"
            )
        {
            return;
        }
        let mut signals = self.warden_signals.lock().unwrap();
        let local = signals.entry(key).or_default();
        if local.len() < 256 {
            local.push(Noise {
                origin,
                source: player,
                event,
                frequency,
            });
        }
    }

    pub(super) fn warden_signals(&self, chunks: &Chunks) -> Vec<Noise> {
        let mut pending = self.warden_signals.lock().unwrap();
        if pending.is_empty() {
            return Vec::new();
        }
        let keys: Vec<_> = pending
            .keys()
            .copied()
            .filter(|k| chunks.contains_key(k))
            .collect();
        keys.into_iter()
            .filter_map(|k| pending.remove(&k))
            .flatten()
            .collect()
    }

    fn suspects(
        &self,
        mob: &Mob,
        live: &TickWorld,
        players: &[Target],
        groups: &[(ChunkPos, Arc<Vec<Mob>>)],
    ) -> Vec<Suspect> {
        let origin = mob.pose.pos;
        let teams = self.clock.teams();
        let team = teams.by_member(&format_uuid(mob.uuid));
        let friendly = |name: &str| {
            team.is_some_and(|a| teams.by_member(name).is_some_and(|b| std::ptr::eq(a, b)))
        };
        let border = self.border.at(self.clock.game_time());
        let inside = |[x, _, z]: Point| {
            (x - border.center_x).abs() < border.size * 0.5
                && (z - border.center_z).abs() < border.size * 0.5
        };
        let mut result = Vec::new();
        for &actor in players {
            let d = distance(actor.pos, origin);
            if !actor.vulnerable || d > 900. || !inside(actor.pos) {
                continue;
            }
            let Some(uuid) = self.players.shot_player(actor.id, live) else {
                continue;
            };
            if team.is_some()
                && self
                    .players
                    .mob_target_name(actor.id)
                    .is_none_or(|name| friendly(&name))
            {
                continue;
            }
            result.push(Suspect {
                actor,
                uuid,
                mob: None,
                distance: d,
            });
        }
        let pos = mob.pose.chunk();
        for (key, group) in groups {
            if key.x.abs_diff(pos.x) > 2 || key.z.abs_diff(pos.z) > 2 || !live.owns(*key) {
                continue;
            }
            for m in group.iter() {
                if m.health <= 0. || m.kind == Kind::Warden {
                    continue;
                }
                let d = distance(m.pose.pos, origin);
                if d > 900.
                    || !inside(m.pose.pos)
                    || (team.is_some() && friendly(&format_uuid(m.uuid)))
                {
                    continue;
                }
                let actor = Target {
                    id: m.id,
                    pos: m.pose.pos,
                    eye: m.eyes()[1],
                    body: m.body(m.pose.pos),
                    vulnerable: true,
                    lures: 0,
                    tempt_range: 0.,
                };
                result.push(Suspect {
                    actor,
                    uuid: m.uuid,
                    mob: Some(hit(m)),
                    distance: d,
                });
            }
        }
        result
    }

    fn annoy(
        &self,
        chunks: &Chunks,
        mob: &Mob,
        w: &mut Warden,
        target: &Suspect,
        amount: i32,
        listen: bool,
    ) {
        let old = w.anger_at(target.uuid);
        let mut new = (old + amount).min(150);
        if let Some(callback) = &self.warden_anger {
            let Some(owner) = self.owner.upgrade() else {
                return;
            };
            let Some(loaded) = chunks.get(&mob.pose.chunk()) else {
                return;
            };
            let chunk = loaded.chunk.read().unwrap().clone();
            let Some(value) = callback(events::WardenAngerEvent {
                entity: mob.id,
                mob: hit(mob),
                target: target.actor.id,
                target_mob: target.mob.clone(),
                old,
                new,
                chunk,
                owner,
            }) else {
                return;
            };
            new = value;
        }
        w.set_anger(target.uuid, new);
        if listen && w.pose != 11 {
            self.play_sound(
                if new >= 40 {
                    "minecraft:entity.warden.listening_angry"
                } else {
                    "minecraft:entity.warden.listening"
                },
                5,
                mob.pose.pos,
                5.,
                1.,
            );
        }
    }

    fn hear(
        &self,
        chunks: &Chunks,
        mob: &Mob,
        w: &mut Warden,
        targets: &[Suspect],
        noises: &[Noise],
    ) {
        let ear = mob.eyes();
        let destination = Some((mob.id, (ear[1] - mob.pose.pos[1]) as f32));
        if let Some(mut signal) = w.signal.take() {
            if signal.resume {
                self.vibration_particle(
                    signal.point,
                    signal.distance,
                    ear,
                    destination,
                    signal.delay,
                );
                signal.resume = false;
            }
            if signal.delay > 1 {
                signal.delay -= 1;
                w.signal = Some(signal);
                return;
            }
            let mut point = signal.point;
            let source = signal.source;
            let projectile = signal.projectile;
            w.event(0);
            w.vibration = 40;
            self.play_sound(
                "minecraft:entity.warden.tendril_clicks",
                5,
                mob.pose.pos,
                5.,
                1.,
            );
            if let Some(t) = targets.iter().find(|t| Some(t.uuid) == source) {
                if projectile && w.projectile > 0 {
                    point = t.actor.pos;
                }
                let amount = if projectile && w.projectile == 0 {
                    10
                } else {
                    35
                };
                self.annoy(chunks, mob, w, t, amount, true);
            }
            if projectile {
                w.projectile = 100;
            }
            let suspect = active(w, targets);
            if w.focus.is_none()
                && suspect.is_none_or(|t| {
                    w.anger_at(t.uuid) < 80 && (projectile || Some(t.uuid) == source)
                })
            {
                w.disturbance = Some((point, 100));
                w.sniff = 100;
                w.dig = 1200;
            }
        }
        if w.vibration > 0 {
            return;
        }
        let block = ear.map(|v| v.floor() as i32);
        let selected = noises
            .iter()
            .filter_map(|n| {
                let d = distance(ear, n.origin);
                if d > 256.
                    || n.source == Some(mob.id)
                    || circuit::occluded(chunks, n.origin.map(|v| v.floor() as i32), block)
                {
                    return None;
                }
                let source = n
                    .source
                    .and_then(|id| targets.iter().find(|t| t.actor.id == id).map(|t| t.uuid));
                if n.source.is_some() && source.is_none() {
                    return None;
                }
                Some((d, n, source))
            })
            .min_by(|a, b| {
                a.0.total_cmp(&b.0)
                    .then_with(|| b.1.frequency.cmp(&a.1.frequency))
            });
        if let Some((d, n, source)) = selected {
            let distance = d.sqrt() as f32;
            w.listen(n.event, n.origin, distance, source);
            self.vibration_particle(
                n.origin,
                distance,
                ear,
                destination,
                (distance as i32).max(1),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn warden_ai(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        mob: &mut Mob,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        players: &[Target],
        groups: &[(ChunkPos, Arc<Vec<Mob>>)],
        signals: &[Noise],
        sonic_hits: &mut Vec<Strike>,
    ) -> io::Result<Steering> {
        if mob.ticks.wrapping_add(mob.id) % 120 == 0 {
            self.players.darkness(
                live,
                mob.pose.pos,
                20.,
                Some(&format_uuid(mob.uuid)),
                &self.clock,
            );
        }
        let mut w = mob.warden.take().expect("warden actor");
        w.advance(mob.ticks);
        if w.buried() {
            w.phase -= 1;
            if w.phase <= 0 {
                if w.pose == 14 {
                    w.discard = true;
                } else {
                    w.pose = 0;
                }
            }
            mob.warden = Some(w);
            return Ok(IDLE);
        }
        let targets = self.suspects(mob, live, players, groups);
        let origin = mob.pose.pos;
        self.hear(chunks, mob, &mut w, &targets, signals);
        if mob.damage_sequence != w.hurt {
            w.hurt = mob.damage_sequence;
            if let Some(t) = targets.iter().find(|t| Some(t.actor.id) == mob.attacker) {
                self.annoy(chunks, mob, &mut w, t, 100, false);
                if mob.damage_projectile.is_none() || t.distance < 25. {
                    w.focus = Some(t.uuid);
                    w.pose = 0;
                }
            }
        }
        if w.touch == 0
            && let Some(t) = targets
                .iter()
                .find(|t| t.actor.body.intersects_entity(&mob.body(origin)))
        {
            self.annoy(chunks, mob, &mut w, t, 35, true);
            w.touch = 20;
        }
        let closest = sniff_target(&targets);
        if w.pose == 12 {
            w.phase -= 1;
            if w.phase <= 0 {
                w.pose = 0;
                if let Some(t) = closest {
                    if in_range(origin, t.actor.pos, 6., 20.) {
                        self.annoy(chunks, mob, &mut w, t, 35, true);
                    }
                    if w.disturbance.is_none()
                        && w.focus.is_none()
                        && active(&w, &targets).is_none_or(|t| w.anger_at(t.uuid) < 80)
                    {
                        w.disturbance = Some((t.actor.pos, 100));
                        w.sniff = 100;
                        w.dig = 1200;
                    }
                }
            }
        }
        // AngerManagement ranks angry players before other angry suspects,
        // then compares the amount. Track unloaded suspects by UUID only.
        let best = active(&w, &targets);
        w.anger = best.map_or(0, |t| w.anger_at(t.uuid));
        if w.pose == 11 {
            w.phase -= 1;
            if w.phase == 59 {
                self.play_sound("minecraft:entity.warden.roar", 5, origin, 3., 1.)
            }
            if w.phase <= 0 {
                w.pose = 0;
                w.sonic = 200;
            }
        }
        let mut prey = None;
        if let Some(target) = best.filter(|t| w.anger_at(t.uuid) >= 80) {
            w.dig = 1200;
            if w.focus != Some(target.uuid) {
                w.focus = Some(target.uuid);
                w.pose = 11;
                w.phase = 84;
                w.charging = 0;
                self.annoy(chunks, mob, &mut w, target, 20, false);
            }
            if w.pose == 0 {
                prey = Some(target.actor);
                let range = in_range(origin, target.actor.pos, 15., 20.);
                if w.charging > 0 {
                    w.charging -= 1;
                    if w.charging == 26 && range {
                        self.sonic_boom(mob, target.actor, sonic_hits);
                    }
                    if w.charging == 0 {
                        w.sonic = 40;
                    }
                } else if range && w.sonic == 0 {
                    w.charging = 60;
                    w.event(2);
                    self.play_sound("minecraft:entity.warden.sonic_charge", 5, origin, 3., 1.);
                }
            } else {
                mob.face_player(target.actor, true);
            }
        } else {
            w.focus = None;
            w.charging = 0;
            // Dig.checkExtraStartConditions also accepts a warden in water
            // or lava, where it is never on the ground.
            let liquid = mob.brain.in_lava || mob.brain.eyes_in_water;
            if w.dig == 0 && !mob.persistent && (mob.pose.grounded || liquid) {
                w.pose = 14;
                w.phase = 100;
                self.play_sound("minecraft:entity.warden.dig", 5, origin, 5., 1.);
            } else if w.sniff == 0 && w.pose == 0 && w.disturbance.is_none() && closest.is_some() {
                w.pose = 12;
                w.phase = 84;
                let mut random = mob.brain.rng();
                w.sniff = 100 + random.next_bounded(101);
                mob.brain.random = random.state().seed;
                self.play_sound("minecraft:entity.warden.sniff", 5, origin, 5., 1.);
            }
        }
        let station = w.pose != 0 || w.charging > 0;
        let goal = w.disturbance.map(|(p, _)| (p, p));
        mob.brain.prey = prey.map(|p| p.id);
        mob.warden = Some(w);
        if station {
            return Ok(IDLE);
        }
        let step = mob.steer(&self.registry, block, prey.as_slice(), goal);
        if step.2.is_some() {
            let w = mob.warden.as_mut().unwrap();
            w.event(1);
            w.sonic = 40;
        }
        Ok(step)
    }
}

#[test]
fn sniff_prefers_a_player_and_unrelated_noise_does_not_replace_a_suspect() -> io::Result<()> {
    alerts::with_owner(|sim, _, chunks, _| {
        let mob = sim.spawn(Kind::Warden, [40., 64., 40.], false)?;
        let cow = sim.spawn(Kind::Cow, [41., 64., 40.], false)?;
        let targets = [
            Suspect {
                actor: illagers::target(&cow),
                uuid: cow.uuid,
                mob: Some(hit(&cow)),
                distance: 1.,
            },
            Suspect {
                actor: illagers::target(&mob),
                uuid: [5; 16],
                mob: None,
                distance: 49.,
            },
        ];
        assert_eq!(sniff_target(&targets).unwrap().uuid, [5; 16]);
        let mut w = Warden::default();
        w.set_anger(cow.uuid, 45);
        w.disturbance = Some((cow.pose.pos, 72));
        w.listen("minecraft:step", mob.pose.pos, 1., None);
        sim.hear(chunks, &mob, &mut w, &targets, &[]);
        assert_eq!(w.disturbance, Some((cow.pose.pos, 72)));
        assert_eq!(w.vibration, 40);
        Ok(())
    })
}
