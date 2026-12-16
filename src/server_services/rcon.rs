//! Source RCON transport and its server command source.

use subtle::ConstantTimeEq;

use crate::server_services::{core::ServerInterface, permissions::LevelBasedPermissionSet};
use std::{
    io::{self, Read, Write},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use zeroize::Zeroizing;

pub const AUTH: i32 = 3;
pub const EXEC_COMMAND: i32 = 2;
pub const AUTH_RESPONSE: i32 = 2;
pub const RESPONSE_VALUE: i32 = 0;
pub const RESPONSE_CHUNK_SIZE: usize = 4096;

#[derive(Clone, Debug)]
pub struct NetworkDataOutputStream(Vec<u8>);

impl NetworkDataOutputStream {
    pub fn new(capacity: usize) -> Self {
        Self(Vec::with_capacity(capacity))
    }
    pub fn write_bytes(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
    pub fn write_string(&mut self, data: &str) {
        self.write_bytes(data.as_bytes());
        self.write(0);
    }
    pub fn write(&mut self, data: u8) {
        self.0.push(data);
    }
    pub fn write_short(&mut self, data: u16) {
        self.write_bytes(&data.to_le_bytes());
    }
    pub fn write_int(&mut self, data: i32) {
        self.write_bytes(&data.to_le_bytes());
    }
    pub fn write_float(&mut self, data: f32) {
        let bits = if data.is_nan() {
            0x7fc0_0000
        } else {
            data.to_bits()
        };
        self.write_bytes(&bits.to_le_bytes());
    }
    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
    pub fn reset(&mut self) {
        self.0.clear();
    }
}

pub struct PktUtils;
impl PktUtils {
    pub const MAX_PACKET_SIZE: usize = 1460;
    pub fn string_from_byte_array(bytes: &[u8], offset: usize) -> String {
        let end = bytes.len().saturating_sub(1);
        let body = bytes.get(offset..end).unwrap_or_default();
        String::from_utf8_lossy(body.split(|&byte| byte == 0).next().unwrap_or_default())
            .into_owned()
    }
    fn int_bytes(bytes: &[u8], offset: usize) -> [u8; 4] {
        bytes
            .get(offset..)
            .and_then(|tail| tail.first_chunk())
            .copied()
            .unwrap_or_default()
    }
    pub fn int_from_byte_array(bytes: &[u8], offset: usize) -> i32 {
        i32::from_le_bytes(Self::int_bytes(bytes, offset))
    }
    pub fn int_from_network_byte_array(bytes: &[u8], offset: usize) -> i32 {
        i32::from_be_bytes(Self::int_bytes(bytes, offset))
    }
    pub fn to_hex_string(byte: u8) -> String {
        format!("{byte:02x}")
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RconPacket {
    pub id: i32,
    pub kind: i32,
    pub body: Vec<u8>,
}

impl RconPacket {
    pub fn encode(&self) -> io::Result<Vec<u8>> {
        let length = i32::try_from(self.body.len().saturating_add(10))
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "RCON packet too long"))?;
        let mut output = NetworkDataOutputStream::new(length as usize + 4);
        output.write_int(length);
        output.write_int(self.id);
        output.write_int(self.kind);
        output.write_bytes(&self.body);
        output.write_bytes(&[0, 0]);
        Ok(output.into_bytes())
    }

    pub fn read_from(reader: &mut impl Read, max_wire_size: usize) -> io::Result<Option<Self>> {
        let mut prefix = [0; 4];
        loop {
            match reader.read(&mut prefix[..1]) {
                Ok(0) => return Ok(None),
                Ok(_) => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        reader.read_exact(&mut prefix[1..])?;
        let length = i32::from_le_bytes(prefix);
        if length < 10 || length as usize > max_wire_size.saturating_sub(4) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid RCON length",
            ));
        }
        let mut packet = Zeroizing::new(vec![0; length as usize]);
        reader.read_exact(&mut packet)?;
        let body = &packet[8..packet.len() - 2];
        if !packet.ends_with(&[0, 0]) || body.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid RCON terminator",
            ));
        }
        Ok(Some(Self {
            id: PktUtils::int_from_byte_array(&packet, 0),
            kind: PktUtils::int_from_byte_array(&packet, 4),
            body: body.to_vec(),
        }))
    }
}

pub struct RconConsoleSource {
    pub socket_address: SocketAddr,
    pub respawn_position: [i32; 3],
    pub broadcast_to_admins: bool,
    response: String,
}
impl RconConsoleSource {
    pub const NAME: &str = "Rcon";
    pub const PERMISSIONS: LevelBasedPermissionSet = LevelBasedPermissionSet::OWNER;
    pub fn new(
        socket_address: SocketAddr,
        respawn_position: [i32; 3],
        broadcast_to_admins: bool,
    ) -> Self {
        Self {
            socket_address,
            respawn_position,
            broadcast_to_admins,
            response: String::new(),
        }
    }
    pub fn prepare_for_command(&mut self) {
        self.response.clear();
    }
    pub fn send_message(&mut self, message: &str) {
        self.response.push_str(message);
    }
    pub fn response(&self) -> &str {
        &self.response
    }
    pub fn accepts_success(&self) -> bool {
        true
    }
    pub fn accepts_failure(&self) -> bool {
        true
    }
    pub fn should_inform_admins(&self) -> bool {
        self.broadcast_to_admins
    }
}

pub struct RconClient {
    password_hash: Zeroizing<[u8; 32]>,
    authenticated: bool,
}

impl RconClient {
    pub fn new(password: &str) -> Self {
        Self {
            password_hash: Zeroizing::new(crate::crypto::sha256(password.as_bytes())),
            authenticated: false,
        }
    }

    pub fn authenticated(&self) -> bool {
        self.authenticated
    }

    pub fn handle(
        &mut self,
        packet: RconPacket,
        mut execute: impl FnMut(&str) -> Result<String, String>,
    ) -> Vec<RconPacket> {
        let id = packet.id;
        let body = Zeroizing::new(packet.body);
        let auth = |id| {
            vec![RconPacket {
                id,
                kind: AUTH_RESPONSE,
                body: Vec::new(),
            }]
        };
        match packet.kind {
            AUTH => {
                let input_hash = Zeroizing::new(crate::crypto::sha256(&body));
                self.authenticated =
                    bool::from(input_hash.ct_eq(&*self.password_hash)) & !body.is_empty();
                auth(if self.authenticated { id } else { -1 })
            }
            EXEC_COMMAND if !self.authenticated => auth(-1),
            EXEC_COMMAND => {
                let command = String::from_utf8_lossy(&body);
                let response = execute(&command)
                    .unwrap_or_else(|error| format!("Error executing: {command} ({error})"));
                Self::command_response(id, &response)
            }
            kind => Self::command_response(id, &format!("Unknown request {kind:x}")),
        }
    }

    fn command_response(id: i32, mut response: &str) -> Vec<RconPacket> {
        let mut packets = Vec::new();
        loop {
            let end = response.floor_char_boundary(response.len().min(RESPONSE_CHUNK_SIZE));
            let (body, rest) = response.split_at(end);
            packets.push(RconPacket {
                id,
                kind: RESPONSE_VALUE,
                body: body.as_bytes().to_vec(),
            });
            if rest.is_empty() {
                return packets;
            }
            response = rest;
        }
    }

    pub fn serve(
        &mut self,
        mut transport: impl Read + Write,
        mut execute: impl FnMut(&str) -> Result<String, String>,
    ) -> io::Result<()> {
        while let Some(packet) = RconPacket::read_from(&mut transport, PktUtils::MAX_PACKET_SIZE)? {
            for response in self.handle(packet, &mut execute) {
                transport.write_all(&response.encode()?)?;
            }
            transport.flush()?;
        }
        Ok(())
    }
}

/// A named service worker with cooperative stop and join.
pub struct GenericThread {
    running: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl GenericThread {
    pub fn start(
        name: &str,
        action: impl FnOnce(&AtomicBool) + Send + 'static,
    ) -> io::Result<Self> {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(1);
        let running = Arc::new(AtomicBool::new(true));
        let flag = running.clone();
        let name = format!("{name} #{}", NEXT_ID.fetch_add(1, Ordering::Relaxed));
        let worker = thread::Builder::new().name(name).spawn(move || {
            struct MarkStopped(Arc<AtomicBool>);
            impl Drop for MarkStopped {
                fn drop(&mut self) {
                    self.0.store(false, Ordering::Release);
                }
            }
            let flag = MarkStopped(flag);
            action(&flag.0);
        })?;
        Ok(Self {
            running,
            worker: Some(worker),
        })
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }
    pub fn request_stop(&self) {
        self.running.store(false, Ordering::Release);
        if let Some(worker) = &self.worker {
            worker.thread().unpark();
        }
    }
    pub fn stop(&mut self) -> thread::Result<()> {
        self.request_stop();
        self.worker.take().map_or(Ok(()), JoinHandle::join)
    }
}

impl Drop for GenericThread {
    fn drop(&mut self) {
        self.request_stop();
    }
}

pub struct RconThread {
    address: SocketAddr,
    worker: GenericThread,
}

impl RconThread {
    pub fn create(server: Arc<dyn ServerInterface>) -> io::Result<Option<Self>> {
        let properties = server.remote_properties();
        if properties.rcon_port == 0 || properties.rcon_password.is_empty() {
            return Ok(None);
        }
        let host = if properties.rcon_ip.is_empty() {
            "0.0.0.0"
        } else {
            &properties.rcon_ip
        };
        let listener = TcpListener::bind((host, properties.rcon_port))?;
        Self::start(listener, server, &properties.rcon_password).map(Some)
    }

    pub fn start(
        listener: TcpListener,
        server: Arc<dyn ServerInterface>,
        password: &str,
    ) -> io::Result<Self> {
        if password.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "RCON password is empty",
            ));
        }
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let password_hash = Zeroizing::new(crate::crypto::sha256(password.as_bytes()));
        let worker = GenericThread::start("RCON Listener", move |running| {
            let mut clients: Vec<(TcpStream, JoinHandle<()>)> = Vec::new();
            while running.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((socket, peer)) => {
                        let Ok(close_handle) = socket.try_clone() else {
                            continue;
                        };
                        let server = server.clone();
                        let mut client = RconClient {
                            password_hash: password_hash.clone(),
                            authenticated: false,
                        };
                        let task = thread::Builder::new()
                            .name(format!("RCON Client {}", peer.ip()))
                            .spawn(move || {
                                let mut source = RconConsoleSource::new(
                                    peer,
                                    server.respawn_position(),
                                    server.should_rcon_broadcast(),
                                );
                                let _ = client.serve(socket, |command| {
                                    source.prepare_for_command();
                                    server.run_rcon_command(&mut source, command)
                                });
                            });
                        if let Ok(task) = task {
                            clients.push((close_handle, task));
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => thread::park_timeout(Duration::from_millis(50)),
                }
                clients.retain(|(_, task)| !task.is_finished());
            }
            for (socket, _) in &clients {
                let _ = socket.shutdown(Shutdown::Both);
            }
            for (_, task) in clients {
                let _ = task.join();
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
    pub fn stop_nonblocking(&self) {
        self.worker.request_stop();
    }
    pub fn stop(&mut self) -> thread::Result<()> {
        self.worker.stop()
    }
}
