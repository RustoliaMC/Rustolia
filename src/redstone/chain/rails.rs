use super::*;

impl Chain<'_> {
    fn reshape_rail(&mut self, pos: Pos, to: rail::Shape, groups: &mut Vec<Pos>) -> bool {
        let registry = self.signals.registry;
        let Some(state) = self.read(pos).and_then(|id| registry.block_state(id)) else {
            return false;
        };
        if !rail::rail(&state.name) || rail::shape(state) == to || !(self.writable)(pos) {
            return false;
        }
        self.set(pos, change(registry, state, "shape", to.name()));
        groups.push(pos);
        true
    }

    // Only the two selected endpoints get RailState.connectTo. They update
    // their own shapes without treating the edit as a new rail placement.
    fn connect_rails(&mut self, pos: Pos, shape: rail::Shape, first: bool, groups: &mut Vec<Pos>) {
        if !self.reshape_rail(pos, shape, groups) && !first {
            return;
        }
        for (dir, at) in shape.connections(pos) {
            if let Some((neighbor, to)) = self.view(|v| rail::connect(v, at, dir)) {
                self.reshape_rail(neighbor, to, groups);
            }
        }
    }

    pub(super) fn rail_removed(pos: Pos, state: &BlockState, groups: &mut Vec<Pos>) {
        if rail::shape(state).uphill().is_some() {
            groups.push(offset(pos, 1));
        }
        if state.name != rail::NORMAL {
            groups.extend([pos, offset(pos, 0)]);
        }
    }

    // Enqueue into the same iterative neighbor chain as wire updates.
    // A bank of long powered lines must not recurse via group().
    pub(super) fn rail_neighbor(
        &mut self,
        pos: Pos,
        state: &BlockState,
        signal_source: bool,
    ) -> Vec<Pos> {
        let mut groups = Vec::new();
        let registry = self.signals.registry;
        match self.view(|v| rail::supported(v, pos, state)) {
            Some(true) => {}
            Some(false) => {
                if (self.writable)(pos) {
                    let fluid = if trapdoor::wet(state) {
                        "minecraft:water"
                    } else {
                        "minecraft:air"
                    };
                    self.set(pos, registry.default_block_state(fluid).unwrap());
                    self.batch.trapdoor_water(pos, state);
                    Self::rail_removed(pos, state, &mut groups);
                    groups.push(pos);
                }
                return groups;
            }
            None => return groups,
        }
        if state.name == rail::NORMAL {
            if signal_source
                && self.view(|v| rail::junction(v, pos))
                && (self.writable)(pos)
                && let Some(shape) = self.view(|v| rail::place(v, pos, state))
            {
                self.connect_rails(pos, shape, false, &mut groups);
            }
        } else if state.name != rail::DETECTOR
            && let Some(on) = self.view(|v| rail::receives(v, pos, state))
            && on != powered(state)
            && self.binary(pos, on)
        {
            self.set(pos, change(registry, state, "powered", boolean(on)));
            groups.extend([pos, offset(pos, 0)]);
            if rail::shape(state).uphill().is_some() {
                groups.push(offset(pos, 1));
            }
        }
        groups
    }

    pub(super) fn rail_placed(&mut self, pos: Pos, state: &BlockState, first: bool) {
        if !(self.writable)(pos) {
            return;
        }
        // A deferred edit can rejoin two newly visible sides, but may not
        // replace an isolated bend with a direction inferred from missing data.
        let choice = self.view(|v| {
            if first {
                rail::place(v, pos, state)
            } else {
                v.checked(|v| rail::place(v, pos, state)).flatten()
            }
        });
        if let Some(shape) = choice {
            let mut groups = Vec::new();
            self.connect_rails(pos, shape, true, &mut groups);
            for at in groups {
                self.group(at);
            }
        }
        let Some(current) = self
            .read(pos)
            .and_then(|id| self.signals.registry.block_state(id))
        else {
            return;
        };
        if current.name == state.name && (!first || current.name != rail::NORMAL) {
            for at in self.rail_neighbor(pos, current, false) {
                self.group(at);
            }
        }
    }

    pub(super) fn detector(&mut self, pos: Pos, pressed: bool) {
        let registry = self.signals.registry;
        let Some(state) = self.read(pos).and_then(|id| registry.block_state(id)) else {
            return;
        };
        if state.name != rail::DETECTOR || self.view(|v| v.supported(pos, state)) != Some(true) {
            return;
        }
        if powered(state) != pressed {
            if !self.binary(pos, pressed) {
                return;
            }
            self.set(pos, change(registry, state, "powered", boolean(pressed)));
            self.group(pos);
            self.analog_neighbors(pos);
            for (dir, at) in rail::shape(state).connections(pos) {
                // updatePowerToConnected passes each connected block's
                // own type as source, even at the upper end of a slope.
                self.notify_from(offset(at, dir ^ 1), 1 << dir, self.read(at));
            }
            self.group(pos);
            self.group(offset(pos, 0));
        }
        if pressed {
            self.batch.schedule(pos, 20);
        }
        self.analog_neighbors(pos);
    }
}
