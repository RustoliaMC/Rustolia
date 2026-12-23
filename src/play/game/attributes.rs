//! Base values and modifiers for the player's materialized attributes.
//! Equipment, active effects and movement modes are sampled live. Their
//! modifiers must never become permanent entries in player data.
use super::{GameMode, Player, Session, attack};
use crate::armor::{self, ArmorStats};
use crate::attributes::{Key, Native};
use crate::chunk_wire::ChunkIds;
use std::{io, sync::Arc};

const BASE_ATTACK_DAMAGE: f64 = 1.;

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
            if self.attributes.has(Key::MovementSpeed)
                || self.equipment_attribute_keys.contains(&Key::MovementSpeed)
                || self.equipment_affected(Key::MovementSpeed)
            {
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
            Key::AttackDamage => BASE_ATTACK_DAMAGE,
            Key::BreakSpeed | Key::FallDamage => 1.,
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
        self.apply_equipment_attributes(&mut native, key, stats);
        native.effect(key, &self.life.effects);
        if key == Key::MovementSpeed && self.motion.sprint {
            native.add("minecraft:sprinting", f64::from(0.3f32), 2);
        }
        native
    }

    pub(super) fn equipped_stacks(&self) -> [Option<&crate::player_data::Item>; 8] {
        armor::equipment_stacks(&self.inventory, self.selected, &self.hidden_equipment)
    }

    fn apply_equipment_attributes(&self, native: &mut Native, key: Key, stats: ArmorStats) {
        for (index, (slot, stack)) in armor::EQUIPMENT_SLOTS
            .into_iter()
            .zip(self.equipped_stacks())
            .enumerate()
        {
            if let Some(stack) = stack.filter(|item| armor::overrides_attributes(item)) {
                armor::apply_direct_attributes(native, key, &armor::direct_attributes(stack), slot);
            } else if index == 0 && matches!(key, Key::AttackDamage | Key::AttackSpeed) {
                if let Some(stack) = stack {
                    let (damage, speed, wear) = attack::properties(&stack.id);
                    if wear != 0 {
                        let (id, amount) = if key == Key::AttackDamage {
                            ("minecraft:base_attack_damage", damage - 1.)
                        } else {
                            ("minecraft:base_attack_speed", speed)
                        };
                        native.add_equipment(id.into(), f64::from(amount), 0);
                    }
                }
            } else if (2..6).contains(&index) {
                stats.add_native_slot(native, key, index - 2);
            }
        }
    }

    fn direct_equipment_keys(&self) -> Vec<Key> {
        let mut keys = Vec::new();
        for (slot, item) in armor::EQUIPMENT_SLOTS
            .into_iter()
            .zip(self.equipped_stacks())
        {
            let Some(item) = item.filter(|item| armor::overrides_attributes(item)) else {
                continue;
            };
            // Removing the component can affect the vanilla hand or armor attributes.
            // Include a reset even if the replacement component is empty.
            let defaults: &[Key] = match slot {
                crate::item_components_crafting::equipment::EquipmentSlot::Mainhand
                    if attack::properties(&item.id).2 != 0 =>
                {
                    &[Key::AttackDamage, Key::AttackSpeed]
                }
                slot if slot.is_armor() => &[Key::Armor, Key::Toughness, Key::Resistance],
                _ => &[],
            };
            for key in defaults.iter().copied().chain(
                armor::direct_attributes(item)
                    .for_slot(slot)
                    .filter_map(|modifier| {
                        Key::parse(modifier.attribute.as_str()).filter(|key| key.player())
                    }),
            ) {
                if !keys.contains(&key) {
                    keys.push(key);
                }
            }
        }
        keys
    }

    pub(super) fn equipment_affected(&self, key: Key) -> bool {
        let stacks = self.equipped_stacks();
        if key == Key::Armor || key == Key::Toughness || key == Key::Resistance {
            if stacks[2..7]
                .iter()
                .flatten()
                .any(|item| armor::overrides_attributes(item))
            {
                return true;
            }
        }
        if matches!(key, Key::AttackDamage | Key::AttackSpeed)
            && stacks[0].is_some_and(|item| {
                armor::overrides_attributes(item) && attack::properties(&item.id).2 != 0
            })
        {
            return true;
        }
        armor::EQUIPMENT_SLOTS
            .into_iter()
            .zip(stacks)
            .any(|(slot, stack)| {
                stack
                    .filter(|item| armor::overrides_attributes(item))
                    .is_some_and(|item| {
                        armor::direct_attributes(item)
                            .for_slot(slot)
                            .any(|modifier| modifier.attribute.as_str() == key.id())
                    })
            })
    }

    pub(super) fn base_attack_damage(&self) -> f32 {
        self.attributes.base(Key::AttackDamage, BASE_ATTACK_DAMAGE) as f32
    }

    pub(super) fn attribute_value(&self, key: Key) -> f64 {
        self.attributes
            .value(key, &self.native_attribute(key, self.life.armor, false))
    }

    pub(super) fn scale(&self) -> f32 {
        if self.equipment_affected(Key::Scale) {
            self.attribute_value(Key::Scale) as f32
        } else {
            self.attributes.scale()
        }
    }

    pub(super) fn equipped_friction(&self, key: Key, original: f32) -> f32 {
        let modifier = self.command_value(key, 1.) as f32;
        (1. - (1. - original) * modifier).clamp(0., 1.)
    }

    pub(super) fn cap_equipped_absorption(&mut self) {
        if self.life.effects.absorption() > 0.
            && (self.equipment_affected(Key::MaxAbsorption)
                || self.equipment_attribute_keys.contains(&Key::MaxAbsorption))
        {
            let max = self.attribute_value(Key::MaxAbsorption) as f32;
            self.life.effects.limit_absorption(max);
        }
    }

    pub(super) fn resolve_armor_attributes(&self, mut stats: ArmorStats) -> ArmorStats {
        if !self
            .equipped_stacks()
            .iter()
            .flatten()
            .any(|item| armor::overrides_attributes(item))
        {
            self.attributes.apply_armor(&mut stats, 0.);
            self.attributes.apply_resistance(&mut stats);
            return stats;
        }
        let value = |key| {
            self.attributes
                .value(key, &self.native_attribute(key, stats, false))
        };
        let (armor, toughness, resistance) = (
            value(Key::Armor),
            value(Key::Toughness),
            value(Key::Resistance),
        );
        stats.armor = armor as i32;
        stats.toughness = toughness as f32;
        stats.knockback_resistance = resistance as f32;
        stats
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
        if key == Key::Gravity && self.life.controls.no_gravity {
            return 0.;
        }
        if self.attributes.has(key) || self.equipment_affected(key) {
            self.attribute_value(key)
        } else {
            ordinary
        }
    }

    pub(super) fn ignite_ticks(&self, ticks: i32) -> i32 {
        crate::attributes::Attributes::ignite_ticks(
            self.command_value(Key::Burning, self.passives().burning_time()),
            ticks,
        )
    }

    pub(super) fn publish_attributes(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        for key in self.direct_equipment_keys() {
            if !self.equipment_attribute_keys.contains(&key) {
                self.equipment_attribute_keys.push(key);
            }
        }
        if self.attributes.empty() && self.equipment_attribute_keys.is_empty() {
            return Ok(());
        }
        let stats = if self.attributes.has(Key::Armor)
            || self.attributes.has(Key::Toughness)
            || self
                .equipment_attribute_keys
                .iter()
                .any(|key| matches!(key, Key::Armor | Key::Toughness))
        {
            self.equipment_attribute_stats(session)?
        } else {
            ArmorStats::default()
        };
        let legacy = session
            .world
            .combat_settings()
            .restore_old_attack_delay_mechanics;
        if let Some(body) = self.command_attributes_packet(session, stats, legacy, self.max_health())?
            && self.attribute_packet.as_deref() != Some(body.as_slice())
        {
            if self.life.health_scaled {
                if let Some(display) = self.command_attributes_packet(session, stats, legacy, self.displayed_max_health())? {
                    session.conn.send(crate::armor::UPDATE_ATTRIBUTES, &display)?;
                }
            } else {
                session.conn.send(crate::armor::UPDATE_ATTRIBUTES, &body)?;
            }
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
        max_health: f32,
    ) -> io::Result<Option<Vec<u8>>> {
        let mut equipment_keys = self.equipment_attribute_keys.clone();
        for key in self.direct_equipment_keys() {
            if !equipment_keys.contains(&key) {
                equipment_keys.push(key);
            }
        }
        self.attributes.player_delta(
            session.slot.id,
            session.registry,
            |key| self.native_attribute(key, stats, legacy),
            max_health,
            &equipment_keys,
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

#[test]
fn stack_attribute_patches_replace_defaults_and_follow_equipped_slots() -> io::Result<()> {
    use crate::components::{ComponentValueCodec, NbtValues};
    use crate::nbt::Tag;
    use crate::player_data::Item;
    use serde_json::json;

    let component = "minecraft:attribute_modifiers";
    let patch = |item: &mut Item, json| -> io::Result<()> {
        item.insert_patch_component(component, NbtValues.decode_json(component, &json)?);
        Ok(())
    };
    let mut sword = Item::new("diamond_sword", 1)?;
    let mut player = Player::default();
    player.inventory[0] = Some(sword.clone());
    assert_eq!(player.attribute_value(Key::AttackDamage), 7.);
    patch(
        &mut sword,
        json!([
            {"type":"attack_damage","id":"test:damage","amount":5.0,"operation":"add_value","slot":"mainhand"},
            {"type":"attack_damage","id":"test:base","amount":0.5,"operation":"add_multiplied_base","slot":"hand"},
            {"type":"attack_speed","id":"test:speed","amount":0.5,"operation":"add_multiplied_total"},
            {"type":"max_health","id":"test:health","amount":6.0,"operation":"add_value","slot":"hand"},
            {"type":"scale","id":"test:scale","amount":0.5,"operation":"add_multiplied_total","slot":"mainhand"}
        ]),
    )?;
    let mut offhand = Item::new("shield", 1)?;
    patch(
        &mut offhand,
        json!([
            {"type":"attack_damage","id":"test:damage","amount":7.0,"operation":"add_value","slot":"offhand"},
            {"type":"attack_damage","id":"test:total","amount":1.0,"operation":"add_multiplied_total","slot":"offhand"}
        ]),
    )?;
    player.inventory[0] = Some(sword);
    player.inventory[40] = Some(offhand);
    assert_eq!(player.attribute_value(Key::AttackDamage), 24.);
    assert_eq!(player.attack_speed(), 6.);
    assert_eq!(player.max_health(), 26.);
    assert_eq!(player.scale(), 1.5);
    assert!(player.direct_equipment_keys().contains(&Key::AttackSpeed));

    let mut cleared = Item::new("diamond_sword", 1)?;
    cleared.insert_patch_component(&format!("!{component}"), Tag::Compound(Default::default()));
    player.inventory[1] = Some(cleared);
    player.selected = 1;
    player.inventory[40] = None;
    assert_eq!(player.attribute_value(Key::AttackDamage), 1.);
    assert_eq!(player.attack_speed(), 4.);
    assert_eq!(player.max_health(), 20.);
    assert_eq!(player.scale(), 1.);
    assert!(player.attributes.empty());
    Ok(())
}

#[test]
fn saved_and_replaced_equipment_syncs_modifier_values_and_removals() -> io::Result<()> {
    use crate::components::{ComponentValueCodec, NbtValues};
    use crate::player_data::{Item, PlayerData, PlayerPose};
    use serde_json::json;

    super::mining::tests::with_event_session(Default::default(), |player, session, _| {
        let key = "minecraft:attribute_modifiers";
        let mut stack = Item::new("diamond_sword", 1)?;
        stack.insert_patch_component(key, NbtValues.decode_json(key, &json!([
            {"type":"attack_speed","id":"test:quick","amount":2.0,"operation":"add_value","slot":"mainhand"}
        ]))?);
        let mut armor = Item::new("diamond_boots", 1)?;
        armor.insert_patch_component(key, NbtValues.decode_json(key, &json!([
            {"type":"armor","id":"test:armor","amount":6.0,"operation":"add_value","slot":"armor"},
            {"type":"armor_toughness","id":"test:toughness","amount":2.0,"operation":"add_value","slot":"head"}
        ]))?);
        let uuid = [1; 16];
        let mut data = PlayerData::new_creative("Equipment", uuid, PlayerPose::default())?;
        data.set_stack(0, Some(stack))?;
        data.set_stack(1, Some(Item::new("diamond_sword", 1)?))?;
        data.set_stack(36, Some(armor))?;
        let data = PlayerData::from_nbt(data.into_nbt(), uuid)?;
        assert!(data.attributes()?.empty());
        player.inventory = std::array::from_fn(|i| data.inventory(i).unwrap().clone());
        let table = crate::armor::Armor::load(crate::armor::VANILLA_ARMOR, session.registry)?;
        let stats = table.stats(&player.inventory, session.registry)?;
        assert_eq!(stats.armor, 6);
        assert_eq!(stats.toughness, 0.);
        let registry = session.registry;
        let packet_speed = |player: &Player, expected: &str| -> io::Result<f64> {
            let mut packet = player.attribute_packet.as_deref().unwrap();
            crate::protocol::varint(&mut packet, 5)?;
            let speed = registry
                .id("minecraft:attribute", Key::AttackSpeed.id())
                .unwrap();
            let count = crate::protocol::varint(&mut packet, 5)?;
            for _ in 0..count {
                let id = crate::protocol::varint(&mut packet, 5)?;
                let base = f64::from_be_bytes(super::read(&mut packet)?);
                let mods = crate::protocol::varint(&mut packet, 5)?;
                for _ in 0..mods {
                    let modifier = crate::protocol::read_string(&mut packet, 1024)?;
                    let amount = f64::from_be_bytes(super::read(&mut packet)?);
                    let [op] = super::read(&mut packet)?;
                    if id == speed && modifier == expected {
                        assert_eq!(op, 0);
                        return Ok(base + amount);
                    }
                }
            }
            Err(io::Error::other("missing attack speed modifier"))
        };
        player.publish_attributes(session)?;
        assert_eq!(packet_speed(player, "test:quick")?, 6.);
        player.selected = 1;
        player.publish_attributes(session)?;
        assert_eq!(
            packet_speed(player, "minecraft:base_attack_speed")?,
            4. + f64::from(-2.4f32)
        );
        assert_eq!(player.attack_speed(), 4. + f64::from(-2.4f32));
        assert!(crate::menu::supported_with_registry(
            player.inventory[0].as_ref().unwrap(),
            registry
        ));
        Ok(())
    })
}
