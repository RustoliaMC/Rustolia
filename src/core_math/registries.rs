//! Registry ownership, registration, bootstrap, and lazy patching.
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, OnceLock, Weak};

pub mod codec;
pub mod keys;

pub use keys::{BuiltInRegistries, Registries};

type RegistryResult<T> = Result<T, String>;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Lifecycle {
    #[default]
    Stable,
    Deprecated(u32),
    Experimental,
}

impl Lifecycle {
    pub fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Experimental, _) | (_, Self::Experimental) => Self::Experimental,
            (Self::Stable, value) | (value, Self::Stable) => value,
            (Self::Deprecated(a), Self::Deprecated(b)) => Self::Deprecated(a.min(b)),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KnownPack {
    pub namespace: String,
    pub id: String,
    pub version: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RegistrationInfo {
    pub known_pack: Option<KnownPack>,
    pub lifecycle: Lifecycle,
}

impl RegistrationInfo {
    pub const BUILT_IN: Self = Self {
        known_pack: None,
        lifecycle: Lifecycle::Stable,
    };
}

#[derive(Clone, Debug, Default)]
pub struct OwnerToken(Arc<()>);

impl OwnerToken {
    pub fn same_owner(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

pub trait HolderOwner {
    fn owner(&self) -> &OwnerToken;
    fn can_serialize(&self, owner: &OwnerToken) -> bool {
        self.owner().same_owner(owner)
    }
}

type LazyValue<T> = dyn Fn() -> RegistryResult<Arc<T>> + Send + Sync;

struct Reference<T> {
    registry: String,
    key: String,
    owner: OwnerToken,
    value: OnceLock<Arc<T>>,
    lazy: Option<Box<LazyValue<T>>>,
    tags: Mutex<BTreeSet<String>>,
}

pub struct Holder<T>(HolderKind<T>);

enum HolderKind<T> {
    Direct(Arc<T>),
    Reference(Arc<Reference<T>>),
}

impl<T> Clone for Holder<T> {
    fn clone(&self) -> Self {
        match &self.0 {
            HolderKind::Direct(value) => Self(HolderKind::Direct(value.clone())),
            HolderKind::Reference(reference) => Self(HolderKind::Reference(reference.clone())),
        }
    }
}

impl<T> Holder<T> {
    pub fn direct(value: T) -> Self {
        Self(HolderKind::Direct(Arc::new(value)))
    }

    fn reference(
        registry: &str,
        key: &str,
        owner: &OwnerToken,
        lazy: Option<Box<LazyValue<T>>>,
    ) -> Self {
        Self(HolderKind::Reference(Arc::new(Reference {
            registry: registry.into(),
            key: key.into(),
            owner: owner.clone(),
            value: OnceLock::new(),
            lazy,
            tags: Mutex::default(),
        })))
    }

    fn as_reference(&self) -> Option<&Reference<T>> {
        match &self.0 {
            HolderKind::Reference(reference) => Some(reference),
            HolderKind::Direct(_) => None,
        }
    }

    pub fn key(&self) -> Option<&str> {
        self.as_reference().map(|reference| reference.key.as_str())
    }
    pub fn registry(&self) -> Option<&str> {
        self.as_reference()
            .map(|reference| reference.registry.as_str())
    }

    pub fn value(&self) -> RegistryResult<&Arc<T>> {
        match &self.0 {
            HolderKind::Direct(value) => Ok(value),
            HolderKind::Reference(reference) => {
                if let Some(value) = reference.value.get() {
                    return Ok(value);
                }
                let lazy = reference
                    .lazy
                    .as_ref()
                    .ok_or_else(|| format!("unbound holder {}", reference.key))?;
                // Decode outside the cell so looking up another lazy value is possible.
                // A concurrent decode can race to initialize the cell, but all readers get its winner.
                let value = lazy()?;
                Ok(reference.value.get_or_init(|| value))
            }
        }
    }

    pub fn is_bound(&self) -> bool {
        self.as_reference()
            .is_none_or(|reference| reference.value.get().is_some())
    }

    fn bind(&self, value: T) -> RegistryResult<()> {
        let reference = self.as_reference().ok_or("cannot bind a direct holder")?;
        reference
            .value
            .set(Arc::new(value))
            .map_err(|_| format!("duplicate registration {}", reference.key))
    }

    fn bind_tags(&self, tags: BTreeSet<String>) {
        if let Some(reference) = self.as_reference() {
            *reference.tags.lock().unwrap() = tags;
        }
    }

    pub fn tags(&self) -> impl Iterator<Item = String> {
        self.as_reference()
            .map(|reference| reference.tags.lock().unwrap().clone())
            .unwrap_or_default()
            .into_iter()
    }

    pub fn same_holder(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (HolderKind::Direct(a), HolderKind::Direct(b)) => Arc::ptr_eq(a, b),
            (HolderKind::Reference(a), HolderKind::Reference(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    pub fn can_serialize_in(&self, lookup: &(impl HolderOwner + ?Sized)) -> bool {
        self.as_reference()
            .is_none_or(|reference| lookup.can_serialize(&reference.owner))
    }
}

pub struct NamedHolderSet<T> {
    pub key: String,
    pub entries: Vec<Holder<T>>,
    owner: OwnerToken,
}

impl<T> Clone for NamedHolderSet<T> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            entries: self.entries.clone(),
            owner: self.owner.clone(),
        }
    }
}

impl<T> NamedHolderSet<T> {
    fn empty(key: &str, owner: &OwnerToken) -> Self {
        Self {
            key: key.into(),
            entries: Vec::new(),
            owner: owner.clone(),
        }
    }

    pub fn can_serialize_in(&self, lookup: &(impl HolderOwner + ?Sized)) -> bool {
        lookup.can_serialize(&self.owner)
    }
}

pub trait HolderGetter<T>: HolderOwner {
    fn get(&self, id: &str) -> Option<Holder<T>>;
    fn get_tag(&self, id: &str) -> Option<NamedHolderSet<T>>;
    fn get_or_throw(&self, id: &str) -> RegistryResult<Holder<T>> {
        self.get(id).ok_or_else(|| format!("missing element {id}"))
    }
    fn get_tag_or_throw(&self, id: &str) -> RegistryResult<NamedHolderSet<T>> {
        self.get_tag(id).ok_or_else(|| format!("missing tag {id}"))
    }
    fn random_element_of(
        &self,
        tag: &str,
        choose: &mut dyn FnMut(usize) -> usize,
    ) -> Option<Holder<T>> {
        let tag = self.get_tag(tag)?;
        (!tag.entries.is_empty()).then(|| tag.entries[choose(tag.entries.len())].clone())
    }
}

pub trait HolderLookup<T>: HolderGetter<T> + Send + Sync {
    fn key(&self) -> &str;
    fn lifecycle(&self) -> Lifecycle;
    fn list_elements(&self) -> RegistryResult<Vec<Holder<T>>>;
    fn list_tags(&self) -> RegistryResult<Vec<NamedHolderSet<T>>>;
    fn get_value_for_copying(&self, id: &str) -> RegistryResult<Option<Arc<T>>> {
        self.get(id)
            .map(|holder| holder.value().cloned())
            .transpose()
    }
    fn list_element_ids(&self) -> RegistryResult<Vec<String>> {
        Ok(self
            .list_elements()?
            .into_iter()
            .filter_map(|holder| holder.key().map(str::to_owned))
            .collect())
    }
    fn list_tag_ids(&self) -> RegistryResult<Vec<String>> {
        Ok(self.list_tags()?.into_iter().map(|tag| tag.key).collect())
    }
}

pub trait WritableRegistry<T>: HolderGetter<T> {
    fn register(
        &mut self,
        key: &str,
        value: T,
        info: RegistrationInfo,
    ) -> RegistryResult<Holder<T>>;
    fn bind_tags(&mut self, tags: BTreeMap<String, Vec<Holder<T>>>) -> RegistryResult<()>;
    fn is_empty(&self) -> bool;
    fn create_registration_lookup(&self) -> RegistryResult<Box<dyn HolderGetter<T> + '_>>;
}

pub trait TypedInstance<T: 'static> {
    fn type_holder(&self) -> &Holder<T>;
    fn tags(&self) -> impl Iterator<Item = String> {
        self.type_holder().tags()
    }
    fn is_tag(&self, tag: &str) -> bool {
        self.tags().any(|candidate| candidate == tag)
    }
    fn is_in(&self, set: &NamedHolderSet<T>) -> bool {
        set.entries.iter().any(|entry| self.is_holder(entry))
    }
    fn is_value(&self, value: &Arc<T>) -> bool {
        self.type_holder()
            .value()
            .is_ok_and(|entry| Arc::ptr_eq(entry, value))
    }
    fn is_holder(&self, holder: &Holder<T>) -> bool {
        self.type_holder().same_holder(holder)
    }
    fn is_key(&self, registry: &str, key: &str) -> bool {
        self.type_holder().registry() == Some(registry) && self.type_holder().key() == Some(key)
    }
}

/// A sparse ID map with reference identity in its reverse lookup.
pub struct IdMapper<T> {
    next_id: usize,
    ids: HashMap<usize, (Arc<T>, i32)>,
    entries: Vec<Option<Arc<T>>>,
}

impl<T> Default for IdMapper<T> {
    fn default() -> Self {
        Self::with_capacity(512)
    }
}

impl<T> IdMapper<T> {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            next_id: 0,
            ids: HashMap::with_capacity(capacity),
            entries: Vec::with_capacity(capacity),
        }
    }
    pub fn add_mapping(&mut self, value: Arc<T>, id: i32) {
        assert!(id >= 0, "negative registry ID");
        self.ids
            .insert(Arc::as_ptr(&value) as usize, (value.clone(), id));
        let index = id as usize;
        if index >= self.entries.len() {
            self.entries.resize_with(index + 1, || None);
        }
        self.entries[index] = Some(value);
        self.next_id = self.next_id.max(index + 1);
    }
    pub fn add(&mut self, value: Arc<T>) -> i32 {
        let id = i32::try_from(self.next_id).expect("registry ID overflow");
        self.add_mapping(value, id);
        id
    }
    pub fn get_id(&self, value: &Arc<T>) -> i32 {
        self.ids
            .get(&(Arc::as_ptr(value) as usize))
            .map_or(-1, |(_, id)| *id)
    }
    pub fn by_id(&self, id: i32) -> Option<&Arc<T>> {
        self.entries.get(id as usize)?.as_ref()
    }
    pub fn iter(&self) -> impl Iterator<Item = &Arc<T>> {
        self.entries.iter().flatten()
    }
    pub fn contains(&self, id: i32) -> bool {
        self.by_id(id).is_some()
    }
    pub fn len(&self) -> usize {
        self.ids.len()
    }
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
}

pub struct MappedRegistry<T> {
    key: String,
    owner: OwnerToken,
    lifecycle: Lifecycle,
    entries: BTreeMap<String, Holder<T>>,
    registration: BTreeMap<String, RegistrationInfo>,
    ids: IdMapper<T>,
    keys_by_id: Vec<String>,
    pending_elements: Mutex<BTreeMap<String, Holder<T>>>,
    pending_tags: Mutex<BTreeSet<String>>,
    tags: BTreeMap<String, NamedHolderSet<T>>,
    frozen: bool,
}

impl<T> MappedRegistry<T> {
    pub fn new(key: impl Into<String>, lifecycle: Lifecycle) -> Self {
        Self {
            key: key.into(),
            owner: OwnerToken::default(),
            lifecycle,
            entries: BTreeMap::new(),
            registration: BTreeMap::new(),
            ids: IdMapper::with_capacity(0),
            keys_by_id: Vec::new(),
            pending_elements: Mutex::default(),
            pending_tags: Mutex::default(),
            tags: BTreeMap::new(),
            frozen: false,
        }
    }
    pub fn freeze(&mut self) -> RegistryResult<()> {
        let pending = self.pending_elements.get_mut().unwrap();
        if !pending.is_empty() {
            return Err(format!(
                "unbound elements in {}: {:?}",
                self.key,
                pending.keys()
            ));
        }
        let pending = self.pending_tags.get_mut().unwrap();
        if !pending.is_empty() {
            return Err(format!("unbound tags in {}: {pending:?}", self.key));
        }
        self.frozen = true;
        Ok(())
    }

    pub fn bind_all_tags_to_empty(&mut self) -> RegistryResult<()> {
        let tags = self
            .tags
            .keys()
            .chain(self.pending_tags.get_mut().unwrap().iter())
            .map(|key| (key.clone(), Vec::new()))
            .collect();
        self.bind_tags(tags)
    }
    pub fn is_frozen(&self) -> bool {
        self.frozen
    }
    pub fn registration_info(&self, key: &str) -> Option<&RegistrationInfo> {
        self.registration.get(key)
    }
    pub fn value(&self, key: &str) -> Option<&Arc<T>> {
        self.entries.get(key)?.value().ok()
    }
    pub fn get_id(&self, value: &Arc<T>) -> i32 {
        self.ids.get_id(value)
    }
    pub fn get_key(&self, value: &Arc<T>) -> Option<&str> {
        self.keys_by_id
            .get(self.get_id(value) as usize)
            .map(String::as_str)
    }
    pub fn by_id(&self, id: i32) -> Option<&Arc<T>> {
        self.ids.by_id(id)
    }
    pub fn holder_by_id(&self, id: i32) -> Option<Holder<T>> {
        self.get(self.keys_by_id.get(id as usize)?)
    }
    pub fn id_of_holder(&self, holder: &Holder<T>) -> Option<i32> {
        let entry = self.get(holder.key()?)?;
        if !entry.same_holder(holder) {
            return None;
        }
        Some(self.get_id(entry.value().ok()?))
    }
    pub fn any(&self) -> Option<Holder<T>> {
        self.holder_by_id(0)
    }
    pub fn random(&self, choose: impl FnOnce(usize) -> usize) -> Option<Holder<T>> {
        if self.keys_by_id.is_empty() {
            return None;
        }
        self.holder_by_id(choose(self.keys_by_id.len()) as i32)
    }
}

impl<T> HolderOwner for MappedRegistry<T> {
    fn owner(&self) -> &OwnerToken {
        &self.owner
    }
}
impl<T> HolderGetter<T> for MappedRegistry<T> {
    fn get(&self, id: &str) -> Option<Holder<T>> {
        self.entries.get(id).cloned()
    }
    fn get_tag(&self, id: &str) -> Option<NamedHolderSet<T>> {
        self.tags.get(id).cloned()
    }
}
impl<T: Send + Sync> HolderLookup<T> for MappedRegistry<T> {
    fn key(&self) -> &str {
        &self.key
    }
    fn lifecycle(&self) -> Lifecycle {
        self.lifecycle
    }
    fn list_elements(&self) -> RegistryResult<Vec<Holder<T>>> {
        Ok(self
            .keys_by_id
            .iter()
            .map(|key| self.entries[key].clone())
            .collect())
    }
    fn list_tags(&self) -> RegistryResult<Vec<NamedHolderSet<T>>> {
        Ok(self.tags.values().cloned().collect())
    }
}
impl<T> WritableRegistry<T> for MappedRegistry<T> {
    fn register(
        &mut self,
        key: &str,
        value: T,
        info: RegistrationInfo,
    ) -> RegistryResult<Holder<T>> {
        if self.frozen {
            return Err(format!("registry {} is frozen", self.key));
        }
        if self.entries.contains_key(key) {
            return Err(format!("duplicate registration {key}"));
        }
        let holder = self
            .pending_elements
            .get_mut()
            .unwrap()
            .remove(key)
            .unwrap_or_else(|| Holder::reference(&self.key, key, &self.owner, None));
        holder.bind(value)?;
        self.ids.add(holder.value()?.clone());
        self.keys_by_id.push(key.into());
        self.entries.insert(key.into(), holder.clone());
        self.lifecycle = self.lifecycle.merge(info.lifecycle);
        self.registration.insert(key.into(), info);
        Ok(holder)
    }
    fn bind_tags(&mut self, tags: BTreeMap<String, Vec<Holder<T>>>) -> RegistryResult<()> {
        if self.frozen {
            return Err(format!("registry {} is frozen", self.key));
        }
        let mut by_element: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
        let retained_tags = self
            .tags
            .iter()
            .filter(|(key, _)| !tags.contains_key(*key))
            .map(|(key, tag)| (key, &tag.entries));
        for (key, entries) in retained_tags.chain(&tags) {
            for holder in entries {
                let id = holder
                    .key()
                    .filter(|id| {
                        self.entries
                            .get(*id)
                            .is_some_and(|entry| entry.same_holder(holder))
                    })
                    .ok_or_else(|| format!("foreign holder in tag {key}"))?;
                by_element.entry(id).or_default().insert(key.clone());
            }
        }
        for (id, holder) in &self.entries {
            holder.bind_tags(by_element.remove(id.as_str()).unwrap_or_default());
        }
        self.pending_tags
            .get_mut()
            .unwrap()
            .retain(|key| !tags.contains_key(key));
        self.tags.extend(tags.into_iter().map(|(key, entries)| {
            (
                key.clone(),
                NamedHolderSet {
                    key,
                    entries,
                    owner: self.owner.clone(),
                },
            )
        }));
        Ok(())
    }
    fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    fn create_registration_lookup(&self) -> RegistryResult<Box<dyn HolderGetter<T> + '_>> {
        if self.frozen {
            return Err(format!("registry {} is frozen", self.key));
        }
        Ok(Box::new(RegistrationLookup(self)))
    }
}

struct RegistrationLookup<'a, T>(&'a MappedRegistry<T>);

impl<T> HolderOwner for RegistrationLookup<'_, T> {
    fn owner(&self) -> &OwnerToken {
        self.0.owner()
    }
}

impl<T> HolderGetter<T> for RegistrationLookup<'_, T> {
    fn get(&self, id: &str) -> Option<Holder<T>> {
        self.0.get(id).or_else(|| {
            let mut pending = self.0.pending_elements.lock().unwrap();
            Some(
                pending
                    .entry(id.into())
                    .or_insert_with(|| Holder::reference(&self.0.key, id, self.owner(), None))
                    .clone(),
            )
        })
    }

    fn get_tag(&self, id: &str) -> Option<NamedHolderSet<T>> {
        self.0.get_tag(id).or_else(|| {
            self.0.pending_tags.lock().unwrap().insert(id.into());
            Some(NamedHolderSet::empty(id, self.owner()))
        })
    }
}

pub struct DefaultedMappedRegistry<T> {
    default_key: String,
    registry: MappedRegistry<T>,
}

impl<T> DefaultedMappedRegistry<T> {
    pub fn new(default_key: &str, key: impl Into<String>, lifecycle: Lifecycle) -> Self {
        let default_key =
            super::core::normalize_identifier(default_key).expect("valid default key");
        Self {
            default_key,
            registry: MappedRegistry::new(key, lifecycle),
        }
    }
    pub fn default_key(&self) -> &str {
        &self.default_key
    }
    pub fn get_optional(&self, key: Option<&str>) -> Option<&Arc<T>> {
        self.registry.value(key?)
    }
    pub fn value(&self, key: Option<&str>) -> Option<&Arc<T>> {
        self.get_optional(key)
            .or_else(|| self.registry.value(&self.default_key))
    }
    pub fn by_id(&self, id: i32) -> Option<&Arc<T>> {
        self.registry
            .by_id(id)
            .or_else(|| self.registry.value(&self.default_key))
    }
    pub fn get_id(&self, value: Option<&Arc<T>>) -> i32 {
        value
            .map(|value| self.registry.get_id(value))
            .filter(|id| *id >= 0)
            .or_else(|| {
                self.registry
                    .value(&self.default_key)
                    .map(|value| self.registry.get_id(value))
            })
            .unwrap_or(-1)
    }
    pub fn get_key(&self, value: &Arc<T>) -> &str {
        self.registry.get_key(value).unwrap_or(&self.default_key)
    }
    pub fn any(&self) -> Option<Holder<T>> {
        self.get(&self.default_key)
    }
    pub fn random(&self, choose: impl FnOnce(usize) -> usize) -> Option<Holder<T>> {
        self.registry.random(choose).or_else(|| self.any())
    }
    pub fn freeze(&mut self) -> RegistryResult<()> {
        if self.any().is_none() {
            return Err(format!("missing default {}", self.default_key));
        }
        self.registry.freeze()
    }
}

impl<T> HolderOwner for DefaultedMappedRegistry<T> {
    fn owner(&self) -> &OwnerToken {
        self.registry.owner()
    }
}
impl<T> HolderGetter<T> for DefaultedMappedRegistry<T> {
    fn get(&self, id: &str) -> Option<Holder<T>> {
        self.registry.get(id)
    }
    fn get_tag(&self, id: &str) -> Option<NamedHolderSet<T>> {
        self.registry.get_tag(id)
    }
}
impl<T: Send + Sync> HolderLookup<T> for DefaultedMappedRegistry<T> {
    fn key(&self) -> &str {
        self.registry.key()
    }
    fn lifecycle(&self) -> Lifecycle {
        self.registry.lifecycle()
    }
    fn list_elements(&self) -> RegistryResult<Vec<Holder<T>>> {
        self.registry.list_elements()
    }
    fn list_tags(&self) -> RegistryResult<Vec<NamedHolderSet<T>>> {
        self.registry.list_tags()
    }
}
impl<T> WritableRegistry<T> for DefaultedMappedRegistry<T> {
    fn register(
        &mut self,
        key: &str,
        value: T,
        info: RegistrationInfo,
    ) -> RegistryResult<Holder<T>> {
        self.registry.register(key, value, info)
    }
    fn bind_tags(&mut self, tags: BTreeMap<String, Vec<Holder<T>>>) -> RegistryResult<()> {
        self.registry.bind_tags(tags)
    }
    fn is_empty(&self) -> bool {
        self.registry.is_empty()
    }
    fn create_registration_lookup(&self) -> RegistryResult<Box<dyn HolderGetter<T> + '_>> {
        self.registry.create_registration_lookup()
    }
}

type Lookups<T> = BTreeMap<String, Arc<dyn HolderLookup<T>>>;

pub struct LookupProvider<T>(Arc<Lookups<T>>);
impl<T> Default for LookupProvider<T> {
    fn default() -> Self {
        Self(Arc::new(BTreeMap::new()))
    }
}
impl<T> Clone for LookupProvider<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: 'static> LookupProvider<T> {
    pub fn create(
        lookups: impl IntoIterator<Item = Arc<dyn HolderLookup<T>>>,
    ) -> RegistryResult<Self> {
        let mut result = BTreeMap::new();
        for lookup in lookups {
            let key = lookup.key().to_owned();
            if result.insert(key.clone(), lookup).is_some() {
                return Err(format!("duplicate registry {key}"));
            }
        }
        Ok(Self(Arc::new(result)))
    }
    pub fn lookup(&self, key: &str) -> Option<&dyn HolderLookup<T>> {
        self.0.get(key).map(Arc::as_ref)
    }
    pub fn lookup_or_throw(&self, key: &str) -> RegistryResult<&dyn HolderLookup<T>> {
        self.lookup(key)
            .ok_or_else(|| format!("missing registry {key}"))
    }
    pub fn get(&self, registry: &str, element: &str) -> Option<Holder<T>> {
        self.lookup(registry)?.get(element)
    }
    pub fn get_or_throw(&self, registry: &str, element: &str) -> RegistryResult<Holder<T>> {
        self.lookup_or_throw(registry)?.get_or_throw(element)
    }
    pub fn list_registry_keys(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }
    pub fn list_registries(&self) -> impl Iterator<Item = &dyn HolderLookup<T>> {
        self.0.values().map(Arc::as_ref)
    }
    pub fn all_registries_lifecycle(&self) -> Lifecycle {
        self.list_registries()
            .fold(Lifecycle::Stable, |lifecycle, registry| {
                lifecycle.merge(registry.lifecycle())
            })
    }
    pub fn without_tags(&self) -> Self {
        Self(Arc::new(
            self.0
                .iter()
                .map(|(key, lookup)| {
                    (
                        key.clone(),
                        Arc::new(EmptyTagLookupWrapper(lookup.clone())) as Arc<dyn HolderLookup<T>>,
                    )
                })
                .collect(),
        ))
    }
    pub fn filter_features(
        &self,
        key: &str,
        is_enabled: impl Fn(&T) -> bool + Send + Sync + 'static,
    ) -> RegistryResult<Self> {
        const FILTERED: [&str; 7] = [
            Registries::ITEM,
            Registries::BLOCK,
            Registries::ENTITY_TYPE,
            Registries::GAME_RULE,
            Registries::MENU,
            Registries::POTION,
            Registries::MOB_EFFECT,
        ];
        if FILTERED.contains(&key) {
            self.filter_elements(key, is_enabled)
        } else {
            Ok(self.clone())
        }
    }

    pub fn filter_elements(
        &self,
        key: &str,
        filter: impl Fn(&T) -> bool + Send + Sync + 'static,
    ) -> RegistryResult<Self> {
        let mut lookups = (*self.0).clone();
        let parent = lookups
            .get(key)
            .ok_or_else(|| format!("missing registry {key}"))?
            .clone();
        lookups.insert(
            key.into(),
            Arc::new(FilteredLookup {
                parent,
                filter: Box::new(filter),
            }),
        );
        Ok(Self(Arc::new(lookups)))
    }
}

struct FilteredLookup<T> {
    parent: Arc<dyn HolderLookup<T>>,
    filter: Box<dyn Fn(&T) -> bool + Send + Sync>,
}
impl<T> HolderOwner for FilteredLookup<T> {
    fn owner(&self) -> &OwnerToken {
        self.parent.owner()
    }
    fn can_serialize(&self, owner: &OwnerToken) -> bool {
        self.parent.can_serialize(owner)
    }
}
impl<T> HolderGetter<T> for FilteredLookup<T> {
    fn get(&self, id: &str) -> Option<Holder<T>> {
        self.parent
            .get(id)
            .filter(|holder| holder.value().is_ok_and(|value| (self.filter)(value)))
    }
    fn get_tag(&self, id: &str) -> Option<NamedHolderSet<T>> {
        self.parent.get_tag(id)
    }
}
impl<T> HolderLookup<T> for FilteredLookup<T> {
    fn key(&self) -> &str {
        self.parent.key()
    }
    fn lifecycle(&self) -> Lifecycle {
        self.parent.lifecycle()
    }
    fn list_elements(&self) -> RegistryResult<Vec<Holder<T>>> {
        Ok(self
            .parent
            .list_elements()?
            .into_iter()
            .filter(|holder| holder.value().is_ok_and(|value| (self.filter)(value)))
            .collect())
    }
    fn list_tags(&self) -> RegistryResult<Vec<NamedHolderSet<T>>> {
        self.parent.list_tags()
    }
    fn get_value_for_copying(&self, id: &str) -> RegistryResult<Option<Arc<T>>> {
        Ok(self
            .parent
            .get_value_for_copying(id)?
            .filter(|value| (self.filter)(value)))
    }
}

pub struct EmptyTagLookupWrapper<T>(pub Arc<dyn HolderLookup<T>>);
impl<T> HolderOwner for EmptyTagLookupWrapper<T> {
    fn owner(&self) -> &OwnerToken {
        self.0.owner()
    }
    fn can_serialize(&self, owner: &OwnerToken) -> bool {
        self.0.can_serialize(owner)
    }
}
impl<T> HolderGetter<T> for EmptyTagLookupWrapper<T> {
    fn get(&self, id: &str) -> Option<Holder<T>> {
        self.0.get(id)
    }
    fn get_tag(&self, id: &str) -> Option<NamedHolderSet<T>> {
        Some(NamedHolderSet::empty(id, self.owner()))
    }
}
impl<T> HolderLookup<T> for EmptyTagLookupWrapper<T> {
    fn key(&self) -> &str {
        self.0.key()
    }
    fn lifecycle(&self) -> Lifecycle {
        self.0.lifecycle()
    }
    fn list_elements(&self) -> RegistryResult<Vec<Holder<T>>> {
        self.0.list_elements()
    }
    fn list_tags(&self) -> RegistryResult<Vec<NamedHolderSet<T>>> {
        Err("tags are not available in datagen".into())
    }
    fn get_value_for_copying(&self, id: &str) -> RegistryResult<Option<Arc<T>>> {
        self.0.get_value_for_copying(id)
    }
}

pub struct ConcurrentHolderGetter<T> {
    gate: Arc<Mutex<()>>,
    original: Arc<dyn HolderLookup<T>>,
    elements: Mutex<BTreeMap<String, Option<Holder<T>>>>,
    tags: Mutex<BTreeMap<String, Option<NamedHolderSet<T>>>>,
}

impl<T> ConcurrentHolderGetter<T> {
    pub fn new(gate: Arc<Mutex<()>>, original: Arc<dyn HolderLookup<T>>) -> Self {
        Self {
            gate,
            original,
            elements: Mutex::default(),
            tags: Mutex::default(),
        }
    }
    fn cached<V: Clone>(
        &self,
        entries: &Mutex<BTreeMap<String, Option<V>>>,
        key: &str,
        load: impl FnOnce() -> Option<V>,
    ) -> Option<V> {
        if let Some(value) = entries.lock().unwrap().get(key) {
            return value.clone();
        }
        let _guard = self.gate.lock().unwrap();
        if let Some(value) = entries.lock().unwrap().get(key) {
            return value.clone();
        }
        let value = load();
        entries.lock().unwrap().insert(key.into(), value.clone());
        value
    }
}
impl<T> HolderOwner for ConcurrentHolderGetter<T> {
    fn owner(&self) -> &OwnerToken {
        self.original.owner()
    }
    fn can_serialize(&self, owner: &OwnerToken) -> bool {
        self.original.can_serialize(owner)
    }
}
impl<T> HolderGetter<T> for ConcurrentHolderGetter<T> {
    fn get(&self, id: &str) -> Option<Holder<T>> {
        self.cached(&self.elements, id, || self.original.get(id))
    }
    fn get_tag(&self, id: &str) -> Option<NamedHolderSet<T>> {
        self.cached(&self.tags, id, || self.original.get_tag(id))
    }
}

pub struct BootstrapRegistry<T> {
    key: String,
    lifecycle: Lifecycle,
    owner: OwnerToken,
    storage: Mutex<BootstrapStorage<T>>,
}

struct BootstrapStorage<T> {
    frozen: bool,
    entries: BTreeMap<String, Holder<T>>,
    tags: BTreeMap<String, NamedHolderSet<T>>,
}

impl<T> BootstrapRegistry<T> {
    pub fn new(key: impl Into<String>, lifecycle: Lifecycle) -> Self {
        Self {
            key: key.into(),
            lifecycle,
            owner: OwnerToken::default(),
            storage: Mutex::new(BootstrapStorage {
                frozen: false,
                entries: BTreeMap::new(),
                tags: BTreeMap::new(),
            }),
        }
    }

    pub fn freeze(&self) {
        self.storage.lock().unwrap().frozen = true;
    }

    pub fn remove_if(&self, mut predicate: impl FnMut(&Holder<T>) -> bool) -> RegistryResult<()> {
        let mut storage = self.storage.lock().unwrap();
        if storage.frozen {
            return Err("registry is already frozen".into());
        }
        storage.entries.retain(|_, holder| !predicate(holder));
        Ok(())
    }

    fn register_value(&self, key: &str, value: T) -> RegistryResult<Holder<T>> {
        let mut storage = self.storage.lock().unwrap();
        if storage.frozen {
            return Err(format!("registry {} is frozen", self.key));
        }
        let holder = storage
            .entries
            .entry(key.into())
            .or_insert_with(|| Holder::reference(&self.key, key, &self.owner, None));
        holder.bind(value)?;
        Ok(holder.clone())
    }
}

impl<T> HolderOwner for BootstrapRegistry<T> {
    fn owner(&self) -> &OwnerToken {
        &self.owner
    }
}
impl<T> HolderGetter<T> for BootstrapRegistry<T> {
    fn get(&self, id: &str) -> Option<Holder<T>> {
        let mut storage = self.storage.lock().unwrap();
        if storage.frozen {
            return storage.entries.get(id).cloned();
        }
        Some(
            storage
                .entries
                .entry(id.into())
                .or_insert_with(|| Holder::reference(&self.key, id, &self.owner, None))
                .clone(),
        )
    }
    fn get_tag(&self, id: &str) -> Option<NamedHolderSet<T>> {
        let mut storage = self.storage.lock().unwrap();
        if storage.frozen {
            return storage.tags.get(id).cloned();
        }
        Some(
            storage
                .tags
                .entry(id.into())
                .or_insert_with(|| NamedHolderSet::empty(id, &self.owner))
                .clone(),
        )
    }
}
impl<T: Send + Sync> HolderLookup<T> for BootstrapRegistry<T> {
    fn key(&self) -> &str {
        &self.key
    }
    fn lifecycle(&self) -> Lifecycle {
        self.lifecycle
    }
    fn list_elements(&self) -> RegistryResult<Vec<Holder<T>>> {
        let storage = self.storage.lock().unwrap();
        if !storage.frozen {
            return Err("list is not available during bootstrap".into());
        }
        Ok(storage.entries.values().cloned().collect())
    }
    fn list_tags(&self) -> RegistryResult<Vec<NamedHolderSet<T>>> {
        let storage = self.storage.lock().unwrap();
        if !storage.frozen {
            return Err("list is not available during bootstrap".into());
        }
        Ok(storage.tags.values().cloned().collect())
    }
}

pub struct BootstrapContext<'a, T> {
    current: &'a BootstrapRegistry<T>,
    context: &'a LookupProvider<T>,
    all: &'a LookupProvider<T>,
    pending: &'a Mutex<PendingRegistrations<T>>,
}

struct PendingRegistrations<T> {
    values: BTreeMap<(String, String), T>,
    duplicate_errors: Vec<String>,
}

impl<T: 'static> BootstrapContext<'_, T> {
    pub fn register(&self, key: &str, value: T) -> RegistryResult<Holder<T>> {
        let mut pending = self.pending.lock().unwrap();
        if pending
            .values
            .insert((self.current.key.clone(), key.into()), value)
            .is_some()
        {
            pending.duplicate_errors.push(format!(
                "duplicate registration {key} in {}",
                self.current.key
            ));
        }
        self.current.get_or_throw(key)
    }
    pub fn lookup(&self, key: &str) -> RegistryResult<&dyn HolderLookup<T>> {
        self.all.lookup_or_throw(key)
    }
    pub fn list_context_elements(&self, key: &str) -> RegistryResult<Vec<Holder<T>>> {
        self.context.lookup_or_throw(key)?.list_elements()
    }
}

pub trait SingleRegistryBootstrap<T> {
    fn run(&self, registry: BootstrapContext<'_, T>) -> RegistryResult<()>;
}
impl<T, F> SingleRegistryBootstrap<T> for F
where
    F: Fn(BootstrapContext<'_, T>) -> RegistryResult<()>,
{
    fn run(&self, registry: BootstrapContext<'_, T>) -> RegistryResult<()> {
        self(registry)
    }
}

pub trait MultiRegistryBootstrap<T> {
    fn requested_registries(&self) -> Vec<String>;
    fn run(&self, registries: &BootstrapGetter<'_, T>) -> RegistryResult<()>;
}

pub struct BootstrapGetter<'a, T> {
    context: &'a LookupProvider<T>,
    all: &'a LookupProvider<T>,
    registries: &'a BTreeMap<String, Arc<BootstrapRegistry<T>>>,
    pending: Mutex<PendingRegistrations<T>>,
}

impl<T> BootstrapGetter<'_, T> {
    pub fn get(&self, key: &str) -> RegistryResult<BootstrapContext<'_, T>> {
        let current = self
            .registries
            .get(key)
            .ok_or_else(|| format!("no registry named {key}"))?;
        Ok(BootstrapContext {
            current,
            context: self.context,
            all: self.all,
            pending: &self.pending,
        })
    }
}

enum Bootstrap<T> {
    Single(String, Box<dyn SingleRegistryBootstrap<T>>),
    Multi(Box<dyn MultiRegistryBootstrap<T>>),
}

pub struct RegistrySetBuilder<T> {
    entries: Vec<Bootstrap<T>>,
}

impl<T> Default for RegistrySetBuilder<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}
impl<T: Send + Sync + 'static> RegistrySetBuilder<T> {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn add(
        &mut self,
        key: impl Into<String>,
        bootstrap: impl Fn(BootstrapContext<'_, T>) -> RegistryResult<()> + 'static,
    ) -> &mut Self {
        self.entries
            .push(Bootstrap::Single(key.into(), Box::new(bootstrap)));
        self
    }
    pub fn add_multi(&mut self, bootstrap: impl MultiRegistryBootstrap<T> + 'static) -> &mut Self {
        self.entries.push(Bootstrap::Multi(Box::new(bootstrap)));
        self
    }

    pub fn build(&self, context: &LookupProvider<T>) -> RegistryResult<LookupProvider<T>> {
        self.build_entries(context, None)
            .map(|(provider, _)| provider)
    }

    pub fn build_patch(
        &self,
        context: &LookupProvider<T>,
        base: &LookupProvider<T>,
        factory: &ClonerFactory<T>,
    ) -> RegistryResult<PatchedRegistries<T>> {
        let (patches, keys) = self.build_entries(context, Some(base))?;
        let full = PatchedRegistry::apply_patches(context, base, &patches, factory, &keys)?;
        Ok(PatchedRegistries { full, patches })
    }

    fn build_entries(
        &self,
        context: &LookupProvider<T>,
        base: Option<&LookupProvider<T>>,
    ) -> RegistryResult<(LookupProvider<T>, BTreeSet<String>)> {
        let mut keys = BTreeSet::new();
        for entry in &self.entries {
            match entry {
                Bootstrap::Single(key, _) => {
                    keys.insert(key.clone());
                }
                Bootstrap::Multi(bootstrap) => keys.extend(bootstrap.requested_registries()),
            }
        }
        if let Some(base) = base {
            keys.extend(
                base.list_registry_keys()
                    .filter(|key| context.lookup(key).is_none())
                    .map(str::to_owned),
            );
        }
        let registries: BTreeMap<_, _> = keys
            .iter()
            .map(|key| {
                (
                    key.clone(),
                    Arc::new(BootstrapRegistry::new(key, Lifecycle::Stable)),
                )
            })
            .collect();
        let mut all = (*context.without_tags().0).clone();
        for (key, registry) in &registries {
            if all.insert(key.clone(), registry.clone()).is_some() {
                return Err(format!("duplicate registry {key}"));
            }
        }
        let all = LookupProvider(Arc::new(all));
        let bootstrap = BootstrapGetter {
            context,
            all: &all,
            registries: &registries,
            pending: Mutex::new(PendingRegistrations {
                values: BTreeMap::new(),
                duplicate_errors: Vec::new(),
            }),
        };
        let mut errors = Vec::new();
        for entry in &self.entries {
            let result = match entry {
                Bootstrap::Single(key, run) => run.run(bootstrap.get(key)?),
                Bootstrap::Multi(run) => run.run(&bootstrap),
            };
            if let Err(error) = result {
                errors.push(error);
            }
        }
        let pending = bootstrap.pending.into_inner().unwrap();
        errors.extend(pending.duplicate_errors);
        for ((registry, key), value) in pending.values {
            registries[&registry].register_value(&key, value)?;
        }
        for (key, registry) in &registries {
            if let Some(base) = base {
                let base = base.lookup_or_throw(key)?;
                registry.remove_if(|holder| {
                    if holder.is_bound() {
                        return false;
                    }
                    let key = holder.key().expect("bootstrap reference");
                    if base.get(key).is_none() {
                        errors.push(format!("value {key} referenced by patch is absent in base"));
                    }
                    true
                })?;
            }
            registry.freeze();
            for holder in registry.list_elements()? {
                if !holder.is_bound() {
                    errors.push(format!("no value registered for {}", holder.key().unwrap()));
                }
            }
        }
        if !errors.is_empty() {
            return Err(format!(
                "errors during registry creation: {}",
                errors.join(", ")
            ));
        }
        Ok((all.without_tags(), keys))
    }
}

/// Keep the full provider while resolving its lazy holders. The holders use a
/// weak back-reference so the registry set can be released after generation.
pub struct PatchedRegistries<T> {
    pub full: LookupProvider<T>,
    pub patches: LookupProvider<T>,
}

type Encode<T> = dyn Fn(&T, &LookupProvider<T>) -> RegistryResult<serde_json::Value> + Send + Sync;
type Decode<T> = dyn Fn(serde_json::Value, &LookupProvider<T>) -> RegistryResult<T> + Send + Sync;

pub struct Cloner<T> {
    encode: Box<Encode<T>>,
    decode: Box<Decode<T>>,
}
impl<T> Cloner<T> {
    pub fn new(
        encode: impl Fn(&T, &LookupProvider<T>) -> RegistryResult<serde_json::Value>
        + Send
        + Sync
        + 'static,
        decode: impl Fn(serde_json::Value, &LookupProvider<T>) -> RegistryResult<T>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            encode: Box::new(encode),
            decode: Box::new(decode),
        }
    }
    pub fn clone_value(
        &self,
        value: &T,
        source: &LookupProvider<T>,
        target: &LookupProvider<T>,
    ) -> RegistryResult<T> {
        let encoded =
            (self.encode)(value, source).map_err(|error| format!("failed to encode: {error}"))?;
        (self.decode)(encoded, target).map_err(|error| format!("failed to decode: {error}"))
    }
}

pub struct ClonerFactory<T>(BTreeMap<String, Arc<Cloner<T>>>);
impl<T> Default for ClonerFactory<T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}
impl<T> ClonerFactory<T> {
    pub fn add_codec(&mut self, key: impl Into<String>, cloner: Cloner<T>) -> &mut Self {
        self.0.insert(key.into(), Arc::new(cloner));
        self
    }
    pub fn cloner(&self, key: &str) -> Option<&Cloner<T>> {
        self.0.get(key).map(Arc::as_ref)
    }
}

pub struct PatchedRegistry<T> {
    key: String,
    lifecycle: Lifecycle,
    owner: OwnerToken,
    entries: BTreeMap<String, Holder<T>>,
}

impl<T: Send + Sync + 'static> PatchedRegistry<T> {
    pub fn apply_patches(
        context: &LookupProvider<T>,
        base: &LookupProvider<T>,
        patch: &LookupProvider<T>,
        cloners: &ClonerFactory<T>,
        keys: &BTreeSet<String>,
    ) -> RegistryResult<LookupProvider<T>> {
        let mut lookups = (*context.without_tags().0).clone();
        let destination: Arc<OnceLock<Weak<Lookups<T>>>> = Arc::new(OnceLock::new());
        for key in keys {
            let cloner = cloners
                .0
                .get(key)
                .ok_or_else(|| format!("no cloner for {key}"))?;
            let base_registry = base.lookup_or_throw(key)?;
            let patch_registry = patch.lookup_or_throw(key)?;
            let lifecycle = base_registry.lifecycle().merge(patch_registry.lifecycle());
            let owner = OwnerToken::default();
            let mut entries = BTreeMap::new();
            for (provider, registry) in [(patch, patch_registry), (base, base_registry)] {
                for holder in registry.list_elements()? {
                    let id = holder
                        .key()
                        .ok_or("registry element lacks a key")?
                        .to_owned();
                    entries.entry(id.clone()).or_insert_with(|| {
                        let source = provider.clone();
                        let target = destination.clone();
                        let cloner = cloner.clone();
                        Holder::reference(
                            key,
                            &id,
                            &owner,
                            Some(Box::new(move || {
                                let target = target
                                    .get()
                                    .and_then(Weak::upgrade)
                                    .ok_or("patched lookup provider was dropped")?;
                                cloner
                                    .clone_value(
                                        holder.value()?.as_ref(),
                                        &source,
                                        &LookupProvider(target),
                                    )
                                    .map(Arc::new)
                            })),
                        )
                    });
                }
            }
            let registry = Self {
                key: key.clone(),
                lifecycle,
                owner,
                entries,
            };
            if lookups.insert(key.clone(), Arc::new(registry)).is_some() {
                return Err(format!("duplicate registry {key}"));
            }
        }
        let lookups = Arc::new(lookups);
        let _ = destination.set(Arc::downgrade(&lookups));
        Ok(LookupProvider(lookups))
    }
}

impl<T> HolderOwner for PatchedRegistry<T> {
    fn owner(&self) -> &OwnerToken {
        &self.owner
    }
}
impl<T> HolderGetter<T> for PatchedRegistry<T> {
    fn get(&self, id: &str) -> Option<Holder<T>> {
        self.entries.get(id).cloned()
    }
    fn get_tag(&self, id: &str) -> Option<NamedHolderSet<T>> {
        Some(NamedHolderSet::empty(id, &self.owner))
    }
}
impl<T: Send + Sync> HolderLookup<T> for PatchedRegistry<T> {
    fn key(&self) -> &str {
        &self.key
    }
    fn lifecycle(&self) -> Lifecycle {
        self.lifecycle
    }
    fn list_elements(&self) -> RegistryResult<Vec<Holder<T>>> {
        Ok(self.entries.values().cloned().collect())
    }
    fn list_tags(&self) -> RegistryResult<Vec<NamedHolderSet<T>>> {
        Err("tags cloning is not supported".into())
    }
}
