use crate::command_args::{Reader, SyntaxError};
use crate::command_exec::{
    core::CommandResultCallback,
    execution::{ExecutionContext, QueueOutcome, TraceCallbacks},
    functions::FunctionCompiler,
    tasks::{ContextChain, Executable, ExecutionSource},
};
use crate::commands::{FunctionArguments, FunctionCall};
use crate::nbt::Compound;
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

pub(in crate::play) type Library = ServerFunctionLibrary<Source>;
pub(in crate::play) type Manager = ServerFunctionManager<Source>;

pub(in crate::play) fn lines(
    library: &Library,
    call: FunctionCall,
    worlds: Option<&crate::play::dimensions::Worlds>,
    budget: &Run,
) -> io::Result<Vec<Arc<str>>> {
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
    let source = Source::default();
    for function in functions {
        let remaining = budget
            .remaining
            .saturating_sub(source.lines.lock().unwrap().len());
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
    }
    Ok(std::mem::take(&mut *source.lines.lock().unwrap()))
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
}

impl Default for Run {
    fn default() -> Self {
        Self {
            depth: 0,
            remaining: COMMAND_LIMIT,
            stop: None,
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

    pub(in crate::play) fn dispatch(
        &mut self,
        lines: &[Arc<str>],
        mut command: impl FnMut(&str, &mut Self) -> io::Result<()>,
    ) -> io::Result<usize> {
        let _depth = FunctionDepth::enter()?;
        self.depth += 1;
        let mut first_error = None;
        let mut executed = 0;
        for line in lines {
            if self.cancelled() {
                break;
            }
            if self.remaining == 0 {
                first_error
                    .get_or_insert_with(|| io::Error::other("Function execution limit reached"));
                break;
            }
            self.remaining -= 1;
            match command(line, self) {
                Ok(()) => executed += 1,
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
        self.depth -= 1;
        first_error.map_or(Ok(executed), Err)
    }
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
        loading.iter().map(AsRef::as_ref).collect::<Vec<_>>(),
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
        .unwrap_err()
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
    assert_eq!(macro_lines[0].as_ref(), "say hello world x3");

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
