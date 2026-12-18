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
    let access = server.world_access();
    let store = Arc::new(OnceLock::new());
    assert!(store.set(Weak::new()).is_ok());
    Ok(Backend {
        name: "owner-test".into(),
        live: Arc::new(LiveServer {
            players: server.player_entities(),
            snapshots: Arc::new(Vec::new),
            worlds: vec![LiveWorld {
                name: "world".into(),
                access,
                rules: server.game_rule_access(),
                border: Box::new(|_| None),
            }],
            operators: None,
            registry: registry()?,
            manager: OnceLock::new(),
        }),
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
    })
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
            "round".into(),
            plain(title.into()),
            progress,
            color,
            overlay,
        )
    };
    for progress in [-0.1, 1.1, f32::NAN, f32::INFINITY] {
        assert!(update("bad", progress, "blue", "progress").is_err());
    }
    assert!(update("bad", 0.0, "black", "progress").is_err());
    assert!(update("bad", 0.0, "blue", "notched_7").is_err());
    assert!(hud.display(&packets, "round", 1, true).is_err());
    update("start", 0.0, "blue", "progress").unwrap();
    hud.display(&packets, "round", 1, true).unwrap();
    hud.display(&packets, "round", 1, true).unwrap();
    update("finish", 1.0, "white", "notched_10").unwrap();
    assert_eq!(packets.0.take(), vec![(1, true); 4]);
    hud.display(&packets, "round", 1, false).unwrap();
    hud.display(&packets, "round", 1, false).unwrap();
    update("reset", 0.0, "pink", "progress").unwrap();
    hud.display(&packets, "round", 2, true).unwrap();
    hud.remove_bar(&packets, "round").unwrap();
    assert_eq!(packets.0.take(), vec![(1, true), (2, true), (2, true)]);
    assert!(hud.display(&packets, "round", 1, true).is_err());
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
    hud.edit(&packets, "game".into(), true, |board| {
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
    hud.assign(&packets, 7, "game".into()).unwrap();
    hud.assign(&packets, 7, "game".into()).unwrap();
    assert_eq!(packets.0.take(), vec![(7, false); 6]);
    hud.edit(&packets, "game".into(), false, |board| {
        board.score("wins".into(), "Alex".into(), None)
    })
    .unwrap();
    hud.edit(&packets, "game".into(), false, |board| board.clear("wins"))
        .unwrap();
    assert_eq!(packets.0.take(), vec![(7, false); 2]);
    assert!(
        hud.edit(&packets, "game".into(), false, |board| board.score(
            "wins".into(),
            "Alex".into(),
            Some(1)
        ))
        .is_err()
    );
    hud.assign(&packets, 8, "game".into()).unwrap();
    hud.assign(&packets, 7, "next".into()).unwrap();
    hud.remove_board(&packets, "game").unwrap();
    assert_eq!(packets.0.take(), vec![(8, false), (7, false), (8, false)]);
    assert!(hud.remove_board(&packets, "game").is_err());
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
    hud.edit(&sink, "round".into(), true, |board| {
        board.objective("wins".into(), plain("Wins".into()))?;
        board.slot("wins".into(), "sidebar")
    })
    .unwrap();
    assert!(matches!(
        hud.assign(&sink, 1, "round".into()),
        Err(Error::Unavailable(_))
    ));
    sink.0.set(1);
    hud.assign(&sink, 1, "round".into()).unwrap();
    assert_eq!(sink.0.get(), 0);
}
