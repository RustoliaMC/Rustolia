use crate::command_args::{Reader, SyntaxError};
use crate::command_exec::{
    core::CommandResultCallback,
    execution::{ExecutionContext, QueueOutcome, TraceCallbacks},
    functions::FunctionCompiler,
    tasks::{ContextChain, Executable, ExecutionSource},
};
use crate::commands::{
    FunctionArguments, FunctionCall,
    vanilla::{Return, parse_return, parse_schedule},
};
use crate::nbt::Compound;
use crate::packs::ResourceId;
use crate::server_services::functions::{ServerFunctionLibrary, ServerFunctionManager};
use std::{
    cell::Cell,
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

const MAX_DEPTH: usize = 32;
const COMMAND_LIMIT: usize = 10_000;

#[derive(Clone, Default)]
pub(in crate::play) struct Source {
    callback: CommandResultCallback,
    lines: Arc<Mutex<Vec<Arc<str>>>>,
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

pub(in crate::play) struct Compiler;

impl FunctionCompiler<Source> for Compiler {
    fn parse(
        &self,
        _: &Source,
        reader: &mut Reader<'_>,
    ) -> crate::command_args::Result<Option<ContextChain<Source>>> {
        let line = reader.remaining();
        if !crate::commands::function_command_root(line) {
            return Ok(None);
        }
        let line: Arc<str> = Arc::from(line.strip_prefix("minecraft:").unwrap_or(line));
        reader.reset(reader.input().len());
        Ok(Some(ContextChain::new(
            Vec::new(),
            Executable::Command(Arc::new(move |source: &Source| {
                source.lines.lock().unwrap().push(line.clone());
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
}

impl Library {
    pub(in crate::play) fn from_datapacks(
        overlay: &crate::datapack::DataPackOverlay,
        compiler: &Compiler,
        source: &Source,
    ) -> Self {
        Self {
            inner: Arc::new(ServerFunctionLibrary::from_datapacks(
                overlay, compiler, source,
            )),
            single: None,
            worker: None,
        }
    }

    pub(in crate::play) fn for_worker(&self, runtime: &Arc<super::vanilla::Runtime>) -> Self {
        Self {
            worker: Some(runtime.clone()),
            ..self.clone()
        }
    }

    pub(in crate::play) fn worker(&self) -> Option<&Arc<super::vanilla::Runtime>> {
        self.worker.as_ref()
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

pub(in crate::play) type Manager = ServerFunctionManager<Source>;

#[derive(Default)]
pub(in crate::play) struct Batches {
    lines: Vec<Vec<Arc<str>>>,
    worker: Option<Library>,
}

pub(in crate::play) fn lines(
    library: &Library,
    call: FunctionCall,
    worlds: Option<&crate::play::dimensions::Worlds>,
    budget: &Run,
) -> io::Result<Batches> {
    if budget.depth >= MAX_DEPTH || budget.remaining == 0 || budget.cancelled() {
        return Err(io::Error::other("Function execution limit reached"));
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
    let mut remaining = budget.remaining;
    let mut batches = Vec::new();
    for function in functions {
        let source = Source::default();
        if remaining == 0 {
            return Err(io::Error::other("Function execution limit reached"));
        }
        let mut context = ExecutionContext::new(remaining as i32 + 2, 1);
        let outcome = Manager::execute_with_arguments(
            function,
            &Compiler,
            source.clone(),
            &mut context,
            args.as_ref(),
        )
        .map_err(|error| io::Error::other(error.to_string()))?;
        if !matches!(outcome, QueueOutcome::Complete) {
            return Err(io::Error::other("Function execution limit reached"));
        }
        let lines = std::mem::take(&mut *source.lines.lock().unwrap());
        remaining = remaining.saturating_sub(lines.len());
        batches.push(lines);
    }
    Ok(Batches {
        lines: batches,
        worker: library.worker.as_ref().map(|_| library.clone()),
    })
}

fn storage_path(mut value: Compound, path: &str) -> io::Result<Compound> {
    use crate::commands::data::{Feedback, parse};
    let request = parse(&format!("get storage minecraft:arguments {path}"))?;
    if let Feedback::Pretty(text) = request.apply(&mut value, Compound::new())? {
        return crate::nbt::snbt::compound(&text);
    }
    Err(io::Error::other(
        "Expected a compound at the macro storage path",
    ))
}

thread_local! {
    static FUNCTION_DEPTH: Cell<usize> = const { Cell::new(0) };
}

// Commands can award advancements synchronously. Those reward functions get
// their own command quota, but still share the enclosing call's stack limit.
struct FunctionDepth;

impl FunctionDepth {
    fn enter() -> io::Result<Self> {
        FUNCTION_DEPTH.with(|depth| {
            if depth.get() < MAX_DEPTH {
                depth.set(depth.get() + 1);
                Ok(Self)
            } else {
                Err(io::Error::other("Function recursion limit reached"))
            }
        })
    }
}

impl Drop for FunctionDepth {
    fn drop(&mut self) {
        FUNCTION_DEPTH.with(|depth| depth.set(depth.get() - 1));
    }
}

pub(in crate::play) struct Run {
    depth: usize,
    remaining: usize,
    stop: Option<Arc<AtomicBool>>,
    pub(super) result: Option<i32>,
    worker: Option<Library>,
}

impl Default for Run {
    fn default() -> Self {
        Self {
            depth: 0,
            remaining: COMMAND_LIMIT,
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

    fn cancelled(&self) -> bool {
        self.stop
            .as_ref()
            .is_some_and(|stop| stop.load(Ordering::Acquire))
    }

    pub(in crate::play) fn is_nested(&self) -> bool {
        self.depth != 0
    }

    pub(super) fn return_command(
        &mut self,
        mut action: Return,
        command: &mut impl FnMut(&str, &mut Self) -> io::Result<()>,
    ) -> io::Result<()> {
        loop {
            self.result = match action {
                Return::Value(value) => Some(value),
                Return::Fail => None,
                Return::Run(input) => {
                    if let Some(tail) = return_tail(&input) {
                        action = parse_return(tail).map_err(io::Error::other)?;
                        continue;
                    }
                    self.result = Some(1);
                    self.invoke(&input, command)?;
                    self.result
                }
            };
            return Ok(());
        }
    }

    fn invoke(
        &mut self,
        input: &str,
        command: &mut impl FnMut(&str, &mut Self) -> io::Result<()>,
    ) -> io::Result<()> {
        let input = input.strip_prefix("minecraft:").unwrap_or(input);
        if let Some(args) = input.strip_prefix("schedule ")
            && let Some(library) = &self.worker
            && let Some(runtime) = &library.worker
        {
            let reply = runtime.schedule(library, parse_schedule(args).map_err(io::Error::other)?);
            self.result = (!reply.failed).then_some(reply.value);
            reply.console().map(|_| ())
        } else {
            command(input, self)
        }
    }

    pub(in crate::play) fn dispatch(
        &mut self,
        batches: &Batches,
        mut command: impl FnMut(&str, &mut Self) -> io::Result<()>,
    ) -> io::Result<usize> {
        let _depth = FunctionDepth::enter()?;
        self.depth += 1;
        let previous_worker = self.worker.clone();
        if batches.worker.is_some() {
            self.worker.clone_from(&batches.worker);
        }
        let mut first_error = None;
        let mut executed = 0;
        let mut returned = None;
        'functions: for lines in &batches.lines {
            for line in lines {
                if self.cancelled() {
                    break 'functions;
                }
                if self.remaining == 0 {
                    first_error.get_or_insert_with(|| {
                        io::Error::other("Function execution limit reached")
                    });
                    break 'functions;
                }
                self.remaining -= 1;
                self.result = Some(1);
                if let Some(tail) = return_tail(line) {
                    match parse_return(tail) {
                        Ok(action) => {
                            match self.return_command(action, &mut command) {
                                Ok(()) => {
                                    executed += 1;
                                    returned = self.result;
                                }
                                Err(error) => {
                                    first_error.get_or_insert(error);
                                    returned = None;
                                }
                            }
                            break;
                        }
                        Err(error) => {
                            first_error.get_or_insert_with(|| io::Error::other(error));
                        }
                    }
                } else {
                    match self.invoke(line, &mut command) {
                        Ok(()) => executed += 1,
                        Err(error) => {
                            first_error.get_or_insert(error);
                        }
                    }
                }
            }
        }
        self.depth -= 1;
        self.worker = previous_worker;
        self.result = returned;
        first_error.map_or(Ok(executed), Err)
    }
}

fn return_tail(input: &str) -> Option<&str> {
    let input = input.strip_prefix("minecraft:").unwrap_or(input);
    let (root, tail) = input.split_once(' ').unwrap_or((input, ""));
    (root == "return").then_some(tail)
}

#[test]
fn datapack_functions_compile_tags_macros_and_bound_recursion() -> io::Result<()> {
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
    let library = Library::from_datapacks(&packs.overlay, &Compiler, &Source::default());
    let call = |id: &str, tag, arguments| FunctionCall {
        id: Identifier::parse(id).unwrap(),
        tag,
        arguments,
    };
    let mut run = Run::default();
    let loading = lines(
        &library,
        call("minecraft:load", true, FunctionArguments::None),
        None,
        &run,
    )?;
    assert_eq!(
        loading
            .lines
            .iter()
            .flatten()
            .map(AsRef::as_ref)
            .collect::<Vec<_>>(),
        ["say ready"]
    );
    assert!(
        lines(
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
    let macro_lines = lines(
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
    assert_eq!(macro_lines.lines[0][0].as_ref(), "say hello world x3");

    let runtime = Arc::new(super::vanilla::Runtime::default());
    let worker_library = library.for_worker(&runtime);
    let mut worker_run = Run::default();
    let id = "demo:reschedule";
    let worker_commands = lines(
        &worker_library.single_as_tag(id.parse()?),
        call(id, true, FunctionArguments::None),
        None,
        &worker_run,
    )?;
    worker_run.dispatch(&worker_commands, |_, _| {
        panic!("schedule should use the worker runtime")
    })?;
    assert!(runtime.ready(0).is_empty());
    assert_eq!(runtime.ready(1), [call(id, false, FunctionArguments::None)]);

    fn recurse(library: &Library, run: &mut Run) -> io::Result<()> {
        let commands = lines(
            library,
            FunctionCall {
                id: Identifier::parse("demo:recurse")?,
                tag: false,
                arguments: FunctionArguments::None,
            },
            None,
            run,
        )?;
        run.dispatch(&commands, |line, run| {
            assert_eq!(line, "function demo:recurse");
            recurse(library, run)
        })?;
        Ok(())
    }
    assert!(
        recurse(&library, &mut run)
            .unwrap_err()
            .to_string()
            .contains("limit")
    );
    assert_eq!(run.remaining, COMMAND_LIMIT - MAX_DEPTH);
    assert_eq!(run.depth, 0);
    Ok(())
}

#[test]
fn nested_returns_propagate_only_to_the_caller_frame() -> io::Result<()> {
    let commands = |lines: &[&str]| lines.iter().copied().map(Arc::from).collect::<Vec<_>>();
    let batch = |lines: &[&[&str]]| Batches {
        lines: lines.iter().map(|batch| commands(batch)).collect(),
        ..Batches::default()
    };

    // `/return <value>` ends only the inner frame: the value reaches the caller
    // and the outer frame keeps running after the inner call returns.
    let inner = batch(&[&["return 5", "unreachable"]]);
    let mut order = Vec::new();
    let mut observed = None;
    let mut run = Run::default();
    run.dispatch(
        &batch(&[&["function inner", "after_inner"]]),
        |line, run| {
            order.push(line.to_owned());
            if line == "function inner" {
                run.dispatch(&inner, |_, _| panic!("inner ran after return"))?;
                observed = run.result;
            }
            Ok(())
        },
    )?;
    assert_eq!(order, ["function inner", "after_inner"]);
    assert_eq!(observed, Some(5));

    // `/return fail` reports success = 0 / value = 0 to the caller.
    let inner_fail = batch(&[&["return fail", "unreachable"]]);
    let mut order = Vec::new();
    let mut observed = None;
    run.dispatch(
        &batch(&[&["function inner", "after_inner"]]),
        |line, run| {
            order.push(line.to_owned());
            if line == "function inner" {
                run.dispatch(&inner_fail, |_, _| panic!("inner ran after fail"))?;
                observed = run.result;
            }
            Ok(())
        },
    )?;
    assert_eq!(order, ["function inner", "after_inner"]);
    assert_eq!(observed, None);

    // `/return run <cmd>` forwards the command's exact result and success, and
    // does not abort the outer caller after the inner frame returns.
    let inner_run = batch(&[&["return run measure", "unreachable"]]);
    let mut order = Vec::new();
    let mut observed = None;
    run.dispatch(
        &batch(&[&["function inner", "after_inner"]]),
        |line, run| {
            order.push(line.to_owned());
            if line == "function inner" {
                run.dispatch(&inner_run, |inner_line, run| {
                    assert_eq!(inner_line, "measure");
                    run.result = Some(-9);
                    Ok(())
                })?;
                observed = run.result;
            }
            Ok(())
        },
    )?;
    assert_eq!(order, ["function inner", "after_inner"]);
    assert_eq!(observed, Some(-9));
    Ok(())
}

#[test]
fn returns_unwind_only_the_current_function() -> io::Result<()> {
    let commands = |lines: &[&str]| lines.iter().copied().map(Arc::from).collect::<Vec<_>>();
    let child = Batches {
        lines: vec![commands(&["return 31", "unreachable"])],
        ..Batches::default()
    };
    let mut seen = Vec::new();
    let mut run = Run::default();
    let count = run.dispatch(
        &Batches {
            lines: vec![
                commands(&["return run child", "unreachable"]),
                commands(&["next", "return fail", "unreachable"]),
            ],
            ..Batches::default()
        },
        |line, run| {
            seen.push(line.to_owned());
            if line == "child" {
                run.dispatch(&child, |_, _| panic!("ran after return"))?;
                assert_eq!(run.result, Some(31));
            }
            Ok(())
        },
    )?;
    assert_eq!(seen, ["child", "next"]);
    assert_eq!(count, 3);
    assert_eq!(run.result, None);

    run.dispatch(
        &Batches {
            lines: vec![commands(&["return run get", "unreachable"])],
            ..Batches::default()
        },
        |line, run| {
            assert_eq!(line, "get");
            run.result = Some(-5);
            Ok(())
        },
    )?;
    assert_eq!(run.result, Some(-5));
    Ok(())
}
