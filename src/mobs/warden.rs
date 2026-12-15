//! Warden state. Suspects are keyed by persisted identity, never by the
//! transient entity id assigned on each world load.
use crate::nbt::{Compound, Tag};
use crate::protocol::invalid;
use std::io;

pub(crate) type Uuid = [u8; 16];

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
    pub signal: Option<(i32, [f64; 3], Option<Uuid>, bool)>,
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
        tag.insert("listener", Tag::Compound(self.listener.clone()));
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
