use super::{
    Key,
    build_info::{Representation, ServerBuildInfoImpl},
    persistence::PaperPersistentDataKey,
    util::BlockPos,
};
use std::collections::BTreeMap;

pub trait BootstrapHost {
    type Options;
    type Error;
    fn detect_version(&mut self);
    fn check_data_fixer_schema(&mut self, enabled: bool);
    fn info(&mut self, line: &str);
    fn start(&mut self, options: Self::Options) -> Result<(), Self::Error>;
}

pub fn boot<H: BootstrapHost>(
    host: &mut H,
    options: H::Options,
    build: &ServerBuildInfoImpl,
    updating: bool,
) -> Result<(), H::Error> {
    host.detect_version();
    host.check_data_fixer_schema(updating);
    host.info(&format!(
        "Loading {} {} for Minecraft {}",
        build.brand_name,
        build.as_string(Representation::Full),
        build.minecraft_version_id
    ));
    host.start(options)
}

pub struct PaperServerInternalApiBridge;

impl PaperServerInternalApiBridge {
    pub fn persistent_data_key<T>(key: Key, data_type: T) -> PaperPersistentDataKey<T> {
        PaperPersistentDataKey { key, data_type }
    }

    pub fn restricted<P>(predicate: P, restricted: bool) -> RestrictedPredicate<P> {
        RestrictedPredicate {
            predicate,
            restricted,
        }
    }

    pub fn occupancy(name: &str) -> Option<super::entity::Occupancy> {
        use super::entity::Occupancy;
        match name {
            "ANY" => Some(Occupancy::Any),
            "HAS_SPACE" => Some(Occupancy::HasSpace),
            "IS_OCCUPIED" => Some(Occupancy::IsOccupied),
            _ => None,
        }
    }

    pub fn statistic_criteria_key(
        key: &Key,
        untyped: bool,
        native_name: impl FnOnce() -> String,
    ) -> String {
        if untyped {
            native_name()
        } else {
            format!("minecraft.custom:minecraft.{}", key.parts().1)
        }
    }

    pub const fn all_skin_parts() -> u8 {
        0x7f
    }
}

pub struct RestrictedPredicate<P> {
    pub predicate: P,
    pub restricted: bool,
}

impl<P> RestrictedPredicate<P> {
    pub fn test<S>(&self, source: &S) -> bool
    where
        P: Fn(&S) -> bool,
    {
        (self.predicate)(source)
    }
}

pub struct UnmodifiableAttributeMap<A>(BTreeMap<Key, A>);

impl<A> UnmodifiableAttributeMap<A> {
    pub fn new(attributes: BTreeMap<Key, A>) -> Self {
        Self(attributes)
    }
    pub fn attribute(&self, key: &Key) -> Option<&A> {
        self.0.get(key)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct UnmodifiableAttributeInstance<'a, Modifier> {
    pub base: f64,
    pub value: f64,
    pub modifiers: &'a [Modifier],
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnchantmentOffer<E> {
    pub enchantment: E,
    pub level: i32,
    pub cost: i32,
}

pub fn resolve_enchantment_offers<E>(
    offers: impl IntoIterator<Item = (i32, i32, i32)>,
    mut resolve: impl FnMut(i32) -> Option<E>,
) -> Vec<Option<EnchantmentOffer<E>>> {
    offers
        .into_iter()
        .map(|(clue, level, cost)| {
            if clue < 0 {
                return None;
            }
            Some(EnchantmentOffer {
                enchantment: resolve(clue)?,
                level,
                cost,
            })
        })
        .collect()
}

pub trait CommandSource<C> {
    type Sender;
    fn message(&mut self, component: C);
    fn accepts_success(&self) -> bool;
    fn accepts_failure(&self) -> bool;
    fn informs_admins(&self) -> bool;
    fn sender(&self) -> Self::Sender;
}

pub struct DelegatingCommandSource<S>(pub S);

impl<S: CommandSource<C>, C> CommandSource<C> for DelegatingCommandSource<S> {
    type Sender = S::Sender;
    fn message(&mut self, component: C) {
        self.0.message(component);
    }
    fn accepts_success(&self) -> bool {
        self.0.accepts_success()
    }
    fn accepts_failure(&self) -> bool {
        self.0.accepts_failure()
    }
    fn informs_admins(&self) -> bool {
        self.0.informs_admins()
    }
    fn sender(&self) -> Self::Sender {
        self.0.sender()
    }
}

pub struct FeedbackForwardingSender<S, F> {
    pub sender: S,
    pub feedback: F,
}

impl<S: Copy, C, F: FnMut(C)> CommandSource<C> for FeedbackForwardingSender<S, F> {
    type Sender = S;
    fn message(&mut self, component: C) {
        (self.feedback)(component);
    }
    fn accepts_success(&self) -> bool {
        true
    }
    fn accepts_failure(&self) -> bool {
        true
    }
    fn informs_admins(&self) -> bool {
        false
    }
    fn sender(&self) -> Self::Sender {
        self.sender
    }
}

pub struct NullCommandSender;

impl NullCommandSender {
    pub const fn name() -> &'static str {
        ""
    }
    pub const fn has_permission(_permission: &str) -> bool {
        true
    }
    pub const fn is_operator() -> bool {
        true
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagParseCommandSyntaxError {
    pub input: String,
    pub cursor: usize,
    pub message: String,
}

pub struct PaperCommandBlockHolder<W> {
    pub world: W,
    pub pos: BlockPos,
}

pub trait CommandBlockHost<W, C> {
    fn output(&self, block: &PaperCommandBlockHolder<W>) -> Option<&C>;
    fn set_output(&mut self, block: &PaperCommandBlockHolder<W>, output: Option<C>);
    fn success_count(&self, block: &PaperCommandBlockHolder<W>) -> i32;
    fn set_success_count(&mut self, block: &PaperCommandBlockHolder<W>, count: i32);
}

pub trait SparkHost {
    fn enable(&mut self);
    fn disable(&mut self);
    fn register_command(&mut self);
    fn log(&mut self, message: &str);
    fn tick_start(&mut self);
    fn tick_end(&mut self, duration: f64);
}

#[derive(Default)]
pub struct SparksFly {
    pub prefer_plugin: bool,
    pub configured: bool,
    pub enabled: bool,
    warned_disabled: bool,
}

impl SparksFly {
    fn enable(&mut self, host: &mut impl SparkHost) {
        if self.enabled {
            return;
        }
        if self.configured {
            host.enable();
            self.enabled = true;
        } else if !self.warned_disabled {
            host.log("The spark profiler is disabled in the configuration.");
            self.warned_disabled = true;
        }
    }

    pub fn before_plugins(&mut self, host: &mut impl SparkHost) {
        if !self.prefer_plugin {
            self.enable(host);
        }
    }

    pub fn after_plugins(&mut self, host: &mut impl SparkHost, plugin_enabled: bool) {
        if !self.prefer_plugin || !plugin_enabled {
            if self.prefer_plugin && !self.enabled {
                host.log("The preferred spark plugin was not loaded. Using the bundled profiler.");
            }
            self.enable(host);
        }
    }

    pub fn register_before_plugins(&self, host: &mut impl SparkHost) {
        if !self.prefer_plugin {
            host.register_command();
        }
    }

    pub fn register_after_plugins(
        &self,
        host: &mut impl SparkHost,
        plugin_enabled: bool,
        command_exists: bool,
    ) {
        if (!self.prefer_plugin || !plugin_enabled) && !command_exists {
            host.register_command();
        }
    }

    pub fn tick_start(&self, host: &mut impl SparkHost) {
        host.tick_start();
    }

    pub fn tick_end(&self, host: &mut impl SparkHost, duration: f64) {
        host.tick_end(duration);
    }

    pub fn disable(&mut self, host: &mut impl SparkHost) {
        if self.enabled {
            host.disable();
            self.enabled = false;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Schedule {
    Execute,
    NextTick,
    Delayed(u64),
    Repeating { delay: u64, period: u64 },
}

pub trait GlobalScheduler<P, T> {
    type Task;
    type Error;
    fn schedule(&mut self, plugin: P, mode: Schedule, task: T) -> Result<Self::Task, Self::Error>;
}

pub struct FallbackRegionScheduler;

impl FallbackRegionScheduler {
    pub fn schedule<P, T, H: GlobalScheduler<P, T>>(
        host: &mut H,
        plugin: P,
        mode: Schedule,
        task: T,
    ) -> Result<H::Task, H::Error> {
        host.schedule(plugin, mode, task)
    }
}

pub const MANNEQUIN_DESCRIPTION_KEY: &str = "entity.minecraft.mannequin.label";
pub const VALID_MANNEQUIN_POSES: [&str; 5] = [
    "standing",
    "crouching",
    "swimming",
    "fall_flying",
    "sleeping",
];

pub struct LegacyGameRule<K, To, From> {
    pub modern_rule: K,
    pub to_modern: To,
    pub from_modern: From,
}

impl<K, To, From> LegacyGameRule<K, To, From> {
    pub fn read<M, L>(&self, read: impl FnOnce(&K) -> M) -> L
    where
        From: Fn(M) -> L,
    {
        (self.from_modern)(read(&self.modern_rule))
    }

    pub fn write<M, L, R>(&self, value: L, write: impl FnOnce(&K, M) -> R) -> R
    where
        To: Fn(L) -> M,
    {
        write(&self.modern_rule, (self.to_modern)(value))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemDecodeError<E> {
    Host(E),
    NewerData { version: i32, current: i32 },
}

pub trait ItemDecodeHost {
    type Error;
    type Item;
    fn read_item_data(&self, bytes: &[u8]) -> Result<super::persistence::Compound, Self::Error>;
    fn current_data_version(&self) -> i32;
    fn convert_item(
        &self,
        data: super::persistence::Compound,
        version: i32,
        current: i32,
    ) -> Result<super::persistence::Compound, Self::Error>;
    fn empty_stack(&self) -> Self::Item;
    fn parse_stack(&self, data: super::persistence::Compound) -> Result<Self::Item, Self::Error>;
}

pub fn deserialize_item<H: ItemDecodeHost>(
    host: &H,
    bytes: &[u8],
) -> Result<H::Item, ItemDecodeError<H::Error>> {
    use super::persistence::Tag;
    let raw = host.read_item_data(bytes).map_err(ItemDecodeError::Host)?;
    let version = match raw.get("DataVersion") {
        Some(Tag::Byte(n)) => i32::from(*n),
        Some(Tag::Short(n)) => i32::from(*n),
        Some(Tag::Int(n)) => *n,
        Some(Tag::Long(n)) => *n as i32,
        Some(Tag::Float(n)) => n.floor() as i32,
        Some(Tag::Double(n)) => n.floor() as i32,
        _ => 0,
    };
    let current = host.current_data_version();
    if version > current {
        return Err(ItemDecodeError::NewerData { version, current });
    }
    let converted = host
        .convert_item(raw, version, current)
        .map_err(ItemDecodeError::Host)?;
    if matches!(converted.get("id"), Some(Tag::String(id)) if id != "minecraft:air") {
        host.parse_stack(converted).map_err(ItemDecodeError::Host)
    } else {
        Ok(host.empty_stack())
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ResolutionContext<S> {
    pub source: Option<S>,
    pub scoreboard_subject: Option<super::entity::EntityHandle>,
    pub selector_permission_override: bool,
}

pub trait ComponentResolver<C, S> {
    type Error;
    fn resolve(&self, component: C, context: ResolutionContext<S>) -> Result<C, Self::Error>;
}

pub fn resolve_component<C, S, H: ComponentResolver<C, S>>(
    host: &H,
    component: C,
    source: Option<S>,
    scoreboard_subject: Option<super::entity::EntityHandle>,
    bypass_permissions: bool,
) -> Result<C, H::Error> {
    let selector_permission_override = source.is_some() && bypass_permissions;
    host.resolve(
        component,
        ResolutionContext {
            source,
            scoreboard_subject,
            selector_permission_override,
        },
    )
}
