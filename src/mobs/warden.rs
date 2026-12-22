//! Warden state. Suspects are keyed by persisted identity, never by the
//! transient entity id assigned on each world load.
use crate::nbt::{Compound, Tag};
use crate::protocol::invalid;
use std::io;

pub(crate) type Uuid = [u8; 16];

#[derive(Clone, Debug)]
pub(crate) struct Signal {
    pub delay: i32,
    pub point: [f64; 3],
    pub distance: f32,
    pub source: Option<Uuid>,
    pub projectile: bool,
    pub resume: bool,
}

impl Signal {
    fn read(listener: &Compound) -> io::Result<Option<Self>> {
        let Some(event) = listener.get("event") else {
            return Ok(None);
        };
        let Tag::Compound(data) = event else {
            return Err(invalid("invalid warden event"));
        };
        let (Some(Tag::String(name)), Some(Tag::List(pos)), Some(&Tag::Float(bits))) = (
            data.get("game_event"),
            data.get("pos"),
            data.get("distance"),
        ) else {
            return Err(invalid("incomplete warden event"));
        };
        let distance = f32::from_bits(bits);
        if pos.len() != 3 || !(0. ..=16.).contains(&distance) {
            return Err(invalid("invalid warden vibration range"));
        }
        let mut point = [0.; 3];
        for (v, coord) in point.iter_mut().zip(pos) {
            let Tag::Double(n) = coord else {
                return Err(invalid("invalid warden event position"));
            };
            *v = f64::from_bits(*n);
            if !v.is_finite() {
                return Err(invalid("nonfinite warden event position"));
            }
        }
        let delay = match listener.get("event_delay") {
            None => 0,
            Some(&Tag::Int(n @ 0..=16)) => n,
            _ => return Err(invalid("invalid warden event delay")),
        };
        let owner = data.get("projectile_owner");
        let source = match owner.or_else(|| data.get("source")) {
            None => None,
            Some(Tag::IntArray(parts)) if parts.len() == 4 => {
                let mut uuid = [0; 16];
                for (bytes, n) in uuid.as_chunks_mut::<4>().0.iter_mut().zip(parts) {
                    bytes.copy_from_slice(&n.to_be_bytes());
                }
                Some(uuid)
            }
            _ => return Err(invalid("invalid warden event UUID")),
        };
        Ok(Some(Self {
            delay,
            point,
            distance,
            source,
            projectile: owner.is_some() || *name == "minecraft:projectile_land",
            resume: true,
        }))
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Warden {
    pub anger: i32,
    pub suspects: Vec<(Uuid, i32)>,
    pub pose: u8,
    pub events: [u32; 3],
    pub phase: i32,
    pub dig: i32,
    pub sniff: i32,
    pub touch: i32,
    pub vibration: i32,
    pub projectile: i32,
    pub disturbance: Option<([f64; 3], i32)>,
    pub sonic: i32,
    pub charging: i32,
    pub focus: Option<Uuid>,
    pub hurt: u32,
    pub discard: bool,
    pub signal: Option<Signal>,
    listener: Compound,
    memories: Compound,
}

impl Default for Warden {
    fn default() -> Self {
        Self {
            anger: 0,
            suspects: vec![],
            pose: 0,
            events: [0; 3],
            phase: 0,
            dig: 1200,
            sniff: 100,
            touch: 0,
            vibration: 0,
            projectile: 0,
            disturbance: None,
            sonic: 200,
            charging: 0,
            focus: None,
            hurt: 0,
            discard: false,
            signal: None,
            listener: Compound::new(),
            memories: Compound::new(),
        }
    }
}

impl Warden {
    pub fn listen(&mut self, name: &str, point: [f64; 3], distance: f32, source: Option<Uuid>) {
        let projectile = name == "minecraft:projectile_land";
        let mut data = Compound::new();
        data.insert("game_event", Tag::String(name.into()));
        data.insert("distance", Tag::Float(distance.to_bits()));
        data.insert(
            "pos",
            Tag::List(point.map(|n| Tag::Double(n.to_bits())).to_vec()),
        );
        if let Some(uuid) = source {
            let words = uuid
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&n| i32::from_be_bytes(n))
                .collect();
            data.insert(
                if projectile {
                    "projectile_owner"
                } else {
                    "source"
                },
                Tag::IntArray(words),
            );
        }
        self.listener.insert("event", Tag::Compound(data));
        self.signal = Some(Signal {
            delay: (distance as i32).max(1),
            point,
            distance,
            source,
            projectile,
            resume: false,
        });
    }

    pub fn emerge(&mut self) {
        self.pose = 13;
        self.phase = 134;
    }
    pub fn buried(&self) -> bool {
        matches!(self.pose, 13 | 14)
    }
    pub fn event(&mut self, index: usize) {
        self.events[index] = self.events[index].wrapping_add(1);
    }
    pub fn anger_at(&self, uuid: Uuid) -> i32 {
        self.suspects
            .iter()
            .find(|(id, _)| *id == uuid)
            .map_or(0, |(_, n)| *n)
    }

    pub fn set_anger(&mut self, uuid: Uuid, value: i32) {
        let value = value.clamp(0, 150);
        if value == 0 {
            self.suspects.retain(|(id, _)| *id != uuid);
        } else if let Some((_, n)) = self.suspects.iter_mut().find(|(id, _)| *id == uuid) {
            *n = value
        } else {
            self.suspects.push((uuid, value));
        }
        self.dig = 1200;
    }

    pub fn advance(&mut self, ticks: i32) {
        for n in [
            &mut self.dig,
            &mut self.sniff,
            &mut self.touch,
            &mut self.vibration,
            &mut self.projectile,
            &mut self.sonic,
        ] {
            *n = (*n - 1).max(0);
        }
        if let Some((_, ttl)) = self.disturbance.as_mut() {
            *ttl -= 1;
            if *ttl <= 0 {
                self.disturbance = None;
            }
        }
        if ticks % 20 == 0 {
            self.suspects.retain_mut(|(_, n)| {
                *n -= 1;
                *n > 0
            });
        }
    }

    pub(super) fn load(&mut self, tag: &Compound) -> io::Result<()> {
        if let Some(value) = tag.get("anger") {
            let Tag::Compound(fields) = value else {
                return Err(invalid("invalid warden anger"));
            };
            if let Some(suspects) = fields.get("suspects") {
                let Tag::List(list) = suspects else {
                    return Err(invalid("invalid warden suspects"));
                };
                for entry in list {
                    let Tag::Compound(pair) = entry else {
                        return Err(invalid("invalid warden suspect"));
                    };
                    let (Some(Tag::IntArray(parts)), Some(&Tag::Int(level @ 0..=150))) =
                        (pair.get("uuid"), pair.get("anger"))
                    else {
                        return Err(invalid("invalid warden suspect data"));
                    };
                    if parts.len() != 4 {
                        return Err(invalid("invalid warden suspect UUID"));
                    }
                    let mut uuid = [0; 16];
                    for (out, n) in uuid.as_chunks_mut::<4>().0.iter_mut().zip(parts) {
                        out.copy_from_slice(&n.to_be_bytes())
                    }
                    self.set_anger(uuid, level);
                }
            }
        }
        if let Some(value) = tag.get("listener") {
            let Tag::Compound(listener) = value else {
                return Err(invalid("invalid warden listener"));
            };
            self.signal = Signal::read(listener)?;
            self.listener = listener.clone();
        }
        if let Some(value) = tag.get("Brain") {
            let Tag::Compound(brain) = value else {
                return Err(invalid("invalid warden brain"));
            };
            if let Some(Tag::Compound(memories)) = brain.get("memories") {
                self.memories = memories.clone();
            }
            let ttl = |name: &str| {
                if let Some(Tag::Compound(m)) = self.memories.get(name)
                    && let Some(&Tag::Long(n)) = m.get("ttl")
                {
                    n.clamp(0, i64::from(i32::MAX)) as i32
                } else {
                    0
                }
            };
            self.dig = ttl("minecraft:dig_cooldown");
            self.sniff = ttl("minecraft:sniff_cooldown");
            self.vibration = ttl("minecraft:vibration_cooldown");
            self.touch = ttl("minecraft:touch_cooldown");
            self.sonic = ttl("minecraft:sonic_boom_cooldown");
            self.projectile = ttl("minecraft:recent_projectile");
            self.phase = ttl("minecraft:is_emerging").min(134);
            if self.phase > 0 {
                self.pose = 13;
            }
        }
        self.anger = self.suspects.iter().map(|p| p.1).max().unwrap_or(0);
        Ok(())
    }

    pub(super) fn save(&self, tag: &mut Compound) {
        let pairs = self
            .suspects
            .iter()
            .map(|(id, n)| {
                let uuid = id
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|&p| i32::from_be_bytes(p))
                    .collect();
                Tag::Compound(
                    [("uuid", Tag::IntArray(uuid)), ("anger", Tag::Int(*n))]
                        .into_iter()
                        .collect(),
                )
            })
            .collect();
        tag.insert(
            "anger",
            Tag::Compound([("suspects", Tag::List(pairs))].into_iter().collect()),
        );
        let mut listener = self.listener.clone();
        if let Some(signal) = &self.signal {
            listener.insert("event_delay", Tag::Int(signal.delay));
        } else {
            listener.remove("event");
            listener.remove("event_delay");
        }
        tag.insert("listener", Tag::Compound(listener));
        let mut memories = self.memories.clone();
        for (name, ttl) in [
            ("minecraft:dig_cooldown", self.dig),
            ("minecraft:sniff_cooldown", self.sniff),
            ("minecraft:vibration_cooldown", self.vibration),
            ("minecraft:touch_cooldown", self.touch),
            ("minecraft:sonic_boom_cooldown", self.sonic),
            ("minecraft:recent_projectile", self.projectile),
            (
                "minecraft:is_emerging",
                if self.pose == 13 { self.phase } else { 0 },
            ),
        ] {
            if ttl <= 0 {
                memories.remove(name);
                continue;
            }
            memories.insert(
                name,
                Tag::Compound(
                    [
                        ("value", Tag::Compound(Compound::new())),
                        ("ttl", Tag::Long(ttl.into())),
                    ]
                    .into_iter()
                    .collect(),
                ),
            );
        }
        tag.insert(
            "Brain",
            Tag::Compound(
                [("memories", Tag::Compound(memories))]
                    .into_iter()
                    .collect(),
            ),
        );
    }
}

#[test]
fn warden_flight_resumes_at_remaining_delay_and_is_consumed_once() -> io::Result<()> {
    let mut w = Warden::default();
    w.listen(
        "minecraft:projectile_land",
        [1.5, 64., 2.],
        9.5,
        Some([42; 16]),
    );
    w.signal.as_mut().unwrap().delay = 4;
    let mut tag = Compound::new();
    w.save(&mut tag);
    let mut loaded = Warden::default();
    loaded.load(&tag)?;
    let signal = loaded.signal.take().unwrap();
    assert!(signal.resume && signal.projectile);
    assert_eq!(signal.source, Some([42; 16]));
    assert_eq!((signal.delay, signal.distance), (4, 9.5));
    assert_eq!(signal.point, [1.5, 64., 2.]);
    loaded.save(&mut tag);
    loaded.load(&tag)?;
    assert!(loaded.signal.is_none());
    Ok(())
}
