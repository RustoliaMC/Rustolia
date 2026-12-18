use super::arguments::{
    ArgumentType, ArgumentValue, NativeArgument, NativeKind, NativeResolution, NativeValue,
    SignedMessage, StringReader,
};
use super::builtins::{
    GlobalTask, ItemComponent, ItemSnapshot, PaperCommandHost, install_canvas_commands,
};
use super::catalog::{PAPER_REGISTRIES, RegistryId, RegistryKind, by_api_key, by_game_key};
use super::commands::{
    ApiNode, BuildContext, CommandError, CommandHandle, CommandHost, CommandNode, PaperCommands,
    PluginMeta,
};
use super::conversions::{Conversions, Converter, PaperTypedDataAdapters, update_serialized_key};
use super::data::{EntryData, PaperRegistryBuilder, Value};
use super::registry::{PaperRegistryAccess, RegistrationInfo, RegistryError};
use super::sets::{
    Key, RegistryHolder, RegistrySet, RegistryValueSetBuilder, ResolvedHolder, ResolvedSet, TagKey,
    TypedKey,
};
use super::source::{
    Component, EntityHandle, PaperCommandSourceStack, Reply, SenderHandle, SourceHandle,
    SourceHost, WorldHandle,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

const SOURCE: PaperCommandSourceStack = PaperCommandSourceStack(SourceHandle(10));

fn typed(id: RegistryId, key: &str) -> TypedKey {
    TypedKey::new(id, key).unwrap()
}
fn key(key: &str) -> Key {
    Key::parse(key).unwrap()
}

fn game_event(range: i32) -> EntryData {
    EntryData::from_native(
        RegistryId::GAME_EVENT,
        BTreeMap::from([("range".into(), Value::Integer(range))]),
    )
}

fn access() -> PaperRegistryAccess {
    let mut access = PaperRegistryAccess::new();
    access.finish_bootstrap();
    access
}

fn commands() -> PaperCommands {
    let mut commands = PaperCommands::new();
    commands.set_dispatcher(BuildContext(1));
    commands.set_current_context(Some(PluginMeta {
        handle: 22,
        namespace: "demo".into(),
    }));
    commands
}

#[test]
fn catalog_matches_pinned_counts_and_key_flags() {
    assert_eq!(PAPER_REGISTRIES.len(), 46);
    assert_eq!(
        PAPER_REGISTRIES
            .iter()
            .filter(|r| r.meta.kind == RegistryKind::BuiltIn)
            .count(),
        15
    );
    assert_eq!(
        PAPER_REGISTRIES
            .iter()
            .filter(|r| r.meta.kind == RegistryKind::DataDriven)
            .count(),
        27
    );
    assert_eq!(
        PAPER_REGISTRIES
            .iter()
            .filter(|r| r.meta.kind == RegistryKind::ApiOnly)
            .count(),
        4
    );
    assert_eq!(
        PAPER_REGISTRIES
            .iter()
            .map(|r| r.api_key)
            .collect::<BTreeSet<_>>()
            .len(),
        46
    );
    assert_eq!(
        PAPER_REGISTRIES
            .iter()
            .map(|r| r.game_key)
            .collect::<BTreeSet<_>>()
            .len(),
        46
    );
    assert_eq!(
        PAPER_REGISTRIES.iter().filter(|r| r.meta.delayed).count(),
        13
    );
    assert_eq!(
        PAPER_REGISTRIES
            .iter()
            .filter(|r| r.meta.supports_direct)
            .count(),
        6
    );
    for entry in PAPER_REGISTRIES {
        assert_eq!(by_api_key(entry.api_key), Some(entry.id));
        assert_eq!(by_game_key(entry.game_key), Some(entry.id));
    }
    assert_eq!(
        RegistryId::BIOME.entry().game_key,
        "minecraft:worldgen/biome"
    );
    assert!(RegistryId::SULFUR_CUBE_ARCHETYPE.entry().meta.writable);
    assert!(RegistryId::WORLD_CLOCK.entry().meta.writable);
    assert!(RegistryId::TIMELINE.entry().meta.writable);
    let sound = RegistryId::SOUND_EVENT.entry().meta;
    assert!(sound.buildable && sound.supports_direct && !sound.writable);
}

#[test]
fn access_distinguishes_unknown_delayed_and_loaded() {
    let mut access = access();
    let id = RegistryId::BIOME;
    let delayed = access.legacy("Biome").unwrap();
    assert!(matches!(
        delayed.resolve(&access),
        Err(RegistryError::Unavailable(RegistryId::BIOME))
    ));
    assert!(matches!(
        access.registry_by_key("example:missing"),
        Err(RegistryError::UnknownRegistry(_))
    ));
    assert!(matches!(
        access.registry_by_key("worldgen/biome"),
        Err(RegistryError::Unavailable(RegistryId::BIOME))
    ));
    assert_eq!(access.open_game_registry("worldgen/biome"), Ok(Some(id)));
    assert!(delayed.resolve(&access).is_ok());
    assert_eq!(access.open_game_registry("unmapped"), Ok(None));
    assert_eq!(access.open(id), Err(RegistryError::DuplicateRegistry(id)));

    access.open(RegistryId::ENTITY_TYPE).unwrap();
    assert_eq!(access.loaded_server_backed().collect::<Vec<_>>(), vec![id]);
    let serialized = typed(RegistryId::ATTRIBUTE, "generic.max_health");
    assert_eq!(
        update_serialized_key(&serialized).unwrap().key,
        key("max_health")
    );
    let serialized = typed(RegistryId::ENCHANTMENT, "sweeping");
    assert_eq!(
        update_serialized_key(&serialized).unwrap().key,
        key("sweeping_edge")
    );
}

#[test]
fn access_checks_reference_locks_and_cross_store_handles() {
    let id = RegistryId::GAME_EVENT;
    let mut left = access();
    let mut right = access();
    left.open(id).unwrap();
    right.open(id).unwrap();
    let name = typed(id, "test:example");
    assert_eq!(
        left.api_holder(&name),
        Ok(RegistryHolder::Unbound(name.clone()))
    );
    left.lock_reference_holders(id).unwrap();
    assert_eq!(
        left.api_holder(&name),
        Err(RegistryError::MissingKey(name.clone()))
    );
    let first = left
        .register_native(name.clone(), game_event(1), RegistrationInfo::BuiltIn)
        .unwrap();
    let second = right
        .register_native(name.clone(), game_event(1), RegistrationInfo::BuiltIn)
        .unwrap();
    assert_eq!(first.raw_id(), second.raw_id());
    assert!(matches!(
        right.by_handle(first),
        Err(RegistryError::UnknownHandle(_))
    ));
    assert_eq!(left.api_holder(&name), Ok(RegistryHolder::Reference(name)));
}

#[test]
fn listeners_filter_modify_and_compose_in_priority_order() {
    let id = RegistryId::GAME_EVENT;
    let original = typed(id, "test:original");
    let addition = typed(id, "test:addition");
    let unchanged = typed(id, "test:unchanged");
    let mut access = PaperRegistryAccess::new();
    access.open(id).unwrap();
    assert_eq!(
        access.register_native(original.clone(), game_event(3), RegistrationInfo::BuiltIn),
        Err(RegistryError::BootstrapPending)
    );

    let filter = Arc::new(|k: &TypedKey| k.key == key("test:original"));
    access
        .on_entry_add(id, None, Some(filter.clone()), |event| {
            assert_eq!(
                event.builder.data().field("range"),
                Some(&Value::Integer(7))
            );
            event.builder.set("range", Value::Integer(9))?;
            Ok(())
        })
        .unwrap();
    access
        .on_entry_add(id, Some(-1), Some(filter), |event| {
            assert_eq!(
                event.builder.data().field("range"),
                Some(&Value::Integer(3))
            );
            event.builder.set("range", Value::Integer(7))?;
            Ok(())
        })
        .unwrap();
    let copy = original.clone();
    let added = addition.clone();
    access
        .on_compose(id, None, move |event| {
            assert_eq!(event.registry_key(), id);
            event.registry().register_with(added.clone(), |factory| {
                factory.copy_from(&copy)?;
                assert!(matches!(
                    factory.empty(),
                    Err(RegistryError::BuilderAlreadyCreated)
                ));
                Ok(())
            })?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        access.on_compose(RegistryId::SOUND_EVENT, None, |_| Ok(())),
        Err(RegistryError::Unsupported(RegistryId::SOUND_EVENT))
    );
    access.finish_bootstrap();
    access
        .register_native(original.clone(), game_event(3), RegistrationInfo::BuiltIn)
        .unwrap();
    access
        .register_native(unchanged.clone(), game_event(1), RegistrationInfo::BuiltIn)
        .unwrap();
    assert_eq!(
        access.register_native(original.clone(), game_event(1), RegistrationInfo::BuiltIn),
        Err(RegistryError::DuplicateKey(original.clone()))
    );
    assert!(matches!(
        access
            .writable(id)
            .unwrap()
            .register_with(addition.clone(), |_| Ok(())),
        Err(RegistryError::BuilderNotCreated)
    ));
    access.freeze(id).unwrap();
    access.freeze(id).unwrap();
    assert_eq!(
        access.get(&original).unwrap().registration,
        RegistrationInfo::Experimental
    );
    assert_eq!(access.get(&addition).unwrap().data, game_event(9));
    assert_eq!(
        access.get(&unchanged).unwrap().registration,
        RegistrationInfo::BuiltIn
    );
    assert!(matches!(
        access.writable(id),
        Err(RegistryError::Frozen(RegistryId::GAME_EVENT))
    ));
    assert_eq!(
        access.register_native(typed(id, "late"), game_event(2), RegistrationInfo::BuiltIn),
        Err(RegistryError::Frozen(id))
    );
}

#[test]
fn failed_compose_leaves_registry_open_and_does_not_reuse_handles() {
    let id = RegistryId::GAME_EVENT;
    let mut access = PaperRegistryAccess::new();
    access.open(id).unwrap();
    let old = Arc::new(Mutex::new(None));
    let watch = old.clone();
    access
        .on_compose(id, None, move |event| {
            let handle =
                event
                    .registry()
                    .register_with(typed(id, "test:temporary"), |factory| {
                        factory.empty()?.set("range", Value::Integer(42))?;
                        Ok(())
                    })?;
            *watch.lock().unwrap() = Some(handle);
            Err(RegistryError::Listener("callback failed".into()))
        })
        .unwrap();
    access.finish_bootstrap();
    assert!(matches!(access.freeze(id), Err(RegistryError::Listener(_))));
    assert!(access.registry(id).unwrap().entries().is_empty());
    assert!(!access.registry(id).unwrap().frozen());
    let next = access
        .register_native(
            typed(id, "test:registered"),
            game_event(1),
            RegistrationInfo::BuiltIn,
        )
        .unwrap();
    let old = old.lock().unwrap().unwrap();
    assert_eq!(old.raw_id(), next.raw_id());
    assert_ne!(old, next);
    assert!(matches!(
        access.by_handle(old),
        Err(RegistryError::UnknownHandle(_))
    ));
}

#[test]
fn named_and_direct_sets_resolve_and_validate_registry_identity() {
    let mut access = access();
    let id = RegistryId::ITEM;
    access.open(id).unwrap();
    let stone = typed(id, "stone");
    let stick = typed(id, "stick");
    for name in [&stone, &stick] {
        access
            .register_native(
                name.clone(),
                EntryData::from_native(id, BTreeMap::new()),
                RegistrationInfo::BuiltIn,
            )
            .unwrap();
    }
    let group = TagKey::new(id, "test:tools").unwrap();
    access
        .define_tag(group.clone(), [stick.clone(), stone.clone(), stick.clone()])
        .unwrap();
    assert_eq!(access.tag_keys(&group).unwrap(), [stick, stone.clone()]);
    assert!(
        access
            .tag(&group)
            .unwrap()
            .contains(access.get(&stone).unwrap().handle)
    );
    let named = RegistrySet::Named(group.clone());
    let native = named.resolve(&access).unwrap();
    assert_eq!(
        RegistrySet::from_resolved(id, &native, &access, false),
        Ok(named.clone())
    );
    assert!(matches!(
        RegistrySet::from_resolved(RegistryId::BLOCK, &native, &access, false),
        Err(RegistryError::WrongRegistry { .. })
    ));
    access.freeze(id).unwrap();
    assert_eq!(
        access.define_tag(group, [stone]),
        Err(RegistryError::Frozen(id))
    );

    let id = RegistryId::SOUND_EVENT;
    access.open(id).unwrap();
    let mut builder = RegistryValueSetBuilder::new(id);
    builder
        .add(&access, |factory| {
            factory
                .empty()?
                .set("location", Value::Key(key("test:ring")))?;
            Ok(())
        })
        .unwrap();
    let set = builder.build();
    let resolved = set.resolve(&access).unwrap();
    assert!(
        matches!(resolved, ResolvedSet::Direct(ref values) if matches!(values.as_slice(), [ResolvedHolder::Inlined(_)]))
    );
    assert_eq!(
        RegistrySet::from_resolved(id, &resolved, &access, false),
        Err(RegistryError::DirectHolder)
    );
    assert_eq!(
        RegistrySet::from_resolved(id, &resolved, &access, true),
        Ok(set)
    );
}

#[test]
fn compose_can_reference_a_named_set_before_its_members_bind() {
    let id = RegistryId::ENCHANTMENT;
    let tag = TagKey::new(RegistryId::ITEM, "example:items").unwrap();
    let mut access = PaperRegistryAccess::new();
    access.open(id).unwrap();
    access.open(RegistryId::ITEM).unwrap();
    let lookup = tag.clone();
    access
        .on_compose(id, None, move |event| {
            assert_eq!(
                event.get_or_create_tag(&lookup)?,
                RegistrySet::Named(lookup.clone())
            );
            Ok(())
        })
        .unwrap();
    access.finish_bootstrap();
    access.compose(id).unwrap();
    access.define_tag(tag.clone(), []).unwrap();
    access.freeze(id).unwrap();
    assert!(access.tag(&tag).unwrap().handles.is_empty());
}

#[test]
fn builders_validate_required_fields_and_copy_prepared_entries() {
    assert_eq!(
        PaperRegistryBuilder::empty(RegistryId::BLOCK).err(),
        Some(RegistryError::Unsupported(RegistryId::BLOCK))
    );
    let mut painting = PaperRegistryBuilder::empty(RegistryId::PAINTING_VARIANT).unwrap();
    assert!(matches!(
        painting.set("width", Value::Integer(17)),
        Err(RegistryError::InvalidField(_))
    ));
    assert_eq!(painting.build(), Err(RegistryError::MissingField("width")));

    let id = RegistryId::GAME_EVENT;
    let mut access = access();
    access.open(id).unwrap();
    let pending = typed(id, "pending");
    access.prepare_copy(pending.clone(), game_event(6)).unwrap();
    assert!(matches!(
        access.get(&pending),
        Err(RegistryError::MissingKey(_))
    ));
    let copy = typed(id, "copied");
    access
        .writable(id)
        .unwrap()
        .register_with(copy.clone(), |factory| {
            factory.copy_from(&pending)?;
            Ok(())
        })
        .unwrap();
    assert_eq!(access.get(&copy).unwrap().data, game_event(6));
}

#[test]
fn typed_adapters_find_registry_specific_converters() {
    let access = access();
    let lookup = Conversions {
        registry_access: &access,
    };
    let ty = typed(RegistryId::DATA_COMPONENT_TYPE, "test:count");
    let adapters = PaperTypedDataAdapters::collect(ty.registry, |collector| {
        collector.register(
            ty.clone(),
            Converter::new(
                |value: &i32, _| Ok(value.to_string()),
                |value: &String, _| {
                    value
                        .parse()
                        .map_err(|_| RegistryError::InvalidField("value".into()))
                },
            ),
        )
    })
    .unwrap();
    let converter = adapters.get(&ty).unwrap();
    assert_eq!(converter.to_api(&42, &lookup), Ok("42".into()));
    assert_eq!(converter.to_game(&"42".into(), &lookup), Ok(42));
    assert!(adapters.get(&typed(ty.registry, "test:unknown")).is_err());
}

#[derive(Default)]
struct Host {
    registry_access: PaperRegistryAccess,
    permissions: BTreeSet<String>,
    executed: Vec<(CommandHandle, String, Vec<String>)>,
    replies: Vec<(SourceHandle, Component, Reply)>,
    jobs: Vec<(GlobalTask, SenderHandle)>,
    events: Vec<(String, Vec<String>)>,
    player_sender: bool,
}

impl SourceHost for Host {
    fn position(&self, _: SourceHandle) -> Result<[f64; 3], CommandError> {
        Ok([10.25, 64.0, -9.75])
    }
    fn rotation(&self, _: SourceHandle) -> Result<[f32; 2], CommandError> {
        Ok([5.0, 120.0])
    }
    fn world(&self, _: SourceHandle) -> Result<WorldHandle, CommandError> {
        Ok(WorldHandle(80))
    }
    fn sender(&self, _: SourceHandle) -> Result<SenderHandle, CommandError> {
        Ok(SenderHandle(40))
    }
    fn executor(&self, source: SourceHandle) -> Result<Option<EntityHandle>, CommandError> {
        Ok((source != SOURCE.0).then_some(EntityHandle(source.0)))
    }
    fn with_executor(
        &mut self,
        _: SourceHandle,
        entity: EntityHandle,
    ) -> Result<SourceHandle, CommandError> {
        Ok(SourceHandle(entity.0))
    }
    fn is_player(&self, entity: EntityHandle) -> bool {
        entity == EntityHandle(22)
    }
    fn sender_is_player(&self, _: SenderHandle) -> bool {
        self.player_sender
    }
    fn has_permission(&self, _: SenderHandle, permission: &str) -> bool {
        self.permissions.contains(permission)
    }
    fn send(
        &mut self,
        source: SourceHandle,
        component: Component,
        reply: Reply,
    ) -> Result<(), CommandError> {
        self.replies.push((source, component, reply));
        Ok(())
    }
}

impl CommandHost for Host {
    fn registries(&self) -> Option<&PaperRegistryAccess> {
        Some(&self.registry_access)
    }
    fn parse_native(
        &self,
        kind: NativeKind,
        reader: &mut StringReader<'_>,
        _: PaperCommandSourceStack,
    ) -> Result<u64, CommandError> {
        match (kind, reader.token()) {
            (
                NativeKind::Entity {
                    multiple: false,
                    players_only: true,
                },
                "@s",
            ) => Ok(321),
            _ => Err(reader.error("invalid native value")),
        }
    }
    fn resolve_native(
        &mut self,
        argument: &NativeArgument,
        source: PaperCommandSourceStack,
        _: NativeResolution,
    ) -> Result<NativeValue, CommandError> {
        assert_eq!(argument.handle, 321);
        Ok(NativeValue::Entities(vec![source.player(self)?]))
    }
    fn execute_legacy(
        &mut self,
        handle: CommandHandle,
        _: PaperCommandSourceStack,
        label: &str,
        args: &[&str],
    ) -> Result<bool, CommandError> {
        self.executed.push((
            handle,
            label.into(),
            args.iter().map(|arg| (*arg).into()).collect(),
        ));
        Ok(false)
    }
    fn suggest_legacy(
        &mut self,
        _: CommandHandle,
        _: PaperCommandSourceStack,
        _: &str,
        args: &[&str],
        location: Option<super::source::Location>,
    ) -> Result<Vec<String>, CommandError> {
        self.events.push((
            if location.is_some() {
                "bukkit".into()
            } else {
                "basic".into()
            },
            args.iter().map(|arg| (*arg).into()).collect(),
        ));
        Ok(vec!["suggested".into()])
    }
    fn bukkit_tab_complete(
        &mut self,
        _: SenderHandle,
        input: &str,
        _: super::source::Location,
        mut completions: Vec<String>,
    ) -> Option<Vec<String>> {
        self.events.push((input.into(), completions.clone()));
        completions.push("event".into());
        Some(completions)
    }
    fn resolve_signed_message(
        &mut self,
        _: PaperCommandSourceStack,
        name: &str,
        content: &str,
    ) -> Result<SignedMessage, CommandError> {
        assert_eq!(name, "message");
        Ok(SignedMessage {
            content: content.into(),
            signature: Some(vec![1]),
            unsigned_content: None,
        })
    }
    fn paper(&mut self) -> Option<&mut dyn PaperCommandHost> {
        Some(self)
    }
}

impl PaperCommandHost for Host {
    fn queue_global(&mut self, task: GlobalTask, sender: SenderHandle) -> Result<(), CommandError> {
        self.jobs.push((task, sender));
        Ok(())
    }

    fn version(&mut self, _: SenderHandle) -> Result<Component, CommandError> {
        Ok(Component::copy("Canvas version", "Canvas 26.3"))
    }
}

#[test]
fn source_delegates_position_rotation_sender_and_executor_independently() {
    let mut host = Host::default();
    assert_eq!(SOURCE.sender(&host), Ok(SenderHandle(40)));
    assert_eq!(SOURCE.executor(&host), Ok(None));
    assert_eq!(SOURCE.player(&host), Err(CommandError::RequiresPlayer));
    let location = SOURCE.location(&host).unwrap();
    assert_eq!(location.position, [10.25, 64.0, -9.75]);
    assert_eq!(location.world, WorldHandle(80));
    assert_eq!((location.yaw, location.pitch), (120.0, 5.0));
    let source = SOURCE.with_executor(&mut host, EntityHandle(22)).unwrap();
    assert_eq!(source.sender(&host), Ok(SenderHandle(40)));
    assert_eq!(source.player(&host), Ok(EntityHandle(22)));
    assert_eq!(SOURCE.executor(&host), Ok(None));
    source.send_reply(&mut host, "reply").unwrap();
    source.send_success(&mut host, "success", true).unwrap();
    source.send_failure(&mut host, "failure").unwrap();
    assert_eq!(
        host.replies.iter().map(|reply| reply.2).collect::<Vec<_>>(),
        [
            Reply::System,
            Reply::Success {
                inform_admins: true
            },
            Reply::Failure
        ]
    );
}

#[test]
fn aliases_override_vanilla_and_preserve_bukkit_alias_collisions() {
    let mut commands = commands();
    commands
        .register_vanilla(CommandNode::literal("native").executes(|_, _| Ok(90)))
        .unwrap();
    commands
        .register_vanilla(CommandNode::literal("demo:hello").executes(|_, _| Ok(91)))
        .unwrap();
    assert!(matches!(
        commands.api_node("native"),
        Ok(Some(ApiNode::Shadow(_)))
    ));
    commands.put_bukkit("taken", CommandHandle(8)).unwrap();
    commands.put_bukkit("hello", CommandHandle(9)).unwrap();
    let labels = commands
        .register(
            CommandNode::literal("hello").executes(|_, _| Ok(7)),
            Some("hello".into()),
            &["native", "taken"],
        )
        .unwrap();
    assert_eq!(
        labels,
        BTreeSet::from(
            ["hello", "demo:hello", "native", "demo:native", "demo:taken"].map(String::from)
        )
    );
    let mut host = Host::default();
    for label in &labels {
        assert_eq!(commands.dispatch(label, SOURCE, &mut host), Ok(7));
    }
    assert_eq!(commands.dispatch("taken", SOURCE, &mut host), Ok(1));
    assert_eq!(host.executed[0].0, CommandHandle(8));
    let view = commands.view("hello").unwrap();
    assert_eq!(
        view.meta.unwrap().aliases,
        ["native", "demo:native", "demo:taken"]
    );
    assert!(
        commands
            .view("native")
            .unwrap()
            .meta
            .unwrap()
            .aliases
            .is_empty()
    );
    commands.invalidate();
    assert!(commands.api_node("hello").is_err());
    assert!(
        commands
            .register(CommandNode::literal("rejected"), None, &[])
            .is_err()
    );
    assert_eq!(commands.dispatch("/demo:hello", SOURCE, &mut host), Ok(7));
}

#[test]
fn literal_argument_fork_and_client_projection_share_one_tree() {
    let mut commands = commands();
    let select = CommandNode::literal("select")
        .then(CommandNode::literal("all").executes(|_, _| Ok(25)))
        .then(
            CommandNode::argument("count", ArgumentType::Integer { min: 0, max: 9 }).executes(
                |_, ctx| match ctx.argument("count") {
                    Some(ArgumentValue::Integer(value)) => Ok(*value),
                    _ => Ok(-1),
                },
            ),
        );
    commands.register(select, None, &["sel"]).unwrap();
    commands
        .register(
            CommandNode::literal("fork").forward(vec!["select".into()], true, |_, ctx| {
                Ok(vec![ctx.source, PaperCommandSourceStack(SourceHandle(22))])
            }),
            None,
            &[],
        )
        .unwrap();
    let mut host = Host::default();
    assert_eq!(commands.dispatch("select all", SOURCE, &mut host), Ok(25));
    assert_eq!(commands.dispatch("sel 4", SOURCE, &mut host), Ok(4));
    assert_eq!(commands.dispatch("fork 9", SOURCE, &mut host), Ok(2));
    assert!(matches!(
        commands.dispatch("sel 10", SOURCE, &mut host),
        Err(CommandError::Syntax { .. })
    ));
    assert_eq!(
        commands.suggest("select a", 8, SOURCE, &mut host).unwrap()[0].text,
        "all"
    );
    let tree = commands.client_tree(SOURCE, &host);
    let select = tree.iter().find(|node| node.name == "select").unwrap();
    assert_eq!(
        select.children[1].argument_type.unwrap().client_type(),
        "brigadier:integer"
    );
}

#[test]
fn basic_and_bukkit_wrappers_preserve_argument_splitting_and_completion_offsets() {
    let mut commands = commands();
    commands
        .register_basic("basic", CommandHandle(1), None, &["b"])
        .unwrap();
    commands.put_bukkit("legacy", CommandHandle(2)).unwrap();
    let mut host = Host {
        player_sender: true,
        ..Host::default()
    };
    assert_eq!(commands.dispatch("b one  two", SOURCE, &mut host), Ok(1));
    assert_eq!(
        host.executed[0],
        (
            CommandHandle(1),
            "b".into(),
            vec!["one".into(), "two".into()]
        )
    );
    let basic = commands
        .suggest("basic one  ", 11, SOURCE, &mut host)
        .unwrap();
    assert_eq!(basic[0].range, 11..11);
    assert_eq!(
        host.events[0],
        ("basic".into(), vec!["one".into(), "".into()])
    );
    let legacy = commands
        .suggest("legacy one  ", 12, SOURCE, &mut host)
        .unwrap();
    assert_eq!(legacy.len(), 2);
    assert_eq!(legacy[0].range, 12..12);
    assert_eq!(
        host.events[1],
        ("bukkit".into(), vec!["one".into(), "".into(), "".into()])
    );
    assert_eq!(host.events[2].0, "legacy one  ");
    let mut next = super::tests::commands();
    next.move_bukkit_commands_from(&commands).unwrap();
    assert!(next.view("legacy").is_some());
    assert!(next.view("basic").is_none());
}

#[test]
fn argument_adapters_validate_bounds_syntax_and_utf8() {
    let host = Host::default();
    let parse = |kind: ArgumentType, raw| kind.parse(&mut StringReader::new(raw), SOURCE, &host);
    assert_eq!(
        parse(ArgumentType::String, r#""a \"b\"""#),
        Ok(ArgumentValue::Text("a \"b\"".into()))
    );
    assert_eq!(
        parse(ArgumentType::HexColor, "aBc"),
        Ok(ArgumentValue::Color(0xaabbcc))
    );
    assert_eq!(
        parse(ArgumentType::DoubleRange, "-2.5..3"),
        Ok(ArgumentValue::DoubleRange {
            min: Some(-2.5),
            max: Some(3.0)
        })
    );
    assert_eq!(
        parse(ArgumentType::Time { min_ticks: 1 }, "1.5s"),
        Ok(ArgumentValue::Integer(30))
    );
    assert_eq!(
        parse(ArgumentType::HeightMap, "WORLD_SURFACE"),
        Ok(ArgumentValue::Text("world_surface".into()))
    );
    assert_eq!(
        parse(ArgumentType::Key, "example:path/to"),
        Ok(ArgumentValue::Key(key("example:path/to")))
    );
    let origin = SOURCE.location(&host).unwrap();
    let ArgumentValue::FinePosition(position) = parse(
        ArgumentType::FinePosition {
            center_integers: true,
        },
        "10 ~ 3",
    )
    .unwrap() else {
        panic!("position")
    };
    assert_eq!(position.resolve(origin), [10.5, 64.0, 3.5]);
    let ArgumentValue::Rotation(rotation) = parse(ArgumentType::Rotation, "~-20 ~5").unwrap()
    else {
        panic!("rotation")
    };
    assert_eq!(rotation.rotation(origin), [100.0, 10.0]);
    for (kind, malformed) in [
        (ArgumentType::String, "\"unterminated"),
        (ArgumentType::String, "\"invalid \\q\""),
        (
            ArgumentType::FinePosition {
                center_integers: true,
            },
            "^1 ~2 ^3",
        ),
        (ArgumentType::Axes, "xxy"),
        (ArgumentType::HexColor, "zzzzzz"),
        (ArgumentType::IntegerRange, "8..1"),
        (ArgumentType::Key, "bad:☃"),
        (ArgumentType::Bool, "maybe"),
        (ArgumentType::Uuid, "a"),
    ] {
        let mut reader = StringReader::new(malformed);
        assert!(
            kind.parse(&mut reader, SOURCE, &host).is_err(),
            "{malformed}"
        );
        assert_eq!(reader.cursor(), 0);
    }
    assert!(
        commands()
            .suggest("☃", 1, SOURCE, &mut Host::default())
            .is_err()
    );
}

#[test]
fn argument_resolvers_use_the_source_at_execution() {
    let mut host = Host::default();
    let source = SOURCE.with_executor(&mut host, EntityHandle(22)).unwrap();
    let mut reader = StringReader::new("@s");
    let value = ArgumentType::Player
        .parse(&mut reader, SOURCE, &host)
        .unwrap();
    let ArgumentValue::Native(argument) = value else {
        panic!("selector")
    };
    assert_eq!(
        argument.resolve(&mut host, source, NativeResolution::Value),
        Ok(NativeValue::Entities(vec![EntityHandle(22)]))
    );
    let mut commands = commands();
    commands
        .register(
            CommandNode::literal("say").then(
                CommandNode::argument("message", ArgumentType::SignedMessage).executes(
                    |host, context| {
                        let message = context.resolve_signed_message("message", host)?;
                        assert_eq!(message.content, "hello @s");
                        assert_eq!(message.signature, Some(vec![1]));
                        Ok(1)
                    },
                ),
            ),
            None,
            &[],
        )
        .unwrap();
    assert_eq!(commands.dispatch("say hello @s", source, &mut host), Ok(1));
}

#[test]
fn canvas_builtins_register_expected_fallbacks_and_queue_global_jobs() {
    let mut commands = commands();
    install_canvas_commands(&mut commands).unwrap();
    let labels: BTreeSet<_> = commands.labels().collect();
    assert!(labels.is_superset(&BTreeSet::from([
        "paper",
        "paper:paper",
        "tps",
        "paper:tps",
        "version",
        "bukkit:version",
        "ver",
        "about",
        "pl",
        "bukkit:pl"
    ])));
    assert!(!labels.contains("mspt"));
    let mut host = Host::default();
    host.permissions.insert("bukkit.command.paper".into());
    host.permissions.insert("bukkit.command.version".into());
    assert_eq!(
        commands.dispatch("paper:paper reload", SOURCE, &mut host),
        Ok(1)
    );
    assert_eq!(commands.dispatch("paper heap", SOURCE, &mut host), Ok(1));
    assert_eq!(
        host.jobs,
        [
            (GlobalTask::ReloadConfig, SenderHandle(40)),
            (GlobalTask::HeapDump, SenderHandle(40))
        ]
    );
    assert_eq!(commands.dispatch("paper ver", SOURCE, &mut host), Ok(1));
    assert_eq!(
        host.replies.last().unwrap().1,
        Component::copy("Canvas version", "Canvas 26.3")
    );
    assert_eq!(
        commands
            .suggest("paper dumplisteners tof", 23, SOURCE, &mut host)
            .unwrap()[0]
            .text,
        "tofile"
    );
}

#[test]
fn dump_item_applies_removals_and_omits_transient_components() {
    let snapshot = ItemSnapshot {
        item: key("stick"),
        patch: vec![
            ItemComponent {
                key: key("test:removed"),
                snbt: None,
                transient: false,
            },
            ItemComponent {
                key: key("test:temporary"),
                snbt: Some("1".into()),
                transient: true,
            },
        ],
        prototype: vec![
            ItemComponent {
                key: key("test:removed"),
                snbt: Some("1".into()),
                transient: false,
            },
            ItemComponent {
                key: key("damage"),
                snbt: Some("0".into()),
                transient: false,
            },
        ],
    };
    assert_eq!(snapshot.definition(false), "minecraft:stick[!removed]");
    assert_eq!(
        snapshot.definition(true),
        "minecraft:stick[!removed,damage=0]"
    );
}

#[test]
fn resource_key_arguments_allow_unknown_values_and_resource_arguments_require_entries() {
    let mut host = Host::default();
    host.registry_access.finish_bootstrap();
    host.registry_access.open(RegistryId::ITEM).unwrap();
    let stone = typed(RegistryId::ITEM, "stone");
    let handle = host
        .registry_access
        .register_native(
            stone,
            EntryData::from_native(RegistryId::ITEM, BTreeMap::new()),
            RegistrationInfo::BuiltIn,
        )
        .unwrap();
    let id = RegistryId::ITEM;
    let mut reader = StringReader::new(":stone");
    assert_eq!(
        ArgumentType::Resource(id).parse(&mut reader, SOURCE, &host),
        Ok(ArgumentValue::Resource(handle))
    );
    let mut reader = StringReader::new("test:missing");
    assert!(matches!(
        ArgumentType::Resource(id).parse(&mut reader, SOURCE, &host),
        Err(CommandError::Registry(RegistryError::MissingKey(_)))
    ));
    assert_eq!(reader.cursor(), 0);
    assert_eq!(
        ArgumentType::ResourceKey(id).parse(&mut reader, SOURCE, &host),
        Ok(ArgumentValue::TypedKey(typed(id, "test:missing")))
    );
    assert_eq!(
        ArgumentType::Resource(id).suggestions("st", SOURCE, &host),
        ["minecraft:stone"]
    );
}

#[test]
fn registry_cannot_freeze_with_an_unbound_requested_tag() {
    let id = RegistryId::GAME_EVENT;
    let tag = TagKey::new(id, "test:unbound").unwrap();
    let mut access = PaperRegistryAccess::new();
    access.open(id).unwrap();
    let requested = tag.clone();
    access
        .on_compose(id, None, move |event| {
            event.get_or_create_tag(&requested)?;
            Ok(())
        })
        .unwrap();
    access.finish_bootstrap();
    assert_eq!(
        access.freeze(id),
        Err(RegistryError::MissingTag(tag.clone()))
    );
    assert!(!access.registry(id).unwrap().frozen());
    access.define_tag(tag, []).unwrap();
    access.freeze(id).unwrap();
}

#[test]
fn detach_and_restore_keep_the_original_command_and_metadata() {
    let mut commands = commands();
    commands
        .register(
            CommandNode::literal("kept").executes(|_, _| Ok(11)),
            None,
            &["k"],
        )
        .unwrap();
    let view = commands.view("kept").unwrap();
    let detached = commands.detach("kept").unwrap();
    assert_eq!(detached.label(), "kept");
    assert!(commands.view("kept").is_none());
    assert!(commands.restore(detached).unwrap().is_none());
    assert_eq!(commands.view("kept"), Some(view));
    assert_eq!(
        commands.dispatch("kept", SOURCE, &mut Host::default()),
        Ok(11)
    );
}
