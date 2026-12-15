//! Budgeted command execution and frame-local scheduling.

use super::{
    core::CommandResultCallback,
    functions::InstantiatedFunction,
    tasks::{BuildContexts, CallFunction, ContextChain, ExecutionSource},
};
use std::{collections::VecDeque, sync::Arc};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ChainModifiers(u8);

impl ChainModifiers {
    pub const DEFAULT: Self = Self(0);

    pub const fn is_forked(self) -> bool {
        self.0 & 1 != 0
    }
    pub const fn set_forked(self) -> Self {
        Self(self.0 | 1)
    }
    pub const fn is_return(self) -> bool {
        self.0 & 2 != 0
    }
    pub const fn set_return(self) -> Self {
        Self(self.0 | 2)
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

pub type CustomModifierExecutor<S> =
    dyn Fn(S, Vec<S>, ContextChain<S>, ChainModifiers, &mut ExecutionControl<'_, S>) + Send + Sync;

pub fn with_error_handling<S: ExecutionSource>(
    run: impl Fn(
        S,
        ContextChain<S>,
        ChainModifiers,
        &mut ExecutionControl<'_, S>,
    ) -> crate::command_args::Result<()>
    + Send
    + Sync
    + 'static,
) -> Arc<CustomCommandExecutor<S>> {
    Arc::new(move |sender, stage, modifiers, output| {
        if let Err(error) = run(sender.clone(), stage, modifiers, output) {
            sender.handle_error(&error, modifiers.is_forked(), output.tracer());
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FrameControl {
    ClearQueue,
    DiscardAtDepth(usize),
}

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
        match self.frame_control {
            FrameControl::ClearQueue => context.queue.clear(),
            FrameControl::DiscardAtDepth(depth) => context.discard_at_depth_or_higher(depth),
        }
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
    pub fn current_frame_depth(&self) -> usize {
        self.current_frame_depth
    }

    pub fn set_tracer(&mut self, tracer: Option<Box<dyn TraceCallbacks>>) {
        self.tracer = tracer;
    }
    pub fn tracer(&mut self) -> Option<&mut (dyn TraceCallbacks + 'static)> {
        self.tracer.as_deref_mut()
    }
    pub fn close(&mut self) {
        if let Some(mut tracer) = self.tracer.take() {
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
        if self.pending.len() + self.queue.len() > Self::MAX_QUEUE_DEPTH {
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
        self.close();
    }
}
