//! Player-owned updates for effect packets, magic damage and healing.
mod live;
mod raids;
mod trials;
use super::*;
use crate::effects::{Event, Kind, REMOVE_MOB_EFFECT, UPDATE_MOB_EFFECT};
pub(super) use live::Change;

fn added_sound(kind: Kind) -> Option<&'static str> {
    match kind {
        Kind::BadOmen => Some("minecraft:event.mob_effect.bad_omen"),
        Kind::TrialOmen => Some("minecraft:event.mob_effect.trial_omen"),
        Kind::RaidOmen => Some("minecraft:event.mob_effect.raid_omen"),
        _ => None,
    }
}

impl Player {
    // MobEffect.onEffectAdded runs on first application, including effects
    // with hidden particles. Updates and login restoration skip this hook.
    pub(super) fn effect_added_sound(&self, session: &Session<'_>, kind: Kind) -> io::Result<()> {
        let Some(name) = added_sound(kind) else {
            return Ok(());
        };
        let sound = session
            .registry
            .id("minecraft:sound_event", name)
            .ok_or_else(|| invalid("missing effect application sound"))?;
        session.world.effects.sound_at(
            self.pose.pos,
            sound,
            crate::protocol::sound::PLAYERS,
            1.,
            1.,
            None,
        );
        Ok(())
    }

    /// A detached profile has no tick history. Login initializes the bit
    /// before publication and only the living tick changes it during play.
    pub(super) fn effect_invisible(&self) -> bool {
        self.life
            .effect_invisible
            .unwrap_or_else(|| self.life.effects.get(Kind::Invisibility).is_some())
    }

    pub(super) fn refresh_effect_invisibility(&mut self) {
        let applied = self.life.effects.get(Kind::Invisibility).is_some();
        self.life.effect_invisible = Some(applied);
        if let Some((false, had_effect)) = self.invisibility_override
            && had_effect != applied
        {
            self.invisibility_override = None;
        }
    }

    pub(super) fn max_health(&self) -> f32 {
        self.attribute_value(crate::attributes::Key::MaxHealth) as f32
    }

    pub(super) fn displayed_max_health(&self) -> f32 {
        if self.life.health_scaled { self.life.health_scale.unwrap_or(20.) as f32 } else { self.max_health() }
    }

    // ServerPlayer.doTick forces CraftPlayer.updateScaledHealth on changes
    // to the effective maximum, in addition to the tracked attribute.
    pub(super) fn sync_max_health(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        if self.life.sent_max_health.unwrap_or(20.) == self.displayed_max_health() {
            return Ok(());
        }
        self.refresh_health_display(session)
    }

    pub(super) fn refresh_health_display(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let max = self.displayed_max_health();
        let mut body = Vec::new();
        crate::protocol::put_varint(&mut body, session.slot.id as usize);
        body.push(1);
        crate::effects::write_max_health(&mut body, session.registry, max, 0)?;
        session.conn.send(crate::armor::UPDATE_ATTRIBUTES, &body)?;
        self.life.sent_max_health = Some(max);
        self.life.sent = None;
        self.sync_health(session)
    }

    pub(super) fn restore_effects(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let events = self
            .life
            .effects
            .iter()
            .map(|effect| Event::Updated(effect.kind))
            .collect();
        self.effect_events(session, events)
    }

    pub(super) fn heal(
        &mut self,
        session: &mut Session<'_>,
        amount: f32,
        reason: &'static str,
    ) -> io::Result<()> {
        let mut delta = f64::from(amount);
        if session.controls.is_some() {
            let response = self.life_event(
                session,
                PlayerControl::Heal {
                    amount,
                    reason,
                    fast: false,
                },
            )?;
            if response.cancelled {
                return Ok(());
            }
            if let Some(LifeChange::Heal(replacement)) = response.life {
                delta = replacement;
            }
        }
        if delta.is_finite() && delta >= 0. {
            self.life.state.health = (f64::from(self.life.state.health) + delta)
                .min(f64::from(self.max_health())) as f32;
        }
        Ok(())
    }

    pub(super) fn effect_events(
        &mut self,
        session: &mut Session<'_>,
        events: Vec<Event>,
    ) -> io::Result<()> {
        self.send_effect_events(session, events, false)
    }

    pub(super) fn tick_effects(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        self.tick_active_effects(session)?;
        // Apply the living flag after expiration, even after the last removal.
        self.refresh_effect_invisibility();
        Ok(())
    }

    fn tick_active_effects(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        for (kind, details) in session.slot.effects.take_beacon_power() {
            if self.abilities.mode != GameMode::Spectator
                && let Some(change) = self.allow_effect(
                    session,
                    kind,
                    Some(details),
                    None,
                    false,
                    crate::play::EffectCause::Beacon,
                )?
                && let Some(event) = change.apply(&mut self.life.effects)?
            {
                self.effect_events(session, vec![event])?;
            }
        }
        if let Some((nausea, slow_fall, launch)) = session.slot.effects.take_sulfur()
            && self.abilities.mode != GameMode::Spectator
        {
            if slow_fall {
                self.life.state.fall_distance = self.life.state.fall_distance.min(1.);
            }
            // The client runs the same LAUNCH_ENTITY_TICKER locally. Only
            // gliding and spin carry a server-side movement vector as well.
            if launch
                && self.ride.is_none()
                && !self.abilities.flying
                && (self.gliding() || self.spinning())
            {
                let mut velocity = self.flight_motion();
                velocity[1] += f64::from(0.2f32);
                self.set_flight_motion(velocity);
                session.tracked_motion(velocity, false)?;
            }
            if nausea {
                let details = crate::effects::Details {
                    duration: 80,
                    amplifier: 0,
                    ambient: true,
                    visible: true,
                    icon: true,
                };
                if let Some(change) = self.allow_effect(
                    session,
                    Kind::Nausea,
                    Some(details),
                    None,
                    false,
                    crate::play::EffectCause::Unknown,
                )? && let Some(event) = change.apply(&mut self.life.effects)?
                {
                    self.effect_events(session, vec![event])?;
                }
            }
        }
        if session.slot.effects.take_conduit_power()
            && self.abilities.mode != GameMode::Spectator
            && (hazards::Contact::at(session, self, false)?.water
                || session.world.rain_on_player(
                    &session.view,
                    self.pose.pos,
                    self.geometry().body(self.pose.pos).max[1],
                ))
        {
            let details = crate::effects::Details {
                duration: 260,
                amplifier: 0,
                ambient: true,
                visible: true,
                icon: true,
            };
            if let Some(change) = self.allow_effect(
                session,
                Kind::ConduitPower,
                Some(details),
                None,
                false,
                crate::play::EffectCause::Conduit,
            )? && let Some(event) = change.apply(&mut self.life.effects)?
            {
                self.effect_events(session, vec![event])?;
            }
        }
        if session.slot.effects.take_darkness()
            && self
                .life
                .effects
                .get(Kind::Darkness)
                .is_none_or(|current| (0..200).contains(&current.current().duration))
        {
            let details = crate::effects::Details {
                duration: 260,
                amplifier: 0,
                ambient: false,
                visible: false,
                icon: false,
            };
            if let Some(change) = self.allow_effect(
                session,
                Kind::Darkness,
                Some(details),
                None,
                false,
                crate::play::EffectCause::Warden,
            )? && let Some(event) = change.apply(&mut self.life.effects)?
            {
                self.effect_events(session, vec![event])?;
            }
        }
        self.hero_effect(session)?;
        self.trial_omen(session)?;
        let age = self.life.age;
        if self.life.effects.get(Kind::BadOmen).is_some()
            || (session.controls.is_some() && self.life.effects.iter().any(|e| e.due(age)))
        {
            // Expiration can remove the just-ticked instance or reorder
            // luck modifiers. Iterate the original keys exactly once.
            let kinds: Vec<_> = self.life.effects.iter().map(|e| e.kind).collect();
            for kind in kinds {
                if self.dead() {
                    break;
                }
                let Some(effect) = self.life.effects.get(kind) else {
                    continue;
                };
                let apply = effect.due(age)
                    && self.allow_tick(session, kind, effect.current().amplifier)?;
                if kind == Kind::BadOmen && apply && self.village_omen(session)? {
                    continue;
                }
                let consumed = kind == Kind::RaidOmen && apply && self.start_raid(session)?;
                let events =
                    self.life
                        .effects
                        .tick_selected(age, false, consumed, Some((kind, apply)));
                self.send_effect_events(session, events, true)?;
            }
            return Ok(());
        }
        let consumed = self.start_raid(session)?;
        let events = self
            .life
            .effects
            .tick_pending(self.life.age, false, consumed);
        self.send_effect_events(session, events, true)
    }

    fn send_effect_events(
        &mut self,
        session: &mut Session<'_>,
        events: Vec<Event>,
        expiring: bool,
    ) -> io::Result<()> {
        // ActiveEffects has already installed the new layer. Clamp before
        // packet I/O so even a disconnect can be saved with the new limit.
        let changed = !events.is_empty();
        if changed {
            self.life.state.health = self.life.state.health.min(self.max_health());
            self.attributes.cap_absorption(&mut self.life.effects);
        }
        let mut removed = false;
        for event in events {
            if self.dead() {
                break;
            }
            let id = session.slot.id;
            let change = match event {
                Event::Added(kind) | Event::Updated(kind) => {
                    let current = self
                        .life
                        .effects
                        .get(kind)
                        .ok_or_else(|| invalid("missing updated effect"))?;
                    let body =
                        current.packet(id, session.registry, matches!(event, Event::Added(_)))?;
                    session.conn.send(UPDATE_MOB_EFFECT, &body)?;
                    if let Event::Added(_) = event {
                        self.effect_added_sound(session, kind)?;
                    }
                    kind
                }
                Event::Removed(kind) => {
                    if expiring {
                        let Some(change) = self.allow_effect(
                            session,
                            kind,
                            None,
                            None,
                            false,
                            EffectCause::Expiration,
                        )?
                        else {
                            continue;
                        };
                        if change.apply(&mut self.life.effects)?.is_none() {
                            continue;
                        }
                        self.life.state.health = self.life.state.health.min(self.max_health());
                        self.attributes.cap_absorption(&mut self.life.effects);
                    }
                    session.conn.send(
                        REMOVE_MOB_EFFECT,
                        &kind.remove_packet(id, session.registry)?,
                    )?;
                    kind
                }
                Event::Hunger(_) => {
                    if self.vulnerable()
                        && let Some(amount) = event.hunger_exhaustion()
                    {
                        self.exhaust(session, "HUNGER_EFFECT", amount)?;
                    }
                    continue;
                }
                Event::Poison => {
                    if self.life.state.health > 1. {
                        self.hurt(session, "magic", 1.)?;
                    }
                    continue;
                }
                Event::Wither => {
                    self.hurt(session, "wither", 1.)?;
                    continue;
                }
                Event::Saturation(amplifier) => {
                    self.add_food(session, i32::from(amplifier) + 1, None)?;
                    continue;
                }
                Event::Regenerate => {
                    if self.life.state.health < self.max_health() {
                        self.heal(session, 1., "MAGIC_REGEN")?;
                    }
                    continue;
                }
                Event::Heal(amount) => {
                    self.heal(session, amount as f32, "MAGIC")?;
                    continue;
                }
                Event::MagicDamage(amount) => {
                    self.hurt(session, "magic", amount.max(0) as f32)?;
                    continue;
                }
                Event::Harm(amount) => {
                    self.hurt(session, "indirect_magic", amount as f32)?;
                    continue;
                }
            };
            if !self.equipment_attribute_keys.is_empty() {
                self.attribute_packet = None;
            }
            if change == Kind::HealthBoost {
                self.sync_max_health(session)?;
            }
            if matches!(change, Kind::Haste | Kind::MiningFatigue) {
                self.sync_attack_speed(session)?;
            } else if let Some(body) = self.life.effects.attribute_packet_with_modifiers(
                change,
                id,
                session.registry,
                self.living_modifiers(),
            )? {
                session.conn.send(crate::armor::UPDATE_ATTRIBUTES, &body)?;
            }
            if change == Kind::SlowFalling && self.life.effects.level(change) > 0 {
                self.life.state.fall_distance = 0.;
            }
            if matches!(event, Event::Removed(_)) {
                removed = true;
            } else {
                self.advance_effects(session)?;
            }
        }
        // ServerPlayer.onEffectsRemoved fires once after a bulk removal.
        if removed {
            self.advance_effects(session)?;
        }
        if changed && session.player_details {
            let flags = self.metadata(&session.world.visual_settings()).flags;
            session
                .slot
                .refresh_plugin_state(self.plugin_snapshot(flags));
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn timed_omens_and_hero_preserve_effects_and_particle_payloads() -> io::Result<()> {
    use crate::effects::{ActiveEffects, Details, Instance};

    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    for (kind, particle, color) in [
        (Kind::BadOmen, "minecraft:entity_effect", Some(745784u32)),
        (Kind::TrialOmen, "minecraft:trial_omen", None),
        (Kind::RaidOmen, "minecraft:raid_omen", None),
        (
            Kind::HeroOfTheVillage,
            "minecraft:entity_effect",
            Some(4521796),
        ),
    ] {
        let mut effects = ActiveEffects::default();
        let details = Details {
            duration: 2,
            amplifier: 1,
            ambient: false,
            visible: false,
            icon: false,
        };
        assert_eq!(effects.give(kind, details)?, Some(Event::Added(kind)));
        assert_eq!(effects.give(kind, details)?, None);
        let current = effects.get(kind).unwrap();
        current.packet(1, &registry, true)?;
        assert_eq!(&Instance::from_nbt(&current.to_nbt())?, current);
        assert!(effects.tick(1).is_empty());
        assert_eq!(effects.tick(2), [Event::Removed(kind)]);
        if kind == Kind::HeroOfTheVillage {
            assert_eq!(added_sound(kind), None);
        } else {
            let name = added_sound(kind).unwrap();
            assert!(registry.id("minecraft:sound_event", name).is_some());
        }
        for ambient in [false, true] {
            let mut expected = vec![];
            let id = registry.id("minecraft:particle_type", particle).unwrap();
            put_varint(&mut expected, id as usize);
            if let Some(rgb) = color {
                let alpha = if ambient { 38 } else { 255 };
                expected.extend((rgb | (alpha << 24)).to_be_bytes());
            }
            let mut actual = vec![];
            transfer::particle(&mut actual, &registry, kind, ambient)?;
            assert_eq!(actual, expected);
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn native_invisibility_waits_for_living_tick_after_add_and_last_removal() -> io::Result<()> {
    use crate::effects::{Details, Kind};
    super::containers::with_menu_session(
        &PlaySettings {
            player_details: true,
            ..Default::default()
        },
        |player, session| {
            let players = session.slot.roster.entities();
            let id = session.slot.id;
            let flags = || players.plugin_player_state(id, 11).unwrap() & 32 != 0;
            let details = Details {
                duration: -1,
                amplifier: 0,
                ambient: false,
                visible: false,
                icon: true,
            };
            for add in [true, false] {
                let owner = players.clone();
                session.slot.on_owner(&session.world.live, move || {
                    assert!(
                        owner
                            .plugin_change_effect(
                                id,
                                Kind::Invisibility,
                                add.then_some(details),
                                |old, _| {
                                    assert_eq!(old.is_none(), add);
                                    Some(true)
                                }
                            )
                            .unwrap()
                    );
                    assert_eq!(
                        owner
                            .plugin_effects(id)
                            .unwrap()
                            .get(Kind::Invisibility)
                            .is_some(),
                        add
                    );
                    assert_eq!(owner.plugin_player_state(id, 11).unwrap() & 32 != 0, !add);
                })?;
                player.poll_commands(session)?;
                assert_eq!(flags(), !add);
                player.tick_effects(session)?;
                session.publish(player);
                assert_eq!(flags(), add);
                assert_eq!(
                    player.metadata(&session.world.visual_settings()).flags & 32 != 0,
                    add
                );
            }
            for invisible in [true, false] {
                let owner = players.clone();
                session.slot.on_owner(&session.world.live, move || {
                    assert!(
                        owner
                            .plugin_edit_player_state(id, 10, i32::from(invisible))
                            .unwrap()
                    );
                    assert_eq!(
                        owner.plugin_player_state(id, 11).unwrap() & 32 != 0,
                        invisible
                    );
                })?;
                player.poll_commands(session)?;
                assert_eq!(flags(), invisible);
                player.tick_effects(session)?;
                session.publish(player);
                assert_eq!(flags(), invisible);
            }
            Ok(())
        },
    )
}
