use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rustls::{ServerConfig, ServerConnection, StreamOwned};
use serde_json::Value;

use super::connection::{Connection, JsonRpcLogger, PendingReply};
use super::errors::RpcError;
use super::internalapi::MinecraftApi;
use super::notifications::JsonRpcNotificationService;
use super::registry::OutgoingRpcMethod;
use super::security::{AuthenticationHandler, JsonRpcSslContextProvider, SecurityConfig};
use super::websocket::{
    JsonToWebSocketEncoder, MAX_HANDSHAKE_SIZE, UpgradeError, WebSocketEvent, WebSocketToJsonCodec,
    upgrade_response,
};
use crate::properties::ServerProperties;

const MAX_CONNECTIONS: usize = 128;
const QUEUE_LIMIT: usize = 64;
const POLL_INTERVAL: Duration = Duration::from_millis(25);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);

pub struct JsonRpc;

impl JsonRpc {
    pub fn create(
        properties: &ServerProperties,
        api: Arc<MinecraftApi>,
        logger: JsonRpcLogger,
    ) -> io::Result<Option<ManagementServer>> {
        if !properties.management_server_enabled {
            return Ok(None);
        }
        let config = SecurityConfig::new(&properties.management_server_secret)?;
        let auth =
            AuthenticationHandler::new(config, &properties.management_server_allowed_origins);
        let port = u16::try_from(properties.management_server_port).map_err(io::Error::other)?;
        let address = (properties.management_server_host.as_str(), port);
        let server = if properties.management_server_tls_enabled {
            let tls = JsonRpcSslContextProvider::create_from(
                Path::new(&properties.management_server_tls_keystore),
                &properties.management_server_tls_keystore_password,
            )?;
            ManagementServer::start_with_tls(address, auth, api, logger, tls)?
        } else {
            ManagementServer::start_without_tls(address, auth, api, logger)?
        };
        server.schedule_heartbeat(properties.status_heartbeat_interval);
        Ok(Some(server))
    }
}

struct Peer {
    connection: Connection,
    outbound: mpsc::SyncSender<Value>,
    socket: TcpStream,
}

impl Peer {
    fn send(&self, value: Value) -> Result<(), RpcError> {
        self.outbound.try_send(value).map_err(|_| {
            let _ = self.socket.shutdown(Shutdown::Both);
            RpcError::Disconnected
        })
    }
}

#[derive(Default)]
struct Clients {
    sockets: HashMap<u64, TcpStream>,
    active: HashMap<u64, Arc<Peer>>,
}

pub(super) struct Runtime {
    pub api: Arc<MinecraftApi>,
    logger: JsonRpcLogger,
    auth: AuthenticationHandler,
    tls: Option<Arc<ServerConfig>>,
    clients: Mutex<Clients>,
    stopping: AtomicBool,
}

impl Runtime {
    fn peers(&self) -> Vec<Arc<Peer>> {
        self.clients
            .lock()
            .unwrap()
            .active
            .values()
            .cloned()
            .collect()
    }

    pub fn broadcast(
        &self,
        method: OutgoingRpcMethod,
        data: Option<Value>,
    ) -> Result<usize, RpcError> {
        let mut sent = 0;
        for peer in self.peers() {
            match peer.connection.notification(method, data.clone()) {
                Ok(value) => sent += usize::from(peer.send(value).is_ok()),
                Err(RpcError::InvalidRequest(_)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(sent)
    }
}

pub struct ManagementServer {
    address: SocketAddr,
    runtime: Arc<Runtime>,
    listener: Option<JoinHandle<()>>,
}

impl ManagementServer {
    pub fn start_without_tls(
        address: impl ToSocketAddrs,
        auth: AuthenticationHandler,
        api: Arc<MinecraftApi>,
        logger: JsonRpcLogger,
    ) -> io::Result<Self> {
        Self::start(address, auth, api, logger, None)
    }

    pub fn start_with_tls(
        address: impl ToSocketAddrs,
        auth: AuthenticationHandler,
        api: Arc<MinecraftApi>,
        logger: JsonRpcLogger,
        tls: Arc<ServerConfig>,
    ) -> io::Result<Self> {
        Self::start(address, auth, api, logger, Some(tls))
    }

    fn start(
        address: impl ToSocketAddrs,
        auth: AuthenticationHandler,
        api: Arc<MinecraftApi>,
        logger: JsonRpcLogger,
        tls: Option<Arc<ServerConfig>>,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind(address)?;
        let address = listener.local_addr()?;
        listener.set_nonblocking(true)?;
        let runtime = Arc::new(Runtime {
            api,
            logger,
            auth,
            tls,
            clients: Mutex::default(),
            stopping: AtomicBool::new(false),
        });
        let listener_runtime = Arc::clone(&runtime);
        let handle = thread::Builder::new()
            .name("management-listener".into())
            .spawn(move || accept_connections(listener, listener_runtime))?;
        Ok(Self {
            address,
            runtime,
            listener: Some(handle),
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.address
    }

    pub fn get_port(&self) -> u16 {
        self.address.port()
    }

    pub fn connection_ids(&self) -> Vec<u32> {
        self.runtime
            .peers()
            .iter()
            .map(|peer| peer.connection.client.connection_id)
            .collect()
    }

    pub fn send_request(
        &self,
        connection_id: u32,
        method: OutgoingRpcMethod,
        params: Option<Value>,
    ) -> Result<PendingReply, RpcError> {
        let peer = self
            .runtime
            .peers()
            .into_iter()
            .find(|peer| peer.connection.client.connection_id == connection_id)
            .ok_or(RpcError::Disconnected)?;
        let (message, reply) = peer.connection.send_request(method, params)?;
        peer.send(message)?;
        Ok(reply)
    }

    pub fn notifications(&self) -> JsonRpcNotificationService {
        JsonRpcNotificationService::new(Arc::downgrade(&self.runtime))
    }

    pub fn schedule_heartbeat(&self, seconds: i32) {
        self.runtime.api.set_heartbeat_interval(seconds);
    }

    pub fn tick(&self) {
        let now = Instant::now();
        for peer in self.runtime.peers() {
            peer.connection.tick(now);
        }
    }

    pub fn stop(&mut self) {
        if self.runtime.stopping.swap(true, Ordering::AcqRel) {
            return;
        }
        {
            let mut clients = self.runtime.clients.lock().unwrap();
            for socket in clients.sockets.values() {
                let _ = socket.shutdown(Shutdown::Both);
            }
            for (_, peer) in clients.active.drain() {
                peer.connection.disconnect();
            }
        }
        // A client may be waiting for the global tick that is stopping us.
        // Closing its socket and pending calls lets its worker exit independently.
        if let Some(listener) = self.listener.take() {
            listener.thread().unpark();
            if listener.thread().id() != thread::current().id() {
                let _ = listener.join();
            }
        }
    }
}

impl Drop for ManagementServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn accept_connections(listener: TcpListener, runtime: Arc<Runtime>) {
    let notifications = JsonRpcNotificationService::new(Arc::downgrade(&runtime));
    let mut next_id = 0_u64;

    while !runtime.stopping.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((socket, address)) => {
                next_id = next_id.wrapping_add(1);
                let Ok(copy) = socket.try_clone() else {
                    continue;
                };
                {
                    let mut clients = runtime.clients.lock().unwrap();
                    if clients.sockets.len() >= MAX_CONNECTIONS
                        || runtime.stopping.load(Ordering::Acquire)
                    {
                        continue;
                    }
                    clients.sockets.insert(next_id, copy);
                }
                let connection_runtime = Arc::clone(&runtime);
                let result = thread::Builder::new()
                    .name("management-connection".into())
                    .spawn(move || {
                        let _guard = ClientGuard {
                            runtime: &connection_runtime,
                            id: next_id,
                            address,
                        };
                        let _ = serve(next_id, &connection_runtime, socket, address);
                    });
                if result.is_err() {
                    runtime.clients.lock().unwrap().sockets.remove(&next_id);
                }
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::park_timeout(POLL_INTERVAL)
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => thread::park_timeout(POLL_INTERVAL),
        }

        if runtime.api.heartbeat_due(Instant::now()) {
            let _ = notifications.status_heartbeat();
        }
    }
}

struct ClientGuard<'a> {
    runtime: &'a Runtime,
    id: u64,
    address: SocketAddr,
}

impl Drop for ClientGuard<'_> {
    fn drop(&mut self) {
        let peer = {
            let mut clients = self.runtime.clients.lock().unwrap();
            clients.sockets.remove(&self.id);
            clients.active.remove(&self.id)
        };
        if let Some(peer) = peer {
            peer.connection.disconnect();
            self.runtime.logger.log(
                peer.connection.client,
                format_args!("Management connection closed for {}", self.address),
            );
        }
    }
}

trait Stream: Read + Write {}
impl<T: Read + Write> Stream for T {}

fn serve(id: u64, runtime: &Runtime, socket: TcpStream, address: SocketAddr) -> io::Result<()> {
    socket.set_nodelay(true)?;
    socket.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
    socket.set_write_timeout(Some(WRITE_TIMEOUT))?;

    let control = socket.try_clone()?;
    let mut stream: Box<dyn Stream> = if let Some(tls) = &runtime.tls {
        let mut socket = socket;
        let mut connection = ServerConnection::new(tls.clone()).map_err(io::Error::other)?;
        connection.complete_io(&mut socket)?;
        Box::new(StreamOwned::new(connection, socket))
    } else {
        Box::new(socket)
    };
    let mut buffer = Vec::new();
    let header_size = read_upgrade(&mut *stream, &mut buffer)?;
    match upgrade_response(&buffer[..header_size], &runtime.auth) {
        Ok(response) => stream.write_all(response.as_bytes())?,
        Err(error) => {
            stream.write_all(error.response().as_bytes())?;
            return Ok(());
        }
    };

    control.set_read_timeout(Some(POLL_INTERVAL))?;
    let (outbound, outgoing) = mpsc::sync_channel(QUEUE_LIMIT);
    let peer = Arc::new(Peer {
        connection: Connection::new(Arc::clone(&runtime.api), runtime.logger.clone()),
        outbound,
        socket: control,
    });
    {
        let mut clients = runtime.clients.lock().unwrap();
        if runtime.stopping.load(Ordering::Acquire) {
            return Ok(());
        }
        clients.active.insert(id, Arc::clone(&peer));
    }
    runtime.logger.log(
        peer.connection.client,
        format_args!("Management connection opened for {address}"),
    );

    let mut codec = WebSocketToJsonCodec::default();
    if !process_frames(
        &mut *stream,
        &peer.connection,
        &mut codec,
        &buffer[header_size..],
    )? {
        return Ok(());
    }
    let mut chunk = [0; 8192];
    while !runtime.stopping.load(Ordering::Acquire) {
        peer.connection.tick(Instant::now());
        for value in outgoing.try_iter().take(QUEUE_LIMIT) {
            stream.write_all(&JsonToWebSocketEncoder::encode(&value))?;
        }
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                if !process_frames(&mut *stream, &peer.connection, &mut codec, &chunk[..n])? {
                    break;
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn read_upgrade(stream: &mut dyn Stream, buffer: &mut Vec<u8>) -> io::Result<usize> {
    let start = Instant::now();
    let mut chunk = [0; 4096];
    loop {
        if start.elapsed() >= HANDSHAKE_TIMEOUT {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "WebSocket handshake timed out",
            ));
        }
        let count = stream.read(&mut chunk)?;
        if count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "Incomplete WebSocket handshake",
            ));
        }
        let previous_size = buffer.len();
        buffer.extend_from_slice(&chunk[..count]);
        let from = previous_size.saturating_sub(3);
        if let Some(index) = buffer[from..]
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
        {
            let end = from + index + 4;
            if end <= MAX_HANDSHAKE_SIZE {
                return Ok(end);
            }
        }
        if buffer.len() >= MAX_HANDSHAKE_SIZE {
            stream.write_all(UpgradeError::BadRequest.response().as_bytes())?;
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "WebSocket handshake too large",
            ));
        }
    }
}

fn process_frames(
    stream: &mut dyn Stream,
    connection: &Connection,
    codec: &mut WebSocketToJsonCodec,
    bytes: &[u8],
) -> io::Result<bool> {
    let events = match codec.receive(bytes) {
        Ok(events) => events,
        Err(error) => {
            stream.write_all(&JsonToWebSocketEncoder::frame(
                8,
                true,
                &error.close_code().to_be_bytes(),
                None,
            ))?;
            return Ok(false);
        }
    };
    for event in events {
        match event {
            WebSocketEvent::Text(text) => match connection.handle_websocket_text(&text) {
                Ok(Some(response)) => {
                    stream.write_all(&JsonToWebSocketEncoder::encode(&response))?
                }
                Ok(None) => {}
                Err(_) => return Ok(false),
            },
            WebSocketEvent::Ping(payload) => {
                stream.write_all(&JsonToWebSocketEncoder::frame(10, true, &payload, None))?
            }
            WebSocketEvent::Close(payload) => {
                stream.write_all(&JsonToWebSocketEncoder::frame(8, true, &payload, None))?;
                return Ok(false);
            }
            WebSocketEvent::Binary(_) | WebSocketEvent::Pong(_) => {}
        }
    }
    Ok(true)
}
