use super::{ChunkData, Frame, TickWorld, live_access};
use crate::commands::Dispatch;
use rustolia::auxiliary::EntityPose;
use rustolia::play::{SlimeSpawnEvents, SlimeSpawnReason, SlimeSplitEvents};
use std::sync::Arc;

struct Slime {
    id: i32,
    kind: &'static str,
    uuid: [u8; 16],
    pose: EntityPose,
    size: u8,
    health: f32,
}

impl Slime {
    fn send(
        self,
        callback: Dispatch,
        owner: Arc<TickWorld>,
        chunk: Arc<ChunkData>,
        action: i32,
        value: i32,
    ) -> Option<String> {
        let live = live_access()?;
        let center = self.pose.chunk();
        if chunk.pos() != center {
            return None;
        }
        let mut data = Vec::with_capacity(92);
        data.extend(i32::from(self.size).to_be_bytes());
        data.extend(value.to_be_bytes());
        data.extend(self.id.to_be_bytes());
        super::animals::write_mob(
            &live,
            &mut data,
            self.uuid,
            self.kind,
            self.pose,
            self.health,
        )?;
        Frame::local(&live, &owner, chunk)?.event_reply(&live.players, callback, -1, action, data)
    }
}

pub(super) fn provider(callback: Dispatch) -> SlimeSplitEvents {
    Arc::new(move |event| {
        let slime = Slime {
            id: event.id,
            kind: event.kind,
            uuid: event.uuid,
            pose: event.pose,
            size: event.size,
            health: 0.,
        };
        slime
            .send(callback, event.owner, event.chunk, 68, event.count)?
            .parse()
            .ok()
    })
}

pub(super) fn spawning(callback: Dispatch) -> SlimeSpawnEvents {
    Arc::new(move |event| {
        let reason = match event.reason {
            SlimeSpawnReason::Command => 0,
            SlimeSpawnReason::SpawnerEgg => 1,
            SlimeSpawnReason::Spawner => 2,
            SlimeSpawnReason::PotionEffect => 3,
            SlimeSpawnReason::SlimeSplit => 4,
            SlimeSpawnReason::Natural => 5,
            SlimeSpawnReason::DispenseEgg => 6,
        };
        let slime = Slime {
            id: event.id,
            kind: event.kind,
            uuid: event.uuid,
            pose: event.pose,
            size: event.size,
            health: event.health,
        };
        slime
            .send(callback, event.owner, event.chunk, 71, reason)
            .as_deref()
            == Some("allow")
    })
}
