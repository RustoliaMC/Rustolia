use super::recover;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Debug)]
struct PluginData {
    name: String,
    enabled: AtomicBool,
}

/// A plugin handle. Clones share identity and enabled state.
#[derive(Debug, Clone)]
pub struct Plugin(Arc<PluginData>);

impl Plugin {
    pub fn new(name: impl Into<String>) -> Self {
        Self(Arc::new(PluginData {
            name: name.into(),
            enabled: AtomicBool::new(true),
        }))
    }
    pub fn name(&self) -> &str {
        &self.0.name
    }
    pub fn is_enabled(&self) -> bool {
        self.0.enabled.load(Ordering::Acquire)
    }
    pub fn set_enabled(&self, enabled: bool) {
        self.0.enabled.store(enabled, Ordering::Release);
    }
    pub(crate) fn same_plugin(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionState {
    Idle,
    Running,
    Finished,
    Cancelled,
    CancelledRunning,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelledState {
    CancelledByCaller,
    CancelledAlready,
    Running,
    AlreadyExecuted,
    NextRunsCancelled,
    NextRunsCancelledAlready,
}

pub type TaskCallback = Box<dyn FnMut(ScheduledTask) + Send + 'static>;
pub type RetiredCallback = Box<dyn FnOnce() + Send + 'static>;

struct Callbacks {
    run: TaskCallback,
    retired: Option<RetiredCallback>,
}

struct State {
    execution: ExecutionState,
    callbacks: Option<Callbacks>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TaskScope {
    Unrestricted,
    Location,
    Entity,
}

struct Task {
    plugin: Plugin,
    repeating: bool,
    state: Mutex<State>,
    on_idle_cancel: Option<Box<dyn Fn() + Send + Sync>>,
}

/// A thread-safe handle to a scheduled operation.
#[derive(Clone)]
pub struct ScheduledTask(Arc<Task>);

impl std::fmt::Debug for ScheduledTask {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScheduledTask")
            .field("plugin", self.owning_plugin())
            .field("repeating", &self.is_repeating_task())
            .field("execution_state", &self.execution_state())
            .finish()
    }
}

impl ScheduledTask {
    pub(super) fn new(
        plugin: Plugin,
        repeating: bool,
        run: TaskCallback,
        retired: Option<RetiredCallback>,
    ) -> Self {
        Self::with_callbacks(plugin, repeating, run, retired, None)
    }

    pub(super) fn new_async(
        plugin: Plugin,
        repeating: bool,
        run: TaskCallback,
        cancel: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self::with_callbacks(plugin, repeating, run, None, Some(Box::new(cancel)))
    }

    fn with_callbacks(
        plugin: Plugin,
        repeating: bool,
        run: TaskCallback,
        retired: Option<RetiredCallback>,
        cancel: Option<Box<dyn Fn() + Send + Sync>>,
    ) -> Self {
        Self(Arc::new(Task {
            plugin,
            repeating,
            on_idle_cancel: cancel,
            state: Mutex::new(State {
                execution: ExecutionState::Idle,
                callbacks: Some(Callbacks { run, retired }),
            }),
        }))
    }

    pub fn owning_plugin(&self) -> &Plugin {
        &self.0.plugin
    }
    pub fn is_repeating_task(&self) -> bool {
        self.0.repeating
    }
    pub fn execution_state(&self) -> ExecutionState {
        recover(self.0.state.lock()).execution
    }
    pub fn is_cancelled(&self) -> bool {
        matches!(
            self.execution_state(),
            ExecutionState::Cancelled | ExecutionState::CancelledRunning
        )
    }

    pub fn cancel(&self) -> CancelledState {
        let mut state = recover(self.0.state.lock());
        match state.execution {
            ExecutionState::Idle => {
                state.execution = ExecutionState::Cancelled;
                let callbacks = state.callbacks.take();
                drop(state);
                if let Some(cancel) = &self.0.on_idle_cancel {
                    cancel();
                }
                drop(callbacks);
                CancelledState::CancelledByCaller
            }
            ExecutionState::Running if self.0.repeating => {
                state.execution = ExecutionState::CancelledRunning;
                CancelledState::NextRunsCancelled
            }
            ExecutionState::Running => CancelledState::Running,
            ExecutionState::Finished => CancelledState::AlreadyExecuted,
            ExecutionState::Cancelled => CancelledState::CancelledAlready,
            ExecutionState::CancelledRunning => CancelledState::NextRunsCancelledAlready,
        }
    }

    pub(super) fn invoke(&self, retired: bool, scope: TaskScope) -> bool {
        let mut state = recover(self.0.state.lock());
        if state.execution != ExecutionState::Idle {
            return false;
        }
        if scope != TaskScope::Unrestricted && !self.owning_plugin().is_enabled() {
            if scope == TaskScope::Entity {
                drop(state);
                self.cancel();
            }
            return false;
        }
        let Some(mut callbacks) = state.callbacks.take() else {
            return false;
        };
        state.execution = ExecutionState::Running;
        drop(state);

        let result = catch_unwind(AssertUnwindSafe(|| {
            if retired {
                if let Some(retired) = callbacks.retired.take() {
                    retired();
                }
            } else {
                (callbacks.run)(self.clone());
            }
        }));
        if result.is_err() {
            eprintln!(
                "Scheduled task for {} panicked",
                self.owning_plugin().name()
            );
        }

        let mut state = recover(self.0.state.lock());
        if !self.0.repeating && !retired {
            state.execution = ExecutionState::Finished;
        } else if retired
            || (scope != TaskScope::Unrestricted && !self.owning_plugin().is_enabled())
        {
            state.execution = ExecutionState::Cancelled;
        } else if state.execution == ExecutionState::CancelledRunning {
            // The Canvas location scheduler clears callbacks but leaves this state
            // in its failed executing-to-idle comparison. Other schedulers finalize it.
            if scope != TaskScope::Location {
                state.execution = ExecutionState::Cancelled;
            }
        } else {
            state.execution = ExecutionState::Idle;
            state.callbacks = Some(callbacks);
            return true;
        }
        false
    }
}
