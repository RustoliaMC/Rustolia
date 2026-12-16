use super::Key;
use crate::canvas_vendor_api::datafixers::DataError;
use sha2::{Digest, Sha256};
use std::fmt;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Read, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

fn parent_dir(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn temporary_sibling(path: &Path) -> io::Result<tempfile::NamedTempFile> {
    if path.file_name().is_none() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut builder = tempfile::Builder::new();
    builder.prefix(".paper-").suffix(".tmp");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o666));
    }
    builder.tempfile_in(parent_dir(path))
}

pub fn atomic_write(
    path: &Path,
    operation: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    let mut temporary = temporary_sibling(path)?;
    operation(temporary.as_file_mut())?;
    temporary.flush()?;
    temporary.as_file().sync_all()?;
    atomic_move(&temporary.into_temp_path(), path, true)
}

pub fn atomic_write_bytes(path: &Path, bytes: &[u8]) -> io::Result<()> {
    atomic_write(path, |output| output.write_all(bytes))
}

/// The callback creates the staged file at the supplied sibling path.
pub fn atomic_write_path(
    path: &Path,
    operation: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let temporary = temporary_sibling(path)?.into_temp_path();
    fs::remove_file(&temporary)?;
    operation(&temporary)?;
    let file = File::options()
        .write(true)
        .open(&temporary)
        .or_else(|_| File::open(&temporary))?;
    file.sync_all()?;
    drop(file);
    atomic_move(&temporary, path, true)
}

/// Attempts an atomic rename first and retries access-denied errors like Paper.
pub fn atomic_move(from: &Path, to: &Path, replace: bool) -> io::Result<()> {
    let first = match move_with_fallback(from, to, replace) {
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => error,
        result => return result,
    };
    for millis in [10, 20] {
        std::thread::sleep(Duration::from_millis(millis));
        match move_with_fallback(from, to, replace) {
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {}
            result => return result,
        }
    }
    Err(first)
}

fn move_with_fallback(from: &Path, to: &Path, replace: bool) -> io::Result<()> {
    match rename(from, to, replace) {
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::CrossesDevices | io::ErrorKind::Unsupported
            ) =>
        {
            move_by_copy(from, to, replace)
        }
        result => result,
    }
}

fn rename(from: &Path, to: &Path, replace: bool) -> io::Result<()> {
    if replace {
        return fs::rename(from, to);
    }
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        use nix::errno::Errno;
        use nix::fcntl::{AT_FDCWD, RenameFlags, renameat2};
        match renameat2(AT_FDCWD, from, AT_FDCWD, to, RenameFlags::RENAME_NOREPLACE) {
            Err(Errno::EINVAL | Errno::ENOSYS | Errno::EOPNOTSUPP) => {}
            result => return result.map_err(|error| io::Error::from_raw_os_error(error as i32)),
        }
    }
    if fs::symlink_metadata(from)?.is_dir() {
        if to.symlink_metadata().is_ok() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        return fs::rename(from, to);
    }
    fs::hard_link(from, to)?;
    remove_after_move(from, to, false)
}

fn remove_after_move(from: &Path, to: &Path, directory: bool) -> io::Result<()> {
    let remove = |path: &Path| {
        if directory {
            fs::remove_dir(path)
        } else {
            fs::remove_file(path)
        }
    };
    remove(from).inspect_err(|_| {
        let _ = remove(to);
    })
}

fn move_by_copy(from: &Path, to: &Path, replace: bool) -> io::Result<()> {
    let metadata = from.symlink_metadata()?;
    let staging = tempfile::tempdir_in(parent_dir(to))?;
    let staged = staging.path().join("entry");
    if metadata.is_file() {
        let mut file = File::create_new(&staged)?;
        io::copy(&mut File::open(from)?, &mut file)?;
        let times = fs::FileTimes::new()
            .set_accessed(metadata.accessed()?)
            .set_modified(metadata.modified()?);
        file.set_times(times)?;
        file.set_permissions(metadata.permissions())?;
        file.sync_all()?;
    } else if metadata.is_dir() {
        if fs::read_dir(from)?.next().transpose()?.is_some() {
            return Err(io::ErrorKind::DirectoryNotEmpty.into());
        }
        fs::create_dir(&staged)?;
        fs::set_permissions(&staged, metadata.permissions())?;
    } else {
        copy_symlink(from, &staged)?;
    }
    rename(&staged, to, replace)?;
    remove_after_move(from, to, metadata.is_dir())
}

fn copy_symlink(from: &Path, to: &Path) -> io::Result<()> {
    let target = fs::read_link(from)?;
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, to)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::{FileTypeExt, symlink_dir, symlink_file};
        if from.symlink_metadata()?.file_type().is_symlink_dir() {
            symlink_dir(target, to)
        } else {
            symlink_file(target, to)
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (target, to);
        Err(io::ErrorKind::Unsupported.into())
    }
}

pub fn paper_cache_dir(root: &Path) -> io::Result<PathBuf> {
    let cache = root.join(".paper");
    if !cache.exists() {
        fs::create_dir_all(&cache)
            .map_err(|error| io_context("Error creating .paper cache dir", error))?;
    }
    if !cache.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            ".paper cache dir is not a directory",
        ));
    }
    Ok(cache)
}

pub fn paper_cache_path(root: &Path, child: &Path) -> io::Result<PathBuf> {
    let cache = paper_cache_dir(root)?;
    if child.as_os_str().is_empty() {
        Ok(cache)
    } else {
        Ok(cache.join(child))
    }
}

pub fn migrate_cache(root: &Path, old_name: &Path, new_name: &Path) -> io::Result<PathBuf> {
    let source = root.join(old_name);
    let dest = paper_cache_path(root, new_name)?;
    if source.is_file() {
        if dest.exists() {
            if let Err(error) = fs::remove_file(&source)
                && error.kind() != io::ErrorKind::NotFound
            {
                eprintln!("Error deleting file: {}: {error}", source.display());
            }
        } else if let Err(error) = move_with_fallback(&source, &dest, false) {
            eprintln!("Error moving file: {}: {error}", source.display());
        }
    }
    Ok(dest)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CountKind {
    Empty,
    Primitive,
    List,
    Map,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CountValue {
    pub kind: CountKind,
    pub depth: usize,
}

impl CountValue {
    pub const EMPTY: Self = Self {
        kind: CountKind::Empty,
        depth: 0,
    };
    pub const PRIMITIVE: Self = Self {
        kind: CountKind::Primitive,
        depth: 0,
    };

    pub const fn depth(self) -> usize {
        self.depth
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CountError {
    Depth { maximum: usize },
    DepthExceeded { depth: usize, maximum: usize },
    InvalidContainer,
    PrimitivePrefix { partial: CountValue },
}

impl fmt::Display for CountError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Depth { maximum } => write!(f, "NBT depth exceeded (maximum {maximum})"),
            Self::DepthExceeded { depth, maximum } => {
                write!(f, "NBT depth exceeded: {depth} > {maximum}")
            }
            Self::InvalidContainer => f.write_str("expected a list or map container"),
            Self::PrimitivePrefix { .. } => f.write_str("cannot append to a nonempty prefix"),
        }
    }
}

impl std::error::Error for CountError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CountUnsupported;

impl fmt::Display for CountUnsupported {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CountingOps does not retain input values")
    }
}

impl std::error::Error for CountUnsupported {}

pub struct CountingOps {
    pub max_depth: usize,
}

impl Default for CountingOps {
    fn default() -> Self {
        Self::INSTANCE
    }
}

impl fmt::Display for CountingOps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Counting")
    }
}

impl CountingOps {
    pub const INSTANCE: Self = Self::new(crate::nbt::MAX_DEPTH);

    pub const fn new(max_depth: usize) -> Self {
        Self { max_depth }
    }

    pub const fn empty(&self) -> CountValue {
        CountValue::EMPTY
    }

    pub fn empty_map(&self) -> Result<CountValue, CountError> {
        self.create_map([])
    }

    pub fn empty_list(&self) -> Result<CountValue, CountError> {
        self.create_list([])
    }

    pub fn create_numeric<N>(&self, _value: N) -> CountValue {
        CountValue::PRIMITIVE
    }

    pub fn create_byte(&self, value: i8) -> CountValue {
        self.create_numeric(value)
    }

    pub fn create_short(&self, value: i16) -> CountValue {
        self.create_numeric(value)
    }

    pub fn create_int(&self, value: i32) -> CountValue {
        self.create_numeric(value)
    }

    pub fn create_long(&self, value: i64) -> CountValue {
        self.create_numeric(value)
    }

    pub fn create_float(&self, value: f32) -> CountValue {
        self.create_numeric(value)
    }

    pub fn create_double(&self, value: f64) -> CountValue {
        self.create_numeric(value)
    }

    pub fn create_string(&self, _value: &str) -> CountValue {
        CountValue::PRIMITIVE
    }

    pub fn create_boolean(&self, _value: bool) -> CountValue {
        CountValue::PRIMITIVE
    }

    pub fn create_byte_list(&self, _values: &[u8]) -> CountValue {
        CountValue::PRIMITIVE
    }

    pub fn create_int_list(&self, _values: impl IntoIterator<Item = i32>) -> CountValue {
        CountValue::PRIMITIVE
    }

    pub fn create_long_list(&self, _values: impl IntoIterator<Item = i64>) -> CountValue {
        CountValue::PRIMITIVE
    }

    pub fn convert_to<T>(&self, _input: CountValue) -> Result<T, CountUnsupported> {
        Err(CountUnsupported)
    }

    pub fn get_number_value(&self, input: CountValue) -> Result<f64, CountUnsupported> {
        self.convert_to(input)
    }

    pub fn get_string_value(&self, input: CountValue) -> Result<String, CountUnsupported> {
        self.convert_to(input)
    }

    pub fn get_boolean_value(&self, input: CountValue) -> Result<bool, CountUnsupported> {
        self.convert_to(input)
    }

    pub fn get_map_values(
        &self,
        input: CountValue,
    ) -> Result<Vec<(CountValue, CountValue)>, CountUnsupported> {
        self.convert_to(input)
    }

    pub fn get_stream(&self, input: CountValue) -> Result<Vec<CountValue>, CountUnsupported> {
        self.convert_to(input)
    }

    pub const fn remove(&self, input: CountValue, _key: &str) -> CountValue {
        input
    }

    pub const fn compress_maps(&self) -> bool {
        false
    }

    pub fn create_list(
        &self,
        values: impl IntoIterator<Item = CountValue>,
    ) -> Result<CountValue, CountError> {
        self.merge_to_list(self.empty(), values)
    }

    pub fn create_map(
        &self,
        entries: impl IntoIterator<Item = (CountValue, CountValue)>,
    ) -> Result<CountValue, CountError> {
        self.merge_to_map(self.empty(), entries)
    }

    pub fn merge_to_list(
        &self,
        prefix: CountValue,
        values: impl IntoIterator<Item = CountValue>,
    ) -> Result<CountValue, CountError> {
        self.merge_values(CountKind::List, prefix, values)
    }

    pub fn merge_to_map(
        &self,
        prefix: CountValue,
        entries: impl IntoIterator<Item = (CountValue, CountValue)>,
    ) -> Result<CountValue, CountError> {
        self.merge_values(
            CountKind::Map,
            prefix,
            entries.into_iter().map(|(_, value)| value),
        )
    }

    pub fn merge_to_primitive(
        &self,
        prefix: CountValue,
        value: CountValue,
    ) -> Result<CountValue, CountError> {
        if prefix == CountValue::EMPTY {
            Ok(value)
        } else {
            Err(CountError::PrimitivePrefix { partial: value })
        }
    }

    /// Like the Java record builder, map callers provide values only.
    pub fn merge(
        &self,
        kind: CountKind,
        prefix: CountValue,
        values: impl IntoIterator<Item = CountValue>,
    ) -> Result<CountValue, CountError> {
        if !matches!(kind, CountKind::List | CountKind::Map) {
            return Err(CountError::InvalidContainer);
        }
        self.merge_values(kind, prefix, values)
            .map_err(|error| match error {
                CountError::DepthExceeded { maximum, .. } => CountError::Depth { maximum },
                _ => error,
            })
    }

    fn merge_values(
        &self,
        kind: CountKind,
        prefix: CountValue,
        values: impl IntoIterator<Item = CountValue>,
    ) -> Result<CountValue, CountError> {
        let max_child = values
            .into_iter()
            .fold(0, |depth, value| depth.max(value.depth));
        self.container(kind, prefix, max_child)
    }

    fn container(
        &self,
        kind: CountKind,
        prefix: CountValue,
        max_child: usize,
    ) -> Result<CountValue, CountError> {
        let prefix_child = match prefix.kind {
            CountKind::Empty => 0,
            prefix_kind if prefix_kind == kind => prefix.depth.saturating_sub(1),
            _ => prefix.depth,
        };
        let depth = max_child
            .max(prefix_child)
            .checked_add(1)
            .ok_or(CountError::Depth {
                maximum: self.max_depth,
            })?;
        if depth > self.max_depth {
            Err(CountError::DepthExceeded {
                depth,
                maximum: self.max_depth,
            })
        } else {
            Ok(CountValue { kind, depth })
        }
    }

    pub fn list_builder(&self) -> CountBuilder<'_> {
        CountBuilder::new(self, CountKind::List)
    }

    pub fn map_builder(&self) -> CountBuilder<'_> {
        CountBuilder::new(self, CountKind::Map)
    }
}

pub struct CountBuilder<'a> {
    ops: &'a CountingOps,
    kind: CountKind,
    max_child: Option<usize>,
    message: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CountBuildError {
    Count(CountError),
    Input(DataError<CountValue>),
}

impl fmt::Display for CountBuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Count(error) => fmt::Display::fmt(error, f),
            Self::Input(error) => f.write_str(&error.message),
        }
    }
}

impl std::error::Error for CountBuildError {}

impl<'a> CountBuilder<'a> {
    fn new(ops: &'a CountingOps, kind: CountKind) -> Self {
        Self {
            ops,
            kind,
            max_child: Some(0),
            message: None,
        }
    }

    pub fn ops(&self) -> &'a CountingOps {
        self.ops
    }

    pub fn add(&mut self, value: CountValue) -> &mut Self {
        if let Some(depth) = &mut self.max_child {
            *depth = (*depth).max(value.depth);
        }
        self
    }

    pub fn add_entry(&mut self, _key: CountValue, value: CountValue) -> &mut Self {
        self.add(value)
    }

    pub fn add_result(&mut self, value: Result<CountValue, DataError<CountValue>>) -> &mut Self {
        match value {
            Ok(value) => self.add(value),
            Err(error) => {
                if let Some(value) = error.partial {
                    self.add(value);
                } else {
                    self.max_child = None;
                }
                self.record_error(error.message);
                self
            }
        }
    }

    pub fn add_entry_results(
        &mut self,
        key: Result<CountValue, DataError<CountValue>>,
        value: Result<CountValue, DataError<CountValue>>,
    ) -> &mut Self {
        // AbstractUniversalBuilder first pairs key and value, then applies the
        // pair to the accumulator. Key depth does not affect the result.
        let (key, key_message) = count_parts(key);
        let (value, value_message) = count_parts(value);
        if let Some(value) = key.and(value) {
            self.add(value);
        } else {
            self.max_child = None;
        }
        for message in [value_message, key_message].into_iter().flatten() {
            self.append_error(message);
        }
        self
    }

    pub fn with_errors_from<T>(&mut self, result: Result<T, DataError<T>>) -> &mut Self {
        if self.max_child.is_some()
            && let Err(error) = result
        {
            if error.partial.is_none() {
                self.max_child = None;
            }
            self.append_error(error.message);
        }
        self
    }

    pub fn map_error(&mut self, map: impl FnOnce(String) -> String) -> &mut Self {
        self.message = self.message.take().map(map);
        self
    }

    fn record_error(&mut self, message: String) {
        self.message = Some(match self.message.take() {
            Some(previous) => format!("{message}; {previous}"),
            None => message,
        });
    }

    fn append_error(&mut self, message: String) {
        if let Some(previous) = &mut self.message {
            previous.push_str("; ");
            previous.push_str(&message);
        } else {
            self.message = Some(message);
        }
    }

    pub fn build(&mut self, prefix: CountValue) -> Result<CountValue, CountBuildError> {
        let value = self
            .max_child
            .map(|depth| self.ops.container(self.kind, prefix, depth))
            .transpose()
            .map_err(CountBuildError::Count)?;
        self.max_child = Some(0);
        match self.message.take() {
            Some(message) => Err(CountBuildError::Input(DataError {
                message,
                partial: value,
            })),
            None => Ok(value.expect("a builder without errors has a depth")),
        }
    }
}

fn count_parts(
    result: Result<CountValue, DataError<CountValue>>,
) -> (Option<CountValue>, Option<String>) {
    match result {
        Ok(value) => (Some(value), None),
        Err(error) => (error.partial, Some(error.message)),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Holder<R, T> {
    Reference { key: Key, handle: R },
    Direct(T),
}

impl<R, T> Holder<R, T> {
    pub fn key(&self) -> Option<&Key> {
        match self {
            Self::Reference { key, .. } => Some(key),
            Self::Direct(_) => None,
        }
    }
    pub fn as_serialized<D>(&self, encode_inline: impl FnOnce(&T) -> D) -> HolderSerialization<D> {
        match self {
            Self::Reference { key, .. } => HolderSerialization::Key(key.clone()),
            Self::Direct(value) => HolderSerialization::Inline(encode_inline(value)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HolderSerialization<T> {
    Key(Key),
    Inline(T),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OldEnumHolderable<H> {
    pub holder: H,
    pub name: String,
    pub ordinal: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScoreboardFormat<C, S> {
    Blank,
    Fixed(C),
    Styled(S),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriState {
    True,
    False,
    NotSet,
}

impl TriState {
    pub fn decode(value: &str) -> Option<Self> {
        match value {
            "TRUE" => Some(Self::True),
            "FALSE" => Some(Self::False),
            "NOT_SET" => Some(Self::NotSet),
            _ => None,
        }
    }
}

pub struct Converter<M, A, To, From> {
    to: To,
    from: From,
    types: std::marker::PhantomData<fn(M) -> A>,
}

impl<M, A, To: Fn(A) -> M, From: Fn(M) -> A> Converter<M, A, To, From> {
    pub fn new(to: To, from: From) -> Self {
        Self {
            to,
            from,
            types: std::marker::PhantomData,
        }
    }

    pub fn to_vanilla(&self, value: A) -> M {
        (self.to)(value)
    }
    pub fn from_vanilla(&self, value: M) -> A {
        (self.from)(value)
    }

    pub fn list_to_vanilla(&self, values: impl IntoIterator<Item = A>) -> Vec<M> {
        values.into_iter().map(&self.to).collect()
    }
    pub fn list_from_vanilla(&self, values: impl IntoIterator<Item = M>) -> Vec<A> {
        values.into_iter().map(&self.from).collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScalingDecision {
    Queue,
    StartWorker,
    Requeue,
    Reject,
}

pub fn scaling_decision(
    idle_workers: usize,
    active_workers: usize,
    max_workers: usize,
    has_capacity: bool,
    shutdown: bool,
) -> ScalingDecision {
    if shutdown {
        return ScalingDecision::Reject;
    }
    if idle_workers > 0 && has_capacity {
        ScalingDecision::Queue
    } else if active_workers < max_workers {
        ScalingDecision::StartWorker
    } else if has_capacity {
        ScalingDecision::Requeue
    } else {
        ScalingDecision::Reject
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServerStopRejectedExecution;

impl std::fmt::Display for ServerStopRejectedExecution {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("server is stopping")
    }
}
impl std::error::Error for ServerStopRejectedExecution {}

#[derive(Debug, Default)]
pub struct ServerStopRejectedExecutionException {
    message: Option<String>,
    cause: Option<Box<dyn std::error::Error + Send + Sync>>,
}

impl ServerStopRejectedExecutionException {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_message(message: impl Into<String>) -> Self {
        Self::from_parts(Some(message.into()), None)
    }

    pub fn with_message_and_cause(
        message: impl Into<String>,
        cause: impl std::error::Error + Send + Sync + 'static,
    ) -> Self {
        Self::from_parts(Some(message.into()), Some(Box::new(cause)))
    }

    pub fn from_parts(
        message: Option<String>,
        cause: Option<Box<dyn std::error::Error + Send + Sync>>,
    ) -> Self {
        Self { message, cause }
    }

    pub fn with_cause<E: std::error::Error + Send + Sync + 'static>(cause: E) -> Self {
        let message = cause.to_string();
        let kind = std::any::type_name::<E>();
        let message = if message.is_empty() {
            kind.to_owned()
        } else {
            format!("{kind}: {message}")
        };
        Self::with_message_and_cause(message, cause)
    }

    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }
}

impl fmt::Display for ServerStopRejectedExecutionException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message().unwrap_or_default())
    }
}

impl std::error::Error for ServerStopRejectedExecutionException {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.cause.as_deref().map(|cause| cause as _)
    }
}

#[derive(Debug)]
struct IoContext {
    message: String,
    cause: io::Error,
}

impl fmt::Display for IoContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for IoContext {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.cause)
    }
}

fn io_context(message: impl Into<String>, cause: io::Error) -> io::Error {
    io::Error::new(
        cause.kind(),
        IoContext {
            message: message.into(),
            cause,
        },
    )
}

static NEXT_WORKER: AtomicU64 = AtomicU64::new(1);
pub fn server_worker(
    pool: &str,
    run: impl FnOnce() + Send + 'static,
) -> io::Result<std::thread::JoinHandle<()>> {
    let ordinal = NEXT_WORKER.fetch_add(1, Ordering::Relaxed);
    std::thread::Builder::new()
        .name(format!("Worker-{pool}-{ordinal}"))
        .spawn(run)
}

pub fn is_root_or_admin(uid: Option<u32>, windows_groups: Option<&[&str]>) -> bool {
    windows_groups.map_or(uid == Some(0), |groups| groups.contains(&"S-1-16-12288"))
}

pub fn first_plugin_caller<F, Plugin>(
    frames: impl IntoIterator<Item = F>,
    identify: impl FnMut(F) -> Option<Plugin>,
) -> Option<Plugin> {
    frames.into_iter().find_map(identify)
}

pub fn trace_current_thread(reason: &str) -> String {
    format!("{reason}\n{}", std::backtrace::Backtrace::force_capture())
}

pub fn sha256_file(path: &Path) -> io::Result<String> {
    if !path.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("'{}' is not a regular file!", path.display()),
        ));
    }
    File::open(path)
        .and_then(sha256_digest)
        .map(|digest| digest_hex(digest, true))
        .map_err(|error| {
            io_context(
                format!("Failed to take hash of file '{}'", path.display()),
                error,
            )
        })
}

/// Paper's InputStream overload. The reader is dropped on success or error.
pub fn sha256_stream(source: impl Read) -> io::Result<String> {
    sha256_digest(source)
        .map(|digest| digest_hex(digest, true))
        .map_err(|error| io_context("Failed to take hash of InputStream", error))
}

/// The existing Rust stream helper returns lowercase hex.
pub fn sha256(source: impl Read) -> io::Result<String> {
    sha256_digest(source).map(|digest| digest_hex(digest, false))
}

fn digest_hex(digest: [u8; 32], uppercase: bool) -> String {
    let digits = if uppercase {
        b"0123456789ABCDEF"
    } else {
        b"0123456789abcdef"
    };
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push(char::from(digits[usize::from(byte >> 4)]));
        hex.push(char::from(digits[usize::from(byte & 15)]));
    }
    hex
}

fn sha256_digest(mut source: impl Read) -> io::Result<[u8; 32]> {
    let mut state = Sha256::new();
    let mut block = [0; 8192];
    loop {
        match source.read(&mut block) {
            Ok(0) => return Ok(state.finalize().into()),
            Ok(count) => state.update(&block[..count]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonObjectWrapper<T>(pub T);

impl<T> JsonObjectWrapper<T> {
    pub fn from_fields<E>(
        fields: &std::collections::BTreeMap<String, String>,
        decode_object: impl FnOnce(&str) -> Result<T, E>,
    ) -> Result<Option<Self>, E> {
        fields
            .get("value")
            .map(|value| decode_object(value).map(Self))
            .transpose()
    }

    pub fn fields(
        &self,
        encode: impl FnOnce(&T) -> String,
    ) -> std::collections::BTreeMap<String, String> {
        std::collections::BTreeMap::from([("value".into(), encode(&self.0))])
    }
}

#[derive(Debug, Clone)]
pub struct JsonNumber(String);

impl JsonNumber {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl PartialEq for JsonNumber {
    fn eq(&self, other: &Self) -> bool {
        // Gson's parsed numbers compare by double value.
        let as_double = |number: &Self| number.0.parse::<f64>().expect("validated JSON number");
        as_double(self) == as_double(other)
    }
}

impl Eq for JsonNumber {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct JsonString(JsonStringRepr);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum JsonStringRepr {
    Utf8(String),
    UnpairedUtf16(Vec<u16>),
}

impl JsonString {
    pub fn as_str(&self) -> Option<&str> {
        match &self.0 {
            JsonStringRepr::Utf8(text) => Some(text),
            JsonStringRepr::UnpairedUtf16(_) => None,
        }
    }

    fn from_utf16(units: Vec<u16>) -> Self {
        match String::from_utf16(&units) {
            Ok(text) => Self(JsonStringRepr::Utf8(text)),
            Err(_) => Self(JsonStringRepr::UnpairedUtf16(units)),
        }
    }
}

impl From<String> for JsonString {
    fn from(text: String) -> Self {
        Self(JsonStringRepr::Utf8(text))
    }
}

impl From<&str> for JsonString {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsonElement {
    Null,
    Boolean(bool),
    Number(JsonNumber),
    String(JsonString),
    Array(Vec<Self>),
    Object(JsonObject),
}

#[derive(Debug, Clone, Default)]
pub struct JsonObject(Vec<(JsonString, JsonElement)>);

impl PartialEq for JsonObject {
    fn eq(&self, other: &Self) -> bool {
        self.0.len() == other.0.len() && {
            let members: std::collections::HashMap<_, _> =
                other.0.iter().map(|(key, value)| (key, value)).collect();
            self.0
                .iter()
                .all(|(key, value)| members.get(key) == Some(&value))
        }
    }
}

impl Eq for JsonObject {}

impl JsonObject {
    pub fn get(&self, name: &str) -> Option<&JsonElement> {
        self.0
            .iter()
            .find_map(|(key, value)| (key.as_str() == Some(name)).then_some(value))
    }

    pub fn iter(&self) -> impl Iterator<Item = (&JsonString, &JsonElement)> {
        self.0.iter().map(|(key, value)| (key, value))
    }
}

impl FromIterator<(JsonString, JsonElement)> for JsonObject {
    fn from_iter<T: IntoIterator<Item = (JsonString, JsonElement)>>(entries: T) -> Self {
        let mut object = Self::default();
        let mut positions = std::collections::HashMap::<JsonString, usize>::new();
        for (key, value) in entries {
            let position = positions.entry(key.clone()).or_insert(object.0.len());
            if *position == object.0.len() {
                object.0.push((key, value));
            } else {
                object.0[*position].1 = value;
            }
        }
        object
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsonWrapperError {
    MissingValue,
    ValueNotString,
    InvalidJson,
    NotObject,
}

impl fmt::Display for JsonWrapperError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::MissingValue => "missing configuration field 'value'",
            Self::ValueNotString => "configuration field 'value' must be a string",
            Self::InvalidJson => "invalid JSON",
            Self::NotObject => "JSON element is not an object",
        })
    }
}

impl std::error::Error for JsonWrapperError {}

impl JsonObjectWrapper<JsonObject> {
    pub fn from_element(element: JsonElement) -> Result<Self, JsonWrapperError> {
        match element {
            JsonElement::Object(object) => Ok(Self(object)),
            _ => Err(JsonWrapperError::NotObject),
        }
    }

    pub fn element(&self) -> &JsonObject {
        &self.0
    }

    pub fn parse(text: &str) -> Result<Self, JsonWrapperError> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut reader = JsonReader(text);
        reader.skip_trivia()?;
        if reader.take(")]}'\n") {
            reader.skip_trivia()?;
        }
        let element = if reader.0.is_empty() {
            JsonElement::Null
        } else {
            reader.value(0)?
        };
        if !matches!(element, JsonElement::Null) {
            reader.skip_trivia()?;
            if !reader.0.is_empty() {
                return Err(JsonWrapperError::InvalidJson);
            }
        }
        Self::from_element(element)
    }

    pub fn deserialize(
        fields: &std::collections::BTreeMap<String, serde_json::Value>,
    ) -> Result<Self, JsonWrapperError> {
        let value = fields.get("value").ok_or(JsonWrapperError::MissingValue)?;
        Self::parse(value.as_str().ok_or(JsonWrapperError::ValueNotString)?)
    }

    pub fn serialize(&self) -> std::collections::BTreeMap<String, String> {
        self.fields(|object| {
            let mut output = String::new();
            write_json_object(&mut output, object);
            output
        })
    }
}

struct JsonReader<'a>(&'a str);

impl<'a> JsonReader<'a> {
    fn take(&mut self, prefix: &str) -> bool {
        if let Some(rest) = self.0.strip_prefix(prefix) {
            self.0 = rest;
            true
        } else {
            false
        }
    }

    fn skip_trivia(&mut self) -> Result<(), JsonWrapperError> {
        loop {
            self.0 = self.0.trim_start_matches([' ', '\t', '\r', '\n']);
            if self.take("//") || self.take("#") {
                self.0 = self.0.find(['\r', '\n']).map_or("", |end| &self.0[end..]);
            } else if self.take("/*") {
                self.0 = self
                    .0
                    .split_once("*/")
                    .ok_or(JsonWrapperError::InvalidJson)?
                    .1;
            } else {
                return Ok(());
            }
        }
    }

    fn literal(&mut self) -> Result<&'a str, JsonWrapperError> {
        let end = self
            .0
            .find([
                '/', '\\', ';', '#', '=', '{', '}', '[', ']', ':', ',', ' ', '\t', '\x0c', '\r',
                '\n',
            ])
            .unwrap_or(self.0.len());
        if end == 0 {
            return Err(JsonWrapperError::InvalidJson);
        }
        let (literal, rest) = self.0.split_at(end);
        self.0 = rest;
        Ok(literal)
    }

    fn quoted(&mut self, quote: char) -> Result<JsonString, JsonWrapperError> {
        let mut input = self.0[1..].chars();
        let mut units = Vec::new();
        while let Some(ch) = input.next() {
            if ch == quote {
                self.0 = input.as_str();
                return Ok(JsonString::from_utf16(units));
            }
            if ch != '\\' {
                units.extend_from_slice(ch.encode_utf16(&mut [0; 2]));
                continue;
            }
            let escaped = match input.next() {
                Some('u') => {
                    let mut unit = 0_u16;
                    for _ in 0..4 {
                        let digit = input
                            .next()
                            .and_then(|ch| ch.to_digit(16))
                            .ok_or(JsonWrapperError::InvalidJson)?;
                        unit = (unit << 4) | digit as u16;
                    }
                    units.push(unit);
                    continue;
                }
                Some('t') => '\t',
                Some('b') => '\x08',
                Some('n' | '\n') => '\n',
                Some('r') => '\r',
                Some('f') => '\x0c',
                Some(ch @ ('\'' | '"' | '\\' | '/')) => ch,
                _ => return Err(JsonWrapperError::InvalidJson),
            };
            units.push(escaped as u16);
        }
        Err(JsonWrapperError::InvalidJson)
    }

    fn value(&mut self, depth: usize) -> Result<JsonElement, JsonWrapperError> {
        self.skip_trivia()?;
        match self.0.chars().next() {
            Some(quote @ ('"' | '\'')) => self.quoted(quote).map(JsonElement::String),
            Some('{' | '[') if depth >= 255 => Err(JsonWrapperError::InvalidJson),
            Some('{') => self.object(depth + 1).map(JsonElement::Object),
            Some('[') => self.array(depth + 1).map(JsonElement::Array),
            _ => {
                let value = self.literal()?;
                if value.eq_ignore_ascii_case("null") {
                    Ok(JsonElement::Null)
                } else if value.eq_ignore_ascii_case("true") {
                    Ok(JsonElement::Boolean(true))
                } else if value.eq_ignore_ascii_case("false") {
                    Ok(JsonElement::Boolean(false))
                } else if value.len() < 1024 && value.parse::<serde_json::Number>().is_ok() {
                    Ok(JsonElement::Number(JsonNumber(value.into())))
                } else {
                    Ok(JsonElement::String(value.into()))
                }
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<JsonObject, JsonWrapperError> {
        self.take("{");
        self.skip_trivia()?;
        let mut entries = Vec::new();
        if self.take("}") {
            return Ok(JsonObject::default());
        }
        loop {
            let key = match self.0.chars().next() {
                Some(quote @ ('"' | '\'')) => self.quoted(quote)?,
                _ => self.literal()?.into(),
            };
            self.skip_trivia()?;
            if self.take("=") {
                self.take(">");
            } else if !self.take(":") {
                return Err(JsonWrapperError::InvalidJson);
            }
            entries.push((key, self.value(depth)?));
            self.skip_trivia()?;
            if self.take("}") {
                return Ok(entries.into_iter().collect());
            }
            self.separator()?;
            self.skip_trivia()?;
        }
    }

    fn array(&mut self, depth: usize) -> Result<Vec<JsonElement>, JsonWrapperError> {
        self.take("[");
        self.skip_trivia()?;
        let mut values = Vec::new();
        if self.take("]") {
            return Ok(values);
        }
        loop {
            let value = if self.0.starts_with([']', ',', ';']) {
                JsonElement::Null
            } else {
                self.value(depth)?
            };
            values.push(value);
            self.skip_trivia()?;
            if self.take("]") {
                return Ok(values);
            }
            self.separator()?;
            self.skip_trivia()?;
        }
    }

    fn separator(&mut self) -> Result<(), JsonWrapperError> {
        if self.take(",") || self.take(";") {
            Ok(())
        } else {
            Err(JsonWrapperError::InvalidJson)
        }
    }
}

fn write_json_string(output: &mut String, value: &JsonString) {
    match &value.0 {
        JsonStringRepr::Utf8(text) => write_json_utf8(output, text),
        JsonStringRepr::UnpairedUtf16(units) => {
            output.push('"');
            for unit in units {
                write!(output, "\\u{unit:04x}").expect("writing to a string cannot fail");
            }
            output.push('"');
        }
    }
}

fn write_json_utf8(output: &mut String, value: &str) {
    let quoted = serde_json::to_string(value).expect("serializing a string cannot fail");
    for ch in quoted.chars() {
        match ch {
            '<' => output.push_str(r"\u003c"),
            '>' => output.push_str(r"\u003e"),
            '&' => output.push_str(r"\u0026"),
            '=' => output.push_str(r"\u003d"),
            '\'' => output.push_str(r"\u0027"),
            '\u{2028}' => output.push_str(r"\u2028"),
            '\u{2029}' => output.push_str(r"\u2029"),
            _ => output.push(ch),
        }
    }
}

fn write_json_object(output: &mut String, object: &JsonObject) {
    output.push('{');
    let mut members = object
        .iter()
        .filter(|(_, value)| !matches!(value, JsonElement::Null))
        .peekable();
    while let Some((key, value)) = members.next() {
        write_json_string(output, key);
        output.push(':');
        write_json_element(output, value);
        if members.peek().is_some() {
            output.push(',');
        }
    }
    output.push('}');
}

fn write_json_element(output: &mut String, value: &JsonElement) {
    match value {
        JsonElement::Null => output.push_str("null"),
        JsonElement::Boolean(value) => output.push_str(if *value { "true" } else { "false" }),
        JsonElement::Number(value) => output.push_str(value.as_str()),
        JsonElement::String(value) => write_json_string(output, value),
        JsonElement::Object(object) => write_json_object(output, object),
        JsonElement::Array(values) => {
            output.push('[');
            for (index, value) in values.iter().enumerate() {
                if index != 0 {
                    output.push(',');
                }
                write_json_element(output, value);
            }
            output.push(']');
        }
    }
}

impl<R, T> OldEnumHolderable<Holder<R, T>> {
    pub fn new(holder: Holder<R, T>, ordinal: u32) -> Option<Self> {
        let key = holder.key()?;
        let (namespace, path) = key.parts();
        let name = if namespace == "minecraft" {
            path.to_ascii_uppercase()
        } else {
            key.as_str().to_owned()
        };
        Some(Self {
            holder,
            name,
            ordinal,
        })
    }
}

pub trait Codec<A, M> {
    type Error;
    fn encode(&self, value: A) -> Result<M, Self::Error>;
    fn decode(&self, value: M) -> Result<A, Self::Error>;
}

pub struct CodecConverter<C>(pub C);

impl<C> CodecConverter<C> {
    pub fn validate<A, M>(&self, value: M) -> Result<(), C::Error>
    where
        C: Codec<A, M>,
    {
        self.0.decode(value).map(drop)
    }
}

pub fn optional_lenient<T, U, E>(
    value: Option<T>,
    convert: impl FnOnce(T) -> Result<U, E>,
) -> Option<U> {
    value.and_then(|value| convert(value).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error as _;

    #[test]
    fn atomic_files_stage_replace_and_clean_up_after_failures() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        atomic_write_bytes(&target, b"original").unwrap();
        let failure = atomic_write(&target, |file| {
            file.write_all(b"partial")?;
            Err(io::Error::other("write failed"))
        })
        .unwrap_err();
        assert_eq!(failure.to_string(), "write failed");
        assert_eq!(fs::read(&target).unwrap(), b"original");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);

        let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            atomic_write_path(&target, |path| {
                assert_eq!(path.parent(), Some(dir.path()));
                assert_ne!(path, target.as_path());
                let mut output = File::create_new(path)?;
                output.write_all(b"partial")?;
                panic!("writer panicked");
            })
        }));
        assert!(unwind.is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        assert_eq!(fs::read(&target).unwrap(), b"original");

        atomic_write_path(&target, |path| {
            assert_eq!(fs::read(&target)?, b"original");
            File::create_new(path)?.write_all(b"replacement")
        })
        .unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"replacement");
        let source = dir.path().join("source");
        fs::write(&source, b"fallback").unwrap();
        assert_eq!(
            atomic_move(&source, &target, false).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(
            move_by_copy(&source, &target, false).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&target).unwrap(), b"replacement");
        move_by_copy(&source, &target, true).unwrap();
        assert!(!source.exists());
        assert_eq!(fs::read(&target).unwrap(), b"fallback");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn counting_ops_measures_depth_and_ignores_map_keys_and_primitive_payloads() {
        let ops = CountingOps::new(2);
        assert_eq!(CountingOps::default().max_depth, 512);
        assert_eq!(ops.to_string(), "Counting");
        let primitive = CountValue::PRIMITIVE;
        assert_eq!(ops.create_numeric(i64::MIN), primitive);
        assert_eq!(ops.create_numeric(f64::NAN), primitive);
        assert_eq!(ops.create_string(""), primitive);
        assert_eq!(ops.create_boolean(false), primitive);
        assert_eq!(ops.create_byte_list(&[1, 2, 3]), primitive);
        assert_eq!(
            ops.create_int_list(std::iter::repeat_with(|| panic!())),
            primitive
        );
        assert_eq!(
            ops.create_long_list(std::iter::repeat_with(|| panic!())),
            primitive
        );
        let empty = ops.empty();
        assert_eq!(empty.depth(), 0);
        assert_eq!(ops.empty_list().unwrap().depth(), 1);
        assert_eq!(ops.empty_map().unwrap().depth(), 1);

        let list = ops.create_list([primitive, empty, primitive]).unwrap();
        let map = ops.create_map([(primitive, list)]).unwrap();
        assert_eq!(map.depth(), 2);
        assert_eq!(ops.merge_to_map(map, [(map, primitive)]), Ok(map));
        assert_eq!(ops.create_map([(map, primitive)]).unwrap().depth(), 1);
        assert_eq!(ops.merge_to_list(list, [primitive]), Ok(list));
        assert_eq!(
            ops.merge_to_list(ops.empty_map().unwrap(), [])
                .unwrap()
                .depth(),
            2
        );
        let error = ops.merge_to_list(map, []).unwrap_err();
        assert_eq!(
            error,
            CountError::DepthExceeded {
                depth: 3,
                maximum: 2
            }
        );
        assert_eq!(error.to_string(), "NBT depth exceeded: 3 > 2");
        assert!(matches!(
            CountingOps::new(0).empty_map(),
            Err(CountError::DepthExceeded {
                depth: 1,
                maximum: 0
            })
        ));
        assert_eq!(
            ops.merge_to_list(
                empty,
                [CountValue {
                    kind: CountKind::List,
                    depth: usize::MAX
                }]
            ),
            Err(CountError::Depth { maximum: 2 })
        );
        assert_eq!(ops.merge_to_primitive(empty, primitive), Ok(primitive));
        assert_eq!(
            ops.merge_to_primitive(list, primitive),
            Err(CountError::PrimitivePrefix { partial: primitive })
        );
        assert_eq!(ops.remove(map, "key"), map);
        assert_eq!(ops.get_number_value(primitive), Err(CountUnsupported));
        assert_eq!(ops.get_string_value(primitive), Err(CountUnsupported));
        assert_eq!(ops.get_boolean_value(primitive), Err(CountUnsupported));
        assert_eq!(ops.get_map_values(map), Err(CountUnsupported));
        assert_eq!(ops.get_stream(list), Err(CountUnsupported));
        assert_eq!(ops.convert_to::<String>(primitive), Err(CountUnsupported));

        let mut map_builder = ops.map_builder();
        assert_eq!(map_builder.add_entry(map, list).build(empty), Ok(map));
        assert_eq!(map_builder.build(empty).unwrap(), ops.empty_map().unwrap());
        let partial = map_builder
            .add_entry_results(
                Err(DataError {
                    message: "key".into(),
                    partial: Some(map),
                }),
                Err(DataError {
                    message: "value".into(),
                    partial: Some(list),
                }),
            )
            .with_errors_from(Err(DataError {
                message: "field".into(),
                partial: Some(()),
            }))
            .map_error(|message| format!("map: {message}"))
            .build(empty);
        assert_eq!(
            partial,
            Err(CountBuildError::Input(DataError {
                message: "map: value; key; field".into(),
                partial: Some(map),
            }))
        );
        let mut list_builder = ops.list_builder();
        assert!(list_builder.add(map).build(empty).is_err());
        assert!(list_builder.build(empty).is_err());
    }

    #[test]
    fn hashing_returns_paper_uppercase_and_reports_stream_and_file_errors() {
        const GOLDEN: &str = "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD";
        assert_eq!(sha256_stream(&b"abc"[..]).unwrap(), GOLDEN);
        assert_eq!(
            sha256_stream(io::empty()).unwrap(),
            "E3B0C44298FC1C149AFBF4C8996FB92427AE41E4649B934CA495991B7852B855"
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data");
        assert_eq!(
            sha256_file(&path).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            sha256_file(dir.path()).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        fs::write(&path, b"abc").unwrap();
        assert_eq!(sha256_file(&path).unwrap(), GOLDEN);

        struct FailingReader<'a>(&'a std::cell::Cell<bool>);
        impl Read for FailingReader<'_> {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("broken stream"))
            }
        }
        impl Drop for FailingReader<'_> {
            fn drop(&mut self) {
                self.0.set(true);
            }
        }
        let dropped = std::cell::Cell::new(false);
        let error = sha256_stream(FailingReader(&dropped)).unwrap_err();
        assert!(dropped.get());
        assert_eq!(error.to_string(), "Failed to take hash of InputStream");
        let context = error.get_ref().unwrap();
        assert_eq!(context.source().unwrap().to_string(), "broken stream");
    }

    #[test]
    fn json_object_wrapper_matches_gson_configuration_round_trip() {
        use std::collections::BTreeMap;

        let value = concat!(
            "\u{feff} )]}'\n",
            r#"/* config */ { z=>'<&=', nil:NULL, bool:TrUe, list:[, -0; 1E2,], z:'<>&=\u0027\u2028',"#,
            r#" bare:unquoted, nested:{omit:null, keep:"\ud83d\udc8e"} } # comment"#,
        );
        let fields = BTreeMap::from([("value".into(), serde_json::Value::String(value.into()))]);
        let wrapper = JsonObjectWrapper::deserialize(&fields).unwrap();
        assert_eq!(wrapper.element().get("nil"), Some(&JsonElement::Null));
        assert_eq!(
            wrapper.element().get("bare"),
            Some(&JsonElement::String("unquoted".into()))
        );
        assert_eq!(
            wrapper.serialize()["value"],
            concat!(
                r#"{"z":"\u003c\u003e\u0026\u003d\u0027\u2028","bool":true,"list":[null,-0,1E2,null],"#,
                r#""bare":"unquoted","nested":{"keep":"💎"}}"#,
            )
        );
        assert_eq!(
            JsonObjectWrapper::parse(r#"{"odd":"\ud800"}"#)
                .unwrap()
                .serialize()["value"],
            r#"{"odd":"\ud800"}"#
        );
        assert_eq!(
            JsonObjectWrapper::parse("{a:1,b:false}"),
            JsonObjectWrapper::parse("{b:false,a:1.0}"),
        );
        for text in ["null", "", "[]", "true", "'text'"] {
            assert_eq!(
                JsonObjectWrapper::parse(text),
                Err(JsonWrapperError::NotObject)
            );
        }
        for text in ["{", "{} {}", "{a:}", "{a:1,}", r#"{a:"\q"}"#, "{} /*"] {
            assert_eq!(
                JsonObjectWrapper::parse(text),
                Err(JsonWrapperError::InvalidJson)
            );
        }
        let nested = format!("{{a:{}0{}}}", "[".repeat(255), "]".repeat(255));
        assert_eq!(
            JsonObjectWrapper::parse(&nested),
            Err(JsonWrapperError::InvalidJson)
        );
        assert_eq!(
            JsonObjectWrapper::deserialize(&BTreeMap::new()),
            Err(JsonWrapperError::MissingValue)
        );
        assert_eq!(
            JsonObjectWrapper::deserialize(&BTreeMap::from([("value".into(), false.into())])),
            Err(JsonWrapperError::ValueNotString)
        );
    }

    #[test]
    fn paper_cache_dir_resolves_children_and_migrates_existing_files() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let cache = root.join(".paper");
        assert_eq!(paper_cache_dir(root).unwrap(), cache);
        assert!(cache.is_dir());
        assert_eq!(paper_cache_path(root, Path::new("")).unwrap(), cache);
        assert_eq!(
            paper_cache_path(root, Path::new("../child")).unwrap(),
            cache.join("../child")
        );
        let absolute = root.join("absolute");
        assert_eq!(paper_cache_path(root, &absolute).unwrap(), absolute);

        let old = Path::new("old");
        let new = Path::new("new");
        let target = cache.join(new);
        assert_eq!(migrate_cache(root, old, new).unwrap(), target);
        fs::write(root.join(old), b"old data").unwrap();
        assert_eq!(migrate_cache(root, old, new).unwrap(), target);
        assert!(!root.join(old).exists());
        assert_eq!(fs::read(&target).unwrap(), b"old data");
        fs::write(root.join(old), b"duplicate").unwrap();
        migrate_cache(root, old, new).unwrap();
        assert!(!root.join(old).exists());
        assert_eq!(fs::read(&target).unwrap(), b"old data");

        fs::write(root.join(old), b"retained").unwrap();
        let missing_parent = Path::new("absent/new");
        assert_eq!(
            migrate_cache(root, old, missing_parent).unwrap(),
            cache.join(missing_parent)
        );
        assert_eq!(fs::read(root.join(old)).unwrap(), b"retained");
        fs::remove_dir_all(&cache).unwrap();
        fs::write(&cache, b"not a directory").unwrap();
        let error = paper_cache_dir(root).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotADirectory);
        assert_eq!(error.to_string(), ".paper cache dir is not a directory");
    }

    #[test]
    fn server_stop_rejected_execution_exception_preserves_message_and_cause() {
        let empty = ServerStopRejectedExecutionException::new();
        assert_eq!(empty.message(), None);
        assert!(empty.source().is_none());
        assert!(empty.to_string().is_empty());
        let message = ServerStopRejectedExecutionException::with_message("shutting down");
        assert_eq!(message.message(), Some("shutting down"));
        assert_eq!(message.to_string(), "shutting down");
        assert!(message.source().is_none());
        let both = ServerStopRejectedExecutionException::with_message_and_cause(
            "",
            io::Error::other("underlying"),
        );
        assert_eq!(both.message(), Some(""));
        let cause = both.source().unwrap().downcast_ref::<io::Error>().unwrap();
        assert_eq!(cause.to_string(), "underlying");

        let cause_only =
            ServerStopRejectedExecutionException::with_cause(io::Error::other("cause"));
        let expected = format!("{}: cause", std::any::type_name::<io::Error>());
        assert_eq!(cause_only.message(), Some(expected.as_str()));
        assert_eq!(cause_only.source().unwrap().to_string(), "cause");
    }
}
