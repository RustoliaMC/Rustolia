use crate::command_args::{Reader, SyntaxError};
use crate::command_exec::{
    core::CommandResultCallback,
    execution::{CommandQueueEntry, ExecutionContext, TraceCallbacks},
    functions::{FunctionCompiler, InstantiatedFunction},
    tasks::{ContextChain, Executable, ExecutionSource},
};
use crate::commands::{
    CommandSet, DispatchError, FunctionArguments, FunctionCall,
    vanilla::{Return, Schedule},
};
use crate::nbt::Compound;
use crate::packs::ResourceId;
use crate::server_services::functions::ServerFunctionLibrary;
use std::{
    cell::{Cell, RefCell},
    io,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

const MAX_REWARD_REENTRIES: usize = 32;

#[derive(Clone, Default)]
pub(in crate::play) struct Source {
    callback: CommandResultCallback,
    line: Arc<Mutex<Option<Arc<str>>>>,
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
        _: &SyntaxError,
        _: bool,
        _: Option<&mut (dyn TraceCallbacks + 'static)>,
    ) {
    }
}

struct Compiler<'a>(&'a crate::registry::RegistrySnapshot);

impl FunctionCompiler<Source> for Compiler<'_> {
    fn parse(
        &self,
        _: &Source,
        reader: &mut Reader<'_>,
    ) -> crate::command_args::Result<Option<ContextChain<Source>>> {
        let line = reader.remaining();
        if !crate::commands::function_command_root(line) {
            return Ok(None);
        }
        let line = line.strip_prefix("minecraft:").unwrap_or(line);
        match CommandSet::all().parse_for_dispatch(line, [0.; 3], self.0) {
            Ok(_) | Err(DispatchError::GiveLimit { .. }) => {}
            Err(DispatchError::Syntax(error)) => {
                return Err(reader.error("command.exception", vec![error.to_string()]));
            }
        }
        let line: Arc<str> = Arc::from(line);
        reader.reset(reader.input().len());
        Ok(Some(ContextChain::new(
            Vec::new(),
            Executable::Command(Arc::new(move |source: &Source| {
                *source.line.lock().unwrap() = Some(line.clone());
                Ok(1)
            })),
        )))
    }
}

type Function = Arc<crate::command_exec::functions::CommandFunction<Source>>;

#[derive(Clone, Default)]
pub(in crate::play) struct Library {
    inner: Arc<ServerFunctionLibrary<Source>>,
    single: Option<ResourceId>,
    worker: Option<Arc<super::vanilla::Runtime>>,
    registry: Option<Arc<crate::registry::RegistrySnapshot>>,
}

impl Library {
    pub(in crate::play) fn from_datapacks(
        overlay: &crate::datapack::DataPackOverlay,
        registry: Arc<crate::registry::RegistrySnapshot>,
    ) -> Self {
        Self {
            inner: Arc::new(ServerFunctionLibrary::from_datapacks(
                overlay,
                &Compiler(&registry),
                &Source::default(),
            )),
            single: None,
            worker: None,
            registry: Some(registry),
        }
    }

    pub(in crate::play) fn for_worker(&self, runtime: &Arc<super::vanilla::Runtime>) -> Self {
        Self {
            worker: Some(runtime.clone()),
            ..self.clone()
        }
    }

    // The server function worker uses the same console source for tags and
    // scheduled functions. Present a single function as a one-entry tag.
    pub(in crate::play) fn single_as_tag(&self, id: ResourceId) -> Self {
        Self {
            single: Some(id),
            ..self.clone()
        }
    }

    fn function(&self, id: &ResourceId) -> Option<&Function> {
        self.inner.function(id)
    }

    pub(in crate::play) fn functions(&self) -> &std::collections::BTreeMap<ResourceId, Function> {
        self.inner.functions()
    }

    pub(in crate::play) fn tag(&self, id: &ResourceId) -> &[Function] {
        if self.single.as_ref() == Some(id) {
            return self.function(id).map_or(&[], std::slice::from_ref);
        }
        self.inner.tag(id)
    }

    pub(in crate::play) fn tag_names(&self) -> impl Iterator<Item = &ResourceId> {
        self.inner.tag_names().chain(self.single.as_ref())
    }

    pub(super) fn validate_schedule(&self, call: &FunctionCall) -> io::Result<()> {
        let id = call.id.to_string().parse()?;
        if call.tag {
            if self.inner.tag_names().any(|name| name == &id) {
                return Ok(());
            }
            return Err(io::Error::other(format!("Unknown function tag #{id}")));
        }
        match self.function(&id).map(AsRef::as_ref) {
            Some(crate::command_exec::functions::CommandFunction::Plain(_)) => Ok(()),
            Some(crate::command_exec::functions::CommandFunction::Macro(_)) => Err(
                io::Error::other(format!("Cannot schedule macro function {id}")),
            ),
            None => Err(io::Error::other(format!("Unknown function {id}"))),
        }
    }
}

type Script = Arc<InstantiatedFunction<Source>>;

pub(in crate::play) struct Batches {
    scripts: Vec<Script>,
    worker: Option<Library>,
}

pub(in crate::play) fn instantiate(
    library: &Library,
    call: FunctionCall,
    worlds: Option<&crate::play::dimensions::Worlds>,
    budget: &Run,
) -> io::Result<Batches> {
    if budget.exhausted() || budget.cancelled() {
        return Err(limit());
    }
    let id = call.id.to_string().parse()?;
    let functions = if call.tag {
        if !library.tag_names().any(|name| name == &id) {
            return Err(io::Error::other(format!("Unknown function tag #{id}")));
        }
        library.tag(&id)
    } else {
        std::slice::from_ref(
            library
                .function(&id)
                .ok_or_else(|| io::Error::other(format!("Unknown function {id}")))?,
        )
    };
    let args = match call.arguments {
        FunctionArguments::None => None,
        FunctionArguments::Compound(value) => Some(value),
        FunctionArguments::Storage { id, path } => {
            let mut value = worlds
                .ok_or_else(|| io::Error::other("Command storage is unavailable"))?
                .data_source(&id)?;
            if let Some(path) = path {
                value = storage_path(value, &path)?;
            }
            Some(value)
        }
    };
    let scripts = functions
        .iter()
        .map(|function| {
            let registry = library.registry.as_ref().expect("loaded function registry");
            function.instantiate(args.as_ref(), &Compiler(registry))
        })
        .collect::<Result<_, _>>()
        .map_err(|error| io::Error::other(error.to_string()))?;
    Ok(Batches {
        scripts,
        worker: library.worker.as_ref().map(|_| library.clone()),
    })
}

fn command_line(script: &Script, index: usize) -> io::Result<Arc<str>> {
    let source = Source::default();
    let mut context = ExecutionContext::new(2, 1);
    context.queue_next(CommandQueueEntry {
        frame: context.top_frame(CommandResultCallback::EMPTY),
        action: script.entries()[index].bind(source.clone()),
    });
    context.run_command_queue();
    source
        .line
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| io::Error::other("Missing function command"))
}

fn storage_path(mut value: Compound, path: &str) -> io::Result<Compound> {
    use crate::commands::data::{Feedback, parse};
    let request = parse(&format!("get storage minecraft:arguments {path}"))?;
    if let Feedback::Pretty(text, _) = request.apply(&mut value, Compound::new())? {
        return crate::nbt::snbt::compound(&text);
    }
    Err(io::Error::other(
        "Expected a compound at the macro storage path",
    ))
}

thread_local! {
    static ACTIVE_BUDGET: RefCell<Option<Rc<Budget>>> = const { RefCell::new(None) };
    static REWARD_DEPTH: Cell<usize> = const { Cell::new(0) };
}

// Advancement rewards can reenter the player adapter synchronously. Native
// function calls and execute branches use the queue and never use this guard.
pub(super) struct RewardDepth;

impl RewardDepth {
    pub(super) fn enter() -> io::Result<Self> {
        REWARD_DEPTH.with(|depth| {
            if depth.get() == MAX_REWARD_REENTRIES {
                return Err(io::Error::other(
                    "Advancement reward recursion limit reached",
                ));
            }
            depth.set(depth.get() + 1);
            Ok(Self)
        })
    }
}

impl Drop for RewardDepth {
    fn drop(&mut self) {
        REWARD_DEPTH.with(|depth| depth.set(depth.get() - 1));
    }
}

pub(super) struct BudgetScope(Option<Rc<Budget>>);

impl Drop for BudgetScope {
    fn drop(&mut self) {
        ACTIVE_BUDGET.with(|active| active.replace(self.0.take()));
    }
}

struct Budget {
    remaining: Cell<usize>,
    fork_limit: usize,
}

impl Budget {
    fn new(rules: crate::gamerules::GameRules) -> Self {
        Self {
            remaining: Cell::new(rules.max_command_sequence_length.max(1) as usize),
            fork_limit: rules.max_command_forks.max(0) as usize,
        }
    }
}

pub(in crate::play) struct Run {
    depth: usize,
    budget: Option<Rc<Budget>>,
    stop: Option<Arc<AtomicBool>>,
    pub(in crate::play) result: Option<i32>,
    worker: Option<Library>,
}

impl Default for Run {
    fn default() -> Self {
        Self {
            depth: 0,
            budget: None,
            stop: None,
            result: None,
            worker: None,
        }
    }
}

impl Run {
    pub(in crate::play) fn until(stop: Option<Arc<AtomicBool>>) -> Self {
        Self {
            stop,
            ..Self::default()
        }
    }

    pub(in crate::play) fn initialize(&mut self, rules: crate::gamerules::GameRules) {
        self.budget
            .get_or_insert_with(|| Rc::new(Budget::new(rules)));
    }

    pub(super) fn scope(&mut self, rules: crate::gamerules::GameRules) -> BudgetScope {
        ACTIVE_BUDGET.with(|active| {
            if let Some(budget) = active.borrow().as_ref() {
                self.budget = Some(budget.clone());
            }
            self.initialize(rules);
            BudgetScope(active.replace(self.budget.clone()))
        })
    }

    fn cancelled(&self) -> bool {
        self.stop
            .as_ref()
            .is_some_and(|stop| stop.load(Ordering::Acquire))
    }

    pub(in crate::play) fn cost(&self) -> io::Result<()> {
        let budget = self.budget.as_ref().expect("command budget initialized");
        if self.cancelled() {
            return Err(limit());
        }
        budget
            .remaining
            .set(budget.remaining.get().checked_sub(1).ok_or_else(limit)?);
        Ok(())
    }

    pub(super) fn exhausted(&self) -> bool {
        self.budget
            .as_ref()
            .is_some_and(|budget| budget.remaining.get() == 0)
    }

    pub(in crate::play) fn fork_limit(&self) -> usize {
        self.budget
            .as_ref()
            .expect("command budget initialized")
            .fork_limit
    }

    pub(in crate::play) fn is_nested(&self) -> bool {
        self.depth != 0
    }

    pub(in crate::play) fn schedule_worker(&mut self, request: Schedule) -> Option<super::team::Reply> {
        let library = self.worker.as_ref()?;
        let reply = library.worker.as_ref()?.schedule(library, request);
        self.result = (!reply.failed).then_some(reply.value);
        Some(reply)
    }

    pub(in crate::play) fn with_frames<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> io::Result<T>,
    ) -> io::Result<T> {
        let depth = self.depth;
        let worker = self.worker.clone();
        let result = f(self);
        self.depth = depth;
        self.worker = worker;
        if result.is_err() {
            self.result = None;
        }
        result
    }
}

#[derive(Debug)]
pub(super) struct CommandLimit;

impl std::fmt::Display for CommandLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Command execution limit reached")
    }
}

impl std::error::Error for CommandLimit {}

fn limit() -> io::Error {
    io::Error::other(CommandLimit)
}

pub(in crate::play) enum Work<S> {
    Command(Arc<str>, S),
    FunctionDone(usize),
    Store(Vec<super::execute::BoundStore>),
}

/// Continuations retain the next line or branch. Each child executes before
/// its parent's continuation, and a function return unwinds its own batch.
pub(in crate::play) struct Queue<S> {
    steps: Vec<Step<S>>,
    returning: bool,
}

enum Step<S> {
    Command(Arc<str>, S),
    Function(FunctionFrame<S>),
    Branch(BranchFrame<S>),
    Store(Vec<super::execute::BoundStore>),
    Return,
}

struct FunctionFrame<S> {
    source: S,
    batches: std::vec::IntoIter<Script>,
    current: Option<(Script, usize)>,
    count: usize,
    returned: Option<i32>,
    report: bool,
    worker: Option<Library>,
    previous_worker: Option<Library>,
}

struct BranchFrame<S> {
    input: Arc<str>,
    sources: std::vec::IntoIter<S>,
    forked: bool,
    started: bool,
    succeeded: i32,
}

impl<S: Clone> Queue<S> {
    pub(crate) fn new() -> Self {
        Self {
            steps: Vec::new(),
            returning: false,
        }
    }

    pub(crate) fn did_return(&self) -> bool {
        self.returning
    }

    pub(in crate::play) fn in_fork(&self) -> bool {
        self.steps
            .iter()
            .any(|step| matches!(step, Step::Branch(frame) if frame.forked))
    }

    pub(crate) fn command(&mut self, input: Arc<str>, source: S) {
        self.steps.push(Step::Command(input, source));
    }

    pub(crate) fn store_result(&mut self, stores: Vec<super::execute::BoundStore>) -> bool {
        if stores.is_empty() {
            return false;
        }
        self.steps.push(Step::Store(stores));
        true
    }

    pub(crate) fn returning(&mut self, action: Return, source: S, run: &mut Run) {
        match action {
            Return::Value(value) => {
                run.result = Some(value);
                self.returning = true;
            }
            Return::Fail => {
                run.result = None;
                self.returning = true;
            }
            Return::Run(input) => {
                self.steps.push(Step::Return);
                self.command(
                    input.strip_prefix("minecraft:").unwrap_or(&input).into(),
                    source,
                );
            }
        }
    }

    pub(crate) fn function(&mut self, batches: Batches, source: S, run: &mut Run) {
        let previous_worker = run.worker.clone();
        let report = self.steps.is_empty() || !run.is_nested();
        run.depth += 1;
        self.steps.push(Step::Function(FunctionFrame {
            source,
            batches: batches.scripts.into_iter(),
            current: None,
            count: 0,
            returned: None,
            report,
            worker: batches.worker,
            previous_worker,
        }));
    }

    pub(crate) fn branches(&mut self, input: String, sources: Vec<S>, forked: bool) {
        self.steps.push(Step::Branch(BranchFrame {
            input: input.into(),
            sources: sources.into_iter(),
            forked,
            started: false,
            succeeded: 0,
        }));
    }

    pub(crate) fn next(&mut self, run: &mut Run) -> io::Result<Option<Work<S>>> {
        if run.cancelled() {
            self.steps.clear();
            return Ok(None);
        }
        while let Some(step) = self.steps.pop() {
            match step {
                Step::Command(input, source) => {
                    if run.exhausted() || run.cancelled() {
                        return Err(limit());
                    }
                    return Ok(Some(Work::Command(input, source)));
                }
                Step::Return => self.returning = true,
                Step::Store(stores) => return Ok(Some(Work::Store(stores))),
                Step::Branch(mut frame) => {
                    if self.returning {
                        continue;
                    }
                    if frame.started && run.result.is_some() {
                        frame.succeeded = frame.succeeded.saturating_add(1);
                    }
                    if let Some(source) = frame.sources.next() {
                        frame.started = true;
                        let input = frame.input.clone();
                        self.steps.push(Step::Branch(frame));
                        self.command(input, source);
                    } else if frame.forked || !frame.started {
                        run.result = (frame.succeeded > 0).then_some(frame.succeeded);
                    }
                }
                Step::Function(mut frame) => {
                    if self.returning {
                        frame.returned = run.result;
                        frame.current = None;
                        self.returning = false;
                    }
                    if frame.current.is_none()
                        && let Some(script) = frame.batches.next()
                    {
                        run.cost()?;
                        frame.current = Some((script, 0));
                        frame.returned = None;
                        if frame.worker.is_some() {
                            run.worker.clone_from(&frame.worker);
                        }
                    }
                    if let Some((script, index)) = &mut frame.current
                        && *index < script.entries().len()
                    {
                        if run.exhausted() {
                            return Err(limit());
                        }
                        let line = command_line(script, *index)?;
                        *index += 1;
                        if *index == script.entries().len() {
                            frame.current = None;
                        }
                        let source = frame.source.clone();
                        frame.count += 1;
                        self.steps.push(Step::Function(frame));
                        self.command(line, source);
                    } else if frame.batches.len() > 0 {
                        frame.current = None;
                        self.steps.push(Step::Function(frame));
                    } else {
                        run.depth -= 1;
                        run.worker = frame.previous_worker;
                        run.result = frame.returned;
                        if frame.report {
                            return Ok(Some(Work::FunctionDone(frame.count)));
                        }
                    }
                }
            }
        }
        Ok(None)
    }
}

#[test]
fn datapack_functions_compile_tags_macros_and_schedule() -> io::Result<()> {
    use crate::commands::{FunctionArguments, FunctionCall};
    use crate::data_core::Identifier;
    use crate::datapack::{DataPackOverlay, tests::write_pack};

    let world = tempfile::tempdir()?;
    write_pack(
        world.path(),
        "demo",
        None,
        &[
            ("demo/function/nested/load.mcfunction", "say ready\n"),
            (
                "demo/function/reschedule.mcfunction",
                "schedule function demo:reschedule 1t\n",
            ),
            (
                "demo/function/macro.mcfunction",
                "$say $(message) x$(count)\n",
            ),
            (
                "demo/function/recurse.mcfunction",
                "function demo:recurse\n",
            ),
            (
                "minecraft/tags/function/load.json",
                r#"{"values":["demo:nested/load"]}"#,
            ),
        ],
    )?;
    let packs = DataPackOverlay::discover(world.path(), &[], &[])?;
    let library = Library::from_datapacks(&packs.overlay, Arc::new(crate::registry::heightmap_registry()));
    let call = |id: &str, tag, arguments| FunctionCall {
        id: Identifier::parse(id).unwrap(),
        tag,
        arguments,
    };
    let run = Run::default();
    let loading = instantiate(
        &library,
        call("minecraft:load", true, FunctionArguments::None),
        None,
        &run,
    )?;
    assert_eq!(command_line(&loading.scripts[0], 0)?.as_ref(), "say ready");
    assert!(
        instantiate(
            &library,
            call(
                "demo:macro",
                false,
                FunctionArguments::Compound(crate::nbt::snbt::compound("{count:3}")?)
            ),
            None,
            &run,
        )
        .err()
        .unwrap()
        .to_string()
        .contains("Missing argument")
    );
    let macro_lines = instantiate(
        &library,
        call(
            "demo:macro",
            false,
            FunctionArguments::Compound(crate::nbt::snbt::compound(
                r#"{message:"hello world",count:3}"#,
            )?),
        ),
        None,
        &run,
    )?;
    assert_eq!(
        command_line(&macro_lines.scripts[0], 0)?.as_ref(),
        "say hello world x3"
    );

    let runtime = Arc::new(super::vanilla::Runtime::default());
    let worker_library = library.for_worker(&runtime);
    let mut worker_run = Run::default();
    let id = "demo:reschedule";
    let worker_commands = instantiate(
        &worker_library.single_as_tag(id.parse()?),
        call(id, true, FunctionArguments::None),
        None,
        &worker_run,
    )?;
    worker_run.initialize(crate::gamerules::GameRules::default());
    let mut queue = Queue::new();
    queue.function(worker_commands, (), &mut worker_run);
    let Some(Work::Command(input, ())) = queue.next(&mut worker_run)? else {
        panic!("expected the scheduled function line");
    };
    let args = input.strip_prefix("schedule ").unwrap();
    let request = crate::commands::vanilla::parse_schedule(args).map_err(io::Error::other)?;
    worker_run.cost()?;
    worker_run.schedule_worker(request).unwrap().console()?;
    assert!(matches!(
        queue.next(&mut worker_run)?,
        Some(Work::FunctionDone(1))
    ));
    assert!(runtime.ready(0).is_empty());
    assert_eq!(runtime.ready(1), [call(id, false, FunctionArguments::None)]);
    Ok(())
}

#[cfg(test)]
fn test_batches(entries: &[&str]) -> Batches {
    let registry = crate::registry::heightmap_registry();
    let compiler = Compiler(&registry);
    Batches {
        scripts: entries
            .iter()
            .map(|text| {
                crate::command_exec::functions::CommandFunction::from_text(
                    "demo:test",
                    &compiler,
                    &Source::default(),
                    text,
                )
                .unwrap()
                .instantiate(None, &compiler)
                .unwrap()
            })
            .collect(),
        worker: None,
    }
}

#[test]
fn queued_returns_unwind_only_the_current_function() -> io::Result<()> {
    use crate::commands::vanilla::parse_return;
    let mut queue = Queue::new();
    let mut run = Run::default();
    run.initialize(crate::gamerules::GameRules::default());
    queue.function(
        test_batches(&[
            "function demo:inner\nsay after\nreturn run say result\nsay unreachable",
            "return fail\nsay unreachable",
        ]),
        (),
        &mut run,
    );

    let mut seen = Vec::new();
    loop {
        match queue.next(&mut run)? {
            Some(Work::Command(input, ())) => {
                seen.push(input.clone());
                if input.starts_with("function ") {
                    queue.function(test_batches(&["return 31\nsay unreachable"]), (), &mut run);
                } else if let Some(action) = input.strip_prefix("return ") {
                    queue.returning(
                        parse_return(action).map_err(io::Error::other)?,
                        (),
                        &mut run,
                    );
                } else {
                    if input.as_ref() == "say after" {
                        assert_eq!(run.result, Some(31));
                    }
                    run.cost()?;
                    run.result = Some(-5);
                }
            }
            Some(Work::FunctionDone(count)) => {
                assert_eq!(count, 4);
                break;
            }
            Some(Work::Store(_)) | None => panic!("missing function completion"),
        }
    }
    assert_eq!(
        seen.iter().map(AsRef::as_ref).collect::<Vec<_>>(),
        [
            "function demo:inner",
            "return 31",
            "say after",
            "return run say result",
            "say result",
            "return fail",
        ]
    );
    assert_eq!(run.result, None);
    assert!(!run.is_nested());
    Ok(())
}

#[test]
fn rule_budget_stops_recursive_queue_without_a_stack_limit() -> io::Result<()> {
    let mut run = Run::default();
    run.initialize(crate::gamerules::GameRules {
        max_command_sequence_length: 11_000,
        max_command_forks: 0,
        ..Default::default()
    });
    let mut queue = Queue::new();
    let mut calls = 0;
    let script = test_batches(&["function demo:recurse"])
        .scripts
        .pop()
        .unwrap();
    let recursive_call = || Batches {
        scripts: vec![script.clone()],
        worker: None,
    };
    let result = run.with_frames(|run| {
        queue.function(recursive_call(), (), run);
        while let Some(Work::Command(_, ())) = queue.next(run)? {
            calls += 1;
            queue.function(recursive_call(), (), run);
        }
        Ok(())
    });
    assert_eq!(calls, 10_999);
    assert!(result.unwrap_err().to_string().contains("limit"));
    assert!(!run.is_nested());
    assert_eq!(run.fork_limit(), 0);

    let mut run = Run::default();
    run.initialize(crate::gamerules::GameRules {
        max_command_sequence_length: 0,
        ..Default::default()
    });
    assert!(run.cost().is_ok());
    assert!(run.cost().is_err());
    Ok(())
}

#[test]
fn static_function_commands_validate_nested_arguments_before_loading() {
    use crate::command_exec::functions::{CommandFunction, FunctionLoadError};

    let registry = crate::registry::heightmap_registry();
    let error = CommandFunction::from_text(
        "demo:static",
        &Compiler(&registry),
        &Source::default(),
        "say beginning\n# comment\nexecute as @s run kill @e[limit=0]",
    )
    .err()
    .unwrap();
    assert!(matches!(error, FunctionLoadError::Command { line: 3, .. }));
    assert!(error.to_string().contains("demo:static"));
}

#[test]
fn invalid_macro_arguments_prevent_all_entries_from_being_queued() -> io::Result<()> {
    use crate::command_exec::functions::CommandFunction;

    let registry = crate::registry::heightmap_registry();
    let compiler = Compiler(&registry);
    let function = CommandFunction::from_text(
        "demo:macro_validation",
        &compiler,
        &Source::default(),
        "say beginning\n# comment\n$give @s $(item)",
    )
    .map_err(io::Error::other)?;
    let arguments = crate::nbt::snbt::compound(r#"{item:"minecraft:stone["}"#)?;
    let error = function.instantiate(Some(&arguments), &compiler).err().unwrap().to_string();
    assert!(error.contains("demo:macro_validation"), "{error}");
    assert!(error.contains("line 3"), "{error}");
    assert!(error.contains("give @s minecraft:stone["), "{error}");
    let arguments = crate::nbt::snbt::compound(r#"{item:"minecraft:stone"}"#)?;
    let script = function.instantiate(Some(&arguments), &compiler).map_err(io::Error::other)?;
    assert_eq!(command_line(&script, 0)?.as_ref(), "say beginning");
    assert_eq!(command_line(&script, 1)?.as_ref(), "give @s minecraft:stone");
    Ok(())
}

#[test]
fn macro_parse_failure_keeps_earlier_storage_mutation_from_running() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    crate::datapack::tests::write_pack(
        root.path(),
        "functions",
        None,
        &[
            (
                "demo/function/macro_validation.mcfunction",
                "data merge storage demo:proof {ran:1b}\n$give @s $(item)\n",
            ),
            (
                "demo/function/static_validation.mcfunction",
                "data merge storage demo:proof {ran:1b}\nfunction demo:missing with storage demo:proof invalid[\n",
            ),
        ],
    )?;
    let registry = Arc::new(crate::registry::RegistrySnapshot::load(
        crate::registry::VANILLA_SNAPSHOT,
    )?);
    let server = crate::play::LocalServer::with_settings(
        root.path(), 0, registry, crate::play::PlaySettings::default(),
    )?;
    assert!(!server.world.function_library().functions()
        .contains_key(&"demo:static_validation".parse()?));

    server.world_command("data merge storage demo:proof {ran:0b}")?;
    let error = server
        .world_command(r#"function demo:macro_validation {item:"minecraft:stone["}"#)
        .unwrap_err()
        .to_string();
    assert!(error.contains("demo:macro_validation") && error.contains("line 2"), "{error}");
    let result = server.world_command("data get storage demo:proof ran")?;
    assert!(result.contains("0b"), "{result}");
    Ok(())
}
