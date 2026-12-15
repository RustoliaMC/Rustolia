//! Command-chain stages, function calls, and incremental queue continuations.

use super::{
    core::CommandResultCallback,
    execution::{
        ChainModifiers, CommandQueueEntry, CustomCommandExecutor, CustomModifierExecutor,
        EntryAction, ExecutionContext, ExecutionControl, Frame, TraceCallbacks, UnboundEntryAction,
    },
    functions::InstantiatedFunction,
};
use crate::command_args::{Result, SyntaxError};
use std::sync::Arc;

pub trait ExecutionSource: Clone + Send + Sync + 'static {
    fn callback(&self) -> CommandResultCallback;
    fn with_callback(self, callback: CommandResultCallback) -> Self;
    fn handle_error(
        &self,
        error: &SyntaxError,
        forked: bool,
        tracer: Option<&mut (dyn TraceCallbacks + 'static)>,
    );
}

type RedirectModifier<S> = dyn Fn(&S) -> Result<Vec<S>> + Send + Sync;
type Command<S> = dyn Fn(&S) -> Result<i32> + Send + Sync;

pub enum Redirect<S> {
    PassThrough,
    Modify(Arc<RedirectModifier<S>>),
    Custom(Arc<CustomModifierExecutor<S>>),
}

pub struct ModifierStage<S> {
    pub forked: bool,
    pub redirect: Redirect<S>,
}

pub enum Executable<S> {
    Command(Arc<Command<S>>),
    Custom(Arc<CustomCommandExecutor<S>>),
}

struct Stages<S> {
    modifiers: Vec<ModifierStage<S>>,
    executable: Executable<S>,
}

/// A cursor into the flattened parse chain. Parser adapters can capture parsed
/// arguments in the closures when constructing each stage.
pub struct ContextChain<S> {
    stages: Arc<Stages<S>>,
    index: usize,
}

impl<S> Clone for ContextChain<S> {
    fn clone(&self) -> Self {
        Self {
            stages: self.stages.clone(),
            index: self.index,
        }
    }
}

impl<S> ContextChain<S> {
    pub fn new(modifiers: Vec<ModifierStage<S>>, executable: Executable<S>) -> Self {
        Self {
            stages: Arc::new(Stages {
                modifiers,
                executable,
            }),
            index: 0,
        }
    }
    pub fn modifier(&self) -> Option<&ModifierStage<S>> {
        self.stages.modifiers.get(self.index)
    }
    pub fn executable(&self) -> Option<&Executable<S>> {
        self.modifier().is_none().then_some(&self.stages.executable)
    }
    pub fn next_stage(&self) -> Option<Self> {
        self.modifier().map(|_| Self {
            stages: self.stages.clone(),
            index: self.index + 1,
        })
    }
}

pub struct BuildContexts<S> {
    command_input: Arc<str>,
    command: ContextChain<S>,
}

impl<S: ExecutionSource> BuildContexts<S> {
    pub fn new(command_input: impl Into<String>, command: ContextChain<S>) -> Self {
        Self {
            command_input: Arc::from(command_input.into()),
            command,
        }
    }

    pub fn execute(
        &self,
        original_source: S,
        mut sources: Vec<S>,
        context: &mut ExecutionContext<S>,
        frame: Frame,
        mut modifiers: ChainModifiers,
    ) {
        let mut stage = self.command.clone();
        while let Some(modifier) = stage.modifier() {
            if modifier.forked {
                modifiers = modifiers.set_forked();
            }
            match &modifier.redirect {
                Redirect::PassThrough => {}
                Redirect::Custom(run) => {
                    run(
                        original_source,
                        sources,
                        stage.clone(),
                        modifiers,
                        &mut ExecutionControl::new(context, frame),
                    );
                    return;
                }
                Redirect::Modify(run) => {
                    context.increment_cost();
                    let mut next = Vec::new();
                    let fork_limit = context.fork_limit();
                    for source in sources {
                        let new_sources = match run(&source) {
                            Ok(sources) => sources,
                            Err(_) if modifiers.is_forked() => Vec::new(),
                            Err(error) => {
                                source.handle_error(&error, false, context.tracer());
                                return;
                            }
                        };
                        if next.len() + new_sources.len() >= fork_limit.max(0) as usize {
                            let error = SyntaxError::plain(
                                "command.forkLimit",
                                vec![fork_limit.to_string()],
                            );
                            original_source.handle_error(
                                &error,
                                modifiers.is_forked(),
                                context.tracer(),
                            );
                            return;
                        }
                        next.extend(new_sources);
                    }
                    sources = next;
                }
            }
            stage = stage.next_stage().expect("modifier has a following stage");
        }

        if sources.is_empty() {
            if modifiers.is_return() {
                context.queue_next(CommandQueueEntry {
                    frame,
                    action: FallthroughTask::instance(),
                });
            }
            return;
        }

        match stage.executable().expect("last stage is executable") {
            Executable::Custom(run) => {
                let mut output = ExecutionControl::new(context, frame);
                for source in sources {
                    run(source, stage.clone(), modifiers, &mut output);
                }
            }
            Executable::Command(run) => {
                if modifiers.is_return() {
                    sources.truncate(1);
                    let source = sources.pop().expect("source list is nonempty");
                    let callback = CommandResultCallback::chain(
                        source.callback(),
                        frame.return_value_consumer.clone(),
                    );
                    sources.push(source.with_callback(callback));
                }
                let run = run.clone();
                let input = self.command_input.clone();
                ContinuationTask::schedule(context, frame, sources, move |frame, source| {
                    let run = run.clone();
                    let input = input.clone();
                    CommandQueueEntry::new(frame, move |context, frame| {
                        context.increment_cost();
                        let forked = modifiers.is_forked();
                        let callback = source.callback();
                        let result = match run(&source) {
                            Ok(value) => {
                                callback.on_success(value);
                                if forked { 1 } else { value }
                            }
                            Err(error) => {
                                callback.on_failure();
                                if !forked {
                                    source.handle_error(&error, false, context.tracer());
                                    return;
                                }
                                0
                            }
                        };
                        if let Some(tracer) = context.tracer() {
                            tracer.on_return(frame.depth, &input, result);
                        }
                    })
                });
            }
        }
    }

    fn start(&self, sender: S, context: &mut ExecutionContext<S>, frame: Frame) {
        if let Some(tracer) = context.tracer() {
            tracer.on_command(frame.depth, &self.command_input);
        }
        self.execute(
            sender.clone(),
            vec![sender],
            context,
            frame,
            ChainModifiers::DEFAULT,
        );
    }

    pub fn top_level(self, source: S) -> EntryAction<S> {
        Box::new(move |context, frame| self.start(source, context, frame))
    }

    pub fn unbound(self) -> UnboundEntryAction<S> {
        UnboundEntryAction::new(move |source, context, frame| self.start(source, context, frame))
    }

    pub fn continuation(
        self,
        original: S,
        sources: Vec<S>,
        modifiers: ChainModifiers,
    ) -> EntryAction<S> {
        Box::new(move |context, frame| self.execute(original, sources, context, frame, modifiers))
    }
}

impl<S> std::fmt::Display for BuildContexts<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.command_input)
    }
}

pub struct CallFunction<S> {
    function: Arc<InstantiatedFunction<S>>,
    result: CommandResultCallback,
    return_parent_frame: bool,
}

impl<S: ExecutionSource> CallFunction<S> {
    pub fn new(
        function: Arc<InstantiatedFunction<S>>,
        result: CommandResultCallback,
        return_parent_frame: bool,
    ) -> Self {
        Self {
            function,
            result,
            return_parent_frame,
        }
    }

    pub fn unbound(self) -> UnboundEntryAction<S> {
        UnboundEntryAction::new(move |sender, context, frame| self.execute(sender, context, frame))
    }

    pub fn execute(&self, sender: S, context: &mut ExecutionContext<S>, frame: Frame) {
        context.increment_cost();
        if let Some(tracer) = context.tracer() {
            tracer.on_call(
                frame.depth,
                self.function.id(),
                self.function.entries().len(),
            );
        }
        let depth = frame.depth + 1;
        let frame_control = if self.return_parent_frame {
            frame.frame_control
        } else {
            context.frame_control_for_depth(depth)
        };
        let child = Frame {
            depth,
            return_value_consumer: self.result.clone(),
            frame_control,
        };
        let function = self.function.clone();
        let count = function.entries().len();
        ContinuationTask::schedule(context, child, 0..count, move |frame, index| {
            CommandQueueEntry {
                frame,
                action: function.entries()[index].bind(sender.clone()),
            }
        });
    }
}

pub struct ContinuationTask;

impl ContinuationTask {
    pub fn schedule<S: 'static, P: 'static>(
        context: &mut ExecutionContext<S>,
        frame: Frame,
        arguments: impl IntoIterator<Item = P, IntoIter: ExactSizeIterator + Send + 'static>,
        factory: impl Fn(Frame, P) -> CommandQueueEntry<S> + Send + 'static,
    ) {
        let arguments = arguments.into_iter();
        if arguments.len() <= 2 {
            for arg in arguments {
                context.queue_next(factory(frame.clone(), arg));
            }
        } else {
            context.queue_next(Self::entry(frame, arguments, factory));
        }
    }

    fn entry<S: 'static, P: 'static>(
        frame: Frame,
        mut arguments: impl ExactSizeIterator<Item = P> + Send + 'static,
        factory: impl Fn(Frame, P) -> CommandQueueEntry<S> + Send + 'static,
    ) -> CommandQueueEntry<S> {
        CommandQueueEntry::new(frame, move |context, frame| {
            let arg = arguments.next().expect("continuation has an argument");
            context.queue_next(factory(frame.clone(), arg));
            if arguments.len() != 0 {
                context.queue_next(Self::entry(frame, arguments, factory));
            }
        })
    }
}

pub struct FallthroughTask;

impl FallthroughTask {
    pub fn instance<S>() -> EntryAction<S> {
        Box::new(|context, frame| {
            frame.return_failure();
            frame.discard(context);
        })
    }
}

pub struct IsolatedCall;

impl IsolatedCall {
    pub fn action<S>(
        producer: impl FnOnce(&mut ExecutionControl<'_, S>) + Send + 'static,
        output: CommandResultCallback,
    ) -> EntryAction<S> {
        Box::new(move |context, frame| {
            let depth = frame.depth + 1;
            let frame = Frame {
                depth,
                return_value_consumer: output,
                frame_control: context.frame_control_for_depth(depth),
            };
            producer(&mut ExecutionControl::new(context, frame));
        })
    }
}
