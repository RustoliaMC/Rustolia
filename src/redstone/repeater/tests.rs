use super::*;
use crate::chunk_wire::ChunkIds;
use crate::redstone::chain::{Action, Effect};
use crate::redstone::tests::{byte, diode_trace, id, schedule};
use crate::registry::VANILLA_SNAPSHOT;

const AT: Pos = [3, 64, 5];

struct Grid<'a> {
    registry: &'a RegistrySnapshot,
    air: u32,
    below: u32,
    sides: [u32; 4],
    flags: u8,
}

impl Grid<'_> {
    fn load(&mut self, data: &mut &[u8]) {
        self.flags = byte(data);
        self.sides = std::array::from_fn(|_| id(data));
    }

    fn with<R>(&self, center: u32, inspect: impl FnOnce(&Signals<'_>) -> R) -> R {
        let read = |p| {
            if p == AT {
                return Some(center);
            }
            if p == offset(AT, 0) {
                return Some(self.below);
            }
            Some(
                (2..6)
                    .find(|&d| offset(AT, d) == p)
                    .map_or(self.air, |d| self.sides[d - 2]),
            )
        };
        inspect(&Signals {
            analog: &|_| Some(0),
            registry: self.registry,
            disabled: self.flags & 1 != 0,
            read: &read,
        })
    }

    fn neighbor(&self, initial: u32, data: &mut &[u8]) {
        self.with(initial, |v| {
            let state = self.registry.block_state(initial).unwrap();
            let request = neighbor(v, AT, state);
            let run = v.propagate(&[Action::Recheck(AT)], 1_000_000, &mut |_, _, _, _| {
                panic!("neighbor check dispatched a power event")
            });
            assert_eq!(scheduled(&run.effects), request);
            // The owning level filters a request already due this tick.
            assert_eq!(request.filter(|_| self.flags & 2 == 0), schedule(data));
        });
    }

    fn tick(&self, initial: u32, data: &mut &[u8]) -> u32 {
        let event = byte(data);
        let next = id(data);
        let due = schedule(data);
        self.with(initial, |v| {
            let mut proposed = 0;
            let run = v.propagate(
                &[Action::Tick(AT)],
                1_000_000,
                &mut |overlay, p, old, new| {
                    assert_eq!(p, AT);
                    assert_eq!(proposed, 0);
                    assert!(!overlay.states.contains_key(&p));
                    assert_eq!(old, 15 - new);
                    proposed = match new {
                        0 => 1,
                        15 => 2,
                        _ => panic!("nonbinary repeater proposal"),
                    };
                    if self.flags & 4 != 0 {
                        7
                    } else {
                        i32::from(new)
                    }
                },
            );
            assert_eq!(proposed, event);
            assert_eq!(run.states.get(&AT).copied().unwrap_or(initial), next);
            assert_eq!(scheduled(&run.effects), due);
            // The reference stops at the output notifications. Other
            // repeaters may also schedule their own ticks in the Rust chain.
            let writes: Vec<_> = run
                .effects
                .iter()
                .filter_map(|effect| match *effect {
                    Effect::Set(AT, state) => Some(state),
                    _ => None,
                })
                .collect();
            assert_eq!(
                writes.as_slice(),
                (initial != next).then_some(next).as_slice()
            );
        });
        next
    }
}

fn scheduled(effects: &[Effect]) -> Option<(u8, i32)> {
    let mut times = effects.iter().filter_map(|effect| match *effect {
        Effect::Schedule(AT, delay, priority) => Some((delay, priority)),
        _ => None,
    });
    let first = times.next();
    assert!(times.next().is_none(), "duplicate scheduled tick");
    first
}

#[test]
#[ignore = "requires JDK 25, the vanilla registry snapshot and assembled Canvas"]
fn repeater_outputs_placement_locks_priorities_and_pulses_match_canvas() {
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let trace = diode_trace("Repeater");
    let mut data = trace.as_slice();
    let air = registry.default_block_state("minecraft:air").unwrap();
    let stone = registry.default_block_state("minecraft:stone").unwrap();
    let mut counts = [0; 8];
    loop {
        let test = usize::from(byte(&mut data));
        if test == 0 {
            break;
        }
        counts[test] += 1;
        let mut grid = Grid {
            registry: &registry,
            air,
            below: stone,
            sides: [air; 4],
            flags: 0,
        };
        if test == 3 {
            let yaw = [180., 0., 90., -90.][usize::from(byte(&mut data)) - 2];
            let candidate = registry.block_id(&placement::repeater(yaw)).unwrap();
            grid.load(&mut data);
            let placed = grid.with(air, |v| {
                shape(v, AT, registry.block_state(candidate).unwrap()).unwrap()
            });
            assert_eq!(placed, id(&mut data), "placement {counts:?}");
            let due = grid.with(placed, |v| {
                placement_schedule(v, AT, registry.block_state(placed).unwrap())
            });
            assert_eq!(due, schedule(&mut data), "placement tick {counts:?}");
            continue;
        }
        let initial = id(&mut data);
        let state = registry.block_state(initial).unwrap();
        assert_eq!(kind(&state.name), Kind::Repeater);
        match test {
            1 => grid.with(initial, |v| {
                for side in 0..6 {
                    assert_eq!(v.signal(AT, side, true), byte(&mut data));
                    assert_eq!(v.output(AT, side, true, true), byte(&mut data));
                    assert_eq!(connects(state, side), byte(&mut data) != 0);
                }
            }),
            2 => {
                // mayBuild is supplied by the player interaction boundary.
                let may_build = byte(&mut data) != 0;
                let result = may_build.then(|| cycle(&registry, state));
                assert_eq!(result.is_some(), byte(&mut data) != 0);
                assert_eq!(result.unwrap_or(initial), id(&mut data));
            }
            4 => {
                grid.load(&mut data);
                grid.with(initial, |v| {
                    assert_eq!(input_strength(v, AT, state), Some(byte(&mut data)));
                    assert_eq!(locked(v, AT, state), Some(byte(&mut data) != 0));
                    assert_eq!(prioritize(v, AT, state), Some(byte(&mut data) != 0));
                    for side in 0..6 {
                        assert_eq!(
                            updated_shape(v, AT, state, side),
                            Some(id(&mut data)),
                            "shape {counts:?}, side {side}"
                        );
                    }
                });
                grid.neighbor(initial, &mut data);
            }
            5 => {
                grid.load(&mut data);
                grid.tick(initial, &mut data);
            }
            6 => {
                let source = direction(state) - 2;
                grid.sides[source] = id(&mut data);
                grid.neighbor(initial, &mut data);
                grid.sides[source] = air;
                let on = grid.tick(initial, &mut data);
                assert!(powered(registry.block_state(on).unwrap()));
                assert_eq!(grid.tick(on, &mut data), initial);
            }
            7 => {
                grid.below = id(&mut data);
                let meta = registry.block_metadata(grid.below).unwrap();
                assert_eq!(meta.sturdy_faces & 2 != 0, byte(&mut data) != 0);
                assert_eq!(meta.rigid_support_faces & 2 != 0, byte(&mut data) != 0);
                grid.with(initial, |v| {
                    assert_eq!(v.supported(AT, state), Some(byte(&mut data) != 0));
                    assert_eq!(updated_shape(v, AT, state, 0), Some(id(&mut data)));
                });
            }
            _ => panic!("unknown repeater record"),
        }
    }
    assert_eq!(counts, [0, 64, 128, 128, 3072, 3072, 16, 9]);
    assert!(data.is_empty());
}

#[test]
fn delay_and_short_pulse_follow_the_setting() {
    let registry = crate::registry::terrain_registry(&["minecraft:redstone_block"]);
    for setting in 1_u8..=4 {
        let mut state = BlockState {
            name: "minecraft:repeater".into(),
            properties: vec![
                ("delay".into(), setting.to_string()),
                ("facing".into(), "north".into()),
            ],
        };
        let rear = offset(AT, 2);
        let mut v = Signals {
            registry: &registry,
            read: &|p| Some(u32::from(p == rear)),
            analog: &|_| Some(0),
            disabled: false,
        };
        assert_eq!(neighbor(&v, AT, &state), Some((2 * setting, -1)));
        v.read = &|_| Some(0);
        assert_eq!(tick(&v, AT, &state), Some((true, 2 * setting)));
        state.properties.push(("powered".into(), "true".into()));
        assert_eq!(neighbor(&v, AT, &state), Some((2 * setting, -2)));
        assert_eq!(tick(&v, AT, &state), Some((false, 0)));
    }
}

#[test]
#[ignore = "uses the assembled block registry"]
fn side_diodes_freeze_both_edges_and_front_diodes_raise_priority() {
    let r = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let air = r.default_block_state("minecraft:air").unwrap();
    let block = r.default_block_state("minecraft:redstone_block").unwrap();
    let off = r.block_id(&placement::repeater(0.)).unwrap();
    let set = |id, key, value| change(&r, r.block_state(id).unwrap(), key, value);
    let on = set(off, "powered", "true");
    for id in [off, r.block_id(&placement::comparator(0.)).unwrap()] {
        let west = set(id, "facing", "west");
        let into = set(west, "powered", "true");
        let away = set(into, "facing", "east");
        for (side, level, expected) in [
            (west, 15, false),
            (into, 7, true),
            (away, 15, false),
            (block, 15, false),
        ] {
            for center in [off, on] {
                let state = r.block_state(center).unwrap();
                let v = Signals {
                    registry: &r,
                    read: &|p| {
                        Some(if p == offset(AT, 4) {
                            side
                        } else if p == offset(AT, 2) && center == off {
                            block
                        } else {
                            air
                        })
                    },
                    analog: &|_| Some(level),
                    disabled: false,
                };
                assert_eq!(locked(&v, AT, state), Some(expected));
                assert_eq!(neighbor(&v, AT, state).is_none(), expected);
                assert_eq!(tick(&v, AT, state).is_none(), expected);
            }
        }
        for (front, priority) in [(id, -3), (set(id, "facing", "south"), -1)] {
            let grid = Grid {
                registry: &r,
                air,
                below: air,
                sides: [block, front, air, air],
                flags: 0,
            };
            grid.with(off, |v| {
                assert_eq!(
                    neighbor(v, AT, r.block_state(off).unwrap()),
                    Some((2, priority))
                )
            });
        }
    }
}
