use super::{Player, Session, io};
use crate::attributes::Key;
use crate::drops::wire;
use crate::effects::Kind;
use crate::play::game::tracking::physics_metadata;
use crate::play::roster::PluginMetadata;
use crate::play::roster::player_state::{Damage, Edit, EffectEdit, Pending, Snapshot, State};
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

    pub(in crate::play::game) fn plugin_state(&self, flags: u8) -> State {
        State {
            active: self.plugin_item_use(),
            bed: self.sleeping_pos(),
            sleep_ticks: self.life.sleep_ticks,
            vehicle: self.ride.as_ref().map(|ride| ride.vehicle_id()),
            controls: self.life.controls,
            vitals: self.life.state,
            portal_cooldown: self.life.portal_cooldown,
            freeze_locked: self.life.exposure.freeze_locked,
            velocity: self.velocity,
            allow_flight: self.allows_flight(),
            flying: self.abilities.flying,
            fire: self.life.exposure.fire,
            air: self.life.exposure.air,
            max_air: self.life.exposure.max_air,
            fly_speed: self.abilities.fly_speed,
            walk_speed: self.abilities.walk_speed,
            frozen: self.life.exposure.frozen,
            flags,
            glowing_tag: self.life.glowing_tag,
            environment_flags: self.life.environment_flags,
        }
    }

    pub(in crate::play::game) fn plugin_snapshot(&self, flags: u8) -> Snapshot {
        Snapshot {
            state: self.plugin_state(flags),
            effects: self.life.effects.clone(),
        }
    }

    pub(super) fn apply_plugin_damage(
        &mut self,
        session: &mut Session<'_>,
        damage: Damage,
    ) -> io::Result<()> {
        // This legacy mailbox path is nonlethal, but still shares the
        // native immunity window and spends absorption before health.
        let tags = crate::armor::tags::DamageTags::new(session.registry, damage.kind);
        let creative_source = self.life.invulnerable
            && session
                .slot
                .roster
                .entities()
                .state(damage.source)
                .is_some_and(|source| source.mode == crate::properties::GameMode::Creative);
        let accepted = if self.dead()
            || (self.life.invulnerable
                && !creative_source
                && !tags.has("minecraft:bypasses_invulnerability"))
        {
            None
        } else {
            self.life
                .cooldown
                .apply_for(damage.amount(), tags.has("minecraft:bypasses_cooldown"))
        };
        if let Some((cost, _)) = accepted {
            let health = self.life.state.health;
            let loss = cost - self.life.effects.absorb(cost);
            self.life.state.health = (health - loss).max(health.min(f32::MIN_POSITIVE));
            self.life.sent = None;
            self.publish_cooldown(session);
        }
        session.slot.complete_plugin_damage(damage, self.details());
        let Some((_, fresh)) = accepted else {
            return Ok(());
        };
        session.publish(self);
        if !fresh {
            return self.sync_health(session);
        }
        let mut packet = wire::header(session.slot.id);
        let kind = session
            .registry
            .id("minecraft:damage_type", damage.kind)
            .ok_or_else(|| crate::protocol::invalid("missing plugin damage type"))?;
        crate::protocol::put_varint(&mut packet, kind as usize);
        let source = if damage.source == 0 {
            0
        } else {
            damage.source as usize + 1
        };
        crate::protocol::put_varint(&mut packet, source);
        crate::protocol::put_varint(&mut packet, source);
        packet.push(0);
        session.entity_event(25, &packet)?;

        let mut animation = wire::header(session.slot.id);
        animation.extend(0.0_f32.to_be_bytes());
        session.entity_event(43, &animation)?;
        self.sync_health(session)
    }

    pub(super) fn apply_plugin_effect(
        &mut self,
        session: &mut Session<'_>,
        edit: EffectEdit,
    ) -> io::Result<()> {
        let visuals = session.world.visual_settings();
        let before = self.metadata(&visuals);
        let event = edit.apply(&mut self.life.effects)?;
        self.attributes.cap_absorption(&mut self.life.effects);
        let flags = self.metadata(&visuals).flags;
        session
            .slot
            .complete_plugin_state(Pending::Effect(edit), self.plugin_snapshot(flags));
        if let Some(event) = event {
            self.effect_events(session, vec![event])?;
        }
        // Reapplying an unchanged potion can still replenish absorption.
        if event.is_some() || before.absorption_bits != self.life.effects.absorption().to_bits() {
            let next = self.metadata(&visuals);
            session.publish(self);
            if before.flags != next.flags || before.particles != next.particles {
                session.slot.plugin_metadata(
                    session.view.center,
                    PluginMetadata::Effects {
                        flags: next.flags,
                        particles: next.particles,
                    },
                );
            }
            self.life
                .metadata
                .sync(session.conn, session.slot.id, next)?;
        }
        Ok(())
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
        let visuals = session.world.visual_settings();
        let before = self.metadata(&visuals);
        let mut state = self.plugin_state(before.flags);
        let was_flying = state.flying;
        let applied = edit.apply(&mut state, &self.life.effects);
        if applied {
            match edit {
                Edit::StartUse(active) => self.plugin_start_use(session, active)?,
                Edit::Remaining(ticks) => self.plugin_remaining(ticks),
                Edit::EndUse { complete: true } => self.advance_use(session, true)?,
                Edit::EndUse { complete: false } => self.cancel_use(session)?,
                Edit::SleepingIgnored(ignored) => {
                    self.life.controls.sleeping_ignored = ignored;
                    session.level_time.sleep_ignored(session.slot.id, ignored);
                }
                Edit::Sleep(head, force) => self.plugin_sleep(session, head, force)?,
                Edit::Wake(set_spawn) => self.plugin_wake(session, set_spawn)?,
                Edit::Vehicle(target) => self.plugin_ride(session, target)?,
                Edit::FallDistance(_) | Edit::Food(_) | Edit::Saturation(_) | Edit::Exhaustion(_) => {
                    self.life.state = state.vitals;
                }
                Edit::PortalCooldown(value) => self.life.portal_cooldown = value,
                Edit::FreezeLocked(value) => self.life.exposure.freeze_locked = value,
                Edit::Gravity(_)
                | Edit::Silent(_)
                | Edit::NoPhysics(_)
                | Edit::VisualFire(_)
                | Edit::FlyingFallDamage(_)
                | Edit::FoodRate(..) => self.life.controls = state.controls,
                Edit::Velocity(_) => self.velocity = state.velocity,
                Edit::AllowFlight(value) => {
                    self.flight_override = (value != self.abilities.mode.may_fly())
                        .then_some((self.abilities.mode, value));
                    self.abilities.flying = state.flying;
                }
                Edit::Flying(_) => self.abilities.flying = state.flying,
                Edit::Fire(value) => self.life.exposure.fire = value,
                Edit::Air(value) => self.life.exposure.air = value,
                Edit::FlySpeed(_) => self.abilities.fly_speed = state.fly_speed,
                Edit::WalkSpeed(_) => {
                    self.abilities.walk_speed = state.walk_speed;
                    self.attributes
                        .set(Key::MovementSpeed, f64::from(state.walk_speed));
                    session.slot.remember_attributes(&self.attributes);
                }
                Edit::Freeze(value) => {
                    self.life.exposure.frozen = value;
                    self.update_frost(session)?;
                }
                Edit::Glowing(value) => self.life.glowing_tag = value,
                Edit::Invisible(value) => {
                    let effect = self.life.effects.get(Kind::Invisibility).is_some();
                    self.invisibility_override = Some((value, effect));
                }
            }
        }
        let next = self.metadata(&visuals);
        session
            .slot
            .complete_plugin_state(Pending::State(edit), self.plugin_snapshot(next.flags));
        if !applied {
            return Ok(());
        }
        let metadata = match edit {
            Edit::Freeze(_) if before.frozen != next.frozen => {
                Some(PluginMetadata::Frozen(next.frozen))
            }
            Edit::Glowing(_) | Edit::Invisible(_) | Edit::VisualFire(_)
                if before.flags != next.flags =>
            {
                Some(PluginMetadata::Flags(next.flags))
            }
            _ => None,
        };
        session.publish(self);
        if let Some(metadata) = metadata {
            session.slot.plugin_metadata(session.view.center, metadata);
        }
        match edit {
            Edit::Gravity(_) | Edit::Silent(_) => {
                let packet = physics_metadata(
                    session.slot.id,
                    state.controls.silent,
                    state.controls.no_gravity,
                );
                session.slot.paired_event(101, &packet);
                session.conn.send(101, &packet)
            }
            Edit::Food(_) | Edit::Saturation(_) | Edit::Exhaustion(_) => {
                self.life.sent = None;
                self.sync_health(session)
            }
            Edit::StartUse(_)
            | Edit::Remaining(_)
            | Edit::EndUse { .. }
            | Edit::SleepingIgnored(_)
            | Edit::Sleep(..)
            | Edit::Wake(_)
            | Edit::Vehicle(_)
            | Edit::FallDistance(_)
            | Edit::NoPhysics(_)
            | Edit::PortalCooldown(_)
            | Edit::FreezeLocked(_)
            | Edit::FlyingFallDamage(_)
            | Edit::FoodRate(..) => Ok(()),
            Edit::Velocity(_) => session.entity_event(
                wire::SET_ENTITY_MOTION,
                &wire::motion(session.slot.id, state.velocity),
            ),
            Edit::AllowFlight(_) | Edit::FlySpeed(_) => self.send_plugin_abilities(session),
            Edit::WalkSpeed(_) => {
                self.send_plugin_abilities(session)?;
                self.publish_attributes(session)
            }
            Edit::Flying(_) if was_flying != state.flying => self.send_plugin_abilities(session),
            Edit::VisualFire(_)
            | Edit::Fire(_)
            | Edit::Air(_)
            | Edit::Freeze(_)
            | Edit::Glowing(_)
            | Edit::Invisible(_) => self.life.metadata.sync(session.conn, session.slot.id, next),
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
