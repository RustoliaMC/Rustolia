//! Dynamic game-event listeners use the Allay's eye position, not its
//! feet. Snapshot first, run any plugin vibration vote without a state lock,
//! then update only the still-present entity on this owner.
use super::*;
use crate::play::{GameEvent, PlateEntity};
use crate::redstone::music::PLAY;

impl Simulation {
    pub(in crate::play::world) fn allays_hear(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        tone: circuit::Tone,
    ) {
        let [x, _, z] = tone.pos;
        let key = ChunkPos::new(x >> 4, z >> 4);
        if !live.owns(key) {
            return;
        }
        let min = tone.pos.map(|v| (v - tone.radius) >> 4);
        let max = tone.pos.map(|v| (v + tone.radius) >> 4);
        let origin = tone.pos.map(|v| f64::from(v) + 0.5);
        let mut accepted = Vec::new();
        for group in self.mob_snapshot(key) {
            for mob in group.iter() {
                if mob.kind != Kind::Allay
                    || mob.health <= 0.
                    || mob.allay.listener.as_ref().is_some_and(|l| l.traveling())
                {
                    continue;
                }
                let eyes = mob.eyes();
                let pos = eyes.map(|v| v.floor() as i32);
                let cell = mob.pose.chunk();
                if !live.owns(cell)
                    || !(0..3).all(|i| (min[i]..=max[i]).contains(&(pos[i] >> 4)))
                    || (0..3).map(|i| (pos[i] - tone.pos[i]).pow(2)).sum::<i32>() > 16 * 16
                {
                    continue;
                }
                let Some(loaded) = chunks.get(&cell).filter(|c| c.editable && !c.copied) else {
                    continue;
                };
                let cancelled = mob
                    .allay
                    .listener
                    .as_ref()
                    .is_some_and(|l| !l.accepts(self.dimension, tone.pos));
                if let Some(dispatch) = &self.game_events {
                    let Some(owner) = self.owner.upgrade() else {
                        return;
                    };
                    let event = GameEvent {
                        pos,
                        origin,
                        owner,
                        listener: true,
                        cancelled,
                        radius: tone.radius,
                        source: tone.player.map(PlateEntity::Player),
                        name: PLAY,
                        chunk: loaded.chunk.read().unwrap().clone(),
                    };
                    if dispatch(event).is_none() {
                        continue;
                    }
                } else if cancelled {
                    continue;
                }
                if !circuit::occluded(chunks, tone.pos, pos) {
                    let distance = (0..3)
                        .map(|i| (eyes[i] - origin[i]).powi(2))
                        .sum::<f64>()
                        .sqrt();
                    accepted.push((cell, mob.id, mob.uuid, distance as f32));
                }
            }
        }
        if accepted.is_empty() {
            return;
        }
        let mut state = self.state.lock().unwrap();
        for (cell, id, uuid, distance) in accepted {
            let Some(group) = state.by_chunk.get_mut(&cell) else {
                continue;
            };
            if let Some(mob) = Arc::make_mut(group)
                .iter_mut()
                .find(|m| m.id == id && m.uuid == uuid && m.health > 0.)
            {
                let listener = mob.allay.listener.get_or_insert_with(Default::default);
                listener.propose(tone.tick, tone.pos, distance, tone.source);
            }
        }
    }
}
