//! Chase position broadcasts and the first-player teleport command client.

use super::rcon::GenericThread;
use std::{
    fmt,
    io::{self, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs},
    sync::atomic::Ordering,
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChaseDimension {
    Overworld,
    Nether,
    End,
}

impl ChaseDimension {
    fn wire_name(self) -> &'static str {
        match self {
            Self::Overworld => "o",
            Self::Nether => "n",
            Self::End => "e",
        }
    }

    pub fn identifier(self) -> &'static str {
        match self {
            Self::Overworld => "minecraft:overworld",
            Self::Nether => "minecraft:the_nether",
            Self::End => "minecraft:the_end",
        }
    }

    fn from_wire(name: &str) -> Option<Self> {
        match name {
            "o" => Some(Self::Overworld),
            "n" => Some(Self::Nether),
            "e" => Some(Self::End),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PlayerPosition {
    pub dimension: ChaseDimension,
    pub position: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
}

fn equal_bits(left: f64, right: f64) -> bool {
    left.to_bits() == right.to_bits() || (left.is_nan() && right.is_nan())
}

impl PartialEq for PlayerPosition {
    fn eq(&self, other: &Self) -> bool {
        self.dimension == other.dimension
            && self
                .position
                .iter()
                .zip(other.position)
                .all(|(&a, b)| equal_bits(a, b))
            && equal_bits(self.yaw.into(), other.yaw.into())
            && equal_bits(self.pitch.into(), other.pitch.into())
    }
}

impl PlayerPosition {
    pub fn format(self) -> String {
        let [x, y, z] = self.position;
        format!(
            "t {} {} {} {} {} {}\n",
            self.dimension.wire_name(),
            java_fixed(x, 2),
            java_fixed(y, 2),
            java_fixed(z, 2),
            java_fixed(self.yaw.into(), 2),
            java_fixed(self.pitch.into(), 2)
        )
    }
}

fn java_fixed(value: f64, precision: usize) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-Infinity"
        } else {
            "Infinity"
        }
        .into();
    }
    let sign = if value.is_sign_negative() { "-" } else { "" };
    let decimal = value.abs().to_string();
    let (whole, fraction) = decimal.split_once('.').unwrap_or((&decimal, ""));
    let mut digits: Vec<_> = whole
        .bytes()
        .chain(
            fraction
                .bytes()
                .chain(std::iter::repeat(b'0'))
                .take(precision),
        )
        .collect();
    if fraction
        .as_bytes()
        .get(precision)
        .is_some_and(|&digit| digit >= b'5')
    {
        if let Some(index) = digits.iter().rposition(|&digit| digit != b'9') {
            digits[index] += 1;
            digits[index + 1..].fill(b'0');
        } else {
            digits.fill(b'0');
            digits.insert(0, b'1');
        }
    }
    let digits = String::from_utf8(digits).unwrap();
    let (whole, fraction) = digits.split_at(digits.len() - precision);
    format!("{sign}{whole}.{fraction}")
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ChaseMessageError {
    Malformed,
    UnknownType(String),
}
impl fmt::Display for ChaseMessageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed => f.write_str("Malformed chase message"),
            Self::UnknownType(value) => write!(f, "Unknown message type '{value}'"),
        }
    }
}
impl std::error::Error for ChaseMessageError {}

pub struct ChaseServer {
    address: SocketAddr,
    worker: GenericThread,
}

impl ChaseServer {
    pub fn start(
        listener: TcpListener,
        interval: Duration,
        mut first_player: impl FnMut() -> Option<PlayerPosition> + Send + 'static,
    ) -> io::Result<Self> {
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let worker = GenericThread::start("chase-server", move |running| {
            let mut clients = Vec::new();
            let mut old = None;
            let mut next = Instant::now();
            while running.load(Ordering::Acquire) {
                for _ in 0..64 {
                    match listener.accept() {
                        Ok((socket, _)) => {
                            if socket.set_nonblocking(true).is_ok() {
                                clients.push(socket);
                            }
                        }
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                        Err(_) => return,
                    }
                }
                let now = Instant::now();
                if now >= next {
                    if !clients.is_empty()
                        && let Some(position) = first_player()
                        && Some(position) != old
                    {
                        old = Some(position);
                        let message = position.format();
                        clients.retain_mut(|socket| socket.write_all(message.as_bytes()).is_ok());
                    }
                    next = now.checked_add(interval).unwrap_or(now);
                }
                thread::park_timeout(
                    next.saturating_duration_since(Instant::now())
                        .min(Duration::from_millis(50)),
                );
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

pub struct ChaseClient {
    worker: GenericThread,
}

impl ChaseClient {
    pub const RECONNECT_INTERVAL: Duration = Duration::from_secs(5);

    pub fn command_for_message(message: &str) -> Result<Option<String>, ChaseMessageError> {
        use ChaseMessageError::*;
        let mut fields = message.split_whitespace();
        let head = fields.next().ok_or(Malformed)?;
        if head != "t" {
            return Err(UnknownType(head.to_owned()));
        }
        let Some(dimension) = ChaseDimension::from_wire(fields.next().ok_or(Malformed)?) else {
            return Ok(None);
        };
        let mut next = || {
            fields
                .next()
                .and_then(parse_java_float)
                .map(f64::from)
                .ok_or(Malformed)
        };
        let [x, y, z, yaw, pitch] = [next()?, next()?, next()?, next()?, next()?];
        Ok(Some(format!(
            "execute in {} run tp @s {} {} {} {} {}",
            dimension.identifier(),
            java_fixed(x, 3),
            java_fixed(y, 3),
            java_fixed(z, 3),
            java_fixed(yaw, 3),
            java_fixed(pitch, 3)
        )))
    }

    /// The host schedules the command on the first player's owner with owner permissions.
    pub fn start(
        host: String,
        port: u16,
        mut execute_as_first_player: impl FnMut(String) + Send + 'static,
        mut invalid_message: impl FnMut(ChaseMessageError) + Send + 'static,
    ) -> io::Result<Self> {
        let worker = GenericThread::start("chase-client", move |running| {
            while running.load(Ordering::Acquire) {
                let socket =
                    (host.as_str(), port)
                        .to_socket_addrs()
                        .ok()
                        .and_then(|mut addresses| {
                            addresses.find_map(|addr| {
                                if !running.load(Ordering::Acquire) {
                                    return None;
                                }
                                TcpStream::connect_timeout(&addr, Duration::from_millis(500)).ok()
                            })
                        });
                if let Some(mut socket) = socket
                    && socket
                        .set_read_timeout(Some(Duration::from_millis(500)))
                        .is_ok()
                {
                    let mut buffer = [0u8; 1024];
                    let mut line = Vec::new();
                    let mut overflow = false;
                    let mut after_cr = false;
                    let mut dispatch = |line: &[u8], overflow| {
                        if overflow {
                            invalid_message(ChaseMessageError::Malformed);
                            return;
                        }
                        let text: String = line
                            .iter()
                            .map(|&byte| {
                                if byte.is_ascii() {
                                    char::from(byte)
                                } else {
                                    '\u{fffd}'
                                }
                            })
                            .collect();
                        match Self::command_for_message(&text) {
                            Ok(Some(command)) => execute_as_first_player(command),
                            Ok(None) => {}
                            Err(error) => invalid_message(error),
                        }
                    };
                    while running.load(Ordering::Acquire) {
                        match socket.read(&mut buffer) {
                            Ok(0) => {
                                if !line.is_empty() || overflow {
                                    dispatch(&line, overflow);
                                }
                                break;
                            }
                            Ok(count) => {
                                for &byte in &buffer[..count] {
                                    if matches!(byte, b'\r' | b'\n') {
                                        if !(after_cr && byte == b'\n') {
                                            dispatch(&line, overflow);
                                        }
                                        line.clear();
                                        overflow = false;
                                    } else if line.len() < 4096 {
                                        line.push(byte);
                                    } else {
                                        overflow = true;
                                    }
                                    after_cr = byte == b'\r';
                                }
                            }
                            Err(error)
                                if matches!(
                                    error.kind(),
                                    io::ErrorKind::TimedOut
                                        | io::ErrorKind::WouldBlock
                                        | io::ErrorKind::Interrupted
                                ) => {}
                            Err(_) => break,
                        }
                    }
                }
                if running.load(Ordering::Acquire) {
                    thread::park_timeout(Self::RECONNECT_INTERVAL);
                }
            }
        })?;
        Ok(Self { worker })
    }
    pub fn is_running(&self) -> bool {
        self.worker.is_running()
    }
    pub fn stop(&mut self) -> thread::Result<()> {
        self.worker.stop()
    }
}

fn parse_java_float(token: &str) -> Option<f32> {
    if token.contains(',') {
        // Scanner's ROOT locale accepts groups of three decimal digits.
        let number = token.trim_start_matches(['+', '-']);
        let integer = number.split(['.', 'e', 'E']).next()?;
        let mut groups = integer.split(',');
        let first = groups.next()?;
        if first.is_empty()
            || first.len() > 3
            || first.starts_with('0')
            || !first.bytes().all(|b| b.is_ascii_digit())
            || !groups.all(|group| group.len() == 3 && group.bytes().all(|b| b.is_ascii_digit()))
            || number[integer.len()..].contains(',')
        {
            return None;
        }
        return token.replace(',', "").parse().ok();
    }
    token.parse().ok()
}
