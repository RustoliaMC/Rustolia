//! MoveToBlockGoal's expanding rings. Use the terrain already in this
//! simulation so a search never reads across an ownership boundary.
use super::super::powder;
use super::*;
use crate::drops::GroundItem;
use crate::mobs::{Kind, Target};
use crate::play::world::{farming::precipitation::with_level_random, ground};
use crate::player_data::Item;

type Point = [f64; 3];
type Goal = Option<(Point, Point)>;

fn sq(a: Point, b: Point) -> f64 {
    let [x, y, z] = std::array::from_fn(|i| a[i] - b[i]);
    x * x + y * y + z * z
}

fn near_rabbit(
    pos: Point,
    players: &[Target],
    groups: &[(ChunkPos, Arc<Vec<Mob>>)],
    sim: &Simulation,
    block: &dyn Fn(i32, i32, i32) -> Option<u32>,
) -> Option<Point> {
    let mut best = None;
    let mut offer = |rank: u8, radius: f64, other: Point, eye: f64| {
        let d = sq(pos, other);
        if d >= radius * radius
            || (other[1] - pos[1]).abs() > 4.
            || best.is_some_and(|(r, b, _)| (r, b) <= (rank, d))
        {
            return;
        }
        let mut a = pos;
        a[1] += 0.5;
        if crate::targeting::clear_path(&sim.registry, a, [other[0], eye, other[2]], |[x, y, z]| {
            block(x, y, z)
        }) == Some(true)
        {
            best = Some((rank, d, other));
        }
    };
    for player in players.iter().filter(|p| p.vulnerable) {
        offer(0, 8., player.pos, player.eye)
    }
    for other in groups
        .iter()
        .flat_map(|(_, group)| group.iter())
        .filter(|m| m.health > 0.)
    {
        if other.kind == Kind::Wolf {
            offer(1, 10., other.pose.pos, other.eyes()[1]);
        } else if other.kind.hostile() {
            offer(2, 4., other.pose.pos, other.eyes()[1]);
        }
    }
    best.map(|(_, _, pos)| pos)
}

fn search(start: Pos, radius: i32, mut valid: impl FnMut(Pos) -> bool) -> Option<Pos> {
    let [x, y, z] = start;
    let next = |d: i32| if d > 0 { -d } else { 1 - d };
    for dy in [0, 1, -1] {
        for r in 0..radius {
            let mut dx = 0i32;
            while dx <= r {
                let mut dz = if dx.abs() < r { r } else { 0 };
                while dz <= r {
                    let point = [x + dx, y + dy, z + dz];
                    if valid(point) {
                        return Some(point);
                    }
                    dz = next(dz);
                }
                dx = next(dx);
            }
        }
    }
    None
}

impl Batch {
    pub(in crate::play::world::mobs) fn berries(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        mob: &mut Mob,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        ground: &ground::Ground,
        drops: &mut Vec<GroundItem>,
    ) -> io::Result<Goal> {
        let Some(fox) = mob.fox.as_mut() else {
            return Ok(None);
        };
        let ripe = |[x, y, z]: Pos| {
            block(x, y, z)
                .and_then(|id| sim.registry.block_state(id))
                .is_some_and(|s| match s.name.as_str() {
                    "minecraft:sweet_berry_bush" => {
                        s.pairs().any(|p| matches!(p, ("age", "2" | "3")))
                    }
                    "minecraft:cave_vines" | "minecraft:cave_vines_plant" => {
                        s.pairs().any(|p| p == ("berries", "true"))
                    }
                    _ => false,
                })
        };
        let mut random = mob.brain.rng();
        if fox.bush.is_none() && (mob.ticks <= 1 || mob.ticks.wrapping_add(mob.id) & 1 == 0) {
            if fox.bush_delay > 0 {
                fox.bush_delay -= 1;
            } else {
                fox.bush_delay = (201 + random.next_bounded(200)) / 2;
                let [x, y, z] = mob.pose.pos.map(|v| v.floor() as i32);
                fox.bush = search([x, y - 1, z], 12, ripe);
                if fox.bush.is_some() {
                    let stay = 1200 + random.next_bounded(1200);
                    random.next_bounded(stay);
                    fox.bush_ticks = 0;
                    fox.harvest = 0;
                    fox.flags &= !1;
                }
                mob.brain.random = random.state().seed;
            }
        }
        let Some(at @ [x, y, z]) = fox.bush else {
            return Ok(None);
        };
        fox.bush_ticks += 1;
        if fox.bush_ticks > 1200 || !ripe(at) {
            fox.bush = None;
            return Ok(None);
        }
        let [cx, cy, cz] = at.map(|v| f64::from(v) + 0.5);
        let target = [cx, cy + 1., cz];
        if sq(mob.pose.pos, target) >= 4. {
            if random.next_float() < 0.05 && !mob.silent {
                sim.play_sound("minecraft:entity.fox.sniff", 6, mob.pose.pos, 1., 1.);
            }
            mob.brain.random = random.state().seed;
            return Ok(Some((target, target)));
        }
        if fox.harvest < 40 {
            fox.harvest += 1;
            return Ok(Some((target, target)));
        }
        if !sim.clock.rules().mob_griefing {
            return Ok(Some((target, target)));
        }
        let key = ChunkPos::new(x >> 4, z >> 4);
        let Some(loaded) = chunks
            .get(&key)
            .filter(|c| c.editable && !c.copied && c.writing.strong_count() == 0)
        else {
            return Ok(None);
        };
        let data = self
            .staged
            .get(&key)
            .cloned()
            .unwrap_or_else(|| loaded.chunk.read().unwrap().clone());
        let Some(old) = data.block(x, y, z) else {
            return Ok(None);
        };
        let Some(effect) = sim.registry.block_id(old) else {
            return Ok(None);
        };
        let vine =
            *old.name() == "minecraft:cave_vines" || *old.name() == "minecraft:cave_vines_plant";
        let replacement = if vine && old.property("berries").is_some_and(|v| *v == "true") {
            old.clone().with_property("berries", "false")
        } else if *old.name() == "minecraft:sweet_berry_bush"
            && old.property("age").is_some_and(|v| *v == "2" || *v == "3")
        {
            old.clone().with_property("age", "1")
        } else {
            fox.bush = None;
            return Ok(None);
        };
        if let Some(hook) = &sim.entity_change_block_events {
            let Some(owner) = sim.owner.upgrade().filter(|o| o.owns(key)) else {
                return Ok(None);
            };
            if !hook(crate::play::EntityChangeBlockEvent {
                source: powder::source(mob),
                default_cancelled: false,
                pos: at,
                old: old.clone(),
                new: replacement.clone(),
                chunk: data.clone(),
                owner,
            }) {
                return Ok(Some((target, target)));
            }
        }
        let (item, count) = if vine {
            ("minecraft:glow_berries", 1)
        } else {
            let bonus = u8::from(old.property("age").is_some_and(|v| *v == "3"));
            let mut count = 1 + bonus + with_level_random(|rng| Ok(rng.next_bounded(2) as u8))?;
            if mob.mouth.is_none() {
                mob.mouth = Some(Box::new(Item::new("minecraft:sweet_berries", 1)?));
                count -= 1;
            }
            ("minecraft:sweet_berries", count)
        };
        if count > 0 && sim.clock.rules().block_drops {
            drops.extend(ground.prepare(
                chunks,
                ground::Source::Block(at),
                vec![Item::new(item, count)?],
            )?);
        }
        if vine {
            let pitch = with_level_random(|rng| Ok(0.8 + 0.4 * rng.next_float()))?;
            sim.play_sound(
                "minecraft:block.cave_vines.pick_berries",
                4,
                [cx, cy, cz],
                1.,
                pitch,
            );
        } else if !mob.silent {
            sim.play_sound(
                "minecraft:block.sweet_berry_bush.pick_berries",
                6,
                mob.pose.pos,
                1.,
                1.,
            );
        }
        let stage = Arc::make_mut(self.staged.entry(key).or_insert(data));
        let old = stage
            .set_block(x, y, z, replacement.clone())
            .map_err(io::Error::other)?;
        self.edits.push(Edit {
            meal: Meal {
                pos: at,
                effect,
                replacement,
            },
            old,
            revision: stage.block_revision(),
            actor: Some(mob.contact_entity()),
        });
        mob.fox.as_mut().unwrap().bush = None;
        mob.brain.path.clear();
        mob.brain.target = None;
        Ok(None)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Keep owner-local state and inputs explicit at the simulation call site"
    )]
    pub(in crate::play::world::mobs) fn rabbit_goal(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        mob: &mut Mob,
        players: &[Target],
        groups: &[(ChunkPos, Arc<Vec<Mob>>)],
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        goal: Goal,
    ) -> io::Result<Goal> {
        let mut random = mob.brain.rng();
        if mob.rabbit.carrot_ticks > 0 {
            mob.rabbit.carrot_ticks = (mob.rabbit.carrot_ticks - random.next_bounded(3)).max(0);
            mob.brain.random = random.state().seed;
        }
        if mob.brain.tempted.is_some()
            || mob.brain.mate.is_some()
            || mob.brain.panic > 0
            || mob.hurt_ticks == 9
            || mob.rabbit.variant == 99
        {
            mob.brain.avoid_target = None;
            mob.brain.avoiding = false;
            mob.rabbit.crop = None;
            return Ok(goal);
        }
        let select = mob.ticks <= 1 || mob.ticks.wrapping_add(mob.id) & 1 == 0;
        if select {
            mob.brain.avoid_target = near_rabbit(mob.pose.pos, players, groups, sim, block);
        }
        if mob.brain.avoiding || mob.brain.avoid_target.is_some() || !sim.clock.rules().mob_griefing
        {
            mob.rabbit.crop = None;
            return Ok(None);
        }
        if select && mob.rabbit.crop.is_none() {
            if mob.rabbit.raid_delay > 0 {
                mob.rabbit.raid_delay -= 1;
            } else {
                mob.rabbit.raid_delay = (201 + random.next_bounded(200)) / 2;
                if mob.rabbit.carrot_ticks <= 0 {
                    mob.rabbit.crop =
                        search(mob.pose.pos.map(|n| n.floor() as i32), 16, |[x, y, z]| {
                            block(x, y, z)
                                .and_then(|id| sim.registry.block_state(id))
                                .is_some_and(|s| {
                                    s.name == "minecraft:carrots"
                                        && s.pairs().any(|p| p == ("age", "7"))
                                })
                                && block(x, y - 1, z)
                                    .and_then(|id| sim.registry.block_state(id))
                                    .is_some_and(|s| s.name == "minecraft:farmland")
                        });
                }
                if mob.rabbit.crop.is_some() {
                    let bound = 1200 + random.next_bounded(1200);
                    random.next_bounded(bound);
                    mob.rabbit.try_ticks = 0;
                }
                mob.brain.random = random.state().seed;
            }
        }
        let Some(at @ [x, y, z]) = mob.rabbit.crop else {
            return Ok(None);
        };
        let target = at.map(|n| f64::from(n) + 0.5);
        mob.rabbit.try_ticks += 1;
        if mob.rabbit.try_ticks > 1200
            || block(x, y, z)
                .and_then(|id| sim.registry.block_state(id))
                .is_none_or(|s| s.name != "minecraft:carrots")
        {
            mob.rabbit.crop = None;
            return Ok(None);
        }
        if sq(mob.pose.pos, target) >= 1. {
            return Ok(Some((target, target)));
        }
        let key = ChunkPos::new(x >> 4, z >> 4);
        let Some(loaded) = chunks
            .get(&key)
            .filter(|c| c.editable && !c.copied && c.writing.strong_count() == 0)
        else {
            return Ok(None);
        };
        let data = self
            .staged
            .get(&key)
            .cloned()
            .unwrap_or_else(|| loaded.chunk.read().unwrap().clone());
        if let Some(old) = data
            .block(x, y, z)
            .filter(|s| *s.name() == "minecraft:carrots")
            && let Some(age) = old
                .property("age")
                .and_then(|a| a.to_string_lossy().parse::<u8>().ok())
                .filter(|a| *a <= 7)
            && let Some(effect) = sim.registry.block_id(old)
        {
            let replacement = if age == 0 {
                BlockState::new("minecraft:air")
            } else {
                old.clone().with_property("age", (age - 1).to_string())
            };
            if let Some(hook) = &sim.entity_change_block_events {
                let Some(owner) = sim.owner.upgrade().filter(|o| o.owns(key)) else {
                    return Ok(None);
                };
                if !hook(crate::play::EntityChangeBlockEvent {
                    source: powder::source(mob),
                    default_cancelled: false,
                    pos: at,
                    old: old.clone(),
                    new: replacement.clone(),
                    chunk: data.clone(),
                    owner,
                }) {
                    return Ok(None);
                }
            }
            let stage = Arc::make_mut(self.staged.entry(key).or_insert(data));
            let old = stage
                .set_block(x, y, z, replacement.clone())
                .map_err(io::Error::other)?;
            self.edits.push(Edit {
                meal: Meal {
                    pos: at,
                    effect,
                    replacement,
                },
                old,
                revision: stage.block_revision(),
                actor: Some(mob.contact_entity()),
            });
            mob.rabbit.carrot_ticks = 40;
        }
        mob.rabbit.crop = None;
        mob.rabbit.raid_delay = 10;
        mob.brain.path.clear();
        mob.brain.target = None;
        Ok(None)
    }
}
