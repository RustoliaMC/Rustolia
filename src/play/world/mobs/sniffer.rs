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
