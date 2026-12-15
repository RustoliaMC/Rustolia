use super::{Component, Key, Location, command::*, datacomponent::*, plugin::*};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;
use std::path::{Path, PathBuf};
use std::rc::Rc;

fn key(value: &str) -> Key {
    Key::parse(value).unwrap()
}

fn plugin(name: &str) -> PluginMeta {
    PluginMeta {
        name: name.into(),
        version: "1.0".into(),
        main_class: "example.Main".into(),
        folia_supported: true,
        ..PluginMeta::default()
    }
}

struct Provider(PluginMeta);

impl ComponentLogger for Provider {
    fn log(&self, _: LogLevel, _: &Component) {}
}

impl PluginProviderContext for Provider {
    fn configuration(&self) -> &PluginMeta {
        &self.0
    }
    fn logger(&self) -> &dyn ComponentLogger {
        self
    }
    fn data_directory(&self) -> &Path {
        Path::new("plugins/example")
    }
    fn plugin_source(&self) -> &Path {
        Path::new("plugins/example.jar")
    }
}

struct Bootstrap;
struct ClassFactory;

impl ProviderUtil<String> for ClassFactory {
    fn load_class(&self, name: &str) -> Result<String, PluginCreationError> {
        if name == "example.Main" {
            Ok(name.into())
        } else {
            Err(PluginCreationError(name.into()))
        }
    }
}

impl PluginBootstrap for Bootstrap {
    type Plugin = String;

    fn bootstrap(&mut self, context: &mut BootstrapContext<'_>) {
        assert_eq!(context.data_directory(), Path::new("plugins/example"));
        assert_eq!(context.plugin_source(), Path::new("plugins/example.jar"));
        context
            .logger()
            .log(LogLevel::Info, &Component::from("bootstrap"));
        context
            .lifecycle_manager()
            .register(&LifecycleEvents::COMMANDS, |event| {
                assert_eq!(event.cause(), Cause::Initial);
                event
                    .registrar()
                    .register_basic("hello", None, &["hi"], Hello)
                    .unwrap();
            })
            .unwrap();
    }
}

#[test]
fn bootstrap_defaults_and_command_registration() {
    let provider = Provider(plugin("Example"));
    let mut events = LifecycleEvents::default();
    let mut bootstrap = Bootstrap;
    bootstrap.bootstrap(&mut BootstrapContext::new(&provider, &mut events));
    assert_eq!(
        bootstrap.create_plugin(&provider, &ClassFactory).unwrap(),
        "example.Main"
    );
    assert_eq!(provider.0.display_name(), "Example v1.0");
    assert_eq!(provider.0.namespace(), "example");
    assert!(provider.0.is_folia_supported());
    assert!(events.blocks_plugin_reloading());
    let mut error_called = false;
    assert!(load_class(&ClassFactory, "missing.Main", || error_called = true).is_err());
    assert!(error_called);

    let mut event = ReloadableRegistrarEvent::new(Commands::default(), Cause::Initial);
    events.dispatch(&LifecycleEvents::COMMANDS, &mut event);
    assert!(event.registrar().dispatcher().is_err());
    let dispatcher = event.into_registrar().into_dispatcher();
    let source = Source::new(true);
    assert_eq!(dispatcher.execute("example:hi there", &source).unwrap(), 1);
    assert_eq!(*source.replies.borrow(), ["there"]);
}

#[derive(Default)]
struct Trace(Vec<&'static str>);
impl LifecycleEvent for Trace {}

#[test]
fn priorities_span_i32_and_preserve_equal_order() {
    let owner = plugin("Example");
    let mut events = LifecycleEvents::default();
    let ty = LifecycleEventTypeProvider::prioritized::<Trace>("priority", OwnerScope::Any);
    let mut manager = events.plugin_manager(&owner);
    manager
        .register_event_handler(ty.new_handler(|e| e.0.push("monitor")).monitor())
        .unwrap();
    manager.register(&ty, |e| e.0.push("default")).unwrap();
    manager
        .register_event_handler(
            ty.new_handler(|e| e.0.push("highest number"))
                .priority(i32::MAX),
        )
        .unwrap();
    manager
        .register_event_handler(
            ty.new_handler(|e| e.0.push("lowest number"))
                .priority(i32::MIN),
        )
        .unwrap();
    manager
        .register_event_handler(
            ty.new_handler(|e| e.0.push("second zero"))
                .monitor()
                .priority(0),
        )
        .unwrap();
    let mut trace = Trace::default();
    events.dispatch(&ty, &mut trace);
    assert_eq!(
        trace.0,
        [
            "lowest number",
            "default",
            "second zero",
            "highest number",
            "monitor"
        ]
    );
}

#[test]
fn monitorable_removal_keeps_registration_order() {
    let owner = plugin("Example");
    let other = plugin("Other");
    let mut events = LifecycleEvents::default();
    let ty = LifecycleEventTypeProvider::monitor::<Trace>("monitorable", OwnerScope::Plugin);
    let mut manager = events.plugin_manager(&owner);
    manager
        .register(&ty, |event| event.0.push("removed"))
        .unwrap();
    let mut manager = events.plugin_manager(&other);
    manager
        .register_event_handler(ty.new_handler(|e| e.0.push("monitor")).monitor())
        .unwrap();
    manager
        .register(&ty, |event| event.0.push("retained"))
        .unwrap();
    events.remove_owner(&owner, OwnerScope::Any);
    events
        .plugin_manager(&other)
        .register(&ty, |event| event.0.push("added"))
        .unwrap();
    let mut trace = Trace::default();
    events.dispatch(&ty, &mut trace);
    assert_eq!(trace.0, ["retained", "added", "monitor"]);
}

struct TestTags<E> {
    registry: Key,
    tags: BTreeMap<Key, Vec<E>>,
    owner: Option<String>,
    active: bool,
}

impl<E> TestTags<E> {
    fn new(registry: Key) -> Self {
        Self {
            registry,
            tags: BTreeMap::new(),
            owner: None,
            active: false,
        }
    }
}

impl<E> Registrar for TestTags<E> {
    fn set_current_owner(&mut self, owner: Option<&PluginMeta>) {
        self.owner = owner.map(|meta| meta.name.clone());
    }

    fn set_valid(&mut self, valid: bool) {
        self.active = valid;
    }
}

impl<E> TagRegistrar<E> for TestTags<E> {
    fn registry_key(&self) -> &Key {
        &self.registry
    }
    fn all_tags(&self) -> &BTreeMap<Key, Vec<E>> {
        &self.tags
    }
    fn add_to_tag(&mut self, tag: Key, entries: Vec<E>) {
        self.tags.entry(tag).or_default().extend(entries);
    }
    fn set_tag(&mut self, tag: Key, entries: Vec<E>) {
        assert!(self.active);
        assert_eq!(self.owner.as_deref(), Some("Example"));
        self.tags.insert(tag, entries);
    }
}

#[test]
fn tag_events_are_bootstrap_only_and_keyed_by_registry_and_phase() {
    let provider = Provider(plugin("Example"));
    let tags = LifecycleEvents::TAGS;
    let item_pre = tags.pre_flatten(key("item"));
    let item_post = tags.post_flatten(key("item"));
    let block_pre = tags.pre_flatten(key("block"));
    let discovery = LifecycleEvents::DATAPACK_DISCOVERY;
    assert_eq!(discovery.name(), "datapack_discovery");
    assert_eq!(item_pre.name(), "pre-flatten");
    assert_eq!(item_post.name(), "post-flatten");

    let mut events = LifecycleEvents::default();
    let mut manager = events.plugin_manager(&provider.0);
    assert!(manager.register(&item_pre, |_| {}).is_err());
    assert!(manager.register(&discovery, |_| {}).is_err());
    assert!(!events.blocks_plugin_reloading());
    BootstrapContext::new(&provider, &mut events)
        .lifecycle_manager()
        .register(&item_pre, |event| {
            assert_eq!(event.cause(), Cause::Reload);
            let tags = event.registrar();
            assert_eq!(tags.registry_key(), &key("item"));
            tags.set_tag(
                key("example:blocks"),
                vec![TagEntry::Value {
                    key: key("stone"),
                    required: true,
                }],
            );
        })
        .unwrap();

    let mut event = ReloadableRegistrarEvent::new(
        Box::new(TestTags::new(key("item"))) as Box<PreFlattenTagRegistrar>,
        Cause::Reload,
    );
    let mut post = ReloadableRegistrarEvent::new(
        Box::new(TestTags::new(key("item"))) as Box<PostFlattenTagRegistrar>,
        Cause::Reload,
    );
    events.dispatch(&block_pre, &mut event);
    events.dispatch(&item_post, &mut post);
    events.dispatch_for(&item_pre, &mut event, OwnerScope::Plugin);
    assert!(event.registrar().all_tags().is_empty());
    assert!(post.registrar().all_tags().is_empty());
    events.dispatch(&tags.pre_flatten(key("item")), &mut event);
    assert_eq!(
        event.registrar().tag(&key("example:blocks")),
        Some(
            &[TagEntry::Value {
                key: key("stone"),
                required: true
            }][..]
        )
    );
}

#[test]
fn registrar_access_is_cleared_when_a_handler_panics() {
    let provider = Provider(plugin("Example"));
    let ty = LifecycleEventTypeProvider::prioritized::<RegistrarEvent<TestTags<Key>>>(
        "panic",
        OwnerScope::Bootstrap,
    );
    let mut events = LifecycleEvents::default();
    BootstrapContext::new(&provider, &mut events)
        .lifecycle_manager()
        .register(&ty, |_| panic!("test handler"))
        .unwrap();
    let mut event = RegistrarEvent::new(TestTags::new(key("item")));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        events.dispatch(&ty, &mut event)
    }));
    assert!(result.is_err());
    assert!(event.registrar().owner.is_none());
    assert!(!event.registrar().active);
}

#[test]
fn permissions_normalize_names_and_recalculate_defaults() {
    let mut manager = Permissions::<u64>::default();
    let mut permission = Permission {
        name: "Example.Read".into(),
        description: "Read".into(),
        default: PermissionDefault::Op,
        children: BTreeMap::new(),
    };
    manager.add_permission(permission.clone()).unwrap();
    assert!(manager.add_permission(permission.clone()).is_err());
    assert!(manager.permission("EXAMPLE.READ").is_some());
    assert_eq!(manager.default_permissions(true).len(), 1);
    assert!(manager.default_permissions(false).is_empty());
    permission.default = PermissionDefault::NotOp;
    manager.recalculate_permission_defaults(&permission);
    assert!(manager.default_permissions(true).is_empty());
    assert_eq!(manager.default_permissions(false).len(), 1);
    manager.subscribe_to_permission("EXAMPLE.READ", 7);
    manager.subscribe_to_default_perms(false, 7);
    assert_eq!(
        manager.permission_subscriptions("Example.Read"),
        BTreeSet::from([7])
    );
    assert_eq!(
        manager.default_perm_subscriptions(false),
        BTreeSet::from([7])
    );
    manager.unsubscribe_from_permission("example.read", &7);
    manager.unsubscribe_from_default_perms(false, &7);
    assert!(manager.permission_subscriptions("Example.Read").is_empty());
    assert!(manager.default_perm_subscriptions(false).is_empty());
    manager.clear_permissions();
    assert!(manager.permissions().is_empty());
}

struct MavenBackend {
    warnings: Rc<RefCell<Vec<String>>>,
    fail: bool,
}

impl MavenRepositorySystem for MavenBackend {
    fn resolve_dependencies(
        &self,
        dependencies: &[MavenDependency],
        repos: &[RemoteRepository],
        cache: &Path,
        checksum: bool,
    ) -> Result<Vec<PathBuf>, Box<dyn std::error::Error + Send + Sync>> {
        assert_eq!(dependencies[0].artifact, "library");
        assert_eq!(repos[0].id, "central");
        assert_eq!(cache, Path::new("libraries"));
        assert!(checksum);
        if self.fail {
            Err(std::io::Error::other("checksum mismatch").into())
        } else {
            Ok(vec!["direct.jar".into(), "transitive.jar".into()])
        }
    }

    fn warn_direct_central(&self, repository: &RemoteRepository) {
        self.warnings.borrow_mut().push(repository.url.clone());
    }
}

#[test]
fn classpath_uses_resolution_order_and_preserves_failures() {
    let directory =
        std::env::temp_dir().join(format!("paper-plugin-command-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let jar = directory.join("plugin-library.jar");
    std::fs::write(&jar, []).unwrap();
    let provider = Provider(plugin("Example"));
    let warnings = Rc::new(RefCell::new(Vec::new()));
    let build_maven = |fail| {
        let mut maven = MavenLibraryResolver::new(MavenBackend {
            warnings: warnings.clone(),
            fail,
        });
        maven.add_repository(RemoteRepository {
            id: "central".into(),
            url: "https://repo.maven.apache.org/maven2".into(),
        });
        maven.add_dependency(MavenDependency {
            group: "example".into(),
            artifact: "library".into(),
            version: "1".into(),
            extension: "jar".into(),
            classifier: None,
            scope: "compile".into(),
            optional: false,
            exclusions: vec![],
        });
        maven
    };
    let mut classpath = PluginClasspathBuilder::new(&provider);
    classpath
        .add_library(JarLibrary(jar.clone()))
        .add_library(build_maven(false));
    let resolved = classpath.resolve();
    std::fs::remove_file(&jar).unwrap();
    std::fs::remove_dir(&directory).unwrap();
    assert_eq!(
        resolved.unwrap(),
        [jar, "direct.jar".into(), "transitive.jar".into()]
    );
    assert!(
        classpath
            .resolve()
            .unwrap_err()
            .to_string()
            .contains("Could not find library")
    );
    let mut paths = Vec::new();
    let error = build_maven(true).register(&mut paths).unwrap_err();
    assert_eq!(error.to_string(), "Error resolving libraries");
    assert!(std::error::Error::source(&error).is_some());
    assert!(paths.is_empty());
    assert_eq!(warnings.borrow().len(), 2);
}

#[derive(Clone)]
struct Source {
    allowed: bool,
    executor: Option<Entity>,
    location: Location,
    replies: RefCell<Vec<String>>,
}
impl Source {
    fn new(allowed: bool) -> Self {
        Self {
            allowed,
            executor: None,
            replies: RefCell::new(Vec::new()),
            location: Location {
                world: key("overworld"),
                x: 1.5,
                y: 64.0,
                z: 4.0,
                yaw: 0.0,
                pitch: 0.0,
            },
        }
    }
}

impl CommandSender for Source {
    fn has_permission(&self, node: &str) -> bool {
        self.allowed && node == "example.read"
    }
}

impl CommandSourceStack for Source {
    fn sender(&self) -> &dyn CommandSender {
        self
    }
    fn location(&self) -> &Location {
        &self.location
    }
    fn executor(&self) -> Option<Entity> {
        self.executor
    }
    fn with_location(&self, location: Location) -> Box<dyn CommandSourceStack + '_> {
        Box::new(Self {
            location,
            ..self.clone()
        })
    }
    fn with_executor(&self, executor: Entity) -> Box<dyn CommandSourceStack + '_> {
        Box::new(Self {
            executor: Some(executor),
            ..self.clone()
        })
    }
    fn send_reply(&self, component: Component) {
        self.replies.borrow_mut().push(component.text);
    }
    fn send_success(&self, component: Component, notify: bool) {
        self.replies
            .borrow_mut()
            .push(format!("{notify}:{}", component.text));
    }
    fn send_failure(&self, component: Component) {
        self.send_reply(component);
    }
    fn deserialize_rich(
        &self,
        input: &str,
        audience: Audience<'_>,
        _: &[&dyn TagResolver],
    ) -> Component {
        let prefix = match audience {
            Audience::Sender(_) => "sender",
            Audience::Player(_) => "player",
        };
        Component::from(format!("{prefix}:{input}").as_str())
    }
}

struct Hello;
impl BasicCommand for Hello {
    fn execute(
        &self,
        source: &dyn CommandSourceStack,
        args: &[&str],
    ) -> Result<(), CommandSyntaxError> {
        source.send_reply(Component::from(args.join("|").as_str()));
        Ok(())
    }
}

struct RestrictedHello;
impl BasicCommand for RestrictedHello {
    fn execute(
        &self,
        source: &dyn CommandSourceStack,
        args: &[&str],
    ) -> Result<(), CommandSyntaxError> {
        Hello.execute(source, args)
    }

    fn suggest(&self, _: &dyn CommandSourceStack, args: &[&str]) -> Vec<String> {
        vec![format!("[{}]", args.join("|"))]
    }

    fn permission(&self) -> Option<&str> {
        Some("example.read")
    }
}

#[test]
fn basic_command_defaults_match_paper() {
    let source = Source::new(false);
    assert_eq!(Hello.permission(), None);
    assert!(Hello.can_use(source.sender()));
    assert!(Hello.suggest(&source, &["anything"]).is_empty());
    assert!(!RestrictedHello.can_use(source.sender()));
    assert!(RestrictedHello.can_use(Source::new(true).sender()));
}

#[test]
fn basic_suggestions_use_trailing_empty_argument_and_word_offset() {
    let mut commands = Commands::default();
    commands
        .register_basic_for(
            &plugin("Example"),
            "hello",
            Some("Greeting"),
            &["hi"],
            RestrictedHello,
        )
        .unwrap();
    let dispatcher = commands.into_dispatcher();
    let source = Source::new(true);
    assert_eq!(dispatcher.execute("hi one  two", &source).unwrap(), 1);
    assert_eq!(dispatcher.execute("hello", &source).unwrap(), 1);
    let suggestions = ready_result(dispatcher.suggestions("hello one tw", &source));
    assert_eq!(suggestions.start, 10);
    assert_eq!(suggestions.values, BTreeSet::from(["[one|tw]".into()]));
    let suggestions = ready_result(dispatcher.suggestions("hello one ", &source));
    assert_eq!(suggestions.start, 10);
    assert_eq!(suggestions.values, BTreeSet::from(["[one|]".into()]));
    assert_eq!(*source.replies.borrow(), ["one|two", ""]);
    assert!(dispatcher.execute("hi one", &Source::new(false)).is_err());
}

#[test]
fn dispatcher_respects_alias_collisions_restrictions_and_literal_precedence() {
    let mut dispatcher = CommandDispatcher::default();
    dispatcher.insert_bukkit(Commands::literal("old")).unwrap();
    dispatcher
        .insert_vanilla(Commands::literal("replace"))
        .unwrap();
    let mut commands = Commands::new(dispatcher);
    let node = Commands::literal("read")
        .with_requirement(Commands::restricted(|_| true))
        .then(Commands::literal("literal").executes(|_| Ok(10)))
        .then(
            Commands::argument("name", StringArgument::Word)
                .executes(|context| Ok(context.argument::<String>("name")?.len() as i32)),
        );
    let labels = commands
        .register_for(
            &plugin("Example"),
            node,
            Some("Read"),
            &["old", "replace", "read"],
        )
        .unwrap();
    assert_eq!(
        labels,
        BTreeSet::from([
            "example:old".into(),
            "example:read".into(),
            "example:replace".into(),
            "read".into(),
            "replace".into()
        ])
    );
    let dispatcher = commands.into_dispatcher();
    let source = Source::new(true);
    assert_eq!(dispatcher.execute("read literal", &source).unwrap(), 10);
    assert_eq!(dispatcher.execute("replace other", &source).unwrap(), 5);
    assert_eq!(
        ready_result(dispatcher.suggestions("read lit", &source)).values,
        BTreeSet::from(["literal".into()])
    );
    assert!(dispatcher.execute("old other", &source).is_err());
    assert!(
        dispatcher
            .execute_with_context("read literal", &source, true)
            .is_err()
    );
}

struct Number;
impl ArgumentType<i32> for Number {
    fn parse(&self, reader: &mut StringReader<'_>) -> Result<i32, CommandSyntaxError> {
        reader
            .read_unquoted_string()
            .parse()
            .map_err(|_| CommandSyntaxError::new("Expected integer"))
    }
    fn examples(&self) -> Vec<String> {
        vec!["10".into()]
    }
}
struct Distance;
impl ConvertedArgumentType<f64, i32> for Distance {
    fn native_type(&self) -> &dyn ArgumentType<i32> {
        &Number
    }
    fn convert(&self, value: i32) -> Result<f64, CommandSyntaxError> {
        Ok(f64::from(value))
    }
    fn convert_with_source(
        &self,
        value: i32,
        source: &dyn CommandSourceStack,
    ) -> Result<f64, CommandSyntaxError> {
        Ok(f64::from(value) + source.location().x)
    }
}

#[test]
fn converted_arguments_use_source_and_native_examples() {
    let distance = CustomArgument::new(Converted(Distance));
    assert_eq!(distance.examples(), ["10"]);
    assert_eq!(distance.parse(&mut StringReader::new("10")).unwrap(), 10.0);
    assert_eq!(
        distance
            .parse_with_source(&mut StringReader::new("10"), &Source::new(false))
            .unwrap(),
        11.5
    );
    let mut reader = StringReader::new("\"héllo \\\"there\\\"\" next");
    assert_eq!(reader.read_string().unwrap(), "héllo \"there\"");
    assert_eq!(reader.remaining(), " next");
    assert!(StringReader::new("\"invalid\\z\"").read_string().is_err());
    assert!(StringReader::new("é").set_cursor(1).is_err());
}

#[test]
fn resolves_source_stack_positions_and_checks_registry_identity() {
    let source = Source::new(true);
    let executor = Entity {
        id: 12,
        is_player: true,
    };
    assert!(source.player_or_error().is_err());
    let player_source = source.with_executor(executor);
    assert_eq!(player_source.player_or_error().unwrap(), Player(12));
    assert_eq!(player_source.entity_or_error().unwrap(), executor);
    source.send_rich_success("ok", &[]);
    source.send_rich_failure("bad", &[]);
    assert_eq!(*source.replies.borrow(), ["true:sender:ok", "sender:bad"]);

    let resolver: Box<ColumnBlockPositionResolver> = Box::new(|stack: &dyn CommandSourceStack| {
        Ok(ColumnBlockPosition {
            x: stack.location().x.floor() as i32,
            z: stack.location().z.floor() as i32,
        })
    });
    assert_eq!(
        resolver.resolve(&*player_source).unwrap().to_position(10),
        BlockPosition { x: 1, y: 10, z: 4 }
    );
    assert_eq!(
        ColumnFinePosition { x: 0.5, z: 3.5 }.to_position(10.5),
        FinePosition {
            x: 0.5,
            y: 10.5,
            z: 3.5
        }
    );

    let mut context = CommandContext::new(&source, "");
    context.insert_argument("entry", TypedKey::<u8>::new(key("item"), key("stone")));
    assert_eq!(
        RegistryArgumentExtractor::typed_key::<u8>(&context, &key("item"), "entry")
            .unwrap()
            .key,
        key("stone")
    );
    assert!(RegistryArgumentExtractor::typed_key::<u8>(&context, &key("block"), "entry").is_err());
}

#[test]
fn range_bounds_reject_reversed_and_nan_values() {
    let range = Range::new(Bound::Included(i32::MIN), Bound::Excluded(i32::MAX)).unwrap();
    assert!(range.range().contains(&i32::MIN));
    assert!(!range.contains(&i32::MAX));
    assert!(Range::closed(2, 1).is_err());
    assert!(Range::new(Bound::Excluded(2), Bound::Excluded(2)).is_err());
    assert!(Range::new(Bound::Unbounded, Bound::Included(f64::NAN)).is_err());
    let range = Range::new(Bound::<f64>::Unbounded, Bound::Unbounded).unwrap();
    assert!(!range.contains(&f64::NAN));
}

#[test]
fn data_component_catalog_has_pinned_keys_kinds_and_persistence() {
    let catalog = DataComponentTypes::ALL;
    let keys: BTreeSet<_> = catalog.iter().map(|component| component.key()).collect();
    assert_eq!(catalog.len(), 109);
    assert_eq!(keys.len(), catalog.len());
    let markers: Vec<_> = catalog
        .iter()
        .filter(|component| !component.is_valued())
        .map(|component| component.key())
        .collect();
    assert_eq!(
        markers,
        [
            "minecraft:unbreakable",
            "minecraft:intangible_projectile",
            "minecraft:glider",
            "minecraft:waxed"
        ]
    );
    let transient: Vec<_> = catalog
        .iter()
        .filter(|component| !component.is_persistent())
        .map(|component| component.key())
        .collect();
    assert_eq!(transient, ["minecraft:map_post_processing"]);
    assert_eq!(
        DataComponentTypes::get(&key("block_state")),
        Some(DataComponentTypes::BLOCK_DATA.component_type())
    );
    assert!(DataComponentTypes::get(&key("map_color")).is_none());
    assert!(DataComponentTypes::get(&key("creative_slot_lock")).is_none());
    assert_eq!(
        DataComponentTypes::CUSHION_COLOR.key(),
        "minecraft:cushion/color"
    );
}

#[test]
fn typed_values_preserve_previous_data_if_a_builder_fails() {
    let mut stack = ItemStack::new(key("book"), 1);
    stack
        .components
        .set(DataComponentTypes::MAX_STACK_SIZE, 16)
        .unwrap();
    assert!(
        stack
            .components
            .set(DataComponentTypes::MAX_STACK_SIZE, 0)
            .is_err()
    );
    assert_eq!(
        stack.components.get(DataComponentTypes::MAX_STACK_SIZE),
        Some(&16)
    );
    stack.components.set_marker(DataComponentTypes::UNBREAKABLE);
    assert!(stack.components.has(DataComponentTypes::UNBREAKABLE));
    stack
        .components
        .set_builder(
            DataComponentTypes::FOOD,
            FoodProperties::builder().nutrition(5),
        )
        .unwrap();
    assert!(
        stack
            .components
            .set_builder(
                DataComponentTypes::FOOD,
                FoodProperties::builder().nutrition(-1)
            )
            .is_err()
    );
    assert_eq!(
        stack
            .components
            .get(DataComponentTypes::FOOD)
            .unwrap()
            .nutrition(),
        5
    );
    assert_eq!(stack, stack.clone());
    assert!(stack.components.remove(DataComponentTypes::UNBREAKABLE));
}

#[test]
fn combat_defaults_and_checked_component_fields() {
    let reach = AttackRange::builder().build().unwrap();
    assert_eq!(
        (
            reach.min_reach(),
            reach.max_reach(),
            reach.max_creative_reach(),
            reach.hitbox_margin()
        ),
        (0.0, 3.0, 5.0, 0.3)
    );
    assert!(AttackRange::builder().max_reach(64.01).build().is_err());
    assert!(AttackRange::builder().mob_factor(f32::NAN).build().is_err());
    assert_eq!(
        SwingAnimation::builder().build().unwrap().r#type(),
        SwingAnimationType::Whack
    );
    assert_eq!(SwingAnimation::builder().build().unwrap().duration(), 6);
    assert!(SwingAnimation::builder().duration(-1).build().is_err());
    let blocks = BlocksAttacks::builder().build().unwrap();
    assert_eq!(blocks.disable_cooldown_scale(), 1.0);
    assert!(blocks.damage_reductions().is_empty());
    assert_eq!(blocks.item_damage().damage_to_apply(0.99), 0);
    assert_eq!(blocks.item_damage().damage_to_apply(2.75), 2);
    let reduction = DamageReduction::builder().build().unwrap();
    assert_eq!(reduction.horizontal_blocking_angle(), 90.0);
    assert!(
        DamageReduction::builder()
            .horizontal_blocking_angle(0.0)
            .build()
            .is_err()
    );
    assert!(KineticWeapon::condition(20, -1.0, -0.1).is_err());
}

#[test]
fn buildable_components_clone_and_consumable_effects_are_validated() {
    let mut foods = ComponentValues::default();
    let food = FoodProperties::builder()
        .nutrition(3)
        .saturation(1.0)
        .build()
        .unwrap();
    let copy = food.to_builder().can_always_eat(true).build().unwrap();
    foods.set(DataComponentTypes::FOOD, copy).unwrap();
    assert!(!food.can_always_eat());
    let default = Consumable::builder().build().unwrap();
    assert_eq!(default.consume_seconds(), 1.6);
    assert_eq!(default.sound(), &key("entity.generic.eat"));
    let ConsumeEffect::TeleportRandomly(teleport) =
        ConsumeEffect::teleport_randomly_effect(4.0).unwrap()
    else {
        panic!("expected teleport effect");
    };
    assert!(teleport.directional_particles());
    assert!(ConsumeEffect::teleport_randomly_effect(0.0).is_err());
    assert!(ConsumeEffect::apply_status_effects(vec![], 1.01).is_err());
    let updated = default
        .to_builder()
        .add_effect(ConsumeEffect::clear_all_status_effects())
        .build()
        .unwrap();
    assert!(default.consume_effects().is_empty());
    assert_eq!(updated.consume_effects().len(), 1);
    let use_effects = UseEffects::builder().build().unwrap();
    assert!(use_effects.interact_vibrations());
    assert_eq!(use_effects.speed_multiplier(), 0.2);
}

#[test]
fn block_item_properties_apply_to_a_fresh_compatible_block_state() {
    struct Registry;
    impl BlockStateRegistry for Registry {
        fn default_data(&self, block: &Key) -> BlockData {
            BlockData {
                block_type: block.clone(),
                properties: BTreeMap::from([("axis".into(), "y".into())]),
            }
        }
        fn accepts_property(&self, _: &Key, name: &str, value: &str) -> bool {
            name == "axis" && matches!(value, "x" | "y" | "z")
        }
    }
    let edit = BlockItemDataProperties::from_properties(BTreeMap::from([
        ("axis".into(), "x".into()),
        ("missing".into(), "bad".into()),
    ]));
    let base = Registry.default_data(&key("oak_log"));
    let updated = edit.apply_to(&base, &Registry);
    assert_eq!(base.properties["axis"], "y");
    assert_eq!(
        updated.properties,
        BTreeMap::from([("axis".into(), "x".into())])
    );
    assert_eq!(updated, edit.create_block_data(&key("oak_log"), &Registry));
    assert_eq!(
        BlockItemDataProperties::builder()
            .build()
            .unwrap()
            .apply_to(&base, &Registry),
        base
    );
}

#[test]
fn item_snapshots_enforce_collection_rules() {
    let empty = ItemStack::new(key("air"), 0);
    let item = ItemStack::new(key("stone"), 3);
    assert!(BundleContents::new([empty.clone()]).is_err());
    assert!(ChargedProjectiles::new([empty.clone()]).is_err());
    assert!(UseRemainder::new(empty.clone()).is_err());
    assert!(ItemContainerContents::new(std::iter::repeat_n(empty.clone(), 257)).is_err());
    let container =
        ItemContainerContents::new([empty.clone(), item.clone(), empty.clone()]).unwrap();
    assert_eq!(container.contents(), &[empty, item]);
    assert!(
        ItemEnchantments::builder()
            .add(key("sharpness"), 256)
            .build()
            .is_err()
    );
    assert!(Fireworks::builder().flight_duration(-1).build().is_err());
}

#[test]
fn sign_book_profile_and_lore_builders_validate_text() {
    let sign = SignText::new(vec![Component::from("one")]).unwrap();
    assert_eq!(sign.lines().len(), 4);
    assert!(sign.to_builder().line(4, Component::from("five")).is_err());
    let sign_copy = sign
        .to_builder()
        .line(3, Component::from("four"))
        .unwrap()
        .build()
        .unwrap();
    assert_ne!(sign, sign_copy);
    assert!(
        WritableBookContent::builder()
            .add_page("😀".repeat(513))
            .build()
            .is_err()
    );
    let book = WrittenBookContent::builder(String::from("Title"), "Author")
        .add_filtered_page(Filtered::new(
            Component::from("raw"),
            Some(Component::from("filtered")),
        ))
        .build()
        .unwrap();
    assert_eq!(book.as_book().title.text, "Title");
    assert_eq!(book.as_book().pages[0].text, "filtered");
    assert!(
        WrittenBookContent::builder("😀".repeat(17), "Author")
            .build()
            .is_err()
    );
    let profile = ResolvableProfile::builder()
        .name(Some("Player".into()))
        .build()
        .unwrap();
    assert!(profile.dynamic());
    assert!(
        ResolvableProfile::builder()
            .name(Some("invalid name".into()))
            .build()
            .is_err()
    );
    let lore = ItemLore::new(vec![Component::from("lore")]).unwrap();
    assert!(lore.lines()[0].style.is_empty());
    assert_eq!(lore.styled_lines()[0].style["color"], "dark_purple");
    assert!(ItemLore::new(vec![Component::default(); 257]).is_err());
}

#[test]
fn potion_color_uses_visible_effect_weights_and_custom_override() {
    let effect = |color, amplifier, particles| PotionEffect {
        effect_type: key("speed"),
        duration: 30,
        amplifier,
        ambient: false,
        particles,
        icon: true,
        color,
    };
    let contents = PotionContents::builder()
        .add_custom_effects([
            effect(Color::rgb(0, 100, 0), 1, true),
            effect(Color::rgb(30, 10, 30), 0, true),
            effect(Color::WHITE, 100, false),
        ])
        .build()
        .unwrap();
    assert_eq!(contents.all_effects().count(), 3);
    assert_eq!(contents.compute_effective_color(), Color::rgb(10, 70, 10));
    assert_eq!(
        PotionContents::builder()
            .custom_color(Some(Color::WHITE))
            .build()
            .unwrap()
            .compute_effective_color(),
        Color::WHITE
    );
}

#[test]
fn tooltip_additions_preserve_order_and_deduplicate() {
    let damage = DataComponentTypes::DAMAGE.component_type();
    let food = DataComponentTypes::FOOD.component_type();
    let display = TooltipDisplay::builder()
        .add_hidden_components([food, damage, food])
        .hidden_components([damage])
        .build()
        .unwrap();
    assert_eq!(display.hidden_components(), &[food, damage]);
    assert!(!display.hide_tooltip());
}

#[test]
fn types_created_by_the_provider_have_distinct_identity() {
    let first = LifecycleEventTypeProvider::prioritized::<Trace>("same_name", OwnerScope::Any);
    let second = LifecycleEventTypeProvider::prioritized::<Trace>("same_name", OwnerScope::Any);
    let mut events = LifecycleEvents::default();
    events
        .plugin_manager(&plugin("Example"))
        .register(&first, |event| event.0.push("first"))
        .unwrap();
    let mut trace = Trace::default();
    events.dispatch(&second, &mut trace);
    assert!(trace.0.is_empty());
    events.dispatch(&first, &mut trace);
    assert_eq!(trace.0, ["first"]);
}

#[test]
fn signed_message_resolver_receives_argument_name_and_context() {
    use std::task::{Context, Poll, Waker};

    struct Signed(String);

    impl SignedMessageResolver for Signed {
        fn content(&self) -> &str {
            &self.0
        }

        fn resolve_signed_message<'a>(
            &'a self,
            name: &str,
            context: &'a CommandContext<'_>,
        ) -> Result<SignedMessageFuture<'a>, CommandSyntaxError> {
            let sender = context.source().player_or_error()?.0;
            let content = context.argument::<String>(name)?.clone();
            Ok(Box::pin(async move {
                Ok(SignedMessage {
                    content,
                    sender,
                    timestamp_seconds: 42,
                    timestamp_nanos: 0,
                    salt: 3,
                    unsigned_content: None,
                    signature: Some(vec![1, 2, 3]),
                })
            }))
        }
    }

    let source = Source::new(false);
    let player = source.with_executor(Entity {
        id: 7,
        is_player: true,
    });
    let mut context = CommandContext::new(&*player, "say hello");
    context.insert_argument("message", String::from("hello"));
    let resolver = Signed("hello".into());
    assert_eq!(resolver.content(), "hello");
    assert!(
        resolver
            .resolve_signed_message("missing", &context)
            .is_err()
    );
    let mut result = resolver
        .resolve_signed_message("message", &context)
        .unwrap();
    let Poll::Ready(Ok(message)) = result
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    else {
        panic!("expected the test host to return a ready message");
    };
    assert_eq!((message.sender, message.content.as_str()), (7, "hello"));
    assert_eq!(message.signature, Some(vec![1, 2, 3]));
}

fn ready_result<F: std::future::Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    let std::task::Poll::Ready(result) = future.as_mut().poll(&mut context) else {
        panic!("expected an immediately ready test provider");
    };
    result
}

#[test]
fn brigadier_completion_awaits_custom_argument_suggestions() {
    use std::future::{Future, poll_fn};
    use std::task::{Context, Poll, Waker};

    struct Deferred;
    impl CustomArgumentType<i32, i32> for Deferred {
        fn parse(&self, reader: &mut StringReader<'_>) -> Result<i32, CommandSyntaxError> {
            Number.parse(reader)
        }

        fn native_type(&self) -> &dyn ArgumentType<i32> {
            &Number
        }

        fn list_suggestions<'a>(
            &'a self,
            _context: &'a CommandContext<'_>,
            mut builder: SuggestionsBuilder<'a>,
        ) -> SuggestionsFuture<'a> {
            Box::pin(async move {
                let mut pending = true;
                poll_fn(|context| {
                    if std::mem::take(&mut pending) {
                        context.waker().wake_by_ref();
                        Poll::Pending
                    } else {
                        Poll::Ready(())
                    }
                })
                .await;
                builder.suggest("42");
                builder.build()
            })
        }
    }

    let mut commands = Commands::default();
    let node = Commands::literal("number")
        .then(Commands::argument("value", CustomArgument::new(Deferred)));
    commands
        .register_for(&plugin("Example"), node, None, &[])
        .unwrap();
    let dispatcher = commands.into_dispatcher();
    let source = Source::new(false);
    let mut completion = std::pin::pin!(dispatcher.suggestions("number 4", &source));
    let mut context = Context::from_waker(Waker::noop());
    assert!(completion.as_mut().poll(&mut context).is_pending());
    assert_eq!(
        completion.as_mut().poll(&mut context),
        Poll::Ready(Suggestions {
            start: 7,
            values: BTreeSet::from(["42".into()]),
        })
    );
}
