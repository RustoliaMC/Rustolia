//! Base values and modifiers for the player's materialized attributes.
//! Equipment, active effects and movement modes are sampled live. Their
//! modifiers must never become permanent entries in player data.
use super::{GameMode, Player, Session, attack};
use crate::armor::ArmorStats;
use crate::attributes::{Key, Native};
use crate::chunk_wire::ChunkIds;
use std::{io, sync::Arc};

pub(super) fn interaction_buffer(settings: &super::PlaySettings) -> f64 {
    settings
        .paper
        .as_ref()
        .and_then(|paper| {
            paper
                .global
                .loaded
                .document
                .get(&["misc", "client-interaction-leniency-distance"])
        })
        .and_then(|value| value.as_f64())
        .filter(|value| value.is_finite())
        .unwrap_or(3.)
}

pub(in crate::play) fn entity_in_reach(
    eye: [f64; 3],
    bounds: crate::registry::CollisionBox,
    reach: f64,
) -> bool {
    (0..3)
        .map(|i| (eye[i] - eye[i].clamp(bounds.min[i], bounds.max[i])).powi(2))
        .sum::<f64>()
        < reach * reach
}

impl Player {
    pub(super) fn entity_eye(&self) -> [f64; 3] {
        let mut eye = self.pose.pos;
        eye[1] += self.geometry().eye();
        eye
    }

    pub(super) fn entity_reach(&self, buffer: f64) -> f64 {
        self.attributes.value(
            Key::EntityRange,
            &self.native_attribute(Key::EntityRange, self.life.armor, false),
        ) + buffer
    }

    pub(super) fn mount_menu_reach(&self) -> f64 {
        self.entity_reach(4.)
    }

    pub(super) fn living_modifiers(&self) -> crate::effects::LivingModifiers {
        crate::effects::LivingModifiers::of(
            &self.life.effects,
            self.abilities.walk_speed,
            self.motion.sprint,
            self.soul_speed(),
        )
        .frost(self.life.frost)
    }

    pub(super) fn update_frost(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let ticks = self.life.exposure.frozen;
        let frost = if ticks > 0 && {
            let [x, y, z] = self.pose.pos;
            let [dx, dz] = self.attack.horizontal;
            let below = self.supporting_pos(session, self.pose, [x - dx, y, z - dz], 0.2);
            session
                .view
                .block(below)
                .is_some_and(|state| !session.registry.is_air(&state))
        } {
            -0.05f32 * (ticks.min(140) as f32 / 140.)
        } else {
            0.
        };
        if self.life.frost != frost {
            self.life.frost = frost;
            if self.attributes.has(Key::MovementSpeed) {
                return self.publish_attributes(session);
            }
            let mut body = crate::drops::wire::header(session.slot.id);
            body.push(1);
            self.living_modifiers().write(
                &mut body,
                crate::effects::Kind::Speed,
                session.registry,
            )?;
            session.conn.send(crate::armor::UPDATE_ATTRIBUTES, &body)?;
        }
        Ok(())
    }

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
                if self.life.frost != 0. {
                    native.add("minecraft:powder_snow", f64::from(self.life.frost), 0)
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

#[test]
fn live_entity_reach_uses_creative_and_command_modifiers_with_strict_bounds() {
    let mut player = Player::default();
    player.abilities.change_mode(GameMode::Survival, true);
    assert_eq!(player.entity_reach(3.), 6.);
    player.attributes.set(Key::EntityRange, 1.);
    assert_eq!(player.entity_reach(3.), 4.);
    player.abilities.change_mode(GameMode::Creative, true);
    assert_eq!(player.entity_reach(3.), 6.);
    player.attributes.add(
        Key::EntityRange,
        1.,
        crate::attributes::Modifier {
            id: "test:reach".into(),
            amount: 3.,
            op: 0,
        },
    );
    let bounds = crate::registry::CollisionBox {
        min: [9., -1., -1.],
        max: [10., 1., 1.],
    };
    assert_eq!(player.entity_reach(3.), 9.);
    assert!(!entity_in_reach([0.; 3], bounds, player.entity_reach(3.)));
    assert!(entity_in_reach([0.; 3], bounds, player.mount_menu_reach()));
}
