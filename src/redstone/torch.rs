//! Floor and wall torch behavior on the owning chunk's redstone clock.
//! Only successful extinguishes count toward burnout. Scheduled ticks
//! belong to the level, while the recent toggle history is transient.
use super::{BlockState, Pos, Signals, direction, offset, prop};
use std::collections::VecDeque;

pub(crate) const BURNOUT_EVENT: i32 = 1502;
const TOGGLE_WINDOW: i64 = 60;
const TOGGLE_LIMIT: usize = 8;
const RESTART_DELAY: u8 = 160;

pub(crate) fn facing(state: &BlockState) -> usize {
    if state.name == "minecraft:redstone_torch" {
        1
    } else {
        direction(state)
    }
}

fn lit(state: &BlockState) -> bool {
    prop(state, "lit") == "true"
}

pub(crate) fn output(state: &BlockState, d: usize, direct: bool) -> u8 {
    if (!direct || d == 0) && d != facing(state) && lit(state) {
        15
    } else {
        0
    }
}

pub(crate) fn input(signals: &Signals<'_>, pos: Pos, state: &BlockState) -> Option<bool> {
    let d = facing(state) ^ 1;
    signals.checked(|view| view.signal(offset(pos, d), d, true) > 0)
}

pub(crate) fn delay(state: &BlockState, powered: bool, will_tick: bool) -> u8 {
    if lit(state) == powered && !will_tick {
        2
    } else {
        0
    }
}

#[derive(Default, Clone, Debug)]
pub(crate) struct TorchHistory {
    toggles: VecDeque<(Pos, i64)>,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) struct Tick {
    pub change: Option<bool>,
    pub burnout: bool,
    pub delay: u8,
}

impl TorchHistory {
    pub(crate) fn is_empty(&self) -> bool {
        self.toggles.is_empty()
    }

    pub(crate) fn prune(&mut self, now: i64) {
        while self
            .toggles
            .front()
            .is_some_and(|&(_, time)| now.wrapping_sub(time) > TOGGLE_WINDOW)
        {
            self.toggles.pop_front();
        }
    }

    fn burned_out(&self, pos: Pos) -> bool {
        self.toggles
            .iter()
            .filter(|(p, _)| *p == pos)
            .nth(TOGGLE_LIMIT - 1)
            .is_some()
    }

    /// Recheck the input at tick time. The callback returns true only if
    /// the binary event retained the exact requested current.
    pub(crate) fn tick(
        &mut self,
        pos: Pos,
        now: i64,
        state: &BlockState,
        powered: bool,
        allow: impl FnOnce(bool) -> bool,
    ) -> Tick {
        self.prune(now);
        if lit(state) != powered || (!powered && self.burned_out(pos)) || !allow(!powered) {
            return Tick::default();
        }
        if powered {
            self.toggles.push_back((pos, now));
        }
        let burnout = powered && self.burned_out(pos);
        Tick {
            change: Some(!powered),
            burnout,
            delay: if burnout { RESTART_DELAY } else { 0 },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redstone::{boolean, change};
    use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};

    fn floor(lit: bool) -> BlockState {
        BlockState {
            name: "minecraft:redstone_torch".into(),
            properties: vec![("lit".into(), boolean(lit).into())],
        }
    }

    #[test]
    fn only_accepted_extinguishes_at_the_same_position_count_for_sixty_ticks() {
        let (on, off) = (floor(true), floor(false));
        let pos = [-1, 64, 30];
        let other = offset(pos, 5);
        let mut history = TorchHistory::default();
        for time in (0..=48).step_by(8) {
            let tick = history.tick(pos, time, &on, true, |_| true);
            assert!(!tick.burnout);
            assert_eq!(tick.change, Some(false));
            assert_eq!(
                history.tick(pos, time + 2, &off, false, |_| true).change,
                Some(true)
            );
        }
        assert_eq!(history.tick(pos, 52, &on, true, |_| false), Tick::default());
        assert!(!history.tick(other, 56, &on, true, |_| true).burnout);
        assert_eq!(
            history.tick(pos, 60, &on, true, |_| true),
            Tick {
                change: Some(false),
                burnout: true,
                delay: 160,
            }
        );
        assert_eq!(delay(&off, false, false), 2);
        assert_eq!(delay(&off, false, true), 0);
        assert_eq!(
            history.tick(pos, 60, &off, false, |_| panic!("event during burnout")),
            Tick::default()
        );
        assert_eq!(
            history.tick(other, 60, &off, false, |_| true).change,
            Some(true)
        );
        assert_eq!(
            history.tick(pos, 61, &off, false, |_| true).change,
            Some(true)
        );
        history.prune(120);
        assert!(!history.is_empty());
        history.prune(121);
        assert!(history.is_empty());
    }

    fn byte(data: &mut &[u8]) -> u8 {
        data.split_off_first().copied().unwrap()
    }

    fn id(data: &mut &[u8]) -> u32 {
        u32::from_be_bytes(data.split_off(..4).unwrap().try_into().unwrap())
    }

    fn grid_input(
        data: &mut &[u8],
        registry: &RegistrySnapshot,
        pos: Pos,
        state: &BlockState,
        current: u32,
    ) -> bool {
        let source = usize::from(byte(data));
        let disabled = byte(data) != 0;
        let support = usize::from(byte(data));
        assert_eq!(facing(state) ^ 1, support);
        let base = offset(pos, support);
        let read = |p| {
            if p == pos {
                return Some(current);
            }
            if source < 6 && p == offset(pos, source) {
                return registry.default_block_state("minecraft:redstone_block");
            }
            if source == 7 {
                if p == base {
                    return registry.default_block_state("minecraft:stone");
                }
                if p == offset(base, 0) {
                    return registry.block_state_id(
                        "minecraft:lever",
                        &[
                            ("face", "ceiling"),
                            ("facing", "north"),
                            ("powered", "true"),
                        ],
                    );
                }
            }
            registry.default_block_state("minecraft:air")
        };
        let view = Signals {
            analog: &|_| Some(0),
            registry,
            read: &read,
            disabled,
        };
        let result = input(&view, pos, state).unwrap();
        assert_eq!(result, byte(data) != 0, "source {source} for {state:?}");
        result
    }

    #[test]
    #[ignore = "requires JDK 25, the vanilla registry snapshot and assembled Canvas"]
    fn torch_output_neighbor_ticks_burnout_and_recovery_match_canvas() {
        let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("torch.bin");
        let run = std::process::Command::new(if cfg!(windows) {
            "gradlew.bat"
        } else {
            "./gradlew"
        })
        .args([
            "--quiet",
            "--no-configuration-cache",
            "--console=plain",
            "-I",
            "parity/redstone/torch.gradle",
            ":canvas-server:rustoliaTorch",
        ])
        .arg(format!("-PrustoliaTrace={}", path.display()))
        .output()
        .unwrap();
        assert!(
            run.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
        let trace = std::fs::read(path).unwrap();
        let mut data = trace.as_slice();
        let mut history = TorchHistory::default();
        let mut cases = [0; 4];
        let mut burnouts = 0;
        loop {
            let test = usize::from(byte(&mut data));
            if test == 0 {
                break;
            }
            cases[test] += 1;
            let initial = id(&mut data);
            let state = registry.block_state(initial).unwrap();
            match test {
                1 => {
                    for d in 0..6 {
                        assert_eq!(output(state, d, false), byte(&mut data));
                        assert_eq!(output(state, d, true), byte(&mut data));
                    }
                }
                2 => {
                    let powered = grid_input(&mut data, &registry, [3, 64, 5], state, initial);
                    let pending = byte(&mut data) != 0;
                    assert_eq!(delay(state, powered, pending), byte(&mut data), "{cases:?}");
                }
                3 => {
                    let pos = [i32::from(byte(&mut data)), 64, i32::from(byte(&mut data))];
                    let now = i64::from_be_bytes(data.split_off(..8).unwrap().try_into().unwrap());
                    let powered = grid_input(&mut data, &registry, pos, state, initial);
                    let veto = byte(&mut data) != 0;
                    let mut proposal = 0;
                    let result = history.tick(pos, now, state, powered, |lit| {
                        proposal = if lit { 2 } else { 1 };
                        !veto
                    });
                    assert_eq!(proposal, byte(&mut data), "binary event {cases:?}");
                    let actual = result
                        .change
                        .map_or(initial, |lit| change(&registry, state, "lit", boolean(lit)));
                    assert_eq!(actual, id(&mut data), "state {cases:?}");
                    assert_eq!(result.delay, byte(&mut data), "restart {cases:?}");
                    let event = if result.burnout {
                        burnouts += 1;
                        BURNOUT_EVENT
                    } else {
                        0
                    };
                    assert_eq!(event, id(&mut data) as i32, "level event {cases:?}");
                    assert_eq!(
                        history.toggles.len(),
                        usize::from(byte(&mut data)),
                        "history {cases:?}"
                    );
                }
                _ => panic!("unknown torch record"),
            }
        }
        assert_eq!(cases, [0, 10, 355, 455]);
        assert_eq!(burnouts, 15);
        assert!(data.is_empty());
    }
}
