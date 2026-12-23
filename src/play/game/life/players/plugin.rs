//! Owner callbacks submit bounded edits. The connection applies them before
//! incoming player hits, without holding the inbox across I/O or callbacks.
use super::*;
use crate::attributes::{Attributes, Key, Native};
use crate::play::PluginBlockError::{self, Unavailable};
use crate::player_data::PlayerData;
use std::sync::Mutex;

enum Edit {
    Sneak(bool),
    Sprint(bool),
    ResetAttack,
    ResetFlying,
    Arrows(i32),
    Refresh(BuiltinDimension, ChunkPos),
    StationInput(i32, usize, Option<Box<crate::player_data::Item>>),
    Open {
        dimension: BuiltinDimension,
        token: i32,
        station: Option<([i32; 3], &'static str)>,
        merchant: Option<(i32, [u8; 16])>,
        force: bool,
        complete: Option<crate::play::roster::PluginMenuCallback>,
    },
    OpenCustomMerchant {
        dimension: BuiltinDimension,
        token: i32,
        title: crate::nbt::Tag,
        offers: Vec<crate::trading::Offer>,
        complete: crate::play::roster::PluginMenuCallback,
    },
    MerchantOffers(i32, Vec<crate::trading::Offer>),
    Save,
    Load,
    Health(f32),
    Damage {
        amount: f32,
        actors: [i32; 2],
        at: Option<[f64; 3]>,
        kind: &'static str,
    },
    Attribute(Key, String),
    Absorption(f32),
    Invulnerable(bool),
    Ticks(i32),
    Maximum(i32),
    Last(f32),
}

#[derive(Default)]
struct Living {
    attack: (f32, bool),
    invulnerable: bool,
    cooldown: PlayerCooldown,
    absorption: Option<f32>,
    health: Option<f32>,
    applying_damage: bool,
    attributes: Attributes,
    sampled: Vec<(Key, Native)>,
    edits: Vec<Edit>,
}

impl Living {
    fn push(&mut self, edit: Edit) -> Result<(), PluginBlockError> {
        if self.edits.len() >= command::mailbox::CAPACITY {
            return Err(Unavailable);
        }
        self.edits.push(edit);
        Ok(())
    }
}

type Inbox = Arc<Mutex<Living>>;
struct Login {
    players: PlayerEntities,
    id: i32,
    inbox: Inbox,
}

// Roster IDs are scoped to a server and change on reconnect. PlayerEntities
// has a weak roster reference, so a retired login cannot keep a world alive.
static LOGINS: Mutex<Vec<Login>> = Mutex::new(Vec::new());

impl PlayerEntities {
    fn living_inbox(&self, id: i32, create: bool) -> Option<Inbox> {
        let mut logins = LOGINS.lock().ok()?;
        if let Some(login) = logins
            .iter()
            .find(|login| login.id == id && Arc::ptr_eq(&self.limits, &login.players.limits))
        {
            return Some(login.inbox.clone());
        }
        if !create {
            return None;
        }
        logins.retain(|login| login.players.plugin_player_uuid(login.id).is_some());
        self.plugin_player_uuid(id)?;
        let inbox = Arc::new(Mutex::new(Living::default()));
        logins.push(Login {
            players: self.clone(),
            id,
            inbox: inbox.clone(),
        });
        Some(inbox)
    }

    pub(crate) fn plugin_attack_status(&self, id: i32) -> Option<(f32, bool)> {
        self.plugin_player_uuid(id)?;
        let inbox = self.living_inbox(id, true)?;
        Some(inbox.lock().ok()?.attack)
    }

    pub fn plugin_refresh_chunk(&self, id: i32, dimension: BuiltinDimension, pos: ChunkPos) -> bool {
        let Some(inbox) = self.living_inbox(id, true) else { return false };
        inbox.lock().is_ok_and(|mut state| state.push(Edit::Refresh(dimension, pos)).is_ok())
    }

    pub(crate) fn plugin_station_input(
        &self,
        id: i32,
        token: i32,
        slot: usize,
        item: Option<crate::player_data::Item>,
    ) -> Result<(), PluginBlockError> {
        self.check_plugin_owner(id)?;
        let inbox = self.living_inbox(id, true).ok_or(Unavailable)?;
        let mut state = inbox.lock().map_err(|_| Unavailable)?;
        state.push(Edit::StationInput(token, slot, item.map(Box::new)))
    }

    pub(crate) fn plugin_request_menu(
        &self,
        id: i32,
        station: Option<([i32; 3], &'static str)>,
        merchant: Option<(i32, [u8; 16])>,
        force: bool,
    ) -> Result<u64, PluginBlockError> {
        self.request_menu(id, station, merchant, force, None)
    }

    pub fn plugin_request_java_menu(
        &self,
        id: i32,
        station: Option<([i32; 3], &'static str)>,
        merchant: Option<(i32, [u8; 16])>,
        force: bool,
        complete: crate::play::roster::PluginMenuCallback,
    ) -> Result<i32, PluginBlockError> {
        self.request_menu(id, station, merchant, force, Some(complete)).map(|handle| handle as i32)
    }

    fn request_menu(
        &self,
        id: i32,
        station: Option<([i32; 3], &'static str)>,
        merchant: Option<(i32, [u8; 16])>,
        force: bool,
        complete: Option<crate::play::roster::PluginMenuCallback>,
    ) -> Result<u64, PluginBlockError> {
        self.check_plugin_owner(id)?;
        let token = Self::reserve_menu_token();
        let dimension = self.dimension(id).ok_or(Unavailable)?;
        let inbox = self.living_inbox(id, true).ok_or(Unavailable)?;
        inbox.lock().map_err(|_| Unavailable)?.push(Edit::Open {
            dimension, token, station, merchant, force, complete,
        })?;
        Ok(((id as u64) << 32) | u64::from(token as u32))
    }

    pub fn plugin_request_custom_merchant(
        &self,
        id: i32,
        title: crate::nbt::Tag,
        offers: Vec<crate::trading::Offer>,
        complete: crate::play::roster::PluginMenuCallback,
    ) -> Result<i32, PluginBlockError> {
        self.check_plugin_owner(id)?;
        let dimension = self.dimension(id).ok_or(Unavailable)?;
        let token = Self::reserve_menu_token();
        let inbox = self.living_inbox(id, true).ok_or(Unavailable)?;
        inbox.lock().map_err(|_| Unavailable)?.push(Edit::OpenCustomMerchant {
            dimension, token, title, offers, complete,
        })?;
        Ok(token)
    }

    pub fn plugin_update_merchant_offers(
        &self,
        id: i32,
        token: i32,
        offers: Vec<crate::trading::Offer>,
    ) -> Result<(), PluginBlockError> {
        self.check_plugin_owner(id)?;
        let inbox = self.living_inbox(id, true).ok_or(Unavailable)?;
        let mut state = inbox.lock().map_err(|_| Unavailable)?;
        state.push(Edit::MerchantOffers(token, offers))
    }

    pub fn plugin_living_properties(&self, id: i32) -> Option<[i32; 6]> {
        self.plugin_player_uuid(id)?;
        let absorption = self.plugin_effects(id)?.absorption();
        let inbox = self.living_inbox(id, true)?;
        let state = inbox.lock().ok()?;
        Some([
            i32::from(state.invulnerable) | (i32::from(state.applying_damage) << 5),
            state.cooldown.remaining,
            state.cooldown.maximum,
            state.cooldown.last.to_bits() as i32,
            state.absorption.unwrap_or(absorption).to_bits() as i32,
            state.health.unwrap_or(f32::NAN).to_bits() as i32,
        ])
    }

    pub fn plugin_edit_living(
        &self,
        id: i32,
        field: i32,
        value: i32,
    ) -> Result<bool, PluginBlockError> {
        self.check_plugin_owner(id)?;
        let inbox = self.living_inbox(id, true).ok_or(Unavailable)?;
        let mut state = inbox.lock().map_err(|_| Unavailable)?;
        let amount = f32::from_bits(value as u32);
        match field {
            4 if matches!(value, 0 | 1) => {
                state.push(Edit::Invulnerable(value == 1))?;
                state.invulnerable = value == 1;
            }
            11 => {
                state.push(Edit::Ticks(value))?;
                state.cooldown.remaining = value;
            }
            12 => {
                state.push(Edit::Maximum(value))?;
                state.cooldown.maximum = value;
            }
            13 if amount.is_finite() => {
                state.push(Edit::Last(amount))?;
                state.cooldown.last = amount;
            }
            14 if amount.is_finite() && amount >= 0. => {
                let effects = self.plugin_effects(id).ok_or(Unavailable)?;
                let amount = amount.min(state.attributes.absorption_limit(&effects));
                state.push(Edit::Absorption(amount))?;
                state.absorption = Some(amount);
            }
            22 if matches!(value, 0 | 1) => state.push(Edit::Sneak(value != 0))?,
            23 if matches!(value, 0 | 1) => state.push(Edit::Sprint(value != 0))?,
            24 => {
                state.push(Edit::ResetAttack)?;
                state.attack = (0., false);
            }
            25 => state.push(Edit::ResetFlying)?,
            26 if value >= 0 => state.push(Edit::Arrows(value))?,
            19 => state.push(Edit::Save)?,
            20 => state.push(Edit::Load)?,
            21 if (0.0..=1024.).contains(&amount) => {
                state.push(Edit::Health(amount))?;
                state.health = Some(amount);
            }
            _ => return Err(Unavailable),
        }
        Ok(true)
    }

    pub fn plugin_living_damage(
        &self,
        id: i32,
        amount: f64,
        actors: [i32; 2],
        at: Option<[f64; 3]>,
        kind: &'static str,
        registry: &RegistrySnapshot,
    ) -> Result<bool, PluginBlockError> {
        self.check_plugin_owner(id)?;
        let tags = crate::armor::tags::DamageTags::new(registry, kind);
        let health = self.plugin_player_health(id).ok_or(Unavailable)?;
        let absorption = self.plugin_effects(id).ok_or(Unavailable)?.absorption();
        let inbox = self.living_inbox(id, true).ok_or(Unavailable)?;
        let mut state = inbox.lock().map_err(|_| Unavailable)?;
        let health = state.health.unwrap_or(health);
        let creative_source = state.invulnerable
            && self
                .state(actors[1])
                .is_some_and(|source| source.mode == GameMode::Creative);
        if health <= 0.
            || ((state.invulnerable && !creative_source
                || !matches!(
                    self.state(id).ok_or(Unavailable)?.mode,
                    GameMode::Survival | GameMode::Adventure
                ))
                && !tags.has("minecraft:bypasses_invulnerability"))
        {
            return Ok(false);
        }
        let mut projected = state.cooldown;
        let Some((cost, _)) =
            projected.apply_for(amount as f32, tags.has("minecraft:bypasses_cooldown"))
        else {
            return Ok(false);
        };
        if cost <= 0. || !cost.is_finite() {
            return Ok(false);
        }
        state.push(Edit::Damage {
            amount: amount as f32,
            actors,
            at,
            kind,
        })?;
        state.cooldown = projected;
        let absorption = state.absorption.unwrap_or(absorption);
        state.health = Some((health - (cost - absorption).max(0.)).max(0.));
        state.absorption = Some((absorption - cost).max(0.));
        Ok(true)
    }

    fn plugin_attribute_base(&self, id: i32, key: Key) -> Option<Native> {
        let base = match key {
            Key::MaxHealth => 20.,
            Key::MovementSpeed => {
                f64::from(f32::from_bits(self.plugin_player_state(id, 6)? as u32) / 2.)
            }
            Key::AttackDamage | Key::BreakSpeed | Key::FallDamage => 1.,
            Key::AttackSpeed => 4.,
            Key::BlockRange => 4.5,
            Key::EntityRange | Key::SafeFall => 3.,
            Key::Jump => f64::from(0.42f32),
            Key::Submerged => 0.2,
            Key::Sneaking => 0.3,
            Key::Transmit | Key::Receive => 6.0e7,
            Key::Armor | Key::Toughness | Key::Luck | Key::Efficiency | Key::Sweep => 0.,
            _ => key.common_base()?,
        };
        let mut native = Native::new(base);
        let control = self.state(id)?;
        match key {
            Key::BlockRange if control.mode == GameMode::Creative => {
                native.add("minecraft:creative_mode_block_range", 0.5, 0)
            }
            Key::EntityRange if control.mode == GameMode::Creative => {
                native.add("minecraft:creative_mode_entity_range", 2., 0)
            }
            Key::MovementSpeed if control.flags & 8 != 0 => {
                native.add("minecraft:sprinting", f64::from(0.3f32), 2)
            }
            _ => {}
        }
        let inventory = self.plugin_inventory_snapshot(id);
        let details = inventory
            .as_ref()
            .map(|(details, _)| details.clone())
            .or_else(|| self.details(id));
        if let Some(details) = details {
            let empty = [None, None];
            let hidden = inventory.as_ref().map_or(&empty, |(_, hidden)| hidden);
            let stacks =
                crate::armor::equipment_stacks(&details.inventory, details.selected, hidden);
            for ((slot, stack), name) in
                crate::armor::EQUIPMENT_SLOTS.into_iter().zip(stacks).zip([
                    "mainhand", "offhand", "feet", "legs", "chest", "head", "body", "saddle",
                ])
            {
                let Some(item) = stack else { continue };
                if crate::armor::overrides_attributes(item) {
                    crate::armor::apply_direct_attributes(
                        &mut native,
                        key,
                        &crate::armor::direct_attributes(item),
                        slot,
                    );
                } else if matches!(
                    key,
                    Key::Armor
                        | Key::Toughness
                        | Key::Resistance
                        | Key::AttackDamage
                        | Key::AttackSpeed
                ) {
                    native.equipped_stack(key, name, item);
                }
            }
            match key {
                Key::Sweep => {
                    if let Some(item) = stacks[0] {
                        let level = f32::from(item.enchantment("sweeping_edge"));
                        if level > 0. {
                            native.add(
                                "minecraft:enchantment.sweeping_edge/mainhand",
                                f64::from(level / (level + 1.)),
                                0,
                            );
                        }
                    }
                }
                Key::Submerged
                | Key::Efficiency
                | Key::Oxygen
                | Key::Sneaking
                | Key::Water
                | Key::Burning
                | Key::Explosion => native.passives(
                    key,
                    crate::enchantments::Passives::from_inventory(
                        &details.inventory,
                        details.selected,
                    ),
                ),
                _ => {}
            }
        }
        native.effect(key, &self.plugin_effects(id)?);
        Some(native)
    }

    pub fn plugin_living_attribute(
        &self,
        id: i32,
        name: &str,
    ) -> Option<(f64, f64, Vec<(String, f64, u8)>)> {
        let key = Key::parse(name).filter(|k| k.player())?;
        self.plugin_player_uuid(id)?;
        let inbox = self.living_inbox(id, true)?;
        let mut state = inbox.lock().ok()?;
        if matches!(
            key,
            Key::Armor | Key::Toughness | Key::Resistance | Key::AttackDamage | Key::AttackSpeed
        ) || self
            .plugin_inventory_snapshot(id)
            .is_some_and(|(details, hidden)| {
                crate::armor::equipment_stacks(&details.inventory, details.selected, &hidden)
                    .into_iter()
                    .flatten()
                    .any(crate::armor::overrides_attributes)
            })
        {
            let native = self.plugin_attribute_base(id, key)?;
            return Some(state.attributes.plugin_view(key, &native));
        }
        if !state.sampled.iter().any(|(k, _)| *k == key) {
            state
                .sampled
                .push((key, self.plugin_attribute_base(id, key)?));
        }
        let (_, native) = state.sampled.iter().find(|(k, _)| *k == key)?;
        Some(state.attributes.plugin_view(key, native))
    }

    pub fn plugin_edit_living_attribute(
        &self,
        id: i32,
        name: &str,
        edit: &str,
    ) -> Result<bool, PluginBlockError> {
        self.check_plugin_owner(id)?;
        let key = Key::parse(name).filter(|k| k.player()).ok_or(Unavailable)?;
        let native = self.plugin_attribute_base(id, key).ok_or(Unavailable)?;
        let inbox = self.living_inbox(id, true).ok_or(Unavailable)?;
        let mut state = inbox.lock().map_err(|_| Unavailable)?;
        let mut next = state.attributes.clone();
        let native = state
            .sampled
            .iter()
            .find(|(k, _)| *k == key)
            .map_or(&native, |(_, n)| n);
        if !next.plugin_edit(key, native, edit) {
            return Err(Unavailable);
        }
        state.push(Edit::Attribute(key, edit.to_owned()))?;
        state.attributes = next;
        Ok(true)
    }
}

impl Player {
    pub(in crate::play::game::life) fn apply_plugin_living(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        let slot = session.slot;
        let Some(inbox) = slot
            .roster
            .entities()
            .living_inbox(slot.id, session.player_details)
        else {
            return Ok(());
        };
        let edits = {
            let mut state = inbox.lock().unwrap();
            // Join callbacks may run before the client confirms its initial pose.
            if !self.client_load.ready() || self.confirmed.is_none() {
                if state.edits.is_empty() {
                    state.invulnerable = self.life.invulnerable;
                    state.attributes = self.attributes.clone();
                }
                return Ok(());
            }
            std::mem::take(&mut state.edits)
        };
        for edit in edits {
            match edit {
                Edit::Sneak(value) => {
                    self.motion.shift = value;
                    self.resolve_stance(session)?;
                }
                Edit::Sprint(value) => self.motion.sprint = value,
                Edit::ResetAttack => self.attack.on_attack(session.slot.tick()),
                Edit::ResetFlying => self.motion.reset_flying_ticks(),
                Edit::Arrows(count) => self.set_arrow_count(session, count, false)?,
                Edit::StationInput(token, slot, item) => {
                    self.edit_station_input(session, token, slot, item.map(|item| *item))?;
                }
                Edit::Refresh(dimension, pos) => {
                    if dimension == session.world.dimension() {
                        session.refresh_plugin_chunk(pos);
                    }
                }
                Edit::Open { dimension, token, station, merchant, force, complete } => {
                    if dimension == session.world.dimension() {
                        if complete.is_some() && merchant.is_some() {
                            self.close_plugin_menu(session, 0)?;
                        }
                        self.open_requested_menu(session, token, station, merchant, force)?;
                    }
                    if let Some(complete) = complete {
                        session.slot.on_owner(&session.world.live, move || {
                            complete(3008, token.to_be_bytes().to_vec())
                        })?;
                    }
                }
                Edit::OpenCustomMerchant { dimension, token, title, offers, complete } => {
                    if dimension == session.world.dimension() {
                        self.open_custom_merchant(session, token, title, offers)?;
                    }
                    session.slot.on_owner(&session.world.live, move || {
                        complete(3008, token.to_be_bytes().to_vec())
                    })?;
                }
                Edit::MerchantOffers(token, offers) => {
                    self.update_custom_merchant(session, token, offers)?;
                }
                Edit::Save | Edit::Load => {
                    if let Err(error) = self.plugin_profile(session, matches!(edit, Edit::Save)) {
                        crate::util_runtime::eventlog::log_error(&format!(
                            "[WARN] Player data I/O failed: {error}"
                        ));
                    }
                }
                Edit::Invulnerable(value) => self.life.invulnerable = value,
                Edit::Ticks(value) => self.life.cooldown.remaining = value,
                Edit::Maximum(value) => self.life.cooldown.maximum = value,
                Edit::Last(value) => self.life.cooldown.last = value,
                Edit::Absorption(value) => {
                    self.life.effects.plugin_absorption(value)?;
                    self.attributes.cap_absorption(&mut self.life.effects);
                }
                Edit::Attribute(key, edit) => {
                    let native = self.live_attribute(key, session)?;
                    if self.attributes.plugin_edit(key, &native, &edit) {
                        self.life.transient_modifiers.record(key, &edit);
                        slot.remember_attributes(&self.attributes);
                        self.attributes.cap_absorption(&mut self.life.effects);
                        self.life.state.health = self.life.state.health.min(self.max_health());
                        if key == Key::Scale {
                            self.resolve_stance(session)?;
                        }
                        self.sync_max_health(session)?;
                        self.publish_attributes(session)?;
                    }
                }
                Edit::Damage {
                    amount,
                    actors,
                    at,
                    kind,
                } => {
                    let [direct, cause] = actors.map(|id| damage_actor(session, id));
                    let hit = command::mailbox::harm::Hit {
                        kind,
                        amount,
                        kill: false,
                        direct,
                        cause,
                        at,
                    };
                    inbox.lock().unwrap().applying_damage = true;
                    let result = self.damage_result_with_kill(
                        session,
                        kind.trim_start_matches("minecraft:"),
                        amount,
                        Some(Impact::Command(&hit)),
                        false,
                    );
                    inbox.lock().unwrap().applying_damage = false;
                    result?;
                }
                Edit::Health(0.) => {
                    inbox.lock().unwrap().applying_damage = true;
                    let result = self.damage_result_with_kill(
                        session,
                        "generic",
                        self.life.state.health,
                        None,
                        true,
                    );
                    inbox.lock().unwrap().applying_damage = false;
                    result?;
                }
                Edit::Health(value) => {
                    if !self.dead() && value <= self.max_health() {
                        self.life.state.health = value;
                    }
                }
            }
            self.sync_health(session)?;
            session.publish(self);
        }
        let attack = self.plugin_attack_status(session);
        let mut state = inbox.lock().unwrap();
        if self.dead() {
            self.life.cooldown.reset();
        }
        if state.edits.is_empty() {
            state.attack = attack;
            state.invulnerable = self.life.invulnerable;
            state.cooldown = self.life.cooldown;
            state.health = None;
            state.absorption = None;
            state.attributes = self.attributes.clone();
            for (key, sample) in &mut state.sampled {
                *sample = self.live_attribute(*key, session)?;
            }
        }
        Ok(())
    }

    // The owner reads a projection while edits are queued. Once drained,
    // the native immunity state is authoritative.
    pub(in crate::play::game) fn publish_cooldown(&self, session: &Session<'_>) {
        if !session.player_details {
            return;
        }
        let slot = session.slot;
        if let Some(inbox) = slot.roster.entities().living_inbox(slot.id, true) {
            let mut state = inbox.lock().unwrap();
            if state.edits.is_empty() && !state.applying_damage {
                state.invulnerable = self.life.invulnerable;
                state.cooldown = self.life.cooldown;
            }
        }
    }

    fn plugin_profile(&mut self, session: &mut Session<'_>, save: bool) -> io::Result<()> {
        let world = session.world;
        let slot = session.slot;
        if save && self.disable_player_saving {
            self.save_progress(&world.players, slot.profile_id);
            slot.notify_saved(false);
            return Ok(());
        }
        let saved = world.players.load(slot.profile_id)?;
        if save {
            let Some(pose) = self.confirmed else {
                return Err(invalid("unconfirmed player pose"));
            };
            let mut data = match saved {
                Some(data) => data,
                None => PlayerData::new_creative(&slot.name, slot.profile_id, pose.into())?,
            };
            slot.receive_spawnpoint(&mut self.life.respawn, false);
            self.save_vehicle(world, &mut data)?;
            self.save_plugin_profile(&world.players, &mut data, session.registry)?;
            slot.notify_saved(false);
            return Ok(());
        }
        let Some(data) = saved else { return Ok(()) };
        if data.uuid != slot.profile_id || data.dimension_key() != world.dimension_key() {
            return Err(invalid(
                "saved player does not match the current login or world",
            ));
        }
        let inventory: crate::menu::Inventory =
            std::array::from_fn(|i| data.inventory(i).unwrap().clone());
        if inventory
            .iter()
            .chain(&data.hidden_equipment)
            .flatten()
            .any(|item| !crate::menu::supported_with_registry(item, session.registry))
        {
            return Err(invalid("unsupported saved inventory"));
        }
        let attributes = data.attributes()?;
        let mut effects = data.profile_effects()?;
        attributes.cap_absorption(&mut effects);
        let mut vitals = data.vitals()?;
        vitals.health = vitals.health.min(attributes.max_health(20., &effects));
        let experience = data.experience()?;
        let abilities = data.abilities()?;
        let exposure = data.exposure()?;
        let respawn = data.respawn_config()?;
        let ender = containers::EnderChest::load(&data, session.containers)?;
        let death = data.last_death()?;
        let glowing = data.glowing_tag()?;
        let last_hurt = data.last_hurt_by_player()?;
        let respawn_experience = data.respawn_experience()?;
        let raid_omen = data.raid_omen_position()?;
        let tracker = data.warden_tracker()?;
        let bars = data.region_bars()?;
        self.close_for_transfer(session)?;
        self.inventory = inventory;
        self.selected = data.selected;
        self.hidden_equipment = data.hidden_equipment.clone();
        self.ender = ender;
        slot.attach_ender(world, &self.ender);
        self.attributes = attributes;
        self.life.transient_modifiers = Default::default();
        slot.remember_attributes(&self.attributes);
        self.life.effects = effects;
        self.life.state = vitals;
        self.life.invulnerable = data.permanently_invulnerable();
        self.life.exposure = exposure;
        self.life.respawn = respawn;
        self.life.previous_death = death;
        self.life.glowing_tag = glowing;
        self.life.last_hurt_by_player = last_hurt;
        self.life.respawn_experience = respawn_experience;
        self.life.raid_omen_position = raid_omen;
        self.life.portal_cooldown = data.portal_cooldown();
        self.waypoint = data.waypoint();
        self.post_effects = data.post_effects();
        self.bars = bars;
        *self.warden.lock().unwrap() = tracker;
        self.experience = experience;
        self.abilities = abilities;
        *self.persistent_data.lock().unwrap() = data.persistent_data();
        *self.scoreboard_tags.lock().unwrap() = crate::auxiliary::EntityTags::read(data.as_nbt());
        let pos = saved_entity_position(data.pose.pos);
        if self.pose.pos != pos || self.pose.rotation != data.pose.rotation {
            self.place_teleport_with_motion(
                session,
                PlayerLocation {
                    pos,
                    rotation: data.pose.rotation,
                },
                [0.; 3],
            )?;
        }
        for i in 0..self.inventory.len() {
            self.send_slot(session.conn, session.registry, i)?;
        }
        session.conn.send(107, &[self.selected as u8])?;
        session
            .conn
            .send(crate::experience::SET_EXPERIENCE, &self.experience.packet())?;
        self.send_plugin_abilities(session)?;
        self.restore_effects(session)?;
        self.sync_max_health(session)?;
        self.publish_attributes(session)?;
        session.refresh(self)
    }
}

fn damage_actor(session: &Session<'_>, id: i32) -> Option<command::targets::Target> {
    use crate::commands::data::Selector;
    if id <= 0 {
        return None;
    }
    let dimension = session.world.dimension();
    let (uuid, kind, pos, player) = if let Some(player) = session
        .slot
        .roster
        .snapshots()
        .into_iter()
        .find(|player| player.id == id && player.dimension == dimension)
    {
        (
            player.uuid,
            "minecraft:player",
            player.pos,
            Some(player.name),
        )
    } else {
        let entity = session
            .world
            .access()
            .plugin_entities(id)
            .into_iter()
            .next()?;
        (entity.uuid, entity.kind, entity.pose.pos, None)
    };
    let mut actor = None;
    Selector::Uuid(uuid).consider(&mut actor, pos, pos, id, uuid, kind, player.as_deref());
    Some(command::targets::Target {
        actor: actor?,
        dimension,
        player,
    })
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn owned_living_edits_commit_profile_combat_and_death() -> io::Result<()> {
    use std::io::Cursor;
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    let roster = Roster::default();
    world.registry = Some(registry.clone());
    world.effects.attach(roster.entities())?;
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    let time = time::Time::start(dir.path(), &registry, &world, None)?;
    world.time = Some(time.clone());
    let (events, seen) = std::sync::mpsc::channel();
    let settings = PlaySettings {
        controls: Some(Arc::new(move |_, event| {
            if let PlayerControl::Death(death) = event {
                events.send(death.cause).unwrap();
            }
            ControlReply::default()
        })),
        ..Default::default()
    };
    let slot = roster
        .reserve(
            &world,
            &Profile {
                name: "Owner".into(),
                id: [3; 16],
                properties: Vec::new(),
            },
        )?
        .unwrap();
    let (view, _) = world.watch(CENTER)?;
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    session.player_details = true;
    let mut player = Player {
        waiting: false,
        ..Default::default()
    };
    player.client_load.confirm();
    player.abilities.change_mode(GameMode::Survival, true);
    player.confirmed = Some(player.pose);
    session.refresh(&player)?;
    let id = slot.id;
    let players = roster.entities();
    assert!(matches!(
        players.plugin_edit_living(id, 19, 0),
        Err(PluginBlockError::WrongOwner)
    ));
    assert!(matches!(
        players.plugin_edit_living(id, 20, 0),
        Err(PluginBlockError::WrongOwner)
    ));
    let owner = players.clone();
    slot.on_owner(&world.live, move || {
        owner
            .plugin_edit_living_attribute(id, "max_health", "base 32")
            .unwrap();
        owner
            .plugin_edit_living_attribute(id, "max_health", "transient probe:bonus 5 0")
            .unwrap();
        owner
            .plugin_edit_living(id, 14, 4.5_f32.to_bits() as i32)
            .unwrap();
        owner
            .plugin_edit_living(id, 21, 27_f32.to_bits() as i32)
            .unwrap();
        owner.plugin_edit_living(id, 19, 0).unwrap();
        owner
            .plugin_edit_living(id, 21, 8_f32.to_bits() as i32)
            .unwrap();
    })?;
    player.tick_player_hits(&mut session)?;
    assert_eq!(player.max_health(), 37.);
    assert_eq!(
        players.plugin_living_attribute(id, "max_health").unwrap().1,
        37.
    );
    assert_eq!(player.life.state.health, 8.);
    let data = world.players.load(slot.profile_id)?.unwrap();
    assert_eq!(
        data.attributes()?.max_health(20., &data.active_effects()?),
        32.
    );
    assert_eq!(data.active_effects()?.absorption(), 4.5);
    player.life.effects.absorb(4.5);
    assert_eq!(
        world
            .players
            .load(slot.profile_id)?
            .unwrap()
            .vitals()?
            .health,
        27.
    );
    let owner = players.clone();
    slot.on_owner(&world.live, move || {
        owner.plugin_edit_living(id, 20, 0).unwrap()
    })?;
    player.tick_player_hits(&mut session)?;
    assert_eq!(player.life.state.health, 27.);
    assert_eq!(player.max_health(), 32.);
    assert_eq!(player.life.effects.absorption(), 4.5);
    let owner = players.clone();
    let reg = registry.clone();
    slot.on_owner(&world.live, move || {
        owner.plugin_edit_living(id, 4, 1).unwrap();
        assert!(
            !owner
                .plugin_living_damage(id, 8., [0, 0], None, "minecraft:generic", &reg)
                .unwrap()
        );
        owner.plugin_edit_living(id, 4, 0).unwrap();
        owner.plugin_edit_living(id, 12, 40).unwrap();
        owner.plugin_edit_living(id, 11, 35).unwrap();
        owner
            .plugin_edit_living(id, 13, 3_f32.to_bits() as i32)
            .unwrap();
        owner
            .plugin_edit_living(id, 14, 2_f32.to_bits() as i32)
            .unwrap();
        assert!(
            !owner
                .plugin_living_damage(id, 3., [0, 0], None, "minecraft:generic", &reg)
                .unwrap()
        );
        assert!(
            owner
                .plugin_living_damage(id, 6., [0, 0], None, "minecraft:generic", &reg)
                .unwrap()
        );
    })?;
    player.tick_player_hits(&mut session)?;
    assert_eq!(player.life.state.health, 26.);
    assert_eq!(player.life.effects.absorption(), 0.);
    slot.on_owner(&world.live, move || {
        players.plugin_edit_living(id, 21, 0).unwrap()
    })?;
    player.tick_player_hits(&mut session)?;
    assert!(player.dead());
    assert_eq!(seen.try_recv().unwrap(), "generic");
    assert!(seen.try_recv().is_err());
    drop(session);
    drop(slot);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn default_player_cooldown_matches_hazard_hits_after_blocking() {
    let mut player = PlayerCooldown::default();
    let mut hazard = hazards::Cooldown::default();
    for (delay, amount, bypass, last) in [
        (0, 4., false, 0.),
        (1, 2., false, 1.),
        (8, 1., false, 1.),
        (1, 3., false, 3.),
        (2, 1., true, 1.),
    ] {
        for _ in 0..delay {
            player.tick();
            hazard.tick();
        }
        let hit = player.apply_for(amount, bypass);
        assert_eq!(hit, hazard.apply_for(amount, bypass));
        if hit.is_some() {
            player.last = last;
            hazard.set_last(last);
        }
    }
}

#[test]
fn configured_cooldown_preserves_native_delta_and_half_window() {
    for maximum in [0, 1, 5, 12, 20, 41, 300] {
        let mut native = PlayerCooldown {
            maximum,
            ..Default::default()
        };
        assert_eq!(native.apply(4.), Some((4., true)));
        assert_eq!(native.remaining, maximum);
        for _ in 0..(maximum - 1).max(0) / 2 {
            native.tick();
        }
        if maximum > 0 {
            assert_eq!(native.apply(4.), None);
            let remaining = native.remaining;
            assert_eq!(native.apply(6.), Some((2., false)));
            assert_eq!(native.remaining, remaining);
            native.tick();
        }
        assert_eq!(native.apply(1.), Some((1., true)));
        assert_eq!(native.apply_for(2., true), Some((2., true)));
        assert_eq!(native.remaining, maximum);
    }
}

#[test]
fn spent_player_absorption_round_trips_without_refilling() -> io::Result<()> {
    let mut data = PlayerData::new_creative("Jamie", [7; 16], Default::default())?;
    let mut effects = ActiveEffects::default();
    effects.plugin_absorption(7.5)?;
    assert_eq!(effects.absorb(3.), 3.);
    data.set_active_effects(&effects)?;
    let mut restored = PlayerData::from_nbt(data.into_nbt(), [7; 16])?.active_effects()?;
    for age in 1..=25 {
        restored.tick(age);
        assert_eq!(restored.absorption(), 4.5);
    }
    assert_eq!(restored.absorb(6.), 4.5);
    assert_eq!(restored.absorption(), 0.);
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn native_damage_retains_custom_window_and_independent_absorption() -> io::Result<()> {
    use std::io::Cursor;
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    let roster = Roster::default();
    let profile = Profile {
        name: "Fighter".into(),
        id: [8; 16],
        properties: Vec::new(),
    };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let time = time::Time::start(dir.path(), &registry, &world, None)?;
    let (view, _) = world.watch(CENTER)?;
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    let settings = PlaySettings {
        player_details: true,
        controls: Some(Arc::new(|_, event| {
            let mut reply = ControlReply::default();
            if let PlayerControl::Damage { amount, .. } = event {
                if amount == 9. {
                    reply.cancelled = true;
                } else if amount == 5. {
                    reply.life = Some(LifeChange::Damage {
                        base: 4.,
                        damage: 4.,
                        blocking: 0.,
                    });
                }
            }
            reply
        })),
        ..Default::default()
    };
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    let mut player = Player {
        abilities: PlayerAbilities::new(GameMode::Survival),
        waiting: false,
        ..Default::default()
    };
    player.client_load.confirm();
    player.confirmed = Some(player.pose);
    session.refresh(&player)?;
    let id = slot.id;
    let players = roster.entities();
    let owner = players.clone();
    slot.on_owner(&world.live, move || {
        owner.plugin_edit_living(id, 12, 41).unwrap();
        owner
            .plugin_edit_living(id, 14, 7.5_f32.to_bits() as i32)
            .unwrap();
    })?;
    player.tick_player_hits(&mut session)?;
    assert_eq!(player.life.effects.level(Kind::Absorption), 0);
    player.hurt(&mut session, "generic", 5.)?;
    assert_eq!(player.life.effects.absorption(), 3.5);
    assert_eq!(player.life.cooldown.remaining, 41);
    let state = players.plugin_living_properties(id).unwrap();
    assert_eq!(&state[1..4], &[41, 41, 4_f32.to_bits() as i32]);
    for _ in 0..19 {
        player.tick_hazards(&mut session, false)?;
    }
    player.hurt(&mut session, "generic", 9.)?;
    player.hurt(&mut session, "generic", 4.)?;
    assert_eq!(player.life.effects.absorption(), 3.5);
    assert!(matches!(
        player.damage_result(&mut session, "generic", 6., None)?,
        DamageResult::Hurt { fresh: false }
    ));
    assert_eq!(player.life.effects.absorption(), 1.5);
    assert_eq!(player.life.state.health, 20.);
    assert_eq!(
        players.plugin_living_properties(id).unwrap()[4],
        1.5_f32.to_bits() as i32
    );
    let state = players.plugin_living_properties(id).unwrap();
    assert_eq!(&state[1..4], &[22, 41, 6_f32.to_bits() as i32]);
    player.tick_hazards(&mut session, false)?;
    player.hurt(&mut session, "generic", 6.)?;
    assert_eq!(player.life.cooldown.remaining, 21);
    player.life.effects.give(
        Kind::Absorption,
        crate::effects::Details {
            duration: 1,
            amplifier: 0,
            ambient: false,
            visible: true,
            icon: true,
        },
    )?;
    let mut data = PlayerData::new_creative(&profile.name, profile.id, player.pose.into())?;
    player.save(&world.players, &mut data, &registry)?;
    let (mut loaded, _) = Player::load(&world, &profile, &settings, &registry)?;
    assert_eq!(loaded.life.effects.absorption(), 4.);
    loaded.life.effects.tick(1);
    assert_eq!(loaded.life.effects.absorption(), 1.5);
    player.life.effects.tick(1);
    assert_eq!(player.life.effects.absorption(), 1.5);
    player.save(&world.players, &mut data, &registry)?;
    let (loaded, _) = Player::load(&world, &profile, &settings, &registry)?;
    assert!(loaded.life.effects.is_empty());
    assert_eq!(loaded.life.effects.absorption(), 1.5);
    player.tick_hazards(&mut session, false)?;
    player.hurt(&mut session, "generic", 2.)?;
    assert_eq!(player.life.cooldown.remaining, 41);
    assert_eq!(player.life.state.health, 19.5);
    assert_eq!(player.life.effects.absorption(), 0.);
    drop(session);
    drop(slot);
    executor.shutdown().unwrap();
    Ok(())
}
