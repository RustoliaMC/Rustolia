//! Owner-local scheduled callbacks and their saved NBT format.

use super::{invalid_data, saveddata::SavedDataType};
use crate::{
    core_math::core::normalize_identifier,
    nbt::{Compound, Tag},
};
use std::{
    cmp::Ordering,
    collections::{BinaryHeap, HashMap},
    io,
};

pub trait FunctionContext {
    fn execute_function(&mut self, id: &str);
    fn functions_in_tag(&self, id: &str) -> Vec<String>;
}

pub trait TimerCallback<C> {
    fn handle(&self, context: &mut C, queue: &mut TimerQueue<Self>, time: i64)
    where
        Self: Sized;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionCallback(pub String);
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionTagCallback(pub String);

impl<C: FunctionContext> TimerCallback<C> for FunctionCallback {
    fn handle(&self, context: &mut C, _: &mut TimerQueue<Self>, _: i64) {
        context.execute_function(&self.0);
    }
}
impl<C: FunctionContext> TimerCallback<C> for FunctionTagCallback {
    fn handle(&self, context: &mut C, _: &mut TimerQueue<Self>, _: i64) {
        for id in context.functions_in_tag(&self.0) {
            context.execute_function(&id);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScheduledCallback {
    Function(FunctionCallback),
    FunctionTag(FunctionTagCallback),
}

impl<C: FunctionContext> TimerCallback<C> for ScheduledCallback {
    fn handle(&self, context: &mut C, _: &mut TimerQueue<Self>, _: i64) {
        match self {
            Self::Function(callback) => context.execute_function(&callback.0),
            Self::FunctionTag(callback) => {
                for id in context.functions_in_tag(&callback.0) {
                    context.execute_function(&id);
                }
            }
        }
    }
}

pub struct TimerCallbacks<T> {
    pub encode: fn(&T) -> io::Result<Compound>,
    pub decode: fn(&Compound) -> io::Result<T>,
}

impl TimerCallbacks<ScheduledCallback> {
    pub const SERVER_CALLBACKS: Self = Self {
        encode: encode_callback,
        decode: decode_callback,
    };
}

fn string(nbt: &Compound, name: &str) -> io::Result<String> {
    match nbt.get(name) {
        Some(Tag::String(value)) => {
            String::from_utf16(value.as_utf16()).map_err(|_| invalid_data("invalid timer string"))
        }
        _ => Err(invalid_data("missing timer string")),
    }
}

fn encode_callback(callback: &ScheduledCallback) -> io::Result<Compound> {
    let (kind, id) = match callback {
        ScheduledCallback::Function(FunctionCallback(id)) => ("minecraft:function", id),
        ScheduledCallback::FunctionTag(FunctionTagCallback(id)) => ("minecraft:function_tag", id),
    };
    let id = normalize_identifier(id).ok_or_else(|| invalid_data("invalid function identifier"))?;
    let mut nbt = Compound::new();
    nbt.insert("type", Tag::String(kind.into()));
    nbt.insert("id", Tag::String(id.into()));
    Ok(nbt)
}

fn decode_callback(nbt: &Compound) -> io::Result<ScheduledCallback> {
    let id = normalize_identifier(&string(nbt, "id")?)
        .ok_or_else(|| invalid_data("invalid function identifier"))?;
    match normalize_identifier(&string(nbt, "type")?).as_deref() {
        Some("minecraft:function") => Ok(ScheduledCallback::Function(FunctionCallback(id))),
        Some("minecraft:function_tag") => {
            Ok(ScheduledCallback::FunctionTag(FunctionTagCallback(id)))
        }
        _ => Err(invalid_data("unknown timer callback type")),
    }
}

#[derive(Debug)]
pub struct TimerEvent<T> {
    pub trigger_time: i64,
    pub sequential_id: u64,
    pub id: String,
    pub callback: T,
}

impl<T> TimerEvent<T> {
    fn key(&self) -> (i64, u64) {
        (self.trigger_time, self.sequential_id)
    }
}

impl<T> Ord for TimerEvent<T> {
    fn cmp(&self, other: &Self) -> Ordering {
        other.key().cmp(&self.key())
    }
}
impl<T> PartialOrd for TimerEvent<T> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl<T> PartialEq for TimerEvent<T> {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}
impl<T> Eq for TimerEvent<T> {}

pub struct TimerQueue<T = ScheduledCallback> {
    queue: BinaryHeap<TimerEvent<T>>,
    events: HashMap<String, HashMap<i64, u64>>,
    sequential_id: u64,
    dirty: bool,
}

impl<T> Default for TimerQueue<T> {
    fn default() -> Self {
        Self {
            queue: BinaryHeap::new(),
            events: HashMap::new(),
            sequential_id: 0,
            dirty: false,
        }
    }
}

impl<T> TimerQueue<T> {
    pub fn schedule(&mut self, id: impl Into<String>, time: i64, callback: T) -> bool {
        let id = id.into();
        let row = self.events.entry(id.clone()).or_default();
        let std::collections::hash_map::Entry::Vacant(slot) = row.entry(time) else {
            return false;
        };
        self.sequential_id = self.sequential_id.wrapping_add(1);
        slot.insert(self.sequential_id);
        self.queue.push(TimerEvent {
            trigger_time: time,
            sequential_id: self.sequential_id,
            id,
            callback,
        });
        self.dirty = true;
        true
    }

    pub fn remove(&mut self, id: &str) -> usize {
        self.dirty = true;
        let Some(row) = self.events.remove(id) else {
            return 0;
        };
        self.queue.retain(|event| {
            event.id != id || row.get(&event.trigger_time) != Some(&event.sequential_id)
        });
        row.len()
    }

    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.events.keys().map(String::as_str)
    }
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }
    pub fn set_dirty(&mut self, dirty: bool) {
        self.dirty = dirty;
    }

    pub fn tick<C>(&mut self, context: &mut C, time: i64)
    where
        T: TimerCallback<C>,
    {
        while self
            .queue
            .peek()
            .is_some_and(|event| event.trigger_time <= time)
        {
            let event = self.queue.pop().unwrap();
            if let Some(row) = self.events.get_mut(&event.id) {
                // Canvas removes the current tick's entry even when the event is overdue.
                row.remove(&time);
                if row.is_empty() {
                    self.events.remove(&event.id);
                }
            }
            self.dirty = true;
            event.callback.handle(context, self, time);
        }
    }

    pub fn encode(&self, callbacks: &TimerCallbacks<T>) -> io::Result<Compound> {
        let mut events: Vec<_> = self.queue.iter().collect();
        events.sort_unstable_by_key(|event| event.key());
        let events = events
            .into_iter()
            .map(|event| {
                let mut nbt = Compound::new();
                nbt.insert("trigger_time", Tag::Long(event.trigger_time));
                nbt.insert("id", Tag::String(event.id.as_str().into()));
                nbt.insert(
                    "callback",
                    Tag::Compound((callbacks.encode)(&event.callback)?),
                );
                Ok(Tag::Compound(nbt))
            })
            .collect::<io::Result<Vec<_>>>()?;
        let mut nbt = Compound::new();
        nbt.insert("events", Tag::List(events));
        Ok(nbt)
    }

    pub fn decode(nbt: &Compound, callbacks: &TimerCallbacks<T>) -> io::Result<Self> {
        let Some(Tag::List(events)) = nbt.get("events") else {
            return Err(invalid_data("missing timer events"));
        };
        let mut queue = Self::default();
        for event in events {
            let Tag::Compound(event) = event else {
                return Err(invalid_data("invalid timer event"));
            };
            let time = match event.get("trigger_time") {
                Some(Tag::Long(time)) => *time,
                Some(Tag::Int(time)) => i64::from(*time),
                Some(Tag::Short(time)) => i64::from(*time),
                Some(Tag::Byte(time)) => i64::from(*time),
                Some(Tag::Float(bits)) => f32::from_bits(*bits) as i64,
                Some(Tag::Double(bits)) => f64::from_bits(*bits) as i64,
                _ => return Err(invalid_data("invalid timer trigger time")),
            };
            let Some(Tag::Compound(callback)) = event.get("callback") else {
                return Err(invalid_data("missing timer callback"));
            };
            queue.schedule(string(event, "id")?, time, (callbacks.decode)(callback)?);
        }
        Ok(queue)
    }
}

impl TimerQueue {
    pub const TYPE: SavedDataType<Self> = SavedDataType {
        id: "minecraft:scheduled_events",
        constructor: Self::default,
        encode: |queue| queue.encode(&TimerCallbacks::SERVER_CALLBACKS),
        decode: |nbt| Self::decode(nbt, &TimerCallbacks::SERVER_CALLBACKS),
        data_fix_type: "saved_data/scheduled_events",
    };
}
