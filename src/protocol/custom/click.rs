//! Common custom actions, shared by Configuration and Play.
use super::{invalid, read_string, varint};
use crate::nbt::{self, Tag};
use crate::paper_server_runtime::{
    connection::{ConnectionHandle, Phase, click_key},
    dialog::PaperPlayerCustomClickEvent as Click,
    persistence::Tag as Payload,
};
use std::{
    collections::HashMap,
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

type Callback = Arc<dyn Fn(Phase, &Click) + Send + Sync>;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ClickKind {
    Dialog,
    Adventure,
}

struct Stored {
    callback: Callback,
    remaining: Option<u32>,
    start: Instant,
    lifetime: Duration,
}

/// Shared by a server's configuration tasks and their Play listeners.
#[derive(Default)]
pub struct ClickCallbacks {
    listeners: Vec<Callback>,
    callbacks: Mutex<HashMap<(ClickKind, [i32; 4]), Stored>>,
}

impl ClickCallbacks {
    /// Observes every well-formed action before either callback manager runs.
    pub fn listen(&mut self, listener: impl Fn(Phase, &Click) + Send + Sync + 'static) {
        self.listeners.push(Arc::new(listener));
    }

    /// The ID is the four-int UUID stored in the action's compound payload.
    /// None permits unlimited uses until the lifetime elapses.
    pub fn register(
        &self,
        kind: ClickKind,
        id: [i32; 4],
        uses: Option<u32>,
        lifetime: Duration,
        callback: impl Fn(Phase, &Click) + Send + Sync + 'static,
    ) {
        let mut callbacks = self.callbacks.lock().unwrap();
        callbacks.retain(|_, entry| entry.start.elapsed() < entry.lifetime);
        callbacks.insert(
            (kind, id),
            Stored {
                callback: Arc::new(callback),
                remaining: uses,
                start: Instant::now(),
                lifetime,
            },
        );
    }

    fn consume(&self, click: &Click) -> Option<Callback> {
        let kind = match click.key.as_str() {
            "paper:dialog_click_callback" => ClickKind::Dialog,
            "paper:click_callback" => ClickKind::Adventure,
            _ => return None,
        };
        let id = match click.dialog_response()?.payload().get("id")? {
            Payload::IntArray(id) => id.as_slice().try_into().ok()?,
            Payload::List(values) => {
                let [
                    Payload::Int(a),
                    Payload::Int(b),
                    Payload::Int(c),
                    Payload::Int(d),
                ] = values.as_slice()
                else {
                    return None;
                };
                [*a, *b, *c, *d]
            }
            _ => return None,
        };
        let key = (kind, id);
        let mut callbacks = self.callbacks.lock().unwrap();
        let entry = callbacks.get_mut(&key)?;
        if entry.start.elapsed() >= entry.lifetime || entry.remaining == Some(0) {
            callbacks.remove(&key);
            return None;
        }
        let callback = entry.callback.clone();
        if let Some(uses) = &mut entry.remaining {
            *uses -= 1;
            if *uses == 0 {
                callbacks.remove(&key);
            }
        }
        Some(callback)
    }
}

#[derive(Clone)]
pub(crate) struct ClickHandler {
    callbacks: Arc<ClickCallbacks>,
    connection: ConnectionHandle,
}

impl ClickHandler {
    pub(crate) fn new(callbacks: &Arc<ClickCallbacks>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            callbacks: callbacks.clone(),
            connection: ConnectionHandle(NEXT.fetch_add(1, Ordering::Relaxed)),
        }
    }

    pub(crate) fn handle(&self) -> ConnectionHandle {
        self.connection
    }

    pub(crate) fn dispatch(&self, phase: Phase, data: &[u8]) -> io::Result<Click> {
        let click = decode(self.connection, data)?;
        for listener in &self.callbacks.listeners {
            listener(phase, &click);
        }
        // Consume under the manager lock, run user code after releasing it.
        if let Some(callback) = self.callbacks.consume(&click) {
            callback(phase, &click);
        }
        Ok(click)
    }
}

fn decode(connection: ConnectionHandle, mut data: &[u8]) -> io::Result<Click> {
    let key = click_key(read_string(&mut data, 32767)?)
        .ok_or_else(|| invalid("invalid click identifier"))?;
    let size = varint(&mut data, 5)? as usize;
    if size > 65536 || size != data.len() {
        return Err(invalid("invalid click payload length"));
    }
    let tag = nbt::read_network(
        data,
        nbt::Limits {
            max_bytes: 32768,
            max_depth: 16,
            ..Default::default()
        },
    )
    .map_err(|_| invalid("invalid click payload"))?;
    let payload = match tag {
        Tag::End => None,
        tag => Some(payload(&tag)?),
    };
    Ok(Click {
        key,
        connection,
        payload,
    })
}

fn payload(tag: &Tag) -> io::Result<Payload> {
    let text = |s: &nbt::NbtString| {
        String::from_utf16(s.as_utf16()).map_err(|_| invalid("invalid click text"))
    };
    Ok(match tag {
        Tag::End => return Err(invalid("unexpected end tag")),
        Tag::Byte(v) => Payload::Byte(*v),
        Tag::Short(v) => Payload::Short(*v),
        Tag::Int(v) => Payload::Int(*v),
        Tag::Long(v) => Payload::Long(*v),
        Tag::Float(v) => Payload::Float(f32::from_bits(*v)),
        Tag::Double(v) => Payload::Double(f64::from_bits(*v)),
        Tag::ByteArray(v) => Payload::ByteArray(v.clone()),
        Tag::String(v) => Payload::String(text(v)?),
        Tag::List(v) => Payload::List(v.iter().map(payload).collect::<io::Result<_>>()?),
        Tag::Compound(v) => Payload::Compound(
            v.iter()
                .map(|(k, v)| Ok((text(k)?, payload(v)?)))
                .collect::<io::Result<_>>()?,
        ),
        Tag::IntArray(v) => Payload::IntArray(v.clone()),
        Tag::LongArray(v) => Payload::LongArray(v.clone()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::put_varint;

    #[test]
    fn custom_click_enforces_identifier_length_and_nbt_limits() {
        let read = |bytes: &[u8]| decode(ConnectionHandle(1), bytes);
        assert!(read(b"\x01x\x01\x00").unwrap().payload.is_none());
        assert_eq!(read(b"\x00\x01\x00").unwrap().key.as_str(), "minecraft:");
        for malformed in [
            &b"\x01X\x01\x00"[..],
            b"\x01x\x00",
            b"\x01x\x02\x00",
            b"\x01x\x01\x00\x00",
            b"\x01x\x01\xff",
            b"\x01x\x02\x01",
        ] {
            assert!(read(malformed).is_err());
        }
        let mut tag = Tag::Compound(Default::default());
        for _ in 1..17 {
            tag = Tag::List(vec![tag]);
        }
        for tag in [
            tag,
            Tag::ByteArray(vec![0; 32768]),
            Tag::ByteArray(vec![0; 65536]),
        ] {
            let encoded = nbt::write_network(&tag).unwrap();
            let mut body = b"\x01x".to_vec();
            put_varint(&mut body, encoded.len());
            body.extend(encoded);
            assert!(read(&body).is_err());
        }
    }
}
