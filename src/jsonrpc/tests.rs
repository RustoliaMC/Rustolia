use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
    mpsc,
};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::api::{PlayerDto, Schema};
use super::errors::RpcError;
use super::internalapi::{
    ConnectedPlayer, DisconnectCause, GlobalTask, MinecraftAllowListServiceImpl, MinecraftApi,
    MinecraftBanListServiceImpl, MinecraftExecutorServiceImpl, MinecraftGameRuleServiceImpl,
    MinecraftOperatorListServiceImpl, MinecraftPlayerListServiceImpl,
    MinecraftServerSettingsServiceImpl, MinecraftServerStateServiceImpl, PlayerEvent, Services,
};
use super::methods::{GameRuleUpdate, ServerVersion};
use super::registry::{IncomingRpcMethods, OutgoingRpcMethod, OutgoingRpcMethods};
use super::security::{Authentication, AuthenticationHandler, SecurityConfig, Unauthorized};
use super::websocket::{
    JsonToWebSocketEncoder, WebSocketError, WebSocketEvent, WebSocketToJsonCodec, accept_key,
    upgrade_response,
};
use super::{Connection, JsonRpcLogger, ManagementServer};

const TOKEN: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcd";
const ALICE: &str = "cdd39aae-a934-396b-a1aa-923d2aaf0e2b";
const BOB: &str = "9ce162d2-ff5b-30ee-828e-f73d26199634";
const ADDRESS: &str = "192.0.2.4";

fn player(id: &str, name: &str) -> PlayerDto {
    PlayerDto {
        id: Some(id.into()),
        name: Some(name.into()),
    }
}

fn logger() -> JsonRpcLogger {
    JsonRpcLogger::new(|_| {})
}

struct Fixture {
    api: Arc<MinecraftApi>,
    connection: Connection,
    players: Arc<MinecraftPlayerListServiceImpl>,
    scheduled: Arc<AtomicUsize>,
    actions: Arc<Mutex<Vec<&'static str>>>,
}

impl Fixture {
    fn new() -> Self {
        let players = Arc::new(MinecraftPlayerListServiceImpl::default());
        let (schedule, tasks) = mpsc::channel::<GlobalTask>();
        let global = thread::spawn(move || {
            for task in tasks {
                task();
            }
        })
        .thread()
        .id();
        let scheduled = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&scheduled);
        let executor = MinecraftExecutorServiceImpl::new(
            move || thread::current().id() == global,
            move |task| {
                count.fetch_add(1, Ordering::Relaxed);
                schedule.send(task).map_err(|_| RpcError::Disconnected)
            },
        );
        let actions = Arc::new(Mutex::new(Vec::new()));
        let (saves, stops, broadcasts) = (actions.clone(), actions.clone(), actions.clone());
        let state = Arc::new(MinecraftServerStateServiceImpl::new(
            move |suppress, flush, force, _| {
                assert!(suppress && flush && force);
                saves.lock().unwrap().push("save");
                true
            },
            move |wait, _| {
                assert!(!wait);
                stops.lock().unwrap().push("stop");
            },
            move |message, overlay, _| {
                assert_eq!(message.as_component(), Some(json!({"text": "hello"})));
                assert!(!overlay);
                broadcasts.lock().unwrap().push("broadcast");
            },
        ));
        state.set_ready(true);
        let api = Arc::new(MinecraftApi::new(
            Services {
                allow_list: Arc::new(MinecraftAllowListServiceImpl::default()),
                ban_list: Arc::new(MinecraftBanListServiceImpl::default()),
                player_list: players.clone(),
                game_rules: Arc::new(MinecraftGameRuleServiceImpl::default()),
                operators: Arc::new(MinecraftOperatorListServiceImpl::default()),
                settings: Arc::new(MinecraftServerSettingsServiceImpl::default()),
                server_state: state,
            },
            Arc::new(executor),
        ));
        api.set_initialized(true);
        let connection = Connection::new(api.clone(), logger());
        Self {
            api,
            connection,
            players,
            scheduled,
            actions,
        }
    }

    fn join(&self, profile: PlayerDto, address: &str) {
        self.players.join(ConnectedPlayer {
            profile,
            address: address.into(),
        });
    }

    fn call(&self, method: &str, params: Option<Value>) -> Value {
        let result = self.connection.dispatch_incoming_request(method, params);
        result.unwrap_or_else(|error| panic!("{method}: {error}"))
    }
}

#[test]
fn envelopes_batches_errors_and_global_dispatch() {
    let fixture = Fixture::new();
    let connection = &fixture.connection;
    let got = connection
        .handle_text(
            r#"[
        {"jsonrpc":"2.0","id":"a","method":"minecraft:players","params":[]},
        {"jsonrpc":"2.0","id":null,"method":"allowlist"},
        {"jsonrpc":"2.0","method":"minecraft:operators/clear"},
        {"jsonrpc":"2.0","id":3,"method":"minecraft:missing"},
        {"jsonrpc":"2.0","id":4,"method":"minecraft:players","params":{}},
        {"jsonrpc":"2.0","id":5,"method":"BAD"}
    ]"#,
        )
        .unwrap();
    assert_eq!(
        got,
        json!([
            {"jsonrpc":"2.0","id":"a","result":[]},
            {"jsonrpc":"2.0","id":null,"result":[]},
            {"jsonrpc":"2.0","id":3,"error":{"code":-32601,"message":"Method not found","data":"Method not found: minecraft:missing"}},
            {"jsonrpc":"2.0","id":4,"error":{"code":-32602,"message":"Invalid params","data":"Expected no params, or an empty array"}},
            {"jsonrpc":"2.0","id":5,"error":{"code":-32600,"message":"Invalid Request","data":"Failed to parse method value: BAD"}}
        ])
    );
    assert_eq!(fixture.scheduled.load(Ordering::Relaxed), 4);
    assert_eq!(connection.handle(json!([])), Some(json!([])));
    assert!(connection.handle_websocket_text("[{},15]").is_err());
    assert_eq!(
        connection.handle_text(" \n").unwrap()["error"]["code"],
        -32600
    );
    assert_eq!(
        connection.handle(json!([{"method":"players"}])),
        Some(json!([]))
    );
    assert_eq!(connection.handle(json!({"method":"missing"})), None);
    assert_eq!(
        connection.handle_text("{").unwrap()["error"]["code"],
        -32700
    );
    assert_eq!(
        connection.handle(json!(null)).unwrap()["error"]["code"],
        -32600
    );
    assert_eq!(
        connection
            .handle(json!({"id":true,"method":"players"}))
            .unwrap()["id"],
        Value::Null
    );
    assert_eq!(
        connection.handle(json!({"id":1,"method":{} })).unwrap()["error"]["code"],
        -32603
    );
    assert_eq!(
        connection
            .handle(json!({"id":1,"method":"players","result":0}))
            .unwrap()["error"]["code"],
        -32600
    );
    assert_eq!(
        connection
            .handle(json!({"id":1,"method":"serversettings/motd/set","params":{"wrong":"x"}}))
            .unwrap()["error"]["data"],
        "Params passed by-name, but expected param [message] does not exist"
    );
}

#[test]
fn pending_responses_remote_error_timeout_and_disconnect() {
    let fixture = Fixture::new();
    let connection = &fixture.connection;
    let rpc = OutgoingRpcMethod::request(
        "test:probe",
        "Probe",
        None,
        ("result", || Schema::of_type("string")),
        false,
    );
    let (request, reply) = connection.send_request(rpc, None).unwrap();
    assert_eq!(
        request,
        json!({"jsonrpc":"2.0","id":1,"method":"test:probe"})
    );
    assert!(
        connection
            .handle(json!({"jsonrpc":"2.0","id":1,"result":"ok"}))
            .is_none()
    );
    assert_eq!(reply.recv::<String>().unwrap(), "ok");

    let (_, reply) = connection.send_request(rpc, None).unwrap();
    let error = json!({"code":-32000,"message":"remote"});
    assert!(connection.handle(json!({"id":2,"error":error})).is_none());
    assert_eq!(
        reply.recv::<String>(),
        Err(RpcError::Remote {
            id: json!(2),
            error
        })
    );

    let (_, reply) = connection.send_request(rpc, None).unwrap();
    connection.tick(Instant::now() + Duration::from_secs(6));
    assert_eq!(
        reply.recv::<String>(),
        Err(RpcError::Timeout("test:probe".into()))
    );

    let (_, reply) = connection.send_request(rpc, None).unwrap();
    connection.disconnect();
    assert_eq!(reply.recv::<String>(), Err(RpcError::Disconnected));
}

#[test]
fn discovery_pre_initialization_and_wire_schema() {
    let fixture = Fixture::new();
    fixture.api.set_initialized(false);
    assert_eq!(
        fixture
            .connection
            .handle(json!({"method":"minecraft:players","id":1}))
            .unwrap()["error"]["code"],
        -32600
    );
    let response = fixture
        .connection
        .handle(json!({"jsonrpc":"2.0","method":"rpc.discover","id":7}))
        .unwrap();
    assert_eq!(response["id"], 7);
    let schema = &response["result"];
    assert_eq!(schema["openrpc"], "1.3.2");
    assert_eq!(
        schema["info"],
        json!({"title":"Minecraft Server JSON-RPC","version":"3.1.0"})
    );
    assert_eq!(
        schema["components"]["schemas"].as_object().unwrap().len(),
        14
    );
    assert_eq!(
        schema["components"]["schemas"]["typed_game_rule"]["properties"]["type"],
        json!({"type":"string","enum":["integer","boolean"]})
    );
    assert_eq!(
        schema["components"]["schemas"]["typed_game_rule"]["properties"]["value"],
        json!({"type":["boolean","integer"]})
    );
    let methods = schema["methods"].as_array().unwrap();
    assert_eq!(methods.len(), 89);
    let names = methods
        .iter()
        .map(|method| method["name"].as_str().unwrap())
        .collect::<BTreeSet<_>>();
    assert_eq!(methods.len(), names.len());
    assert!(!names.contains("minecraft:rpc.discover"));
    assert_eq!(
        methods[0],
        json!({"name":"minecraft:allowlist","description":"Get the allowlist","params":[],"result":{"name":"allowlist","schema":{"type":"array","items":{"$ref":"#/components/schemas/player"}}}})
    );
    assert_eq!(
        methods.last().unwrap(),
        &json!({
            "name":"minecraft:notification/server/status",
            "description":"Server status heartbeat, including before the server has spun up",
            "params":[{"name":"status","schema":{"$ref":"#/components/schemas/server_state"},"required":true}]
        })
    );
    assert_eq!(fixture.scheduled.load(Ordering::Relaxed), 0);
    assert_eq!(IncomingRpcMethods::all().count(), 69);

    let reports = tempfile::tempdir().unwrap();
    super::dataprovider::JsonRpcApiSchema::write(reports.path()).unwrap();
    let report = std::fs::read(
        reports
            .path()
            .join(super::dataprovider::JsonRpcApiSchema::FILE_NAME),
    )
    .unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&report).unwrap(), *schema);
}

#[test]
fn allowlist_and_operator_methods() {
    let fixture = Fixture::new();
    let alice = player(ALICE, "Alice");
    let bob = player(BOB, "Bob");
    fixture.players.cache_profile(alice.clone());
    fixture.players.cache_profile(bob.clone());
    assert_eq!(
        fixture.call(
            "allowlist/add",
            Some(json!([[{"name":"ALICE"}, {"name":"unknown"}]]))
        ),
        json!([alice])
    );
    assert_eq!(
        fixture.call("allowlist/set", Some(json!({"players":[{"id":BOB}]}))),
        json!([bob])
    );
    assert_eq!(
        fixture.call("allowlist/remove", Some(json!({"remove":[{"name":"Bob"}]}))),
        json!([])
    );
    assert_eq!(fixture.call("allowlist/clear", None), json!([]));

    assert_eq!(
        fixture.call(
            "operators/add",
            Some(json!([[{"player":{"name":"Alice"},"permissionLevel":8}]]))
        ),
        json!([
            {"player":alice,"permissionLevel":4,"bypassesPlayerLimit":false}
        ])
    );
    assert_eq!(fixture.call("operators/set", Some(json!({"operators":[{"player":{"id":BOB},"permissionLevel":2,"bypassesPlayerLimit":true}]}))), json!([
        {"player":bob,"permissionLevel":2,"bypassesPlayerLimit":true}
    ]));
    assert_eq!(
        fixture.call("operators/remove", Some(json!([[{"id":BOB}]]))),
        json!([])
    );
    assert_eq!(fixture.call("operators/clear", None), json!([]));

    fixture.join(alice.clone(), ADDRESS);
    fixture.call("allowlist/add", Some(json!([[{"id":ALICE}]])));
    fixture.call(
        "serversettings/enforce_allowlist/set",
        Some(json!({"enforce":true})),
    );
    fixture.call("allowlist/remove", Some(json!([[{"id":ALICE}]])));
    assert!(
        matches!(fixture.players.take_events().as_slice(), [PlayerEvent::Disconnected(profile, _, DisconnectCause::Allowlist, _)] if *profile == alice)
    );
}

#[test]
fn user_and_ip_bans_resolve_profiles_dates_and_disconnections() {
    let fixture = Fixture::new();
    let alice = player(ALICE, "Alice");
    let bob = player(BOB, "Bob");
    fixture.join(alice.clone(), ADDRESS);

    let result = fixture.call("bans/add", Some(json!({"add":[{"player":{"name":"Alice"},"reason":"testing","expires":"2032-03-01T00:01:02.123456+01:00"}]})));
    assert_eq!(
        result,
        json!([{"player":alice,"reason":"testing","source":"Management server","expires":"2032-02-29T23:01:02.123Z"}])
    );
    assert!(matches!(
        fixture.players.take_events().as_slice(),
        [PlayerEvent::Disconnected(_, _, DisconnectCause::Banned, _)]
    ));
    assert_eq!(fixture.call("bans", None), result);
    assert_eq!(
        fixture.call("bans/remove", Some(json!([[{"id":ALICE}]]))),
        json!([])
    );
    assert_eq!(
        fixture.call(
            "bans/set",
            Some(json!([[{"player":{"id":ALICE},"source":"external"}]]))
        ),
        json!([{"player":alice,"source":"external"}])
    );
    assert_eq!(fixture.call("bans/clear", None), json!([]));
    assert!(matches!(
        fixture.connection.dispatch_incoming_request(
            "bans/add",
            Some(json!([[{"player":{"id":ALICE},"expires":"2031-02-29T00:00:00Z"}]]))
        ),
        Err(RpcError::InvalidParameter(_))
    ));

    fixture.join(bob, ADDRESS);
    let result = fixture.call(
        "ip_bans/add",
        Some(json!([[{"ip":"invalid","player":{"name":"Bob"}}]])),
    );
    assert_eq!(result, json!([{"ip":ADDRESS,"source":"Management server"}]));
    assert!(matches!(
        fixture.players.take_events().as_slice(),
        [PlayerEvent::Disconnected(
            _,
            _,
            DisconnectCause::IpBanned,
            _
        )]
    ));
    assert_eq!(fixture.call("ip_bans", None), result);
    assert_eq!(
        fixture.call("ip_bans/remove", Some(json!({"ip":[ADDRESS]}))),
        json!([])
    );
    assert_eq!(
        fixture.call(
            "ip_bans/set",
            Some(json!([[{"ip":"2001:db8::1"},{"ip":"localhost"}]]))
        ),
        json!([{"ip":"2001:db8::1","source":"Management server"}])
    );
    assert_eq!(fixture.call("ip_bans/clear", None), json!([]));
}

#[test]
fn player_server_state_and_messages() {
    let fixture = Fixture::new();
    let alice = player(ALICE, "Alice");
    fixture.join(alice.clone(), ADDRESS);
    assert_eq!(fixture.call("players", None), json!([alice]));
    assert_eq!(
        fixture.call("server/status", None),
        json!({"started":true,"players":[alice],"version":ServerVersion::CURRENT})
    );
    assert_eq!(
        fixture.call("server/save", Some(json!({"flush":true}))),
        true
    );
    assert_eq!(fixture.call("server/system_message", Some(json!([{
        "message":{"literal":"fallback","translatable":"key","translatableParams":["argument"]},
        "overlay":true,"receivingPlayers":[{"id":ALICE}]
    }]))), true);
    assert_eq!(
        fixture.call(
            "server/system_message",
            Some(json!([{"message":{"literal":"hello"},"overlay":false}]))
        ),
        true
    );
    assert_eq!(
        fixture.call(
            "server/system_message",
            Some(json!([{"message":{},"overlay":false}]))
        ),
        false
    );
    assert_eq!(
        fixture.call(
            "server/system_message",
            Some(json!([{"message":{"literal":"text"},"overlay":false,"receivingPlayers":[]}]))
        ),
        false
    );

    assert_eq!(
        fixture.call(
            "players/kick",
            Some(json!([[{"player":{"name":"Alice"}},{"player":{"name":"unknown"}}]]))
        ),
        json!([{"name":"Alice"}])
    );
    assert_eq!(fixture.call("players", None), json!([]));
    let events = fixture.players.take_events();
    assert!(
        matches!(&events[0], PlayerEvent::SystemMessage(profile, message, true) if *profile == alice && message.as_component() == Some(json!({"translate":"key","with":["argument"]})))
    );
    assert!(
        matches!(&events[1], PlayerEvent::Disconnected(_, message, DisconnectCause::Kicked, _) if message.translatable.as_deref() == Some("multiplayer.disconnect.kicked"))
    );

    assert_eq!(fixture.call("server/stop", None), true);
    assert_eq!(
        fixture.call("server/status", None),
        json!({"started":false,"version":ServerVersion::CURRENT})
    );
    assert_eq!(
        *fixture.actions.lock().unwrap(),
        ["save", "broadcast", "stop"]
    );
}

#[test]
fn settings_getters_setters_and_gamerules() {
    let fixture = Fixture::new();
    let cases = [
        ("autosave", json!(false)),
        ("enforce_allowlist", json!(true)),
        ("use_allowlist", json!(false)),
        ("max_players", json!(17)),
        ("pause_when_empty_seconds", json!(30)),
        ("player_idle_timeout", json!(15)),
        ("allow_flight", json!(true)),
        ("motd", json!("Hello")),
        ("spawn_protection_radius", json!(4)),
        ("force_game_mode", json!(true)),
        ("game_mode", json!("spectator")),
        ("view_distance", json!(9)),
        ("simulation_distance", json!(8)),
        ("accept_transfers", json!(true)),
        ("status_heartbeat_interval", json!(20)),
        ("operator_user_permission_level", json!(3)),
        ("hide_online_players", json!(true)),
        ("status_replies", json!(false)),
        ("entity_broadcast_range", json!(200)),
    ];
    for (setting, value) in cases {
        assert_eq!(
            fixture.call(
                &format!("serversettings/{setting}/set"),
                Some(json!([value]))
            ),
            value
        );
        assert_eq!(
            fixture.call(&format!("serversettings/{setting}"), None),
            value
        );
    }
    assert_eq!(fixture.api.heartbeat_interval(), 20);
    let previous = fixture.call("serversettings/difficulty", None);
    assert_eq!(
        fixture.call("serversettings/difficulty/set", Some(json!(["hard"]))),
        previous
    );
    assert_eq!(
        fixture.call("serversettings/max_players/set", Some(json!([19.75]))),
        19
    );
    assert!(
        fixture
            .connection
            .dispatch_incoming_request("serversettings/difficulty/set", Some(json!(["impossible"])))
            .is_err()
    );

    let rules = fixture.call("gamerules", None);
    assert!(
        rules
            .as_array()
            .unwrap()
            .iter()
            .any(|rule| rule
                == &json!({"key":"minecraft:advance_time","type":"boolean","value":true}))
    );
    assert_eq!(
        fixture.call(
            "gamerules/update",
            Some(json!({"gamerule":{"key":"advance_time","value":false}}))
        ),
        json!({"key":"minecraft:advance_time","type":"boolean","value":false})
    );
    assert_eq!(
        fixture.call(
            "gamerules/update",
            Some(json!([{"key":"minecraft:random_tick_speed","value":5}]))
        ),
        json!({"key":"minecraft:random_tick_speed","type":"integer","value":5})
    );
    assert!(
        fixture
            .connection
            .dispatch_incoming_request(
                "gamerules/update",
                Some(json!([{"key":"advance_time","value":123}]))
            )
            .is_err()
    );
}

fn auth() -> AuthenticationHandler {
    AuthenticationHandler::new(
        SecurityConfig::new(TOKEN).unwrap(),
        "https://client.example,https://other.example",
    )
}

#[test]
fn bearer_origin_and_subprotocol_authentication() {
    let auth = auth();
    assert!(SecurityConfig::is_valid(TOKEN));
    assert!(SecurityConfig::is_valid(
        &SecurityConfig::generate_secret_key().unwrap()
    ));
    assert!(SecurityConfig::new("short").is_err());
    assert_eq!(
        auth.authenticate(Some(&format!("Bearer {TOKEN}   ")), None, None),
        Ok(Authentication::Bearer)
    );
    assert!(!auth.is_valid_api_key(""));
    assert!(!auth.is_valid_api_key(&format!("{TOKEN}x")));
    assert!(!auth.is_valid_api_key(&TOKEN.replace('a', "z")));
    let protocol = format!("minecraft-v1, {TOKEN}");
    assert_eq!(
        auth.authenticate(None, Some(&protocol), Some("https://client.example")),
        Ok(Authentication::WebSocketSubprotocol)
    );
    assert_eq!(
        auth.authenticate(None, Some(&protocol), Some("https://bad.example")),
        Err(Unauthorized::OriginNotAllowed)
    );
    assert_eq!(
        auth.authenticate(
            Some("Bearer wrong"),
            Some(&protocol),
            Some("https://client.example")
        ),
        Err(Unauthorized::InvalidApiKey)
    );
    assert_eq!(
        auth.authenticate(Some("bearer wrong"), None, None),
        Err(Unauthorized::MissingApiKey)
    );
}

fn handshake(headers: &str) -> String {
    format!(
        "GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: keep-alive, Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n{headers}\r\n"
    )
}

#[test]
fn websocket_handshake_lengths_masking_and_fragments() {
    assert_eq!(
        accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
        "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
    );
    let request = handshake(&format!(
        "Sec-WebSocket-Protocol: minecraft-v1, {TOKEN}\r\nOrigin: https://client.example\r\n"
    ));
    let response = upgrade_response(request.as_bytes(), &auth()).unwrap();
    assert!(response.starts_with("HTTP/1.1 101 "));
    assert!(response.contains("Sec-WebSocket-Protocol: minecraft-v1\r\n"));
    assert!(!response.contains(TOKEN));

    let mask = Some([7, 0, 2, 3]);
    let mut wire = JsonToWebSocketEncoder::frame(1, false, b"{\"x", mask);
    wire.extend(JsonToWebSocketEncoder::frame(9, true, b"ping", mask));
    wire.extend(JsonToWebSocketEncoder::frame(0, true, b"\":1}", mask));
    let mut codec = WebSocketToJsonCodec::default();
    let events = wire
        .chunks(3)
        .flat_map(|bytes| codec.receive(bytes).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        events,
        [
            WebSocketEvent::Ping(b"ping".to_vec()),
            WebSocketEvent::Text("{\"x\":1}".into())
        ]
    );
    for length in [125, 126, 65_535, 65_536] {
        let bytes = vec![42; length];
        let wire = JsonToWebSocketEncoder::frame(2, true, &bytes, mask);
        assert_eq!(
            codec.receive(&wire).unwrap(),
            [WebSocketEvent::Binary(bytes)]
        );
    }
    let oversize = JsonToWebSocketEncoder::frame(2, true, &vec![0; 65_537], mask);
    assert_eq!(codec.receive(&oversize), Err(WebSocketError::TooLarge));
    let mut codec = WebSocketToJsonCodec::default();
    assert_eq!(codec.receive(&[0x81, 0]), Err(WebSocketError::Protocol));
    let mut codec = WebSocketToJsonCodec::default();
    let wire = JsonToWebSocketEncoder::frame(1, true, &[0xff], mask);
    assert_eq!(codec.receive(&wire), Err(WebSocketError::InvalidUtf8));
}

struct TestClient {
    stream: BufReader<TcpStream>,
    codec: WebSocketToJsonCodec,
}

impl TestClient {
    fn connect(server: &ManagementServer, headers: &str) -> (Self, String) {
        let socket = TcpStream::connect(server.local_addr()).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        socket
            .set_write_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut stream = BufReader::new(socket);
        stream
            .get_mut()
            .write_all(handshake(headers).as_bytes())
            .unwrap();
        let mut response = String::new();
        loop {
            let mut line = String::new();
            assert_ne!(stream.read_line(&mut line).unwrap(), 0);
            response.push_str(&line);
            if line == "\r\n" {
                break;
            }
        }
        (
            Self {
                stream,
                codec: WebSocketToJsonCodec::new(false),
            },
            response,
        )
    }

    fn send(&mut self, value: Value) {
        self.stream
            .get_mut()
            .write_all(&JsonToWebSocketEncoder::frame(
                1,
                true,
                value.to_string().as_bytes(),
                Some([1, 2, 3, 4]),
            ))
            .unwrap();
    }

    fn read(&mut self) -> Value {
        loop {
            let buffer = self.stream.fill_buf().unwrap();
            assert!(!buffer.is_empty());
            let events = self.codec.receive(&buffer[..1]).unwrap();
            self.stream.consume(1);
            if let Some(WebSocketEvent::Text(text)) = events.into_iter().next() {
                return serde_json::from_str(&text).unwrap();
            }
        }
    }
}

#[test]
fn live_websocket_request_and_notification_flow() {
    let fixture = Fixture::new();
    fixture.api.set_initialized(false);
    let mut server = ManagementServer::start_without_tls(
        ("127.0.0.1", 0),
        auth(),
        fixture.api.clone(),
        logger(),
    )
    .unwrap();
    let (_, denied) = TestClient::connect(&server, "Authorization: Bearer wrong\r\n");
    assert!(denied.starts_with("HTTP/1.1 401 Unauthorized"));

    let (mut client, response) =
        TestClient::connect(&server, &format!("Authorization: Bearer {TOKEN}\r\n"));
    assert!(response.starts_with("HTTP/1.1 101 "));
    client.send(json!({"jsonrpc":"2.0","id":1,"method":"players"}));
    assert_eq!(client.read()["error"]["code"], -32600);

    let notifications = server.notifications();
    assert_eq!(notifications.server_started().unwrap(), 0);
    assert_eq!(notifications.world_upgrade_started().unwrap(), 1);
    assert_eq!(
        client.read(),
        json!({"jsonrpc":"2.0","method":"minecraft:notification/world/upgrade_started"})
    );
    fixture.api.set_initialized(true);

    let alice = player(ALICE, "Alice");
    assert_eq!(notifications.player_joined(&alice).unwrap(), 1);
    assert_eq!(
        client.read(),
        json!({"jsonrpc":"2.0","method":"minecraft:notification/players/joined","params":[alice]})
    );

    let rule = GameRuleUpdate::from_rule(
        crate::gamerules::Rule::AdvanceTime,
        crate::gamerules::Value::Bool(true),
    );
    assert_eq!(notifications.game_rule_changed(false, &rule).unwrap(), 0);
    assert_eq!(notifications.game_rule_changed(true, &rule).unwrap(), 1);
    assert_eq!(
        client.read()["method"],
        OutgoingRpcMethods::GAMERULE_CHANGED.name
    );
    server.schedule_heartbeat(1);
    assert_eq!(
        client.read(),
        json!({"jsonrpc":"2.0","method":"minecraft:notification/server/status","params":[{"started":true,"version":{"name":"26.3","protocol":777}}]})
    );
    server.schedule_heartbeat(0);

    let rpc = OutgoingRpcMethod::request(
        "test:probe",
        "Probe",
        None,
        ("result", || Schema::of_type("string")),
        false,
    );
    let result = server
        .send_request(server.connection_ids()[0], rpc, None)
        .unwrap();
    let request = client.read();
    client.send(json!({"jsonrpc":"2.0","id":request["id"],"result":"live"}));
    assert_eq!(result.recv::<String>().unwrap(), "live");
    server.stop();
    assert!(server.connection_ids().is_empty());
}

#[test]
fn live_pkcs12_tls_upgrade() {
    use super::security::JsonRpcSslContextProvider;
    use p12_keystore::{Certificate, KeyStore, KeyStoreEntry, PrivateKey, PrivateKeyChain};
    use rcgen::{BasicConstraints, CertificateParams, DistinguishedName, DnType, IsCa, KeyPair};
    use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};

    let mut root = CertificateParams::default();
    root.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    root.distinguished_name = DistinguishedName::new();
    root.distinguished_name
        .push(DnType::CommonName, "Test Root");
    let root = rcgen::CertifiedIssuer::self_signed(root, KeyPair::generate().unwrap()).unwrap();

    let mut intermediate = CertificateParams::default();
    intermediate.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    intermediate.distinguished_name = DistinguishedName::new();
    intermediate
        .distinguished_name
        .push(DnType::CommonName, "Test Intermediate");
    let intermediate =
        rcgen::CertifiedIssuer::signed_by(intermediate, KeyPair::generate().unwrap(), &root)
            .unwrap();
    let key = KeyPair::generate().unwrap();
    let cert = CertificateParams::new(vec!["localhost".into()])
        .unwrap()
        .signed_by(&key, &intermediate)
        .unwrap();

    let folder = tempfile::tempdir().unwrap();
    let keystore = folder.path().join("test.p12");
    let password = std::env::var(JsonRpcSslContextProvider::PASSWORD_ENV)
        .unwrap_or_else(|_| "test-password".into());
    let mut store = KeyStore::new();
    let chain = PrivateKeyChain::new(
        "test",
        PrivateKey::from_der(&key.serialize_der()).unwrap(),
        [
            Certificate::from_der(cert.der()).unwrap(),
            Certificate::from_der(intermediate.der()).unwrap(),
        ],
    );
    store.add_entry("test", KeyStoreEntry::PrivateKeyChain(chain));
    std::fs::write(&keystore, store.writer(&password).write().unwrap()).unwrap();

    let fixture = Fixture::new();
    let acceptor = JsonRpcSslContextProvider::create_from(&keystore, &password).unwrap();
    let server =
        ManagementServer::start_with_tls(("127.0.0.1", 0), auth(), fixture.api, logger(), acceptor)
            .unwrap();
    let mut roots = RootCertStore::empty();
    roots.add(root.der().clone()).unwrap();
    let client = ClientConfig::builder_with_provider(crate::crypto::tls_provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let connection = ClientConnection::new(client.into(), "localhost".try_into().unwrap()).unwrap();
    let tcp = TcpStream::connect(server.local_addr()).unwrap();
    tcp.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
    tcp.set_write_timeout(Some(Duration::from_secs(4))).unwrap();
    let mut stream = BufReader::new(StreamOwned::new(connection, tcp));
    stream
        .get_mut()
        .write_all(handshake(&format!("Authorization: Bearer {TOKEN}\r\n")).as_bytes())
        .unwrap();
    let mut response = String::new();
    stream.read_line(&mut response).unwrap();
    assert_eq!(response, "HTTP/1.1 101 Switching Protocols\r\n");
}
