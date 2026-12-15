use super::Key;
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static TEMP_ID: AtomicU64 = AtomicU64::new(0);

pub fn atomic_write(
    path: &Path,
    operation: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    let filename = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let (temporary, mut file) = loop {
        let id = TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let mut name = std::ffi::OsString::from(format!(".{}-{id}-", std::process::id()));
        name.push(filename);
        name.push(".tmp");
        let temporary = path.with_file_name(name);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Ok(file) => break (temporary, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let result = operation(&mut file).and_then(|()| file.flush());
    drop(file);
    let result = result.and_then(|()| atomic_move(&temporary, path, true));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

/// Moves files within a filesystem, retrying access-denied errors like Paper.
pub fn atomic_move(from: &Path, to: &Path, replace: bool) -> io::Result<()> {
    let attempt = || {
        if replace {
            return fs::rename(from, to);
        }
        fs::hard_link(from, to)?;
        if let Err(error) = fs::remove_file(from) {
            let _ = fs::remove_file(to);
            return Err(error);
        }
        Ok(())
    };
    let mut result = attempt();
    for millis in [10, 20] {
        if !matches!(&result, Err(error) if error.kind() == io::ErrorKind::PermissionDenied) {
            break;
        }
        std::thread::sleep(Duration::from_millis(millis));
        result = attempt();
    }
    result
}

pub fn paper_cache_dir(root: &Path) -> io::Result<PathBuf> {
    let cache = root.join(".paper");
    fs::create_dir_all(&cache)?;
    Ok(cache)
}

pub fn migrate_cache(root: &Path, old_name: &Path, new_name: &Path) -> io::Result<PathBuf> {
    let valid = |path: &Path| {
        path.components()
            .all(|component| matches!(component, Component::Normal(_)))
            && !path.as_os_str().is_empty()
    };
    if !valid(old_name) || !valid(new_name) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let source = root.join(old_name);
    let dest = paper_cache_dir(root)?.join(new_name);
    if source.is_file() {
        if dest.exists() {
            fs::remove_file(source)?;
        } else {
            atomic_move(&source, &dest, false)?;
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CountError {
    Depth { maximum: usize },
    InvalidContainer,
}

pub struct CountingOps {
    pub max_depth: usize,
}

impl CountingOps {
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
        let start = if prefix.kind == kind {
            prefix.depth.saturating_sub(1)
        } else {
            prefix.depth
        };
        let max_child = values
            .into_iter()
            .fold(start, |depth, value| depth.max(value.depth));
        let depth = max_child
            .checked_add(1)
            .filter(|&n| n <= self.max_depth)
            .ok_or(CountError::Depth {
                maximum: self.max_depth,
            })?;
        Ok(CountValue { kind, depth })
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
    sha256(File::open(path)?)
}

pub fn sha256(mut source: impl Read) -> io::Result<String> {
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut bits = 0_u64;
    let mut block = [0; 64];
    let mut filled = 0;
    loop {
        match source.read(&mut block[filled..]) {
            Ok(0) => break,
            Ok(count) => {
                bits = bits.wrapping_add((count as u64) * 8);
                filled += count;
                if filled == block.len() {
                    sha256_block(&mut state, &block);
                    filled = 0;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    block[filled..].fill(0);
    block[filled] = 0x80;
    if filled >= 56 {
        sha256_block(&mut state, &block);
        block.fill(0);
    }
    block[56..].copy_from_slice(&bits.to_be_bytes());
    sha256_block(&mut state, &block);
    let mut output = String::with_capacity(64);
    for word in state {
        let _ = write!(output, "{word:08x}");
    }
    Ok(output)
}

fn sha256_block(state: &mut [u32; 8], block: &[u8; 64]) {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut words = [0_u32; 64];
    for (word, bytes) in words.iter_mut().zip(block.as_chunks::<4>().0) {
        *word = u32::from_be_bytes(*bytes);
    }
    for i in 16..64 {
        let x = words[i - 15];
        let y = words[i - 2];
        let s0 = x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3);
        let s1 = y.rotate_right(17) ^ y.rotate_right(19) ^ (y >> 10);
        words[i] = words[i - 16]
            .wrapping_add(s0)
            .wrapping_add(words[i - 7])
            .wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for (word, constant) in words.into_iter().zip(K) {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let choose = (e & f) ^ (!e & g);
        let t1 = h
            .wrapping_add(s1)
            .wrapping_add(choose)
            .wrapping_add(constant)
            .wrapping_add(word);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let majority = (a & b) ^ (a & c) ^ (b & c);
        let t2 = s0.wrapping_add(majority);
        [a, b, c, d, e, f, g, h] = [t1.wrapping_add(t2), a, b, c, d.wrapping_add(t1), e, f, g];
    }
    for (word, value) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *word = word.wrapping_add(value);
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
