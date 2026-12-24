// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::{play::LocalServer, registry::RegistrySnapshot};
use std::sync::mpsc;

fn registry() -> io::Result<RegistrySnapshot> {
    RegistrySnapshot::load(crate::assets_path::resolve(
        crate::registry::VANILLA_SNAPSHOT,
    ))
}

fn backend(server: &LocalServer) -> io::Result<Backend> {
    Ok(backend_for(LiveServer {
        unload: Some(server.world_unload_access()),
        players: server.player_entities(),
        snapshots: Arc::new(Vec::new),
        worlds: vec![LiveWorld {
            name: "world".into(),
            access: server.world_access(),
            rules: server.game_rule_access(),
            border: Box::new(|_| None),
        }],
        operators: None,
        registry: registry()?,
        manager: OnceLock::new(),
    }))
}

fn backend_for(live: LiveServer) -> Backend {
    let store = Arc::new(OnceLock::new());
    assert!(store.set(Weak::new()).is_ok());
    Backend {
        name: "owner-test".into(),
        live: Arc::new(live),
        hud: Arc::default(),
        menus: Arc::default(),
        metadata: Arc::default(),
        pool: Arc::default(),
        store,
        registrations: Arc::default(),
        enabled: Arc::new(AtomicBool::new(true)),
        next_task: 0,
        tasks: BTreeMap::new(),
        visible_player: None,
        terrain_event: false,
        shutdown_region: None,
    }
}

fn component_fixture(root: &Path, name: &str) {
    use wit_component::{
        ComponentEncoder, IndexType, StringEncoding, dummy_module, embed_component_metadata,
    };
    use wit_parser::{ManglingAndAbi, Resolve};

    let plugins = root.join("plugins");
    fs::create_dir(&plugins).unwrap();
    fs::write(
        plugins.join("plugin.toml"),
        format!("name = '{name}'\nversion = '1'\napi_version = '0.1.0'\nfolia_supported = true\n"),
    )
    .unwrap();
    let mut wit = Resolve::default();
    let (package, _) = wit.push_path("wit/rustolia-plugin").unwrap();
    let world = wit.select_world(&[package], Some("runtime")).unwrap();
    let mut module = dummy_module(&wit, world, ManglingAndAbi::Standard32, IndexType::I32);
    embed_component_metadata(&mut module, &wit, world, StringEncoding::UTF8, false).unwrap();
    let component = ComponentEncoder::default()
        .module(&module)
        .unwrap()
        .encode()
        .unwrap();
    fs::write(plugins.join("test.wasm"), component).unwrap();
}

#[test]
fn labels_respect_registered_permission_defaults_without_deadlocking() {
    use abi::permissions::PermissionDefault;
    let root = tempfile::tempdir().unwrap();
    component_fixture(root.path(), "LabelTest");
    let operator = [1; 16];
    fs::write(
        root.path().join("ops.json"),
        r#"[{"uuid":"01010101-0101-0101-0101-010101010101","name":"Operator","level":4,"bypassesPlayerLimit":false}]"#,
    )
    .unwrap();
    let mut backend = backend_for(LiveServer {
        unload: None,
        players: PlayerEntities::empty(),
        snapshots: Arc::new(Vec::new),
        worlds: Vec::new(),
        operators: Some(Arc::new(
            crate::play::Operators::load(root.path(), 4).unwrap(),
        )),
        registry: crate::registry::terrain_registry(&[]),
        manager: OnceLock::new(),
    });
    backend.name = "LabelTest".into();
    let permission = "labeltest.use";
    // Exercise the host registrations directly, since labels never runs guest code.
    abi::permissions::Host::register(&mut backend, permission.into(), PermissionDefault::NonOp)
        .unwrap();
    abi::command::Host::register(
        &mut backend,
        vec![Node {
            parent: None,
            name: "labeltest".into(),
            kind: NodeKind::Literal,
            permission: Some(permission.into()),
            executable: true,
        }],
        0,
    )
    .unwrap();
    let enabled = backend.enabled.clone();
    let host = Host::new().unwrap();
    let candidates = host.discover(root.path()).unwrap();
    let live = backend.live.clone();
    let pool = backend.pool.clone();
    let hud = backend.hud.clone();
    let menus = backend.menus.clone();
    let registrations = backend.registrations.clone();
    let instance = host
        .instantiate(root.path(), &candidates[0], backend)
        .unwrap();
    let manager = WasmPluginManager {
        plugins: vec![Plugin {
            name: "LabelTest".into(),
            store: Arc::new(StoreLock::new(instance)),
            registrations,
            enabled: enabled.clone(),
        }],
        live,
        pool,
        hud,
        menus,
    };

    // A detached worker lets the test fail even if a regression blocks in labels.
    let (send, recv) = mpsc::channel();
    let worker = thread::spawn(move || {
        let op_labels = manager.labels(&CommandSender::Player(uuid(operator)));
        let non_op_labels = manager.labels(&CommandSender::Player(uuid([2; 16])));
        enabled.store(false, Ordering::Release);
        send.send((
            op_labels,
            non_op_labels,
            manager.registered_default(permission),
        ))
        .unwrap();
    });
    let (op_labels, non_op_labels, disabled_default) = recv
        .recv_timeout(Duration::from_secs(5))
        .expect("permission-gated command labels did not return");
    worker.join().unwrap();
    assert!(op_labels.is_empty());
    assert_eq!(non_op_labels, ["labeltest"]);
    assert_eq!(disabled_default, None);
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn live_block_and_entity_imports_respect_the_region_owner() -> io::Result<()> {
    use abi::{entity::Host as _, world::Host as _};

    let root = tempfile::tempdir()?;
    let server = LocalServer::start(root.path(), 0, Arc::new(registry()?))?;
    let mut backend = backend(&server)?;
    let access = server.world_access();
    let id = LiveServer::world_id(&access);
    let chunk = access.world_spawn().expect("world spawn").pos;
    let [x, z] = [chunk[0].floor() as i32, chunk[2].floor() as i32];
    let pos = [x, 70, z];
    let chunk = ChunkPos::new(x >> 4, z >> 4);
    let stone =
        move || live_imports::block_state(pos, &crate::chunk::BlockState::new("minecraft:stone"));
    assert!(matches!(
        backend.get_block(id, stone().pos),
        Err(Error::WrongRegion)
    ));
    assert!(matches!(
        backend.set_block(id, stone(), false),
        Err(Error::WrongRegion)
    ));
    let at = [f64::from(x) + 0.25, 72., f64::from(z) + 0.25];
    let pig = || NamespacedKey {
        namespace: "minecraft".into(),
        key: "pig".into(),
    };
    assert!(matches!(
        backend.spawn_entity(id, live_imports::vector(at), pig()),
        Err(Error::WrongRegion)
    ));

    let (send, recv) = mpsc::channel();
    access.load_chunk_async(chunk, true, true, move |loaded| {
        let mut run = || -> Result<Uuid, Error> {
            assert!(loaded);
            backend.set_block(id, stone(), false)?;
            let block = backend.get_block(id, stone().pos)?;
            assert_eq!(block.material.key, "stone");

            let entity = backend.spawn_entity(id, live_imports::vector(at), pig())?;
            backend.set_custom_name(entity, Some(plain("Owner test".into())))?;
            assert_eq!(
                backend.inspect(entity)?.custom_name.map(text).as_deref(),
                Some("Owner test")
            );
            let pdc = backend.inspect(entity)?.pdc;
            let key = || NamespacedKey {
                namespace: "test".into(),
                key: "owner".into(),
            };
            abi::pdc::Host::set(&mut backend, pdc, key(), abi::pdc::Value::Int(12))?;
            assert!(matches!(
                abi::pdc::Host::get(&mut backend, pdc, key())?,
                Some(abi::pdc::Value::Int(12))
            ));

            let item = abi::item::ItemStack {
                material: NamespacedKey {
                    namespace: "minecraft".into(),
                    key: "stone".into(),
                },
                count: 3,
                display_name: Some(plain("Dropped stone".into())),
                lore: vec![plain("Live stack".into())],
                custom_model_data: Some(123),
                enchantments: Vec::new(),
                pdc: vec![(key(), abi::pdc::Value::Int(12))],
                damage: None,
                unbreakable: false,
                dye_color: None,
                potion_type: None,
                potion_color: None,
                potion_effects: vec![],
                hide_flags: vec![],
            };
            let dropped = backend.drop_item(id, live_imports::vector(at), item)?;
            let item_id = backend.inspect(dropped)?.id;
            let item = backend
                .live
                .world(id)?
                .access
                .plugin_entities(item_id)
                .into_iter()
                .find_map(|view| view.item)
                .ok_or(Error::Retired)?;
            assert_eq!(item.count, 3);
            assert_eq!(item.custom_name().as_deref(), Some("Dropped stone"));
            assert!(
                item.components()
                    .get("minecraft:custom_model_data")
                    .is_some()
            );
            assert!(item.components().get("minecraft:custom_data").is_some());

            let target = Location {
                world: id,
                position: live_imports::vector([at[0], at[1] + 1., at[2]]),
                yaw: 90.,
                pitch: 0.,
            };
            backend.teleport_async(entity, target, 7)?;
            assert_eq!(backend.inspect(entity)?.position.position.y, at[1] + 1.);
            assert_eq!(backend.inspect(entity)?.position.yaw, 90.);
            Ok(entity)
        };
        let result = run();
        let _ = send.send((backend, result));
    })?;
    let (mut backend, result) = recv
        .recv_timeout(Duration::from_secs(12))
        .map_err(io::Error::other)?;
    let entity = result.map_err(|error| io::Error::other(format!("{error:?}")))?;
    assert!(matches!(backend.remove(entity), Err(Error::WrongRegion)));
    let (send, recv) = mpsc::channel();
    access.load_chunk_async(chunk, false, true, move |loaded| {
        assert!(loaded);
        let result = backend.remove(entity);
        let gone = matches!(backend.inspect(entity), Err(Error::Retired));
        backend.shutdown();
        backend.pool.close();
        let _ = send.send((result, gone));
    })?;
    let (removed, gone) = recv
        .recv_timeout(Duration::from_secs(12))
        .map_err(io::Error::other)?;
    assert!(removed.is_ok(), "{removed:?}");
    assert!(gone);
    server.shutdown()
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn physics_edit_requires_the_owner_of_a_resident_chunk() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(registry()?);
    let state = registry
        .default_block_state("minecraft:gold_block")
        .unwrap();
    let pos @ [x, y, z] = [40, 250, 40];
    let chunk = ChunkPos::new(x >> 4, z >> 4);
    let (notify, events) = mpsc::channel();
    let settings = PlaySettings {
        chunk_lifecycle_events: Some(Arc::new(move |event| {
            if event.chunk == chunk && event.loaded {
                let _ = notify.send(event.world);
            }
        })),
        ..PlaySettings::default()
    };
    let server = LocalServer::with_settings(root.path(), 0, registry, settings)?;
    let access = server.world_access();
    assert_eq!(
        access.plugin_set_block_with_physics(pos, state, true),
        Err(PluginBlockError::WrongOwner)
    );

    let owner = access.clone();
    let (send, recv) = mpsc::channel();
    access.load_chunk_async(chunk, true, true, move |loaded| {
        let result = loaded.then(|| owner.plugin_set_block_with_physics(pos, state, true));
        let block = owner
            .owned_chunk(chunk)
            .and_then(|data| data.block(x, y, z).cloned());
        let _ = send.send((result, block));
    })?;
    let (result, block) = recv
        .recv_timeout(Duration::from_secs(12))
        .map_err(io::Error::other)?;
    assert_eq!(events.try_recv().unwrap(), access.dimension());
    assert_eq!(result, Some(Ok(true)));
    assert_eq!(
        block,
        Some(crate::chunk::BlockState::new("minecraft:gold_block"))
    );
    server.shutdown()
}

#[test]
fn play_settings_callbacks_preserve_event_decisions_and_chunk_transitions() {
    use crate::play::{BlockFromToEvent, ChunkLifecycleEvent, MobDamageEvent, ServerListPingEvent};

    let world = BuiltinDimension::Overworld;
    let (send, recv) = mpsc::channel();
    let settings = PlaySettings {
        block_from_to_events: Some(Arc::new(|event| {
            assert_eq!(
                event.block,
                crate::chunk::BlockState::new("minecraft:water")
            );
            event.to[1] < event.from[1]
        })),
        mob_damage_events: Some(Arc::new(|event| {
            assert_eq!(event.entity, [1; 16]);
            (event.attacker != Some(event.entity)).then_some(event.amount / 2.0)
        })),
        server_list_ping_events: Some(Arc::new(|event| {
            (event.online_players < event.max_players)
                .then(|| (format!("{} - Open", event.motd), event.max_players + 5))
        })),
        chunk_lifecycle_events: Some(Arc::new(move |event| {
            send.send((event.world, event.chunk, event.loaded)).unwrap();
        })),
        ..PlaySettings::default()
    };

    let flow = settings.block_from_to_events.unwrap();
    let water = BlockFromToEvent {
        world,
        from: [1, 64, 1],
        to: [2, 64, 1],
        block: crate::chunk::BlockState::new("minecraft:water"),
    };
    assert!(!flow(water.clone()));
    assert!(flow(BlockFromToEvent {
        to: [1, 63, 1],
        ..water
    }));

    let damage = settings.mob_damage_events.unwrap();
    let hit = MobDamageEvent {
        world,
        entity: [1; 16],
        amount: 7.0,
        cause: "projectile".into(),
        attacker: Some([2; 16]),
        projectile: Some([3; 16]),
        projectile_kind: Some("minecraft:arrow".into()),
    };
    assert_eq!(damage(hit.clone()), Some(3.5));
    assert_eq!(
        damage(MobDamageEvent {
            attacker: Some(hit.entity),
            ..hit
        }),
        None
    );

    let ping = settings.server_list_ping_events.unwrap();
    let status = ServerListPingEvent {
        motd: "Test world".into(),
        max_players: 20,
        online_players: 4,
    };
    assert_eq!(ping(status.clone()), Some(("Test world - Open".into(), 25)));
    assert_eq!(
        ping(ServerListPingEvent {
            online_players: 20,
            ..status
        }),
        None
    );

    let lifecycle = settings.chunk_lifecycle_events.unwrap();
    let chunk = ChunkPos::new(-2, 3);
    for loaded in [true, false] {
        lifecycle(ChunkLifecycleEvent {
            world,
            chunk,
            loaded,
            flag: true,
        });
        assert_eq!(recv.try_recv().unwrap(), (world, chunk, loaded));
    }
}

#[test]
fn cancellation_and_shutdown_retire_reserved_and_queued_work() {
    let pool = AsyncPool::default();
    let (send, recv) = mpsc::channel();
    let cancelled = pool.reserve_completion().unwrap();
    pool.cancel_completion(cancelled);
    let unexpected = send.clone();
    pool.complete(
        cancelled,
        Box::new(move || unexpected.send("cancelled").unwrap()),
    );
    let finished = pool.reserve_completion().unwrap();
    let done = send.clone();
    pool.complete(finished, Box::new(move || done.send("finished").unwrap()));
    assert_eq!(
        recv.recv_timeout(Duration::from_secs(2)).unwrap(),
        "finished"
    );
    let duplicate = send.clone();
    pool.complete(
        finished,
        Box::new(move || duplicate.send("duplicate").unwrap()),
    );

    let queued = pool
        .submit(
            Duration::from_secs(3600),
            Box::new(move || send.send("shutdown").unwrap()),
        )
        .unwrap();
    let abandoned = pool.reserve_completion().unwrap();
    let state = pool.queue.0.lock().unwrap();
    assert!(state.jobs.contains_key(&queued));
    assert!(state.reserved.contains(&abandoned));
    drop(state);
    pool.close();
    let state = pool.queue.0.lock().unwrap();
    assert!(state.jobs.is_empty() && state.reserved.is_empty());
    assert!(recv.try_recv().is_err());
}

#[test]
fn mini_message_scopes_colors_and_decorations() {
    use abi::text::Decorations as D;

    let spans = text::from_mini_message(concat!(
        "<red>red<b><em><u><st><obf>all<!italic>no italic</i>",
        "<italic:false>still off</italic>all again</obfuscated></st></u></em></bold>red again</red>",
        "<#ABCDEF>hex</#abcdef><c:#123456>color</color>",
        "<grey>gray</grey><dark_grey>dark gray</dark_gray>",
        "<color:dark_red><blue>blue</color>outside<green><bold>green and bold<reset>plain \\<red>"
    ))
    .unwrap();
    let all = D::BOLD | D::ITALIC | D::UNDERLINED | D::STRIKETHROUGH | D::OBFUSCATED;
    let without_italic = D::BOLD | D::UNDERLINED | D::STRIKETHROUGH | D::OBFUSCATED;
    let expected = [
        ("red", Some("red"), D::empty()),
        ("all", Some("red"), all),
        ("no italic", Some("red"), without_italic),
        ("still off", Some("red"), without_italic),
        ("all again", Some("red"), all),
        ("red again", Some("red"), D::empty()),
        ("hex", Some("#abcdef"), D::empty()),
        ("color", Some("#123456"), D::empty()),
        ("gray", Some("gray"), D::empty()),
        ("dark gray", Some("dark_gray"), D::empty()),
        ("blue", Some("blue"), D::empty()),
        ("outside", None, D::empty()),
        ("green and bold", Some("green"), D::BOLD),
        ("plain <red>", None, D::empty()),
    ];
    assert_eq!(spans.len(), expected.len());
    for (span, (literal, color, style)) in spans.iter().zip(expected) {
        assert!(matches!(&span.value, abi::text::Content::Plain(value) if value == literal));
        assert_eq!(span.color.as_deref(), color);
        assert_eq!(span.style, style);
    }
}

#[test]
fn mini_message_scopes_events_and_round_trips_escaping() {
    use abi::text::{ClickEvent, HoverEvent};

    let spans = text::from_mini_message(concat!(
        r#"<click:run_command:'/say \'hi\' > there'>run"#,
        r#"<hover:show_text:"note: > \"quoted\"">hover</hover>run again</click>"#,
        r#"<click:suggest_command:"/say hi">suggest</click>"#,
        r#"<click:open_url:https://example.org/path>url</click>"#,
        r#"<click:copy_to_clipboard:'a\\b'><hover:show_text:hint>copy<reset>clear"#,
        r#"<lang:'chat.type.text':'author':'a:b'>\<end>"#
    ))
    .unwrap();
    assert!(
        matches!(&spans[0].click, Some(ClickEvent::RunCommand(value)) if value == "/say 'hi' > there")
    );
    assert!(
        matches!(&spans[1].hover, Some(HoverEvent::ShowText(value)) if value == "note: > \"quoted\"")
    );
    assert!(matches!(&spans[2].click, Some(ClickEvent::RunCommand(_))));
    assert!(spans[2].hover.is_none());
    assert!(
        matches!(&spans[3].click, Some(ClickEvent::SuggestCommand(value)) if value == "/say hi")
    );
    assert!(
        matches!(&spans[4].click, Some(ClickEvent::OpenUrl(value)) if value == "https://example.org/path")
    );
    assert!(matches!(&spans[5].click, Some(ClickEvent::Copy(value)) if value == r"a\b"));
    assert!(spans[6].click.is_none() && spans[6].hover.is_none());
    assert_eq!(
        text::to_plain(&spans),
        "runhoverrun againsuggesturlcopyclearauthor a:b<end>"
    );

    let parsed = text::from_mini_message(&text::to_mini_message(&spans)).unwrap();
    assert_eq!(text::to_json(&parsed), text::to_json(&spans));
}

#[test]
fn component_json_round_trip_preserves_spans_and_inheritance() {
    let input = r##"[
        {"text":"base","color":"#22AbEf","bold":true,"clickEvent":{"action":"open_url","value":"https://example.org"},
         "extra":[{"text":"child","bold":false,"italic":true,"hoverEvent":{"action":"show_text","contents":{"text":"tip"}}}]},
        {"translate":"chat.type.text","with":["author",{"text":"message"}],"underlined":true,
         "strikethrough":true,"obfuscated":true},
        {"text":"entity","hover_event":{"action":"show_entity","id":"minecraft:pig","uuid":"48e9e539-f00c-45d6-9804-c23298f6cc79"}},
        {"text":"item","hover_event":{"action":"show_item","id":"minecraft:stone","count":2}}
    ]"##;
    let spans = text::from_json(input).unwrap();
    assert_eq!(spans.len(), 5);
    assert_eq!(spans[1].color.as_deref(), Some("#22AbEf"));
    assert_eq!(spans[1].style, abi::text::Decorations::ITALIC);
    assert_eq!(spans[1].unset, abi::text::Decorations::BOLD);
    assert!(matches!(&spans[1].hover, Some(abi::text::HoverEvent::ShowText(tip)) if tip == "tip"));
    assert!(
        matches!(&spans[2].value, abi::text::Content::Translatable((key, args))
        if key == "chat.type.text" && args.iter().map(String::as_str).eq(["author", "message"]))
    );
    assert!(spans[2].style.contains(abi::text::Decorations::BOLD));

    let serialized = text::to_json(&spans);
    let parsed = text::from_json(&serialized).unwrap();
    assert_eq!(text::to_json(&parsed), serialized);
    assert_eq!(
        text::to_plain(&text::from_json(r#""just text""#).unwrap()),
        "just text"
    );
    for invalid in [
        "{",
        "null",
        "[]",
        r#"{"text":5}"#,
        r#"{"text":"x","extra":0}"#,
    ] {
        assert!(matches!(text::from_json(invalid), Err(Error::Invalid(_))));
    }
}

#[test]
fn component_nbt_preserves_minecraft_network_fields() {
    use serde_json::json;

    let spans = text::from_mini_message(concat!(
        "<color:#AbC123><b><i><u><st><obf>",
        "<click:run_command:'/say hi'><hover:show_text:tip>run<reset>",
        "<click:suggest_command:'/help'>suggest</click>",
        "<click:open_url:https://example.org>open</click>",
        "<click:copy_to_clipboard:copied>copy</click>",
        "<lang:'chat.type.text':'author':'message'>plain"
    ))
    .unwrap();
    let tag = text::to_nbt(&spans);
    let Tag::Compound(root) = &tag else {
        panic!("expected compound")
    };
    let Some(Tag::List(extra)) = root.get("extra") else {
        panic!("expected extra")
    };
    assert_eq!(root.get("text"), Some(&Tag::String("".into())));
    assert_eq!(extra.len(), 6);
    let Tag::Compound(run) = &extra[0] else {
        panic!("expected styled span")
    };
    assert_eq!(run.get("color"), Some(&Tag::String("#AbC123".into())));
    for key in [
        "bold",
        "italic",
        "underlined",
        "strikethrough",
        "obfuscated",
    ] {
        assert_eq!(run.get(key), Some(&Tag::Byte(1)));
    }
    assert_eq!(
        run.get("hover_event"),
        Some(&Tag::Compound(
            [
                ("action", Tag::String("show_text".into())),
                ("value", Tag::String("tip".into())),
            ]
            .into_iter()
            .collect()
        ))
    );
    let actions = [
        ("run_command", "command", "/say hi"),
        ("suggest_command", "command", "/help"),
        ("open_url", "url", "https://example.org"),
        ("copy_to_clipboard", "value", "copied"),
    ];
    for (span, (action, key, value)) in extra.iter().zip(actions) {
        let Tag::Compound(fields) = span else {
            panic!("expected event span")
        };
        let Some(Tag::Compound(click)) = fields.get("click_event") else {
            panic!("expected click event");
        };
        assert_eq!(click.get("action"), Some(&Tag::String(action.into())));
        assert_eq!(click.get(key), Some(&Tag::String(value.into())));
    }
    let Tag::Compound(translated) = &extra[4] else {
        panic!("expected translation")
    };
    assert_eq!(
        translated.get("translate"),
        Some(&Tag::String("chat.type.text".into()))
    );
    assert_eq!(
        translated.get("with"),
        Some(&Tag::List(vec![
            Tag::String("author".into()),
            Tag::String("message".into()),
        ]))
    );
    assert_eq!(text::to_nbt(&[]), Tag::String("".into()));
    assert_eq!(
        text::to_nbt(&plain("literal".into())),
        Tag::String("literal".into())
    );

    let bytes = nbt::write_network(&tag).unwrap();
    let decoded = nbt::read_network(&bytes, Default::default()).unwrap();
    assert!(crate::chat::ComponentSerialization::from_nbt(&decoded).is_ok());
    let parsed = text::from_nbt(&decoded).unwrap();
    let parsed = serde_json::from_str::<serde_json::Value>(&text::to_json(&parsed)).unwrap();
    assert_eq!(parsed["extra"][0]["hover_event"]["value"], json!("tip"));
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn item_stack_conversion_preserves_rich_name_and_lore() -> io::Result<()> {
    let registry = registry()?;
    let display_name =
        text::from_mini_message("<gold><bold>Golden<reset><aqua><italic> stone").unwrap();
    let lore = vec![
        plain("Ordinary line".into()),
        text::from_mini_message("<color:#123456><italic>Colored line").unwrap(),
        text::from_mini_message("<green><bold>Rare<reset><blue> stone").unwrap(),
    ];
    let expected_name = text::to_json(&display_name);
    let expected_lore: Vec<_> = lore.iter().map(|line| text::to_json(line)).collect();
    let item = live_imports::item_from_abi(
        &registry,
        abi::item::ItemStack {
            material: NamespacedKey {
                namespace: "minecraft".into(),
                key: "stone".into(),
            },
            count: 1,
            display_name: Some(display_name),
            lore,
            custom_model_data: None,
            enchantments: Vec::new(),
            pdc: Vec::new(),
            damage: None,
            unbreakable: false,
            dye_color: None,
            potion_type: None,
            potion_color: None,
            potion_effects: vec![],
            hide_flags: vec![],
        },
    )
    .map_err(|error| io::Error::other(format!("{error:?}")))?;

    let Some(Tag::Compound(name)) = item.components().get(crate::anvil::CUSTOM_NAME) else {
        panic!("expected a rich item name");
    };
    let Some(Tag::List(spans)) = name.get("extra") else {
        panic!("expected multiple name spans");
    };
    let [Tag::Compound(first), Tag::Compound(second)] = spans.as_slice() else {
        panic!("expected two styled name spans");
    };
    assert_eq!(first.get("color"), Some(&Tag::String("gold".into())));
    assert_eq!(first.get("bold"), Some(&Tag::Byte(1)));
    assert_eq!(second.get("color"), Some(&Tag::String("aqua".into())));
    assert_eq!(second.get("italic"), Some(&Tag::Byte(1)));
    let Some(Tag::List(lines)) = item.components().get(crate::player_data::Item::LORE) else {
        panic!("expected item lore");
    };
    assert!(
        matches!(lines.as_slice(), [Tag::String(_), Tag::Compound(line), Tag::Compound(_)]
        if line.get("color") == Some(&Tag::String("#123456".into())))
    );
    let snapshot = live_imports::item_snapshot(&item);
    assert_eq!(
        text::to_json(&snapshot.display_name.unwrap()),
        expected_name
    );
    assert_eq!(snapshot.lore.len(), expected_lore.len());
    for (line, expected) in snapshot.lore.iter().zip(expected_lore) {
        assert_eq!(text::to_json(line), expected);
    }
    Ok(())
}

#[derive(Default)]
struct HudPackets(RefCell<Vec<(i32, bool)>>);

impl hud::Sink for HudPackets {
    fn send(&self, login: i32, change: crate::play::ViewerChange) -> Result<(), Error> {
        use crate::play::ViewerChange;
        let boss = match change {
            ViewerChange::BossEvent(_) => true,
            ViewerChange::Scoreboard(_) => false,
            _ => panic!("unexpected HUD packet"),
        };
        self.0.borrow_mut().push((login, boss));
        Ok(())
    }
}

#[test]
fn boss_bar_lifecycle_and_validation() {
    let hud = hud::HudState::default();
    let packets = HudPackets::default();
    let update = |title: &str, progress, color: &str, overlay: &str| {
        hud.update(
            &packets,
            ("test".into(), "round".into()),
            plain(title.into()),
            progress,
            (color, overlay),
            None,
        )
    };
    for progress in [-0.1, 1.1, f32::NAN, f32::INFINITY] {
        assert!(update("bad", progress, "blue", "progress").is_err());
    }
    assert!(update("bad", 0.0, "black", "progress").is_err());
    assert!(update("bad", 0.0, "blue", "notched_7").is_err());
    assert!(
        hud.display(&packets, ("test".into(), "round".into()), 1, true)
            .is_err()
    );
    update("start", 0.0, "blue", "progress").unwrap();
    hud.display(&packets, ("test".into(), "round".into()), 1, true)
        .unwrap();
    hud.display(&packets, ("test".into(), "round".into()), 1, true)
        .unwrap();
    update("finish", 1.0, "white", "notched_10").unwrap();
    assert_eq!(packets.0.take(), vec![(1, true); 4]);
    hud.display(&packets, ("test".into(), "round".into()), 1, false)
        .unwrap();
    hud.display(&packets, ("test".into(), "round".into()), 1, false)
        .unwrap();
    update("reset", 0.0, "pink", "progress").unwrap();
    hud.display(&packets, ("test".into(), "round".into()), 2, true)
        .unwrap();
    hud.remove_bar(&packets, ("test".into(), "round".into()))
        .unwrap();
    assert_eq!(packets.0.take(), vec![(1, true), (2, true), (2, true)]);
    assert!(
        hud.display(&packets, ("test".into(), "round".into()), 1, true)
            .is_err()
    );
}

#[test]
fn scoreboard_replay_changes_and_cleanup() {
    let hud = hud::HudState::default();
    let packets = HudPackets::default();
    let options = || abi::scoreboard::TeamOptions {
        color: Some("dark_green".into()),
        prefix: Some(plain("[".into())),
        suffix: Some(plain("]".into())),
        friendly_fire: false,
        see_friendly_invisibles: true,
        nametag_visibility: "hideForOtherTeams".into(),
        collision_rule: "pushOwnTeam".into(),
    };
    hud.edit(&packets, ("test".into(), "game".into()), true, |board| {
        board.objective("wins".into(), plain("Wins".into()))?;
        assert!(board.slot("wins".into(), "invalid").is_err());
        for slot in ["sidebar", "list", "below_name"] {
            board.slot("wins".into(), slot)?;
        }
        board.score("wins".into(), "Alex".into(), Some(-1))?;
        let mut bad = options();
        bad.collision_rule = "invalid".into();
        assert!(board.team("green".into(), bad, vec![]).is_err());
        board.team("green".into(), options(), vec!["Alex".into()])
    })
    .unwrap();
    assert!(packets.0.take().is_empty());
    hud.assign(&packets, 7, ("test".into(), "game".into()))
        .unwrap();
    hud.assign(&packets, 7, ("test".into(), "game".into()))
        .unwrap();
    assert_eq!(packets.0.take(), vec![(7, false); 6]);
    hud.edit(&packets, ("test".into(), "game".into()), false, |board| {
        board.score("wins".into(), "Alex".into(), None)
    })
    .unwrap();
    hud.edit(&packets, ("test".into(), "game".into()), false, |board| {
        board.clear("wins")
    })
    .unwrap();
    assert_eq!(packets.0.take(), vec![(7, false); 2]);
    assert!(
        hud.edit(&packets, ("test".into(), "game".into()), false, |board| {
            board.score("wins".into(), "Alex".into(), Some(1))
        })
        .is_err()
    );
    hud.assign(&packets, 8, ("test".into(), "game".into()))
        .unwrap();
    hud.assign(&packets, 7, ("test".into(), "next".into()))
        .unwrap();
    hud.remove_board(&packets, ("test".into(), "game".into()))
        .unwrap();
    assert_eq!(packets.0.take(), vec![(8, false), (7, false), (8, false)]);
    assert!(
        hud.remove_board(&packets, ("test".into(), "game".into()))
            .is_err()
    );
}

#[test]
fn chest_handles_slots_and_close_are_login_specific() {
    let registry = menus::MenuRegistry::default();
    let create =
        |login, rows| menus::Menu::new(login, (0, login as u64), plain("Chest".into()), rows);
    assert!(create(1, 0).is_err());
    assert!(create(1, 7).is_err());
    let mut menu = create(1, 6).unwrap();
    assert_eq!(menu.view(123).size, 54);
    assert!(menu.get(53).unwrap().is_none());
    let stone = crate::player_data::Item::new("minecraft:stone", 2).unwrap();
    menu.replace(53, Some(stone)).unwrap();
    assert_eq!(menu.get(53).unwrap().unwrap().count, 2);
    assert!(menu.get(54).is_err());
    assert!(menu.replace(54, None).is_err());
    let first = registry.insert(menu).unwrap();
    let second = registry.insert(create(2, 1).unwrap()).unwrap();
    assert_ne!(first, second);
    assert!(menus::custom(first) && menus::custom(second));
    assert!(!menus::custom(i32::MAX as u64));
    assert!(registry.contains(first));
    assert!(registry.callback(first, menus::CLOSE).is_none());
    assert!(!registry.contains(first));
    assert!(registry.contains(second));
}

#[test]
fn chest_close_dispatches_once_after_retiring_the_handle_even_when_vetoed() {
    let registry = Arc::new(menus::MenuRegistry::default());
    let viewer = (7, 11);
    let title = text::from_mini_message("<gold>Rewards").unwrap();
    let menu = menus::Menu::new(1, viewer, title.clone(), 1).unwrap();
    let id = registry.insert(menu).unwrap();
    let weak = Arc::downgrade(&registry);
    let (send, recv) = mpsc::channel();
    registry.set_dispatcher(Arc::new(move |kind, payload| {
        assert_eq!(kind, EventKind::InventoryClose);
        let Payload::InventoryClose(event) = payload else {
            panic!("expected a chest close notification");
        };
        assert!(!weak.upgrade().unwrap().contains(event.inventory));
        send.send(event).unwrap();
        true
    }));

    assert!(registry.callback(id, menus::CLOSE).is_none());
    let event = recv.try_recv().unwrap();
    assert_eq!(event.inventory, id);
    assert_eq!(event.player, viewer);
    assert_eq!(text::to_json(&event.title), text::to_json(&title));
    assert!(!registry.contains(id));
    assert!(registry.callback(id, menus::CLOSE).is_none());
    assert!(recv.try_recv().is_err());
}

#[test]
fn sound_ordinals_and_fake_block_batch_limit() {
    for (ordinal, category) in [
        "master", "music", "record", "weather", "block", "hostile", "neutral", "player", "ambient",
        "voice", "ui",
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            live_imports::sound_category(category).unwrap(),
            ordinal as u8
        );
    }
    assert!(live_imports::sound_category("invalid").is_err());
    assert!(live_imports::check_batch(0).is_ok());
    assert!(live_imports::check_batch(4096).is_ok());
    assert!(live_imports::check_batch(4097).is_err());
}

#[test]
fn scoreboard_retries_resume_after_accepted_objective() {
    struct Limited(std::cell::Cell<usize>);
    impl hud::Sink for Limited {
        fn send(&self, _: i32, _: crate::play::ViewerChange) -> Result<(), Error> {
            self.0
                .set(self.0.get().checked_sub(1).ok_or_else(unavailable)?);
            Ok(())
        }
    }
    let hud = hud::HudState::default();
    let sink = Limited(std::cell::Cell::new(1));
    hud.edit(&sink, ("test".into(), "round".into()), true, |board| {
        board.objective("wins".into(), plain("Wins".into()))?;
        board.slot("wins".into(), "sidebar")
    })
    .unwrap();
    assert!(matches!(
        hud.assign(&sink, 1, ("test".into(), "round".into())),
        Err(Error::Unavailable(_))
    ));
    sink.0.set(1);
    hud.assign(&sink, 1, ("test".into(), "round".into()))
        .unwrap();
    assert_eq!(sink.0.get(), 0);
}

#[test]
fn explicit_decoration_overrides_survive_all_text_codecs() {
    use abi::text::Decorations as D;
    for (name, flag) in [
        ("italic", D::ITALIC),
        ("bold", D::BOLD),
        ("underlined", D::UNDERLINED),
        ("strikethrough", D::STRIKETHROUGH),
        ("obfuscated", D::OBFUSCATED),
    ] {
        for tag in [format!("<!{name}>"), format!("<{name}:false>")] {
            let spans = text::from_mini_message(&format!("{tag}Sword")).unwrap();
            let nbt = text::to_nbt(&spans);
            let Tag::Compound(fields) = &nbt else {
                panic!("lost explicit decoration")
            };
            assert_eq!(fields.get(name), Some(&Tag::Byte(0)));
            let json = text::to_json(&spans);
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&json).unwrap()[name],
                false
            );
            let mini = text::to_mini_message(&spans);
            assert!(mini.starts_with(&format!("<!{name}>")));
            for parsed in [
                text::from_json(&json).unwrap(),
                text::from_nbt(&nbt).unwrap(),
                text::from_mini_message(&mini).unwrap(),
            ] {
                assert_eq!(parsed[0].unset, flag);
                assert_eq!(parsed[0].style, D::empty());
                assert_eq!(text::to_nbt(&parsed), nbt);
            }
        }
    }
    let spans = text::from_mini_message("<!italic><gold>Excalibur<i>!</i>?").unwrap();
    assert_eq!(spans[0].unset, D::ITALIC);
    assert_eq!(spans[0].color.as_deref(), Some("gold"));
    assert_eq!(spans[1].unset, D::empty());
    assert_eq!(spans[1].style, D::ITALIC);
    assert_eq!(spans[2].unset, D::ITALIC);
    let spans =
        text::from_json(r#"{"text":"a","italic":false,"extra":[{"text":"b","italic":true}]}"#)
            .unwrap();
    assert_eq!(spans[1].unset, D::empty());
    assert_eq!(spans[1].style, D::ITALIC);
    assert_eq!(
        text::to_nbt(&plain("plain".into())),
        Tag::String("plain".into())
    );
}

#[test]
fn item_metadata_round_trips_through_plugin_stacks() -> io::Result<()> {
    use live_imports::{item_from_abi, item_snapshot};
    let registry = registry()?;
    let stack = |id| item_snapshot(&crate::player_data::Item::new(id, 1).unwrap());
    let mut armor = stack("minecraft:leather_chestplate");
    armor.damage = Some(12);
    armor.dye_color = Some(0xabc123);
    armor.unbreakable = true;
    let flags = [
        "hide_dye",
        "hide_attributes",
        "hide_unbreakable",
        "hide_enchants",
        "hide_additional_tooltip",
    ];
    armor.hide_flags = flags.iter().map(|s| (*s).to_owned()).collect();
    let item = item_from_abi(&registry, armor).unwrap();
    let Some(Tag::Compound(display)) = item.components().get("minecraft:tooltip_display") else {
        panic!("missing tooltip")
    };
    let Some(Tag::List(hidden)) = display.get("hidden_components") else {
        panic!("missing hidden components")
    };
    for key in [
        "minecraft:dyed_color",
        "minecraft:attribute_modifiers",
        "minecraft:unbreakable",
        "minecraft:enchantments",
        "minecraft:potion_contents",
    ] {
        assert!(hidden.contains(&Tag::String(key.into())));
    }
    let snapshot = item_snapshot(&item);
    assert_eq!(snapshot.damage, Some(12));
    assert_eq!(snapshot.dye_color, Some(0xabc123));
    assert!(snapshot.unbreakable);
    assert_eq!(snapshot.hide_flags, flags);
    assert_eq!(item_from_abi(&registry, snapshot).unwrap(), item);

    let key = |name: &str| NamespacedKey {
        namespace: "minecraft".into(),
        key: name.into(),
    };
    let mut potion = stack("minecraft:potion");
    potion.potion_type = Some(key("water"));
    potion.potion_color = Some(0x9abcde);
    potion.potion_effects = vec![abi::types::PotionEffect {
        kind: key("speed"),
        duration_ticks: 230,
        amplifier: 2,
        ambient: true,
        particles: false,
        icon: true,
    }];
    let item = item_from_abi(&registry, potion).unwrap();
    let snapshot = item_snapshot(&item);
    assert_eq!(snapshot.potion_type.as_ref().unwrap().key, "water");
    assert_eq!(snapshot.potion_color, Some(0x9abcde));
    let [effect] = snapshot.potion_effects.as_slice() else {
        panic!("expected one potion effect")
    };
    assert_eq!(effect.kind.key, "speed");
    assert_eq!(effect.duration_ticks, 230);
    assert_eq!(effect.amplifier, 2);
    assert!(effect.ambient && !effect.particles && effect.icon);
    assert_eq!(item_from_abi(&registry, snapshot).unwrap(), item);
    Ok(())
}

#[test]
fn hud_shutdown_only_retires_the_owning_plugins_entries() {
    let hud = hud::HudState::default();
    let sink = HudPackets::default();
    let key = |plugin: &str, id: &str| (plugin.to_owned(), id.to_owned());
    for (owner, login) in [("a", 1), ("b", 2)] {
        hud.update(
            &sink,
            key(owner, "boss"),
            plain(owner.into()),
            0.5,
            ("blue", "progress"),
            None,
        )
        .unwrap();
        hud.display(&sink, key(owner, "boss"), login, true).unwrap();
        hud.edit(&sink, key(owner, "sidebar"), true, |board| {
            board.objective("wins".into(), plain(owner.into()))
        })
        .unwrap();
        hud.assign(&sink, login, key(owner, "sidebar")).unwrap();
    }
    assert_eq!(
        sink.0.take(),
        [(1, true), (1, false), (2, true), (2, false)]
    );
    hud.assign(&sink, 2, key("a", "sidebar")).unwrap();
    hud.display(&sink, key("a", "boss"), 2, true).unwrap();
    assert_eq!(sink.0.take(), [(2, false), (2, true)]);
    hud.cleanup("a", &sink);
    hud.cleanup("a", &sink);
    assert_eq!(
        sink.0.take(),
        [(1, true), (2, true), (1, false), (2, false)]
    );
    assert!(matches!(
        hud.remove_bar(&sink, key("a", "boss")),
        Err(Error::Retired)
    ));
    assert!(matches!(
        hud.remove_board(&sink, key("a", "sidebar")),
        Err(Error::Retired)
    ));
    hud.remove_bar(&sink, key("b", "boss")).unwrap();
    hud.remove_board(&sink, key("b", "sidebar")).unwrap();
    assert_eq!(sink.0.take(), [(2, true), (2, false)]);
}

#[test]
fn cancelled_open_retires_the_handle_before_any_screen_is_queued() {
    let menus = Arc::new(menus::MenuRegistry::default());
    let weak = Arc::downgrade(&menus);
    let (send, recv) = mpsc::channel();
    menus.set_dispatcher(Arc::new(move |kind, payload| {
        assert_eq!(kind, EventKind::InventoryOpen);
        let Payload::InventoryOpen(event) = payload else {
            panic!("expected inventory open")
        };
        assert!(weak.upgrade().unwrap().contains(event.inventory));
        send.send(event).unwrap();
        true
    }));
    let menu = menus::Menu::new(42, (1, 2), plain("Rewards".into()), 1).unwrap();
    assert!(matches!(
        menus.open_with(menu, |_, _| panic!("vetoed menu submitted")),
        Err(Error::Denied)
    ));
    let event = recv.try_recv().unwrap();
    assert_eq!(event.player, (1, 2));
    assert_eq!(text::to_plain(&event.title), "Rewards");
    assert!(!menus.contains(event.inventory));
    assert!(recv.try_recv().is_err());
}

#[test]
fn close_without_a_custom_handle_submits_the_vanilla_token() {
    let menus = menus::MenuRegistry::default();
    let menu = menus::Menu::new(1, (0, 1), plain("Chest".into()), 1).unwrap();
    let id = menus.insert(menu).unwrap();
    let mut tokens = Vec::new();
    for login in [2, 1] {
        menus
            .close_with(login, |token| {
                tokens.push(token);
                Some(true)
            })
            .unwrap();
    }
    assert_eq!(tokens, [0, id as i32]);
    assert!(menus.contains(id));
}

#[test]
fn damage_sources_accept_minecraft_keys_and_nonnegative_ids() {
    let damage_source = |source: &str| live_imports::damage_source(source, |id| id == 123);
    for cause in [
        "generic_kill",
        "outside_border",
        "indirect_magic",
        "spear",
        "sulfur_cube_hot",
    ] {
        assert_eq!(damage_source(cause).unwrap(), (0, cause));
        assert_eq!(
            damage_source(&format!("minecraft:{cause}")).unwrap(),
            (0, cause)
        );
    }
    assert_eq!(damage_source("123").unwrap(), (123, "player_attack"));
    assert_eq!(damage_source("456").unwrap(), (456, "mob_attack"));
    for bad in ["-1", "other:fall", "minecraft:123", "unknown"] {
        assert!(matches!(damage_source(bad), Err(Error::Invalid(_))));
    }
}

#[test]
fn native_region_snapshot_and_owner_queries_follow_the_executor() -> io::Result<()> {
    use crate::{scheduler::Scheduler, tick::TickRate};
    use std::num::NonZeroUsize;

    let chunk = ChunkPos::new(-33, 19);
    let remote = ChunkPos::new(240, 240);
    let mut scheduler = Scheduler::new(4, TickRate::default());
    let id = scheduler.load(chunk).map_err(io::Error::other)?;
    let executor = scheduler.start(
        NonZeroUsize::MIN,
        NonZeroUsize::new(64).unwrap(),
        |_, _, _| {},
        |_, _| {},
    )?;
    let live = executor.handle();
    live.enable_region_reports();
    assert!(!live.owns(chunk));
    assert!(!live.owns_global());
    let (send, recv) = mpsc::channel();
    let owner = live.clone();
    live.schedule(chunk, 1, None, move |_, _| {
        let _ = send.send((
            owner.owns(chunk),
            owner.owns_area(
                ChunkPos::new(chunk.x - 1, chunk.z - 1),
                ChunkPos::new(chunk.x + 1, chunk.z + 1),
            ),
            owner.owns_area(chunk, remote),
            owner.owns_global(),
        ));
    })
    .map_err(|error| io::Error::other(format!("{error:?}")))?;
    assert_eq!(
        recv.recv_timeout(Duration::from_secs(5))
            .map_err(io::Error::other)?,
        (true, true, false, false)
    );
    let (send, recv) = mpsc::channel();
    let owner = live.clone();
    live.schedule_global(1, None, move |_, _| {
        let _ = send.send((owner.owns_global(), owner.owns(chunk)));
    })
    .map_err(|error| io::Error::other(format!("{error:?}")))?;
    assert_eq!(
        recv.recv_timeout(Duration::from_secs(5))
            .map_err(io::Error::other)?,
        (true, false)
    );
    let world = (7, 8);
    let sample =
        live_imports::region_snapshot(world, &live, id, &mut live.region_chunks(id)).unwrap();
    assert_eq!(sample.world, world);
    assert_eq!(sample.region_id, id);
    assert_eq!(sample.center_chunk, (chunk.x, chunk.z));
    assert_eq!(sample.chunk_count, 1);
    assert!(sample.current_tick > 0);
    assert!(
        sample
            .tps
            .iter()
            .all(|value| value.is_finite() && *value >= 0.0)
    );
    assert!(
        sample
            .mspt
            .iter()
            .all(|value| value.is_finite() && *value >= 0.0)
    );
    assert!(live_imports::region_snapshot(world, &live, u64::MAX, &mut []).is_none());
    executor
        .shutdown()
        .map_err(|_| io::Error::other("executor failed"))?;
    assert!(live.with_shutdown_region(id, || {
        assert!(live.owns(chunk));
        assert!(!live.owns(remote));
    }));
    assert!(!live.owns(chunk));
    Ok(())
}

#[test]
fn native_player_chunk_events_have_distinct_kinds_and_delivery_coordinates() {
    use rustolia_plugin_api::events::*;

    let player = (1, 2);
    let world = (3, 4);
    let chunk = (-30, 48);
    let (send, recv) = mpsc::channel();
    let mut listeners = EventRegistry::default();
    let loaded = send.clone();
    listeners.on_player_chunk_load(EventPriority::Normal, false, move |event| {
        loaded
            .send((event.player, event.world, event.chunk, true))
            .unwrap();
    });
    listeners.on_player_chunk_unload(EventPriority::Normal, false, move |event| {
        send.send((event.player, event.world, event.chunk, false))
            .unwrap();
    });
    for loaded in [true, false] {
        let mut event = gameplay::player_chunk_event(player, world, chunk, loaded);
        listeners.dispatch(&mut event);
        assert_eq!(recv.try_recv().unwrap(), (player, world, chunk, loaded));
    }
    assert!(recv.try_recv().is_err());
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn native_plugin_lifecycle_uses_live_world_and_shutdown_services() -> io::Result<()> {
    use rustolia_plugin_api::{
        self as api, PluginContext, RustoliaPlugin,
        events::{EventKind, EventPriority, EventRegistry},
        region::WorldUnloadResult,
    };

    struct Probe {
        context: mpsc::Sender<PluginContext>,
        events: mpsc::Sender<EventKind>,
        shutdown: mpsc::Sender<bool>,
        location: Arc<Mutex<Option<(Uuid, ChunkPos)>>>,
    }

    impl RustoliaPlugin for Probe {
        fn metadata(&self) -> api::PluginMeta {
            api::PluginMeta {
                name: "Native lifecycle probe".into(),
                folia_supported: true,
                ..Default::default()
            }
        }

        fn on_enable(&mut self, ctx: &PluginContext) -> api::Result {
            let mut registry = EventRegistry::default();
            let events = self.events.clone();
            registry.on_regionized_server_init(EventPriority::Normal, false, move |_| {
                events.send(EventKind::RegionizedServerInit).unwrap();
            });
            let events = self.events.clone();
            registry.on_world_load(EventPriority::Normal, false, move |_| {
                events.send(EventKind::WorldLoad).unwrap();
            });
            let events = self.events.clone();
            registry.on_world_save(EventPriority::Normal, false, move |_| {
                events.send(EventKind::WorldSave).unwrap();
            });
            ctx.register_events(registry)?;
            self.context
                .send(ctx.clone())
                .map_err(|error| error.to_string())
        }

        fn on_disable(&mut self, ctx: &PluginContext) {
            let Some((world, chunk)) = *self.location.lock().unwrap() else {
                return;
            };
            let ctx = ctx.clone();
            let proof = self.shutdown.clone();
            ctx.server()
                .shutdown_handler()
                .run_shutdown_at(
                    world,
                    chunk.x,
                    chunk.z,
                    Arc::new({
                        let ctx = ctx.clone();
                        move || {
                            proof
                                .send(
                                    ctx.server()
                                        .is_owned_by_current_region(world, chunk.x, chunk.z)
                                        .unwrap(),
                                )
                                .unwrap()
                        }
                    }),
                )
                .unwrap();
        }
    }

    let root = tempfile::tempdir()?;
    let (context, ctx) = mpsc::channel();
    let (events, delivered) = mpsc::channel();
    let (shutdown, stopped) = mpsc::channel();
    let location = Arc::default();
    let (local, finalize) = LocalServer::with_native_rust_plugins(
        root.path(),
        0,
        Arc::new(registry()?),
        PlaySettings::default(),
        vec![Box::new(Probe {
            context,
            events,
            shutdown,
            location: Arc::clone(&location),
        })],
    )?;
    let ctx = ctx.try_recv().map_err(io::Error::other)?;
    let wait = Duration::from_secs(8);
    let access = local.world_access();
    let world = LiveServer::world_id(&access);
    let chunk = ChunkPos::new(-64, 48);
    let live = access.scheduler();
    live.load(chunk).map_err(io::Error::other)?;
    *location.lock().unwrap() = Some((world, chunk));
    let server = ctx.server();
    verify_native_api(&ctx, world).map_err(io::Error::other)?;
    let world_view = ctx.world(world);
    assert_eq!(
        delivered.try_recv().unwrap(),
        EventKind::RegionizedServerInit
    );
    assert!(
        delivered
            .try_iter()
            .any(|event| event == EventKind::WorldLoad)
    );
    local.save_all(false)?;
    assert_eq!(delivered.recv_timeout(wait).unwrap(), EventKind::WorldSave);
    assert!(server.shutdown_handler().worlds().unwrap().contains(&world));
    assert!(
        !server
            .is_owned_by_current_region(world, chunk.x, chunk.z)
            .unwrap()
    );
    assert!(!server.is_owned_by_current_entity_region((0, 0)).unwrap());
    assert!(
        world_view
            .regionizer()
            .region_at(chunk.x, chunk.z)
            .unwrap()
            .is_some()
    );
    let ticks = server.tick_manager();
    ticks.set_tick_rate(35.0).map_err(io::Error::other)?;
    assert_eq!(ticks.tick_rate().unwrap(), 35.0);
    assert!(ticks.set_tick_rate(f32::NAN).is_err());
    ticks.set_frozen(true).map_err(io::Error::other)?;
    let deadline = Instant::now() + wait;
    while !ticks.is_frozen().unwrap() {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10));
    }
    let before = live.stats().game_time;
    assert!(ticks.step_ticks(2).unwrap());
    let deadline = Instant::now() + wait;
    while live.stats().game_time < before + 2 || !ticks.is_frozen().unwrap() {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(!ticks.sprint_ticks(0).unwrap());
    let seed = world_view.info().map_err(io::Error::other)?.seed;
    assert_eq!(
        world_view.is_slime_chunk(12, 12).unwrap(),
        api::world::is_slime_chunk(seed, 12, 12)
    );
    assert_eq!(
        world_view.entity_count().unwrap(),
        access.plugin_entities(0).len()
    );
    let (send, recv) = mpsc::channel();
    server
        .unload_world_async(
            (u64::MAX, u64::MAX),
            false,
            Arc::new(move |result| send.send(result).unwrap()),
        )
        .map_err(io::Error::other)?;
    assert_eq!(
        recv.recv_timeout(wait).unwrap(),
        WorldUnloadResult::FailedNotFound
    );
    local.shutdown_with(finalize)?;
    assert!(stopped.try_recv().unwrap());
    Ok(())
}

fn verify_native_api(
    ctx: &rustolia_plugin_api::PluginContext,
    world: Uuid,
) -> rustolia_plugin_api::Result {
    use rustolia_plugin_api::{
        inventory::ItemStack, pdc::NamespacedKey, server::Recipe, text::Component,
    };
    let server = ctx.server();
    let version = server.server_version_info()?;
    assert!(!version.minecraft_version.is_empty());
    assert!(!version.server_name.is_empty());
    assert_eq!(server.create_world("minecraft:overworld")?, world);
    assert!(server.create_world("unmounted:dimension").is_err());
    assert!(server.create_inventory(8).is_err());
    assert_eq!(server.create_inventory(54)?.0.len(), 54);
    let map = server.create_map(world)?;
    assert_eq!(server.get_map(map.id)?, Some(map));
    let key = NamespacedKey::new("probe", "example")?;
    let stone = NamespacedKey::new("minecraft", "stone")?;
    let recipe = Recipe {
        key: key.clone(),
        ingredients: vec![stone.clone()],
        result: ItemStack::new(stone.clone(), 1),
    };
    let before = server.recipes()?.len();
    assert!(server.add_recipe(recipe.clone())?);
    assert!(!server.add_recipe(recipe.clone())?);
    assert!(server.has_recipe(&key)?);
    assert!(server.recipes_for(&stone)?.iter().any(|r| r.key == key));
    assert!(server.remove_recipe(&key)?);
    assert!(!server.remove_recipe(&key)?);
    assert!(server.add_recipe(recipe)?);
    server.clear_recipes()?;
    assert!(server.recipes()?.is_empty());
    server.reset_recipes()?;
    assert_eq!(server.recipes()?.len(), before);
    assert!(!server.has_recipe(&key)?);
    let messenger = server.messenger();
    messenger.register_outgoing_plugin_channel("probe:hello")?;
    messenger.register_incoming_plugin_channel("probe:hello")?;
    messenger.unregister_outgoing_plugin_channel("probe:hello")?;
    assert!(
        messenger
            .send_plugin_message((0, 0), "probe:hello", &[])
            .unwrap_err()
            .contains("unregistered")
    );
    messenger.unregister_incoming_plugin_channel("probe:hello")?;
    let task = ctx
        .asynchronous()
        .run_delayed_ms(60000, || panic!("cancelled task ran"))?;
    assert!(!task.is_sync());
    assert_eq!(server.pending_tasks()?, 1);
    assert!(task.cancel());
    assert!(!task.cancel());
    assert_eq!(server.pending_tasks()?, 0);
    let board = ctx.scoreboard("probe");
    let title = Component::text("Score");
    let objective = board.register_objective("points", "dummy", title.clone())?;
    assert!(board.register_objective("points", "dummy", title).is_err());
    assert_eq!(board.get_objective("points")?.unwrap().name, objective.name);
    assert_eq!(board.objectives_by_criteria("dummy")?.len(), 1);
    board.register_team("red")?;
    board.team("red", &["Alex".into()])?;
    assert_eq!(board.player_team("Alex")?.unwrap().name, "red");
    board.display_slot("points", "sidebar")?;
    board.set_score("points", "Alex", 7)?;
    assert_eq!(board.scores("Alex")?[0].value, 7);
    board.reset_scores("Alex")?;
    assert!(board.scores("Alex")?.is_empty());
    board.clear_slot("sidebar")?;
    board.remove()?;
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn component_requests_validate_ownership_and_shared_settings() -> io::Result<()> {
    use rustolia_plugin_api::{
        server::{MapView, SchedulerMetrics},
        text::Component,
        wire::{Request, decode},
        world::BlockPos,
    };
    use rustolia_wasm_host::extension::ExtendedBackend;
    let root = tempfile::tempdir()?;
    std::fs::write(
        root.path().join("server.properties"),
        "player-idle-timeout=17\nmotd=Lobby\n",
    )?;
    let server = LocalServer::with_settings(
        root.path().join("world"),
        0,
        Arc::new(registry()?),
        PlaySettings {
            player_idle_timeout: 17,
            ..Default::default()
        },
    )?;
    let mut backend = backend(&server)?;
    backend.configure(root.path());
    let id = LiveServer::world_id(&server.world_access());
    let call = |backend: &mut Backend, request| backend.extension(request).unwrap();
    assert_eq!(
        decode::<u32>(&call(&mut backend, Request::IdleTimeout)).unwrap(),
        17
    );
    assert_eq!(
        decode::<SchedulerMetrics>(&call(&mut backend, Request::Metrics)).unwrap(),
        SchedulerMetrics::default()
    );
    let map = decode::<MapView>(&call(&mut backend, Request::CreateMap(id))).unwrap();
    assert_eq!(
        decode::<Option<MapView>>(&call(&mut backend, Request::Map(map.id))).unwrap(),
        Some(map)
    );
    let text = Component::text("New MOTD").bold();
    call(&mut backend, Request::Motd(Some(text.clone())));
    assert_eq!(
        call(&mut backend, Request::Motd(None)),
        rustolia_plugin_api::wire::encode(&text).unwrap()
    );
    let pos = BlockPos { x: 0, y: 70, z: 0 };
    assert!(backend.extension(Request::LightningRod(id, pos)).is_err());
    assert!(backend.extension(Request::Health((0, 0))).is_err());
    assert!(backend.extension(Request::BorderWarning(id, -1)).is_err());
    assert!(
        backend
            .extension(Request::WorldByName("missing".into()))
            .is_err()
    );
    call(&mut backend, Request::KeepSpawn(id, true));
    assert!(
        !server
            .world_access()
            .plugin_chunk_tickets(None)
            .unwrap()
            .is_empty()
    );
    backend.hud.cleanup_plugin(&backend.name, &backend.live);
    assert!(
        server
            .world_access()
            .plugin_chunk_tickets(None)
            .unwrap()
            .is_empty()
    );
    server.shutdown()
}

fn service_instance(root: &Path, backend: Backend) -> Instance<Backend> {
    component_fixture(root, "ServiceTest");
    let host = Host::new().unwrap();
    let candidates = host.discover(root).unwrap();
    host.instantiate(root, &candidates[0], backend).unwrap()
}

#[test]
fn typed_world_services_read_live_biomes_and_chunk_residency() -> io::Result<()> {
    use abi::{services::Host as _, types::PluginError};

    let root = tempfile::tempdir()?;
    let server = LocalServer::start(root.path().join("world"), 0, Arc::new(registry()?))?;
    let mut instance = service_instance(root.path(), backend(&server)?);
    let access = server.world_access();
    let world = LiveServer::world_id(&access);
    let missing = (u64::MAX, u64::MAX);
    let chunk = ChunkPos::new(-12, 13);
    let query = move || abi::types::ChunkPos {
        x: chunk.x,
        z: chunk.z,
    };
    let pos = move || abi::types::BlockPos {
        x: chunk.x * 16 + 3,
        y: 70,
        z: chunk.z * 16 + 8,
    };

    let services = instance.services_mut();
    assert!(!services.is_chunk_loaded(world, query()).unwrap());
    assert!(!access.is_chunk_generated(chunk));
    assert!(matches!(
        services.is_chunk_loaded(missing, query()),
        Err(PluginError::NotFound)
    ));
    assert!(matches!(
        services.is_chunk_loaded(world, abi::types::ChunkPos { x: 1_875_000, z: 0 }),
        Err(PluginError::OutOfBounds)
    ));
    assert!(matches!(
        services.get_biome(missing, pos()),
        Err(PluginError::NotFound)
    ));
    assert!(matches!(
        services.get_biome(world, pos()),
        Err(PluginError::RegionNotOwned)
    ));
    assert!(matches!(
        services.get_biome(
            world,
            abi::types::BlockPos {
                y: i32::MIN,
                ..pos()
            }
        ),
        Err(PluginError::OutOfBounds)
    ));

    let loaded_access = access.clone();
    let (send, recv) = mpsc::channel();
    access.load_chunk_async(chunk, true, true, move |loaded| {
        assert!(loaded);
        let pos = pos();
        let column = loaded_access.owned_chunk(chunk).unwrap();
        let expected = column.biome(pos.x, pos.y, pos.z).unwrap().to_string_lossy();
        let services = instance.services_mut();
        let biome = services.get_biome(world, pos).unwrap();
        assert_eq!(format!("{}:{}", biome.namespace, biome.key), expected);
        assert!(services.is_chunk_loaded(world, query()).unwrap());
        send.send(instance)
            .unwrap_or_else(|_| panic!("world service test ended early"));
    })?;
    let mut instance = recv
        .recv_timeout(Duration::from_secs(30))
        .map_err(io::Error::other)?;
    let services = instance.services_mut();
    assert!(matches!(
        services.get_biome(world, pos()),
        Err(PluginError::RegionNotOwned)
    ));
    drop(instance);
    server.shutdown()
}

type ServiceClient = crate::protocol::Connection<std::net::TcpStream>;

fn service_packet(client: &mut ServiceClient, id: u32) -> crate::protocol::Packet {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        assert!(Instant::now() < deadline, "waiting for play packet {id}");
        let packet = client.receive().unwrap();
        if packet.id == id {
            return packet;
        }
        match packet.id {
            11 => client.send(11, &32_f32.to_be_bytes()).unwrap(),
            45 => client.send(28, &packet.payload).unwrap(),
            _ => {}
        }
    }
}

fn service_client(server: &LocalServer, name: &str) -> io::Result<ServiceClient> {
    use crate::protocol::{VERSION, put_string, put_varint};

    let address = server.address();
    let socket = std::net::TcpStream::connect(address)?;
    socket.set_read_timeout(Some(Duration::from_secs(15)))?;
    let mut client = ServiceClient::new(socket);
    let mut handshake = Vec::new();
    put_varint(&mut handshake, VERSION as usize);
    put_string(&mut handshake, "localhost");
    handshake.extend(address.port().to_be_bytes());
    handshake.push(2);
    client.send(0, &handshake)?;

    let mut hello = Vec::new();
    put_string(&mut hello, name);
    hello.extend([0; 16]);
    client.send(0, &hello)?;
    assert_eq!(client.receive()?.id, 2);
    client.send(3, &[])?;
    for id in [1, 13, 15] {
        assert_eq!(client.receive()?.id, id);
    }
    client.send(7, &[0])?;
    loop {
        let packet = client.receive()?;
        match packet.id {
            3 => break,
            4 => client.send(4, &packet.payload)?,
            7 | 14 => {}
            id => panic!("unexpected configuration packet {id}"),
        }
    }
    client.send(3, &[])?;
    let teleport = service_packet(&mut client, 73);
    let mut body = teleport.payload.as_slice();
    crate::protocol::varint(&mut body, 5)?;
    let id_len = teleport.payload.len() - body.len();
    let mut reply = teleport.payload[..id_len + 24].to_vec();
    reply.extend_from_slice(&body[48..56]);
    client.send(0, &reply)?;
    client.send(44, &[])?;
    Ok(client)
}

#[test]
fn typed_player_services_reach_the_live_client() -> io::Result<()> {
    use crate::{
        player_data::Item,
        protocol::{Profile, boss::BOSS_EVENT},
    };
    use abi::{
        services::{
            BossColor, BossFlags, BossOverlay, BossStyle, DisplaySlot, Host as _, TitleTimes,
        },
        types::PluginError,
    };

    let root = tempfile::tempdir()?;
    let server = LocalServer::with_settings(
        root.path().join("world"),
        0,
        Arc::new(registry()?),
        PlaySettings {
            threshold: -1,
            player_details: true,
            ..PlaySettings::default()
        },
    )?;
    let name = "ServicePlayer";
    let profile = Profile::offline(name)?;
    let player = uuid(profile.id);
    let mut client = service_client(&server, name)?;
    let mut instance = service_instance(root.path(), backend(&server)?);
    let missing = (u64::MAX, u64::MAX);
    let title = || plain("Service title".into());
    let subtitle = || plain("Service subtitle".into());
    let action_bar = || plain("Service action bar".into());
    let board = || "service-board".into();
    let objective = || "points".into();
    let entry = || name.to_owned();
    let boss = || "service-boss".into();
    let style = |effects| BossStyle {
        progress: 0.75,
        color: BossColor::Blue,
        overlay: BossOverlay::Notched10,
        effects,
    };

    let services = instance.services_mut();
    assert!(matches!(
        services.show_action_bar(missing, action_bar()),
        Err(PluginError::NotFound)
    ));
    services
        .show_title(
            player,
            title(),
            subtitle(),
            Some(TitleTimes {
                fade_in: 5,
                stay: 60,
                fade_out: 10,
            }),
        )
        .unwrap();
    assert_eq!(
        service_packet(&mut client, 117).payload,
        [0, 0, 0, 5, 0, 0, 0, 60, 0, 0, 0, 10]
    );
    services.show_action_bar(player, action_bar()).unwrap();
    for (id, expected) in [(114, subtitle()), (116, title()), (89, action_bar())] {
        let packet = service_packet(&mut client, id);
        let tag = nbt::read_network(&packet.payload, nbt::Limits::default()).unwrap();
        assert_eq!(
            text::to_plain(&text::from_nbt(&tag).unwrap()),
            text::to_plain(&expected)
        );
    }
    services.clear_title(player).unwrap();
    assert_eq!(service_packet(&mut client, 14).payload, [0]);

    assert!(matches!(
        services.set_boss_bar_viewer(boss(), player, true),
        Err(PluginError::NotFound)
    ));
    assert!(matches!(
        services.update_boss_bar(
            boss(),
            title(),
            BossStyle {
                progress: f32::NAN,
                ..style(BossFlags::empty())
            }
        ),
        Err(PluginError::InvalidArgument(_))
    ));
    services
        .update_boss_bar(boss(), title(), style(BossFlags::DARKEN_SCREEN))
        .unwrap();
    services.set_boss_bar_viewer(boss(), player, true).unwrap();
    let add = service_packet(&mut client, BOSS_EVENT);
    assert_eq!(add.payload[16], 0);
    assert_eq!(add.payload.last(), Some(&1));
    for (flags, mask) in [
        (BossFlags::PLAY_BOSS_MUSIC, 2),
        (BossFlags::CREATE_WORLD_FOG, 4),
        (BossFlags::empty(), 0),
    ] {
        services
            .update_boss_bar(boss(), title(), style(flags))
            .unwrap();
        let update = service_packet(&mut client, BOSS_EVENT);
        assert_eq!(&update.payload[..16], &add.payload[..16]);
        assert_eq!(&update.payload[16..], &[5, mask]);
    }
    services.remove_boss_bar(boss()).unwrap();
    assert_eq!(&service_packet(&mut client, BOSS_EVENT).payload[16..], &[1]);

    assert!(matches!(
        services.get_score(board(), objective(), entry()),
        Err(PluginError::NotFound)
    ));
    assert!(matches!(
        services.get_score(board(), String::new(), entry()),
        Err(PluginError::InvalidArgument(_))
    ));
    assert!(matches!(
        services.set_objective(board(), String::new(), title()),
        Err(PluginError::InvalidArgument(_))
    ));
    abi::scoreboard::Host::assign(instance.backend_mut(), player, board()).unwrap();
    let services = instance.services_mut();
    services
        .set_objective(board(), objective(), title())
        .unwrap();
    service_packet(&mut client, 108);
    services
        .set_display_slot(board(), objective(), DisplaySlot::Sidebar)
        .unwrap();
    assert_eq!(service_packet(&mut client, 100).payload[0], 1);
    assert_eq!(
        services.get_score(board(), objective(), entry()).unwrap(),
        None
    );
    services
        .set_score(board(), objective(), entry(), 42)
        .unwrap();
    let score = service_packet(&mut client, 112);
    assert!(score.payload.ends_with(&[42, 0, 0]));
    assert_eq!(
        services.get_score(board(), objective(), entry()).unwrap(),
        Some(42)
    );
    services.reset_score(board(), objective(), entry()).unwrap();
    service_packet(&mut client, 80);
    assert_eq!(
        services.get_score(board(), objective(), entry()).unwrap(),
        None
    );

    assert!(matches!(
        services.inventory_view(u64::MAX),
        Err(PluginError::NotFound)
    ));
    assert!(matches!(
        services.open_menu(player, title(), 0, vec![]),
        Err(PluginError::InvalidArgument(_))
    ));
    assert!(matches!(
        services.open_menu(player, title(), 1, vec![]),
        Err(PluginError::RegionNotOwned)
    ));
    let entity = server.player_entities().get(profile.id).unwrap();
    let deny = AtomicBool::new(true);
    instance
        .backend_mut()
        .menus
        .set_dispatcher(Arc::new(move |kind, _| {
            kind == EventKind::InventoryOpen && deny.swap(false, Ordering::Relaxed)
        }));
    let (send, recv) = mpsc::channel();
    let mut pending = Some(instance);
    assert!(entity.execute(
        1,
        move |_| {
            let mut instance = pending.take().unwrap();
            let services = instance.services_mut();
            assert!(matches!(
                services.open_menu(player, title(), 1, vec![]),
                Err(PluginError::PermissionDenied)
            ));
            let stack = live_imports::item_snapshot(&Item::new("stone", 3).unwrap());
            assert!(matches!(
                services.open_menu(player, title(), 1, vec![(9, stack.clone())]),
                Err(PluginError::OutOfBounds)
            ));
            let handle = services
                .open_menu(player, title(), 1, vec![(0, stack.clone())])
                .unwrap();
            let view = services.inventory_view(handle).unwrap();
            assert_eq!(
                (view.id, view.size, view.viewers),
                (handle, 9, vec![player])
            );
            let slots = services.inventory_slots(handle, 0, 2).unwrap();
            assert_eq!(slots[0].as_ref().unwrap().count, 3);
            assert!(slots[1].is_none());
            assert!(matches!(
                services.inventory_slots(handle, 8, 2),
                Err(PluginError::OutOfBounds)
            ));
            assert!(matches!(
                services.set_inventory_slot(handle, 9, None),
                Err(PluginError::OutOfBounds)
            ));
            services.set_inventory_slot(handle, 1, Some(stack)).unwrap();
            assert_eq!(
                services.inventory_slots(handle, 1, 1).unwrap()[0]
                    .as_ref()
                    .unwrap()
                    .material
                    .key,
                "stone"
            );
            send.send((instance, handle))
                .unwrap_or_else(|_| panic!("inventory service test ended early"));
        },
        None
    ));
    let (mut instance, handle) = recv
        .recv_timeout(Duration::from_secs(15))
        .map_err(io::Error::other)?;
    service_packet(&mut client, 60);
    let (send, recv) = mpsc::channel();
    let mut pending = Some(instance);
    assert!(entity.execute(
        1,
        move |_| {
            let mut instance = pending.take().unwrap();
            instance.services_mut().close_menu(player).unwrap();
            send.send(instance)
                .unwrap_or_else(|_| panic!("inventory service test ended early"));
        },
        None
    ));
    instance = recv
        .recv_timeout(Duration::from_secs(15))
        .map_err(io::Error::other)?;
    service_packet(&mut client, 17);
    assert!(matches!(
        instance.services_mut().inventory_view(handle),
        Err(PluginError::NotFound)
    ));
    drop(instance);
    drop(client);
    server.shutdown()
}

#[test]
fn component_region_requests_use_live_chunk_ownership_and_state() -> io::Result<()> {
    use rustolia_plugin_api::{
        region::RegionTickSnapshot,
        wire::{Request, decode},
    };
    use rustolia_wasm_host::extension::ExtendedBackend;

    let root = tempfile::tempdir()?;
    let server = LocalServer::start(root.path().join("world"), 0, Arc::new(registry()?))?;
    let mut backend = backend(&server)?;
    let access = server.world_access();
    let world = LiveServer::world_id(&access);
    let pos = ChunkPos::new(-12, 13);
    let owns = move || Request::OwnsRegion(world, pos.x, pos.z, 0);
    let generated = move || Request::ChunkGenerated(world, pos.x, pos.z);
    let region = move || Request::RegionAt(world, pos.x, pos.z);
    assert!(!decode::<bool>(&backend.extension(owns()).unwrap()).unwrap());
    assert!(!decode::<bool>(&backend.extension(generated()).unwrap()).unwrap());
    assert!(
        decode::<Option<RegionTickSnapshot>>(&backend.extension(region()).unwrap())
            .unwrap()
            .is_none()
    );
    let (send, receive) = mpsc::channel();
    access.load_chunk_async(pos, true, true, move |loaded| {
        assert!(loaded);
        let output = |backend: &mut Backend, request| backend.extension(request).unwrap();
        assert!(decode::<bool>(&output(&mut backend, owns())).unwrap());
        assert!(decode::<bool>(&output(&mut backend, generated())).unwrap());
        let region = decode::<Option<RegionTickSnapshot>>(&output(&mut backend, region()))
            .unwrap()
            .unwrap();
        assert_eq!(region.world, world);
        assert!(region.chunk_count > 0);
        send.send(()).unwrap();
    })?;
    receive
        .recv_timeout(Duration::from_secs(15))
        .map_err(io::Error::other)?;
    server.shutdown()
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn native_and_component_pdc_share_the_live_entity_and_chunk_stores() -> io::Result<()> {
    use rustolia_plugin_api::{
        PluginContext, RustoliaPlugin,
        pdc::{NamespacedKey as NativeKey, PdcTarget, Value},
        world::Vector3,
    };

    struct Probe(mpsc::Sender<PluginContext>);
    impl RustoliaPlugin for Probe {
        fn metadata(&self) -> rustolia_plugin_api::PluginMeta {
            rustolia_plugin_api::PluginMeta {
                name: "Persistent data probe".into(),
                folia_supported: true,
                ..Default::default()
            }
        }

        fn on_enable(&mut self, context: &PluginContext) -> rustolia_plugin_api::Result {
            self.0
                .send(context.clone())
                .map_err(|error| error.to_string())
        }
    }

    let root = tempfile::tempdir()?;
    let (context, receive) = mpsc::channel();
    let (local, finalize) = LocalServer::with_native_rust_plugins(
        root.path(),
        0,
        Arc::new(registry()?),
        PlaySettings::default(),
        vec![Box::new(Probe(context))],
    )?;
    let ctx = receive.try_recv().map_err(io::Error::other)?;
    let mut backend = backend(&local)?;
    let access = local.world_access();
    let world = LiveServer::world_id(&access);
    let pos = ChunkPos::new(-1, 1);
    let chunk = PdcTarget::Chunk(world, pos.x, pos.z);
    let key = NativeKey::new("test", "value").map_err(io::Error::other)?;
    assert!(ctx.pdc_set(&chunk, &key, Value::Int(1)).is_err());
    assert!(matches!(
        abi::pdc::Host::chunk(&mut backend, world, pos.x, pos.z),
        Err(Error::WrongRegion)
    ));

    let (send, receive) = mpsc::channel();
    access.load_chunk_async(pos, true, true, move |loaded| {
        let mut run = || -> rustolia_plugin_api::Result {
            assert!(loaded);
            let at = Vector3::new(-1.5, 72., 17.5);
            let mob = ctx
                .world(world)
                .spawn_entity(at, &NativeKey::new("minecraft", "pig")?)?;
            let entity = PdcTarget::Entity(mob);
            let snapshot = PdcTarget::Container(ctx.inspect_entity(mob)?.pdc);
            let missing = PdcTarget::Entity((0, 0));
            assert!(ctx.pdc_keys(&missing).is_err());
            assert!(!ctx.pdc_has(&entity, &key)?);
            ctx.pdc_set(&entity, &key, Value::Long(23))?;
            assert_eq!(ctx.pdc_get(&snapshot, &key)?, Some(Value::Long(23)));
            assert_eq!(ctx.pdc_keys(&entity)?, [key.clone()]);
            ctx.pdc_remove(&snapshot, &key)?;
            assert!(!ctx.pdc_has(&entity, &key)?);

            let handle = abi::pdc::Host::chunk(&mut backend, world, pos.x, pos.z)
                .map_err(|e| format!("{e:?}"))?;
            let abi_key = NamespacedKey {
                namespace: key.namespace.clone(),
                key: key.key.clone(),
            };
            ctx.pdc_set(&chunk, &key, Value::Int(42))?;
            assert!(matches!(
                abi::pdc::Host::get(&mut backend, handle, abi_key.clone()),
                Ok(Some(abi::pdc::Value::Int(42)))
            ));
            assert_eq!(ctx.pdc_keys(&chunk)?, [key.clone()]);
            assert!(abi::pdc::Host::remove(&mut backend, handle, abi_key).is_ok());
            assert_eq!(ctx.pdc_get(&chunk, &key)?, None);
            assert!(ctx.pdc_keys(&chunk)?.is_empty());

            ctx.pdc_set(&snapshot, &key, Value::Long(23))?;
            ctx.pdc_set(&chunk, &key, Value::Int(42))?;
            Ok(())
        };
        send.send(run()).unwrap();
    })?;
    receive
        .recv_timeout(Duration::from_secs(20))
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?;
    local.shutdown_with(finalize)?;

    use crate::{
        nbt::{self, Tag},
        storage::{Compression, RegionFile},
    };
    let chunk = RegionFile::open(root.path(), pos.into())?
        .read_chunk(pos)?
        .expect("saved chunk")
        .into_nbt();
    assert!(matches!(
        chunk.get("ChunkBukkitValues"),
        Some(Tag::Compound(data)) if data.get("test:value") == Some(&Tag::Int(42))
    ));
    let bytes = Compression::Gzip.decode(
        &fs::read(root.path().join("rustolia.mobs.dat"))?,
        2 * 1024 * 1024,
    )?;
    let mobs = nbt::read_file(&bytes, Default::default()).map_err(io::Error::other)?;
    let Some(Tag::List(entities)) = mobs.get("Entities") else {
        panic!("missing saved entities");
    };
    assert!(entities.iter().any(|entity| {
        matches!(entity, Tag::Compound(fields) if matches!(
            fields.get("BukkitValues"),
            Some(Tag::Compound(data)) if data.get("test:value") == Some(&Tag::Long(23))
        ))
    }));
    Ok(())
}

#[test]
fn component_management_requests_reach_live_settings_and_reject_stale_players() -> io::Result<()> {
    use rustolia_plugin_api::wire::{self, Request};
    use rustolia_wasm_host::extension::ExtendedBackend;

    let root = tempfile::tempdir()?;
    fs::write(root.path().join("bukkit.yml"), "settings: {}\n")?;
    let mut backend = backend_for(LiveServer {
        unload: None,
        players: PlayerEntities::empty(),
        snapshots: Arc::new(Vec::new),
        worlds: Vec::new(),
        operators: None,
        registry: crate::registry::terrain_registry(&[]),
        manager: OnceLock::new(),
    });
    backend.configure(root.path());

    let round_trip =
        |backend: &mut Backend, request| backend.extension(wire::decode(&wire::encode(&request)?)?);
    let config = round_trip(&mut backend, Request::BukkitConfig).unwrap();
    assert_eq!(wire::decode::<String>(&config).unwrap(), "settings: {}\n");
    assert!(round_trip(&mut backend, Request::PaperConfig).is_err());

    round_trip(&mut backend, Request::SetIdleTimeout(9)).unwrap();
    assert!(round_trip(&mut backend, Request::SetIdleTimeout(u32::MAX)).is_err());
    let idle = round_trip(&mut backend, Request::IdleTimeout).unwrap();
    assert_eq!(wire::decode::<u32>(&idle).unwrap(), 9);

    assert!(round_trip(&mut backend, Request::ItemOnCursor((1, 2))).is_err());
    assert!(round_trip(&mut backend, Request::OpenMerchant((1, 2), (3, 4), true)).is_err());
    assert!(round_trip(&mut backend, Request::EnterShutdownRegion((5, 6), -2, 3)).is_err());
    Ok(())
}

#[test]
fn component_world_unload_reports_retirement_and_primary_rejection() -> io::Result<()> {
    use crate::{level::BuiltinDimension, play::{DedicatedWorld, PlaySettings}, properties::ServerProperties};
    use rustolia_plugin_api::{region::WorldUnloadResult, wire::{self, Request}};
    use rustolia_wasm_host::extension::ExtendedBackend;

    let root = tempfile::tempdir()?;
    fs::write(root.path().join("bukkit.yml"), "settings: {allow-end: false}\n")?;
    let properties = ServerProperties::from_bytes(
        b"level-type=minecraft:flat\nlevel-seed=42\nonline-mode=false\nserver-port=0\nserver-ip=127.0.0.1\ngenerate-structures=false\n",
    )?;
    let server = LocalServer::with_properties(
        DedicatedWorld::resolve(root.path(), &properties)?,
        Arc::new(registry()?),
        PlaySettings::default(),
    )?;
    let mut backend = backend(&server)?;
    let nether = server.dimension_access(BuiltinDimension::Nether).unwrap();
    let live = Arc::get_mut(&mut backend.live).unwrap();
    live.worlds.push(LiveWorld {
        name: "nether".into(),
        access: nether.clone(),
        rules: server.game_rule_access_for(BuiltinDimension::Nether).unwrap(),
        border: Box::new(|_| None),
    });
    for (id, expected) in [
        (LiveServer::world_id(&server.world_access()), WorldUnloadResult::FailedUnsupported),
        (LiveServer::world_id(&nether), WorldUnloadResult::Success),
        (LiveServer::world_id(&nether), WorldUnloadResult::FailedNotFound),
    ] {
        let live = backend.live.clone();
        let (send, done) = mpsc::channel();
        server.world_access().scheduler().schedule_global(1, None, move |_, _| {
            let send = send.clone();
            live.unload_world(id, true, move |result| {
                send.send(result).unwrap();
            });
        }).map_err(|error| io::Error::other(format!("{error:?}")))?;
        assert_eq!(done.recv_timeout(Duration::from_secs(15)).map_err(io::Error::other)?, expected);
    }
    // A request from on_enable waits for the plugin's normal task activation.
    backend.enabled.store(false, Ordering::Release);
    let primary = LiveServer::world_id(&server.world_access());
    let request = Request::UnloadWorldAsync(primary, true, 12);
    let response = backend.extension(wire::decode(&wire::encode(&request).unwrap()).unwrap())
        .map_err(io::Error::other)?;
    wire::decode::<()>(&response).map_err(io::Error::other)?;
    assert!(matches!(
        backend.tasks.values().next(),
        Some(Task::PendingUnload { world, save: true, handler: 12 }) if *world == primary
    ));
    assert!(!nether.is_mounted());
    server.shutdown()
}
