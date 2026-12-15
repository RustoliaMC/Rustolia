//! Bootstrap entry-add and pre-freeze compose events.

use super::{
    Registry, RegistryBuilder, RegistryBuilderFactory, RegistryKey, Result, Tag, TagKey, TagStore,
    TypedKey, check_registry, data, registries,
};
use std::marker::PhantomData;

pub trait RegistryEvent<T> {
    fn registry_key(&self) -> &RegistryKey<T>;
}

pub struct RegistryEntryAddEvent<'a, T, B> {
    key: &'a TypedKey<T>,
    builder: &'a mut B,
    tags: &'a mut TagStore,
}

impl<T, B> RegistryEvent<T> for RegistryEntryAddEvent<'_, T, B> {
    fn registry_key(&self) -> &RegistryKey<T> {
        self.key.registry_key()
    }
}

impl<T, B> RegistryEntryAddEvent<'_, T, B> {
    pub fn key(&self) -> &TypedKey<T> {
        self.key
    }

    pub fn builder(&mut self) -> &mut B {
        self.builder
    }

    pub fn get_or_create_tag<V>(&mut self, key: TagKey<V>) -> Result<Tag<V>> {
        self.tags.get_or_create(key)
    }
}

pub struct RegistryComposeEvent<'a, T, B> {
    writable: WritableRegistry<'a, T, B>,
}

impl<T, B> RegistryEvent<T> for RegistryComposeEvent<'_, T, B> {
    fn registry_key(&self) -> &RegistryKey<T> {
        self.writable.registry.registry_key()
    }
}

impl<'a, T, B> RegistryComposeEvent<'a, T, B> {
    pub fn registry(&mut self) -> &mut WritableRegistry<'a, T, B> {
        &mut self.writable
    }

    pub fn get_or_create_tag<V>(&mut self, key: TagKey<V>) -> Result<Tag<V>> {
        self.writable.tags.get_or_create(key)
    }
}

/// Compatibility name for Paper's pre-freeze compose event.
pub type RegistryFreezeEvent<'a, T, B> = RegistryComposeEvent<'a, T, B>;

pub struct WritableRegistry<'a, T, B> {
    registry: &'a mut Registry<T>,
    entry_add: &'a RegistryEntryAddEventType<T, B>,
    tags: &'a mut TagStore,
}

impl<T, B: RegistryBuilder<T>> WritableRegistry<'_, T, B> {
    pub fn register(
        &mut self,
        key: TypedKey<T>,
        configure: impl FnOnce(&mut B) -> Result<()>,
    ) -> Result<()> {
        self.register_with(key, |factory| configure(factory.empty()?))
    }

    pub fn register_with(
        &mut self,
        key: TypedKey<T>,
        configure: impl FnOnce(&mut RegistryBuilderFactory<'_, T, B>) -> Result<()>,
    ) -> Result<()> {
        self.registry.validate_write(&key)?;
        let mut factory = RegistryBuilderFactory::with_registry(self.registry);
        configure(&mut factory)?;
        self.entry_add
            .insert(self.registry, self.tags, key, factory.into_builder()?)
    }
}

type KeyFilter<T> = Box<dyn Fn(&TypedKey<T>) -> bool + Send + Sync>;

pub struct RegistryEntryAddConfiguration<T> {
    filter: Option<KeyFilter<T>>,
    order: ListenerOrder,
}

impl<T> Default for RegistryEntryAddConfiguration<T> {
    fn default() -> Self {
        Self {
            filter: None,
            order: ListenerOrder::Priority(0),
        }
    }
}

impl<T: 'static> RegistryEntryAddConfiguration<T> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn filter_key(self, key: TypedKey<T>) -> Self {
        self.filter(move |candidate| candidate == &key)
    }

    pub fn filter(
        mut self,
        predicate: impl Fn(&TypedKey<T>) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.filter = Some(Box::new(predicate));
        self
    }

    pub fn priority(mut self, priority: i32) -> Self {
        self.order = ListenerOrder::Priority(priority);
        self
    }

    pub fn monitor(mut self) -> Self {
        self.order = ListenerOrder::Monitor;
        self
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ListenerOrder {
    Priority(i32),
    /// Runs after every prioritized handler and observes its changes.
    Monitor,
}

type EntryHandler<T, B> =
    Box<dyn Fn(&mut RegistryEntryAddEvent<'_, T, B>) -> Result<()> + Send + Sync>;
type ComposeHandler<T, B> =
    Box<dyn Fn(&mut RegistryComposeEvent<'_, T, B>) -> Result<()> + Send + Sync>;

pub struct RegistryEntryAddEventType<T, B> {
    handlers: Vec<(RegistryEntryAddConfiguration<T>, EntryHandler<T, B>)>,
}

impl<T, B> RegistryEntryAddEventType<T, B> {
    pub fn listen(
        &mut self,
        config: RegistryEntryAddConfiguration<T>,
        handler: impl Fn(&mut RegistryEntryAddEvent<'_, T, B>) -> Result<()> + Send + Sync + 'static,
    ) {
        self.handlers.push((config, Box::new(handler)));
        self.handlers.sort_by_key(|(config, _)| config.order);
    }
}

impl<T, B: RegistryBuilder<T>> RegistryEntryAddEventType<T, B> {
    fn insert(
        &self,
        registry: &mut Registry<T>,
        tags: &mut TagStore,
        key: TypedKey<T>,
        mut builder: B,
    ) -> Result<()> {
        let checkpoint = (!self.handlers.is_empty()).then(|| tags.checkpoint());
        let result = (|| {
            let mut event = RegistryEntryAddEvent {
                key: &key,
                builder: &mut builder,
                tags,
            };
            for (config, handler) in &self.handlers {
                if config
                    .filter
                    .as_ref()
                    .is_none_or(|filter| filter(event.key()))
                {
                    handler(&mut event)?;
                }
            }
            registry.register(key, builder.build()?)
        })();
        if result.is_err()
            && let Some(checkpoint) = checkpoint
        {
            *tags = checkpoint;
        }
        result
    }
}

pub struct RegistryComposeEventType<T, B> {
    handlers: Vec<(ListenerOrder, ComposeHandler<T, B>)>,
}

impl<T, B> RegistryComposeEventType<T, B> {
    pub fn listen(
        &mut self,
        order: ListenerOrder,
        handler: impl Fn(&mut RegistryComposeEvent<'_, T, B>) -> Result<()> + Send + Sync + 'static,
    ) {
        self.handlers.push((order, Box::new(handler)));
        self.handlers.sort_by_key(|(order, _)| *order);
    }
}

/// The event types and listeners belonging to one registry.
pub struct RegistryEventTypeProvider<T, B> {
    registry_key: RegistryKey<T>,
    entry_add: RegistryEntryAddEventType<T, B>,
    compose: RegistryComposeEventType<T, B>,
}

impl<T, B: RegistryBuilder<T>> RegistryEventTypeProvider<T, B> {
    pub fn entry_add(&mut self) -> &mut RegistryEntryAddEventType<T, B> {
        &mut self.entry_add
    }

    pub fn compose(&mut self) -> &mut RegistryComposeEventType<T, B> {
        &mut self.compose
    }

    pub fn freeze_event(&mut self) -> &mut RegistryComposeEventType<T, B> {
        self.compose()
    }

    /// Loads a normal registry value through the entry-add listeners.
    pub fn add_loaded(
        &self,
        registry: &mut Registry<T>,
        tags: &mut TagStore,
        key: TypedKey<T>,
        entry: T,
    ) -> Result<()> {
        check_registry(self.registry_key.key(), registry.registry_key().key())?;
        registry.validate_write(&key)?;
        if self.entry_add.handlers.is_empty() {
            registry.register(key, entry)
        } else {
            self.entry_add
                .insert(registry, tags, key, B::from_entry(&entry))
        }
    }

    /// Runs compose after normal loading. The host can then bind data-pack
    /// tags using the combined set of normal and plugin-added entries.
    pub fn run_compose(&self, registry: &mut Registry<T>, tags: &mut TagStore) -> Result<()> {
        check_registry(self.registry_key.key(), registry.registry_key().key())?;
        registry.ensure_open()?;
        if registry.is_composed() {
            return Ok(());
        }

        let len = registry.iter().len();
        let checkpoint = tags.checkpoint();
        let mut event = RegistryComposeEvent {
            writable: WritableRegistry {
                registry,
                tags,
                entry_add: &self.entry_add,
            },
        };
        for (_, handler) in &self.compose.handlers {
            if let Err(error) = handler(&mut event) {
                registry.rollback(len);
                *tags = checkpoint;
                return Err(error);
            }
        }
        registry.mark_composed();
        Ok(())
    }

    /// Completes bootstrap when the host has supplied all required tags.
    /// A failed tag check can be retried without running compose again.
    pub fn finish(&self, registry: &mut Registry<T>, tags: &mut TagStore) -> Result<()> {
        self.run_compose(registry, tags)?;
        registry.freeze(tags)
    }
}

pub struct RegistryEventProvider<T, B> {
    key: RegistryKey<T>,
    builder: PhantomData<fn() -> B>,
}

impl<T, B: RegistryBuilder<T>> RegistryEventProvider<T, B> {
    const fn new(key: RegistryKey<T>) -> Self {
        Self {
            key,
            builder: PhantomData,
        }
    }

    pub fn registry_key(&self) -> &RegistryKey<T> {
        &self.key
    }

    pub fn event_types(&self) -> RegistryEventTypeProvider<T, B> {
        RegistryEventTypeProvider {
            registry_key: self.key.clone(),
            entry_add: RegistryEntryAddEventType {
                handlers: Vec::new(),
            },
            compose: RegistryComposeEventType {
                handlers: Vec::new(),
            },
        }
    }
}

/// Bootstrap event providers published by Paper.
pub struct RegistryEvents;

macro_rules! providers {
    ($($name:ident, $entry:ident, $builder:ident;)*) => {
        impl RegistryEvents {$(
            pub const $name: RegistryEventProvider<data::$entry, data::$builder> =
                RegistryEventProvider::new(registries::$name);
        )*}
    };
}

providers! {
    GAME_EVENT, GameEventRegistryEntry, GameEventBuilder;
    TRIM_MATERIAL, TrimMaterialRegistryEntry, TrimMaterialBuilder;
    TRIM_PATTERN, TrimPatternRegistryEntry, TrimPatternBuilder;
    DAMAGE_TYPE, DamageTypeRegistryEntry, DamageTypeBuilder;
    WOLF_VARIANT, WolfVariantRegistryEntry, WolfVariantBuilder;
    ENCHANTMENT, EnchantmentRegistryEntry, EnchantmentBuilder;
    JUKEBOX_SONG, JukeboxSongRegistryEntry, JukeboxSongBuilder;
    BANNER_PATTERN, BannerPatternRegistryEntry, BannerPatternBuilder;
    DECORATED_POT_PATTERN, DecoratedPotPatternRegistryEntry, DecoratedPotPatternBuilder;
    PAINTING_VARIANT, PaintingVariantRegistryEntry, PaintingVariantBuilder;
    INSTRUMENT, InstrumentRegistryEntry, InstrumentBuilder;
    CAT_VARIANT, CatTypeRegistryEntry, CatTypeBuilder;
    FROG_VARIANT, FrogVariantRegistryEntry, FrogVariantBuilder;
    CHICKEN_VARIANT, ChickenVariantRegistryEntry, ChickenVariantBuilder;
    COW_VARIANT, CowVariantRegistryEntry, CowVariantBuilder;
    PIG_VARIANT, PigVariantRegistryEntry, PigVariantBuilder;
    ZOMBIE_NAUTILUS_VARIANT, ZombieNautilusVariantRegistryEntry, ZombieNautilusVariantBuilder;
    SULFUR_CUBE_ARCHETYPE, SulfurCubeArchetypeRegistryEntry, SulfurCubeArchetypeBuilder;
    DIALOG, DialogRegistryEntry, DialogBuilder;
    WORLD_CLOCK, WorldClockRegistryEntry, WorldClockBuilder;
    TIMELINE, TimelineRegistryEntry, TimelineBuilder;
}
