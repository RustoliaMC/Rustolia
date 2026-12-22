//! Minecraft Java 26.3 server list ping. The handshake, status and login
//! protocol tables use zero-based packet IDs. Status ignores the client's
//! version and accepts a ping even without a preceding status request.

mod icon;
mod service;
use crate::play::{ServerListPingEvent, ServerListPingEvents};
use crate::properties::ServerProperties;
use crate::protocol::{VERSION, frame, invalid, put_varint, varint};
use crate::protocol_game::{ServerboundPingRequestPacket, WireCodec};
pub use service::StatusService;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

// SharedConstants.RELEASE_NETWORK_PROTOCOL_VERSION and ServerStatus.CODEC.
const STATUS: &str = concat!(
    r#"{"version":{"name":"Rustolia 26.3","protocol":777},"#,
    r#""players":{"max":0,"online":0},"#,
    r#""description":{"text":"Rustolia - server list status only"},"#,
    r#""enforcesSecureChat":false}"#,
);
const DISCONNECT: &str =
    r#"{"text":"Rustolia supports server list status only. Gameplay is unavailable."}"#;

// Spigot's ClientIntentionPacket reads up to Short.MAX_VALUE UTF-16 units.
const HOST_UNITS: usize = i16::MAX as usize;
const HOST_BYTES: usize = 3 * HOST_UNITS;
const VARINT_BYTES: usize = 5;
const HANDSHAKE_BYTES: usize = 4 * VARINT_BYTES + HOST_BYTES + 2;

pub(crate) struct Handshake {
    pub host: String,
    pub raw_host: String,
    pub port: u16,
    pub protocol: i32,
    pub transferred: bool,
    pub remote: std::net::SocketAddr,
}

impl Handshake {
    // ServerHandshakePacketListenerImpl rejects unconsumed legacy proxy data
    // even when a listener handled the event. Java split omits trailing empties.
    pub(crate) fn has_legacy_forwarding(&self) -> bool {
        let mut parts = self.raw_host.trim_end_matches('\0').split('\0');
        let Some(address) = parts.nth(1) else {
            return false;
        };
        matches!(parts.count(), 1 | 2)
            && address.len() <= 45
            && address
                .bytes()
                .all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f' | b'.' | b':'))
    }
}

fn intention(mut packet: &[u8]) -> io::Result<(u32, u32, &str, u16)> {
    if varint(&mut packet, VARINT_BYTES)? != 0 {
        return Err(invalid("expected client intention"));
    }
    let protocol_version = varint(&mut packet, VARINT_BYTES)?;
    let length = varint(&mut packet, VARINT_BYTES)? as usize;
    if length > HOST_BYTES || length > packet.len() {
        return Err(invalid("invalid host length"));
    }
    let (host, mut tail) = packet.split_at(length);
    let host = std::str::from_utf8(host).map_err(|_| invalid("invalid host encoding"))?;
    if host.encode_utf16().count() > HOST_UNITS {
        return Err(invalid("host too long"));
    }
    let mut port = [0; 2];
    tail.read_exact(&mut port)?;
    let intent = varint(&mut tail, VARINT_BYTES)?;
    if !tail.is_empty() {
        return Err(invalid("trailing handshake data"));
    }
    Ok((protocol_version, intent, host, u16::from_be_bytes(port)))
}

// Both a status response and a login disconnect use packet 0 + a JSON string.
pub(crate) fn send_json(mut stream: &TcpStream, json: &str) -> io::Result<()> {
    let mut header = vec![0];
    put_varint(&mut header, json.len());
    let mut bytes = Vec::with_capacity(json.len() + 8);
    put_varint(&mut bytes, header.len() + json.len());
    bytes.extend(header);
    bytes.extend_from_slice(json.as_bytes());
    stream.write_all(&bytes)
}

// SpigotConfig.playerSample defaults to 12 on the pinned server.
const SAMPLE_LIMIT: usize = 12;
// ClientboundStatusResponsePacket's lenientJson limit in UTF-16 code units.
const STATUS_LIMIT: usize = i16::MAX as usize;

#[derive(serde::Serialize)]
pub(crate) struct ListedPlayer {
    pub id: String,
    pub name: String,
}

pub(crate) struct StatusPlayers {
    pub maximum: usize,
    pub online: usize,
    pub sample: Vec<ListedPlayer>,
}

type LiveStatus = Arc<dyn Fn(Option<&ServerListPingEvents>) -> String + Send + Sync>;

/// Configuration reloads replace the snapshot. Each ping uses the live population.
#[derive(Clone)]
pub struct StatusResponse {
    json: Option<String>,
    live: Option<LiveStatus>,
}

impl Default for StatusResponse {
    fn default() -> Self {
        Self {
            json: Some(STATUS.to_owned()),
            live: None,
        }
    }
}

impl StatusResponse {
    pub fn from_properties(properties: &ServerProperties) -> io::Result<Self> {
        Self::for_population(properties, 0, None, None, false, || false)
    }

    pub(crate) fn for_population(
        properties: &ServerProperties,
        slots: usize,
        population: Option<Arc<dyn Fn(usize) -> StatusPlayers + Send + Sync>>,
        root: Option<&Path>,
        disable_chat_reporting: bool,
        enforces_secure_chat: impl Fn() -> bool + Send + Sync + 'static,
    ) -> io::Result<Self> {
        if !properties.enable_status {
            return Ok(Self {
                json: None,
                live: None,
            });
        }
        let max = properties.max_players;
        let motd = properties.motd.clone();
        let encode = move |motd: &str,
                           online: usize,
                           max: i64,
                           sample: &[ListedPlayer],
                           favicon: Option<&str>,
                           enforce: bool| {
            let description = if motd.starts_with('{') || motd.starts_with('[') {
                serde_json::from_str::<serde_json::Value>(motd)
                    .ok()
                    .filter(|v| v.is_object() || v.is_array())
                    .unwrap_or_else(|| serde_json::json!({"text": motd}))
            } else {
                serde_json::json!({"text": motd})
            };
            let mut json = serde_json::json!({
                "version": {"name": "Rustolia 26.3", "protocol": VERSION},
                "players": {"max": max, "online": online},
                "description": description,
                "enforcesSecureChat": enforce
            });
            // Canvas ByteBufCodecs adds this field only to a server status
            // object. Include it before budgeting icon and player samples.
            if disable_chat_reporting {
                json["preventsChatReports"] = true.into();
            }
            if !sample.is_empty() {
                json["players"]["sample"] = serde_json::json!(sample);
            }
            if let Some(uri) = favicon {
                json["favicon"] = uri.into();
            }
            json.to_string()
        };
        // Validate the longest count without allocating one response per slot.
        if encode(&motd, slots, i64::from(max), &[], None, false)
            .encode_utf16()
            .count()
            > STATUS_LIMIT
        {
            return Err(invalid("server list response exceeds the protocol limit"));
        }
        let favicon = root.and_then(icon::load).filter(|uri| {
            let fits = encode(&motd, slots, i64::from(max), &[], Some(uri), false)
                .encode_utf16()
                .count()
                <= STATUS_LIMIT;
            if !fits {
                eprintln!(
                    "Ignoring server-icon.png (server list response exceeds the protocol limit)"
                );
            }
            fits
        });
        let render = move |motd: &str, online, max, sample: &[ListedPlayer], enforce| {
            encode(motd, online, max, sample, favicon.as_deref(), enforce)
        };
        let mut snapshot = Self {
            json: Some(render(
                &motd,
                0,
                i64::from(max),
                &[],
                enforces_secure_chat(),
            )),
            live: None,
        };
        if let Some(players) = population {
            let limit = if properties.hide_online_players {
                0
            } else {
                SAMPLE_LIMIT
            };
            snapshot.live = Some(Arc::new(move |ping| {
                let StatusPlayers {
                    online,
                    maximum,
                    mut sample,
                } = players(limit);
                sample.truncate(limit.min(online));
                let enforce = enforces_secure_chat();
                let response = |text: &str, max| {
                    let json = render(text, online, max, &sample, enforce);
                    if !sample.is_empty() && json.encode_utf16().count() > STATUS_LIMIT {
                        return render(text, online, max, &[], enforce);
                    }
                    json
                };
                if let Some(handler) = ping
                    && let Some((text, max)) = handler(ServerListPingEvent {
                        motd: motd.clone(),
                        max_players: u32::try_from(maximum).unwrap_or(u32::MAX),
                        online_players: u32::try_from(online).unwrap_or(u32::MAX),
                    })
                    && text.len() <= STATUS_LIMIT * 3
                {
                    let json = response(&text, i64::from(max));
                    if json.encode_utf16().count() <= STATUS_LIMIT {
                        return json;
                    }
                }
                response(&motd, maximum as i64)
            }));
        }
        Ok(snapshot)
    }

    pub fn json(&self) -> Option<&str> {
        self.json.as_deref()
    }
}

/// Handle one local connection. Login and transfer receive a disconnect
/// immediately. A status client can request JSON once, then optionally ping.
pub fn serve_connection(stream: TcpStream) -> io::Result<()> {
    serve_with_status(stream, &StatusResponse::default())
}

pub fn serve_with_status(stream: TcpStream, status: &StatusResponse) -> io::Result<()> {
    serve(stream, status, None, false, None)
}

pub type Login = dyn Fn(TcpStream) -> io::Result<()> + Send + Sync;

type Incoming = dyn Fn(TcpStream, Handshake) -> io::Result<()> + Send + Sync;

fn serve(
    stream: TcpStream,
    status: &StatusResponse,
    login: Option<&Incoming>,
    accepts_transfers: bool,
    ping: Option<&ServerListPingEvents>,
) -> io::Result<()> {
    let timeout = Some(Duration::from_secs(3));
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    // Do not read ahead into a pipelined login before handing off the socket.
    let packet = frame(&mut &stream, HANDSHAKE_BYTES)?;
    let (version, intent, host, port) = intention(&packet)?;
    match intent {
        1 if status.json().is_none() => return Ok(()),
        1 => {}
        3 if login.is_some() && !accepts_transfers => {
            return send_json(
                &stream,
                r#"{"translate":"multiplayer.disconnect.transfers_disabled"}"#,
            );
        }
        2 | 3 if login.is_some() && version != VERSION => {
            let reason = if (version as i32) < VERSION as i32 {
                r#"{"text":"Outdated client! Please use 26.3"}"#
            } else {
                r#"{"text":"Outdated server! I'm still on 26.3"}"#
            };
            return send_json(&stream, reason);
        }
        2 | 3 if let Some(handler) = login => {
            // PaperNetworkClient.prepareVirtualHost strips FML metadata and a trailing SRV dot.
            let raw_host = host.to_owned();
            let host = host.split('\0').next().unwrap_or_default();
            let request = Handshake {
                protocol: version as i32,
                port,
                remote: stream.peer_addr()?,
                transferred: intent == 3,
                host: host.strip_suffix('.').unwrap_or(host).to_owned(),
                raw_host,
            };
            return handler(stream, request);
        }
        2 | 3 => return send_json(&stream, DISCONNECT),
        _ => return Err(invalid("unknown client intention")),
    }

    let mut input = BufReader::new(&stream);
    let mut replied = false;
    loop {
        if replied && input.fill_buf()?.is_empty() {
            return Ok(());
        }
        let bytes = frame(&mut input, VARINT_BYTES + 8)?;
        let mut payload = bytes.as_slice();
        match varint(&mut payload, VARINT_BYTES)? {
            0 if payload.is_empty() && !replied => {
                let current = status.live.as_ref().map(|render| render(ping));
                let json = current
                    .as_deref()
                    .or(status.json())
                    .expect("status enabled");
                send_json(&stream, json)?;
                replied = true;
            }
            1 => {
                let ping = ServerboundPingRequestPacket::decode(payload)
                    .map_err(|_| invalid("invalid ping request"))?;
                // Pong echoes the exact big-endian long, including its sign bit.
                let mut pong = [0; 10];
                pong[..2].copy_from_slice(&[9, 1]);
                pong[2..].copy_from_slice(&ping.time.to_be_bytes());
                return (&stream).write_all(&pong);
            }
            _ => return Err(invalid("unexpected status packet")),
        }
    }
}

#[test]
fn ping_override_uses_live_counts_and_is_request_local() -> io::Result<()> {
    let properties = ServerProperties::from_bytes(b"motd=Original\n")?;
    let status = StatusResponse::for_population(
        &properties,
        20,
        Some(Arc::new(|_| StatusPlayers {
            maximum: 18,
            online: 3,
            sample: Vec::new(),
        })),
        None,
        false,
        || false,
    )?;
    let render = status.live.unwrap();
    let hook: ServerListPingEvents = Arc::new(|event| {
        assert_eq!(event.motd, "Original");
        assert_eq!((event.max_players, event.online_players), (18, 3));
        Some(("Welcome \"all\"".into(), 42))
    });
    let json: serde_json::Value = serde_json::from_str(&render(Some(&hook)))?;
    assert_eq!(json["description"]["text"], "Welcome \"all\"");
    assert_eq!(json["players"], serde_json::json!({"max":42,"online":3}));
    let unchanged: ServerListPingEvents = Arc::new(|_| None);
    assert_eq!(render(Some(&unchanged)), render(None));
    Ok(())
}
