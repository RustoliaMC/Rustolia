//! Scoped scalar transfers for the login worker and owner-thread upcalls.
use crate::components::Transfer;
use rustolia::play::{LoginDenial, LoginDenialKind, LoginEvent, LoginEvents, LoginMessage};
use std::cell::RefCell;
use std::io;
use std::net::IpAddr;
use std::sync::Arc;

pub(crate) type Dispatch = extern "C" fn(i32, i32, i32, i32, i32) -> i32;
const COMPONENT_LIMIT: usize = 256 * 1024;

struct Exchange {
    id: i32,
    request: Vec<u8>,
    response: Option<(i32, Vec<u8>)>,
}

thread_local! {
    static EXCHANGE: RefCell<Option<Exchange>> = const { RefCell::new(None) };
    static COMPONENT: Transfer = const { Transfer::new() };
}

struct Scope;

impl Drop for Scope {
    fn drop(&mut self) {
        EXCHANGE.set(None);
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

fn dispatch(callback: Dispatch, event: LoginEvent) -> io::Result<Option<LoginDenial>> {
    let (id, x, z) = event.player.map_or((0, 0, 0), |(id, at)| (id, at.x, at.z));
    let connection = event.connection;
    let mut request = Vec::new();
    request.extend(event.profile.id);
    match connection.remote.ip().to_canonical() {
        IpAddr::V4(ip) => {
            request.push(4);
            request.extend(ip.octets());
        }
        IpAddr::V6(ip) => {
            request.push(16);
            request.extend(ip.octets());
        }
    }
    request.extend(connection.remote.port().to_be_bytes());
    request.extend(connection.port.to_be_bytes());
    request.push(u8::from(connection.transferred));
    text(&mut request, &connection.host)?;
    text(&mut request, &event.profile.name)?;
    let properties = event.profile.properties;
    request.extend(
        i32::try_from(properties.len())
            .map_err(io::Error::other)?
            .to_be_bytes(),
    );
    for property in properties {
        text(&mut request, &property.name)?;
        text(&mut request, &property.value)?;
        if let Some(signature) = property.signature {
            text(&mut request, &signature)?;
        } else {
            request.extend((-1i32).to_be_bytes());
        }
    }
    let initial = event.denial.as_ref().map_or(0, result);
    match event.denial.as_ref().map(|denial| &denial.message) {
        Some(LoginMessage::Text(message)) => text(&mut request, message)?,
        Some(LoginMessage::Component(_)) => {
            return Err(io::Error::other("unexpected login component"));
        }
        None => text(&mut request, "")?,
    }
    let length = i32::try_from(request.len()).map_err(io::Error::other)?;
    EXCHANGE.with_borrow_mut(|exchange| {
        if exchange.is_some() {
            return Err(io::Error::other("nested login callback"));
        }
        *exchange = Some(Exchange {
            id,
            request,
            response: None,
        });
        Ok(())
    })?;
    let _scope = Scope;
    let code = callback(id, x, z, initial, length);
    if code == 0 {
        return Ok(None);
    }
    let (returned, bytes) = EXCHANGE
        .with_borrow_mut(|exchange| exchange.as_mut()?.response.take())
        .filter(|(returned, _)| *returned == code)
        .ok_or_else(|| io::Error::other("login callback did not supply a kick message"))?;
    let kind = denial_kind(returned).ok_or_else(|| io::Error::other("invalid login result"))?;
    Ok(Some(LoginDenial {
        kind,
        message: LoginMessage::Component(bytes),
    }))
}

pub(crate) fn events(callback: Dispatch) -> LoginEvents {
    Arc::new(move |event| dispatch(callback, event))
}

pub(crate) fn word(offset: i32) -> i64 {
    EXCHANGE.with_borrow(|exchange| {
        let mut word = [0; 8];
        if let Some(bytes) = exchange
            .as_ref()
            .and_then(|state| state.request.get(offset as usize..))
        {
            let count = bytes.len().min(word.len());
            word[..count].copy_from_slice(&bytes[..count]);
        }
        i64::from_be_bytes(word)
    })
}

pub(crate) fn write(id: i32, mode: i32, offset: i32, word: i64, count: i32) -> Option<i32> {
    denial_kind(mode)?;
    EXCHANGE.with_borrow_mut(|exchange| {
        let state = exchange.as_mut()?;
        if state.id != id || state.response.is_some() {
            return None;
        }
        if let Some(bytes) = COMPONENT
            .with(|transfer| transfer.accept(id, mode, offset, word, count, COMPONENT_LIMIT))?
        {
            if bytes.is_empty() {
                return None;
            }
            state.response = Some((mode, bytes));
        }
        Some(1)
    })
}
