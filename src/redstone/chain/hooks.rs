use super::*;
use tripwire::{HOOK, WIRE, attached};

impl Chain<'_> {
    fn emit_hook(&mut self, pos: Pos, old: &BlockState, connected: bool, on: bool) {
        let (name, pitch) = if on != powered(old) {
            if on {
                ("click_on", 0.6)
            } else {
                ("click_off", 0.5)
            }
        } else if connected != attached(old) {
            if connected {
                ("attach", 0.7)
            } else {
                ("detach", 0.)
            }
        } else {
            return;
        };
        let event = match name {
            "click_on" => "minecraft:block_activate",
            "click_off" => "minecraft:block_deactivate",
            "attach" => "minecraft:block_attach",
            _ => "minecraft:block_detach",
        };
        self.batch.events.push((pos, event, false));
        let Some(id) = self.signals.registry.id(
            "minecraft:sound_event",
            &format!("minecraft:block.tripwire.{name}"),
        ) else {
            return;
        };
        if name == "detach" {
            self.batch.effects.push(Effect::TripwireDetach(pos, id));
        } else {
            self.batch.effects.push(Effect::Sound(
                pos,
                Sound {
                    id,
                    volume: 0.4,
                    pitch,
                    predicted: false,
                },
            ));
        }
    }

    fn hook_neighbors(&mut self, pos: Pos, facing: usize) {
        self.group(pos);
        self.group(offset(pos, facing ^ 1));
    }

    fn write_hook(&mut self, pos: Pos, connected: bool, on: bool) {
        let registry = self.signals.registry;
        let Some(id) = self.read(pos) else {
            return;
        };
        let state = registry.block_state(id).unwrap();
        if state.name != HOOK || attached(state) == connected && powered(state) == on {
            return;
        }
        let next = registry
            .block_state_id(
                HOOK,
                &[
                    ("facing", prop(state, "facing")),
                    ("attached", boolean(connected)),
                    ("powered", boolean(on)),
                ],
            )
            .expect("valid hook flags");
        self.set(pos, next);
        self.notify_from(pos, u8::MAX, Some(id));
    }

    // Paper compares both transitions against the emitter's previous
    // power. Vetoing the receiver does not veto the emitter or vice versa.
    fn hooks(
        &mut self,
        pos: Pos,
        old: &BlockState,
        destroyed: bool,
        notify: bool,
        source: Option<(Pos, &BlockState)>,
    ) {
        let dir = direction(old);
        let registry = self.signals.registry;
        if !(self.writable)(pos) {
            return;
        }
        if source.is_some() {
            self.batch.schedule(pos, 10);
        }
        let Some(line) = self.view(|v| tripwire::scan(v, pos, dir, destroyed, source)) else {
            return;
        };
        let connected = line.attached;
        let on = line.powered;
        let change_power = powered(old) != on;
        let change_attachment = attached(old) != connected;
        // Do not expose half a pair across an in-flight publication.
        if line.receiver.is_some_and(|at| !(self.writable)(at))
            || change_attachment && line.segments.iter().any(|&at| !(self.writable)(at))
        {
            if !destroyed {
                self.batch.schedule(pos, 1);
            } else if let Some(at) = line.receiver {
                self.batch.schedule(at, 1);
            }
            return;
        }
        if let Some(other) = line.receiver
            && (!change_power || self.binary(other, on))
        {
            self.write_hook(other, connected, on);
            self.hook_neighbors(other, dir ^ 1);
            // The pin calls onRemoved with a disconnected, unpowered
            // state and exits here when the originating hook was broken.
            if self
                .read(pos)
                .and_then(|id| registry.block_state(id))
                .is_none_or(|s| s.name != HOOK)
            {
                return;
            }
            self.emit_hook(other, old, connected, on);
        }
        if !change_power || self.binary(pos, on) {
            self.emit_hook(pos, old, connected, on);
            if !destroyed {
                self.write_hook(pos, connected, on);
                if notify {
                    self.hook_neighbors(pos, dir);
                }
            }
        }
        if change_attachment && line.receiver.is_some() {
            for at in line.segments {
                let Some(state) = self.read(at).and_then(|id| registry.block_state(id)) else {
                    continue;
                };
                if state.name == WIRE && attached(state) != connected {
                    self.set(at, change(registry, state, "attached", boolean(connected)));
                    self.group(at);
                }
            }
        }
    }

    pub(super) fn hook_placed(&mut self, pos: Pos, notify: bool) {
        if let Some(state) = self
            .read(pos)
            .and_then(|id| self.signals.registry.block_state(id))
            && state.name == HOOK
        {
            if !notify && self.hook_support(pos, state) {
                self.shape_neighbors(pos);
                return;
            }
            self.hooks(pos, state, false, notify, None);
        }
    }

    pub(super) fn hook_removed(&mut self, pos: Pos, old: &BlockState) {
        if attached(old) || powered(old) {
            self.hooks(pos, old, true, false, None);
        }
        if powered(old) {
            self.hook_neighbors(pos, direction(old));
        }
    }

    pub(super) fn hook_support(&mut self, pos: Pos, state: &BlockState) -> bool {
        if self.view(|v| v.supported(pos, state)) != Some(false) || !(self.writable)(pos) {
            return false;
        }
        self.batch.set(
            pos,
            self.signals
                .registry
                .default_block_state("minecraft:air")
                .unwrap(),
        );
        self.hook_removed(pos, state);
        self.group(pos);
        true
    }

    pub(super) fn trip_source(&mut self, pos: Pos, source: &BlockState, removed: bool) {
        let registry = self.signals.registry;
        let source = if removed {
            registry
                .block_state(change(registry, source, "powered", "true"))
                .unwrap()
        } else {
            source
        };
        for d in [3, 4] {
            let mut at = pos;
            for _ in 1..tripwire::LIMIT {
                at = offset(at, d);
                let Some(state) = self.read(at).and_then(|id| registry.block_state(id)) else {
                    break;
                };
                if state.name == HOOK && direction(state) == (d ^ 1) {
                    self.hooks(at, state, false, true, Some((pos, source)));
                }
                if state.name != WIRE {
                    break;
                }
            }
        }
    }

    pub(super) fn trip_contact(&mut self, pos: Pos, on: bool) {
        let registry = self.signals.registry;
        let Some(state) = self.read(pos).and_then(|id| registry.block_state(id)) else {
            return;
        };
        if state.name != WIRE || !(self.writable)(pos) {
            return;
        }
        if powered(state) != on {
            let next = change(registry, state, "powered", boolean(on));
            self.set(pos, next);
            self.group(pos);
            self.trip_source(pos, registry.block_state(next).unwrap(), false);
        }
        if on {
            self.batch.schedule(pos, 10);
        } else if powered(state) {
            self.batch.schedule(pos, 1);
        }
    }
}
