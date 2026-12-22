//! Owner callbacks submit bounded edits. The connection applies them before
//! incoming player hits, without holding the inbox across I/O or callbacks.
use super::*;
use crate::attributes::{Attributes, Key, Native};
use crate::play::PluginBlockError::{self, Unavailable};
use crate::player_data::PlayerData;
use std::sync::Mutex;

enum Edit {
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
}

struct Living {
    invulnerable: bool,
    ticks: i32,
    maximum: i32,
    last: f32,
    absorption: Option<f32>,
    health: Option<f32>,
    applying_damage: bool,
    tick: i64,
    cooldown_changed: bool,
    attributes: Attributes,
    sampled: Vec<(Key, Native)>,
    transient: Vec<(Key, String)>,
    edits: Vec<Edit>,
}

impl Living {
    fn new(tick: i64) -> Self {
        Self {
            invulnerable: false,
            ticks: 0,
            maximum: 20,
            last: 0.,
            absorption: None,
            health: None,
            applying_damage: false,
            tick,
            cooldown_changed: false,
            attributes: Attributes::default(),
            sampled: Vec::new(),
            transient: Vec::new(),
            edits: Vec::new(),
        }
    }

    fn advance(&mut self, tick: i64) {
        if self.ticks > 0 {
            self.ticks =
                (i64::from(self.ticks) - tick.saturating_sub(self.tick).max(0)).max(0) as i32;
        }
        self.tick = tick;
    }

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
        let tick = self.get(self.plugin_player_uuid(id)?)?.current_tick();
        let inbox = Arc::new(Mutex::new(Living::new(tick)));
        logins.push(Login {
            players: self.clone(),
            id,
            inbox: inbox.clone(),
        });
        Some(inbox)
    }

    pub fn plugin_living_properties(&self, id: i32) -> Option<[i32; 6]> {
        let tick = self.get(self.plugin_player_uuid(id)?)?.current_tick();
        let absorption = self.living_state(id)?.absorption;
        let inbox = self.living_inbox(id, true)?;
        let mut state = inbox.lock().ok()?;
        state.advance(tick);
        Some([
            i32::from(state.invulnerable) | (i32::from(state.applying_damage) << 5),
            state.ticks,
            state.maximum,
            state.last.to_bits() as i32,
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
        let tick = self
            .get(self.plugin_player_uuid(id).ok_or(Unavailable)?)
            .ok_or(Unavailable)?
            .current_tick();
        let inbox = self.living_inbox(id, true).ok_or(Unavailable)?;
        let mut state = inbox.lock().map_err(|_| Unavailable)?;
        state.advance(tick);
        let amount = f32::from_bits(value as u32);
        match field {
            4 if matches!(value, 0 | 1) => state.invulnerable = value == 1,
            11 => state.ticks = value,
            12 => state.maximum = value,
            13 if amount.is_finite() => state.last = amount,
            14 if (0.0..=1024.).contains(&amount) => {
                state.push(Edit::Absorption(amount))?;
                state.absorption = Some(amount);
            }
            // Accepted native damage arrives after Bukkit adjusted the base.
            22 | 23 if amount.is_finite() => {
                state.last = amount;
                if field == 22 {
                    state.ticks = state.maximum;
                }
            }
            19 => state.push(Edit::Save)?,
            20 => state.push(Edit::Load)?,
            21 if (0.0..=1024.).contains(&amount) => {
                state.push(Edit::Health(amount))?;
                state.health = Some(amount);
            }
            _ => return Err(Unavailable),
        }
        state.cooldown_changed |= matches!(field, 4 | 11..=13 | 22 | 23);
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
        let tick = self
            .get(self.plugin_player_uuid(id).ok_or(Unavailable)?)
            .ok_or(Unavailable)?
            .current_tick();
        let health = self.plugin_player_health(id).ok_or(Unavailable)?;
        let absorption = self.living_state(id).ok_or(Unavailable)?.absorption;
        let inbox = self.living_inbox(id, true).ok_or(Unavailable)?;
        let mut state = inbox.lock().map_err(|_| Unavailable)?;
        state.advance(tick);
        let health = state.health.unwrap_or(health);
        if health <= 0.
            || ((state.invulnerable
                || !matches!(
                    self.state(id).ok_or(Unavailable)?.mode,
                    GameMode::Survival | GameMode::Adventure
                ))
                && !tags.has("minecraft:bypasses_invulnerability"))
        {
            return Ok(false);
        }
        let partial = state.ticks > state.maximum / 2 && !tags.has("minecraft:bypasses_cooldown");
        let cost = amount as f32 - if partial { state.last } else { 0. };
        if cost <= 0. || !cost.is_finite() {
            return Ok(false);
        }
        state.push(Edit::Damage {
            amount: cost,
            actors,
            at,
            kind,
        })?;
        if !partial {
            state.ticks = state.maximum;
        }
        state.last = amount as f32;
        let absorption = state.absorption.unwrap_or(absorption);
        state.health = Some((health - (cost - absorption).max(0.)).max(0.));
        state.absorption = Some((absorption - cost).max(0.));
        state.cooldown_changed = true;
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
        if matches!(key, Key::AttackDamage | Key::AttackSpeed) {
            let details = self.details(id)?;
            if let Some(item) = &details.inventory[details.selected] {
                let (damage, speed, wear) = attack::properties(&item.id);
                if wear != 0 {
                    if key == Key::AttackDamage {
                        native.add("minecraft:base_attack_damage", f64::from(damage - 1.), 0);
                    } else {
                        native.add("minecraft:base_attack_speed", f64::from(speed), 0);
                    }
                }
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
    pub(super) fn apply_plugin_living(&mut self, session: &mut Session<'_>) -> io::Result<()> {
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
            state.advance(slot.tick());
            // Join callbacks may run before the client confirms its initial pose.
            if !self.client_load.ready() || self.confirmed.is_none() {
                if state.edits.is_empty() {
                    state.attributes = self.attributes.clone();
                }
                return Ok(());
            }
            std::mem::take(&mut state.edits)
        };
        for edit in edits {
            match edit {
                Edit::Save | Edit::Load => {
                    let transient = inbox.lock().unwrap().transient.clone();
                    if let Err(error) =
                        self.plugin_profile(session, matches!(edit, Edit::Save), &transient)
                    {
                        crate::util_runtime::eventlog::log_error(&format!(
                            "[WARN] Player data I/O failed: {error}"
                        ));
                    } else if matches!(edit, Edit::Load) {
                        inbox.lock().unwrap().transient.clear();
                    }
                }
                Edit::Absorption(value) => {
                    self.life.effects.plugin_absorption(value)?;
                }
                Edit::Attribute(key, edit) => {
                    let native = self.live_attribute(key, session)?;
                    if self.attributes.plugin_edit(key, &native, &edit) {
                        let mut parts = edit.split(' ');
                        if let (Some(action), Some(id)) = (parts.next(), parts.next()) {
                            match action {
                                "transient" => {
                                    inbox.lock().unwrap().transient.push((key, id.to_owned()))
                                }
                                "remove" => inbox
                                    .lock()
                                    .unwrap()
                                    .transient
                                    .retain(|(k, name)| *k != key || name != id),
                                _ => {}
                            }
                        }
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
                    // The owner already checked the projected cooldown and
                    // dispatched the Bukkit event. Apply the accepted delta once.
                    self.life.cooldown = Default::default();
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
        let mut state = inbox.lock().unwrap();
        if self.dead() {
            state.ticks = 0;
            state.last = 0.;
            state.cooldown_changed = false;
        } else if state.cooldown_changed
            || state.invulnerable
            || state.ticks > 20
            || (state.maximum != 20 && state.ticks > 0)
        {
            state.cooldown_changed = false;
            let mut cooldown = hazards::Cooldown::default();
            cooldown.apply_for(
                if state.invulnerable && session.controls.is_none() {
                    f32::MAX
                } else {
                    state.last
                },
                true,
            );
            if !state.invulnerable || session.controls.is_some() {
                let remaining = if state.ticks > state.maximum / 2 {
                    state.ticks.clamp(11, 20)
                } else {
                    state.ticks.clamp(0, 10)
                };
                for _ in remaining..20 {
                    cooldown.tick();
                }
            }
            self.life.cooldown = cooldown;
        }
        if state.edits.is_empty() {
            state.health = None;
            state.absorption = None;
            state.attributes = self.attributes.clone();
            for (key, sample) in &mut state.sampled {
                *sample = self.live_attribute(*key, session)?;
            }
        }
        Ok(())
    }

    fn plugin_profile(
        &mut self,
        session: &mut Session<'_>,
        save: bool,
        transient: &[(Key, String)],
    ) -> io::Result<()> {
        let world = session.world;
        let slot = session.slot;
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
            let live = self.attributes.clone();
            for (key, name) in transient {
                self.attributes.remove(*key, name);
            }
            let saved = self.save_plugin_profile(&world.players, &mut data, session.registry);
            self.attributes = live;
            saved?;
            slot.notify_saved(false);
            return Ok(());
        }
        let Some(data) = saved else { return Ok(()) };
        if data.uuid != slot.profile_id
            || data.builtin_dimension()? != world.dimension()
            || !allowed(data.pose.pos)
        {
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
        let mut effects = data.active_effects()?;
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
        slot.remember_attributes(&self.attributes);
        self.life.effects = effects;
        self.life.state = vitals;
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
        if self.pose.pos != data.pose.pos || self.pose.rotation != data.pose.rotation {
            self.place_teleport_with_motion(
                session,
                PlayerLocation {
                    pos: data.pose.pos,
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
            .plugin_edit_living(id, 21, 27_f32.to_bits() as i32)
            .unwrap();
        owner.plugin_edit_living(id, 19, 0).unwrap();
        owner
            .plugin_edit_living(id, 21, 8_f32.to_bits() as i32)
            .unwrap();
    })?;
    player.tick_player_hits(&mut session)?;
    assert_eq!(player.max_health(), 32.);
    assert_eq!(player.life.state.health, 8.);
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
