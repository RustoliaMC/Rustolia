//! Scoped scalar transfers for the login worker and owner-thread upcalls.
use crate::components::Transfer;
use rustolia::play::{
    AdmissionAccess, LoginDecision, LoginDenial, LoginDenialKind, LoginEvent, LoginMessage,
    LoginProfileEvents,
};
use rustolia::protocol::online::{
    AuthenticatedProfile, HandshakeDecision, LoginCookies, ProfileProperty,
};
use std::cell::RefCell;
use std::io;
use std::net::IpAddr;
use std::sync::Arc;

pub(crate) type Dispatch = extern "C" fn(i32, i32, i32, i32, i32) -> i32;
const COMPONENT_LIMIT: usize = 256 * 1024;

// Negative selectors are separate from the initial PlayerLoginEvent result.
const HANDSHAKE: i32 = -1;
const VERIFY: i32 = -2;
const UPDATE: i32 = -3;
const SIGN_COMMAND: i32 = -4;
const HANDLED: i32 = 5;
const REJECT: i32 = 6;
const EDIT: i32 = 7;
const PROFILE_EDIT: i32 = 8;
const LIVE_PROFILE: i32 = 9;

struct Exchange {
    id: i32,
    request: Vec<u8>,
    response: Option<(i32, Vec<u8>)>,
    transfer: Transfer,
}

thread_local! {
    static COOKIES: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
    static PROFILE_TRANSFER: RefCell<Option<Transfer>> = const { RefCell::new(None) };
    static EXCHANGE: RefCell<Vec<Exchange>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn cookie_session() -> Option<i32> {
    COOKIES.get()
}

struct Scope;

impl Drop for Scope {
    fn drop(&mut self) {
        EXCHANGE.with_borrow_mut(|stack| stack.pop());
    }
}

fn result(denial: &LoginDenial) -> i32 {
    match denial.kind {
        LoginDenialKind::Full => 1,
        LoginDenialKind::Ban | LoginDenialKind::Ip => 2,
        LoginDenialKind::Whitelist => 3,
        LoginDenialKind::Other => 4,
    }
}

fn denial_kind(code: i32) -> Option<LoginDenialKind> {
    match code {
        1 => Some(LoginDenialKind::Full),
        2 => Some(LoginDenialKind::Ban),
        3 => Some(LoginDenialKind::Whitelist),
        4 => Some(LoginDenialKind::Other),
        _ => None,
    }
}

fn text(request: &mut Vec<u8>, value: &str) -> io::Result<()> {
    let length = i32::try_from(value.len()).map_err(io::Error::other)?;
    request.extend(length.to_be_bytes());
    request.extend(value.as_bytes());
    Ok(())
}

fn write_socket(request: &mut Vec<u8>, remote: std::net::SocketAddr) {
    match remote.ip().to_canonical() {
        IpAddr::V4(ip) => {
            request.push(4);
            request.extend(ip.octets());
        }
        IpAddr::V6(ip) => {
            request.push(16);
            request.extend(ip.octets());
        }
    }
    request.extend(remote.port().to_be_bytes());
}

fn dispatch(callback: Dispatch, event: LoginEvent) -> io::Result<LoginDecision> {
    let (id, x, z) = event.player.map_or((0, 0, 0), |(id, at)| (id, at.x, at.z));
    let connection = event.connection;
    let mut request = Vec::new();
    request.extend(event.profile.id);
    write_socket(&mut request, connection.remote);
    write_socket(&mut request, event.raw_remote);
    text(&mut request, &event.hostname)?;
    request.extend(connection.port.to_be_bytes());
    request.push(u8::from(connection.transferred));
    text(&mut request, &connection.host)?;
    write_profile(&mut request, &event.profile)?;
    let initial = event.denial.as_ref().map_or(0, result);
    match event.denial.as_ref().map(|denial| &denial.message) {
        Some(LoginMessage::Text(message)) => text(&mut request, message)?,
        Some(LoginMessage::Component(bytes)) => {
            request.extend((-1i32).to_be_bytes());
            request.extend(bytes);
        }
        None => text(&mut request, "")?,
    }
    let previous = COOKIES.replace(LoginCookies::for_peer(event.raw_remote));
    let response = exchange(callback, id, x, z, initial, request);
    COOKIES.set(previous);
    let (returned, bytes) = response?;
    match returned {
        0 => Ok(LoginDecision {
            denial: None,
            profile: None,
        }),
        PROFILE_EDIT if event.player.is_none() => Ok(LoginDecision {
            denial: None,
            profile: Some(read_profile(&bytes)?),
        }),
        _ => {
            let kind = denial_kind(returned).ok_or_else(|| io::Error::other("invalid login result"))?;
            Ok(LoginDecision {
                denial: Some(LoginDenial {
                    kind,
                    message: LoginMessage::Component(bytes),
                }),
                profile: None,
            })
        }
    }
}

fn read_profile(mut bytes: &[u8]) -> io::Result<AuthenticatedProfile> {
    fn invalid() -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, "invalid profile response")
    }

    fn fixed<const N: usize>(bytes: &mut &[u8]) -> io::Result<[u8; N]> {
        bytes
            .split_off(..N)
            .and_then(|value| value.try_into().ok())
            .ok_or_else(invalid)
    }

    fn number(bytes: &mut &[u8]) -> io::Result<i32> {
        fixed(bytes).map(i32::from_be_bytes)
    }

    fn string(bytes: &mut &[u8], size: i32) -> io::Result<String> {
        let size = usize::try_from(size).map_err(|_| invalid())?;
        String::from_utf8(bytes.split_off(..size).ok_or_else(invalid)?.to_vec())
            .map_err(|_| invalid())
    }

    fn read_text(bytes: &mut &[u8]) -> io::Result<String> {
        let size = number(bytes)?;
        string(bytes, size)
    }

    let id = fixed(&mut bytes)?;
    let name = read_text(&mut bytes)?;
    let count = number(&mut bytes)?;
    if !(0..=16).contains(&count) {
        return Err(invalid());
    }
    let mut properties = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let name = read_text(&mut bytes)?;
        let value = read_text(&mut bytes)?;
        let size = number(&mut bytes)?;
        let signature = if size == -1 {
            None
        } else {
            Some(string(&mut bytes, size)?)
        };
        properties.push(ProfileProperty {
            name,
            value,
            signature,
        });
    }
    if !bytes.is_empty() {
        return Err(invalid());
    }
    Ok(AuthenticatedProfile {
        id,
        name,
        properties,
    })
}

fn write_profile(request: &mut Vec<u8>, profile: &AuthenticatedProfile) -> io::Result<()> {
    text(request, &profile.name)?;
    let properties = &profile.properties;
    request.extend(
        i32::try_from(properties.len())
            .map_err(io::Error::other)?
            .to_be_bytes(),
    );
    for property in properties {
        text(request, &property.name)?;
        text(request, &property.value)?;
        if let Some(signature) = &property.signature {
            text(request, signature)?;
        } else {
            request.extend((-1i32).to_be_bytes());
        }
    }
    Ok(())
}

fn exchange(
    callback: Dispatch,
    id: i32,
    x: i32,
    z: i32,
    initial: i32,
    request: Vec<u8>,
) -> io::Result<(i32, Vec<u8>)> {
    let length = i32::try_from(request.len()).map_err(io::Error::other)?;
    // A listener can call OfflinePlayer.setWhitelisted from inside any event.
    EXCHANGE.with_borrow_mut(|stack| {
        if stack.len() >= 32 {
            return Err(io::Error::other("too many nested admission events"));
        }
        stack.push(Exchange {
            id,
            request,
            response: None,
            transfer: Transfer::new(),
        });
        Ok(())
    })?;
    let _scope = Scope;
    let code = callback(id, x, z, initial, length);
    if code == 0 || (code == 1 && initial == UPDATE) {
        return Ok((code, Vec::new()));
    }
    EXCHANGE
        .with_borrow_mut(|stack| stack.last_mut()?.response.take())
        .filter(|(returned, _)| *returned == code)
        .ok_or_else(|| io::Error::other("missing admission response"))
}

fn handshake(
    callback: Dispatch,
    host: &str,
    remote: IpAddr,
    cancelled: bool,
) -> io::Result<HandshakeDecision> {
    let mut request = vec![u8::from(cancelled)];
    text(&mut request, host)?;
    text(&mut request, &remote.to_string())?;
    let (code, bytes) = exchange(callback, 0, 0, 0, HANDSHAKE, request)?;
    match code {
        0 => Ok(HandshakeDecision::Default),
        HANDLED => Ok(HandshakeDecision::Handled(serde_json::from_slice(&bytes)?)),
        REJECT => Ok(HandshakeDecision::Reject(
            String::from_utf8(bytes).map_err(io::Error::other)?,
        )),
        _ => Err(io::Error::other("invalid handshake response")),
    }
}

fn verify(
    callback: Dispatch,
    profile: &AuthenticatedProfile,
    enabled: bool,
    allowed: bool,
    op: bool,
    message: &str,
) -> io::Result<Option<LoginMessage>> {
    let mut request = profile.id.to_vec();
    write_profile(&mut request, profile)?;
    request.extend([u8::from(enabled), u8::from(allowed), u8::from(op)]);
    text(&mut request, message)?;
    match exchange(callback, 0, 0, 0, VERIFY, request)? {
        (0, _) => Ok(None),
        (3, bytes) => Ok(Some(LoginMessage::Component(bytes))),
        _ => Err(io::Error::other("invalid whitelist decision")),
    }
}

fn update(callback: Dispatch, uuid: [u8; 16], name: &str, add: bool) -> io::Result<bool> {
    let mut request = uuid.to_vec();
    text(&mut request, name)?;
    request.push(u8::from(add));
    Ok(exchange(callback, 0, 0, 0, UPDATE, request)?.0 == 1)
}

fn sign_command(
    callback: Dispatch,
    id: i32,
    [x, y, z]: [i32; 3],
    front: bool,
    command: &str,
) -> io::Result<Option<String>> {
    let mut request = y.to_be_bytes().to_vec();
    request.push(u8::from(front));
    text(&mut request, command)?;
    match exchange(callback, id, x, z, SIGN_COMMAND, request)? {
        (0, _) => Ok(None),
        (EDIT, bytes) => Ok(Some(String::from_utf8(bytes).map_err(io::Error::other)?)),
        _ => Err(io::Error::other("invalid sign command decision")),
    }
}

pub(crate) fn events(callback: Dispatch) -> LoginProfileEvents {
    let live = crate::plugins::live_access().expect("login events require a live server");
    assert!(AdmissionAccess::install_extra_events(
        &live.world.scheduler(),
        Arc::new(move |host, remote, cancelled| {
            let decision = handshake(callback, host, remote, cancelled)?;
            if !matches!(decision, HandshakeDecision::Reject(_)) {
                LoginCookies::begin_admission();
            }
            Ok(decision)
        }),
        Arc::new(move |profile, enabled, allowed, op, message| verify(
            callback, profile, enabled, allowed, op, message
        )),
        Arc::new(move |uuid, name, add| update(callback, uuid, name, add)),
        Arc::new(move |id, pos, front, command| sign_command(callback, id, pos, front, command)),
    ));
    Arc::new(move |event| dispatch(callback, event))
}

pub(crate) fn word(offset: i32) -> i64 {
    EXCHANGE.with_borrow(|exchange| {
        let mut word = [0; 8];
        if let Some(bytes) = exchange
            .last()
            .and_then(|state| state.request.get(offset as usize..))
        {
            let count = bytes.len().min(word.len());
            word[..count].copy_from_slice(&bytes[..count]);
        }
        i64::from_be_bytes(word)
    })
}

pub(crate) fn write(id: i32, mode: i32, offset: i32, word: i64, count: i32) -> Option<i32> {
    if mode == LIVE_PROFILE {
        let bytes = PROFILE_TRANSFER.with_borrow_mut(|transfer| {
            if offset == 0 {
                *transfer = Some(Transfer::new());
            }
            let result = transfer.as_mut()?.accept(id, mode, offset, word, count, COMPONENT_LIMIT);
            if !matches!(result, Some(None)) {
                transfer.take();
            }
            result
        })?;
        return match bytes {
            Some(bytes) => {
                let profile = read_profile(&bytes).ok()?;
                let live = crate::plugins::live_access()?;
                live.players.set_display_profile(id, profile).then_some(1)
            }
            None => Some(1),
        };
    }
    if !matches!(mode, HANDLED | REJECT | EDIT | PROFILE_EDIT) {
        denial_kind(mode)?;
    }
    EXCHANGE.with_borrow_mut(|exchange| {
        let state = exchange.last_mut()?;
        if state.id != id || state.response.is_some() {
            return None;
        }
        if let Some(bytes) =
            state
                .transfer
                .accept(id, mode, offset, word, count, COMPONENT_LIMIT)?
        {
            if bytes.is_empty() {
                return None;
            }
            state.response = Some((mode, bytes));
        }
        Some(1)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn respond(id: i32, mode: i32, bytes: &[u8]) -> i32 {
        for (index, chunk) in bytes.chunks(8).enumerate() {
            let mut word = [0; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            if write(
                id,
                mode,
                (index * 8) as i32,
                i64::from_be_bytes(word),
                chunk.len() as i32,
            ) != Some(1)
            {
                return -1;
            }
        }
        if write(id, mode, bytes.len() as i32, 0, 0) == Some(1) {
            mode
        } else {
            -1
        }
    }

    fn request(length: i32) -> Vec<u8> {
        (0..length)
            .step_by(8)
            .flat_map(|offset| word(offset).to_be_bytes())
            .take(length as usize)
            .collect()
    }

    #[test]
    fn handshake_transfers_raw_host_remote_and_forwarded_identity() -> io::Result<()> {
        extern "C" fn callback(id: i32, _: i32, _: i32, action: i32, len: i32) -> i32 {
            if action != HANDSHAKE || request(len) != b"\x01\0\0\0\x05a.\0xy\0\0\0\x09127.0.0.1" {
                return -1;
            }
            respond(id, HANDLED, br#"{"address":"2001:db8::4","hostname":"example.test","uuid":[1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16],"properties":[{"name":"textures","value":"abc","signature":"sig"}]}"#)
        }
        let HandshakeDecision::Handled(result) =
            handshake(callback, "a.\0xy", "127.0.0.1".parse().unwrap(), true)?
        else {
            panic!("missing handshake override")
        };
        assert_eq!(result.hostname.as_deref(), Some("example.test"));
        assert_eq!(result.address, Some("2001:db8::4".parse().unwrap()));
        assert_eq!(result.uuid.unwrap()[15], 16);
        assert_eq!(
            result.properties.unwrap()[0].signature.as_deref(),
            Some("sig")
        );
        Ok(())
    }

    #[test]
    fn nested_membership_veto_preserves_whitelist_component_exchange() -> io::Result<()> {
        extern "C" fn callback(id: i32, _: i32, _: i32, action: i32, len: i32) -> i32 {
            let input = request(len);
            if action == UPDATE && input.ends_with(b"Guest\x01") {
                return 0;
            }
            if action != VERIFY || !input.ends_with(b"Guest\0\0\0\0\x01\0\0\0\0\0\x04deny") {
                return -1;
            }
            if !matches!(update(callback, [1; 16], "Guest", true), Ok(false))
                || request(len) != input
            {
                return -1;
            }
            respond(id, 3, b"\x08\0\x01X")
        }
        let profile = AuthenticatedProfile {
            name: "Guest".into(),
            id: [1; 16],
            properties: Vec::new(),
        };
        let result = verify(callback, &profile, true, false, false, "deny")?;
        assert_eq!(
            result,
            Some(LoginMessage::Component(b"\x08\0\x01X".to_vec()))
        );
        assert_eq!(word(0), 0);
        Ok(())
    }

    #[test]
    fn prelogin_returns_the_edited_identity_and_signed_properties() -> io::Result<()> {
        extern "C" fn callback(id: i32, _: i32, _: i32, initial: i32, len: i32) -> i32 {
            if id != 0 || initial != 0 || !request(len).ends_with(b"Guest\0\0\0\0\0\0\0\0") {
                return -1;
            }
            let data = b"\0\0\0\0\x10\0\0\0\0\0\0\0\0\0\0\x02\0\0\0\x06Edited\0\0\0\x01\0\0\0\x08textures\0\0\0\x04data\0\0\0\x03sig";
            respond(id, PROFILE_EDIT, data)
        }

        let remote = "127.0.0.1:25565".parse().unwrap();
        let event = LoginEvent {
            profile: AuthenticatedProfile {
                name: "Guest".into(),
                id: [1; 16],
                properties: Vec::new(),
            },
            connection: rustolia::play::ConnectionInfo {
                remote,
                host: "localhost".into(),
                port: 25565,
                protocol: 777,
                transferred: false,
                latency: 0,
                locale: "en_us".into(),
                view_distance: 2,
                chat_visibility: 0,
                chat_colors: true,
                skin_parts: 0,
                main_hand: 1,
                text_filtering: false,
                allow_listing: false,
                particles: 0,
            },
            raw_remote: remote,
            hostname: "localhost:25565".into(),
            player: None,
            denial: None,
        };
        let decision = dispatch(callback, event)?;
        assert!(decision.denial.is_none());
        let profile = decision.profile.expect("missing replacement");
        assert_eq!(profile.name, "Edited");
        assert_eq!(profile.id[15], 2);
        assert_eq!(
            profile.properties,
            [ProfileProperty {
                name: "textures".into(),
                value: "data".into(),
                signature: Some("sig".into()),
            }]
        );
        Ok(())
    }

    #[test]
    fn sign_command_keeps_coordinates_side_and_unicode_replacement() -> io::Result<()> {
        extern "C" fn callback(id: i32, x: i32, z: i32, action: i32, len: i32) -> i32 {
            if (id, x, z, action) != (12, -99, 40, SIGN_COMMAND) {
                return -1;
            }
            match request(len).as_slice() {
                b"\0\0\0@\x01\0\0\0\x06/say a" => respond(id, EDIT, "/say 🍏".as_bytes()),
                b"\0\0\0@\0\0\0\0\x06/say a" => 0,
                _ => -1,
            }
        }
        let run = |front| sign_command(callback, 12, [-99, 64, 40], front, "/say a");
        assert_eq!(run(true)?.as_deref(), Some("/say 🍏"));
        assert_eq!(run(false)?, None);
        Ok(())
    }
}
