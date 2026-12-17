//! Each queued transfer retains a numeric future ID and a guarded upcall.
//! Registration closes the gate before the shared Java arena is released.
use super::{ffi, live_access};
use rustolia::level::BuiltinDimension;
use rustolia::play::{PlayerLocation, TeleportCause};
use std::sync::{Arc, RwLock};

#[derive(Default)]
pub(crate) struct Completions {
    closed: Arc<RwLock<bool>>,
}

impl Completions {
    pub(crate) fn close(&self) {
        *self.closed.write().unwrap_or_else(|e| e.into_inner()) = true;
    }
}

// SAFETY: this library owns the exported ABI. The callback is the lifetime-
// bounded stub owned by PluginLauncher, and never receives Rust references.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_player_teleport(
    id: i32,
    dimension: i32,
    x: f64,
    y: f64,
    z: f64,
    yaw: f32,
    pitch: f32,
    reason: i32,
    token: i64,
    complete: Option<extern "C" fn(i64, i32)>,
) -> i32 {
    ffi(|| {
        let live = live_access()?;
        let cause = match reason {
            0..=10 => TeleportCause::Api(reason as u8),
            _ => return None,
        };
        live.dimension(dimension)?;
        let world = match dimension {
            0 => BuiltinDimension::Overworld,
            1 => BuiltinDimension::Nether,
            2 => BuiltinDimension::End,
            _ => return None,
        };
        let location = PlayerLocation {
            pos: [x, y, z],
            rotation: [yaw, pitch],
        };
        let callback = complete?;
        let gate = live.teleports.closed.clone();
        let accepted = live.players.teleport(
            id,
            world,
            location,
            cause,
            Box::new(move |placed| {
                let closed = gate.read().unwrap_or_else(|e| e.into_inner());
                if !*closed {
                    callback(token, i32::from(placed));
                }
            }),
        );
        Some(i32::from(accepted))
    })
}

type Complete = extern "C" fn(i64, i32);

struct Request {
    gate: Arc<RwLock<bool>>,
    token: i64,
    callback: Option<Complete>,
}

impl Request {
    fn notify(&mut self, result: i32) {
        if let Some(callback) = self.callback.take() {
            let closed = self.gate.read().unwrap_or_else(|e| e.into_inner());
            if !*closed {
                callback(self.token, result);
            }
        }
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        self.notify(0);
    }
}

fn uuid(hi: i64, lo: i64) -> [u8; 16] {
    let mut uuid = [0; 16];
    uuid[..8].copy_from_slice(&hi.to_be_bytes());
    uuid[8..].copy_from_slice(&lo.to_be_bytes());
    uuid
}

// SAFETY: the callback is a shared-arena upcall guarded by Completions.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_entity_teleport_prepare(
    dimension: i32,
    id: i32,
    hi: i64,
    lo: i64,
    token: i64,
    complete: Option<Complete>,
) -> i32 {
    ffi(|| {
        let live = live_access()?;
        let world = live.dimension(dimension)?;
        let mut request = Request {
            gate: live.teleports.closed.clone(),
            token,
            callback: complete,
        };
        Some(i32::from(world.plugin_entity_owner_task(
            id,
            uuid(hi, lo),
            move |owned| {
                request.notify(if owned { -2 } else { 0 });
            },
        )))
    })
}

// SAFETY: the callback is a shared-arena upcall guarded by Completions.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_entity_teleport_enqueue(
    source: i32,
    id: i32,
    hi: i64,
    lo: i64,
    destination: i32,
    x: f64,
    y: f64,
    z: f64,
    yaw: f32,
    pitch: f32,
    token: i64,
    complete: Option<Complete>,
) -> i32 {
    ffi(|| {
        let live = live_access()?;
        let origin = live.dimension(source)?;
        let target = live.dimension(destination)?;
        let mut request = Request {
            gate: live.teleports.closed.clone(),
            token,
            callback: complete,
        };
        let location = rustolia::auxiliary::EntityPose {
            pos: [x, y, z],
            rotation: [yaw, pitch],
            ..Default::default()
        };
        Some(i32::from(origin.plugin_entity_teleport_async(
            id,
            uuid(hi, lo),
            target.dimension(),
            location,
            move |placed| request.notify(placed),
        )))
    })
}

// SAFETY: this library owns this symbol and it takes no pointers.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_world_entity_uuid(dimension: i32, hi: i64, lo: i64) -> i32 {
    ffi(|| {
        let live = live_access()?;
        let world = live.dimension(dimension)?;
        let uuid = uuid(hi, lo);
        Some(
            world
                .plugin_entities(0)
                .into_iter()
                .find(|view| view.uuid == uuid)
                .map_or(0, |view| view.id),
        )
    })
}
