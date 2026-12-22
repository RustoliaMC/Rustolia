//! Canvas plans a spread away from region ticks and schedules one command
//! teleport on each selected entity. No player or region lock spans a search.
use super::{Roster, Session, World, allowed, mailbox, targets, team, time};
use crate::canvas_runtime::util::FasterRandomSource;
use crate::chunk::ChunkData;
use crate::commands::Spread;
use crate::nbt::Tag;
use crate::random::RandomSource;
use crate::region::ChunkPos;
use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use team::{Arg, Reply, failure};

enum Recipient {
    Player(mpsc::SyncSender<mailbox::Request>),
    Entity(
        Box<crate::play::world::WorldAccess>,
        i32,
        [u8; 16],
        [f32; 2],
    ),
}
type Target = (usize, Recipient);
type Point = [f64; 2];

fn roll_position(random: &mut FasterRandomSource, low: Point, high: Point) -> Point {
    std::array::from_fn(|i| {
        if low[i] >= high[i] {
            low[i]
        } else {
            random.next_double() * (high[i] - low[i]) + low[i]
        }
    })
}

struct Plan {
    request: Spread,
    targets: Vec<Target>,
    groups: usize,
    height: i32,
}

pub(super) fn player(
    session: &mut Session<'_>,
    source: &super::execute::Source,
    request: Spread,
) -> io::Result<()> {
    let Some(mounted) = session.worlds.and_then(|worlds| worlds.get(source.level)) else {
        return session.command_reply(failure("Spread dimension is not mounted"));
    };
    let world = mounted.world.clone();
    let selected = source.select(session, &request.target, false);
    let plan = match Plan::prepare(
        session.worlds,
        &world,
        session.time,
        &session.slot.roster,
        selected,
        request,
    ) {
        Ok(plan) => plan,
        Err(reply) => return session.command_reply(reply),
    };
    session.defer_lookup(move |active| plan.run(&world, active))
}

pub(in crate::play) fn console(
    worlds: &crate::play::dimensions::Worlds,
    origin: [f64; 3],
    world: &World,
    time: &time::Time,
    roster: &Roster,
    request: Spread,
) -> io::Result<String> {
    if world.live.on_tick_owner() {
        return Err(io::Error::other("cannot spread players on a tick owner"));
    }
    let deadline = Instant::now() + Duration::from_secs(60);
    let selected = targets::console(worlds, world, roster, origin, &request.target, false);
    match Plan::prepare(Some(worlds), world, time, roster, selected, request) {
        Ok(plan) => plan.run(world, &|| Instant::now() < deadline),
        Err(reply) => reply,
    }
    .console()
}

impl Plan {
    fn prepare(
        worlds: Option<&crate::play::dimensions::Worlds>,
        world: &World,
        time: &time::Time,
        roster: &Roster,
        selected: Vec<targets::Target>,
        request: Spread,
    ) -> Result<Self, Reply> {
        if selected.is_empty() {
            return Err(mailbox::missing_entity());
        }
        let bounds = world.dimension().build_range();
        let height = request.height.unwrap_or(bounds.end);
        if height < bounds.start {
            return Err(team::argument_error(
                "commands.spreadplayers.failed.invalid.height",
                vec![Tag::Int(height), Tag::Int(bounds.start)],
                format!(
                    "Invalid maxHeight {height}; expected higher than world minimum {}",
                    bounds.start
                ),
            ));
        }

        // The Canvas teleport pass assigns a separate position to each
        // unteamed player. Count those positions when allocating as well.
        let mut groups = 0;
        let mut next = || {
            let n = groups;
            groups += 1;
            n
        };
        let teams = time.teams();
        let mut by_team = HashMap::new();
        let mut targets = Vec::with_capacity(selected.len());
        for target in selected {
            let Some(owner) = target.world(worlds, world) else {
                continue;
            };
            let Some(rotation) = target.rotation(owner, roster) else {
                continue;
            };
            let (name, recipient) = if let Some(name) = target.player {
                let Some(inbox) = roster.command_target(&name) else {
                    continue;
                };
                (name, Recipient::Player(inbox))
            } else {
                (
                    crate::play::operators::format_uuid(target.actor.uuid),
                    Recipient::Entity(
                        Box::new(owner.access()),
                        target.actor.id,
                        target.actor.uuid,
                        rotation,
                    ),
                )
            };
            let group = if request.teams
                && let Some(team) = teams.by_member(&name)
            {
                *by_team.entry(team.name.as_str()).or_insert_with(&mut next)
            } else {
                next()
            };
            targets.push((group, recipient));
        }
        if targets.is_empty() {
            return Err(mailbox::missing_entity());
        }
        Ok(Self {
            request,
            targets,
            groups,
            height: height.min(bounds.end),
        })
    }

    fn run(self, world: &World, active: &dyn Fn() -> bool) -> Reply {
        let mut terrain = match Terrain::new(world, self.height) {
            Ok(terrain) => terrain,
            Err(error) => return failure(error.to_string()),
        };
        let mut random = FasterRandomSource::new(getrandom::u64().unwrap_or_default() as i64);
        let low = self
            .request
            .center
            .map(|n| f64::from(n - self.request.range));
        let high = self
            .request
            .center
            .map(|n| f64::from(n + self.request.range));
        let mut roll = || roll_position(&mut random, low, high);
        let mut points: Vec<Point> = (0..self.groups).map(|_| roll()).collect();
        let mut landings = vec![[0.; 3]; self.groups];
        let mut closest = 0.;
        for iteration in 1..=10_000 {
            if !active() {
                return failure("Spread interrupted");
            }
            let mut moved = false;
            closest = f64::from(f32::MAX);
            // The Java pass updates the points in place, in selection order.
            for i in 0..points.len() {
                if !active() {
                    return failure("Spread interrupted");
                }
                let mut p = points[i];
                let mut push = [0.; 2];
                let mut count = 0;
                for (j, other) in points.iter().enumerate() {
                    if i == j {
                        continue;
                    }
                    let dist = distance(p, *other);
                    closest = closest.min(dist);
                    if dist < f64::from(self.request.distance) {
                        count += 1;
                        push[0] += other[0] - p[0];
                        push[1] += other[1] - p[1];
                    }
                }
                if count > 0 {
                    let avg = push.map(|value| value / f64::from(count));
                    let length = distance(avg, [0.; 2]);
                    p = if length > 0. {
                        std::array::from_fn(|i| p[i] - avg[i] / length)
                    } else {
                        roll()
                    };
                    moved = true;
                }
                let bounded = std::array::from_fn(|i| p[i].clamp(low[i], high[i]));
                moved |= p != bounded;
                points[i] = bounded;
            }
            if moved {
                continue;
            }
            for (point, landing) in points.iter_mut().zip(&mut landings) {
                if !active() {
                    return failure("Spread interrupted");
                }
                match terrain.destination(*point) {
                    Ok(Some(pos)) => *landing = pos,
                    Ok(None) => {
                        *point = roll();
                        moved = true;
                    }
                    Err(error) => return failure(error.to_string()),
                }
            }
            if !moved && iteration < 10_000 {
                if !active() {
                    return failure("Spread interrupted");
                }
                return self.send(world, &points, &landings);
            }
        }
        let closest = if closest == f64::from(f32::MAX) {
            0.
        } else {
            closest
        };
        let [x, z] = self.request.center;
        let (noun, plural) = if self.request.teams {
            ("team(s)", "teams")
        } else {
            ("entity/entities", "entities")
        };
        failure(format!(
            "Could not spread {} {noun} around {x:?}, {z:?} (too many {plural} for space - try using spread of at most {closest:.2})",
            self.groups
        ))
    }

    fn send(&self, world: &World, points: &[Point], landings: &[[f64; 3]]) -> Reply {
        let nearest: Vec<f64> = points
            .iter()
            .enumerate()
            .map(|(i, &p)| {
                points
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j != i)
                    .map(|(_, other)| distance(p, *other))
                    .fold(f64::MAX, f64::min)
            })
            .collect();
        let until = Instant::now() + Duration::from_secs(5);
        let mut total = 0.;
        let mut sent = 0;
        for (group, recipient) in &self.targets {
            let pos = landings[*group];
            let queued = match recipient {
                Recipient::Player(inbox) => inbox
                    .try_send(mailbox::Request::Spread {
                        level: world.dimension(),
                        pos,
                        until,
                    })
                    .is_ok(),
                Recipient::Entity(access, id, uuid, rotation) => {
                    inside(world, pos)
                        && access.plugin_entity_teleport_async(
                            *id,
                            *uuid,
                            world.dimension(),
                            crate::auxiliary::EntityPose {
                                pos,
                                rotation: *rotation,
                                ..Default::default()
                            },
                            |_| {},
                        )
                }
            };
            if queued {
                total += nearest[*group];
                sent += 1;
            }
        }
        if sent == 0 {
            return mailbox::missing_entity();
        }
        if sent != self.targets.len() {
            return failure(format!(
                "Queued {sent} of {} spread teleports",
                self.targets.len()
            ));
        }
        let average = if sent < 2 { 0. } else { total / sent as f64 };
        let distance = if average.is_finite() {
            format!("{average:.2}")
        } else {
            "Infinity".to_owned()
        };
        let (key, text) = if self.request.teams {
            (
                "commands.spreadplayers.success.teams",
                "Spread %s team(s) around %s, %s with an average distance of %s block(s) apart",
            )
        } else {
            (
                "commands.spreadplayers.success.entities",
                "Spread %s entity/entities around %s, %s with an average distance of %s block(s) apart",
            )
        };
        let [x, z] = self
            .request
            .center
            .map(|n| Arg(Tag::Float(n.to_bits()), format!("{n:?}")));
        team::translated(
            key,
            text,
            [
                Arg(Tag::Int(self.groups as i32), self.groups.to_string()),
                x,
                z,
                Arg(team::string(&distance), distance),
            ],
        )
    }
}

fn distance(a: Point, b: Point) -> f64 {
    let dx = a[0] - b[0];
    let dz = a[1] - b[1];
    (dx * dx + dz * dz).sqrt()
}

pub(super) fn inside(world: &World, pos: [f64; 3]) -> bool {
    let now = world.time.as_ref().map_or(0, |time| time.game_time());
    let border = world.border_at(now);
    let half = border.size * 0.5;
    allowed(pos)
        && (pos[0] - border.center_x).abs() + 0.3 <= half
        && (pos[2] - border.center_z).abs() + 0.3 <= half
}

struct Terrain<'a> {
    world: &'a World,
    support: HashSet<u32>,
    height: i32,
    chunks: HashMap<ChunkPos, Option<Arc<ChunkData>>>,
}

impl<'a> Terrain<'a> {
    fn new(world: &'a World, height: i32) -> io::Result<Self> {
        let support = world
            .registry
            .as_ref()
            .ok_or_else(|| io::Error::other("Block registry unavailable"))?
            .tag_ids("minecraft:block", "minecraft:entities_can_teleport_to")?
            .ok_or_else(|| io::Error::other("Teleport support tag unavailable"))?
            .into_iter()
            .collect();
        Ok(Self {
            world,
            support,
            height,
            chunks: HashMap::new(),
        })
    }

    fn destination(&mut self, [x, z]: Point) -> io::Result<Option<[f64; 3]>> {
        let (x, z) = (x.floor() + 0.5, z.floor() + 0.5);
        if !inside(self.world, [x, 0., z]) {
            return Ok(None);
        }
        let key = ChunkPos::new((x as i32) >> 4, (z as i32) >> 4);
        if !self.chunks.contains_key(&key) {
            // Do not keep tickets or an unbounded set of generated chunks
            // alive during retries. Multiple columns can share a snapshot.
            if self.chunks.len() == 32 {
                self.chunks.clear();
            }
            self.chunks.insert(key, self.world.spread_chunk(key)?);
        }
        let Some(chunk) = self.chunks[&key].as_ref() else {
            return Ok(None);
        };
        let registry = self.world.registry.as_ref().unwrap();
        let bounds = self.world.dimension().build_range();
        let mut air = 0;
        for y in (bounds.start..=self.height + 1).rev() {
            if y >= bounds.end {
                air += 1;
                continue;
            }
            let Some(block) = chunk.block(x as i32, y, z as i32) else {
                air += 1;
                continue;
            };
            if *block.name() == "minecraft:air" {
                air += 1;
                continue;
            }
            let Some(meta) = registry.chunk_metadata(block) else {
                return Ok(None);
            };
            if meta.is_air {
                air += 1;
                continue;
            }
            // Position.getSpawnY stops at the first surface with two air
            // cells above it, even when that surface turns out to be unsafe.
            if y < self.height && air >= 2 {
                let name = block.name().to_string_lossy();
                let safe = !matches!(name.as_str(), "minecraft:water" | "minecraft:lava")
                    && registry
                        .id("minecraft:block", &name)
                        .is_some_and(|id| self.support.contains(&id));
                return Ok(safe.then_some([x, f64::from(y) + 1.5, z]));
            }
            air = 0;
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spread_rolls_use_canvas_fast_random_and_skip_collapsed_axes() {
        let mut random = FasterRandomSource::new(0);
        let [x, z] = roll_position(&mut random, [0.0, 4.0], [1.0, 4.0]);
        assert_eq!(
            x,
            (0x2a2c_a488_f66f_517e_u64 >> 11) as f64 / (1_u64 << 53) as f64
        );
        assert_eq!(z, 4.0);

        let [x, z] = roll_position(&mut random, [-4.0, 0.0], [-4.0, 1.0]);
        assert_eq!(x, -4.0);
        assert_eq!(
            z,
            (0xccbc_22d7_2e97_c372_u64 >> 11) as f64 / (1_u64 << 53) as f64
        );
        assert_eq!(random.next_long() as u64, 0x404e_64b8_26f4_b9f4);
    }
}
