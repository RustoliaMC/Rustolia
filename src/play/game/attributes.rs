//! Base values and modifiers for the player's materialized attributes.
//! Equipment, active effects and movement modes are sampled live. Their
//! modifiers must never become permanent entries in player data.
use super::{GameMode, Player, Session, attack};
use crate::armor::ArmorStats;
use crate::attributes::{Key, Native};
use std::{io, sync::Arc};

impl Player {
    pub(super) fn native_attribute(&self, key: Key, stats: ArmorStats, legacy: bool) -> Native {
        let mut native = Native::new(match key {
            Key::MaxHealth => 20.,
            Key::AttackDamage | Key::BreakSpeed | Key::FallDamage => 1.,
            Key::AttackSpeed if legacy => 20.,
            Key::AttackSpeed => 4.,
            Key::MovementSpeed => f64::from(self.abilities.walk_speed),
            Key::BlockRange => 4.5,
            Key::EntityRange | Key::SafeFall => 3.,
            Key::Jump => f64::from(0.42f32),
            Key::Submerged => 0.2,
            Key::Sneaking => 0.3,
            Key::Transmit | Key::Receive => 6.0e7,
            Key::Armor | Key::Toughness | Key::Luck | Key::Efficiency | Key::Sweep => 0.,
            _ => key.common_base().expect("living attribute"),
        });
        if key == Key::AttackSpeed && legacy {
            return native;
        }
        let creative = self.abilities.mode == GameMode::Creative;
        match key {
            Key::Armor | Key::Toughness | Key::Resistance => native.equipment(key, stats),
            Key::AttackDamage | Key::AttackSpeed => {
                if let Some(held) = &self.inventory[self.selected] {
                    let (damage, speed, wear) = attack::properties(&held.id);
                    if wear != 0 {
                        if key == Key::AttackDamage {
                            native.add("minecraft:base_attack_damage", f64::from(damage - 1.), 0)
                        } else {
                            native.add("minecraft:base_attack_speed", f64::from(speed), 0)
                        }
                    }
                }
            }
            Key::MovementSpeed => {
                let soul = self.soul_speed();
                if soul != 0. {
                    native.add(crate::effects::ActiveEffects::SOUL_SPEED, soul, 0)
                }
            }
            Key::Movement if self.soul_speed() != 0. => {
                native.add(crate::effects::ActiveEffects::SOUL_SPEED, 1., 0)
            }
            Key::BlockRange if creative => {
                native.add("minecraft:creative_mode_block_range", 0.5, 0)
            }
            Key::EntityRange if creative => {
                native.add("minecraft:creative_mode_entity_range", 2., 0)
            }
            Key::Sweep => {
                let n = self.inventory[self.selected]
                    .as_ref()
                    .map_or(0., |item| f32::from(item.enchantment("sweeping_edge")));
                if n > 0. {
                    native.add(
                        "minecraft:enchantment.sweeping_edge/mainhand",
                        f64::from(n / (n + 1.)),
                        0,
                    )
                }
            }
            Key::Transmit if self.motion.stance == crate::play::roster::Stance::Crouching => {
                native.add("minecraft:waypoint_transmit_range_crouch", -1., 2);
            }
            Key::Submerged
            | Key::Efficiency
            | Key::Oxygen
            | Key::Sneaking
            | Key::Water
            | Key::Burning
            | Key::Explosion => native.passives(key, self.passives()),
            _ => {}
        }
        native.effect(key, &self.life.effects);
        if key == Key::MovementSpeed && self.motion.sprint {
            native.add("minecraft:sprinting", f64::from(0.3f32), 2);
        }
        native
    }

    pub(super) fn live_attribute(&self, key: Key, session: &Session<'_>) -> io::Result<Native> {
        let stats = if matches!(key, Key::Armor | Key::Toughness | Key::Resistance) {
            session
                .armor
                .map(|a| a.stats(&self.inventory, session.registry))
                .transpose()?
                .unwrap_or_default()
        } else {
            ArmorStats::default()
        };
        let legacy = key == Key::AttackSpeed
            && session
                .world
                .combat_settings()
                .restore_old_attack_delay_mechanics;
        Ok(self.native_attribute(key, stats, legacy))
    }

    pub(super) fn command_value(&self, key: Key, ordinary: f64) -> f64 {
        if !self.attributes.has(key) {
            return ordinary;
        }
        self.attributes
            .value(key, &self.native_attribute(key, self.life.armor, false))
    }

    pub(super) fn ignite_ticks(&self, ticks: i32) -> i32 {
        crate::attributes::Attributes::ignite_ticks(
            self.command_value(Key::Burning, self.passives().burning_time()),
            ticks,
        )
    }

    pub(super) fn publish_attributes(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        if self.attributes.empty() {
            return Ok(());
        }
        let stats = if self.attributes.has(Key::Armor) || self.attributes.has(Key::Toughness) {
            self.equipment_attribute_stats(session)?
        } else {
            ArmorStats::default()
        };
        let legacy = self.attributes.has(Key::AttackSpeed)
            && session
                .world
                .combat_settings()
                .restore_old_attack_delay_mechanics;
        if let Some(body) = self.command_attributes_packet(session, stats, legacy)?
            && self.attribute_packet.as_deref() != Some(body.as_slice())
        {
            session.conn.send(crate::armor::UPDATE_ATTRIBUTES, &body)?;
            self.cache_attributes(session, Some(body));
        }
        Ok(())
    }

    pub(super) fn equipment_attribute_stats(
        &self,
        session: &Session<'_>,
    ) -> io::Result<ArmorStats> {
        Ok(session
            .armor
            .map(|armor| armor.stats(&self.inventory, session.registry))
            .transpose()?
            .unwrap_or_default())
    }

    pub(super) fn command_attributes_packet(
        &self,
        session: &Session<'_>,
        stats: ArmorStats,
        legacy: bool,
    ) -> io::Result<Option<Vec<u8>>> {
        self.attributes.player_delta(
            session.slot.id,
            session.registry,
            |key| self.native_attribute(key, stats, legacy),
            self.max_health(),
        )
    }

    pub(super) fn cache_attributes(&mut self, session: &Session<'_>, body: Option<Vec<u8>>) {
        self.attribute_packet = body.map(Arc::from);
        session
            .slot
            .publish_attributes(self.attribute_packet.clone());
    }
}
