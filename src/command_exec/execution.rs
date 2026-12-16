//! Budgeted command execution and frame-local scheduling.

use super::{
    core::{BrigadierExceptions, CommandResultCallback},
    functions::InstantiatedFunction,
    tasks::{BuildContexts, CallFunction, ContextChain, ExecutionSource},
};
use crate::{
    canvas_runtime::{util::LockedReference, world::chunk_system::Priority},
    command_args::{Result, SyntaxError},
    world_level_core::{BlockPos, ChunkPos, Vec3},
};
use std::{
    any::Any,
    collections::VecDeque,
    fmt,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ChainModifiers(u8);

impl ChainModifiers {
    pub const DEFAULT: Self = Self(0);
    pub const FORKED: u8 = 1;
    pub const IS_RETURN: u8 = 2;

    pub const fn from_flags(flags: u8) -> Self {
        Self(flags)
    }

    pub const fn flags(self) -> u8 {
        self.0
    }

    pub const fn is_forked(self) -> bool {
        self.0 & Self::FORKED != 0
    }
    pub const fn set_forked(self) -> Self {
        Self(self.0 | Self::FORKED)
    }
    pub const fn is_return(self) -> bool {
        self.0 & Self::IS_RETURN != 0
    }
    pub const fn set_return(self) -> Self {
        Self(self.0 | Self::IS_RETURN)
    }
}

/// Bound actions are consumed once. Unbound actions can be used by many calls.
pub type EntryAction<S> = Box<dyn FnOnce(&mut ExecutionContext<S>, Frame) + Send>;

type SourceAction<S> = dyn Fn(S, &mut ExecutionContext<S>, Frame) + Send + Sync;

pub struct UnboundEntryAction<S>(Arc<SourceAction<S>>);

impl<S> Clone for UnboundEntryAction<S> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<S: Send + 'static> UnboundEntryAction<S> {
    pub fn new(
        action: impl Fn(S, &mut ExecutionContext<S>, Frame) + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(action))
    }
    pub fn execute(&self, source: S, context: &mut ExecutionContext<S>, frame: Frame) {
        (self.0)(source, context, frame);
    }
    pub fn bind(&self, source: S) -> EntryAction<S> {
        let action = self.clone();
        Box::new(move |context, frame| action.execute(source, context, frame))
    }
}

pub struct CommandQueueEntry<S> {
    pub frame: Frame,
    pub action: EntryAction<S>,
}

impl<S> CommandQueueEntry<S> {
    pub fn new(
        frame: Frame,
        action: impl FnOnce(&mut ExecutionContext<S>, Frame) + Send + 'static,
    ) -> Self {
        Self {
            frame,
            action: Box::new(action),
        }
    }
    pub fn execute(self, context: &mut ExecutionContext<S>) {
        (self.action)(context, self.frame);
    }
}

pub type CustomCommandExecutor<S> =
    dyn Fn(S, ContextChain<S>, ChainModifiers, &mut ExecutionControl<'_, S>) + Send + Sync;

/// A custom redirect owns the remainder of the chain and can queue a continuation.
/// Use the execution control to report errors with the current fork and trace state.
pub type CustomModifierExecutor<S> =
    dyn Fn(S, Vec<S>, ContextChain<S>, ChainModifiers, &mut ExecutionControl<'_, S>) + Send + Sync;

pub fn with_error_handling<S: ExecutionSource>(
    run: impl Fn(S, ContextChain<S>, ChainModifiers, &mut ExecutionControl<'_, S>) -> Result<()>
    + Send
    + Sync
    + 'static,
) -> Arc<CustomCommandExecutor<S>> {
    with_error_handler::<S>(run, |error, sender, modifiers, tracer| {
        sender.handle_error(error, modifiers.is_forked(), tracer);
    })
}

/// Customize the syntax error hook. The sender's failure callback follows the hook.
pub fn with_error_handler<S: ExecutionSource>(
    run: impl Fn(S, ContextChain<S>, ChainModifiers, &mut ExecutionControl<'_, S>) -> Result<()>
    + Send
    + Sync
    + 'static,
    on_error: impl Fn(&SyntaxError, &S, ChainModifiers, Option<&mut (dyn TraceCallbacks + 'static)>)
    + Send
    + Sync
    + 'static,
) -> Arc<CustomCommandExecutor<S>> {
    Arc::new(move |sender, stage, modifiers, output| {
        if let Err(error) = run(sender.clone(), stage, modifiers, output) {
            on_error(&error, &sender, modifiers, output.tracer());
            sender.callback().on_failure();
        }
    })
}

pub trait TraceCallbacks: Send {
    fn on_command(&mut self, depth: usize, command: &str);
    fn on_return(&mut self, depth: usize, command: &str, result: i32);
    fn on_error(&mut self, message: &str);
    fn on_call(&mut self, depth: usize, function: &str, size: usize);
    fn close(&mut self);
}

#[derive(Clone)]
pub enum FrameControl {
    ClearQueue,
    DiscardAtDepth(usize),
    Callback(Arc<dyn Fn() + Send + Sync>),
}

impl FrameControl {
    pub fn discard<S>(&self, context: &mut ExecutionContext<S>) {
        match self {
            Self::ClearQueue => context.queue.clear(),
            Self::DiscardAtDepth(depth) => context.discard_at_depth_or_higher(*depth),
            Self::Callback(discard) => discard(),
        }
    }
}

impl fmt::Debug for FrameControl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ClearQueue => f.write_str("ClearQueue"),
            Self::DiscardAtDepth(depth) => f.debug_tuple("DiscardAtDepth").field(depth).finish(),
            Self::Callback(_) => f.write_str("Callback"),
        }
    }
}

impl PartialEq for FrameControl {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::ClearQueue, Self::ClearQueue) => true,
            (Self::DiscardAtDepth(a), Self::DiscardAtDepth(b)) => a == b,
            (Self::Callback(a), Self::Callback(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl Eq for FrameControl {}

#[derive(Clone)]
pub struct Frame {
    pub depth: usize,
    pub return_value_consumer: CommandResultCallback,
    pub frame_control: FrameControl,
}

impl Frame {
    pub fn return_success(&self, value: i32) {
        self.return_value_consumer.on_success(value);
    }
    pub fn return_failure(&self) {
        self.return_value_consumer.on_failure();
    }

    pub fn discard<S>(&self, context: &mut ExecutionContext<S>) {
        self.frame_control.discard(context);
    }
}

pub struct ExecutionControl<'a, S> {
    context: &'a mut ExecutionContext<S>,
    frame: Frame,
}

impl<'a, S> ExecutionControl<'a, S> {
    pub fn new(context: &'a mut ExecutionContext<S>, frame: Frame) -> Self {
        Self { context, frame }
    }

    pub fn queue_next(&mut self, action: EntryAction<S>) {
        self.context.queue_next(CommandQueueEntry {
            frame: self.frame.clone(),
            action,
        });
    }

    pub fn set_tracer(&mut self, tracer: Option<Box<dyn TraceCallbacks>>) {
        self.context.set_tracer(tracer);
    }

    pub fn tracer(&mut self) -> Option<&mut (dyn TraceCallbacks + 'static)> {
        self.context.tracer()
    }
    pub fn current_frame(&self) -> &Frame {
        &self.frame
    }
    pub fn discard_current_frame(&mut self) {
        self.frame.discard(self.context);
    }
}

impl<S: ExecutionSource> ExecutionControl<'_, S> {
    /// Forward a custom redirect's syntax error to its source and active tracer.
    pub fn handle_error(&mut self, sender: &S, error: &SyntaxError, modifiers: ChainModifiers) {
        sender.handle_error(error, modifiers.is_forked(), self.tracer());
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueueOutcome {
    Complete,
    CommandLimit { limit: i32 },
    QueueOverflow,
}

pub struct ExecutionContext<S> {
    command_limit: i32,
    fork_limit: i32,
    command_quota: i32,
    tracer: Option<Box<dyn TraceCallbacks>>,
    tracer_closed: bool,
    queue_overflow: bool,
    queue: VecDeque<CommandQueueEntry<S>>,
    pending: Vec<CommandQueueEntry<S>>,
    current_frame_depth: usize,
}

impl<S> ExecutionContext<S> {
    pub const MAX_QUEUE_DEPTH: usize = 10_000_000;

    pub fn new(command_limit: i32, fork_limit: i32) -> Self {
        Self {
            command_limit,
            fork_limit,
            command_quota: command_limit,
            tracer: None,
            tracer_closed: false,
            queue_overflow: false,
            queue: VecDeque::new(),
            pending: Vec::new(),
            current_frame_depth: 0,
        }
    }

    pub fn from_game_rules(rules: &crate::gamerules::GameRules) -> Self {
        Self::new(
            rules.max_command_sequence_length.max(1),
            rules.max_command_forks,
        )
    }

    pub fn profiler(&self) -> crate::profiling::Filler {
        crate::profiling::InactiveProfiler::filler()
    }

    pub fn fork_limit(&self) -> i32 {
        self.fork_limit
    }
    pub fn command_quota(&self) -> i32 {
        self.command_quota
    }
    pub fn increment_cost(&mut self) {
        self.command_quota = self.command_quota.wrapping_sub(1);
    }
    pub fn decrement_limit(&mut self) {
        self.increment_cost();
    }
    pub fn current_frame_depth(&self) -> usize {
        self.current_frame_depth
    }

    pub fn set_tracer(&mut self, tracer: Option<Box<dyn TraceCallbacks>>) {
        self.tracer = tracer;
        self.tracer_closed = false;
    }
    pub fn tracer(&mut self) -> Option<&mut (dyn TraceCallbacks + 'static)> {
        self.tracer.as_deref_mut()
    }
    pub fn close(&mut self) {
        if let Some(tracer) = &mut self.tracer {
            self.tracer_closed = true;
            tracer.close();
        }
    }

    pub fn top_frame(&self, return_value_consumer: CommandResultCallback) -> Frame {
        let (depth, frame_control) = if self.current_frame_depth == 0 {
            (0, FrameControl::ClearQueue)
        } else {
            let depth = self.current_frame_depth + 1;
            (depth, self.frame_control_for_depth(depth))
        };
        Frame {
            depth,
            return_value_consumer,
            frame_control,
        }
    }

    pub fn frame_control_for_depth(&self, depth: usize) -> FrameControl {
        FrameControl::DiscardAtDepth(depth)
    }

    pub fn queue_next(&mut self, entry: CommandQueueEntry<S>) {
        self.queue_next_with_limit(entry, Self::MAX_QUEUE_DEPTH);
    }

    fn queue_next_with_limit(&mut self, entry: CommandQueueEntry<S>, limit: usize) {
        if self.pending.len() + self.queue.len() > limit {
            self.queue_overflow = true;
            self.pending.clear();
            self.queue.clear();
        }
        if !self.queue_overflow {
            self.pending.push(entry);
        }
    }

    pub fn discard_at_depth_or_higher(&mut self, depth: usize) {
        while self
            .queue
            .front()
            .is_some_and(|entry| entry.frame.depth >= depth)
        {
            self.queue.pop_front();
        }
    }

    fn push_new_commands(&mut self) {
        // Keep new siblings in insertion order, ahead of older continuations.
        self.pending
            .drain(..)
            .rev()
            .for_each(|entry| self.queue.push_front(entry));
    }

    pub fn run_command_queue(&mut self) -> QueueOutcome {
        self.push_new_commands();
        let outcome = loop {
            if self.command_quota <= 0 {
                eprintln!(
                    "Command execution stopped due to limit (executed {} commands)",
                    self.command_limit
                );
                break QueueOutcome::CommandLimit {
                    limit: self.command_limit,
                };
            }
            let Some(command) = self.queue.pop_front() else {
                return QueueOutcome::Complete;
            };
            self.current_frame_depth = command.frame.depth;
            command.execute(self);
            if self.queue_overflow {
                eprintln!(
                    "Command execution stopped due to command queue overflow (max {})",
                    Self::MAX_QUEUE_DEPTH
                );
                break QueueOutcome::QueueOverflow;
            }
            self.push_new_commands();
        };
        self.current_frame_depth = 0;
        outcome
    }
}

impl<S: ExecutionSource> ExecutionContext<S> {
    pub fn queue_initial_function_call(
        &mut self,
        function: Arc<InstantiatedFunction<S>>,
        sender: S,
        result: CommandResultCallback,
    ) {
        let action = CallFunction::new(function, sender.callback(), false).unbound();
        self.queue_next(CommandQueueEntry {
            frame: self.top_frame(result),
            action: action.bind(sender),
        });
    }

    pub fn queue_initial_command_execution(
        &mut self,
        input: impl Into<String>,
        chain: ContextChain<S>,
        sender: S,
        result: CommandResultCallback,
    ) {
        let action = BuildContexts::new(input, chain).top_level(sender);
        self.queue_next(CommandQueueEntry {
            frame: self.top_frame(result),
            action,
        });
    }
}

impl<S> Drop for ExecutionContext<S> {
    fn drop(&mut self) {
        if !self.tracer_closed {
            self.close();
        }
    }
}

pub type RegionTask = Box<dyn FnOnce() + Send>;
pub type EntityRegionTask<E> = Box<dyn FnOnce(E) + Send>;

/// Host scheduler operations used by Canvas commands.
pub trait RegionCommandScheduler {
    type Entity;
    type World: ?Sized;

    fn is_tick_thread_for(&self, entity: &Self::Entity) -> bool;

    /// A successful submission invokes exactly one callback, on the owner tick
    /// or at retirement. A rejected submission invokes neither callback.
    fn schedule_entity(
        &self,
        entity: &Self::Entity,
        delay_ticks: i64,
        action: EntityRegionTask<Self::Entity>,
        retired: RegionTask,
    ) -> bool;

    fn schedule_or_execute_entity(
        &self,
        entity: &Self::Entity,
        action: EntityRegionTask<Self::Entity>,
    );
    fn queue_or_execute_chunk(&self, world: &Self::World, chunk: ChunkPos, task: RegionTask);
    fn load_or_run_at_chunks(
        &self,
        world: &Self::World,
        pos: BlockPos,
        radius: i32,
        priority: Priority,
        task: RegionTask,
    );
    fn schedule_or_execute_global(&self, task: RegionTask);
}

pub trait RegionCommandSource: Send + Sync + 'static {
    fn send_failure(&self, message: String);
}

pub enum CommandPosition {
    Block(BlockPos),
    Precise(Vec3),
}

impl From<BlockPos> for CommandPosition {
    fn from(pos: BlockPos) -> Self {
        Self::Block(pos)
    }
}

impl From<Vec3> for CommandPosition {
    fn from(pos: Vec3) -> Self {
        Self::Precise(pos)
    }
}

impl CommandPosition {
    fn block(self) -> BlockPos {
        match self {
            Self::Block(pos) => pos,
            Self::Precise(pos) => pos.map(|coordinate| coordinate.floor() as i32),
        }
    }
}

/// Syntax failures specific to Canvas region dispatch, or raised by its actions.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RegionExecutionError {
    CannotCrossRegion(String),
    MissingArgument(&'static str),
    AlreadyProvided(&'static str),
    Syntax(SyntaxError),
}

impl fmt::Display for RegionExecutionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CannotCrossRegion(action) => write!(f, "Cannot {action} cross-region"),
            Self::MissingArgument(argument) => write!(
                f,
                "Invalid execution arguments provided. Forgot to provide \"{argument}\" argument"
            ),
            Self::AlreadyProvided(argument) => write!(
                f,
                "Already provided \"{argument}\" argument to execution constructor"
            ),
            Self::Syntax(error) => f.write_str(&BrigadierExceptions::format_error(error)),
        }
    }
}

impl std::error::Error for RegionExecutionError {}

impl From<SyntaxError> for RegionExecutionError {
    fn from(error: SyntaxError) -> Self {
        Self::Syntax(error)
    }
}

pub type RegionExecutionResult<T> = std::result::Result<T, RegionExecutionError>;

/// Panic payload for an unexpected failure in the constructed target action.
#[derive(Debug)]
pub struct RegionCommandPanic {
    pub cause: Box<dyn Any + Send>,
}

impl fmt::Display for RegionCommandPanic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Uncaught exception when executing ACE constructed command")
    }
}

type DataUpdate<D> = Box<dyn FnOnce(&D) -> D>;
type TargetAction<D, E> = Arc<dyn Fn(&E) -> RegionExecutionResult<DataUpdate<D>> + Send + Sync>;
type Completion<D, E, S> = Arc<dyn Fn(&D, &[E], &S) -> RegionExecutionResult<i32> + Send + Sync>;

pub struct AbstractCommandExecution<D, E, S> {
    data: Arc<LockedReference<D>>,
    complete: Option<Completion<D, E, S>>,
    action: Option<TargetAction<D, E>>,
    targets: Option<Arc<[E]>>,
}

impl<D: Default, E, S> Default for AbstractCommandExecution<D, E, S> {
    fn default() -> Self {
        Self::new(D::default())
    }
}

impl<D, E, S> AbstractCommandExecution<D, E, S> {
    pub fn new(data: D) -> Self {
        Self {
            data: Arc::new(LockedReference::new(Some(Arc::new(data)))),
            complete: None,
            action: None,
            targets: None,
        }
    }

    pub fn on_complete(
        &mut self,
        complete: impl Fn(&D, &[E], &S) -> RegionExecutionResult<i32> + Send + Sync + 'static,
    ) -> RegionExecutionResult<&mut Self> {
        if self.complete.is_some() {
            return Err(RegionExecutionError::AlreadyProvided("on complete"));
        }
        self.complete = Some(Arc::new(complete));
        Ok(self)
    }

    pub fn no_completion(&mut self) -> RegionExecutionResult<&mut Self> {
        self.on_complete(|_, _, _| Ok(1))
    }

    pub fn executes<U>(
        &mut self,
        action: impl Fn(&E) -> RegionExecutionResult<U> + Send + Sync + 'static,
    ) -> RegionExecutionResult<&mut Self>
    where
        U: FnOnce(&D) -> D + 'static,
    {
        if self.action.is_some() {
            return Err(RegionExecutionError::AlreadyProvided("command action"));
        }
        self.action = Some(Arc::new(
            move |entity| -> RegionExecutionResult<DataUpdate<D>> { Ok(Box::new(action(entity)?)) },
        ));
        Ok(self)
    }

    pub fn with(
        &mut self,
        targets: impl IntoIterator<Item = E>,
    ) -> RegionExecutionResult<&mut Self> {
        if self.targets.is_some() {
            return Err(RegionExecutionError::AlreadyProvided("targets"));
        }
        self.targets = Some(targets.into_iter().collect());
        Ok(self)
    }

    pub fn with_target(&mut self, target: E) -> RegionExecutionResult<&mut Self> {
        self.with(std::iter::once(target))
    }
}

impl<D, E, S> AbstractCommandExecution<D, E, S>
where
    D: Send + Sync + 'static,
    E: Send + Sync + 'static,
    S: RegionCommandSource,
{
    pub fn start(
        &self,
        source: Arc<S>,
        scheduler: &impl RegionCommandScheduler<Entity = E>,
    ) -> RegionExecutionResult<i32> {
        use RegionExecutionError::MissingArgument;
        let complete = self
            .complete
            .as_ref()
            .ok_or(MissingArgument("on complete"))?;
        let action = self
            .action
            .as_ref()
            .ok_or(MissingArgument("command action"))?;
        let targets = self.targets.as_ref().ok_or(MissingArgument("targets"))?;
        let run = Arc::new(RegionExecution {
            data: self.data.clone(),
            complete: complete.clone(),
            action: action.clone(),
            targets: targets.clone(),
            source,
            remaining: AtomicUsize::new(targets.len()),
            failed: AtomicBool::new(false),
        });
        if targets.is_empty() {
            run.complete();
            return Ok(0);
        }

        for target in targets.iter() {
            if scheduler.is_tick_thread_for(target) {
                run.act(target);
            } else {
                let pending = run.clone();
                let retired = run.clone();
                if !scheduler.schedule_entity(
                    target,
                    1,
                    Box::new(move |entity| pending.act(&entity)),
                    Box::new(move || retired.finish(true)),
                ) {
                    run.finish(true);
                }
            }
        }
        Ok(1)
    }
}

impl<E, S> AbstractCommandExecution<CommandResponseTracker<E>, E, S> {
    pub fn tracker() -> Self {
        Self::default()
    }
}

impl<T, E, S> AbstractCommandExecution<CommandResponseTracker<T>, E, S> {
    pub fn tracker_for() -> Self {
        Self::default()
    }
}

pub struct CommandResponseTracker<T>(Arc<Mutex<ResponseCounts<T>>>);

struct ResponseCounts<T> {
    total: i32,
    count: i32,
    only: Option<Arc<T>>,
    non_zero_count: i32,
    only_non_zero: Option<Arc<T>>,
}

impl<T> Default for CommandResponseTracker<T> {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(ResponseCounts {
            total: 0,
            count: 0,
            only: None,
            non_zero_count: 0,
            only_non_zero: None,
        })))
    }
}

impl<T> Clone for CommandResponseTracker<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> CommandResponseTracker<T> {
    pub fn track(&self, element: T, value: i32) -> Self {
        let element = Arc::new(element);
        let mut counts = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        counts.total = counts.total.wrapping_add(value);
        counts.count = counts.count.wrapping_add(1);
        counts.only = (counts.count == 1).then(|| element.clone());
        if value != 0 {
            counts.non_zero_count = counts.non_zero_count.wrapping_add(1);
            counts.only_non_zero = (counts.non_zero_count == 1).then_some(element);
        }
        self.clone()
    }

    pub fn total_value(&self) -> i32 {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).total
    }

    /// Read the sole matching element and count from the same snapshot.
    pub fn elements(&self, non_zero: bool) -> (Option<Arc<T>>, i32) {
        let counts = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if non_zero {
            (counts.only_non_zero.clone(), counts.non_zero_count)
        } else {
            (counts.only.clone(), counts.count)
        }
    }
}

struct RegionExecution<D, E, S> {
    data: Arc<LockedReference<D>>,
    complete: Completion<D, E, S>,
    action: TargetAction<D, E>,
    targets: Arc<[E]>,
    source: Arc<S>,
    remaining: AtomicUsize,
    failed: AtomicBool,
}

impl<D, E, S: RegionCommandSource> RegionExecution<D, E, S> {
    fn act(&self, entity: &E) {
        // Canvas leaves the remaining count alone when an action sees a prior failure.
        if self.failed.load(Ordering::SeqCst) {
            return;
        }

        match catch_unwind(AssertUnwindSafe(|| -> RegionExecutionResult<()> {
            let update = (self.action)(entity)?;
            self.data.swap_with(|data| {
                Some(Arc::new(update(
                    data.as_deref().expect("execution data is set"),
                )))
            });
            Ok(())
        })) {
            Ok(Ok(())) => self.finish(false),
            Ok(Err(error)) => {
                self.failed.store(true, Ordering::SeqCst);
                let reported = catch_unwind(AssertUnwindSafe(|| {
                    report_region_error(self.source.as_ref(), &error);
                }));
                self.finish(false);
                if let Err(cause) = reported {
                    resume_unwind(cause);
                }
            }
            Err(cause) => {
                self.failed.store(true, Ordering::SeqCst);
                self.finish(false);
                resume_unwind(Box::new(RegionCommandPanic { cause }));
            }
        }
    }

    fn finish(&self, retired: bool) {
        // Canvas allows the final retirement callback to complete even after failure.
        if self.remaining.fetch_sub(1, Ordering::SeqCst) == 1
            && (retired || !self.failed.load(Ordering::SeqCst))
        {
            self.complete();
        }
    }

    fn complete(&self) {
        let data = self.data.get_value().expect("execution data is set");
        if let Err(error) = (self.complete)(&data, &self.targets, &self.source) {
            report_region_error(self.source.as_ref(), &error);
        }
    }
}

fn report_region_error(source: &impl RegionCommandSource, error: &RegionExecutionError) {
    source.send_failure(error.to_string());
}

fn run_region_task<R>(
    source: &impl RegionCommandSource,
    action: impl FnOnce() -> RegionExecutionResult<R>,
) {
    if let Err(error) = action() {
        report_region_error(source, &error);
    }
}

impl<E: 'static, S: RegionCommandSource> AbstractCommandExecution<(), E, S> {
    pub fn execute_at_pos<R, H: RegionCommandScheduler<Entity = E>>(
        action: impl FnOnce() -> RegionExecutionResult<R> + Send + 'static,
        pos: impl Into<CommandPosition>,
        world: &H::World,
        source: Arc<S>,
        scheduler: &H,
    ) -> i32 {
        scheduler.queue_or_execute_chunk(
            world,
            ChunkPos::containing(pos.into().block()),
            Box::new(move || run_region_task(source.as_ref(), action)),
        );
        1
    }

    pub fn execute_at_pos_with_radius<R, H: RegionCommandScheduler<Entity = E>>(
        action: impl FnOnce() -> RegionExecutionResult<R> + Send + 'static,
        pos: impl Into<CommandPosition>,
        radius: i32,
        world: &H::World,
        source: Arc<S>,
        scheduler: &H,
    ) -> i32 {
        scheduler.load_or_run_at_chunks(
            world,
            pos.into().block(),
            radius,
            Priority::Normal,
            Box::new(move || run_region_task(source.as_ref(), action)),
        );
        1
    }

    pub fn execute_on_global<R>(
        action: impl FnOnce() -> RegionExecutionResult<R> + Send + 'static,
        source: Arc<S>,
        scheduler: &impl RegionCommandScheduler<Entity = E>,
    ) -> i32 {
        scheduler.schedule_or_execute_global(Box::new(move || {
            run_region_task(source.as_ref(), action);
        }));
        1
    }

    pub fn execute_on_entity(
        action: impl FnOnce(E) -> RegionExecutionResult<i32> + Send + 'static,
        source: Arc<S>,
        entity: &E,
        scheduler: &impl RegionCommandScheduler<Entity = E>,
    ) -> i32 {
        scheduler.schedule_or_execute_entity(
            entity,
            Box::new(move |entity| run_region_task(source.as_ref(), || action(entity))),
        );
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command_exec::tasks::{Executable, ModifierStage, Redirect};
    use std::cell::RefCell;

    #[derive(Clone, Default)]
    struct Source {
        events: Arc<Mutex<Vec<String>>>,
        callback: CommandResultCallback,
    }

    impl Source {
        fn record(&self, event: impl Into<String>) {
            self.events.lock().unwrap().push(event.into());
        }

        fn events(&self) -> Vec<String> {
            self.events.lock().unwrap().clone()
        }

        fn result(&self, name: &'static str) -> CommandResultCallback {
            let source = self.clone();
            CommandResultCallback::new(move |success, value| {
                source.record(format!("{name} {success} {value}"));
            })
        }
    }

    impl ExecutionSource for Source {
        fn callback(&self) -> CommandResultCallback {
            self.callback.clone()
        }

        fn with_callback(mut self, callback: CommandResultCallback) -> Self {
            self.callback = callback;
            self
        }

        fn handle_error(
            &self,
            error: &SyntaxError,
            forked: bool,
            tracer: Option<&mut (dyn TraceCallbacks + 'static)>,
        ) {
            if let Some(tracer) = tracer {
                tracer.on_error(error.key);
            }
            if !forked {
                self.record(format!("failure {}", error.key));
            }
        }
    }

    impl RegionCommandSource for Source {
        fn send_failure(&self, message: String) {
            self.record(format!("failure {message}"));
        }
    }

    struct Trace(Source);

    impl TraceCallbacks for Trace {
        fn on_command(&mut self, depth: usize, command: &str) {
            self.0.record(format!("command {depth} {command}"));
        }

        fn on_return(&mut self, depth: usize, command: &str, result: i32) {
            self.0.record(format!("return {depth} {command} {result}"));
        }

        fn on_error(&mut self, message: &str) {
            self.0.record(format!("trace error {message}"));
        }

        fn on_call(&mut self, depth: usize, function: &str, size: usize) {
            self.0.record(format!("call {depth} {function} {size}"));
        }

        fn close(&mut self) {
            self.0.record("close");
        }
    }

    #[test]
    fn chain_modifiers_preserve_independent_flags_and_unknown_bits() {
        let empty = ChainModifiers::default();
        assert_eq!(empty, ChainModifiers::DEFAULT);
        assert!(!empty.is_forked());
        assert!(!empty.is_return());
        assert_eq!(empty.set_forked().flags(), 1);
        assert_eq!(empty.set_return().flags(), 2);
        let both = ChainModifiers::from_flags(0x80).set_forked().set_return();
        assert!(both.is_forked() && both.is_return());
        assert_eq!(both.flags(), 0x83);
        assert_eq!(both.set_forked().set_return(), both);
    }

    #[test]
    fn unbound_entry_action_binds_sources_and_queue_entries_forward_the_frame() {
        let mut context = ExecutionContext::new(3, 2);
        let source = Source::default();
        let frame = context.top_frame(source.result("frame"));
        let events = source.clone();
        let action = UnboundEntryAction::new(move |value: i32, context, frame| {
            assert_eq!(context.fork_limit(), 2);
            events.record(format!("bound {value}"));
            frame.return_success(value);
        });
        for value in [2, 5] {
            context.queue_next(CommandQueueEntry {
                frame: frame.clone(),
                action: action.bind(value),
            });
        }
        assert_eq!(context.run_command_queue(), QueueOutcome::Complete);
        assert_eq!(
            source.events(),
            ["bound 2", "frame true 2", "bound 5", "frame true 5"]
        );
    }

    #[test]
    fn execution_context_pushes_new_batches_first_and_applies_quota_before_polling() {
        let mut context = ExecutionContext::<()>::new(2, 7);
        let source = Source::default();
        let frame = Frame {
            depth: 3,
            return_value_consumer: CommandResultCallback::EMPTY,
            frame_control: context.frame_control_for_depth(3),
        };
        let child_source = source.clone();
        context.queue_next(CommandQueueEntry::new(
            frame.clone(),
            move |context, frame| {
                assert_eq!(context.current_frame_depth(), 3);
                assert_eq!(context.top_frame(CommandResultCallback::EMPTY).depth, 4);
                assert_eq!(context.fork_limit(), 7);
                let mut control = ExecutionControl::new(context, frame);
                assert_eq!(control.current_frame().depth, 3);
                for label in ["first child", "second child"] {
                    let source = child_source.clone();
                    control.queue_next(Box::new(move |context, frame| {
                        assert_eq!(frame.depth, 3);
                        source.record(label);
                        context.decrement_limit();
                    }));
                }
            },
        ));
        context.queue_next(CommandQueueEntry::new(frame, |_, _| {
            panic!("older continuation exceeds quota");
        }));
        assert_eq!(
            context.run_command_queue(),
            QueueOutcome::CommandLimit { limit: 2 }
        );
        assert_eq!(context.current_frame_depth(), 0);
        assert_eq!(context.command_quota(), 0);
        assert_eq!(context.queue.len(), 1);
        assert_eq!(source.events(), ["first child", "second child"]);
    }

    #[test]
    fn execution_context_overflow_clears_both_queues_and_rejects_future_entries() {
        let mut context = ExecutionContext::<()>::new(2, 7);
        let frame = context.top_frame(CommandResultCallback::EMPTY);
        context.queue_next(CommandQueueEntry::new(frame.clone(), |context, frame| {
            context.queue_next_with_limit(CommandQueueEntry::new(frame.clone(), |_, _| {}), 1);
            assert_eq!(context.pending.len(), 1);
            context.queue_next_with_limit(CommandQueueEntry::new(frame, |_, _| {}), 1);
        }));
        context.queue_next(CommandQueueEntry::new(frame.clone(), |_, _| {
            panic!("overflow")
        }));
        assert_eq!(context.run_command_queue(), QueueOutcome::QueueOverflow);
        assert!(context.queue.is_empty() && context.pending.is_empty());
        context.queue_next(CommandQueueEntry::new(frame, |_, _| panic!("overflow")));
        assert!(context.pending.is_empty());
    }

    #[test]
    fn execution_context_fork_limit_is_exclusive_and_separate_from_the_command_quota() {
        for limit in [2, 3] {
            let source = Source::default();
            let chain = ContextChain::new(
                vec![ModifierStage {
                    forked: true,
                    redirect: Redirect::Modify(Arc::new(|source: &Source| {
                        Ok(vec![source.clone(), source.clone()])
                    })),
                }],
                Executable::Command(Arc::new(|source: &Source| {
                    source.record("fork executed");
                    Ok(1)
                })),
            );
            let mut context = ExecutionContext::new(5, limit);
            context.queue_initial_command_execution(
                "fork",
                chain,
                source.clone(),
                CommandResultCallback::EMPTY,
            );
            assert_eq!(context.run_command_queue(), QueueOutcome::Complete);
            assert_eq!(context.fork_limit(), limit);
            if limit == 2 {
                assert!(source.events().is_empty());
                assert_eq!(context.command_quota(), 4);
            } else {
                assert_eq!(source.events(), ["fork executed", "fork executed"]);
                assert_eq!(context.command_quota(), 2);
            }
        }
    }

    #[test]
    fn frame_returns_and_discard_preserve_pending_work_and_stop_at_shallower_depth() {
        let mut context = ExecutionContext::<()>::new(3, 7);
        let source = Source::default();
        let top = context.top_frame(source.result("frame"));
        let frame = Frame {
            depth: 2,
            frame_control: context.frame_control_for_depth(2),
            ..top.clone()
        };
        let events = source.clone();
        context.queue_next(CommandQueueEntry::new(
            frame.clone(),
            move |context, frame| {
                frame.return_success(11);
                frame.return_failure();
                context.queue_next(CommandQueueEntry::new(frame.clone(), move |_, _| {
                    events.record("pending");
                }));
                frame.discard(context);
            },
        ));
        for depth in [3, 2] {
            context.queue_next(CommandQueueEntry::new(
                Frame {
                    depth,
                    ..frame.clone()
                },
                |_, _| {
                    panic!("discarded frame");
                },
            ));
        }
        let events = source.clone();
        context.queue_next(CommandQueueEntry::new(top, move |_, _| {
            events.record("top")
        }));
        let events = source.clone();
        context.queue_next(CommandQueueEntry::new(frame, move |_, _| {
            events.record("after top")
        }));
        assert_eq!(context.run_command_queue(), QueueOutcome::Complete);
        assert_eq!(context.current_frame_depth(), 2);
        assert_eq!(
            source.events(),
            [
                "frame true 11",
                "frame false 0",
                "pending",
                "top",
                "after top"
            ]
        );
    }

    #[test]
    fn frame_control_runs_a_custom_discard_and_top_frame_clears_only_the_active_queue() {
        let mut context = ExecutionContext::<()>::new(3, 7);
        let source = Source::default();
        let top = context.top_frame(CommandResultCallback::EMPTY);
        let events = source.clone();
        let custom = Frame {
            frame_control: FrameControl::Callback(Arc::new(move || {
                events.record("custom discard")
            })),
            ..top.clone()
        };
        custom.discard(&mut context);
        let events = source.clone();
        context.queue_next(CommandQueueEntry::new(
            top.clone(),
            move |context, frame| {
                context.queue_next(CommandQueueEntry::new(frame.clone(), move |_, _| {
                    events.record("pending survived");
                }));
                frame.discard(context);
            },
        ));
        context.queue_next(CommandQueueEntry::new(top, |_, _| panic!("cleared")));
        assert_eq!(context.run_command_queue(), QueueOutcome::Complete);
        assert_eq!(source.events(), ["custom discard", "pending survived"]);
    }

    #[test]
    fn custom_command_executor_runs_on_error_before_callback_even_when_forked() {
        for forked in [false, true] {
            let source = Source::default();
            let sender = source.clone().with_callback(source.result("sender"));
            let mut context = ExecutionContext::new(3, 7);
            context.set_tracer(Some(Box::new(Trace(source.clone()))));
            let chain = ContextChain::new(
                vec![ModifierStage {
                    forked,
                    redirect: Redirect::PassThrough,
                }],
                Executable::Custom(with_error_handling(|_: Source, _, _, _| {
                    Err(SyntaxError::plain("custom.command", vec![]))
                })),
            );
            context.queue_initial_command_execution(
                "custom",
                chain,
                sender,
                CommandResultCallback::EMPTY,
            );
            assert_eq!(context.run_command_queue(), QueueOutcome::Complete);
            let mut expected = vec!["command 0 custom", "trace error custom.command"];
            if !forked {
                expected.push("failure custom.command");
            }
            expected.push("sender false 0");
            assert_eq!(source.events(), expected);
        }
    }

    #[test]
    fn custom_command_executor_can_override_its_error_hook() {
        let source = Source::default();
        let sender = source.clone().with_callback(source.result("sender"));
        let run = with_error_handler(
            |_: Source, _, _, _| Err(SyntaxError::plain("custom.command", vec![])),
            |error, source, modifiers, tracer| {
                assert!(modifiers.is_return() && tracer.is_none());
                source.record(error.key);
            },
        );
        let mut context = ExecutionContext::new(3, 7);
        let frame = context.top_frame(CommandResultCallback::EMPTY);
        let chain = ContextChain::new(vec![], Executable::Command(Arc::new(|_: &Source| Ok(0))));
        run(
            sender,
            chain,
            ChainModifiers::DEFAULT.set_return(),
            &mut ExecutionControl::new(&mut context, frame),
        );
        assert_eq!(source.events(), ["custom.command", "sender false 0"]);
    }

    #[test]
    fn custom_modifier_executor_owns_fork_error_reporting_and_continuation() {
        for forked in [false, true] {
            let source = Source::default();
            let chain = ContextChain::new(
                vec![ModifierStage {
                    forked,
                    redirect: Redirect::Custom(Arc::new(
                        |original: Source, sources, step, modifiers, output| {
                            let error = SyntaxError::plain("custom.modifier", vec![]);
                            output.handle_error(&original, &error, modifiers);
                            if modifiers.is_forked() {
                                let next = BuildContexts::new("custom", step.next_stage().unwrap());
                                output.queue_next(next.continuation(original, sources, modifiers));
                            }
                        },
                    )),
                }],
                Executable::Command(Arc::new(|source: &Source| {
                    source.record("continued");
                    Ok(1)
                })),
            );
            let mut context = ExecutionContext::new(3, 7);
            context.set_tracer(Some(Box::new(Trace(source.clone()))));
            context.queue_initial_command_execution(
                "custom",
                chain,
                source.clone(),
                CommandResultCallback::EMPTY,
            );
            assert_eq!(context.run_command_queue(), QueueOutcome::Complete);
            assert_eq!(
                source.events(),
                [
                    "command 0 custom",
                    "trace error custom.modifier",
                    if forked {
                        "continued"
                    } else {
                        "failure custom.modifier"
                    }
                ]
                .into_iter()
                .chain(forked.then_some("return 0 custom 1"))
                .collect::<Vec<_>>(),
            );
        }
    }

    #[test]
    fn execution_control_tracer_observes_call_command_return_error_and_close() {
        let source = Source::default();
        let mut context = ExecutionContext::new(10, 7);
        let frame = context.top_frame(CommandResultCallback::EMPTY);
        let mut control = ExecutionControl::new(&mut context, frame);
        control.set_tracer(Some(Box::new(Trace(source.clone()))));
        assert!(control.tracer().is_some());
        let command = BuildContexts::new(
            "ok",
            ContextChain::new(vec![], Executable::Command(Arc::new(|_: &Source| Ok(6)))),
        );
        let bad = BuildContexts::new(
            "bad",
            ContextChain::new(
                vec![],
                Executable::Custom(with_error_handling(|_: Source, _, _, _| {
                    Err(SyntaxError::plain("trace.failure", vec![]))
                })),
            ),
        );
        let function = Arc::new(InstantiatedFunction::new(
            "test:trace",
            vec![command.unbound(), bad.unbound()],
        ));
        context.queue_initial_function_call(function, source.clone(), CommandResultCallback::EMPTY);
        assert_eq!(context.run_command_queue(), QueueOutcome::Complete);
        context.close();
        assert!(context.tracer().is_some());
        drop(context);
        assert_eq!(
            source.events(),
            [
                "call 0 test:trace 2",
                "command 1 ok",
                "return 1 ok 6",
                "command 1 bad",
                "trace error trace.failure",
                "failure trace.failure",
                "close",
            ]
        );
    }

    #[derive(Default)]
    struct Scheduler {
        jobs: RefCell<VecDeque<RegionTask>>,
        routes: RefCell<Vec<String>>,
    }

    impl Scheduler {
        fn run_next(&self) {
            let job = self.jobs.borrow_mut().pop_front().unwrap();
            job();
        }
    }

    impl RegionCommandScheduler for Scheduler {
        type Entity = i32;
        type World = str;

        fn is_tick_thread_for(&self, entity: &i32) -> bool {
            matches!(*entity, 1 | 5)
        }

        fn schedule_entity(
            &self,
            entity: &i32,
            delay_ticks: i64,
            action: EntityRegionTask<i32>,
            retired: RegionTask,
        ) -> bool {
            self.routes
                .borrow_mut()
                .push(format!("schedule {entity} {delay_ticks}"));
            let entity = *entity;
            match entity {
                3 => false,
                4 => {
                    self.jobs.borrow_mut().push_back(retired);
                    true
                }
                _ => {
                    self.jobs
                        .borrow_mut()
                        .push_back(Box::new(move || action(entity)));
                    true
                }
            }
        }

        fn schedule_or_execute_entity(&self, entity: &i32, action: EntityRegionTask<i32>) {
            self.routes.borrow_mut().push(format!("entity {entity}"));
            let entity = *entity;
            self.jobs
                .borrow_mut()
                .push_back(Box::new(move || action(entity)));
        }

        fn queue_or_execute_chunk(&self, world: &str, chunk: ChunkPos, task: RegionTask) {
            self.routes
                .borrow_mut()
                .push(format!("chunk {world} {} {}", chunk.x, chunk.z));
            self.jobs.borrow_mut().push_back(task);
        }

        fn load_or_run_at_chunks(
            &self,
            world: &str,
            pos: BlockPos,
            radius: i32,
            priority: Priority,
            task: RegionTask,
        ) {
            self.routes
                .borrow_mut()
                .push(format!("load {world} {pos:?} {radius} {priority:?}"));
            self.jobs.borrow_mut().push_back(task);
        }

        fn schedule_or_execute_global(&self, task: RegionTask) {
            self.routes.borrow_mut().push("global".into());
            self.jobs.borrow_mut().push_back(task);
        }
    }

    #[test]
    fn abstract_command_execution_validates_arguments_and_completes_empty_targets_inline() {
        let source = Arc::new(Source::default());
        let scheduler = Scheduler::default();
        let mut execution = AbstractCommandExecution::<i32, _, _>::new(42);
        assert_eq!(
            execution.start(source.clone(), &scheduler),
            Err(RegionExecutionError::MissingArgument("on complete"))
        );
        execution
            .on_complete(|data, targets, _: &Source| {
                assert_eq!(*data, 42);
                assert!(targets.is_empty());
                Err(SyntaxError::plain("empty.completion", vec![]).into())
            })
            .unwrap();
        assert_eq!(
            execution.no_completion().err(),
            Some(RegionExecutionError::AlreadyProvided("on complete"))
        );
        assert_eq!(
            execution.start(source.clone(), &scheduler),
            Err(RegionExecutionError::MissingArgument("command action"))
        );
        execution
            .executes(|_| Ok(|_: &i32| panic!("no target")))
            .unwrap();
        assert_eq!(
            execution.executes(|_| Ok(|data: &i32| *data)).err(),
            Some(RegionExecutionError::AlreadyProvided("command action"))
        );
        assert_eq!(
            execution.start(source.clone(), &scheduler),
            Err(RegionExecutionError::MissingArgument("targets"))
        );
        execution.with([]).unwrap();
        assert_eq!(
            execution.with_target(1).err(),
            Some(RegionExecutionError::AlreadyProvided("targets"))
        );
        assert_eq!(execution.start(source.clone(), &scheduler), Ok(0));
        assert_eq!(source.events(), ["failure empty.completion"]);
        assert!(scheduler.routes.borrow().is_empty());
    }

    #[test]
    fn abstract_command_execution_aggregates_inline_async_and_retired_targets() {
        let source = Arc::new(Source::default());
        let scheduler = Scheduler::default();
        let mut execution = AbstractCommandExecution::tracker();
        let events = source.clone();
        execution
            .with([2, 3, 1, 4])
            .unwrap()
            .executes(move |target| {
                let target = *target;
                events.record(format!("act {target}"));
                Ok(move |data: &CommandResponseTracker<i32>| data.track(target, target - 1))
            })
            .unwrap()
            .on_complete(|data, targets, source: &Source| {
                assert_eq!(targets, [2, 3, 1, 4]);
                assert_eq!(data.elements(false), (None, 2));
                assert_eq!(data.elements(true), (Some(Arc::new(2)), 1));
                source.record(format!("complete {}", data.total_value()));
                Ok(99)
            })
            .unwrap();
        assert_eq!(execution.start(source.clone(), &scheduler), Ok(1));
        assert_eq!(
            *scheduler.routes.borrow(),
            ["schedule 2 1", "schedule 3 1", "schedule 4 1"]
        );
        assert_eq!(source.events(), ["act 1"]);
        scheduler.run_next();
        assert_eq!(source.events(), ["act 1", "act 2"]);
        scheduler.run_next();
        assert_eq!(source.events(), ["act 1", "act 2", "complete 1"]);
    }

    #[test]
    fn abstract_command_execution_serializes_worker_updates_and_completes_once() {
        let scheduler = Scheduler::default();
        let source = Arc::new(Source::default());
        let mut execution = AbstractCommandExecution::<i32, _, _>::default();
        execution
            .with(6..10)
            .unwrap()
            .executes(|target: &i32| {
                let target = *target;
                Ok(move |data: &i32| *data + target)
            })
            .unwrap()
            .on_complete(|data, _, source: &Source| {
                source.record(format!("complete {data}"));
                Ok(*data)
            })
            .unwrap();
        assert_eq!(execution.start(source.clone(), &scheduler), Ok(1));
        std::thread::scope(|scope| {
            for job in scheduler.jobs.take() {
                scope.spawn(job);
            }
        });
        assert_eq!(source.events(), ["complete 30"]);
    }

    #[test]
    fn abstract_command_execution_aborts_failed_actions_but_allows_final_retirement() {
        for (last_target, completion) in [(4, true), (2, false), (3, true), (5, false)] {
            let source = Arc::new(Source::default());
            let mut execution = AbstractCommandExecution::<(), _, _>::default();
            let scheduler = Scheduler::default();
            execution
                .with([1, last_target])
                .unwrap()
                .executes(|target| {
                    assert_eq!(*target, 1, "the failed execution must skip later actions");
                    Err::<fn(&()), _>(RegionExecutionError::CannotCrossRegion("move".into()))
                })
                .unwrap()
                .on_complete(|_, _, source: &Source| {
                    source.record("complete");
                    Ok(0)
                })
                .unwrap();
            assert_eq!(execution.start(source.clone(), &scheduler), Ok(1));
            if matches!(last_target, 2 | 4) {
                scheduler.run_next();
            }
            let mut expected = vec!["failure Cannot move cross-region"];
            expected.extend(completion.then_some("complete"));
            assert_eq!(source.events(), expected);
        }
    }

    #[test]
    fn abstract_command_execution_marks_panics_failed_and_preserves_the_cause() {
        let source = Arc::new(Source::default());
        let scheduler = Scheduler::default();
        let mut execution = AbstractCommandExecution::<i32, _, _>::default();
        execution
            .with([2, 6])
            .unwrap()
            .executes(|target| {
                assert_eq!(*target, 2, "the failed execution must skip later actions");
                Ok(|_: &i32| panic!("update failed"))
            })
            .unwrap()
            .on_complete(|_, _, _: &Source| panic!("failed action completed"))
            .unwrap();
        assert_eq!(execution.start(source.clone(), &scheduler), Ok(1));
        let failure = catch_unwind(AssertUnwindSafe(|| scheduler.run_next())).unwrap_err();
        let failure = failure.downcast::<RegionCommandPanic>().unwrap();
        assert_eq!(
            failure.to_string(),
            "Uncaught exception when executing ACE constructed command"
        );
        assert_eq!(failure.cause.downcast_ref::<&str>(), Some(&"update failed"));
        scheduler.run_next();
        assert!(source.events().is_empty());
    }

    #[test]
    fn abstract_command_execution_routes_region_global_and_entity_helpers() {
        let scheduler = Scheduler::default();
        let source = Arc::new(Source::default());
        type Execution = AbstractCommandExecution<(), i32, Source>;
        assert_eq!(
            Execution::execute_at_pos(
                || Err::<i32, _>(SyntaxError::plain("chunk.failure", vec![]).into()),
                [-0.1, 64.5, -16.1],
                "nether",
                source.clone(),
                &scheduler,
            ),
            1
        );
        let events = source.clone();
        assert_eq!(
            Execution::execute_at_pos_with_radius(
                move || {
                    events.record("radius ran");
                    Ok(())
                },
                [-1, 70, 16],
                2,
                "overworld",
                source.clone(),
                &scheduler
            ),
            1
        );
        assert_eq!(
            Execution::execute_on_global(
                || Err::<(), _>(SyntaxError::plain("global.failure", vec![]).into()),
                source.clone(),
                &scheduler,
            ),
            1
        );
        assert_eq!(
            Execution::execute_on_entity(
                |entity| {
                    assert_eq!(entity, 8);
                    Ok(37)
                },
                source.clone(),
                &8,
                &scheduler
            ),
            1
        );
        assert!(source.events().is_empty());
        assert_eq!(
            *scheduler.routes.borrow(),
            [
                "chunk nether -1 -2",
                "load overworld [-1, 70, 16] 2 Normal",
                "global",
                "entity 8"
            ]
        );
        for _ in 0..4 {
            scheduler.run_next();
        }
        assert_eq!(
            source.events(),
            [
                "failure chunk.failure",
                "radius ran",
                "failure global.failure"
            ]
        );
    }
}
