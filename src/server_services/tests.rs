use super::{
    ServerInterface,
    chase::{ChaseClient, ChaseDimension, ChaseMessageError, ChaseServer, PlayerPosition},
    core::{ChainedJsonException, RemoteProperties, SuppressedExceptionCollector},
    eula::Eula,
    functions::{ServerFunctionLibrary, ServerFunctionManager, TICK_FUNCTION_TAG},
    notifications::{
        EmptyNotificationService, Notification, NotificationManager, NotificationService,
        ServerActivityMonitor,
    },
    permissions::{
        LevelBasedPermissionSet, Permission, PermissionCheck, PermissionLevel, PermissionSet,
        Permissions,
    },
    players::{CachedUserNameToIdResolver, NameAndId, OldUsersConverter, UserCacheConfig},
    query_gs4::{PluginInformation, QueryProtocol, QueryResponse, QueryThreadGs4, QueryType},
    rcon::{
        AUTH, AUTH_RESPONSE, EXEC_COMMAND, RESPONSE_VALUE, RconClient, RconConsoleSource,
        RconPacket, RconThread,
    },
    world::RegistryLayer,
};
use crate::{
    command_args::{Reader, SyntaxError},
    command_exec::{
        core::CommandResultCallback,
        execution::{ExecutionContext, TraceCallbacks},
        tasks::{ContextChain, Executable, ExecutionSource},
    },
    packs::{
        PackLocationInfo, PackType, PathPackResources, repository::PackSource,
        resources::MultiPackResourceManager,
    },
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, BufRead, BufReader, Cursor, Write},
    net::{SocketAddr, TcpListener, TcpStream, UdpSocket},
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant, UNIX_EPOCH},
};
use tempfile::tempdir;

fn request(id: i32, kind: i32, body: &str) -> RconPacket {
    RconPacket {
        id,
        kind,
        body: body.as_bytes().to_vec(),
    }
}

#[test]
fn rcon_framing_authentication_and_response_chunks() {
    let packet = request(1, AUTH, "pw");
    let wire = b"\x0c\0\0\0\x01\0\0\0\x03\0\0\0pw\0\0";
    assert_eq!(packet.encode().unwrap(), wire);
    assert_eq!(
        RconPacket::read_from(&mut wire.as_slice(), 1460).unwrap(),
        Some(packet)
    );
    let mut invalid = wire.to_vec();
    invalid[15] = 1;
    assert!(RconPacket::read_from(&mut invalid.as_slice(), 1460).is_err());
    assert!(RconPacket::read_from(&mut &wire[..10], 1460).is_err());

    let mut client = RconClient::new("pw");
    assert_eq!(
        client.handle(request(4, EXEC_COMMAND, "stop"), |_| panic!()),
        [request(-1, AUTH_RESPONSE, "")]
    );
    assert_eq!(
        client.handle(request(5, AUTH, "bad"), |_| panic!()),
        [request(-1, AUTH_RESPONSE, "")]
    );
    assert_eq!(
        client.handle(request(6, AUTH, "pw"), |_| panic!()),
        [request(6, AUTH_RESPONSE, "")]
    );
    let output = "a".repeat(4095) + "💎" + &"b".repeat(4100);
    let reply = client.handle(request(7, EXEC_COMMAND, "list"), |command| {
        assert_eq!(command, "list");
        Ok(output.clone())
    });
    assert_eq!(
        reply.iter().map(|p| p.body.len()).collect::<Vec<_>>(),
        [4095, 4096, 8]
    );
    assert!(
        reply
            .iter()
            .all(|p| p.id == 7 && p.kind == RESPONSE_VALUE && std::str::from_utf8(&p.body).is_ok())
    );
    assert_eq!(
        reply.into_iter().flat_map(|p| p.body).collect::<Vec<_>>(),
        output.as_bytes()
    );
    assert_eq!(
        client.handle(request(8, EXEC_COMMAND, "list"), |_| Ok(String::new())),
        [request(8, RESPONSE_VALUE, "")]
    );
    assert_eq!(
        client.handle(request(9, EXEC_COMMAND, "broken"), |_| Err("failed".into())),
        [request(
            9,
            RESPONSE_VALUE,
            "Error executing: broken (failed)"
        )]
    );
    assert_eq!(
        client.handle(request(10, -2, ""), |_| panic!()),
        [request(10, RESPONSE_VALUE, "Unknown request fffffffe")]
    );
    assert_eq!(
        client.handle(request(11, AUTH, ""), |_| panic!()),
        [request(-1, AUTH_RESPONSE, "")]
    );
    assert!(!client.authenticated());
}

#[derive(Default)]
struct TestServer;
impl ServerInterface for TestServer {
    fn remote_properties(&self) -> RemoteProperties {
        RemoteProperties::default()
    }
    fn server_ip(&self) -> &str {
        "127.0.0.1"
    }
    fn server_port(&self) -> u16 {
        25565
    }
    fn server_name(&self) -> &str {
        "Canvas"
    }
    fn level_id_name(&self) -> &str {
        "world"
    }
    fn server_version(&self) -> &str {
        "26.3"
    }
    fn max_players(&self) -> i32 {
        20
    }
    fn player_names(&self) -> Vec<String> {
        vec!["Steve".into()]
    }
    fn run_command(&self, command: &str) -> Result<String, String> {
        Ok(command.to_owned())
    }
    fn run_rcon_command(
        &self,
        source: &mut RconConsoleSource,
        command: &str,
    ) -> Result<String, String> {
        source.send_message(command);
        source.send_message(" ran");
        Ok(source.response().to_owned())
    }
}

#[test]
fn rcon_socket_handles_split_and_coalesced_frames() {
    let mut server = RconThread::start(
        TcpListener::bind("127.0.0.1:0").unwrap(),
        Arc::new(TestServer),
        "pw",
    )
    .unwrap();
    let mut stream = TcpStream::connect(server.address()).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut data = request(17, AUTH, "pw").encode().unwrap();
    data.extend(request(18, EXEC_COMMAND, "first").encode().unwrap());
    data.extend(request(19, EXEC_COMMAND, "second").encode().unwrap());
    stream.write_all(&data[..3]).unwrap();
    stream.write_all(&data[3..]).unwrap();
    for expected in [
        request(17, AUTH_RESPONSE, ""),
        request(18, RESPONSE_VALUE, "first ran"),
        request(19, RESPONSE_VALUE, "second ran"),
    ] {
        assert_eq!(
            RconPacket::read_from(&mut stream, 1460).unwrap(),
            Some(expected)
        );
    }
    server.stop().unwrap();
}

fn query_response() -> QueryResponse {
    QueryResponse {
        motd: "Canvas".into(),
        map: "world".into(),
        current_players: 1,
        max_players: 20,
        port: 25565,
        hostname: "127.0.0.1".into(),
        game_version: "26.3".into(),
        server_version: "Canvas on Bukkit".into(),
        plugins: vec![PluginInformation {
            name: "Sample".into(),
            version: Some("1;2".into()),
        }],
        players: vec!["Alex".into()],
    }
}

fn challenge(
    protocol: &mut QueryProtocol,
    peer: SocketAddr,
    time: Instant,
    ident: &[u8],
) -> Vec<u8> {
    let mut handshake = vec![0xfe, 0xfd, 9];
    handshake.extend_from_slice(ident);
    let reply = protocol
        .process(&handshake, peer, time, |_, _| panic!())
        .unwrap()
        .unwrap();
    assert_eq!(&reply[..5], &[b"\t", ident].concat());
    assert_eq!(reply.last(), Some(&0));
    let number: i32 = std::str::from_utf8(&reply[5..reply.len() - 1])
        .unwrap()
        .parse()
        .unwrap();
    assert!((0..1 << 24).contains(&number));
    let mut stats = vec![0xfe, 0xfd, 0, 0, 0, 0, 0];
    stats.extend_from_slice(&number.to_be_bytes());
    stats
}

#[test]
fn gs4_wire_challenge_basic_full_cache_and_expiry() {
    let now = Instant::now();
    let first = "127.0.0.1:1111".parse().unwrap();
    let second = "127.0.0.1:2222".parse().unwrap();
    let mut query = QueryProtocol::default();
    assert!(
        query
            .process(b"\xfe\xfd\t", first, now, |_, _| panic!())
            .unwrap()
            .is_none()
    );
    let mut stats = challenge(&mut query, first, now, b"test");
    assert!(
        query
            .process(&stats, second, now, |_, _| panic!())
            .unwrap()
            .is_none()
    );
    stats[7] ^= 1;
    assert!(
        query
            .process(&stats, first, now, |_, _| panic!())
            .unwrap()
            .is_none()
    );
    stats[7] ^= 1;
    let basic = query
        .process(&stats, first, now, |kind, _| {
            assert_eq!(kind, QueryType::Basic);
            query_response()
        })
        .unwrap()
        .unwrap();
    assert_eq!(
        basic,
        b"\0testCanvas\0SMP\0world\x001\x0020\0\xdd\x63127.0.0.1\0"
    );
    stats.extend([0; 4]);
    let full = query
        .process(&stats, first, now, |kind, _| {
            assert_eq!(kind, QueryType::Full);
            query_response()
        })
        .unwrap()
        .unwrap();
    assert_eq!(
        full,
        [
            &b"\0testsplitnum\0\x80\0hostname\0Canvas\0gametype\0SMP\0game_id\0MINECRAFT\0"[..],
            b"version\x0026.3\0plugins\0Canvas on Bukkit: Sample 1,2\0map\0world\0",
            b"numplayers\x001\0maxplayers\x0020\0hostport\x0025565\0hostip\x00127.0.0.1\0",
            b"\0\x01player_\0\0Alex\0\0"
        ]
        .concat()
    );
    let mut second_stats = challenge(&mut query, second, now, b"next");
    second_stats.extend([0; 4]);
    let cached = query
        .process(
            &second_stats,
            second,
            now + Duration::from_secs(4),
            |_, _| panic!(),
        )
        .unwrap()
        .unwrap();
    assert_eq!(&cached[1..5], b"next");
    assert_eq!(&cached[5..], &full[5..]);
    let refreshed = query
        .process(&stats, first, now + Duration::from_secs(5), |_, _| {
            QueryResponse {
                motd: "Refreshed".into(),
                ..query_response()
            }
        })
        .unwrap()
        .unwrap();
    assert_ne!(refreshed, full);
    assert!(
        query
            .process(
                &stats,
                first,
                now + Duration::from_secs(30),
                |_, _| panic!()
            )
            .unwrap()
            .is_none()
    );
}

#[test]
fn permissions_registry_codecs_and_union_match_canvas() {
    let owner = PermissionSet::Level(LevelBasedPermissionSet::OWNER);
    let mod_set = PermissionSet::Level(LevelBasedPermissionSet::MODERATOR);
    let always: PermissionCheck = serde_json::from_value(json!({"type":"always_pass"})).unwrap();
    assert!(always.check(&PermissionSet::None));
    assert_eq!(
        serde_json::to_value(always).unwrap(),
        json!({"type":"minecraft:always_pass"})
    );
    let selector: Permission =
        serde_json::from_value(json!({"type":"atom","id":"commands/entity_selectors"})).unwrap();
    assert_eq!(
        serde_json::to_value(&selector).unwrap(),
        json!(Permissions::COMMANDS_ENTITY_SELECTORS)
    );
    assert_eq!(
        Permission::decode_full(selector.encode_full()).unwrap(),
        selector
    );
    assert!(owner.has_permission(&selector));
    assert!(!mod_set.has_permission(&selector));
    let gamemaster: PermissionCheck = serde_json::from_value(
        json!({"type":"require","permission":{"type":"command_level","level":"gamemasters"}}),
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(&gamemaster).unwrap(),
        json!({"type":"minecraft:require","permission":{"type":"minecraft:command_level","level":"gamemasters"}})
    );
    assert!(gamemaster.check(&owner));
    assert!(!gamemaster.check(&owner.clone().union(mod_set)));
    let arbitrary = PermissionSet::Predicate(Arc::new(move |permission| permission == &selector));
    let composite = PermissionSet::None
        .union(arbitrary.clone())
        .union(PermissionSet::None.union(arbitrary));
    assert!(matches!(&composite, PermissionSet::Union(union) if union.sets().len() == 2));
    assert_eq!(PermissionLevel::by_id(100), PermissionLevel::Owners);
    assert!(
        serde_json::from_value::<PermissionCheck>(
            json!({"type":"foreign:require","permission":"chat/send_messages"})
        )
        .is_err()
    );
    assert!(
        serde_json::from_value::<Permission>(json!({"type":"command_level","level":2})).is_err()
    );
}

struct Signal(usize, Arc<Mutex<Vec<usize>>>);
impl NotificationService for Signal {
    fn notify(&self, event: Notification<'_>) {
        if matches!(event, Notification::ServerActivityOccurred) {
            self.1.lock().unwrap().push(self.0);
        }
    }
}

#[test]
fn activity_monitor_fans_out_in_registration_order_and_drops_throttled_activity() {
    let manager = Arc::new(NotificationManager::default());
    let server: Arc<dyn ServerInterface> = Arc::new(TestServer);
    assert!(manager.server().is_none());
    manager.set_server(&server).unwrap();
    assert!(Arc::ptr_eq(&manager.server().unwrap(), &server));
    assert!(manager.set_server(&server).is_err());
    let events = Arc::new(Mutex::new(Vec::new()));
    manager.register_service(Arc::new(Signal(1, events.clone())));
    manager.register_service(Arc::new(EmptyNotificationService));
    manager.register_service(Arc::new(Signal(2, events.clone())));
    let monitor = ServerActivityMonitor::new(manager, 10);
    let start = Instant::now();
    assert!(monitor.report_login_activity_at(start));
    assert!(!monitor.report_login_activity_at(start + Duration::from_secs(5)));
    monitor.tick();
    assert_eq!(*events.lock().unwrap(), [1, 2]);
    assert!(monitor.report_login_activity_at(start + Duration::from_secs(10)));
    assert_eq!(*events.lock().unwrap(), [1, 2, 1, 2]);
}

#[derive(Clone, Default)]
struct FunctionSource {
    events: Arc<Mutex<Vec<String>>>,
    callback: CommandResultCallback,
}

impl ExecutionSource for FunctionSource {
    fn callback(&self) -> CommandResultCallback {
        self.callback.clone()
    }
    fn with_callback(mut self, callback: CommandResultCallback) -> Self {
        self.callback = callback;
        self
    }
    fn handle_error(
        &self,
        error: &SyntaxError,
        _: bool,
        _: Option<&mut (dyn TraceCallbacks + 'static)>,
    ) {
        panic!("{error}");
    }
}

fn compiler(
    _: &FunctionSource,
    reader: &mut Reader<'_>,
) -> crate::command_args::Result<Option<ContextChain<FunctionSource>>> {
    let Some(text) = reader.remaining().strip_prefix("emit ") else {
        return Ok(None);
    };
    let text = text.to_owned();
    reader.reset(reader.input().len());
    Ok(Some(ContextChain::new(
        Vec::new(),
        Executable::Command(Arc::new(move |source: &FunctionSource| {
            source.events.lock().unwrap().push(text.clone());
            Ok(1)
        })),
    )))
}

fn write_file(root: &Path, relative: &str, data: &str) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

#[test]
fn server_functions_resolve_pack_tags_and_run_load_before_tick() {
    let low = tempdir().unwrap();
    let high = tempdir().unwrap();
    for (name, body) in [
        ("a", "emit a"),
        ("b", "emit old b"),
        ("c", "emit c"),
        ("bad", "invalid"),
    ] {
        write_file(
            low.path(),
            &format!("data/demo/function/{name}.mcfunction"),
            body,
        );
    }
    write_file(high.path(), "data/demo/function/b.mcfunction", "emit b");
    write_file(
        low.path(),
        "data/demo/tags/function/nested.json",
        r#"{"values":["demo:b","demo:b",{"id":"demo:missing","required":false}]}"#,
    );
    write_file(
        low.path(),
        "data/minecraft/tags/function/load.json",
        r##"{"values":["demo:a","#demo:nested"]}"##,
    );
    write_file(
        low.path(),
        "data/minecraft/tags/function/tick.json",
        r#"{"values":["demo:a"]}"#,
    );
    write_file(
        high.path(),
        "data/minecraft/tags/function/tick.json",
        r##"{"replace":true,"values":["#demo:nested","demo:c"]}"##,
    );
    write_file(
        low.path(),
        "data/demo/tags/function/broken.json",
        r#"{"values":["demo:bad"]}"#,
    );
    let pack = |id: &str, path: &Path| -> crate::packs::PackHandle {
        Arc::new(PathPackResources::new(
            PackLocationInfo {
                id: id.into(),
                title: json!(id),
                source: PackSource::Default,
                known_pack_info: None,
            },
            path.to_path_buf(),
        ))
    };
    let resources = MultiPackResourceManager::new(
        PackType::ServerData,
        vec![pack("low", low.path()), pack("high", high.path())],
    );
    let mut library = ServerFunctionLibrary::default();
    let source = FunctionSource::default();
    let diagnostics = library.reload(&resources, &compiler, &source).unwrap();
    assert_eq!(diagnostics.len(), 2);
    assert!(library.tag(&"demo:broken".parse().unwrap()).is_empty());
    assert_eq!(
        library
            .tag(&TICK_FUNCTION_TAG.parse().unwrap())
            .iter()
            .map(|f| f.id())
            .collect::<Vec<_>>(),
        ["demo:b", "demo:c"]
    );
    let library = Arc::new(library);
    let mut manager = ServerFunctionManager::new(library.clone());
    let sender = |level: LevelBasedPermissionSet, suppressed: bool| {
        assert_eq!(level, LevelBasedPermissionSet::GAMEMASTER);
        assert!(suppressed);
        (source.clone(), ExecutionContext::new(100, 10))
    };
    manager.tick(false, &compiler, sender);
    assert!(source.events.lock().unwrap().is_empty());
    manager.tick(true, &compiler, sender);
    manager.tick(true, &compiler, sender);
    assert_eq!(
        *source.events.lock().unwrap(),
        ["a", "b", "b", "c", "b", "c"]
    );
    manager.replace_library(library);
    manager.tick(true, &compiler, sender);
    assert_eq!(&source.events.lock().unwrap()[6..], ["a", "b", "b", "c"]);
}

#[test]
fn eula_reads_java_properties_and_defaults_missing_or_invalid_files() {
    assert!(Eula::parse(b"!comment\r\n eul\\u0061 : tr\\\r\n  Ue\r\n").unwrap());
    assert!(!Eula::parse(b"eula=true\neula=true \n").unwrap());
    assert!(!Eula::parse(b"\\\n#eula=true").unwrap());
    assert!(Eula::parse(b"unknown=\\u0zz0\neula=true").is_err());
    let dir = tempdir().unwrap();
    let file = dir.path().join("eula.txt");
    assert!(Eula::load(&file, true, |_, _| panic!()).has_agreed());
    assert!(!file.exists());
    let mut warnings = 0;
    assert!(!Eula::load(&file, false, |_, _| warnings += 1).has_agreed());
    assert_eq!(warnings, 1);
    let defaults = fs::read_to_string(&file).unwrap();
    assert!(defaults.contains("https://aka.ms/MinecraftEULA"));
    assert!(defaults.ends_with("eula=false\n"));
    fs::write(&file, "eula=TRUE").unwrap();
    assert!(Eula::load(&file, false, |_, _| panic!()).has_agreed());
}

#[test]
fn chained_json_preserves_the_original_entry_across_filename_flushes() {
    let mut error =
        ChainedJsonException::for_exception(Box::new(io::Error::from(io::ErrorKind::NotFound)));
    error.prepend_json_key("index");
    error.prepend_json_key("items");
    assert_eq!(
        error.to_string(),
        "Invalid (Unknown file) items->index: File not found"
    );
    error.set_filename_and_flush("inner.json");
    error.prepend_json_key("source");
    error.set_filename_and_flush("outer.json");
    assert_eq!(
        error.to_string(),
        "Invalid inner.json items->index: File not found"
    );
    assert_eq!(error.entries()[1].to_string(), "outer.json source");
    assert_eq!(
        ChainedJsonException::for_exception(Box::new(error))
            .entries()
            .len(),
        3
    );
}

#[test]
fn profile_cache_persists_mru_calendar_month_and_uuid_modes() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("usercache.json");
    let repository = || Arc::new(|_: &str| Ok(None)) as Arc<dyn super::players::ProfileRepository>;
    let mut config = UserCacheConfig::new(&file);
    config.cap = 1;
    config.resolve_offline_users = false;
    let resolver = CachedUserNameToIdResolver::open(repository(), config).unwrap();
    let jan31 = UNIX_EPOCH + Duration::from_secs(1_706_702_400); // 2024-01-31 12:00 UTC
    let alex = NameAndId::create_offline("Alex");
    let steve = NameAndId::create_offline("Steve");
    resolver.add_at(alex.clone(), jan31).unwrap();
    resolver.add_at(steve.clone(), jan31).unwrap();
    assert_eq!(resolver.get_if_cached("aLeX"), Some(alex.clone()));
    resolver.save().unwrap();
    let content: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(
        content,
        json!([{"uuid":"36532b5e-c442-3dbb-a24c-c7e55d0f979a","name":"Alex","expiresOn":"2024-02-29 12:00:00 +0000"}])
    );
    let mut config = UserCacheConfig::new(&file);
    config.resolve_offline_users = false;
    let resolver = CachedUserNameToIdResolver::open(repository(), config).unwrap();
    let expires = jan31 + Duration::from_secs(29 * 86400);
    assert_eq!(
        resolver
            .get_at("ALEX", expires - Duration::from_secs(1))
            .unwrap(),
        Some(alex.clone())
    );
    assert_eq!(resolver.get_by_id(alex.id), Some(alex.clone()));
    assert_eq!(resolver.get_at("alex", expires).unwrap(), None);
    assert_eq!(resolver.get_by_id(alex.id), None);
    resolver.resolve_offline_users(true);
    assert_eq!(resolver.get_at("Steve", expires).unwrap(), Some(steve));
}

#[test]
fn old_users_converter_merges_lists_and_preserves_names_and_uuid() {
    let dir = tempdir().unwrap();
    let repository = Arc::new(|_: &str| Ok(None));
    let cache = CachedUserNameToIdResolver::open(
        repository.clone(),
        UserCacheConfig::new(dir.path().join("usercache.json")),
    )
    .unwrap();
    let converter = OldUsersConverter {
        directory: dir.path(),
        uses_authentication: false,
        proxy_online_mode: false,
        operator_level: PermissionLevel::Admins,
        profiles: repository.as_ref(),
        cache: &cache,
    };
    fs::write(dir.path().join("ops.txt"), "Steve\n").unwrap();
    assert!(!OldUsersConverter::are_old_userlists_removed(dir.path()));
    converter.convert_ops_list().unwrap();
    converter.convert_ops_list().unwrap();
    assert!(OldUsersConverter::are_old_userlists_removed(dir.path()));
    assert!(dir.path().join("ops.txt.converted").is_file());
    let result: Value =
        serde_json::from_slice(&fs::read(dir.path().join("ops.json")).unwrap()).unwrap();
    assert_eq!(result[0]["name"], "Steve");
    assert_eq!(result[0]["level"], 3);
    assert_eq!(result[0]["bypassesPlayerLimit"], false);
}

#[test]
fn chase_broadcasts_position_and_parses_canvas_commands() {
    let position = PlayerPosition {
        dimension: ChaseDimension::Nether,
        position: [-1.125, 64.0, 8.25],
        yaw: -90.0,
        pitch: 0.0,
    };
    assert_eq!(position.format(), "t n -1.13 64.00 8.25 -90.00 0.00\n");
    assert_eq!(
        ChaseClient::command_for_message(&position.format())
            .unwrap()
            .unwrap(),
        "execute in minecraft:the_nether run tp @s -1.130 64.000 8.250 -90.000 0.000"
    );
    assert_eq!(
        ChaseClient::command_for_message("t custom 1 2 3 4 5").unwrap(),
        None
    );
    assert_eq!(
        ChaseClient::command_for_message("h"),
        Err(ChaseMessageError::UnknownType("h".into()))
    );
    assert!(ChaseClient::command_for_message("t o 1 2").is_err());
    let mut server = ChaseServer::start(
        TcpListener::bind("127.0.0.1:0").unwrap(),
        Duration::from_millis(10),
        move || Some(position),
    )
    .unwrap();
    let socket = TcpStream::connect(server.address()).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut reader = BufReader::new(socket);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert_eq!(line, position.format());
    server.stop().unwrap();
}

#[test]
fn suppressed_errors_keep_eight_recent_entries_and_move_counts_to_front() {
    let collector = SuppressedExceptionCollector::default();
    assert_eq!(collector.dump_at(UNIX_EPOCH), "~~NONE~~");
    for i in 0..10 {
        collector.record(
            "startup",
            "IO",
            &format!("problem {i}"),
            UNIX_EPOCH + Duration::from_millis(i),
        );
    }
    collector.record(
        "tick",
        "Panic",
        "dispatch",
        UNIX_EPOCH + Duration::from_millis(11),
    );
    let report = collector.dump_at(UNIX_EPOCH + Duration::from_millis(20));
    assert!(!report.contains("problem 2"));
    assert!(report.contains("startup:IO: problem 3 (17ms ago)"));
    assert!(report.contains("tick:Panic: dispatch (9ms ago)"));
    assert!(report.ends_with("\t\tEntry counts:\n\t\t\ttick:Panic x 1\n\t\t\tstartup:IO x 10\n"));
}

#[test]
fn world_registry_replacement_truncates_later_layers() {
    let mut layers = RegistryLayer::create_registry_access("static");
    layers
        .replace_from(RegistryLayer::World, ["world", "dims", "reload"])
        .unwrap();
    assert_eq!(
        layers
            .access_for_loading(RegistryLayer::Dimensions)
            .copied()
            .collect::<Vec<_>>(),
        ["static", "world"]
    );
    assert!(
        layers
            .replace_from(RegistryLayer::Reloadable, ["new", "too many"])
            .is_err()
    );
    assert_eq!(layers.layer(RegistryLayer::Reloadable), Some(&"reload"));
    layers
        .replace_from(RegistryLayer::Dimensions, ["replacement"])
        .unwrap();
    assert_eq!(
        layers.composite_access().copied().collect::<Vec<_>>(),
        ["static", "world", "replacement"]
    );
}

#[test]
fn rcon_framer_distinguishes_eof_from_a_partial_header() {
    assert_eq!(
        RconPacket::read_from(&mut Cursor::new([]), 1460).unwrap(),
        None
    );
    assert_eq!(
        RconPacket::read_from(&mut Cursor::new([0]), 1460)
            .unwrap_err()
            .kind(),
        io::ErrorKind::UnexpectedEof
    );
}

#[test]
fn gs4_listener_serves_udp_datagrams() {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let mut server = QueryThreadGs4::start(socket, |_, _| query_response()).unwrap();
    let client = UdpSocket::bind("127.0.0.1:0").unwrap();
    client.connect(server.address()).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    client.send(b"\xfe\xfd\tPing").unwrap();
    let mut data = [0; 1460];
    let n = client.recv(&mut data).unwrap();
    assert_eq!(&data[..5], b"\tPing");
    let token = std::str::from_utf8(&data[5..n - 1])
        .unwrap()
        .parse::<i32>()
        .unwrap();
    let mut packet = b"\xfe\xfd\0Ping".to_vec();
    packet.extend(token.to_be_bytes());
    client.send(&packet).unwrap();
    let n = client.recv(&mut data).unwrap();
    assert_eq!(
        &data[..n],
        b"\0PingCanvas\0SMP\0world\x001\x0020\0\xdd\x63127.0.0.1\0"
    );
    server.stop().unwrap();
}
