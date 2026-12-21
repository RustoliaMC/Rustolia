//! SpyglassItem and InstrumentItem both keep the chosen hand busy. A horn
//! has a separate cooldown which persists after the player releases it.
use super::*;
use crate::item_components_crafting::equipment::Sound;
use crate::nbt::{self, Compound, Tag};

pub(super) const SPYGLASS: &str = "minecraft:spyglass";
const SPYGLASS_TICKS: u16 = 1200;

#[derive(Debug, PartialEq)]
struct Instrument {
    sound: InstrumentSound,
    duration: i32,
    range: f32,
    durability_damage: u32,
}

#[derive(Debug, PartialEq)]
enum InstrumentSound {
    Registered(u32),
    Direct { name: String, range: Option<f32> },
}

impl Instrument {
    fn resolve(item: &Item, registry: &RegistrySnapshot) -> Option<Self> {
        if item.id != Item::HORN || item.components().get(Item::NO_INSTRUMENT).is_some() {
            return None;
        }
        match item.components().get(Item::INSTRUMENT) {
            Some(Tag::Compound(inline)) => Self::read(inline, registry),
            Some(tag @ Tag::String(_)) => {
                Self::registry_entry(Item::instrument_id(tag)?.as_str(), registry)
            }
            None => Self::registry_entry(Item::HORNS[0], registry),
            _ => None,
        }
    }

    fn registry_entry(key: &str, registry: &RegistrySnapshot) -> Option<Self> {
        let id = registry.id(Item::INSTRUMENT, key)?;
        for packet in registry
            .configuration_packets()
            .iter()
            .filter(|packet| packet.id == 7)
        {
            let mut data = packet.payload.as_slice();
            if crate::protocol::read_string(&mut data, 32_767).ok()? != Item::INSTRUMENT {
                continue;
            }
            let count = varint(&mut data, 5).ok()?;
            for index in 0..count {
                let name = crate::protocol::read_string(&mut data, 32_767).ok()?;
                if read::<1>(&mut data).ok()? != [1] {
                    if index == id {
                        return None;
                    }
                    continue;
                }
                let (tag, length) = nbt::read_network_prefix(data, nbt::Limits::default()).ok()?;
                if index == id {
                    if name != key {
                        return None;
                    }
                    let Tag::Compound(definition) = tag else {
                        return None;
                    };
                    return Self::read(&definition, registry);
                }
                data = &data[length..];
            }
        }
        None
    }

    fn read(fields: &Compound, registry: &RegistrySnapshot) -> Option<Self> {
        let definition = Item::instrument_definition(fields)?;
        let sound = match definition.sound {
            Sound::Reference(key) => {
                InstrumentSound::Registered(registry.id("minecraft:sound_event", key.as_str())?)
            }
            Sound::Direct { sound_id, range } => InstrumentSound::Direct {
                name: sound_id.to_string(),
                range,
            },
        };
        Some(Self {
            sound,
            duration: (definition.use_duration * 20.).floor() as i32,
            range: definition.range,
            durability_damage: definition.durability_damage as u32,
        })
    }

    fn play(&self, player: &mut Player, session: &Session<'_>) {
        let origin = player.pose.pos;
        let entity = session.slot.id;
        if self.range == 256.
            && let InstrumentSound::Registered(id) = self.sound
        {
            session.world.effects.horn(origin, id, entity);
            return;
        }
        let mut payload = Vec::new();
        match &self.sound {
            InstrumentSound::Registered(id) => put_varint(&mut payload, *id as usize + 1),
            InstrumentSound::Direct { name, range } => {
                payload.push(0);
                crate::protocol::put_string(&mut payload, name);
                payload.push(u8::from(range.is_some()));
                if let Some(range) = range {
                    payload.extend(range.to_be_bytes());
                }
            }
        }
        payload.push(2); // SoundSource.RECORDS
        put_varint(&mut payload, entity as usize);
        payload.extend((self.range / 16.).to_be_bytes());
        payload.extend(1f32.to_be_bytes());
        payload.extend(crate::random::RandomSource::next_long(&mut player.random).to_be_bytes());
        session
            .slot
            .roster
            .entities_for(session.slot.dimension())
            .broadcast_except(
                origin,
                f64::from(self.range),
                crate::protocol::Packet { id: 118, payload },
                Some(entity),
            );
    }
}

pub(super) fn tick_spyglass(elapsed: &mut u16, current: Option<&Item>) -> UseTick {
    if current.is_none_or(|stack| stack.id != SPYGLASS) {
        return UseTick::Cancelled;
    }
    *elapsed += 1;
    if *elapsed == SPYGLASS_TICKS {
        UseTick::Complete
    } else {
        UseTick::Using { emit: false }
    }
}

pub(super) fn tick_horn(elapsed: &mut i32, duration: i32, current: Option<&Item>) -> UseTick {
    if current.is_none_or(|stack| stack.id != Item::HORN) {
        return UseTick::Cancelled;
    }
    *elapsed += 1;
    if *elapsed >= duration {
        UseTick::Complete
    } else {
        UseTick::Using { emit: false }
    }
}

impl Player {
    pub(super) fn spyglass_sound(&self, session: &Session<'_>, key: &str) -> io::Result<()> {
        let sound = session
            .registry
            .id("minecraft:sound_event", key)
            .ok_or_else(|| invalid("missing spyglass sound"))?;
        session.world.effects.sound_at(
            self.pose.pos,
            sound,
            crate::protocol::sound::PLAYERS,
            1.,
            1.,
            Some(session.slot.id),
        );
        Ok(())
    }

    pub(super) fn begin_instrument(
        &mut self,
        session: &mut Session<'_>,
        hand: Hand,
        slot: usize,
    ) -> io::Result<()> {
        let item = self.inventory[slot]
            .clone()
            .ok_or_else(|| invalid("missing use item"))?;
        if item.id == Item::HORN {
            let Some(instrument) = Instrument::resolve(&item, session.registry) else {
                return Ok(());
            };
            self.life.active = Some((
                Active::Horn {
                    hand,
                    elapsed: 0,
                    duration: instrument.duration,
                },
                Instant::now(),
            ));
            self.use_flags(session, hand, true)?;
            instrument.play(self, session);
            session.world.player_game_event(
                session.slot.id,
                self.pose.pos,
                "minecraft:instrument_play",
            )?;
            let max_damage = item.metadata(session.registry).map_or(0, |m| m.max_damage);
            if instrument.durability_damage > 0 && max_damage > 0 {
                self.wear_equipment(session, slot, instrument.durability_damage, max_damage)?;
            }
            // Instrument.useDuration sets the start cooldown independently
            // of UseCooldown.seconds. Only the group comes from that patch.
            let group = crate::consumption::custom::cooldown(&item).and_then(|v| v.group);
            if instrument.duration != 0 {
                self.begin_cooldown(session, &item, group, instrument.duration)?;
            }
            self.stats.increment(session, statistics::USED, &item.id, 1);
        } else {
            self.spyglass_sound(session, "minecraft:item.spyglass.use")?;
            self.stats.increment(session, statistics::USED, &item.id, 1);
            self.life.active = Some((Active::Spyglass { hand, elapsed: 0 }, Instant::now()));
            self.use_flags(session, hand, true)?;
        }
        session.refresh(self)
    }
}

#[test]
fn goat_horn_uses_datapack_instrument_sound_range_and_cooldown() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let packs = tempfile::tempdir()?;
    crate::datapack::tests::write_pack(
        packs.path(),
        "horns",
        None,
        &[
            (
                "minecraft/instrument/ponder_goat_horn.json",
                r#"{"sound_event":"minecraft:item.goat_horn.sound.4","range":48.0,"use_duration":1.25,"description":"Fixture"}"#,
            ),
            (
                "fixture/instrument/signal.json",
                r#"{"sound_event":"minecraft:item.goat_horn.sound.3","range":12.0,"use_duration":1.25,"description":"Signal"}"#,
            ),
        ],
    )?;
    let overlay = crate::datapack::DataPackOverlay::discover(packs.path(), &[], &[])?;
    assert!(overlay.diagnostics.is_empty(), "{:?}", overlay.diagnostics);
    let registry = registry.with_datapacks(&overlay.overlay)?;
    let item = Item::new(Item::HORN, 1)?;
    let instrument = Instrument::resolve(&item, &registry).unwrap();
    assert_eq!(
        instrument,
        Instrument {
            sound: InstrumentSound::Registered(
                registry
                    .id("minecraft:sound_event", "minecraft:item.goat_horn.sound.4")
                    .unwrap()
            ),
            duration: 25,
            range: 48.,
            durability_damage: 0,
        }
    );
    let stack = nbt::snbt::compound(
        r#"{id:"minecraft:goat_horn",count:1,components:{"minecraft:instrument":"fixture:signal"}}"#,
    ).unwrap();
    let custom = Item::parse_template(&stack)?;
    assert_eq!(
        Instrument::resolve(&custom, &registry),
        Some(Instrument {
            sound: InstrumentSound::Registered(
                registry
                    .id("minecraft:sound_event", "minecraft:item.goat_horn.sound.3")
                    .unwrap()
            ),
            duration: 25,
            range: 12.,
            durability_damage: 0,
        })
    );

    let root = tempfile::tempdir()?;
    let settings = PlaySettings::default();
    let (world, executor) = World::configured(root.path(), &settings)?;
    let time = time::Time::start(root.path(), &registry, &world, None)?;
    let roster = Roster::default();
    let profile = Profile {
        name: "HornPlayer".into(),
        id: [1; 16],
        properties: Vec::new(),
    };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let (mut player, _) = Player::load(&world, &profile, &settings, &registry)?;
    let (view, _) = world.watch(world.spawn().chunk())?;
    let mut conn = Connection::new(transport::Transport::Memory(std::io::Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    player.confirmed = Some(world.spawn());
    player.waiting = false;
    player.client_load.confirm();
    player.inventory[0] = Some(custom.clone());

    player.use_item(&mut session, &[0; 10])?;
    assert!(player.on_item_cooldown(&custom));
    for tick in 0..25 {
        let (active, _) = player.life.active.as_ref().expect("horn is still in use");
        assert_eq!(active.elapsed_for(&custom), Some(tick));
        player.tick_use(&mut session)?;
    }
    assert!(player.life.active.is_none());
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn horn_duration_falls_back_only_for_missing_metadata() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut inline = nbt::snbt::compound(
        r#"{sound_event:{sound_id:"fixture:signal",range:32.0f},range:64.0f,durability_damage:2,description:"Signal"}"#,
    ).unwrap();
    assert_eq!(Instrument::read(&inline, &registry).unwrap().duration, 140);
    inline.insert("use_duration", Tag::Float(0f32.to_bits()));
    assert_eq!(Instrument::read(&inline, &registry).unwrap().duration, 0);
    inline.insert("use_duration", Tag::Float(3600f32.to_bits()));
    assert_eq!(
        Instrument::read(&inline, &registry).unwrap().duration,
        72_000
    );
    inline.insert("use_duration", Tag::String("invalid".into()));
    assert!(Instrument::read(&inline, &registry).is_none());
    Ok(())
}
