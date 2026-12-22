use crate::nbt::{Compound, Tag};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, Weak};

/// Empty entities need no allocation, and simulation snapshots share immutable tags.
#[derive(Clone, Debug, Default)]
pub(crate) struct PersistentData(Option<Arc<Compound>>);

impl PersistentData {
    pub const ENTITY_KEY: &str = "BukkitValues";

    pub fn read(fields: &Compound, key: &str) -> Self {
        match fields.get(key) {
            Some(Tag::Compound(data)) if !data.is_empty() => Self(Some(Arc::new(data.clone()))),
            _ => Self::default(),
        }
    }

    pub fn write(&self, fields: &mut Compound, key: &str) {
        if let Some(data) = &self.0 {
            fields.insert(key, Tag::Compound((**data).clone()));
        } else {
            fields.remove(key);
        }
    }

    pub fn snapshot(&self) -> Compound {
        self.0.as_deref().cloned().unwrap_or_default()
    }

    pub fn replace(&mut self, data: Compound) {
        self.0 = (!data.is_empty()).then(|| Arc::new(data));
    }
}

// Pending launches and drops are not yet in a world index. Callbacks can
// also run while a simulation lock is held. The entity owns its compound
// across both stages, including copies made for a region tick. This weak
// index only locates it and never keeps a cancelled or removed entity alive.
type Key = (i32, i32);
static ACTIVE: LazyLock<Mutex<HashMap<Key, Weak<Holder>>>> = LazyLock::new(Default::default);

#[derive(Debug)]
struct Holder {
    key: Key,
    uuid: [u8; 16],
    data: Mutex<PersistentData>,
}

impl Drop for Holder {
    fn drop(&mut self) {
        let mut active = ACTIVE.lock().unwrap();
        if active
            .get(&self.key)
            .is_some_and(|w| std::ptr::eq(w.as_ptr(), self))
        {
            active.remove(&self.key);
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct EventData(Arc<Holder>);

impl PartialEq for EventData {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.snapshot() == other.snapshot()
    }
}

impl EventData {
    fn key(id: i32, uuid: [u8; 16]) -> Key {
        // java.util.UUID.hashCode, paired with the runtime entity ID.
        (
            id,
            uuid.as_chunks::<4>()
                .0
                .iter()
                .fold(0, |n, b| n ^ i32::from_be_bytes(*b)),
        )
    }

    pub fn new(id: i32, uuid: [u8; 16]) -> Self {
        let key = Self::key(id, uuid);
        if let Some(existing) = Self::find(id, key.1)
            && existing.0.uuid == uuid
        {
            return existing;
        }
        Self::load(id, uuid, &Compound::new())
    }

    pub fn load(id: i32, uuid: [u8; 16], fields: &Compound) -> Self {
        let key = Self::key(id, uuid);
        let holder = Arc::new(Holder {
            key,
            uuid,
            data: Mutex::new(PersistentData::read(fields, PersistentData::ENTITY_KEY)),
        });
        ACTIVE.lock().unwrap().insert(key, Arc::downgrade(&holder));
        Self(holder)
    }

    pub fn find(id: i32, hash: i32) -> Option<Self> {
        ACTIVE.lock().unwrap().get(&(id, hash))?.upgrade().map(Self)
    }

    pub fn snapshot(&self) -> Compound {
        self.0.data.lock().unwrap().snapshot()
    }

    pub fn replace(&self, data: Compound) {
        self.0.data.lock().unwrap().replace(data);
    }

    pub fn write(&self, fields: &mut Compound) {
        self.0
            .data
            .lock()
            .unwrap()
            .write(fields, PersistentData::ENTITY_KEY);
    }
}
