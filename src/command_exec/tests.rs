use super::{
    core::{
        ArgumentVisitor, CacheableFunction, CommandResultCallback, ParsedArgumentNode,
        ParsedContext,
    },
    execution::{
        CommandQueueEntry, ExecutionContext, Frame, QueueOutcome, TraceCallbacks,
        UnboundEntryAction, with_error_handling,
    },
    functions::{
        CommandFunction, FunctionLoadError, InstantiatedFunction, MAX_COMMAND_LINE_LENGTH,
        MacroFunction, StringTemplate, TemplateError, check_command_line_length,
    },
    sync::{
        ArgumentTemplate, ArgumentTypeInfo, ArgumentUtils, CommandNode, CommandTree, NodeKind,
        Suggestion, SuggestionContext, SuggestionProviders, SuggestionSource, SummonableEntity,
        brigadier::{
            DoubleArgumentInfo, FloatArgumentInfo, IntegerArgumentInfo, LongArgumentInfo,
            StringArgumentSerializer,
        },
    },
    tasks::{
        BuildContexts, CallFunction, ContextChain, ContinuationTask, Executable, ExecutionSource,
        FallthroughTask, IsolatedCall, ModifierStage, Redirect,
    },
};
use crate::{
    chat::Component,
    command_args::{
        Argument, Reader, SyntaxError,
        wire::{ArgumentInfo, ArgumentType},
    },
    nbt::{Compound, NbtString, Tag},
};
use serde_json::json;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Clone, Default)]
struct Source {
    results: CommandResultCallback,
    events: Arc<Mutex<Vec<String>>>,
}

impl Source {
    fn record(&self, event: impl Into<String>) {
        self.events.lock().unwrap().push(event.into());
    }
    fn events(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }
    fn output(&self, prefix: &'static str) -> CommandResultCallback {
        let source = self.clone();
        CommandResultCallback::new(move |success, result| {
            source.record(format!("{prefix} {success} {result}"))
        })
    }
}

impl ExecutionSource for Source {
    fn callback(&self) -> CommandResultCallback {
        self.results.clone()
    }
    fn with_callback(mut self, callback: CommandResultCallback) -> Self {
        self.results = callback;
        self
    }
    fn handle_error(
        &self,
        error: &SyntaxError,
        forked: bool,
        tracer: Option<&mut (dyn TraceCallbacks + 'static)>,
    ) {
        self.record(format!("error {} {forked}", error.key));
        if let Some(tracer) = tracer {
            tracer.on_error(error.key);
        }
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

fn marker(
    source: Source,
    label: &'static str,
) -> impl FnOnce(&mut ExecutionContext<Source>, Frame) {
    move |_, frame| source.record(format!("{label} {}", frame.depth))
}

#[test]
fn queue_runs_children_before_parent_and_siblings_in_order() {
    let source = Source::default();
    let mut context = ExecutionContext::new(100, 10);
    let top = context.top_frame(source.output("top"));
    let child_task = IsolatedCall::action(
        {
            let source = source.clone();
            move |output| {
                output.queue_next(Box::new(marker(source.clone(), "child one")));
                output.queue_next(Box::new(marker(source, "child two")));
            }
        },
        source.output("child"),
    );
    context.queue_next(CommandQueueEntry::new(
        top.clone(),
        marker(source.clone(), "first"),
    ));
    context.queue_next(CommandQueueEntry {
        frame: top.clone(),
        action: child_task,
    });
    context.queue_next(CommandQueueEntry::new(top, marker(source.clone(), "last")));
    assert_eq!(context.run_command_queue(), QueueOutcome::Complete);
    assert_eq!(
        source.events(),
        ["first 0", "child one 1", "child two 1", "last 0"]
    );
}

#[test]
fn frame_returns_are_independent_of_discard() {
    let source = Source::default();
    let mut context = ExecutionContext::new(100, 10);
    let top = context.top_frame(source.output("top"));
    let action = IsolatedCall::action(
        {
            let source = source.clone();
            move |output| {
                let child = source.clone();
                output.queue_next(Box::new(move |context, frame| {
                    frame.return_success(7);
                    frame.return_failure();
                    context.queue_next(CommandQueueEntry::new(
                        frame.clone(),
                        marker(child, "new pending"),
                    ));
                    frame.discard(context);
                }));
                output.queue_next(Box::new(marker(source, "discarded child")));
            }
        },
        source.output("child"),
    );
    context.queue_next(CommandQueueEntry {
        frame: top.clone(),
        action,
    });
    context.queue_next(CommandQueueEntry::new(
        top,
        marker(source.clone(), "parent"),
    ));
    assert_eq!(context.run_command_queue(), QueueOutcome::Complete);
    assert_eq!(
        source.events(),
        ["child true 7", "child false 0", "new pending 1", "parent 0"]
    );
}

#[test]
fn call_function_can_discard_its_parent_continuation() {
    for return_parent in [false, true] {
        let source = Source::default();
        let mut context = ExecutionContext::new(2, 10);
        context.set_tracer(Some(Box::new(Trace(source.clone()))));
        let top = context.top_frame(source.output("top"));
        let actions = vec![
            UnboundEntryAction::new(|_: Source, context, frame| {
                frame.return_success(42);
                frame.discard(context);
            }),
            UnboundEntryAction::new(|source: Source, _, _| source.record("discarded")),
            UnboundEntryAction::new(|source: Source, _, _| source.record("discarded continuation")),
        ];
        let function = Arc::new(InstantiatedFunction::new("test:demo", actions));
        let call = CallFunction::new(function, source.output("function"), return_parent);
        context.queue_next(CommandQueueEntry {
            frame: top.clone(),
            action: call.unbound().bind(source.clone()),
        });
        context.queue_next(CommandQueueEntry::new(
            top,
            marker(source.clone(), "parent"),
        ));
        assert_eq!(context.run_command_queue(), QueueOutcome::Complete);
        assert_eq!(context.command_quota(), 1);
        drop(context);
        let mut expected = vec!["call 0 test:demo 3", "function true 42"];
        if !return_parent {
            expected.push("parent 0");
        }
        expected.push("close");
        assert_eq!(source.events(), expected);
    }
}

#[test]
fn continuation_builds_only_one_entry_at_a_time_and_respects_command_quota() {
    let source = Source::default();
    let mut context = ExecutionContext::<Source>::new(2, 7);
    let frame = context.top_frame(CommandResultCallback::EMPTY);
    let events = source.clone();
    ContinuationTask::schedule(&mut context, frame, 1..5, move |frame, arg| {
        events.record(format!("build {arg}"));
        let events = events.clone();
        CommandQueueEntry::new(frame, move |context, _| {
            events.record(format!("run {arg}"));
            context.increment_cost();
        })
    });
    assert!(source.events().is_empty());
    assert_eq!(
        context.run_command_queue(),
        QueueOutcome::CommandLimit { limit: 2 }
    );
    assert_eq!(source.events(), ["build 1", "run 1", "build 2", "run 2"]);
    assert_eq!(context.current_frame_depth(), 0);
    assert_eq!(context.command_quota(), 0);
}

#[test]
fn reentrant_initial_calls_inherit_depth_and_isolate_discard() {
    let source = Source::default();
    let mut context = ExecutionContext::new(2, 10);
    let top = context.top_frame(CommandResultCallback::EMPTY);
    let child = IsolatedCall::action(
        {
            let source = source.clone();
            move |output| {
                output.queue_next(Box::new(move |context, frame| {
                    assert_eq!(frame.depth, 1);
                    let returning = ContextChain::new(
                        vec![],
                        Executable::Custom(Arc::new(|_, _, _, output| {
                            assert_eq!(output.current_frame().depth, 2);
                            output.current_frame().return_success(5);
                            output.discard_current_frame();
                        })),
                    );
                    context.queue_initial_command_execution(
                        "return 5",
                        returning,
                        source.clone(),
                        source.output("nested"),
                    );
                }))
            }
        },
        CommandResultCallback::EMPTY,
    );
    context.queue_next(CommandQueueEntry {
        frame: top.clone(),
        action: child,
    });
    context.queue_next(CommandQueueEntry::new(
        top,
        marker(source.clone(), "top survived"),
    ));
    assert_eq!(context.run_command_queue(), QueueOutcome::Complete);
    assert_eq!(source.events(), ["nested true 5", "top survived 0"]);
}

#[test]
fn build_contexts_fork_limits_and_trace_return_values() {
    for limit in [2, 3] {
        let source = Source::default();
        let sender = source.clone().with_callback(source.output("source"));
        let chain = ContextChain::new(
            vec![ModifierStage {
                forked: true,
                redirect: Redirect::Modify(Arc::new(|source: &Source| {
                    Ok(vec![source.clone(), source.clone()])
                })),
            }],
            Executable::Command(Arc::new(|_: &Source| Ok(9))),
        );
        let mut context = ExecutionContext::new(10, limit);
        context.set_tracer(Some(Box::new(Trace(source.clone()))));
        context.queue_initial_command_execution("fork", chain, sender, source.output("frame"));
        assert_eq!(context.run_command_queue(), QueueOutcome::Complete);
        if limit == 2 {
            assert_eq!(
                source.events(),
                [
                    "command 0 fork",
                    "error command.forkLimit true",
                    "trace error command.forkLimit"
                ]
            );
            assert_eq!(context.command_quota(), 9);
        } else {
            assert_eq!(
                source.events(),
                [
                    "command 0 fork",
                    "source true 9",
                    "return 0 fork 1",
                    "source true 9",
                    "return 0 fork 1"
                ]
            );
            assert_eq!(context.command_quota(), 7);
        }
    }
}

#[test]
fn custom_modifier_continues_and_return_fallthrough_discards() {
    for empty in [false, true] {
        let source = Source::default();
        let sender = source.clone().with_callback(source.output("source"));
        let chain = ContextChain::new(
            vec![ModifierStage {
                forked: false,
                redirect: Redirect::Custom(Arc::new(
                    move |original, sources, current, modifiers, output| {
                        let sources = if empty { Vec::new() } else { sources };
                        let next = BuildContexts::new("run", current.next_stage().unwrap());
                        output.queue_next(next.continuation(
                            original,
                            sources,
                            modifiers.set_return(),
                        ));
                    },
                )),
            }],
            Executable::Command(Arc::new(|_: &Source| Ok(7))),
        );
        let mut context = ExecutionContext::new(10, 7);
        let frame = context.top_frame(source.output("frame"));
        context.queue_next(CommandQueueEntry {
            frame: frame.clone(),
            action: BuildContexts::new("custom", chain).top_level(sender),
        });
        context.queue_next(CommandQueueEntry::new(
            frame,
            marker(source.clone(), "sibling"),
        ));
        assert_eq!(context.run_command_queue(), QueueOutcome::Complete);
        if empty {
            assert_eq!(source.events(), ["frame false 0"]);
            assert_eq!(context.command_quota(), 10);
        } else {
            assert_eq!(
                source.events(),
                ["source true 7", "frame true 7", "sibling 0"]
            );
            assert_eq!(context.command_quota(), 9);
        }
    }
}

#[test]
fn custom_command_error_is_reported_before_failure_and_fallthrough() {
    let source = Source::default();
    let sender = source.clone().with_callback(source.output("source"));
    let chain = ContextChain::new(
        vec![],
        Executable::Custom(with_error_handling(|_: Source, _, _, _| {
            Err(SyntaxError::plain("custom.failure", vec![]))
        })),
    );
    let mut context = ExecutionContext::new(10, 5);
    let frame = context.top_frame(source.output("frame"));
    context.queue_next(CommandQueueEntry {
        frame: frame.clone(),
        action: BuildContexts::new("custom", chain).top_level(sender),
    });
    context.queue_next(CommandQueueEntry {
        frame: frame.clone(),
        action: FallthroughTask::instance(),
    });
    context.queue_next(CommandQueueEntry::new(
        frame,
        marker(source.clone(), "discarded"),
    ));
    assert_eq!(context.run_command_queue(), QueueOutcome::Complete);
    assert_eq!(
        source.events(),
        [
            "error custom.failure false",
            "source false 0",
            "frame false 0"
        ]
    );
}

fn compile_echo(
    _: &Source,
    reader: &mut Reader<'_>,
) -> crate::command_args::Result<Option<ContextChain<Source>>> {
    let Some(text) = reader.remaining().strip_prefix("echo ") else {
        return Ok(None);
    };
    let text = text.to_owned();
    reader.reset(reader.input().len());
    Ok(Some(ContextChain::new(
        vec![],
        Executable::Command(Arc::new(move |source: &Source| {
            source.record(text.clone());
            Ok(1)
        })),
    )))
}

#[test]
fn mcfunction_loads_comments_continuations_and_macros_in_order() {
    let source = Source::default();
    let text =
        "  # comment \\\r\n still comment\r echo one \\\n  two \n\n$echo $(what)\r\necho last";
    let function = CommandFunction::from_text("test:demo", &compile_echo, &source, text).unwrap();
    let CommandFunction::Macro(macro_function) = &function else {
        panic!("macro function");
    };
    assert_eq!(macro_function.parameters(), ["what"]);
    let arguments = Compound::from_iter([("what", Tag::String("macro result".into()))]);
    let instance = function
        .instantiate(Some(&arguments), &compile_echo)
        .unwrap();
    assert_eq!(instance.id(), "test:demo/3648227");
    let mut context = ExecutionContext::new(10, 10);
    context.queue_initial_function_call(instance, source.clone(), CommandResultCallback::EMPTY);
    assert_eq!(context.run_command_queue(), QueueOutcome::Complete);
    assert_eq!(source.events(), ["one two", "macro result", "last"]);
    assert_eq!(context.command_quota(), 6);
}

#[test]
fn mcfunction_errors_use_the_original_line_number_and_java_length() {
    let source = Source::default();
    let err = |text| {
        CommandFunction::from_text("test:demo", &compile_echo, &source, text)
            .err()
            .unwrap()
    };
    assert!(matches!(
        err("# comment\n  \\/echo hi"),
        FunctionLoadError::Command { line: 2, .. }
    ));
    assert!(
        matches!(err("# one\n /echo hi"), FunctionLoadError::LeadingSlash { line: 2, name: Some(name), .. } if name == "echo")
    );
    assert!(matches!(
        err("// invalid"),
        FunctionLoadError::LeadingSlash { name: None, .. }
    ));
    assert!(matches!(
        err("# comment \\"),
        FunctionLoadError::ContinuationAtEnd
    ));
    assert!(matches!(
        err("$echo no variable"),
        FunctionLoadError::Macro {
            error: TemplateError::NoVariables,
            ..
        }
    ));
    assert!(
        err("unknown")
            .to_string()
            .contains("Unknown or incomplete command")
    );
    let limit = "😀".repeat(MAX_COMMAND_LINE_LENGTH / 2);
    assert!(check_command_line_length(&limit).is_ok());
    assert_eq!(
        check_command_line_length(&(limit + "a"))
            .unwrap_err()
            .length,
        MAX_COMMAND_LINE_LENGTH + 1
    );
}

#[test]
fn string_template_java_character_rules_and_substitution() {
    let template = StringTemplate::from_string("$$ $$(é١)$(x)/$()$").unwrap();
    assert_eq!(template.variables(), ["é١", "x", ""]);
    assert_eq!(template.segments(), ["$$ $", "", "/", "$"]);
    assert_eq!(
        template.substitute(&["one", "two", "three"]).unwrap(),
        "$$ $onetwo/three$"
    );
    assert!(matches!(
        StringTemplate::from_string("$(x"),
        Err(TemplateError::UnterminatedVariable)
    ));
    for bad in ["$(x-y)", "$(𝒙)", "$(Ⅵ)", "$(℘)", "$(²)"] {
        assert!(matches!(
            StringTemplate::from_string(bad),
            Err(TemplateError::InvalidVariable(_))
        ));
    }
    assert!(matches!(
        template.substitute(&["one"]),
        Err(TemplateError::ArgumentCount { .. })
    ));
    let large = "😺".repeat(MAX_COMMAND_LINE_LENGTH / 2);
    assert!(matches!(
        template.substitute(&[&large, "", ""]),
        Err(TemplateError::Length(_))
    ));
    let isolated = [0xd800];
    let template = StringTemplate::from_string("$(x)").unwrap();
    assert_eq!(
        template
            .substitute_utf16([isolated.as_slice()].into_iter())
            .unwrap(),
        isolated
    );
}

#[test]
fn macro_stringify_java_decimal_and_compact_nested_snbt() {
    let stringify = |tag| MacroFunction::<Source>::stringify(&tag).to_string_lossy();
    let cases = [
        (Tag::End, "END"),
        (Tag::Byte(-1), "-1"),
        (Tag::Short(30), "30"),
        (Tag::Int(42), "42"),
        (Tag::Long(i64::MIN), "-9223372036854775808"),
        (Tag::Float(0.1f32.to_bits()), ".100000001490116"),
        (Tag::Double((-0.0f64).to_bits()), "-0"),
        (
            Tag::Double(1.2345678901234567f64.to_bits()),
            "1.234567890123457",
        ),
        (Tag::Double((1e23f64).to_bits()), "99999999999999990000000"),
        (
            Tag::Double(72057594037927936f64.to_bits()),
            "72057594037927936",
        ),
        (Tag::Double(f64::INFINITY.to_bits()), "∞"),
        (Tag::Double(f64::NAN.to_bits()), "NaN"),
        (Tag::String("raw \"text\"\n".into()), "raw \"text\"\n"),
        (Tag::ByteArray(vec![128, 0, 255]), "[B;-128B,0B,-1B]"),
        (Tag::IntArray(vec![1, -2]), "[I;1,-2]"),
        (Tag::LongArray(vec![4, -5]), "[L;4L,-5L]"),
    ];
    for (tag, expected) in cases {
        assert_eq!(stringify(tag), expected);
    }
    let list = Tag::List(vec![
        Tag::Byte(1),
        Tag::Short(2),
        Tag::Long(3),
        Tag::Float(1),
        Tag::Double(1),
        Tag::Double((1e23f64).to_bits()),
        Tag::Double(f64::NEG_INFINITY.to_bits()),
    ]);
    let compound = Compound::from_iter([
        ("x", list),
        ("true", Tag::String("quote\"'\u{1}".into())),
        ("1numeric", Tag::Int(1)),
        ("A", Tag::Int(2)),
    ]);
    assert_eq!(
        stringify(Tag::Compound(compound)),
        "{\"1numeric\":1,A:2,\"true\":'quote\"\\'\\x01',x:[1b,2s,3L,1.4E-45f,4.9E-324d,1.0E23d,-Infinityd]}"
    );
    let surrogate = NbtString::from_utf16(&[0xd800]);
    assert_eq!(
        MacroFunction::<Source>::stringify(&Tag::String(surrogate.clone())),
        surrogate
    );
}

#[test]
fn macro_instance_cache_keys_use_substitutions_and_evict_lru() {
    let source = Source::default();
    let compilation_count = AtomicUsize::new(0);
    let compiler = |source: &Source, reader: &mut Reader<'_>| {
        compilation_count.fetch_add(1, Ordering::Relaxed);
        compile_echo(source, reader)
    };
    let function = CommandFunction::from_lines(
        "test:cache",
        &compiler,
        &source,
        ["$echo $(x) $(x)", "echo static"],
    )
    .unwrap();
    assert_eq!(compilation_count.load(Ordering::Relaxed), 1);
    assert!(function.instantiate(None, &compiler).is_err());
    assert!(
        function
            .instantiate(Some(&Compound::new()), &compiler)
            .is_err()
    );
    let instantiate = |tag| {
        function
            .instantiate(Some(&Compound::from_iter([("x", tag)])), &compiler)
            .unwrap()
    };
    let zero = instantiate(Tag::Int(0));
    let one = instantiate(Tag::Int(1));
    for i in 2..8 {
        instantiate(Tag::Int(i));
    }
    assert!(Arc::ptr_eq(&zero, &instantiate(Tag::String("0".into()))));
    assert_eq!(compilation_count.load(Ordering::Relaxed), 9);
    instantiate(Tag::Int(8));
    assert!(Arc::ptr_eq(&zero, &instantiate(Tag::Byte(0))));
    assert!(!Arc::ptr_eq(&one, &instantiate(Tag::Int(1))));
    assert_eq!(compilation_count.load(Ordering::Relaxed), 11);

    let invalid =
        CommandFunction::from_lines("test:invalid", &compiler, &source, ["$$(cmd) value"]).unwrap();
    let error = invalid
        .instantiate(
            Some(&Compound::from_iter([(
                "cmd",
                Tag::String("invalid".into()),
            )])),
            &compiler,
        )
        .err()
        .unwrap();
    assert!(error.to_string().starts_with(
        "While instantiating macro test:invalid: Command 'invalid value' caused error:"
    ));
}

#[test]
fn plain_function_and_cacheable_id_preserve_identity() {
    let source = Source::default();
    let function = Arc::new(
        CommandFunction::from_lines("minecraft:demo", &compile_echo, &source, ["echo one"])
            .unwrap(),
    );
    let plain = function.instantiate(None, &compile_echo).unwrap();
    assert!(Arc::ptr_eq(
        &plain,
        &function
            .instantiate(Some(&Compound::new()), &compile_echo)
            .unwrap()
    ));
    let reference: CacheableFunction<Source> = serde_json::from_str("\"demo\"").unwrap();
    assert_eq!(
        serde_json::to_string(&reference).unwrap(),
        "\"minecraft:demo\""
    );
    assert!(Arc::ptr_eq(
        &function,
        &reference
            .get(|id| {
                assert_eq!(id, "minecraft:demo");
                Some(function.clone())
            })
            .unwrap()
    ));
    assert!(reference.get(|_| panic!("already resolved")).is_some());
    let missing = CacheableFunction::<Source>::new("missing").unwrap();
    assert!(missing.get(|_| None).is_none());
    assert!(missing.get(|_| panic!("absent lookup is cached")).is_none());
}

#[test]
fn brigadier_protocol_777_argument_fixtures() {
    use ArgumentTemplate as T;
    let cases = [
        (T::Bool, vec![0]),
        (
            T::Float(FloatArgumentInfo {
                min: -f32::MAX,
                max: 0.5,
            }),
            vec![1, 2, 0x3f, 0, 0, 0],
        ),
        (
            T::Double(DoubleArgumentInfo {
                min: -2.0,
                max: f64::MAX,
            }),
            vec![2, 1, 0xc0, 0, 0, 0, 0, 0, 0, 0],
        ),
        (
            T::Integer(IntegerArgumentInfo { min: -1, max: 256 }),
            vec![3, 3, 255, 255, 255, 255, 0, 0, 1, 0],
        ),
        (T::Long(LongArgumentInfo::default()), vec![4, 0]),
        (
            T::Long(LongArgumentInfo { min: 0, max: 1 }),
            vec![4, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1],
        ),
        (T::String(StringArgumentSerializer::SingleWord), vec![5, 0]),
        (
            T::String(StringArgumentSerializer::QuotablePhrase),
            vec![5, 1],
        ),
        (
            T::String(StringArgumentSerializer::GreedyPhrase),
            vec![5, 2],
        ),
        (
            T::Entity {
                single: true,
                players_only: true,
            },
            vec![6, 3],
        ),
        (
            T::Minecraft(ArgumentInfo::Singleton(ArgumentType::BlockPos)),
            vec![8],
        ),
    ];
    for (argument, wire) in cases {
        let mut encoded = Vec::new();
        argument.write(&mut encoded).unwrap();
        assert_eq!(encoded, wire);
        encoded.push(99);
        let mut input = encoded.as_slice();
        assert_eq!(T::read(&mut input).unwrap(), argument);
        assert_eq!(input, &[99]);
    }
    let special = [2, 0x81, 0x7f, 0xf8, 0, 0, 0, 0, 0, 0x42];
    let T::Double(value) = T::read(&mut special.as_slice()).unwrap() else {
        panic!("double");
    };
    assert_eq!(value.min.to_bits(), 0x7ff8_0000_0000_0042);
    assert_eq!(value.max, f64::MAX);
    for bad in [&[3, 3, 0][..], &[5, 3], &[255, 1]] {
        let mut input = bad;
        assert!(T::read(&mut input).is_err());
        assert_eq!(input, bad);
    }
}

#[test]
fn brigadier_argument_templates_instantiate_and_parse() {
    use StringArgumentSerializer::*;
    let mut reader = Reader::new("\"two words\" remaining");
    assert_eq!(SingleWord.parse(&mut reader).unwrap(), "");
    assert_eq!(QuotablePhrase.parse(&mut reader).unwrap(), "two words");
    assert_eq!(GreedyPhrase.parse(&mut reader).unwrap(), " remaining");
    assert_eq!(reader.remaining(), "");
    let mut reader = Reader::new("5 rest");
    let argument = IntegerArgumentInfo { min: 0, max: 4 };
    let error = IntegerArgumentInfo::unpack(&argument)
        .instantiate(&())
        .parse(&mut reader)
        .unwrap_err();
    assert_eq!(error.key, "argument.integer.big");
    assert_eq!(error.arguments, ["4", "5"]);
    assert_eq!(reader.offset(), 0);
}

#[test]
fn argument_utils_exports_children_permissions_and_redirects() {
    let mut tree = CommandTree::default();
    let mut run = CommandNode::new("run", NodeKind::Literal);
    run.permissions = Some(json!({"type": "minecraft:always_pass"}));
    let run = tree.insert(run);
    let mut value = CommandNode::new(
        "value",
        NodeKind::Argument(
            ArgumentTemplate::Integer(IntegerArgumentInfo {
                min: 0,
                max: i32::MAX,
            })
            .into(),
        ),
    );
    value.executable = true;
    let value = tree.insert(value);
    let alias = tree.insert(CommandNode::new("alias", NodeKind::Literal));
    let loop_node = tree.insert(CommandNode::new("loop", NodeKind::Literal));
    let detached = tree.insert(CommandNode::new(
        "detached",
        NodeKind::Argument(ArgumentTemplate::String(StringArgumentSerializer::GreedyPhrase).into()),
    ));
    assert!(tree.add_child(CommandTree::ROOT, run));
    assert!(tree.add_child(run, value));
    assert!(tree.add_child(CommandTree::ROOT, alias));
    assert!(tree.add_child(run, loop_node));
    assert!(tree.set_redirect(alias, Some(value)));
    assert!(tree.set_redirect(value, Some(detached)));
    assert!(tree.set_redirect(loop_node, Some(CommandTree::ROOT)));
    assert!(tree.set_redirect(detached, Some(run)));
    assert!(!tree.add_child(value, run));
    let json_tree = ArgumentUtils::serialize_node_to_json(&tree, CommandTree::ROOT).unwrap();
    assert_eq!(
        json_tree,
        json!({
            "type": "root", "children": {
                "run": {"type": "literal", "permissions": {"type": "minecraft:always_pass"}, "children": {
                    "value": {"type": "argument", "parser": "brigadier:integer", "properties": {"min": 0}, "executable": true},
                    "loop": {"type": "literal"}
                }},
                "alias": {"type": "literal", "redirect": ["run", "value"]}
            }
        })
    );
    let types = ArgumentUtils::find_used_argument_types(&tree, CommandTree::ROOT);
    assert_eq!(types.len(), 2);
    assert_eq!(
        types
            .iter()
            .map(|kind| kind.parser_key())
            .collect::<Vec<_>>(),
        ["brigadier:integer", "brigadier:string"]
    );
}

#[test]
fn argument_visitor_stops_when_redirect_returns_to_dispatcher_root() {
    fn stage(
        root: usize,
        name: &str,
        child: Option<Box<ParsedContext<()>>>,
    ) -> Box<ParsedContext<()>> {
        Box::new(ParsedContext {
            root,
            source: (),
            arguments: Default::default(),
            nodes: vec![ParsedArgumentNode {
                name: name.into(),
                argument: ArgumentTemplate::Bool,
            }],
            child,
        })
    }
    let root = stage(
        0,
        "first",
        Some(stage(1, "second", Some(stage(0, "skipped", None)))),
    );
    let visit = |reject| {
        let mut seen = Vec::new();
        ArgumentVisitor::visit_arguments(&root, reject, |_, node, value| {
            assert!(value.is_none());
            seen.push(node.name.clone());
        });
        seen
    };
    assert_eq!(visit(true), ["first", "second"]);
    assert_eq!(visit(false), ["first", "second", "skipped"]);
}

impl SuggestionSource for Source {
    fn custom_suggestion(
        &self,
        context: SuggestionContext<'_>,
    ) -> Result<Vec<Suggestion>, SyntaxError> {
        Ok(context.suggest("server", None).into_iter().collect())
    }
    fn available_sounds(&self) -> Box<dyn Iterator<Item = &str> + '_> {
        Box::new(["minecraft:block.note_block.chime", "custom:music/bell"].into_iter())
    }
    fn summonable_entities(&self) -> Box<dyn Iterator<Item = SummonableEntity<'_>> + '_> {
        Box::new(
            [
                SummonableEntity {
                    id: "minecraft:polar_bear",
                    enabled: true,
                    can_summon: true,
                    description: Component::literal("Polar Bear"),
                },
                SummonableEntity {
                    id: "minecraft:bear_disabled",
                    enabled: false,
                    can_summon: true,
                    description: Component::empty(),
                },
                SummonableEntity {
                    id: "minecraft:bear_hidden",
                    enabled: true,
                    can_summon: false,
                    description: Component::empty(),
                },
            ]
            .into_iter(),
        )
    }
    fn available_post_effects(&self) -> Box<dyn Iterator<Item = &str> + '_> {
        Box::new(std::iter::once("minecraft:blur"))
    }
}

#[test]
fn suggestions_match_resource_segments_and_preserve_tooltip_and_range() {
    let mut registry = SuggestionProviders::default();
    let source = Source::default();
    assert!(registry.register("ask_server", |_, _| Ok(vec![])).is_err());
    let provider = registry.register("test:custom", |_, _| Ok(vec![])).unwrap();
    assert_eq!(
        SuggestionProviders::get_name(Some(&provider)),
        "test:custom"
    );
    assert_eq!(SuggestionProviders::get_name(None), "minecraft:ask_server");
    let results = registry.get_provider("summonable_entities")(
        &source,
        SuggestionContext {
            input: "😀 BEAR",
            start: 5,
        },
    )
    .unwrap();
    assert_eq!(
        results,
        [Suggestion {
            range: 3..7,
            text: "minecraft:polar_bear".into(),
            tooltip: Some(Component::literal("Polar Bear"))
        }]
    );
    let sounds = registry.get_provider("available_sounds")(
        &source,
        SuggestionContext {
            input: "bell",
            start: 0,
        },
    )
    .unwrap();
    assert_eq!(sounds[0].text, "custom:music/bell");
    let unknown = registry.get_provider("test:unknown")(
        &source,
        SuggestionContext {
            input: "s",
            start: 0,
        },
    )
    .unwrap();
    assert_eq!(unknown[0].text, "server");
}

#[test]
fn command_tree_discovery_uses_argument_identity_and_numeric_equality() {
    let mut tree = CommandTree::default();
    let shared = Arc::new(ArgumentTemplate::String(
        StringArgumentSerializer::SingleWord,
    ));
    for (name, argument) in [
        ("a", shared.clone()),
        ("b", shared),
        (
            "c",
            Arc::new(ArgumentTemplate::String(
                StringArgumentSerializer::SingleWord,
            )),
        ),
        (
            "d",
            Arc::new(ArgumentTemplate::Integer(IntegerArgumentInfo::default())),
        ),
        (
            "e",
            Arc::new(ArgumentTemplate::Integer(IntegerArgumentInfo::default())),
        ),
    ] {
        let id = tree.insert(CommandNode::new(name, NodeKind::Argument(argument)));
        assert!(tree.add_child(CommandTree::ROOT, id));
    }
    let types = ArgumentUtils::find_used_argument_types(&tree, CommandTree::ROOT);
    assert_eq!(
        types
            .iter()
            .map(|kind| kind.parser_key())
            .collect::<Vec<_>>(),
        ["brigadier:string", "brigadier:string", "brigadier:integer"]
    );
}

#[test]
fn function_frames_are_bounded_by_command_cost_not_nesting_depth() {
    fn nest(context: &mut ExecutionContext<Source>, frame: Frame, remaining: usize) {
        context.increment_cost();
        let next = IsolatedCall::action(
            move |output| {
                output.queue_next(Box::new(move |context, frame| {
                    if remaining == 1 {
                        assert_eq!(frame.depth, 600);
                    } else {
                        nest(context, frame, remaining - 1);
                    }
                }));
            },
            CommandResultCallback::EMPTY,
        );
        context.queue_next(CommandQueueEntry {
            frame,
            action: next,
        });
    }

    let mut context = ExecutionContext::<Source>::new(601, 1);
    let frame = context.top_frame(CommandResultCallback::EMPTY);
    nest(&mut context, frame, 600);
    assert_eq!(context.run_command_queue(), QueueOutcome::Complete);
    assert_eq!(context.command_quota(), 1);
}
