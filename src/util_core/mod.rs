#![forbid(unsafe_code)]

//! Core utilities from Canvas 26.3 (protocol 777), grouped by responsibility.
//!
//! Source coverage for the pinned non-DataFix utility inventory:
//!
//! - [`animation`]: BinaryAnimator, Ease, EasingType, Keyframe.
//! - [`collections`]: ArrayListDeque, ByIdMap, ClassInstanceMultiMap,
//!   ClassTreeIdRegistry, CrudeIncrementalIntIdentityHashBiMap, EncoderCache,
//!   ListAndDeque, SequencedPriorityIterator, SingleKeyCache, SortedArraySet,
//!   StaticCache2D.
//! - [`filesystem`]: DummyFileAttributes, FileSystemUtil, FileUtil, FileZipper.
//! - [`graph`]: DependencySorter, Graph.
//! - [`hash_ops`][]: HashOps.
//! - [`io`]: CsvOutput, DelegateDataOutput, FastBufferedInputStream, HttpUtil,
//!   PngInfo.
//! - [`math`]: BlockUtil, Brightness, LightCoordsUtil,
//!   LinearCongruentialGenerator, SegmentedAnglePrecision, SmoothDouble.
//! - [`particles`][]: ParticleUtils.
//! - [`support`]: AbortableIterationConsumer, AbstractListBuilder,
//!   BoundedFloatFunction, CommonColors, CommonLinks, Continuation,
//!   CryptException, ExceptionCollector, MemoryReserve, ModCheck,
//!   NativeModuleLister, NullOps, PlaceholderLookupProvider, Prediction,
//!   ProgressListener, RegistryContextSwapper, SignatureUpdater,
//!   ToFloatFunction, Unit, Util, VisibleForDebug.
//! - [`text`]: CompilableString, IdentifierPattern, StrictJsonParser,
//!   StringRepresentable, StringUtil.
//! - [`thread`]: AbstractConsecutiveExecutor, BlockableEventLoop,
//!   ConsecutiveExecutor, FutureChain, ParallelMapTransform,
//!   PriorityConsecutiveExecutor, ReentrantBlockableEventLoop, StrictQueue,
//!   TaskChainer, TaskScheduler.
//! - [`time`]: SpecialDates, TickThrottler, TimeSource, TimeUtil.
//! - [`worldupdate`][]: UpgradeStatusTranslator.
//!
//! The five `package-info` declarations for `util`, `util.context`,
//! `util.random`, `util.thread`, and `util.worldupdate` all specify the
//! same nullness default. Rust types express optional values explicitly.

pub mod animation;
pub mod collections;
pub mod filesystem;
pub mod graph;
pub mod hash_ops;
pub mod io;
pub mod math;
pub mod particles;
pub mod support;
pub mod text;
pub mod thread;
pub mod time;
pub mod worldupdate;

#[cfg(test)]
mod tests;
