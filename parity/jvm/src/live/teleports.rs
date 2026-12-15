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
