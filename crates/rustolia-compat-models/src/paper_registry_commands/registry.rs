//! Rust-owned registry access and bootstrap lifecycle.

use super::catalog::{RegistryId, RegistryKind, by_api_key, by_game_key, by_legacy_type};
use super::data::{EntryData, PaperRegistryBuilder, PaperRegistryBuilderFactory, Value};
use super::sets::{Key, RegistryHolder, TagKey, TypedKey, check_registry};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RegistryError {
    InvalidKey(String),
    UnknownRegistry(String),
    Unavailable(RegistryId),
    DuplicateRegistry(RegistryId),
    WrongRegistry {
        expected: RegistryId,
        actual: RegistryId,
    },
    Unsupported(RegistryId),
    Frozen(RegistryId),
    DuplicateKey(TypedKey),
    MissingKey(TypedKey),
    MissingTag(TagKey),
    UnknownHandle(EntryHandle),
    UnknownField(String),
    InvalidField(String),
    MissingField(&'static str),
    BootstrapPending,
    BootstrapComplete,
    BuilderAlreadyCreated,
    BuilderNotCreated,
    DirectHolder,
    MixedHolders,
    Listener(String),
    Capacity,
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for RegistryError {}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct EntryHandle {
    owner: u64,
    registry: RegistryId,
    raw_id: usize,
    serial: u64,
}

impl EntryHandle {
    pub fn registry(self) -> RegistryId {
        self.registry
    }
    pub fn raw_id(self) -> usize {
        self.raw_id
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RegistrationInfo {
    BuiltIn,
    DataPack(Key),
    Experimental,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RegisteredEntry {
    pub key: TypedKey,
    pub handle: EntryHandle,
    pub data: EntryData,
    pub registration: RegistrationInfo,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaperTag {
    pub key: TagKey,
    pub handles: Vec<EntryHandle>,
}

impl PaperTag {
    pub fn contains(&self, handle: EntryHandle) -> bool {
        self.handles.contains(&handle)
    }
}

#[derive(Clone, Debug)]
pub struct Registry {
    frozen: bool,
    holders_locked: bool,
    composed: bool,
    pending_copies: BTreeMap<Key, EntryData>,
    entries: Vec<RegisteredEntry>,
    by_key: BTreeMap<Key, usize>,
    tags: BTreeMap<Key, Vec<Key>>,
}

impl Registry {
    fn new() -> Self {
        Self {
            frozen: false,
            holders_locked: false,
            composed: false,
            pending_copies: BTreeMap::new(),
            entries: Vec::new(),
            by_key: BTreeMap::new(),
            tags: BTreeMap::new(),
        }
    }

    pub fn frozen(&self) -> bool {
        self.frozen
    }
    pub fn holders_locked(&self) -> bool {
        self.holders_locked
    }
    pub fn entries(&self) -> &[RegisteredEntry] {
        &self.entries
    }
    pub fn get(&self, key: &Key) -> Option<&RegisteredEntry> {
        self.by_key.get(key).and_then(|id| self.entries.get(*id))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LegacyRegistry {
    Loaded(RegistryId),
    Delayed(RegistryId),
}

impl LegacyRegistry {
    pub fn resolve(self, access: &PaperRegistryAccess) -> Result<&Registry, RegistryError> {
        let (Self::Loaded(id) | Self::Delayed(id)) = self;
        access.registry(id)
    }
}

type EntryCallback =
    dyn Fn(&mut RegistryEntryAddEvent<'_>) -> Result<(), RegistryError> + Send + Sync;
type ComposeCallback =
    dyn Fn(&mut RegistryComposeEvent<'_>) -> Result<(), RegistryError> + Send + Sync;
type EntryFilter = dyn Fn(&TypedKey) -> bool + Send + Sync;

struct Listener<F: ?Sized> {
    priority: Option<i32>,
    callback: Arc<F>,
}

#[derive(Default)]
pub struct PaperRegistryListenerManager {
    entry: BTreeMap<RegistryId, Vec<Listener<EntryCallback>>>,
    compose: BTreeMap<RegistryId, Vec<Listener<ComposeCallback>>>,
}

fn add_listener<F: ?Sized>(listeners: &mut Vec<Listener<F>>, listener: Listener<F>) {
    let key = |listener: &Listener<F>| (listener.priority.is_none(), listener.priority);
    let index = listeners.partition_point(|existing| key(existing) <= key(&listener));
    listeners.insert(index, listener);
}

fn callbacks<F: ?Sized>(
    map: &BTreeMap<RegistryId, Vec<Listener<F>>>,
    id: RegistryId,
) -> Vec<Arc<F>> {
    map.get(&id)
        .into_iter()
        .flatten()
        .map(|entry| Arc::clone(&entry.callback))
        .collect()
}

pub struct RegistryEntryAddEvent<'a> {
    pub key: &'a TypedKey,
    pub builder: &'a mut PaperRegistryBuilder,
    access: &'a PaperRegistryAccess,
}

impl RegistryEntryAddEvent<'_> {
    pub fn get_or_create_tag(
        &self,
        tag: &TagKey,
    ) -> Result<super::sets::RegistrySet, RegistryError> {
        self.access.named_set(tag)
    }
}

pub struct RegistryComposeEvent<'a> {
    registry: RegistryId,
    access: &'a mut PaperRegistryAccess,
}

impl RegistryComposeEvent<'_> {
    pub fn registry_key(&self) -> RegistryId {
        self.registry
    }

    pub fn get_or_create_tag(
        &self,
        tag: &TagKey,
    ) -> Result<super::sets::RegistrySet, RegistryError> {
        self.access.named_set(tag)
    }

    pub fn registry(&mut self) -> WritableCraftRegistry<'_> {
        WritableCraftRegistry {
            registry: self.registry,
            access: self.access,
        }
    }
}

pub struct WritableCraftRegistry<'a> {
    registry: RegistryId,
    access: &'a mut PaperRegistryAccess,
}

impl WritableCraftRegistry<'_> {
    pub fn register_with(
        &mut self,
        key: TypedKey,
        configure: impl FnOnce(&mut PaperRegistryBuilderFactory<'_>) -> Result<(), RegistryError>,
    ) -> Result<EntryHandle, RegistryError> {
        check_registry(self.registry, key.registry)?;
        self.access.validate_write(&key)?;
        let mut factory = PaperRegistryBuilderFactory::new(self.registry, self.access);
        configure(&mut factory)?;
        let mut builder = factory.take()?;
        self.access.fire_entry(&key, &mut builder)?;
        let data = builder.build()?;
        self.access.validate_references(&data)?;
        self.access
            .insert(key, data, RegistrationInfo::Experimental)
    }
}

static NEXT_OWNER: AtomicU64 = AtomicU64::new(1);

pub struct PaperRegistryAccess {
    owner: u64,
    next_serial: u64,
    requested_tags: Mutex<BTreeSet<TagKey>>,
    bootstrap_complete: bool,
    registries: BTreeMap<RegistryId, Registry>,
    listeners: PaperRegistryListenerManager,
}

impl Default for PaperRegistryAccess {
    fn default() -> Self {
        Self {
            owner: NEXT_OWNER.fetch_add(1, Ordering::Relaxed),
            next_serial: 0,
            requested_tags: Mutex::new(BTreeSet::new()),
            bootstrap_complete: false,
            registries: BTreeMap::new(),
            listeners: PaperRegistryListenerManager::default(),
        }
    }
}

impl PaperRegistryAccess {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn finish_bootstrap(&mut self) {
        self.bootstrap_complete = true;
    }

    pub fn on_entry_add(
        &mut self,
        registry: RegistryId,
        priority: Option<i32>,
        filter: Option<Arc<EntryFilter>>,
        callback: impl Fn(&mut RegistryEntryAddEvent<'_>) -> Result<(), RegistryError>
        + Send
        + Sync
        + 'static,
    ) -> Result<(), RegistryError> {
        self.validate_listener(registry)?;
        let callback: Arc<EntryCallback> = Arc::new(move |event| {
            if filter.as_ref().is_none_or(|test| test(event.key)) {
                callback(event)?;
            }
            Ok(())
        });
        add_listener(
            self.listeners.entry.entry(registry).or_default(),
            Listener { priority, callback },
        );
        Ok(())
    }

    pub fn on_compose(
        &mut self,
        registry: RegistryId,
        priority: Option<i32>,
        callback: impl Fn(&mut RegistryComposeEvent<'_>) -> Result<(), RegistryError>
        + Send
        + Sync
        + 'static,
    ) -> Result<(), RegistryError> {
        self.validate_listener(registry)?;
        let callback: Arc<ComposeCallback> = Arc::new(callback);
        add_listener(
            self.listeners.compose.entry(registry).or_default(),
            Listener { priority, callback },
        );
        Ok(())
    }

    fn validate_listener(&self, registry: RegistryId) -> Result<(), RegistryError> {
        if self.bootstrap_complete {
            return Err(RegistryError::BootstrapComplete);
        }
        if !registry.entry().meta.writable {
            return Err(RegistryError::Unsupported(registry));
        }
        Ok(())
    }

    pub fn open(&mut self, registry: RegistryId) -> Result<(), RegistryError> {
        match self.registries.entry(registry) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(Registry::new());
                Ok(())
            }
            std::collections::btree_map::Entry::Occupied(_) => {
                Err(RegistryError::DuplicateRegistry(registry))
            }
        }
    }

    /// Native registries outside the Paper catalog have no API wrapper.
    pub fn open_game_registry(&mut self, key: &str) -> Result<Option<RegistryId>, RegistryError> {
        let key = Key::parse(key)?;
        let Some(id) = by_game_key(key.as_str()) else {
            return Ok(None);
        };
        self.open(id)?;
        Ok(Some(id))
    }

    pub fn registry(&self, id: RegistryId) -> Result<&Registry, RegistryError> {
        self.registries
            .get(&id)
            .ok_or(RegistryError::Unavailable(id))
    }

    pub fn registry_by_key(&self, key: &str) -> Result<&Registry, RegistryError> {
        let id = by_api_key(Key::parse(key)?.as_str())
            .ok_or_else(|| RegistryError::UnknownRegistry(key.into()))?;
        self.registry(id)
    }

    pub fn legacy(&self, name: &str) -> Option<LegacyRegistry> {
        let id = by_legacy_type(name)?;
        if id.entry().meta.delayed {
            Some(LegacyRegistry::Delayed(id))
        } else if self.registries.contains_key(&id) {
            Some(LegacyRegistry::Loaded(id))
        } else {
            None
        }
    }

    pub fn loaded_server_backed(&self) -> impl Iterator<Item = RegistryId> + '_ {
        self.registries
            .keys()
            .copied()
            .filter(|id| id.entry().meta.kind != RegistryKind::ApiOnly)
    }

    pub fn writable(&mut self, id: RegistryId) -> Result<WritableCraftRegistry<'_>, RegistryError> {
        self.require_bootstrap()?;
        let registry = self.registry(id)?;
        if !id.entry().meta.writable {
            return Err(RegistryError::Unsupported(id));
        }
        if registry.frozen {
            return Err(RegistryError::Frozen(id));
        }
        Ok(WritableCraftRegistry {
            registry: id,
            access: self,
        })
    }

    pub fn get(&self, key: &TypedKey) -> Result<&RegisteredEntry, RegistryError> {
        self.registry(key.registry)?
            .get(&key.key)
            .ok_or_else(|| RegistryError::MissingKey(key.clone()))
    }

    pub fn by_handle(&self, handle: EntryHandle) -> Result<&RegisteredEntry, RegistryError> {
        self.registry(handle.registry)?
            .entries
            .get(handle.raw_id)
            .filter(|entry| entry.handle == handle)
            .ok_or(RegistryError::UnknownHandle(handle))
    }

    /// Return a keyed holder or, before holder locking, an unbound API constant.
    pub fn api_holder(&self, key: &TypedKey) -> Result<RegistryHolder, RegistryError> {
        let registry = self.registry(key.registry)?;
        if registry.get(&key.key).is_some() {
            return Ok(RegistryHolder::Reference(key.clone()));
        }
        if key.registry.entry().meta.uses_holder && !registry.holders_locked {
            return Ok(RegistryHolder::Unbound(key.clone()));
        }
        Err(RegistryError::MissingKey(key.clone()))
    }

    pub fn lock_reference_holders(&mut self, id: RegistryId) -> Result<(), RegistryError> {
        let registry = self
            .registries
            .get_mut(&id)
            .ok_or(RegistryError::Unavailable(id))?;
        registry.holders_locked = id.entry().meta.uses_holder;
        Ok(())
    }

    pub fn build_inlined(
        &self,
        id: RegistryId,
        configure: impl FnOnce(&mut PaperRegistryBuilderFactory<'_>) -> Result<(), RegistryError>,
    ) -> Result<RegistryHolder, RegistryError> {
        if !id.entry().meta.buildable || !id.entry().meta.supports_direct {
            return Err(RegistryError::Unsupported(id));
        }
        self.registry(id)?;
        let mut factory = PaperRegistryBuilderFactory::new(id, self);
        configure(&mut factory)?;
        let data = factory.take()?.build()?;
        self.validate_references(&data)?;
        Ok(RegistryHolder::Inlined(data))
    }

    pub fn register_native(
        &mut self,
        key: TypedKey,
        data: EntryData,
        mut registration: RegistrationInfo,
    ) -> Result<EntryHandle, RegistryError> {
        self.require_bootstrap()?;
        check_registry(key.registry, data.registry())?;
        self.validate_write(&key)?;
        let data = if self
            .listeners
            .entry
            .get(&key.registry)
            .is_some_and(|list| !list.is_empty())
        {
            let mut builder = PaperRegistryBuilder::copy(&data)?;
            self.fire_entry(&key, &mut builder)?;
            let modified = builder.build()?;
            if modified != data {
                registration = RegistrationInfo::Experimental;
            }
            modified
        } else {
            data
        };
        self.insert(key, data, registration)
    }

    fn require_bootstrap(&self) -> Result<(), RegistryError> {
        if self.bootstrap_complete {
            Ok(())
        } else {
            Err(RegistryError::BootstrapPending)
        }
    }

    fn fire_entry(
        &self,
        key: &TypedKey,
        builder: &mut PaperRegistryBuilder,
    ) -> Result<(), RegistryError> {
        let mut event = RegistryEntryAddEvent {
            key,
            builder,
            access: self,
        };
        for callback in callbacks(&self.listeners.entry, key.registry) {
            callback(&mut event)?;
        }
        Ok(())
    }

    fn validate_write(&self, key: &TypedKey) -> Result<(), RegistryError> {
        let registry = self.registry(key.registry)?;
        if registry.frozen {
            return Err(RegistryError::Frozen(key.registry));
        }
        if registry.by_key.contains_key(&key.key) {
            return Err(RegistryError::DuplicateKey(key.clone()));
        }
        Ok(())
    }

    /// Make decoded entries available to copy builders before ordered registration.
    pub fn prepare_copy(&mut self, key: TypedKey, data: EntryData) -> Result<(), RegistryError> {
        check_registry(key.registry, data.registry())?;
        self.validate_write(&key)?;
        let registry = self
            .registries
            .get_mut(&key.registry)
            .ok_or(RegistryError::Unavailable(key.registry))?;
        match registry.pending_copies.entry(key.key.clone()) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(data);
                Ok(())
            }
            std::collections::btree_map::Entry::Occupied(_) => {
                Err(RegistryError::DuplicateKey(key))
            }
        }
    }

    pub(crate) fn value_for_copy(&self, key: &TypedKey) -> Result<&EntryData, RegistryError> {
        let registry = self.registry(key.registry)?;
        registry
            .get(&key.key)
            .map(|entry| &entry.data)
            .or_else(|| registry.pending_copies.get(&key.key))
            .ok_or_else(|| RegistryError::MissingKey(key.clone()))
    }

    fn insert(
        &mut self,
        key: TypedKey,
        data: EntryData,
        registration: RegistrationInfo,
    ) -> Result<EntryHandle, RegistryError> {
        let registry = self
            .registries
            .get_mut(&key.registry)
            .ok_or(RegistryError::Unavailable(key.registry))?;
        let raw_id = registry.entries.len();
        let serial = self.next_serial;
        self.next_serial = serial.checked_add(1).ok_or(RegistryError::Capacity)?;
        let handle = EntryHandle {
            registry: key.registry,
            owner: self.owner,
            raw_id,
            serial,
        };
        registry.pending_copies.remove(&key.key);
        registry.by_key.insert(key.key.clone(), raw_id);
        registry.entries.push(RegisteredEntry {
            key,
            handle,
            data,
            registration,
        });
        Ok(handle)
    }

    pub fn define_tag(
        &mut self,
        tag: TagKey,
        members: impl IntoIterator<Item = TypedKey>,
    ) -> Result<(), RegistryError> {
        let mut seen = BTreeSet::new();
        let mut keys = Vec::new();
        for member in members {
            check_registry(tag.registry, member.registry)?;
            if seen.insert(member.key.clone()) {
                keys.push(member.key);
            }
        }
        let registry = self
            .registries
            .get_mut(&tag.registry)
            .ok_or(RegistryError::Unavailable(tag.registry))?;
        if registry.frozen {
            return Err(RegistryError::Frozen(tag.registry));
        }
        registry.tags.insert(tag.key, keys);
        Ok(())
    }

    pub fn has_tag(&self, tag: &TagKey) -> bool {
        self.registry(tag.registry)
            .is_ok_and(|registry| registry.tags.contains_key(&tag.key))
    }

    pub fn named_set(&self, tag: &TagKey) -> Result<super::sets::RegistrySet, RegistryError> {
        let registry = self.registry(tag.registry)?;
        if !registry.tags.contains_key(&tag.key) {
            if registry.frozen {
                return Err(RegistryError::MissingTag(tag.clone()));
            }
            self.requested_tags
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(tag.clone());
        }
        Ok(super::sets::RegistrySet::Named(tag.clone()))
    }

    pub fn tag_keys(&self, tag: &TagKey) -> Result<Vec<TypedKey>, RegistryError> {
        self.registry(tag.registry)?
            .tags
            .get(&tag.key)
            .ok_or_else(|| RegistryError::MissingTag(tag.clone()))
            .map(|keys| {
                keys.iter()
                    .map(|key| TypedKey {
                        registry: tag.registry,
                        key: key.clone(),
                    })
                    .collect()
            })
    }

    pub fn tag(&self, tag: &TagKey) -> Result<PaperTag, RegistryError> {
        let handles = self
            .tag_keys(tag)?
            .iter()
            .map(|key| Ok(self.get(key)?.handle))
            .collect::<Result<_, RegistryError>>()?;
        Ok(PaperTag {
            key: tag.clone(),
            handles,
        })
    }

    pub fn tags(&self, id: RegistryId) -> Result<impl Iterator<Item = TagKey> + '_, RegistryError> {
        Ok(self
            .registry(id)?
            .tags
            .keys()
            .cloned()
            .map(move |key| TagKey { registry: id, key }))
    }

    fn validate_references(&self, data: &EntryData) -> Result<(), RegistryError> {
        fn validate(access: &PaperRegistryAccess, value: &Value) -> Result<(), RegistryError> {
            match value {
                Value::Reference(key) => {
                    access.get(key)?;
                }
                Value::Holder(holder) => match holder.as_ref() {
                    RegistryHolder::Reference(key) => {
                        access.get(key)?;
                    }
                    RegistryHolder::Inlined(data) => {
                        access.validate_references(data)?;
                    }
                    RegistryHolder::Unbound(key) => {
                        return Err(RegistryError::MissingKey(key.clone()));
                    }
                },
                Value::Set(super::sets::RegistrySet::Named(tag)) => {
                    access.named_set(tag)?;
                }
                Value::Set(set) => {
                    set.resolve(access)?;
                }
                Value::List(values) => {
                    for value in values {
                        validate(access, value)?;
                    }
                }
                Value::Record(fields) => {
                    for value in fields.values() {
                        validate(access, value)?;
                    }
                }
                _ => {}
            }
            Ok(())
        }
        for value in data.fields().values() {
            validate(self, value)?;
        }
        Ok(())
    }

    /// Runs compose listeners after locking reference holders. Data-pack tags
    /// can be bound between this phase and the final freeze.
    pub fn compose(&mut self, id: RegistryId) -> Result<(), RegistryError> {
        self.require_bootstrap()?;
        let registry = self.registry(id)?;
        if registry.composed {
            return Ok(());
        }
        let listeners = callbacks(&self.listeners.compose, id);
        let checkpoint = (!listeners.is_empty()).then(|| {
            let requested = self
                .requested_tags
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            (registry.clone(), requested)
        });
        let registry = self
            .registries
            .get_mut(&id)
            .ok_or(RegistryError::Unavailable(id))?;
        registry.holders_locked = id.entry().meta.uses_holder;
        let mut event = RegistryComposeEvent {
            registry: id,
            access: self,
        };
        for callback in listeners {
            if let Err(error) = callback(&mut event) {
                if let Some((registry, requested_tags)) = checkpoint {
                    self.registries.insert(id, registry);
                    *self
                        .requested_tags
                        .get_mut()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = requested_tags;
                }
                return Err(error);
            }
        }
        self.registries
            .get_mut(&id)
            .ok_or(RegistryError::Unavailable(id))?
            .composed = true;
        Ok(())
    }

    pub fn freeze(&mut self, id: RegistryId) -> Result<(), RegistryError> {
        self.compose(id)?;
        let registry = self.registry(id)?;
        if registry.frozen {
            return Ok(());
        }
        for tag in self.tags(id)? {
            self.tag(&tag)?;
        }
        for entry in registry.entries() {
            if id.entry().meta.buildable {
                self.validate_references(&entry.data)?;
            }
        }
        let registry = self
            .registries
            .get_mut(&id)
            .ok_or(RegistryError::Unavailable(id))?;
        let requested_tags = self
            .requested_tags
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(key) = requested_tags
            .iter()
            .find(|tag| tag.registry == id && !registry.tags.contains_key(&tag.key))
        {
            return Err(RegistryError::MissingTag(key.clone()));
        }
        requested_tags.retain(|tag| tag.registry != id);
        registry.pending_copies.clear();
        registry.frozen = true;
        Ok(())
    }
}
