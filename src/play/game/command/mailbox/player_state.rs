use super::{Player, Session, io};
use crate::play::roster::player_state::{Edit, State};
use crate::player_data::{PlayerData, PlayerStore};
use crate::registry::RegistrySnapshot;

impl Player {
    fn flight_override(&self) -> Option<bool> {
        self.flight_override
            .filter(|&(mode, _)| mode == self.abilities.mode)
            .map(|(_, allowed)| allowed)
    }

    pub(in crate::play::game) fn allows_flight(&self) -> bool {
        self.flight_override()
            .unwrap_or_else(|| self.abilities.mode.may_fly())
    }

    pub(in crate::play::game) fn plugin_state(&self) -> State {
        State {
            allow_flight: self.allows_flight(),
            flying: self.abilities.flying,
            fire: self.life.exposure.fire,
            air: self.life.exposure.air,
            max_air: self.life.exposure.max_air,
        }
    }

    pub(in crate::play::game) fn send_plugin_abilities(
        &self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        let mut packet = self.abilities.packet();
        // Mayfly is independent of the mode's invulnerability bit.
        packet[0] = (packet[0] & !4) | (u8::from(self.allows_flight()) << 2);
        session.conn.send(65, &packet)
    }

    pub(in crate::play::game) fn refresh_plugin_flight(
        &mut self,
        session: &mut Session<'_>,
        last_teleport: &mut u32,
    ) -> io::Result<()> {
        if self.flight_override().is_none() {
            self.flight_override = None;
        } else if *last_teleport != self.teleport {
            // Transfer refreshes can resend the mode's default abilities.
            self.send_plugin_abilities(session)?;
        }
        *last_teleport = self.teleport;
        Ok(())
    }

    pub(super) fn apply_plugin_state(
        &mut self,
        session: &mut Session<'_>,
        edit: Edit,
    ) -> io::Result<()> {
        let mut state = self.plugin_state();
        let was_flying = state.flying;
        let applied = edit.apply(&mut state);
        if applied {
            match edit {
                Edit::AllowFlight(value) => {
                    self.flight_override = (value != self.abilities.mode.may_fly())
                        .then_some((self.abilities.mode, value));
                    self.abilities.flying = state.flying;
                }
                Edit::Flying(_) => self.abilities.flying = state.flying,
                Edit::Fire(value) => self.life.exposure.fire = value,
                Edit::Air(value) => self.life.exposure.air = value,
            }
        }
        session.slot.complete_plugin_state(edit, state);
        if !applied {
            return Ok(());
        }
        session.publish(self);
        match edit {
            Edit::AllowFlight(_) => self.send_plugin_abilities(session),
            Edit::Flying(_) if was_flying != state.flying => self.send_plugin_abilities(session),
            Edit::Fire(_) | Edit::Air(_) => {
                let next = self.metadata(&session.world.visual_settings());
                self.life.metadata.sync(session.conn, session.slot.id, next)
            }
            Edit::Flying(_) => Ok(()),
        }
    }

    pub(in crate::play::game) fn save_plugin_profile(
        &mut self,
        store: &PlayerStore,
        data: &mut PlayerData,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let exposure = self.life.exposure;
        let flying = self.abilities.flying;
        // Canvas stores live int air and fire as NBT shorts. Flight overrides
        // are session-local because the profile codec uses mode defaults.
        self.life.exposure.air = i32::from(exposure.air as i16);
        self.life.exposure.fire = i32::from(exposure.fire as i16);
        self.abilities.flying &= self.abilities.mode.may_fly();
        let result = self.save(store, data, registry);
        self.life.exposure = exposure;
        self.abilities.flying = flying;
        result
    }
}
