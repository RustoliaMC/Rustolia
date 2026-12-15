//! Login-scoped client settings. Only the connection writes packets. A
//! shared virtual border can notify listeners on different region owners.
use super::{Arc, BuiltinDimension, Mutex, PlayerEntities};
use crate::level::BorderState;
use crate::play::world::border;
use crate::protocol::Packet;

#[derive(Default)]
pub(in crate::play) struct Presentation {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    private_border: bool,
    border: Vec<Update>,
    time: Option<(i64, bool)>,
    resync: bool,
    downfall: Option<bool>,
    weather_changed: bool,
    rain: f32,
    last_tick: Option<i64>,
}

enum Update {
    Reset,
    Select(BorderState),
    Change(u32, BorderState),
}

pub(in crate::play) struct Atmosphere {
    pub clock: Option<(&'static str, i64, bool)>,
    pub resync: bool,
    pub downfall: Option<bool>,
    pub weather_changed: bool,
    pub rain: Option<f32>,
}

impl PlayerEntities {
    fn presentation(&self, id: i32) -> Option<Arc<Presentation>> {
        let peers = self.peers.upgrade()?;
        let peers = peers.lock().ok()?;
        Some(self.peer(&peers, id)?.presentation.clone())
    }

    /// 0 restores the current world, 1 installs a client border. Listener
    /// notifications carry one of the five clientbound border packet IDs.
    pub fn client_border(&self, id: i32, action: u32, value: BorderState) -> Option<()> {
        let view = self.presentation(id)?;
        let mut state = view.state.lock().ok()?;
        let edit = match action {
            0 => {
                state.private_border = false;
                Update::Reset
            }
            1 => {
                state.private_border = true;
                Update::Select(value)
            }
            90..=94 if state.private_border => Update::Change(action, value),
            _ => return None,
        };
        if state.border.len() >= 128 {
            // A slow reader only needs the final view, including any
            // ongoing lerp, to recover from a burst of listener updates.
            state.border.clear();
            state.border.push(if action == 0 {
                Update::Reset
            } else {
                Update::Select(value)
            });
        } else {
            state.border.push(edit);
        }
        Some(())
    }

    pub fn client_time(&self, id: i32, offset: i64, relative: bool) -> Option<()> {
        let view = self.presentation(id)?;
        let mut state = view.state.lock().ok()?;
        state.time = (offset != 0 || !relative).then_some((offset, relative));
        state.resync = true;
        Some(())
    }

    pub fn client_weather(&self, id: i32, downfall: Option<bool>) -> Option<()> {
        let view = self.presentation(id)?;
        let mut state = view.state.lock().ok()?;
        state.downfall = downfall;
        state.weather_changed = true;
        Some(())
    }
}

impl Presentation {
    pub fn border_updates(
        &self,
        live: &border::Live,
        revision: &mut u64,
        tick: i64,
    ) -> Vec<Packet> {
        let (private, edits) = {
            let mut state = self.state.lock().unwrap();
            (state.private_border, std::mem::take(&mut state.border))
        };
        if edits.is_empty() {
            return if private {
                Vec::new()
            } else {
                live.updates(revision, tick)
            };
        }
        let mut packets = Vec::new();
        for edit in edits {
            let value = match edit {
                Update::Change(id, state) => {
                    packets.push(border::update(id, state));
                    continue;
                }
                Update::Reset => live.snapshot(revision, tick),
                Update::Select(state) => state,
            };
            packets.extend([92, 91, 90, 93, 94].map(|id| border::update(id, value)));
        }
        packets
    }

    pub fn atmosphere(&self, world: BuiltinDimension, tick: i64, initial: bool) -> Atmosphere {
        let mut state = self.state.lock().unwrap();
        let default = match world {
            BuiltinDimension::Overworld => Some(crate::clocks::OVERWORLD),
            BuiltinDimension::End => Some(crate::clocks::THE_END),
            BuiltinDimension::Nether => None,
        };
        let clock =
            default.and_then(|key| state.time.map(|(offset, relative)| (key, offset, relative)));
        let resync = std::mem::take(&mut state.resync) && default.is_some();
        let weather_changed = std::mem::take(&mut state.weather_changed);
        let elapsed = state
            .last_tick
            .replace(tick)
            .map_or(0, |old| tick.saturating_sub(old));
        let old = state.rain;
        if !initial
            && world == BuiltinDimension::Overworld
            && let Some(wet) = state.downfall
        {
            // ServerPlayer.tickWeather increments the plugin position each
            // tick. Repeat float additions to preserve the 100th tick.
            for _ in 0..elapsed.clamp(0, 101) {
                state.rain = (state.rain + if wet { 0.01 } else { -0.01 }).clamp(0., 1.);
            }
        }
        Atmosphere {
            clock,
            resync,
            downfall: state.downfall,
            weather_changed,
            rain: (state.rain != old).then_some(state.rain),
        }
    }
}
