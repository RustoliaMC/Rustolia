//! NoteBlock.playNote emits a vibration immediately. Its later block event
//! consults the current state, then lets Paper change or cancel the sound.
use super::*;
use crate::protocol::{Packet, sound};
use crate::random::RandomSource;
use crate::redstone::{music, offset};

// A circuit callback may already be inside an entity operation. Resolve
// entity listeners at the owner handoff, outside the publication lock.
pub(in crate::play::world) struct Tone {
    pub order: i64,
    pub pos: Pos,
    pub tick: i64,
    pub player: Option<i32>,
    pub source: Option<[u8; 16]>,
    pub radius: i32,
}

impl World {
    pub(in crate::play) fn strike_note(
        &self,
        view: &View,
        pos: Pos,
        expected: &BlockState,
        player: i32,
    ) -> io::Result<bool> {
        let Some(sim) = self.circuit.get() else {
            return Ok(false);
        };
        if *expected.name() != music::NOTE || !visible(view.center, chunk(pos)) {
            return Ok(false);
        }
        let Some(id) = sim.registry.block_id(expected) else {
            return Ok(false);
        };
        let circuits = self.circuit.clone();
        self.call(view.center, move |chunks| {
            let power = circuits.get().unwrap();
            if power.read(chunks, pos) != Some(id)
                || chunks[&chunk(pos)].writing.strong_count() != 0
            {
                return Ok(false);
            }
            power.note(chunks, pos, Some(player));
            Ok(true)
        })?
    }
}

impl Simulation {
    pub(super) fn note(&self, chunks: &mut Chunks, pos: Pos, player: Option<i32>) {
        let Some(state) = self
            .read(chunks, pos)
            .and_then(|id| self.registry.block_state(id))
        else {
            return;
        };
        if state.name != music::NOTE
            || music::instrument(state) < music::HEAD
                && !self
                    .read(chunks, offset(pos, 1))
                    .and_then(|id| self.registry.block_metadata(id))
                    .is_some_and(|meta| meta.is_air)
        {
            return;
        }
        self.queue_note(chunks.get_mut(&chunk(pos)).unwrap(), pos);
        self.game_event(
            chunks,
            pos.map(|v| f64::from(v) + 0.5),
            "minecraft:note_block_play",
            player,
        );
    }

    pub(super) fn play_note(
        &self,
        chunks: &Chunks,
        sim: &mobs::Simulation,
        pos: Pos,
    ) -> io::Result<()> {
        const RECORDS: u8 = 2;
        let Some(state) = self
            .read(chunks, pos)
            .and_then(|id| self.registry.block_state(id))
            .filter(|state| state.name == music::NOTE)
        else {
            return Ok(());
        };
        let loaded = &chunks[&chunk(pos)];
        let original = music::instrument(state);
        let note = state
            .pairs()
            .find(|(k, _)| *k == "note")
            .and_then(|(_, value)| value.parse::<u8>().ok())
            .unwrap_or_default();
        let (instrument, note) = if let Some(callback) = &sim.note_events {
            let Some(owner) = self.owner.upgrade() else {
                return Ok(());
            };
            let event = crate::play::NoteEvent {
                pos,
                instrument: original,
                note,
                chunk: loaded.chunk.read().unwrap().clone(),
                owner,
            };
            let Some((instrument @ 0..=26, note @ 0..=24)) = callback(event) else {
                return Ok(());
            };
            (instrument, note)
        } else {
            (original, note)
        };
        let pitch = if original < music::HEAD {
            2f64.powf((f64::from(note) - 12.) / 12.) as f32
        } else {
            1.
        };
        let center = pos.map(|n| f64::from(n) + 0.5);
        let custom = original == music::CUSTOM_HEAD;
        let name = if custom {
            loaded.chunk.read().unwrap().note_sound(offset(pos, 1))
        } else {
            music::sound(instrument)
        };
        let Some(name) = name else { return Ok(()) };
        let seed = farming::precipitation::with_level_random(|rng| Ok(rng.next_long()))?;
        let payload = if custom {
            sound::direct(&name, RECORDS, center, 3., pitch, seed)
        } else {
            let Some(id) = self.registry.id("minecraft:sound_event", &name) else {
                return Ok(());
            };
            sound::packet(id, RECORDS, center, 3., pitch, seed)
        };
        sim.players.broadcast(
            center,
            48.,
            Packet {
                id: sound::SOUND,
                payload,
            },
        );
        loaded
            .effects
            .block_event(&self.registry, pos, music::NOTE, 0, 0);
        Ok(())
    }
}
