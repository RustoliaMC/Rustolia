use super::configuration::{file::*, serialization::*};
use super::{command::*, configuration::*, conversations::*, generator::*, scoreboard::*};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

#[derive(Default)]
struct Sender {
    player: bool,
    console: bool,
    denied: Vec<&'static str>,
    messages: Vec<String>,
}
impl CommandSender for Sender {
    fn name(&self) -> &str {
        "Alex"
    }
    fn send_message(&mut self, text: &str) {
        self.messages.push(text.into());
    }
    fn has_permission(&self, permission: &str) -> bool {
        !self.denied.contains(&permission)
    }
    fn is_player(&self) -> bool {
        self.player
    }
    fn is_console(&self) -> bool {
        self.console
    }
    fn can_see_player(&self, name: &str) -> bool {
        name != "Alice"
    }
}
impl Conversable for Sender {
    fn send_raw_message(&mut self, message: &str) {
        self.send_message(message);
    }
}
impl ConsoleCommandSender for Sender {}
impl BlockCommandSender for Sender {
    fn block(&self) -> (String, BlockPos) {
        ("world".into(), [1, 2, 3])
    }
}
impl RemoteConsoleCommandSender for Sender {
    fn address(&self) -> std::net::SocketAddr {
        ([127, 0, 0, 1], 25575).into()
    }
}

#[derive(Default)]
struct Server {
    events: Vec<String>,
    no_player_suggestions: bool,
}
impl CommandServer for Server {
    fn online_players(&self) -> Vec<String> {
        vec!["Zed".into(), "Alice".into(), "alex".into()]
    }
    fn suggest_player_names(&self) -> bool {
        !self.no_player_suggestions
    }
    fn command_failed(&mut self, line: &str, _: &CommandException) {
        self.events.push(line.into());
    }
    fn help_topics(&self) -> Vec<defaults::HelpTopic> {
        vec![defaults::HelpTopic {
            name: "/demo".into(),
            text: "Demo help".into(),
            ..Default::default()
        }]
    }
    fn plugins(&self) -> Vec<defaults::PluginDescription> {
        vec![defaults::PluginDescription {
            name: "Demo".into(),
            enabled: true,
            version: "1".into(),
            ..Default::default()
        }]
    }
    fn reload_permissions(&mut self) {
        self.events.push("permissions".into());
    }
    fn reload_command_aliases(&mut self) -> bool {
        self.events.push("commands".into());
        true
    }
    fn reload(&mut self) -> CommandResult<()> {
        self.events.push("reload".into());
        Ok(())
    }
    fn version_message(&mut self) -> String {
        "Paper 26.3".into()
    }
}

fn echo(_: &Command, call: &mut CommandCall<'_>) -> CommandResult<bool> {
    call.sender
        .send_message(&format!("{}={}", call.label, call.args.join("|")));
    Ok(false)
}

#[test]
fn command_registration_precedence_and_dispatch() {
    let mut map = SimpleCommandMap::new();
    assert!(map.get_command("reload").is_none());
    assert!(map.get_command("BUKKIT:RL").is_some());
    map.set_fallback_commands();
    let mut first = Command::new("one", echo);
    first.set_aliases(vec!["swap".into()]);
    assert!(map.register(" Demo ", first));
    assert!(map.register("other", Command::new("swap", echo)));
    let mut conflict = Command::new("one", echo);
    conflict.set_aliases(vec!["swap".into(), "free".into()]);
    assert!(!map.register("Second", conflict));
    assert_eq!(map.get_command("SECOND:ONE").unwrap().label(), "second:one");
    assert_eq!(map.get_command("second:one").unwrap().aliases(), ["free"]);
    assert_eq!(
        map.get_command("second:swap").unwrap().label(),
        "second:one"
    );
    assert_eq!(map.get_command("swap").unwrap().name(), "swap");

    let mut sender = Sender::default();
    let mut server = Server::default();
    assert!(
        map.dispatch(&mut sender, &mut server, "  SECOND:ONE   a  b")
            .unwrap()
    );
    assert_eq!(sender.messages, ["second:one=a|b"]);
    assert!(!map.dispatch(&mut sender, &mut server, "  ").unwrap());
    assert!(!map.dispatch(&mut sender, &mut server, "unknown").unwrap());
    let command = map.get_command_mut("one").unwrap();
    assert!(!command.set_label("later"));
    assert!(!command.set_name("later"));
    command.set_aliases(vec!["pending".into()]);
    assert_eq!(command.aliases(), ["swap"]);
    let detached = map.unregister("demo:one").unwrap();
    assert_eq!(detached.label(), "later");
    assert_eq!(detached.aliases(), ["pending"]);
    map.clear_commands();
    assert!(map.get_command("timings").is_some());
    assert!(map.get_command("help").is_none());
    assert!(map.get_command("second:one").is_none());
}

#[test]
fn command_completion_permissions_and_locations() {
    struct Completion;
    impl CommandExecutor for Completion {
        fn on_command(&self, _: &Command, _: &mut CommandCall<'_>) -> CommandResult<bool> {
            Ok(true)
        }
        fn tab_completer(&self) -> Option<&dyn TabCompleter> {
            Some(self)
        }
    }
    impl TabCompleter for Completion {
        fn on_tab_complete(
            &self,
            _: &Command,
            call: &mut CommandCall<'_>,
            location: Option<&CommandLocation>,
        ) -> CommandResult<Option<Vec<String>>> {
            Ok(Some(vec![
                call.label.into(),
                call.args.join("|"),
                location.unwrap().world.clone(),
            ]))
        }
    }
    fn tab_executor<T: TabExecutor>(_: &T) {}
    tab_executor(&Completion);
    let mut map = SimpleCommandMap::new();
    let mut command = Command::new("example", Completion);
    command.permission = Some("first;second".into());
    command.permission_message = Some("Need <permission>".into());
    command.set_aliases(vec!["ex".into()]);
    map.register("plugin", command);
    map.register("plugin", Command::new("lookup", echo));
    let mut sender = Sender {
        player: true,
        denied: vec!["first"],
        ..Default::default()
    };
    let mut server = Server::default();
    let loc = CommandLocation {
        world: "overworld".into(),
        position: [0.0; 3],
    };
    assert_eq!(
        map.tab_complete(&mut sender, &mut server, "EX", None)
            .unwrap()
            .unwrap(),
        ["/ex", "/example"]
    );
    assert_eq!(
        map.tab_complete(&mut sender, &mut server, "EX foo  ", Some(&loc))
            .unwrap()
            .unwrap(),
        ["EX", "foo||", "overworld"]
    );
    assert_eq!(
        map.tab_complete(&mut sender, &mut server, "lookup a", None)
            .unwrap()
            .unwrap(),
        ["alex"]
    );
    server.no_player_suggestions = true;
    assert!(
        map.tab_complete(&mut sender, &mut server, "lookup ", None)
            .unwrap()
            .unwrap()
            .is_empty()
    );
    sender.denied.push("second");
    assert!(
        map.tab_complete(&mut sender, &mut server, "ex ", None)
            .unwrap()
            .is_none()
    );
    assert!(
        map.get_command("ex")
            .is_some_and(|command| !command.test_permission(&mut sender, &server))
    );
    assert_eq!(sender.messages, ["Need first;second"]);
}

#[test]
fn formatted_and_multiple_aliases_and_loop_guard() {
    assert_eq!(
        FormattedCommandAlias::build_command(
            r" say $sender $2- \$1 $4 ",
            "Alex",
            &["a", "β", "$3"]
        )
        .unwrap(),
        "say Alex β $3 $1"
    );
    assert!(FormattedCommandAlias::build_command("say $$3", "Alex", &["a"]).is_err());
    assert!(FormattedCommandAlias::build_command("say $", "Alex", &[]).is_err());
    assert!(FormattedCommandAlias::build_command("say $0", "Alex", &[]).is_err());
    let mut map = SimpleCommandMap::new();
    map.register("test", Command::new("one", echo));
    map.register("test", Command::new("two", echo));
    map.register(
        "test",
        MultipleCommandAlias {
            commands: vec![
                Command::new("inner-one", echo),
                Command::new("inner-two", echo),
            ],
        }
        .into_command("multi"),
    );
    let invalid = map.register_server_aliases([
        ("both".into(), vec!["one $1".into(), "two $2-".into()]),
        ("bad".into(), vec!["missing".into()]),
        ("atomic".into(), vec!["one ran".into(), "one $$1".into()]),
        ("self".into(), vec!["one".into()]),
        ("self".into(), vec!["self".into()]),
    ]);
    assert_eq!(invalid, vec![("bad".into(), vec!["missing".into()])]);
    let mut sender = Sender::default();
    let mut server = Server::default();
    assert!(
        map.dispatch(&mut sender, &mut server, "both A B C")
            .unwrap()
    );
    assert!(
        map.dispatch(&mut sender, &mut server, "multi test")
            .unwrap()
    );
    assert!(map.dispatch(&mut sender, &mut server, "atomic").unwrap());
    assert_eq!(
        sender.messages,
        [
            "one=A",
            "two=B|C",
            "multi=test",
            "multi=test",
            "Missing required argument 1"
        ]
    );
    assert_eq!(
        map.dispatch(&mut sender, &mut server, "self"),
        Err(CommandException::AliasLoop("self".into()))
    );
    assert_eq!(server.events, ["self"]);
}

#[test]
fn plugin_yaml_and_executor_usage() {
    struct Plugin(bool);
    impl CommandExecutor for Plugin {
        fn on_command(&self, command: &Command, call: &mut CommandCall<'_>) -> CommandResult<bool> {
            echo(command, call)
        }
    }
    impl CommandPlugin for Plugin {
        fn name(&self) -> &str {
            "Demo"
        }
        fn is_enabled(&self) -> bool {
            self.0
        }
    }
    let defs = vec![
        ("bad:key".into(), Value::Null),
        (
            "demo".into(),
            Value::Map(vec![
                (
                    "aliases".into(),
                    Value::List(vec!["d".into(), "bad:alias".into()]),
                ),
                ("description".into(), "A command".into()),
                ("usage".into(), "/<command> <value>\nSee docs".into()),
            ]),
        ),
    ];
    let mut invalid = Vec::new();
    let commands = PluginCommandYamlParser::parse(Arc::new(Plugin(true)), &defs, |key| {
        invalid.push(key.to_owned())
    });
    assert_eq!(invalid, ["bad:key", "bad:alias"]);
    assert_eq!(
        commands[0].plugin_command().unwrap().plugin().name(),
        "Demo"
    );
    let mut map = SimpleCommandMap::new();
    map.register_all("demo", commands);
    map.register(
        "demo",
        PluginCommand::new(Arc::new(Plugin(false))).into_command("disabled"),
    );
    let mut sender = Sender::default();
    let mut server = Server::default();
    map.dispatch(&mut sender, &mut server, "d x").unwrap();
    assert_eq!(sender.messages, ["d=x", "/d <value>", "See docs"]);
    assert_eq!(
        map.dispatch(&mut sender, &mut server, "disabled"),
        Err(CommandException::DisabledPlugin("Demo".into()))
    );
}

#[test]
fn bukkit_defaults_and_buffered_sender() {
    let mut sender = Sender {
        console: true,
        ..Default::default()
    };
    let mut server = Server::default();
    let mut map = SimpleCommandMap::new();
    map.set_fallback_commands();
    map.register("bukkit", defaults::PluginsCommand::command("plugins"));
    map.register("bukkit", defaults::VersionCommand::command("version"));
    for line in [
        "help demo",
        "plugins",
        "version",
        "version de",
        "timings",
        "bukkit:rl permissions",
        "bukkit:reload commands",
        "bukkit:reload confirm",
    ] {
        assert!(map.dispatch(&mut sender, &mut server, line).unwrap());
    }
    assert!(sender.messages.iter().any(|message| message == "Demo help"));
    assert!(
        sender
            .messages
            .iter()
            .any(|message| message == "Plugins (1): §aDemo")
    );
    assert!(
        sender
            .messages
            .iter()
            .any(|message| message == "Paper 26.3")
    );
    assert!(
        sender
            .messages
            .iter()
            .any(|message| message.contains("no-op mode"))
    );
    assert_eq!(server.events, ["permissions", "commands", "reload"]);
    assert_eq!(sender.address().port(), 25575);
    assert_eq!(sender.block().1, [1, 2, 3]);
    fn console<T: ConsoleCommandSender>(_: &T) {}
    console(&sender);

    struct Proxy {
        caller: Sender,
        callee: Sender,
    }
    impl CommandSender for Proxy {
        fn name(&self) -> &str {
            self.callee().name()
        }
        fn send_message(&mut self, message: &str) {
            self.caller_mut().send_message(message);
        }
        fn has_permission(&self, permission: &str) -> bool {
            self.callee().has_permission(permission)
        }
    }
    impl ProxiedCommandSender for Proxy {
        fn caller(&self) -> &dyn CommandSender {
            &self.caller
        }
        fn callee(&self) -> &dyn CommandSender {
            &self.callee
        }
        fn caller_mut(&mut self) -> &mut dyn CommandSender {
            &mut self.caller
        }
    }
    let mut proxy = Proxy {
        caller: Sender::default(),
        callee: sender,
    };
    proxy.send_message("proxied");
    assert_eq!(proxy.caller.messages, ["proxied"]);
    let mut buffer = BufferedCommandSender::default();
    fn send_to_buffer(sender: &mut dyn MessageCommandSender) {
        sender.send_messages(&["one", "two"]);
    }
    send_to_buffer(&mut buffer);
    assert_eq!(buffer.buffer(), "one\ntwo\n");
    buffer.reset();
    assert!(buffer.buffer().is_empty());
}

#[derive(Clone, Default)]
struct Participant {
    messages: Rc<RefCell<Vec<String>>>,
    player: bool,
    abandoned: Rc<Cell<usize>>,
}
impl Conversable for Participant {
    fn send_raw_message(&mut self, message: &str) {
        self.messages.borrow_mut().push(message.into());
    }
    fn is_player(&self) -> bool {
        self.player
    }
    fn abandon_conversation(&mut self, _: &ConversationAbandonedEvent) {
        self.abandoned.set(self.abandoned.get() + 1);
    }
    fn find_player(&self, name: &str) -> Option<String> {
        ("alex".starts_with(&name.to_lowercase())).then(|| "Alex".into())
    }
}
fn seconds(value: u64) -> Duration {
    Duration::from_secs(value)
}

#[test]
fn conversation_validation_echo_completion_and_restart() {
    let receiver = Participant {
        player: true,
        ..Default::default()
    };
    let seen = Rc::new(RefCell::new(Vec::new()));
    let recorded = seen.clone();
    let second: PromptRef = Rc::new(FixedSetPrompt {
        message: "Pick".into(),
        choices: vec!["Red".into(), "Blue".into()],
        invalid: Some("Pick exactly".into()),
        accept: |context: &mut ConversationContext, input| {
            context.set_session_data("choice", input);
            PromptTransition::End
        },
    });
    let question: PromptRef = Rc::new(BooleanPrompt {
        message: "Continue?".into(),
        invalid: Some("Try yes or no".into()),
        accept: move |context: &mut ConversationContext, value| {
            context.set_session_data("answer", value);
            if value {
                PromptTransition::Next(second.clone())
            } else {
                PromptTransition::End
            }
        },
    });
    let first = Rc::new(MessagePrompt {
        message: "Hello".into(),
        next: move |_: &mut ConversationContext| PromptTransition::Next(question.clone()),
    });
    let mut conversation = ConversationFactory::new("Demo")
        .with_modality(false)
        .with_prefix(PluginNameConversationPrefix::new("Demo"))
        .with_first_prompt(Some(first))
        .add_abandoned_listener(
            move |context: &ConversationContext, event: &ConversationAbandonedEvent| {
                recorded.borrow_mut().push((
                    context.get_session_data::<bool>("answer").copied(),
                    event.graceful_exit(),
                ));
            },
        )
        .build(Box::new(receiver.clone()));
    assert_eq!(conversation.state(), ConversationState::Unstarted);
    assert!(!conversation.is_modal());
    assert!(conversation.begin(seconds(0)));
    assert!(!conversation.begin(seconds(0)));
    conversation.accept_input(" yes ", seconds(1));
    conversation.accept_input("VALID", seconds(2));
    conversation.accept_input("red", seconds(3));
    conversation.accept_input("Red", seconds(4));
    assert_eq!(
        conversation
            .context()
            .get_session_data::<String>("choice")
            .map(String::as_str),
        Some("Red")
    );
    assert_eq!(conversation.state(), ConversationState::Abandoned);
    assert!(conversation.last_abandonment().unwrap().graceful_exit());
    conversation.abandon();
    assert_eq!(receiver.abandoned.get(), 1);
    assert_eq!(&*seen.borrow(), &[(Some(true), true)]);
    assert_eq!(
        &*receiver.messages.borrow(),
        &[
            "§dDemo > §fHello",
            "§dDemo > §fContinue?",
            "§dDemo > §f yes ",
            "§cTry yes or no",
            "§dDemo > §fContinue?",
            "§dDemo > §fVALID",
            "§dDemo > §fPick",
            "§dDemo > §fred",
            "§cPick exactly",
            "§dDemo > §fPick",
            "§dDemo > §fRed",
        ]
    );
    assert!(conversation.begin(seconds(5)));
    conversation.abandon();
    assert!(matches!(
        conversation.last_abandonment().unwrap().canceller(),
        Some(Cancellation::Manual(_))
    ));
}

#[test]
fn conversation_cancellers_timeout_and_player_gate() {
    let endless: PromptRef = Rc::new(StringPrompt {
        message: "Waiting".into(),
        accept: |_: &mut ConversationContext, _: Option<&str>| PromptTransition::Stay,
    });
    let factory = ConversationFactory::new("Demo")
        .with_local_echo(false)
        .with_first_prompt(Some(endless))
        .with_escape_sequence("quit")
        .with_timeout(seconds(5));
    let receiver = Participant::default();
    let mut a = factory.build(Box::new(receiver.clone()));
    let mut b = factory.build(Box::new(Participant::default()));
    a.begin(seconds(0));
    b.begin(seconds(1));
    a.accept_input("Quit", seconds(4));
    assert_eq!(a.deadline(), Some(seconds(9)));
    b.poll(seconds(6));
    assert_eq!(
        b.last_abandonment().unwrap().canceller(),
        Some(&Cancellation::Inactivity)
    );
    a.poll(seconds(8));
    a.accept_input("quit", seconds(8));
    assert_eq!(
        a.last_abandonment().unwrap().canceller(),
        Some(&Cancellation::ExactMatch("quit".into()))
    );
    assert_eq!(&*receiver.messages.borrow(), &["Waiting", "Waiting"]);

    let mut denied = ConversationFactory::new("Demo")
        .with_prefix(PluginNameConversationPrefix::new("Demo"))
        .excludes_non_players(Some("Players only".into()))
        .build(Box::new(receiver.clone()));
    denied.begin(seconds(10));
    assert_eq!(receiver.messages.borrow().last().unwrap(), "Players only");
    assert!(denied.last_abandonment().unwrap().graceful_exit());
}

#[test]
fn numeric_regex_player_and_nonblocking_conversation_guard() {
    assert_eq!(NumericInput::parse("0x20"), Some(NumericInput::Integer(32)));
    assert_eq!(NumericInput::parse("-010"), Some(NumericInput::Integer(-8)));
    assert_eq!(NumericInput::parse("42L"), Some(NumericInput::Long(42)));
    assert_eq!(NumericInput::parse("1e-2"), Some(NumericInput::Float(0.01)));
    assert!(matches!(
        NumericInput::parse("99999999999999999999999999"),
        Some(NumericInput::BigInteger { .. })
    ));
    for bad in ["09", " 1", "NaN", "", "1e", "1.2L", "077L", "-00L", "09e1"] {
        assert_eq!(NumericInput::parse(bad), None, "{bad}");
    }
    let receiver = Participant::default();
    let mut context_owner = Conversation::new(
        None,
        Box::new(receiver.clone()),
        END_OF_CONVERSATION,
        SessionData::default(),
    );
    let context = context_owner.context_mut();
    let numeric = NumericPrompt {
        message: "Number?".into(),
        is_number_valid: Some(Box::new(|_, n| n.as_f64() > 0.0)),
        failed_validation: Some(Box::new(|_, _| Some("Positive only".into()))),
        input_not_numeric: Some(Box::new(|_, _| Some("Number required".into()))),
        accept: |_: &mut ConversationContext, _| PromptTransition::End,
    };
    assert!(matches!(
        numeric.accept_input(context, Some("0")),
        PromptTransition::Stay
    ));
    assert!(matches!(
        numeric.accept_input(context, Some("bad")),
        PromptTransition::Stay
    ));
    assert!(matches!(
        numeric.accept_input(context, Some("1")),
        PromptTransition::End
    ));
    let regex = RegexPrompt {
        message: "Code?".into(),
        matches_entire_input: |input: &str| input == "AB34",
        invalid: None,
        accept: |_: &mut ConversationContext, _| PromptTransition::End,
    };
    assert!(matches!(
        regex.accept_input(context, Some("xAB34")),
        PromptTransition::Stay
    ));
    assert!(matches!(
        regex.accept_input(context, Some("AB34")),
        PromptTransition::End
    ));
    let player = PlayerNamePrompt {
        message: "Who?".into(),
        invalid: None,
        accept: |context: &mut ConversationContext, value| {
            context.set_session_data("player", value);
            PromptTransition::End
        },
    };
    player.accept_input(context, Some("Al"));
    assert_eq!(
        context
            .get_session_data::<String>("player")
            .map(String::as_str),
        Some("Alex")
    );
    assert_eq!(
        &*receiver.messages.borrow(),
        &["§cPositive only", "§cNumber required"]
    );
    let first = Rc::new(MessagePrompt {
        message: "loop".into(),
        next: |_: &mut ConversationContext| PromptTransition::Stay,
    });
    let mut looping = Conversation::new(
        None,
        Box::new(receiver),
        Some(first),
        SessionData::default(),
    );
    looping.begin(seconds(0));
    assert_eq!(
        looping.last_abandonment().unwrap().canceller(),
        Some(&Cancellation::PromptTransitionLimit)
    );
}

#[test]
fn memory_paths_defaults_order_types_and_comments() {
    let mut configuration = MemoryConfiguration::default();
    configuration.add_default("area.first", 1.into()).unwrap();
    configuration.add_default("area.second", 2.into()).unwrap();
    configuration.add_default("area.third", 3.into()).unwrap();
    assert!(configuration.contains("area.first", false));
    assert!(!configuration.contains("area.first", true));
    assert!(!configuration.is_set("area.first"));
    assert!(configuration.keys(true).is_empty());
    assert!(configuration.is_configuration_section("area"));
    let mut area = configuration.section("area").unwrap();
    assert_eq!(area.current_path(), "area");
    assert_eq!(area.name(), "area");
    assert_eq!(area.parent().unwrap().current_path(), "");
    assert_eq!(area.default_section().unwrap().int("second"), 2);
    area.set("second", "local".into()).unwrap();
    area.set("extra", true.into()).unwrap();
    area.set_comments("second", vec![Some("kept".into()), None]);
    area.set_inline_comments("second", vec![Some("inline".into())]);
    assert_eq!(area.get("second"), Some("local".into()));
    assert_eq!(area.int("second"), 2);
    assert_eq!(area.int_or("second", 99), 99);
    assert!(area.set("", Value::Null).is_err());
    configuration.options_mut().copy_defaults = true;
    assert!(configuration.is_set("area.first"));
    assert_eq!(
        configuration.keys(true),
        [
            "area",
            "area.first",
            "area.second",
            "area.third",
            "area.extra"
        ]
    );
    assert_eq!(
        configuration
            .values(true)
            .into_iter()
            .map(|(key, _)| key)
            .collect::<Vec<_>>(),
        [
            "area.first",
            "area.third",
            "area",
            "area.second",
            "area.extra"
        ]
    );
    configuration.set("area.second", 8.into()).unwrap();
    assert_eq!(
        configuration.comments("area.second"),
        [Some("kept".into()), None]
    );
    assert_eq!(
        configuration.inline_comments("area.second"),
        [Some("inline".into())]
    );
    configuration.set("area.second", Value::Null).unwrap();
    assert_eq!(configuration.int("area.second"), 2);
    assert!(configuration.comments("area.second").is_empty());
    configuration
        .add_default("only_default.leaf", 1.into())
        .unwrap();
    configuration.set("only_default.leaf", Value::Null).unwrap();
    assert!(configuration.contains("only_default", true));
    configuration.set("area", 12.into()).unwrap();
    assert_eq!(configuration.int("area.first"), 1);
    assert_eq!(configuration.get_local("area.first"), None);
    configuration.set("area.first", 4.into()).unwrap();
    assert_eq!(configuration.int("area.first"), 4);
    assert!(matches!(configuration.get(""), Some(Value::Section(_))));
    for invalid in ["", ".", ".key", "a..b", "a."] {
        assert!(configuration.set(invalid, 1.into()).is_err(), "{invalid}");
        assert!(configuration.create_section(invalid).is_err(), "{invalid}");
    }
    assert!(
        configuration
            .set(&vec!["a"; 513].join("."), 1.into())
            .is_err()
    );
    let mut custom = MemoryConfiguration::default();
    custom.options_mut().path_separator = '/';
    custom.set("a.b/c", 1.into()).unwrap();
    assert_eq!(custom.int("a.b/c"), 1);
    assert_eq!(custom.int("a/b/c"), 0);
    custom
        .create_section_from_map(
            "nested",
            vec![("map".into(), Value::Map(vec![("key".into(), 5.into())]))],
        )
        .unwrap();
    assert_eq!(custom.int("nested/map/key"), 5);
}

#[test]
fn configuration_typed_list_coercion_and_merged_defaults() {
    let list = Value::List(vec![
        Value::Null,
        3.into(),
        "4".into(),
        5.5.into(),
        true.into(),
        "false".into(),
        "bad".into(),
        Value::Map(vec![("a".into(), 9.into())]),
    ]);
    let mut defaults = MemoryConfiguration::default();
    defaults.set("items", list).unwrap();
    let mut config = MemoryConfiguration::new(None);
    config.add_defaults_from(&defaults).unwrap();
    config.set("items", false.into()).unwrap();
    assert_eq!(
        config.string_list("items"),
        ["3", "4", "5.5", "true", "false", "bad"]
    );
    assert_eq!(config.integer_list("items"), [3, 4, 5]);
    assert_eq!(config.long_list("items"), [3, 4, 5]);
    assert_eq!(config.byte_list("items"), [3, 4, 5]);
    assert_eq!(config.short_list("items"), [3, 4, 5]);
    assert_eq!(config.double_list("items"), [3.0, 4.0, 5.5]);
    assert_eq!(config.float_list("items"), [3.0, 4.0, 5.5]);
    assert_eq!(config.boolean_list("items"), [true, false]);
    assert_eq!(config.character_list("items"), [3, 52, 5]);
    assert_eq!(config.map_list("items"), [vec![("a".into(), 9.into())]]);
    assert!(!config.is_list("items"));
    assert_eq!(config.object::<Vec<Value>>("items"), defaults.list("items"));
    assert_eq!(config.object::<bool>("items"), Some(false));
    config.set_defaults(defaults);
    assert!(config.defaults().is_some());
}

#[test]
fn numeric_prompt_commons_lang_boundary_cases() {
    use NumericInput::{BigDecimal, BigInteger, Double, Float, Integer, Long};
    for (source, expected) in [
        ("+0Xabc", Some(Integer(2748))),
        ("#1", None),
        ("0x7fffffff", Some(Integer(2_147_483_647))),
        ("0xffffffff", Some(Long(4_294_967_295))),
        ("00.1", Some(Float(0.1))),
        ("1e-999", Some(BigDecimal("1e-999".into()))),
        ("1e999", Some(BigDecimal("1e999".into()))),
        ("1234567890123456.5", Some(Double(1_234_567_890_123_456.5))),
        ("3.4028235e38f", Some(Float(f32::MAX))),
        ("1.4e-45f", Some(Float(f32::from_bits(1)))),
        ("1.17549435e-38f", Some(Float(f32::MIN_POSITIVE))),
        (
            "0x10000000000000000",
            Some(BigInteger {
                negative: false,
                radix: 16,
                digits: "10000000000000000".into(),
            }),
        ),
    ] {
        assert_eq!(NumericInput::parse(source), expected, "{source}");
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Example(i32);
impl ConfigurationSerializable for Example {
    fn serialize(&self) -> ValueMap {
        vec![("value".into(), self.0.into())]
    }
}
fn decode_example(values: &ValueMap) -> Result<Example, InvalidConfigurationException> {
    values
        .iter()
        .find_map(|(key, value)| (key == "value").then(|| value.as_i32()).flatten())
        .map(Example)
        .ok_or_else(|| InvalidConfigurationException("missing value".into()))
}
fn unavailable(_: &ValueMap) -> Result<Example, InvalidConfigurationException> {
    Err(InvalidConfigurationException("static method failed".into()))
}

#[test]
fn serialization_alias_registration_delegation_and_fallback() {
    use std::any::TypeId;
    #[derive(Clone)]
    struct Delegate;
    impl ConfigurationSerializable for Delegate {
        fn serialize(&self) -> ValueMap {
            Example(7).serialize()
        }
    }
    let mut registry = ConfigurationSerialization::with_bukkit_types();
    registry.register_class(
        "com.example.Example",
        Some(SerializableAs("Example")),
        None,
        &[unavailable, decode_example],
    );
    registry.register_class::<Delegate>(
        "com.example.Delegate",
        None,
        Some(DelegateDeserialization(TypeId::of::<Example>())),
        &[],
    );
    assert_eq!(registry.alias::<Delegate>().unwrap(), "Example");
    assert!(registry.class_by_alias("com.example.Delegate").is_none());
    let object = registry.serialize(Delegate).unwrap();
    assert_eq!(object.tagged_map()[0], ("==".into(), "Example".into()));
    assert_eq!(
        registry
            .deserialize(&object.tagged_map())
            .unwrap()
            .downcast_ref::<Example>(),
        Some(&Example(7))
    );
    registry.register_alias::<Example>("old");
    assert_eq!(
        registry.class_by_alias("old"),
        registry.class_by_alias("Example")
    );
    assert_eq!(
        registry.class_by_alias("Example"),
        registry.class_by_alias("com.example.Example")
    );
    assert!(registry.class_by_alias("example").is_none());
    registry.unregister_alias("old");
    assert!(registry.class_by_alias("old").is_none());
    registry.unregister_class::<Example>();
    assert!(registry.class_by_alias("Example").is_none());
    assert!(registry.class_by_alias("com.example.Example").is_none());
    assert!(registry.deserialize(&vec![]).is_err());
    let vector = registry
        .deserialize(&vec![
            ("==".into(), "org.bukkit.util.Vector".into()),
            ("x".into(), 1.into()),
        ])
        .unwrap();
    assert_eq!(vector.alias(), "Vector");
    assert_eq!(
        vector
            .downcast_ref::<BukkitSerializedObject>()
            .unwrap()
            .class_name,
        "org.bukkit.util.Vector"
    );
}

#[test]
fn yaml_roundtrip_headers_comments_unicode_and_objects() {
    let source = "# Header\n\n# Main\nsettings: # block comment\n  # The label\n  label: 'café # quoted' # inline\n  enabled: yes\n  octal: 010\n  values: [a, 1, false]\n  value:\n    ==: Example\n    value: 23\n\n# Footer\n";
    let mut yaml = YamlConfiguration::default();
    yaml.serialization.register_class(
        "Example",
        Some(SerializableAs("Example")),
        None,
        &[decode_example],
    );
    yaml.load_reader(source.as_bytes()).unwrap();
    assert_eq!(
        yaml.string("settings.label").as_deref(),
        Some("café # quoted")
    );
    assert!(yaml.boolean("settings.enabled"));
    assert_eq!(yaml.int("settings.octal"), 8);
    assert_eq!(yaml.comments("settings"), [Some("Main".into())]);
    assert_eq!(
        yaml.inline_comments("settings"),
        [Some("block comment".into())]
    );
    assert_eq!(yaml.comments("settings.label"), [Some("The label".into())]);
    assert_eq!(
        yaml.inline_comments("settings.label"),
        [Some("inline".into())]
    );
    assert_eq!(yaml.yaml_options.file.header, [Some("Header".into())]);
    assert_eq!(yaml.yaml_options.file.footer, [None, Some("Footer".into())]);
    assert_eq!(
        yaml.object::<SerializedValue>("settings.value")
            .unwrap()
            .downcast_ref::<Example>(),
        Some(&Example(23))
    );
    yaml.yaml_options.set_indent(4).unwrap();
    let output = yaml.save_to_string().unwrap();
    assert!(output.contains("\n    label:"), "{output}");
    assert!(output.contains("# inline"));
    yaml.load_from_string(&output).unwrap();
    assert_eq!(
        yaml.string("settings.label").as_deref(),
        Some("café # quoted")
    );
    assert_eq!(
        yaml.object::<SerializedValue>("settings.value")
            .unwrap()
            .downcast_ref::<Example>(),
        Some(&Example(23))
    );
    yaml.yaml_options.file.parse_comments = false;
    yaml.load_from_string(source).unwrap();
    assert!(yaml.comments("settings.label").is_empty());
    assert!(!yaml.save_to_string().unwrap().contains("# inline"));
    assert!(yaml.yaml_options.set_indent(1).is_err());
    yaml.yaml_options.code_point_limit = 4;
    assert!(yaml.load_from_string("key: é").is_err());
    assert!(yaml.boolean("settings.enabled"));
}

#[test]
fn yaml_defaults_merges_errors_empty_and_file_io() {
    let mut yaml = YamlConfiguration::default();
    assert_eq!(yaml.save_to_string().unwrap(), "");
    yaml.load_from_string("base: &base\n  a: 1\n  b: 2\ncopy:\n  <<: *base\n  b: 3\n  b: 4\n")
        .unwrap();
    assert_eq!(yaml.int("copy.a"), 1);
    assert_eq!(yaml.int("copy.b"), 4);
    yaml.add_default("copy.c", 5.into()).unwrap();
    yaml.add_default("other.only", 6.into()).unwrap();
    yaml.options_mut().copy_defaults = true;
    let serialized = yaml.save_to_string().unwrap();
    assert!(serialized.contains("c: 5"), "{serialized}");
    assert!(serialized.contains("only: 6"), "{serialized}");
    assert!(yaml.load_from_string("- invalid").is_err());
    assert!(yaml.load_from_string("null").is_err());
    assert!(yaml.load_from_string("bad: [").is_err());
    assert!(yaml.load_from_string("bad: {==: missing}").is_err());
    assert_eq!(yaml.int("copy.b"), 4);
    let dir = std::env::temp_dir().join(format!("bukkit-api-systems-yaml-{}", std::process::id()));
    let path = dir.join("nested/config.yml");
    yaml.save(&path).unwrap();
    let loaded = YamlConfiguration::load_configuration_file(&path).unwrap();
    assert_eq!(loaded.int("other.only"), 6);
    std::fs::remove_dir_all(dir).unwrap();
    assert!(
        YamlConfiguration::load_configuration_file(path)
            .unwrap()
            .keys(false)
            .is_empty()
    );
    yaml.load_from_string("").unwrap();
    assert_eq!(yaml.get_local("copy.b"), None);
}

struct TestWorld;
struct TestBiomes;
struct TestRandom;
impl GenerationRandom for TestRandom {
    fn next_u64(&mut self) -> u64 {
        42
    }
}
impl WorldInfo for TestWorld {
    fn name(&self) -> &str {
        "world"
    }
    fn key(&self) -> &str {
        "minecraft:overworld"
    }
    fn uid(&self) -> [u8; 16] {
        [3; 16]
    }
    fn environment(&self) -> Environment {
        Environment::Normal
    }
    fn seed(&self) -> i64 {
        -42
    }
    fn min_height(&self) -> i32 {
        -64
    }
    fn max_height(&self) -> i32 {
        320
    }
    fn vanilla_biome_provider(&self) -> &dyn BiomeProvider {
        &TestBiomes
    }
}
impl BiomeProvider for TestBiomes {
    fn biome(&self, _: &dyn WorldInfo, [_, y, _]: BlockPos) -> Biome {
        if y < 0 {
            "minecraft:deep_dark".into()
        } else {
            "minecraft:plains".into()
        }
    }
    fn biomes(&self, _: &dyn WorldInfo) -> Vec<Biome> {
        vec!["minecraft:deep_dark".into(), "minecraft:plains".into()]
    }
}

#[test]
fn generator_chunk_data_bounds_default_hooks_and_biome_provider() {
    let world = TestWorld;
    let mut random = TestRandom;
    let mut ctx = GenerationContext {
        world: &world,
        random: &mut random,
        chunk: [2, 3],
    };
    struct Generator;
    impl ChunkGenerator for Generator {
        fn should_generate_noise(&self) -> bool {
            true
        }
        fn generate_noise(&self, context: &mut GenerationContext<'_>, chunk: &mut ChunkData) {
            assert_eq!(context.world.seed(), -42);
            chunk.set_region(
                [-5, -70, 14],
                [2, -62, 20],
                BlockData::material("minecraft:stone"),
            );
        }
    }
    let generator = Generator;
    let mut chunk = ChunkData::new(-64, 320, "minecraft:plains".into()).unwrap();
    assert!(generator.should_generate_noise_at(&mut ctx));
    assert!(!generator.should_generate_caves_at(&mut ctx));
    generator.generate_noise(&mut ctx, &mut chunk);
    assert_eq!(chunk.material([0, -64, 15]), "minecraft:stone");
    assert_eq!(chunk.material([2, -64, 15]), "minecraft:air");
    assert_eq!(chunk.material([-1, -64, 15]), "minecraft:air");
    assert_eq!(chunk.material([0, -62, 15]), "minecraft:air");
    chunk.set_block([0, -64, 15], BlockData::default());
    assert_eq!(chunk.block_data([0, -64, 15]), BlockData::default());
    chunk.initialize_biome([1, 0, 1], "minecraft:forest".into());
    assert_eq!(chunk.biome([1, 0, 1]), "minecraft:forest");
    assert_eq!(chunk.biome([1, 0, 0]), "minecraft:forest");
    assert_eq!(chunk.biome([4, 0, 0]), "minecraft:plains");
    assert_eq!(
        generator.base_height(&world, &mut random, 0, 0, HeightMap::WorldSurface),
        Err(GenerationError::Unsupported)
    );
    assert!(generator.can_spawn(&world, "minecraft:gravel"));
    assert!(!generator.can_spawn(&world, "minecraft:air"));
    let point = BiomeParameterPoint {
        temperature: 0.1,
        humidity: 0.2,
        continentalness: 0.3,
        erosion: 0.4,
        depth: 0.5,
        weirdness: 0.6,
    };
    assert_eq!(
        (point.min_temperature(), point.max_temperature()),
        (0.1, 0.1)
    );
    assert_eq!(
        world
            .vanilla_biome_provider()
            .biome_at_parameters(&world, [0, -1, 0], &point),
        "minecraft:deep_dark"
    );
    assert_eq!(world.vanilla_biome_provider().biomes(&world).len(), 2);
}

#[test]
fn generator_population_and_structure_snapshots() {
    use super::generator::structure::*;
    let world = TestWorld;
    let mut region = LimitedRegion::new(&world, [1, -1], 16).unwrap();
    assert_eq!(region.center_block(), [16, -16]);
    assert_eq!(region.buffer(), 16);
    assert!(region.is_in_region([0, -64, -32]));
    assert!(region.is_in_region([47, 319, 15]));
    assert!(!region.is_in_region([48, 319, 15]));
    assert!(!region.is_in_region([47, 320, 15]));
    assert!(!region.contains_location([f64::NAN, 0.0, -2.0]));
    assert!(region.contains_location([1.0, 0.0, -2.0]));
    assert_eq!(region.biome([0, 0, 0]).unwrap(), "minecraft:plains");
    assert_eq!(
        region.schedule_block_update([-1, 0, 0]),
        Err(GenerationError::OutOfBounds)
    );
    struct Populator;
    impl BlockPopulator for Populator {
        fn populate(&self, context: &mut GenerationContext<'_>, region: &mut LimitedRegion<'_>) {
            assert_eq!(context.chunk, [1, -1]);
            region
                .set_block_state(
                    [10, 0, 0],
                    BlockState {
                        data: BlockData::material("minecraft:chest"),
                        tile_data: Some(42.into()),
                    },
                )
                .unwrap();
            region.schedule_block_update([10, 0, 0]).unwrap();
            region.schedule_fluid_update([10, 0, 0]).unwrap();
        }
    }
    Populator.populate(
        &mut GenerationContext {
            world: &world,
            random: &mut TestRandom,
            chunk: [1, -1],
        },
        &mut region,
    );
    assert_eq!(region.tile_entities().count(), 1);
    assert_eq!(region.block_updates(), region.fluid_updates());
    assert_eq!(
        region.block_state([10, 0, 0]).unwrap().unwrap().tile_data,
        Some(42.into())
    );
    let bounds = BoundingBox {
        min: [0.0; 3],
        max: [10.0; 3],
    };
    let generated = GeneratedStructure {
        bounding_box: bounds,
        structure: Structure {
            key: Structure::MINESHAFT_MESA.into(),
            structure_type: StructureType(StructureType::MINESHAFT.into()),
        },
        pieces: vec![StructurePiece {
            bounding_box: bounds,
        }],
        persistent_data: [("demo:id".into(), 17.into())].into(),
    };
    assert_eq!(generated.pieces[0].bounding_box, generated.bounding_box);
    assert_eq!(generated.structure.structure_type.0, "minecraft:mineshaft");
    assert_eq!(generated.persistent_data["demo:id"], 17.into());
}

#[test]
fn scoreboard_objectives_scores_and_display_slot_lifecycle() {
    let mut manager = ScoreboardManager::default();
    let mut other = manager.new_scoreboard();
    let board = manager.main_scoreboard_mut();
    let health = board
        .register_new_objective("hp", Criteria::HEALTH, None)
        .unwrap();
    let trigger = board
        .register_objective(
            "quest",
            Criteria::TRIGGER,
            Some("Quest"),
            RenderType::Integer,
        )
        .unwrap();
    assert_eq!(health.display_name(board).unwrap(), "");
    assert!(health.will_auto_update_display(board).unwrap());
    assert_eq!(health.render_type(board).unwrap(), RenderType::Integer);
    assert_eq!(
        health.criteria(board).unwrap().default_render_type(),
        RenderType::Hearts
    );
    assert!(!health.is_modifiable(board).unwrap());
    assert_eq!(board.objectives_by_criteria(Criterias::HEALTH).count(), 1);
    assert_eq!(board.scores("Alex").count(), 2);

    let hp = health.score(board, "Alex").unwrap();
    assert_eq!(hp.value(board), Ok(0));
    assert_eq!(hp.is_set(board), Ok(false));
    assert_eq!(hp.set(board, 20), Err(ScoreboardError::ReadOnly));
    assert_eq!(hp.is_set(board), Ok(false));
    board
        .update_criterion(&Criteria::HEALTH, "Alex", 20)
        .unwrap();
    assert_eq!(hp.value(board), Ok(20));
    let score = trigger.score_for(board, "Alex").unwrap();
    assert_eq!(board.scores_for("Alex").count(), 2);
    assert_eq!(score.objective(), &trigger);
    assert!(!score.is_triggerable(board).unwrap());
    score.set_triggerable(board, true).unwrap();
    score.set(board, 42).unwrap();
    assert!(score.is_triggerable(board).unwrap());
    assert_eq!(score.value(board), Ok(42));
    score
        .set_custom_name(board, Some("Alex's quest".into()))
        .unwrap();
    score
        .set_number_format(board, Some(NumberFormat::Blank))
        .unwrap();
    assert_eq!(
        score.number_format(board).unwrap(),
        Some(&NumberFormat::Blank)
    );
    assert_eq!(score.custom_name(board).unwrap(), Some("Alex's quest"));
    assert_eq!(trigger.number_format(board).unwrap(), None);
    assert_eq!(board.entries().into_iter().collect::<Vec<_>>(), ["Alex"]);
    assert_eq!(DisplaySlot::ALL.len(), 19);
    for slot in DisplaySlot::ALL {
        assert_eq!(DisplaySlot::from_id(slot.id()), Some(slot));
    }
    trigger
        .set_display_slot(board, Some(DisplaySlot::Sidebar))
        .unwrap();
    health
        .set_display_slot(board, Some(DisplaySlot::Sidebar))
        .unwrap();
    assert_eq!(trigger.display_slot(board), Ok(None));
    assert_eq!(board.objective_in_slot(DisplaySlot::Sidebar), Some(&health));
    health
        .set_display_slot(board, Some(DisplaySlot::BelowName))
        .unwrap();
    assert_eq!(board.objective_in_slot(DisplaySlot::Sidebar), None);
    health.unregister(board).unwrap();
    assert_eq!(board.objective_in_slot(DisplaySlot::BelowName), None);
    assert_eq!(health.name(board), Err(ScoreboardError::Unregistered));
    assert_eq!(hp.value(board), Err(ScoreboardError::Unregistered));
    assert!(hp.scoreboard(board).is_none());
    assert!(
        board
            .register_new_objective("hp", Criteria::DUMMY, None)
            .is_ok()
    );
    assert_eq!(
        health.is_modifiable(board),
        Err(ScoreboardError::Unregistered)
    );
    other
        .register_new_objective("quest", Criteria::TRIGGER, None)
        .unwrap();
    assert_eq!(
        score.set(&mut other, 100),
        Err(ScoreboardError::Unregistered)
    );
    score.reset(board).unwrap();
    assert!(board.entries().is_empty());
}

#[test]
fn scoreboard_teams_membership_options_and_statistic_names() {
    let mut board = Scoreboard::default();
    let first = board.register_team("first").unwrap();
    let second = board.register_team("second").unwrap();
    assert_eq!(
        board.register_team("second"),
        Err(ScoreboardError::Duplicate)
    );
    first.add_entries(&mut board, ["a", "b"]).unwrap();
    second.add_entry(&mut board, "a").unwrap();
    assert_eq!(board.team_for("a"), Some(second.clone()));
    assert_eq!(
        second.players(&board, |entry| (entry == "a").then_some(42)),
        Ok(vec![42])
    );
    assert_eq!(second.has_holder(&board, "a"), Ok(true));
    assert_eq!(first.size(&board), Ok(1));
    assert_eq!(first.has_entry(&board, "a"), Ok(false));
    assert_eq!(first.remove_entries(&mut board, ["b", "missing"]), Ok(true));
    assert!(!first.remove_entry(&mut board, "missing").unwrap());
    assert!(second.allow_friendly_fire(&board).unwrap());
    assert!(second.see_friendly_invisibles(&board).unwrap());
    assert!(!second.has_color(&board).unwrap());
    second
        .set_color(&mut board, Some(TeamColor::DarkAqua))
        .unwrap();
    second.set_prefix(&mut board, Some("[")).unwrap();
    second.set_suffix(&mut board, Some("]")).unwrap();
    assert_eq!(second.color(&board), Ok(Some(TeamColor::DarkAqua)));
    assert_eq!(second.prefix(&board), Ok("["));
    assert_eq!(second.suffix(&board), Ok("]"));
    second
        .set_option(&mut board, TeamOption::CollisionRule, OptionStatus::Never)
        .unwrap();
    second
        .set_name_tag_visibility(&mut board, NameTagVisibility::HideForOtherTeams)
        .unwrap();
    assert_eq!(
        second.option(&board, TeamOption::NameTagVisibility),
        Ok(OptionStatus::ForOtherTeams)
    );
    assert_eq!(
        second.name_tag_visibility(&board),
        Ok(NameTagVisibility::HideForOtherTeams)
    );
    assert_eq!(
        second.option(&board, TeamOption::DeathMessageVisibility),
        Ok(OptionStatus::Always)
    );
    second.unregister(&mut board).unwrap();
    assert_eq!(board.entry_team("a"), None);
    assert_eq!(
        second.remove_entries(&mut board, []),
        Err(ScoreboardError::Unregistered)
    );
    assert_eq!(
        Criteria::statistic(
            "MINE_BLOCK",
            Some(StatisticTarget::Block("minecraft:stone"))
        )
        .name(),
        "minecraft.mined:minecraft.stone"
    );
    assert_eq!(
        Criteria::statistic(
            "KILL_ENTITY",
            Some(StatisticTarget::Entity("minecraft:zombie"))
        )
        .name(),
        "minecraft.killed:minecraft.zombie"
    );
    assert_eq!(
        Criteria::statistic("SNEAK_TIME", None).name(),
        "minecraft.custom:minecraft.crouch_time"
    );
    assert_eq!(Criteria::TEAM_KILL_DARK_BLUE.name(), "teamkill.dark_blue");
    assert_eq!(Criteria::KILLED_BY_TEAM_RED.name(), "killedByTeam.red");
}
