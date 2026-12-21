//! Sniffer digging goals and their owner-local loot drops.
use super::*;
use crate::entity_animals_variants::sniffer::{Conditions, Event, Sniffer, SnifferAi, State};
use crate::player_data::Item;
use crate::random::RandomSource;

type Pos = [i32; 3];
type Point = [f64; 3];
type Steering = ([f32; 2], bool, Option<crate::mobs::Strike>);

const DIRECTIONS: [(f32, Point); 4] = [
    (0., [0., 0., 1.]),
    (90., [-1., 0., 0.]),
    (180., [0., 0., -1.]),
    (270., [1., 0., 0.]),
];

enum Step {
    Idle,
    Search(Point),
    Hold,
    Drop(Point, Item),
}

fn exposed_diggable(soil: &str, above: &str) -> bool {
    matches!(
        above,
        "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
    ) && matches!(
        soil,
        "minecraft:dirt"
            | "minecraft:grass_block"
            | "minecraft:podzol"
            | "minecraft:coarse_dirt"
            | "minecraft:rooted_dirt"
            | "minecraft:moss_block"
            | "minecraft:pale_moss_block"
            | "minecraft:mud"
            | "minecraft:muddy_mangrove_roots"
    )
}

fn head(pos: Point, forward: Point) -> Point {
    [
        pos[0] + forward[0] * 2.25,
        pos[1] + f64::from(0.2f32),
        pos[2] + forward[2] * 2.25,
    ]
}

fn seed(roll: i32) -> &'static str {
    ["minecraft:torchflower_seeds", "minecraft:pitcher_pod"][roll as usize]
}

fn eligible(adult: bool, griefing: bool, conditions: Conditions) -> bool {
    adult && griefing && conditions.can_sniff()
}

fn state_after_wait(state: State) -> State {
    match state {
        State::Idling => State::Scenting,
        State::Scenting => State::Sniffing,
        State::Sniffing => State::Searching,
        State::Searching => State::Digging,
        State::Digging => State::Rising,
        _ => State::Idling,
    }
}

fn explored(sniffer: &Sniffer, dimension: &str, pos: Pos) -> bool {
    sniffer
        .explored_positions()
        .any(|entry| entry.dimension == dimension && entry.pos == pos)
}

fn reset_path(mob: &mut Mob) {
    mob.brain.path.clear();
    mob.brain.target = None;
}

fn step(
    sim: &Simulation,
    live: &TickWorld,
    block: &dyn Fn(i32, i32, i32) -> Option<u32>,
    mob: &mut Mob,
    interrupted: bool,
) -> io::Result<Step> {
    let Some(sniffer) = mob.sniffer.as_deref() else {
        return Ok(Step::Idle);
    };
    let state = sniffer.state();
    let pos = mob.pose.pos;
    let dimension = sim.dimension.id();
    let conditions = Conditions {
        tempted: mob.brain.tempted.is_some(),
        panicking: interrupted || mob.brain.panic > 0 || mob.hurt_ticks > 0,
        in_water: mob
            .immersion(&sim.registry, block)
            .into_iter()
            .any(|depth| depth > 0.),
        in_love: mob.in_love > 0,
        on_ground: mob.pose.grounded || matches!(state, State::Searching | State::Rising),
        passenger: mob.brain.cart.is_some() || mob.brain.mob_mount.is_some(),
        leashed: mob.leash.is_some(),
    };
    let name = |[x, y, z]: Pos| Some(sim.registry.block_state(block(x, y, z)?)?.name.as_str());
    let border = sim.border.at(sim.clock.game_time()).edges(sim.border.limit);
    let dig = |at: Point| {
        let [x, y, z] = at.map(|v| v.floor() as i32);
        let soil = [x, y - 1, z];
        (live.owns(ChunkPos::new(x >> 4, z >> 4))
            && [x, z].into_iter().zip(border).all(|(v, [min, max])| {
                let center = f64::from(v) + 0.5;
                (min..max).contains(&center)
            })
            && !explored(sniffer, dimension, soil)
            && name(soil)
                .zip(name([x, y, z]))
                .is_some_and(|(soil, air)| exposed_diggable(soil, air)))
        .then_some(soil)
    };
    let face = |pos| {
        DIRECTIONS
            .into_iter()
            .find(|&(_, forward)| dig(head(pos, forward)).is_some())
    };
    let search = || {
        let [x, y, z] = pos.map(|v| v.floor() as i32);
        let mut sites = Vec::new();
        for dx in -6i32..=6 {
            for dz in -6i32..=6 {
                for dy in -3i32..=3 {
                    sites.push((dx * dx + dy * dy + dz * dz, [x + dx, y + dy, z + dz]));
                }
            }
        }
        sites.sort_unstable();
        sites.into_iter().map(|(_, p)| p).find_map(|p| {
            let at = [
                f64::from(p[0]) + 0.5,
                f64::from(p[1]),
                f64::from(p[2]) + 0.5,
            ];
            let [x, y, z] = p;
            let clear = block(x, y, z)
                .and_then(|id| sim.registry.block_metadata(id))
                .is_some_and(|meta| meta.collision.is_empty());
            let supported = block(x, y - 1, z)
                .and_then(|id| sim.registry.block_metadata(id))
                .is_some_and(|meta| meta.blocks_motion);
            (clear
                && supported
                && face(at).is_some()
                && mob.reaches_poi(&sim.registry, block, p, 0))
            .then_some(at)
        })
    };
    let allowed = eligible(!mob.baby(), sim.clock.rules().mob_griefing, conditions);
    let yaw = mob.pose.rotation[0];
    let (sin, cos) = crate::physics::sin_cos_degrees(yaw);
    let dig_head = head(pos, [-f64::from(sin), 0., f64::from(cos)]);
    let soil = dig(dig_head);
    let tick = u64::from(mob.ticks as u32);
    let remaining = mob.brain.repath_delay.saturating_sub(1).max(0);
    let mut events = Vec::new();
    let mut target = None;
    let mut facing = None;
    let mut next = state;
    if !allowed || (state == State::Digging && soil.is_none()) {
        next = State::Idling;
    } else if state == State::Searching {
        if remaining > 0 {
            target = mob.brain.target;
            if let Some(at) = target
                && mob.pose.grounded
                && (at[0] - pos[0]).hypot(at[2] - pos[2]) < 0.8
                && (at[1] - pos[1]).abs() < 0.5
            {
                facing = face(pos).map(|(yaw, _)| yaw);
                if facing.is_some() {
                    next = State::Digging;
                }
            }
        }
        if target.is_none() {
            next = State::Idling;
        }
    } else if remaining == 0 {
        next = state_after_wait(state);
        if next == State::Searching {
            target = search();
            if target.is_none() {
                next = State::Idling;
            }
        }
    }
    let baby = mob.baby();
    let sniffer = mob.sniffer.as_deref_mut().unwrap();
    sniffer.baby = baby;
    // The model schedules one seed event 120 ticks after digging begins.
    if allowed && soil.is_some() && state == State::Digging && remaining == 0 {
        sniffer.tick_effects(
            tick,
            dig_head.map(|v| v.floor() as i32),
            false,
            true,
            &mut events,
        );
    }
    let dropped = events.iter().any(|e| matches!(e, Event::DropLoot { .. }));
    if dropped {
        sniffer.on_digging_complete(true, dimension, soil.unwrap());
    }
    if next != state {
        sniffer.transition_to(next, tick, &mut events);
        reset_path(mob);
        if let Some(yaw) = facing {
            mob.pose.rotation[0] = yaw;
            mob.brain.head_yaw = yaw;
        }
    }
    mob.brain.repath_delay = match (next, state) {
        (State::Idling, State::Rising) => SnifferAi::SNIFF_COOLDOWN_TICKS as i32,
        (State::Idling, previous) if previous != State::Idling => 100,
        (State::Scenting | State::Sniffing, previous) if previous != next => 40,
        (State::Searching, State::Sniffing) => 600,
        (State::Digging, State::Searching) => 120,
        (State::Rising, State::Digging) => 40,
        _ => remaining,
    };
    if !mob.silent {
        for event in events {
            match event {
                Event::Sound(sound) => sim.play_sound(sound.id, 6, pos, sound.volume, sound.pitch),
                Event::DiggingSound => {
                    sim.play_sound("minecraft:entity.sniffer.digging", 6, pos, 1., 1.)
                }
                _ => {}
            }
        }
    }
    if dropped {
        let mut rng = mob.brain.rng();
        let item = Item::new(seed(rng.next_bounded(2)), 1)?;
        mob.brain.random = rng.state().seed;
        return Ok(Step::Drop(dig_head, item));
    }
    Ok(match next {
        State::Searching => target.map_or(Step::Idle, Step::Search),
        State::Scenting | State::Sniffing | State::Digging | State::Rising => Step::Hold,
        _ => Step::Idle,
    })
}

pub(super) fn steer(
    sim: &Simulation,
    live: &TickWorld,
    block: &dyn Fn(i32, i32, i32) -> Option<u32>,
    mob: &mut Mob,
    interrupted: bool,
    mut drop_seed: impl FnMut(Point, Item) -> io::Result<()>,
) -> io::Result<Option<Steering>> {
    if mob.kind != Kind::Sniffer {
        return Ok(None);
    }
    let steering = match step(sim, live, block, mob, interrupted)? {
        Step::Idle => return Ok(None),
        Step::Search(point) => {
            let steering = mob.steer(&sim.registry, block, &[], Some((point, point)));
            mob.brain.target = Some(point);
            steering
        }
        Step::Drop(point, item) => {
            drop_seed(point, item)?;
            ([0.; 2], false, None)
        }
        Step::Hold => ([0.; 2], false, None),
    };
    Ok(Some(steering))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_cycle_and_model_drop_once() {
        let mut state = State::Idling;
        for expected in [
            State::Scenting,
            State::Sniffing,
            State::Searching,
            State::Digging,
            State::Rising,
            State::Idling,
        ] {
            state = state_after_wait(state);
            assert_eq!(state, expected);
        }
        let mut sniffer = Sniffer::default();
        let mut events = Vec::new();
        sniffer.transition_to(State::Digging, 20, &mut events);
        for tick in 139..=141 {
            sniffer.tick_effects(tick, [2, 64, 2], false, true, &mut events);
        }
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, Event::DropLoot { at: [2, 64, 2], .. }))
                .count(),
            1
        );
        assert_eq!(seed(0), "minecraft:torchflower_seeds");
        assert_eq!(seed(1), "minecraft:pitcher_pod");
    }

    #[test]
    fn requires_exposed_soil_and_an_adult() {
        let ready = Conditions {
            on_ground: true,
            ..Conditions::default()
        };
        assert!(eligible(true, true, ready));
        assert!(!eligible(false, true, ready));
        assert!(!eligible(true, false, ready));
        assert!(exposed_diggable(
            "minecraft:pale_moss_block",
            "minecraft:cave_air"
        ));
        assert!(exposed_diggable(
            "minecraft:muddy_mangrove_roots",
            "minecraft:air"
        ));
        assert!(!exposed_diggable("minecraft:farmland", "minecraft:air"));
        assert!(!exposed_diggable("minecraft:dirt", "minecraft:tall_grass"));
    }

    #[test]
    fn completed_sites_stay_explored_until_the_memory_rolls_over() {
        let mut sniffer = Sniffer::default();
        let site = [0, 63, 0];
        sniffer.on_digging_complete(false, "overworld", site);
        assert!(!explored(&sniffer, "overworld", site));
        sniffer.on_digging_complete(true, "overworld", site);
        assert!(explored(&sniffer, "overworld", site));
        assert!(!explored(&sniffer, "nether", site));
        for x in 1..=Sniffer::MAX_EXPLORED as i32 {
            sniffer.on_digging_complete(true, "overworld", [x, 63, 0]);
        }
        assert!(!explored(&sniffer, "overworld", site));
    }
}

/// BreedGoal selects the partner and advances the courtship timer. Resolve
/// egg pairs before the generic birth pass sees the post-travel parents.
#[derive(Default)]
pub(super) struct Eggs(Vec<(i32, i32)>);

impl Eggs {
    pub(super) fn observe(&mut self, mob: &Mob, goal: Option<(Point, Point)>) {
        if mob.kind == Kind::Sniffer
            && mob.brain.love_ticks >= 30
            && let (Some(id), Some((pos, _))) = (mob.brain.mate, goal)
            && (0..3)
                .map(|i| (mob.pose.pos[i] - pos[i]).powi(2))
                .sum::<f64>()
                < 9.
        {
            self.0.push((mob.id, id));
        }
    }

    pub(super) fn finish(
        self,
        sim: &Simulation,
        groups: &mut HashMap<ChunkPos, Vec<Mob>>,
        live: &TickWorld,
        chunks: &Chunks,
        mut drop_egg: impl FnMut(&Mob, Item) -> io::Result<bool>,
    ) -> io::Result<Vec<ground::BreedingReward>> {
        let mut rewards = Vec::new();
        if self.0.is_empty() {
            return Ok(rewards);
        }
        let locations: HashMap<_, _> = groups
            .iter()
            .flat_map(|(&key, group)| {
                group
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| {
                        m.kind == Kind::Sniffer && m.health > 0. && m.age == 0 && m.brain.panic == 0
                    })
                    .map(move |(i, m)| (m.id, (key, i)))
            })
            .collect();
        for (first, second) in self.0 {
            let (Some(&(a, i)), Some(&(b, j))) = (locations.get(&first), locations.get(&second))
            else {
                continue;
            };
            let parent = &groups[&a][i];
            let partner = &groups[&b][j];
            if parent.in_love <= 0 || partner.in_love <= 0 {
                continue;
            }
            let breeder = [parent.love_cause, partner.love_cause]
                .into_iter()
                .flatten()
                .find_map(|uuid| {
                    let player = sim.players.get(uuid)?;
                    (!player.is_retired() && player.attached_chunk().is_some())
                        .then_some((uuid, player))
                });
            let mut random = parent.brain.rng();
            let xp = random.next_bounded(7) + 1;
            let experience = if let Some(handler) = &sim.fertilize_events {
                let snapshot = |m: &Mob| events::HitMob {
                    uuid: m.uuid,
                    kind: m.kind.id(),
                    health: m.health,
                    pose: m.pose,
                };
                handler(events::FertilizeEvent {
                    parent: snapshot(parent),
                    partner: snapshot(partner),
                    parent_id: first,
                    partner_id: second,
                    breeder: breeder.as_ref().map(|(uuid, _)| *uuid),
                    food: parent.brain.breed_item.as_deref().cloned(),
                    experience: xp,
                    chunks: [a, b]
                        .into_iter()
                        .map(|key| (key, chunks[&key].chunk.read().unwrap().clone()))
                        .collect(),
                    owner: sim
                        .owner
                        .upgrade()
                        .ok_or_else(|| invalid("missing breeding owner"))?,
                })
            } else {
                Some(xp)
            };
            if let Some(value) = experience {
                if let Some((uuid, player)) = &breeder
                    && player.attached_chunk().is_some_and(|p| live.owns(p))
                    && let Ok(id) = i32::try_from(player.id())
                {
                    sim.players.credit_breeding(id, *uuid, parent.kind.id());
                }
                if value > 0 && sim.clock.rules().mob_drops {
                    rewards.push(ground::BreedingReward {
                        pos: parent.pose.pos,
                        value,
                        child: parent.uuid,
                        breeder: breeder.map(|(uuid, _)| uuid),
                    });
                }
                if drop_egg(parent, Item::new("minecraft:sniffer_egg", 1)?)? && !parent.silent {
                    let pitch = (random.next_float() - random.next_float()) * 0.2 + 0.5;
                    sim.play_sound(
                        "minecraft:block.sniffer_egg.plop",
                        6,
                        parent.pose.pos,
                        1.,
                        pitch,
                    );
                }
                let brain = &mut groups.get_mut(&a).unwrap()[i].brain;
                brain.heart_sequence = brain.heart_sequence.wrapping_add(1);
            }
            groups.get_mut(&a).unwrap()[i].brain.random = random.state().seed;
            for (key, index) in [(a, i), (b, j)] {
                let mob = &mut groups.get_mut(&key).unwrap()[index];
                if experience.is_some() {
                    mob.age = 6000;
                }
                mob.reset_love();
                mob.brain.mate = None;
                mob.brain.love_ticks = 0;
                mob.brain.look_target = None;
                reset_path(mob);
            }
        }
        Ok(rewards)
    }
}

#[test]
fn sniffer_breeding_lays_one_egg_with_xp_and_two_cooldowns() -> io::Result<()> {
    alerts::with_owner(|sim, live, chunks, key| {
        let mut parents = Vec::new();
        for x in [40., 41.] {
            let mut mob = sim.spawn(Kind::Sniffer, [x, 64., 40.], false)?;
            assert!(mob.feed([1; 16]));
            mob.brain.love_ticks = 29;
            parents.push(mob);
        }
        let snapshot = [(key, Arc::new(parents.clone()))];
        let mut mates = breeding::Mates::collect(&snapshot, live);
        let mut eggs = Eggs::default();
        for parent in &mut parents {
            let goal = mates.approach(parent);
            eggs.observe(parent, goal);
        }
        let mut groups = HashMap::from([(key, parents)]);
        let mut items = Vec::new();
        let xp = eggs.finish(sim, &mut groups, live, chunks, |_, item| {
            items.push(item);
            Ok(true)
        })?;
        assert_eq!(items, [Item::new("sniffer_egg", 1)?]);
        assert_eq!(xp.len(), 1);
        assert!((1..=7).contains(&xp[0].value));
        let terrain = HashMap::from([(key, chunks[&key].chunk.read().unwrap().clone())]);
        assert!(mates.finish(sim, &mut groups, &terrain, live)?.is_empty());
        assert_eq!(groups[&key].len(), 2);
        assert!(
            groups[&key]
                .iter()
                .all(|m| m.age == 6000 && m.in_love == 0 && m.brain.mate.is_none())
        );
        Ok(())
    })
}
