//! SpyglassItem and InstrumentItem both keep the chosen hand busy. A horn
//! has a separate cooldown which persists after the player releases it.
use super::*;
use crate::nbt::{self, Compound, Tag};

pub(super) const SPYGLASS: &str = "minecraft:spyglass";
const SPYGLASS_TICKS: u16 = 1200;
const HORN_TICKS: u16 = 140;

#[derive(Debug, PartialEq)]
struct Instrument {
    sound: InstrumentSound,
    duration: i32,
    range: f32,
}

#[derive(Debug, PartialEq)]
enum InstrumentSound {
    Registered(u32),
    Direct { name: String, range: Option<f32> },
}

impl Instrument {
    fn resolve(item: &Item, registry: &RegistrySnapshot) -> Option<Self> {
        if item.id != Item::HORN {
            return None;
        }
        match item.components().get(Item::INSTRUMENT) {
            Some(Tag::Compound(inline)) => Self::read(inline, registry),
            Some(Tag::String(key)) => Self::registry_entry(&key.to_string_lossy(), registry),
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
                    return None;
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
        let name = |tag: &Tag| match tag {
            Tag::String(value) => crate::item_components_crafting::Identifier::parse(
                &String::from_utf16(value.as_utf16()).ok()?,
            )
            .ok(),
            _ => None,
        };
        let sound = match fields.get("sound_event")? {
            Tag::Compound(sound) => {
                let range = match sound.get("range") {
                    None => None,
                    Some(Tag::Float(bits)) if f32::from_bits(*bits).is_finite() => {
                        Some(f32::from_bits(*bits))
                    }
                    _ => return None,
                };
                InstrumentSound::Direct {
                    name: name(sound.get("sound_id")?)?.to_string(),
                    range,
                }
            }
            sound => InstrumentSound::Registered(
                registry.id("minecraft:sound_event", name(sound)?.as_str())?,
            ),
        };
        let number = |key| {
            let value = match fields.get(key)? {
                Tag::Float(bits) => f32::from_bits(*bits),
                Tag::Double(bits) => f64::from_bits(*bits) as f32,
                Tag::Int(value) => *value as f32,
                Tag::Byte(value) => f32::from(*value),
                Tag::Short(value) => f32::from(*value),
                _ => return None,
            };
            value.is_finite().then_some(value)
        };
        let duration = number("use_duration")?;
        let range = number("range")?;
        if duration < 0. || range <= 0. {
            return None;
        }
        Some(Self {
            sound,
            duration: (duration * 20.) as i32,
            range,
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

pub(super) fn tick(elapsed: &mut u16, current: Option<&Item>, horn: bool) -> UseTick {
    let (id, duration) = if horn {
        (Item::HORN, HORN_TICKS)
    } else {
        (SPYGLASS, SPYGLASS_TICKS)
    };
    if current.is_none_or(|stack| stack.id != id) {
        return UseTick::Cancelled;
    }
    *elapsed += 1;
    if *elapsed == duration {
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
        active: Active,
        slot: usize,
    ) -> io::Result<()> {
        let hand = active.hand();
        let item = self.inventory[slot]
            .clone()
            .ok_or_else(|| invalid("missing use item"))?;
        if item.id == Item::HORN {
            let Some(instrument) = Instrument::resolve(&item, session.registry) else {
                return Ok(());
            };
            self.life.active = Some((active, Instant::now()));
            self.use_flags(session, hand, true)?;
            instrument.play(self, session);
            session.world.player_game_event(
                session.slot.id,
                self.pose.pos,
                "minecraft:instrument_play",
            )?;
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
            self.life.active = Some((active, Instant::now()));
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
                r#"{"sound_event":"minecraft:item.goat_horn.sound.3","range":12.0,"use_duration":0,"description":"Signal"}"#,
            ),
        ],
    )?;
    let overlay = crate::datapack::DataPackOverlay::discover(packs.path(), &[], &[])?;
    assert!(overlay.diagnostics.is_empty(), "{:?}", overlay.diagnostics);
    let registry = registry.with_datapacks(&overlay.overlay)?;
    let item = Item::new(Item::HORN, 1)?;
    assert_eq!(
        Instrument::resolve(&item, &registry),
        Some(Instrument {
            sound: InstrumentSound::Registered(
                registry
                    .id("minecraft:sound_event", "minecraft:item.goat_horn.sound.4")
                    .unwrap()
            ),
            duration: 25,
            range: 48.,
        })
    );
    let stack = nbt::snbt::compound(
        r#"{id:"minecraft:goat_horn",count:1,components:{"minecraft:instrument":"fixture:signal"}}"#,
    ).unwrap();
    assert_eq!(
        Instrument::resolve(&Item::parse_template(&stack)?, &registry),
        Some(Instrument {
            sound: InstrumentSound::Registered(
                registry
                    .id("minecraft:sound_event", "minecraft:item.goat_horn.sound.3")
                    .unwrap()
            ),
            duration: 0,
            range: 12.,
        })
    );
    Ok(())
}
