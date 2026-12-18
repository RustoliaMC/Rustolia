//! VibrationSystem.Data and VibrationSelector. Keep coordinates and distance
//! separately: selection and travel use doubles rounded to a float, whereas
//! received power uses the distance between the two block positions.
use super::*;
use crate::nbt::{Compound, Tag};

fn uuid(tag: &Tag) -> Option<Uuid> {
    let Tag::IntArray(words) = tag else {
        return None;
    };
    if words.len() != 4 {
        return None;
    }
    let mut value = [0; 16];
    for (bytes, n) in value.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        bytes.copy_from_slice(&n.to_be_bytes());
    }
    Some(value)
}
fn uuid_tag(id: Uuid) -> Tag {
    Tag::IntArray(
        id.as_chunks::<4>()
            .0
            .iter()
            .map(|&b| i32::from_be_bytes(b))
            .collect(),
    )
}

#[derive(Clone, Copy)]
pub(super) struct Vibration {
    pub event: &'static str,
    pub distance: f32,
    pub origin: Point,
    pub source: Option<Uuid>,
    pub projectile_owner: Option<Uuid>,
}

impl Vibration {
    fn load(tag: &Tag) -> Option<Self> {
        let Tag::Compound(data) = tag else {
            return None;
        };
        let Tag::String(event) = data.get("game_event")? else {
            return None;
        };
        let (event, _) = EVENTS.iter().copied().find(|(s, _)| *event == *s)?;
        let &Tag::Float(bits) = data.get("distance")? else {
            return None;
        };
        let distance = f32::from_bits(bits);
        if !(0.0..=128.).contains(&distance) {
            return None;
        }
        let Tag::List(pos) = data.get("pos")? else {
            return None;
        };
        if pos.len() != 3 {
            return None;
        }
        let mut origin = [0.; 3];
        for (v, coord) in origin.iter_mut().zip(pos) {
            let &Tag::Double(val) = coord else {
                return None;
            };
            *v = f64::from_bits(val);
            if !v.is_finite() || v.abs() > 30_000_001. {
                return None;
            }
        }
        let source = data.get("source").and_then(uuid);
        let projectile_owner = data.get("projectile_owner").and_then(uuid);
        let candidate = Self {
            event,
            distance,
            origin,
            source,
            projectile_owner,
        };
        (candidate.save() == *tag).then_some(candidate)
    }
    fn save(self) -> Tag {
        let mut data = Compound::new();
        data.insert("game_event", Tag::String(self.event.into()));
        data.insert("distance", Tag::Float(self.distance.to_bits()));
        data.insert(
            "pos",
            Tag::List(self.origin.map(|v| Tag::Double(v.to_bits())).to_vec()),
        );
        if let Some(id) = self.source {
            data.insert("source", uuid_tag(id));
        }
        if let Some(id) = self.projectile_owner {
            data.insert("projectile_owner", uuid_tag(id));
        }
        Tag::Compound(data)
    }
}

pub(in crate::play::world::circuit) struct Station {
    pub pos: Pos,
    pub name: &'static str,
    pub range: i32,
    pub frequency: u8,
    candidate: Option<Box<Vibration>>,
    pub(super) current: Option<Box<Vibration>>,
    tick: i64,
    pub remaining: i32,
    pub particle: bool,
}

impl Station {
    fn empty(pos: Pos, name: &'static str) -> Self {
        Self {
            pos,
            name,
            range: if name == CALIBRATED { 16 } else { 8 },
            frequency: 0,
            candidate: None,
            current: None,
            tick: -1,
            remaining: 0,
            particle: false,
        }
    }

    fn read(fields: &Compound) -> Option<Self> {
        let &Tag::Int(x) = fields.get("x")? else {
            return None;
        };
        let &Tag::Int(y) = fields.get("y")? else {
            return None;
        };
        let &Tag::Int(z) = fields.get("z")? else {
            return None;
        };
        let Tag::String(id) = fields.get("id")? else {
            return None;
        };
        let name = if *id == NORMAL {
            NORMAL
        } else if *id == CALIBRATED {
            CALIBRATED
        } else {
            return None;
        };
        let mut result = Self::empty([x, y, z], name);
        if let Some(value) = fields.get("Paper.ListenerRange") {
            let &Tag::Int(range @ 1..=64) = value else {
                return None;
            };
            result.range = range;
        }
        if let Some(value) = fields.get("last_vibration_frequency") {
            let &Tag::Int(f @ 0..=15) = value else {
                return None;
            };
            result.frequency = f as u8;
        }
        if let Some(value) = fields.get("listener") {
            let Tag::Compound(data) = value else {
                return None;
            };
            if let Some(tag) = data.get("event") {
                result.current = Some(Box::new(Vibration::load(tag)?));
                result.particle = true;
            }
            if let Some(value) = data.get("event_delay") {
                let &Tag::Int(delay @ 0..=128) = value else {
                    return None;
                };
                result.remaining = delay;
            }
            if let Some(value) = data.get("selector") {
                let Tag::Compound(selector) = value else {
                    return None;
                };
                let &Tag::Long(tick) = selector.get("tick")? else {
                    return None;
                };
                result.tick = tick;
                if let Some(tag) = selector.get("event") {
                    result.candidate = Some(Box::new(Vibration::load(tag)?));
                }
                if selector.len() != 1 + usize::from(result.candidate.is_some()) {
                    return None;
                }
            }
            if data.len()
                != ["selector", "event", "event_delay"]
                    .iter()
                    .filter(|k| data.get(k).is_some())
                    .count()
            {
                return None;
            }
        }
        Some(result)
    }

    pub(super) fn propose(&mut self, now: i64, value: Vibration) -> bool {
        if let Some(old) = self.candidate.as_ref()
            && (self.tick != now
                || old.distance < value.distance
                || old.distance == value.distance && frequency(old.event) >= frequency(value.event))
        {
            return false;
        }
        self.candidate = Some(Box::new(value));
        self.tick = now;
        true
    }

    pub fn select(&mut self, now: i64) {
        if self.current.is_none()
            && self.tick < now
            && let Some(candidate) = self.candidate.take()
        {
            self.tick = -1;
            self.remaining = candidate.distance.floor() as i32;
            self.current = Some(candidate);
            self.particle = true;
        }
    }

    pub fn busy(&self) -> bool {
        self.current.is_some() || self.candidate.is_some()
    }

    fn tag(&self) -> Tag {
        let mut tag = Compound::new();
        let mut selector = Compound::new();
        if let Some(value) = self.candidate.as_ref() {
            selector.insert("event", value.save());
        }
        selector.insert("tick", Tag::Long(self.tick));
        if let Some(value) = self.current.as_ref() {
            tag.insert("event", value.save());
        }
        tag.insert("selector", Tag::Compound(selector));
        tag.insert("event_delay", Tag::Int(self.remaining));
        Tag::Compound(tag)
    }

    pub fn save(&self, data: &mut ChunkData) -> io::Result<()> {
        data.set_sensor(self.pos, self.name, self.frequency, self.tag())
    }
}

pub(in crate::play::world) fn new_sensor(
    data: &mut ChunkData,
    pos: Pos,
    name: &str,
) -> io::Result<()> {
    let kind = match name {
        NORMAL => NORMAL,
        CALIBRATED => CALIBRATED,
        _ => return Err(invalid("invalid sculk sensor type")),
    };
    if data.find_block_entity_id(pos, kind)?.is_some() {
        return Err(invalid("duplicate sculk sensor"));
    }
    Station::empty(pos, kind).save(data)
}

pub(in crate::play::world) fn remove_sensor(
    data: &mut ChunkData,
    pos: Pos,
    name: &str,
) -> io::Result<()> {
    let Some((_, fields)) = data.find_block_entity_id(pos, name)? else {
        return Ok(());
    };
    if Station::read(fields).is_none()
        || fields
            .iter()
            .any(|(key, value)| match key.to_string_lossy().as_str() {
                "id"
                | "x"
                | "y"
                | "z"
                | "keepPacked"
                | "listener"
                | "last_vibration_frequency"
                | "Paper.ListenerRange" => false,
                "components" => !matches!(value,Tag::Compound(c) if c.is_empty()),
                _ => true,
            })
    {
        return Err(invalid("unsupported sculk sensor data"));
    }
    data.remove_sensor(pos, name)
}

impl Queue {
    pub(in crate::play::world) fn invalidate_sensors(&mut self) {
        self.sensors = None;
    }
}

impl Loaded {
    pub(super) fn index_sensors(&mut self, in_place_java: bool) {
        if self.circuit.sensors.is_some() || (self.copied && !in_place_java) || !self.editable {
            return;
        }
        let snapshot = self.chunk.read().unwrap();
        let mut listeners = Vec::new();
        if let Ok(entries) = snapshot.block_entities() {
            for entry in entries {
                if let Tag::Compound(fields) = entry
                    && let Some(Tag::String(id)) = fields.get("id")
                    && (*id == NORMAL || *id == CALIBRATED)
                    && let Some(station) = Station::read(fields)
                    && snapshot
                        .block(station.pos[0], station.pos[1], station.pos[2])
                        .is_some_and(|block| *block.name() == station.name)
                    && snapshot
                        .find_block_entity_id(station.pos, station.name)
                        .is_ok()
                {
                    listeners.push(station);
                }
            }
        }
        // BlockEntity listeners dispatch in chunk section order.
        listeners.sort_by_key(|s| s.pos[1] >> 4);
        self.circuit.sensors = Some(listeners.into_boxed_slice());
    }
}
