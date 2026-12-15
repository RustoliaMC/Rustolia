//! GameSpy4 query listener, challenge handling, and packet encoding.

use super::{
    core::ServerInterface,
    rcon::{GenericThread, NetworkDataOutputStream, PktUtils},
};
use std::{
    collections::HashMap,
    io,
    net::{SocketAddr, UdpSocket},
    sync::{Arc, atomic::Ordering},
    thread,
    time::{Duration, Instant},
};

const CHALLENGE_TTL: Duration = Duration::from_secs(30);
const RULES_TTL: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueryType {
    Basic,
    Full,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct QueryResponse {
    pub motd: String,
    pub map: String,
    pub current_players: i32,
    pub max_players: i32,
    pub port: u16,
    pub hostname: String,
    pub game_version: String,
    pub server_version: String,
    pub plugins: Vec<PluginInformation>,
    pub players: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PluginInformation {
    pub name: String,
    pub version: Option<String>,
}

struct RequestChallenge {
    issued: Instant,
    token: i32,
    ident: [u8; 4],
}

#[derive(Default)]
pub struct QueryProtocol {
    challenges: HashMap<SocketAddr, RequestChallenge>,
    rules: Option<(Instant, Vec<u8>)>,
}

impl QueryProtocol {
    pub fn prune(&mut self, now: Instant) {
        self.challenges
            .retain(|_, challenge| now.saturating_duration_since(challenge.issued) < CHALLENGE_TTL);
    }

    pub fn process(
        &mut self,
        packet: &[u8],
        peer: SocketAddr,
        now: Instant,
        mut response: impl FnMut(QueryType, SocketAddr) -> QueryResponse,
    ) -> io::Result<Option<Vec<u8>>> {
        if !packet.starts_with(&[0xfe, 0xfd]) {
            return Ok(None);
        }
        match packet.get(2) {
            Some(9) if packet.len() >= 7 => {
                let mut random = [0; 3];
                getrandom::fill(&mut random).map_err(io::Error::other)?;
                let token = i32::from_be_bytes([0, random[0], random[1], random[2]]);
                let ident = packet[3..7].try_into().unwrap();
                let challenge = RequestChallenge {
                    issued: now,
                    token,
                    ident,
                };
                let reply = format!("\t{}{token}\0", String::from_utf8_lossy(&ident)).into_bytes();
                self.challenges.insert(peer, challenge);
                Ok(Some(reply))
            }
            Some(0) if packet.len() >= 11 => {
                let Some(challenge) = self.challenges.get(&peer) else {
                    return Ok(None);
                };
                if now.saturating_duration_since(challenge.issued) >= CHALLENGE_TTL {
                    self.challenges.remove(&peer);
                    return Ok(None);
                }
                if PktUtils::int_from_network_byte_array(packet, 7) != challenge.token {
                    return Ok(None);
                }
                let id = challenge.ident;
                if packet.len() != 15 {
                    return Ok(Some(build_basic(id, response(QueryType::Basic, peer))));
                }
                if let Some((time, cached)) = &self.rules
                    && now.saturating_duration_since(*time) < RULES_TTL
                {
                    let mut data = cached.clone();
                    data[1..5].copy_from_slice(&id);
                    return Ok(Some(data));
                }
                let data = build_full(id, response(QueryType::Full, peer));
                self.rules = Some((now, data.clone()));
                Ok(Some(data))
            }
            _ => Ok(None),
        }
    }
}

fn header(id: [u8; 4]) -> NetworkDataOutputStream {
    let mut output = NetworkDataOutputStream::new(PktUtils::MAX_PACKET_SIZE);
    output.write(0);
    output.write_bytes(&id);
    output
}

pub fn build_basic(id: [u8; 4], response: QueryResponse) -> Vec<u8> {
    let mut output = header(id);
    for value in [
        &response.motd,
        "SMP",
        &response.map,
        &response.current_players.to_string(),
        &response.max_players.to_string(),
    ] {
        output.write_string(value);
    }
    output.write_short(response.port);
    output.write_string(&response.hostname);
    output.into_bytes()
}

pub fn build_full(id: [u8; 4], response: QueryResponse) -> Vec<u8> {
    let mut output = header(id);
    output.write_string("splitnum");
    output.write_bytes(&[128, 0]);
    let mut plugins = response.server_version;
    if !response.plugins.is_empty() {
        plugins.push_str(": ");
        for (index, plugin) in response.plugins.iter().enumerate() {
            if index != 0 {
                plugins.push_str("; ");
            }
            plugins.push_str(&plugin.name);
            if let Some(version) = &plugin.version {
                plugins.push(' ');
                plugins.push_str(&version.replace(';', ","));
            }
        }
    }
    for (key, value) in [
        ("hostname", response.motd.as_str()),
        ("gametype", "SMP"),
        ("game_id", "MINECRAFT"),
        ("version", &response.game_version),
        ("plugins", &plugins),
        ("map", &response.map),
        ("numplayers", &response.current_players.to_string()),
        ("maxplayers", &response.max_players.to_string()),
        ("hostport", &response.port.to_string()),
        ("hostip", &response.hostname),
    ] {
        output.write_string(key);
        output.write_string(value);
    }
    output.write_bytes(b"\0\x01player_\0\0");
    for player in &response.players {
        output.write_string(player);
    }
    output.write(0);
    output.into_bytes()
}

pub struct QueryThreadGs4 {
    address: SocketAddr,
    worker: GenericThread,
}

impl QueryThreadGs4 {
    pub fn create(server: Arc<dyn ServerInterface>) -> io::Result<Option<Self>> {
        let properties = server.remote_properties();
        if properties.query_port == 0 {
            return Ok(None);
        }
        let ip = server.server_ip();
        let bind_host = if ip.is_empty() { "0.0.0.0" } else { ip };
        let socket = UdpSocket::bind((bind_host, properties.query_port))?;
        let mut hostname = bind_host.to_owned();
        if hostname == "0.0.0.0" {
            hostname = server.local_query_host().unwrap_or(hostname);
        }
        let base = QueryResponse {
            motd: server.server_name().to_owned(),
            map: server.level_id_name().to_owned(),
            max_players: server.max_players(),
            port: server.server_port(),
            hostname,
            game_version: server.server_version().to_owned(),
            server_version: server.query_server_version(),
            ..Default::default()
        };
        Self::start(socket, move |kind, peer| {
            let mut result = base.clone();
            result.current_players = server.player_count();
            if kind == QueryType::Full {
                result.players = server.player_names();
                if properties.query_plugins {
                    result.plugins = server.query_plugins();
                }
            }
            server.on_query(kind, peer.ip(), &mut result);
            result
        })
        .map(Some)
    }

    pub fn start(
        socket: UdpSocket,
        mut response: impl FnMut(QueryType, SocketAddr) -> QueryResponse + Send + 'static,
    ) -> io::Result<Self> {
        let address = socket.local_addr()?;
        let timeout = Duration::from_millis(500);
        socket.set_read_timeout(Some(timeout))?;
        let worker = GenericThread::start("Query Listener", move |running| {
            let mut socket = socket;
            let mut protocol = QueryProtocol::default();
            let mut buffer = [0; PktUtils::MAX_PACKET_SIZE];
            let mut last_prune = Instant::now();
            while running.load(Ordering::Acquire) {
                let received = socket.recv_from(&mut buffer);
                let now = Instant::now();
                if now.duration_since(last_prune) >= CHALLENGE_TTL {
                    protocol.prune(now);
                    last_prune = now;
                }
                match received {
                    Ok((len, peer)) => {
                        if let Ok(Some(reply)) =
                            protocol.process(&buffer[..len], peer, now, &mut response)
                        {
                            let _ = socket.send_to(&reply, peer);
                        }
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::WouldBlock
                                | io::ErrorKind::TimedOut
                                | io::ErrorKind::Interrupted
                                | io::ErrorKind::ConnectionRefused
                        ) => {}
                    Err(_) => {
                        drop(socket);
                        let Ok(rebound) = UdpSocket::bind(address) else {
                            break;
                        };
                        if rebound.set_read_timeout(Some(timeout)).is_err() {
                            break;
                        }
                        socket = rebound;
                    }
                }
            }
        })?;
        Ok(Self { address, worker })
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }
    pub fn is_running(&self) -> bool {
        self.worker.is_running()
    }
    pub fn stop(&mut self) -> thread::Result<()> {
        self.worker.stop()
    }
}
