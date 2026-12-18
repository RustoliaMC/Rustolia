//! General-purpose traits, dynamic encoding helpers and platform adapters.

use std::collections::HashMap;
use std::fmt;
use std::hash::Hash;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Continuation {
    Continue,
    Abort,
}
impl Continuation {
    pub const fn should_abort(self) -> bool {
        matches!(self, Self::Abort)
    }
    pub const fn abort_if(condition: bool) -> Self {
        if condition {
            Self::Abort
        } else {
            Self::Continue
        }
    }
    pub const fn continue_if(condition: bool) -> Self {
        Self::abort_if(!condition)
    }
}

pub trait AbortableIterationConsumer<T> {
    fn accept(&mut self, value: T) -> Continuation;
}
impl<T, F: FnMut(T) -> Continuation> AbortableIterationConsumer<T> for F {
    fn accept(&mut self, value: T) -> Continuation {
        self(value)
    }
}
pub fn for_consumer<T>(mut consumer: impl FnMut(T)) -> impl AbortableIterationConsumer<T> {
    move |value| {
        consumer(value);
        Continuation::Continue
    }
}

pub trait ToFloatFunction<T> {
    fn apply_as_float(&self, value: T) -> f32;
}
impl<T, F: Fn(T) -> f32> ToFloatFunction<T> for F {
    fn apply_as_float(&self, value: T) -> f32 {
        self(value)
    }
}

pub struct BoundedFloatFunction<F> {
    function: F,
    range: [f32; 2],
}
impl<F> BoundedFloatFunction<F> {
    pub const fn new(function: F, range: [f32; 2]) -> Self {
        Self { function, range }
    }
    pub fn range(&self) -> [f32; 2] {
        self.range
    }
    pub fn apply<T>(&self, value: T) -> f32
    where
        F: ToFloatFunction<T>,
    {
        self.function.apply_as_float(value)
    }
    pub fn comap<T, U>(self, function: impl Fn(U) -> T) -> BoundedFloatFunction<impl Fn(U) -> f32>
    where
        F: ToFloatFunction<T>,
    {
        let range = self.range;
        BoundedFloatFunction::new(move |value| self.apply(function(value)), range)
    }
}
pub fn constant_float<T>(value: f32) -> BoundedFloatFunction<impl Fn(T) -> f32> {
    BoundedFloatFunction::new(move |_| value, [value; 2])
}
pub const IDENTITY_FLOAT: BoundedFloatFunction<fn(f32) -> f32> =
    BoundedFloatFunction::new(|value| value, [f32::NEG_INFINITY, f32::INFINITY]);

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct Unit;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Prediction {
    Predicted,
    ServerOnly,
}

/// A separate marker trait can be implemented for structures exposed to a debugger.
pub trait VisibleForDebug {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CryptException<E>(pub E);
impl<E: fmt::Display> fmt::Display for CryptException<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
impl<E: std::error::Error + 'static> std::error::Error for CryptException<E> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

pub trait SignatureOutput<E> {
    fn update(&mut self, payload: &[u8]) -> Result<(), E>;
}
impl<E, F: FnMut(&[u8]) -> Result<(), E>> SignatureOutput<E> for F {
    fn update(&mut self, payload: &[u8]) -> Result<(), E> {
        self(payload)
    }
}
pub trait SignatureUpdater<E> {
    fn update(&self, output: &mut dyn SignatureOutput<E>) -> Result<(), E>;
}
impl<E, F: Fn(&mut dyn SignatureOutput<E>) -> Result<(), E>> SignatureUpdater<E> for F {
    fn update(&self, output: &mut dyn SignatureOutput<E>) -> Result<(), E> {
        self(output)
    }
}

pub trait ProgressListener<C> {
    fn progress_start_no_abort(&mut self, message: C);
    fn progress_start(&mut self, message: C);
    fn progress_stage(&mut self, message: C);
    fn progress_stage_percentage(&mut self, percent: i32);
    fn stop(&mut self);
}

#[derive(Debug, Eq, PartialEq)]
pub struct CollectedException<E> {
    pub first: E,
    pub suppressed: Vec<E>,
}
pub struct ExceptionCollector<E> {
    error: Option<CollectedException<E>>,
}
impl<E> Default for ExceptionCollector<E> {
    fn default() -> Self {
        Self { error: None }
    }
}
impl<E> ExceptionCollector<E> {
    pub fn add(&mut self, error: E) {
        if let Some(first) = &mut self.error {
            first.suppressed.push(error);
        } else {
            self.error = Some(CollectedException {
                first: error,
                suppressed: Vec::new(),
            });
        }
    }
    pub fn check(&self) -> Result<(), &CollectedException<E>> {
        self.error.as_ref().map_or(Ok(()), Err)
    }
    pub fn finish(self) -> Result<(), CollectedException<E>> {
        self.error.map_or(Ok(()), Err)
    }
}

pub struct MemoryReserve;
static RESERVE: Mutex<Option<Vec<u8>>> = Mutex::new(None);
impl MemoryReserve {
    pub const BYTES: usize = 10 * 1024 * 1024;
    pub fn allocate() -> Result<(), std::collections::TryReserveError> {
        let mut reserve = RESERVE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if reserve.is_none() {
            let mut bytes = Vec::new();
            bytes.try_reserve_exact(Self::BYTES)?;
            bytes.resize(Self::BYTES, 0);
            *reserve = Some(bytes);
        }
        Ok(())
    }
    pub fn release() {
        let bytes = RESERVE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        drop(bytes);
    }
}

/// Stateful list construction where errors survive until the next build.
pub struct AbstractListBuilder<B> {
    state: Result<B, String>,
    initialize: fn() -> B,
}
impl<B> AbstractListBuilder<B> {
    pub fn new(initialize: fn() -> B) -> Self {
        Self {
            state: Ok(initialize()),
            initialize,
        }
    }
    pub fn add<T>(&mut self, value: T, append: impl FnOnce(&mut B, T)) -> &mut Self {
        if let Ok(state) = &mut self.state {
            append(state, value);
        }
        self
    }
    pub fn add_result<T>(
        &mut self,
        value: Result<T, String>,
        append: impl FnOnce(&mut B, T),
    ) -> &mut Self {
        match value {
            Ok(value) => {
                self.add(value, append);
            }
            Err(error) => {
                if let Err(previous) = &mut self.state {
                    previous.push_str("; ");
                    previous.push_str(&error);
                } else {
                    self.state = Err(error);
                }
            }
        }
        self
    }
    pub fn with_errors_from<T>(&mut self, result: Result<T, String>) -> &mut Self {
        if self.state.is_ok()
            && let Err(error) = result
        {
            self.state = Err(error);
        }
        self
    }
    pub fn map_error(&mut self, map: impl FnOnce(&str) -> String) -> &mut Self {
        if let Err(error) = &mut self.state {
            *error = map(error);
        }
        self
    }
    pub fn build<T>(
        &mut self,
        prefix: T,
        build: impl FnOnce(B, T) -> Result<T, String>,
    ) -> Result<T, String> {
        std::mem::replace(&mut self.state, Ok((self.initialize)()))
            .and_then(|state| build(state, prefix))
    }
}

/// Operations that intentionally discard encoded values.
pub struct NullOps;
impl NullOps {
    pub const fn empty() -> Unit {
        Unit
    }
    pub fn convert_to<T>(empty: impl FnOnce() -> T) -> T {
        empty()
    }
    pub fn create<T>(_value: T) -> Unit {
        Unit
    }
    pub const fn number() -> i32 {
        0
    }
    pub const fn boolean() -> bool {
        false
    }
    pub const fn string() -> &'static str {
        ""
    }
    pub const fn bytes() -> &'static [u8] {
        &[]
    }
    pub const fn ints() -> &'static [i32] {
        &[]
    }
    pub const fn longs() -> &'static [i64] {
        &[]
    }
    pub const fn map() -> &'static [(Unit, Unit)] {
        &[]
    }
    pub const fn list() -> &'static [Unit] {
        &[]
    }
    pub fn builder() -> AbstractListBuilder<Unit> {
        AbstractListBuilder::new(|| Unit)
    }
}

/// Standalone references retain registry-qualified keys and stable identity.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct RegistryKey<K> {
    pub registry: K,
    pub name: K,
}
#[derive(Debug)]
pub struct PlaceholderHolder<K> {
    pub key: RegistryKey<K>,
}
#[derive(Debug)]
pub struct PlaceholderSet<K> {
    pub key: RegistryKey<K>,
}

pub struct PlaceholderLookupProvider<C, K> {
    pub context: C,
    holders: HashMap<RegistryKey<K>, Arc<PlaceholderHolder<K>>>,
    sets: HashMap<RegistryKey<K>, Arc<PlaceholderSet<K>>>,
}
impl<C, K: Clone + Eq + Hash> PlaceholderLookupProvider<C, K> {
    pub fn new(context: C) -> Self {
        Self {
            context,
            holders: HashMap::new(),
            sets: HashMap::new(),
        }
    }
    pub fn holder(&mut self, key: RegistryKey<K>) -> Arc<PlaceholderHolder<K>> {
        Arc::clone(
            self.holders
                .entry(key)
                .or_insert_with_key(|key| Arc::new(PlaceholderHolder { key: key.clone() })),
        )
    }
    pub fn named_set(&mut self, key: RegistryKey<K>) -> Arc<PlaceholderSet<K>> {
        Arc::clone(
            self.sets
                .entry(key)
                .or_insert_with_key(|key| Arc::new(PlaceholderSet { key: key.clone() })),
        )
    }
    pub fn has_registered_placeholders(&self) -> bool {
        !self.holders.is_empty() || !self.sets.is_empty()
    }
    pub fn lookup_or_placeholder<T>(
        &mut self,
        key: RegistryKey<K>,
        lookup: impl FnOnce(&C, &RegistryKey<K>) -> Option<T>,
    ) -> Result<T, Arc<PlaceholderHolder<K>>> {
        lookup(&self.context, &key).ok_or_else(|| self.holder(key))
    }
    pub fn swapper(&mut self) -> RegistryContextSwapper<'_, Self> {
        RegistryContextSwapper::new(self)
    }
}
pub struct RegistryContextSwapper<'a, C> {
    old_context: &'a mut C,
}
impl<'a, C> RegistryContextSwapper<'a, C> {
    pub fn new(old_context: &'a mut C) -> Self {
        Self { old_context }
    }
    pub fn swap_to<T, D, E, N>(
        self,
        value: T,
        new_context: &N,
        encode: impl FnOnce(&mut C, T) -> Result<D, E>,
        parse: impl FnOnce(&N, D) -> Result<T, E>,
    ) -> Result<T, E> {
        encode(self.old_context, value).and_then(|dynamic| parse(new_context, dynamic))
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Confidence {
    ProbablyNot,
    VeryLikely,
    Definitely,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModCheck {
    pub confidence: Confidence,
    pub description: String,
}
impl ModCheck {
    pub fn identify(expected: &str, actual: &str, component: &str, has_signers: bool) -> Self {
        let (confidence, description) = if expected != actual {
            (
                Confidence::Definitely,
                format!("{component} brand changed to '{actual}'"),
            )
        } else if has_signers {
            (
                Confidence::ProbablyNot,
                format!("{component} jar signature and brand is untouched"),
            )
        } else {
            (
                Confidence::VeryLikely,
                format!("{component} jar signature invalidated"),
            )
        };
        Self {
            confidence,
            description,
        }
    }
    pub fn should_report_as_modified(&self) -> bool {
        self.confidence != Confidence::ProbablyNot
    }
    pub fn merge(&self, other: &Self) -> Self {
        Self {
            confidence: self.confidence.max(other.confidence),
            description: format!("{}; {}", self.description, other.description),
        }
    }
    pub fn full_description(&self) -> String {
        let prefix = match self.confidence {
            Confidence::ProbablyNot => "Probably not.",
            Confidence::VeryLikely => "Very likely;",
            Confidence::Definitely => "Definitely;",
        };
        format!("{prefix} {}", self.description)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeModuleVersion {
    pub description: String,
    pub version: String,
    pub company: String,
}
impl fmt::Display for NativeModuleVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}:{}", self.description, self.version, self.company)
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeModuleInfo {
    pub name: String,
    pub version: Option<NativeModuleVersion>,
}
impl fmt::Display for NativeModuleInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)?;
        if let Some(version) = &self.version {
            write!(f, ":{version}")?;
        }
        Ok(())
    }
}

pub struct NativeModuleLister;
impl NativeModuleLister {
    #[cfg(not(windows))]
    pub fn list_modules() -> Vec<NativeModuleInfo> {
        Vec::new()
    }
    #[cfg(windows)]
    pub fn list_modules() -> Vec<NativeModuleInfo> {
        let script = format!(
            "[Console]::OutputEncoding = [Text.Encoding]::UTF8; (Get-Process -Id {}).Modules | ForEach-Object {{ $v=$_.FileVersionInfo; $_.ModuleName + [char]9 + $v.FileDescription + [char]9 + $v.FileVersion + [char]9 + $v.CompanyName }}",
            std::process::id()
        );
        Self::powershell(&script, None)
            .lines()
            .filter_map(|line| {
                let (name, fields) = line.split_once('\t')?;
                Some(NativeModuleInfo {
                    name: name.to_owned(),
                    version: Self::version(fields),
                })
            })
            .collect()
    }
    #[cfg(not(windows))]
    pub fn try_get_module_version(_path: &str) -> Option<NativeModuleVersion> {
        None
    }
    #[cfg(windows)]
    pub fn try_get_module_version(path: &str) -> Option<NativeModuleVersion> {
        let script = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; $v=[Diagnostics.FileVersionInfo]::GetVersionInfo($env:UTIL_MODULE_FILE); $v.FileDescription + [char]9 + $v.FileVersion + [char]9 + $v.CompanyName";
        Self::version(Self::powershell(script, Some(path)).trim_end_matches(['\r', '\n']))
    }
    #[cfg(windows)]
    fn powershell(script: &str, path: Option<&str>) -> String {
        let mut command = std::process::Command::new("powershell.exe");
        command.args(["-NoProfile", "-NonInteractive", "-Command", script]);
        if let Some(path) = path {
            command.env("UTIL_MODULE_FILE", path);
        }
        command
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map_or_else(String::new, |output| {
                String::from_utf8_lossy(&output.stdout).into_owned()
            })
    }
    #[cfg(windows)]
    fn version(fields: &str) -> Option<NativeModuleVersion> {
        let mut fields = fields.splitn(3, '\t');
        let description = fields.next()?;
        let version = fields.next()?;
        let company = fields.next()?;
        if description.is_empty() && version.is_empty() && company.is_empty() {
            return None;
        }
        Some(NativeModuleVersion {
            description: util::escape_controls(description),
            version: util::escape_controls(version),
            company: util::escape_controls(company),
        })
    }
    pub fn crash_section(mut modules: Vec<NativeModuleInfo>) -> String {
        use std::fmt::Write as _;
        modules.sort_by(|a, b| a.name.cmp(&b.name));
        let mut section = String::new();
        for module in modules {
            let _ = write!(section, "\n\t\t{module}");
        }
        section
    }
}

pub mod common_colors {
    pub const WHITE: i32 = -1;
    pub const BLACK: i32 = -16777216;
    pub const GRAY: i32 = -8355712;
    pub const DARK_GRAY: i32 = -12566464;
    pub const LIGHT_GRAY: i32 = -6250336;
    pub const LIGHTER_GRAY: i32 = -4539718;
    pub const RED: i32 = -65536;
    pub const SOFT_RED: i32 = -2142128;
    pub const GREEN: i32 = -16711936;
    pub const BLUE: i32 = -16776961;
    pub const YELLOW: i32 = -256;
    pub const SOFT_YELLOW: i32 = -171;
    pub const DARK_PURPLE: i32 = -11534256;
    pub const HIGH_CONTRAST_DIAMOND: i32 = -11010079;
    pub const COSMOS_PINK: i32 = -13108;
    pub const TEXT_GRAY: i32 = -2039584;
}

pub mod common_links {
    pub const GDPR: &str = "https://aka.ms/MinecraftGDPR";
    pub const EULA: &str = "https://aka.ms/MinecraftEULA";
    pub const PRIVACY_STATEMENT: &str = "http://go.microsoft.com/fwlink/?LinkId=521839";
    pub const ATTRIBUTION: &str = "https://aka.ms/MinecraftJavaAttribution";
    pub const LICENSES: &str = "https://aka.ms/MinecraftJavaLicenses";
    pub const BUY_MINECRAFT_JAVA: &str = "https://aka.ms/BuyMinecraftJava";
    pub const ACCOUNT_SETTINGS: &str = "https://aka.ms/JavaAccountSettings";
    pub const SNAPSHOT_FEEDBACK: &str = "https://aka.ms/snapshotfeedback?ref=game";
    pub const RELEASE_FEEDBACK: &str = "https://aka.ms/javafeedback?ref=game";
    pub const SNAPSHOT_BUGS_FEEDBACK: &str = "https://aka.ms/snapshotbugs?ref=game";
    pub const GENERAL_HELP: &str = "https://aka.ms/Minecraft-Support";
    pub const ACCESSIBILITY_HELP: &str = "https://aka.ms/MinecraftJavaAccessibility";
    pub const REPORTING_HELP: &str = "https://aka.ms/aboutjavareporting";
    pub const SUSPENSION_HELP: &str = "https://aka.ms/mcjavamoderation";
    pub const BLOCKING_HELP: &str = "https://aka.ms/javablocking";
    pub const SYMLINK_HELP: &str = "https://aka.ms/MinecraftSymLinks";
    pub const PRIVACY_AND_ONLINE_SETTINGS: &str =
        "https://aka.ms/MinecraftJavaXboxPrivacyAndSafety";
    pub const START_REALMS_TRIAL: &str = "https://aka.ms/startjavarealmstrial";
    pub const BUY_REALMS: &str = "https://aka.ms/BuyJavaRealms";
    pub const REALMS_TERMS: &str = "https://aka.ms/MinecraftRealmsTerms";
    pub const REALMS_CONTENT_CREATION: &str = "https://aka.ms/MinecraftRealmsContentCreator";
    pub const EXTEND_REALMS_LINK: &str = "https://aka.ms/ExtendJavaRealms";
    pub const INTENTIONAL_GAME_DESIGN_BUG: &str = "https://bugs.mojang.com/browse/MCPE-28723";
    pub const INTENTIONAL_GAME_DESIGN_BUG_ID: &str = "MCPE-28723";
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum ExtensionReference {
        None,
        ExpiredTrial,
        ExpiredRealm,
    }
    pub fn extend_realms(
        subscription: Option<&str>,
        profile: [u8; 16],
        reference: ExtensionReference,
    ) -> Option<String> {
        use std::fmt::Write as _;
        let Some(subscription) = subscription else {
            return Some(EXTEND_REALMS_LINK.to_owned());
        };
        let mut url = format!("{EXTEND_REALMS_LINK}?subscriptionId={subscription}&profileId=");
        for byte in profile {
            let _ = write!(url, "{byte:02x}");
        }

        url.push_str(match reference {
            ExtensionReference::None => "",
            ExtensionReference::ExpiredTrial => "&ref=expiredTrial",
            ExtensionReference::ExpiredRealm => "&ref=expiredRealm",
        });
        super::util::validate_untrusted_uri(&url).ok()?;
        Some(url)
    }
}

pub mod util {
    use std::collections::{HashMap, HashSet, VecDeque};
    use std::fs;
    use std::hash::Hash;
    use std::io;
    use std::path::Path;
    use std::sync::{Arc, Mutex, mpsc};
    use std::thread;

    use super::super::thread::{Dispatch, Task};

    pub const NIL_UUID: [u8; 16] = [0; 16];
    pub const COLLISION_EPSILON: f64 = 1e-7;

    pub fn make_description_id(prefix: &str, id: Option<(&str, &str)>) -> String {
        match id {
            Some((namespace, path)) => format!("{prefix}.{namespace}.{}", path.replace('/', ".")),
            None => format!("{prefix}.unregistered_sadface"),
        }
    }
    pub fn make<T>(mut value: T, initialize: impl FnOnce(&mut T)) -> T {
        initialize(&mut value);
        value
    }
    pub fn all_of<T>(value: &T, predicates: &[impl Fn(&T) -> bool]) -> bool {
        predicates.iter().all(|f| f(value))
    }
    pub fn any_of<T>(value: &T, predicates: &[impl Fn(&T) -> bool]) -> bool {
        predicates.iter().any(|f| f(value))
    }

    pub fn is_symmetrical<T: PartialEq>(width: usize, height: usize, ingredients: &[T]) -> bool {
        if width <= 1 {
            return true;
        }
        let Some(count) = width.checked_mul(height) else {
            return false;
        };
        let Some(items) = ingredients.get(..count) else {
            return false;
        };
        items.chunks_exact(width).all(|row| {
            row.iter()
                .zip(row.iter().rev())
                .take(width / 2)
                .all(|(a, b)| a == b)
        })
    }
    pub fn grow_by_half(current: i32, minimum: i32) -> i32 {
        (i64::from(current) + i64::from(current >> 1))
            .min(2_147_483_639)
            .max(i64::from(minimum)) as i32
    }
    pub fn max_allowed_executor_threads(cores: usize, override_threads: Option<usize>) -> usize {
        let cpus = cores / 2;
        override_threads.unwrap_or_else(|| match cpus {
            0..=2 => 1,
            3..=4 => 2,
            5..=8 => (cpus - 2).max(3),
            _ => (cpus.saturating_mul(2) / 3).min(8),
        })
    }
    /// Owns the named executor groups used by the general utilities.
    pub struct ExecutorPools {
        background: super::super::thread::WorkerPool,
        io: super::super::thread::WorkerPool,
        downloads: super::super::thread::WorkerPool,
        dimension_data_io: super::super::thread::WorkerPool,
    }

    impl ExecutorPools {
        pub fn new(background_workers: usize) -> io::Result<Self> {
            use super::super::thread::WorkerPool;
            Ok(Self {
                background: WorkerPool::fixed("Worker-Main-", background_workers)?,
                io: WorkerPool::cached("IO-Worker-", std::time::Duration::from_secs(60)),
                downloads: WorkerPool::fixed("Download-", 4)?,
                dimension_data_io: WorkerPool::fixed("Dimension-Data-IO-Worker-", 4)?,
            })
        }
        pub fn background_executor(&self) -> Dispatch {
            self.background.dispatch()
        }
        pub fn io_pool(&self) -> Dispatch {
            self.io.dispatch()
        }
        pub fn non_critical_io_pool(&self) -> Dispatch {
            self.downloads.dispatch()
        }
        pub fn dimension_data_io_pool(&self) -> Dispatch {
            self.dimension_data_io.dispatch()
        }
        pub fn shutdown_executors(&self) -> bool {
            let wait = std::time::Duration::from_secs(3);
            self.background.shutdown_and_wait(wait) & self.io.shutdown_and_wait(wait)
        }
    }

    pub const fn is_aarch64() -> bool {
        cfg!(target_arch = "aarch64")
    }

    pub fn is_apple_silicon_mac(renderer: &str) -> bool {
        renderer.starts_with("Apple")
    }

    pub fn get_registered_name(name: Option<&str>) -> &str {
        name.unwrap_or("[unregistered]")
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum Platform {
        Linux,
        Solaris,
        Windows,
        Osx,
        Unknown,
    }
    impl Platform {
        pub fn current() -> Self {
            match std::env::consts::OS {
                "linux" => Self::Linux,
                "solaris" | "illumos" => Self::Solaris,
                "windows" => Self::Windows,
                "macos" => Self::Osx,
                _ => Self::Unknown,
            }
        }
        pub fn telemetry_name(self) -> &'static str {
            match self {
                Self::Linux => "linux",
                Self::Solaris => "solaris",
                Self::Windows => "windows",
                Self::Osx => "mac",
                Self::Unknown => "unknown",
            }
        }
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum UriError {
        InvalidSyntax,
        MissingProtocol,
        UnsupportedProtocol,
    }
    pub fn validate_untrusted_uri(uri: &str) -> Result<&str, UriError> {
        let bytes = uri.as_bytes();
        if uri.chars().any(|ch| {
            ch.is_control()
                || ch.is_whitespace()
                || matches!(ch, '"' | '<' | '>' | '\\' | '^' | '`' | '{' | '|' | '}')
        }) || bytes.iter().enumerate().any(|(index, &byte)| {
            byte == b'%'
                && !bytes
                    .get(index + 1..index + 3)
                    .is_some_and(|escape| escape.iter().all(u8::is_ascii_hexdigit))
        }) {
            return Err(UriError::InvalidSyntax);
        }
        let (scheme, rest) = uri.split_once(':').ok_or(UriError::MissingProtocol)?;
        if rest.is_empty()
            || !scheme
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphabetic)
            || !scheme
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'+' | b'-' | b'.'))
        {
            return Err(UriError::InvalidSyntax);
        }
        if scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https") {
            Ok(uri)
        } else {
            Err(UriError::UnsupportedProtocol)
        }
    }

    pub fn find_next<'a, T>(collection: &'a [T], current: Option<&T>) -> Option<&'a T> {
        let position = current.and_then(|current| {
            collection
                .iter()
                .position(|item| std::ptr::eq(item, current))
        });
        position
            .and_then(|index| collection.get(index + 1))
            .or_else(|| collection.first())
    }
    pub fn find_previous<'a, T>(collection: &'a [T], current: Option<&T>) -> Option<&'a T> {
        let position = current.and_then(|current| {
            collection
                .iter()
                .position(|item| std::ptr::eq(item, current))
        });
        position
            .and_then(|index| index.checked_sub(1))
            .and_then(|index| collection.get(index))
            .or_else(|| collection.last())
    }
    pub fn map_values<K: Eq + Hash + Clone, V, U>(
        source: &HashMap<K, V>,
        mut map: impl FnMut(&V) -> U,
    ) -> HashMap<K, U> {
        source
            .iter()
            .map(|(key, value)| (key.clone(), map(value)))
            .collect()
    }
    pub fn all_except<T: Eq + Hash>(values: impl IntoIterator<Item = T>, omit: &T) -> HashSet<T> {
        values.into_iter().filter(|value| value != omit).collect()
    }
    pub fn if_else<T>(
        value: Option<T>,
        on_some: impl FnOnce(&T),
        on_none: impl FnOnce(),
    ) -> Option<T> {
        if let Some(value) = &value {
            on_some(value);
        } else {
            on_none();
        }
        value
    }
    pub fn describe_error(error: &dyn std::error::Error) -> String {
        let mut cause = error;
        for _ in 0..128 {
            let Some(next) = cause.source() else {
                break;
            };
            cause = next;
        }
        cause.to_string()
    }
    pub fn get_random<T>(values: &[T], random_index: impl FnOnce(usize) -> usize) -> Option<&T> {
        if values.is_empty() {
            return None;
        }
        values.get(random_index(values.len()))
    }
    pub fn shuffle<T>(values: &mut [T], mut random_index: impl FnMut(usize) -> usize) -> bool {
        for size in (2..=values.len()).rev() {
            let index = random_index(size);
            if index >= size {
                return false;
            }
            values.swap(size - 1, index);
        }
        true
    }
    pub fn offset_by_codepoints(input: &[u16], start: usize, offset: i32) -> usize {
        let mut position = start.min(input.len());
        let high = |unit| (0xd800..=0xdbff).contains(&unit);
        let low = |unit| (0xdc00..=0xdfff).contains(&unit);
        if offset >= 0 {
            for _ in 0..offset {
                let Some(&unit) = input.get(position) else {
                    break;
                };
                position += 1;
                if high(unit) && input.get(position).copied().is_some_and(low) {
                    position += 1;
                }
            }
        } else {
            for _ in 0..offset.unsigned_abs() {
                if position == 0 {
                    break;
                }
                position -= 1;
                if low(input[position]) && position > 0 && high(input[position - 1]) {
                    position -= 1;
                }
            }
        }
        position
    }
    pub fn sanitize_name(value: &str, allowed: impl Fn(char) -> bool) -> String {
        value
            .to_lowercase()
            .chars()
            .map(|ch| if allowed(ch) { ch } else { '_' })
            .collect()
    }
    pub fn escape_controls(value: &str) -> String {
        use std::fmt::Write as _;
        let mut result = String::with_capacity(value.len());
        for ch in value.chars() {
            result.push_str(match ch {
                '\x07' => "\\a",
                '\x08' => "\\b",
                '\t' => "\\t",
                '\n' => "\\n",
                '\x0b' => "\\v",
                '\x0c' => "\\f",
                '\r' => "\\r",
                '\\' => "\\\\",
                '\0'..='\x1f' | '\x7f'..='\u{009f}' => {
                    let _ = write!(result, "\\x{:02X}", u32::from(ch));
                    continue;
                }
                _ => {
                    result.push(ch);
                    continue;
                }
            });
        }
        result
    }
    #[derive(Clone, Debug, Eq, PartialEq)]
    pub enum FixedSizeError<T> {
        TooShort,
        TooLong(Vec<T>),
    }
    pub fn fixed_size<T>(
        values: impl IntoIterator<Item = T>,
        size: usize,
    ) -> Result<Vec<T>, FixedSizeError<T>> {
        let mut values = values.into_iter();
        let result: Vec<_> = values.by_ref().take(size).collect();
        if result.len() < size {
            Err(FixedSizeError::TooShort)
        } else if values.next().is_some() {
            Err(FixedSizeError::TooLong(result))
        } else {
            Ok(result)
        }
    }
    pub fn memoize<K: Clone + Eq + Hash, V: Clone>(
        mut compute: impl FnMut(&K) -> V,
    ) -> impl FnMut(K) -> V {
        let mut values = HashMap::new();
        move |key| values.entry(key).or_insert_with_key(&mut compute).clone()
    }
    pub fn index_lookup<T: PartialEq>(values: &[T], key: &T) -> Option<usize> {
        if values.len() < 8 {
            values.iter().position(|value| value == key)
        } else {
            values.iter().rposition(|value| value == key)
        }
    }
    pub fn identity_index_lookup<T>(values: &[Arc<T>], key: &Arc<T>) -> Option<usize> {
        if values.len() < 8 {
            values.iter().position(|value| Arc::ptr_eq(value, key))
        } else {
            values.iter().rposition(|value| Arc::ptr_eq(value, key))
        }
    }
    pub fn copy_and_add<T: Clone>(values: &[T], extra: impl IntoIterator<Item = T>) -> Vec<T> {
        values.iter().cloned().chain(extra).collect()
    }
    pub fn copy_and_put<K: Clone + Eq + Hash, V: Clone>(
        values: &HashMap<K, V>,
        key: K,
        value: V,
    ) -> HashMap<K, V> {
        let mut result = values.clone();
        result.insert(key, value);
        result
    }
    pub fn join<T>(values: impl IntoIterator<Item = impl IntoIterator<Item = T>>) -> Vec<T> {
        values.into_iter().flatten().collect()
    }
    pub fn safe_move_file(from: &Path, to: &Path) -> bool {
        (0..10).any(|_| fs::rename(from, to).is_ok() && to.is_file())
    }
    pub fn safe_replace_or_move_file(
        target: &Path,
        new: &Path,
        backup: &Path,
        no_rollback: bool,
    ) -> bool {
        if target == new || target == backup || new == backup {
            return false;
        }
        let backed_up = target.exists();
        if backed_up && !safe_move_file(target, backup) {
            return false;
        }
        if safe_move_file(new, target) {
            return true;
        }
        if !no_rollback && backed_up {
            safe_move_file(backup, target);
        }
        no_rollback
    }
    pub fn copy_between_dirs(source: &Path, target: &Path, file: &Path) -> io::Result<()> {
        let relative = file
            .strip_prefix(source)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "source escaped root"))?;
        let parts: Vec<_> = relative
            .components()
            .map(|part| match part {
                std::path::Component::Normal(name) => name.to_str(),
                _ => None,
            })
            .collect::<Option<_>>()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid source path"))?;
        let source = super::super::filesystem::resolve_path(source, &parts)?;
        let destination = super::super::filesystem::resolve_path(target, &parts)?;
        let mut from = fs::File::open(source)?;
        let mut to = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(destination)?;
        io::copy(&mut from, &mut to)?;
        Ok(())
    }
    pub fn sequence<T, E>(values: impl IntoIterator<Item = Result<T, E>>) -> Result<Vec<T>, E> {
        values.into_iter().collect()
    }
    pub fn sequence_fail_fast<T: Send + 'static, E: Send + 'static>(
        input: Vec<mpsc::Receiver<Result<T, E>>>,
        cancel: impl FnOnce() + Send + 'static,
    ) -> mpsc::Receiver<Result<Vec<T>, E>> {
        let length = input.len();
        let (send, result) = mpsc::channel();
        let (completed, receive) = mpsc::channel();
        for (index, receiver) in input.into_iter().enumerate() {
            let completed = completed.clone();
            thread::spawn(move || {
                if let Ok(value) = receiver.recv() {
                    let _ = completed.send((index, value));
                }
            });
        }
        drop(completed);
        thread::spawn(move || {
            let mut values: Vec<_> = (0..length).map(|_| None).collect();
            for (index, value) in receive {
                match value {
                    Ok(value) => values[index] = Some(value),
                    Err(error) => {
                        let _ = send.send(Err(error));
                        cancel();
                        return;
                    }
                }
            }
            if let Some(values) = values.into_iter().collect() {
                let _ = send.send(Ok(values));
            }
        });
        result
    }
    pub fn block_until_done<T>(task: impl FnOnce(Dispatch) -> T, done: impl Fn(&T) -> bool) -> T {
        let pending = Arc::new(Mutex::new(VecDeque::<Task>::new()));
        let commands = Arc::clone(&pending);
        let owner = thread::current();
        let result = task(Arc::new(move |command| {
            commands
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push_back(command);
            owner.unpark();
            Ok(())
        }));
        while !done(&result) {
            let next = pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .pop_front();
            if let Some(next) = next {
                next();
            } else {
                thread::park_timeout(std::time::Duration::from_millis(100));
            }
        }
        result
    }
}
