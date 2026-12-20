//! JukeboxBlockEntity owns the slot. JukeboxSongPlayer only advances its
//! timer, so the record is still available after the last note.
use super::*;
use crate::chunk::{JUKEBOX, Jukebox};
use crate::chunk_wire::ChunkIds;
use crate::player_data::Item;
use crate::random::RandomSource;

type Pos = [i32; 3];

#[derive(Clone, Copy)]
pub(super) enum Playback {
    Start(u32),
    Stop,
    Silent,
}

impl Playback {
    pub(super) fn publish(
        self,
        sim: &mobs::Simulation,
        chunks: &mut Chunks,
        live: &TickWorld,
        power: Option<&circuit::Simulation>,
        pos @ [x, _, z]: Pos,
    ) {
        let key = ChunkPos::new(x >> 4, z >> 4);
        let Some(loaded) = chunks.get_mut(&key).filter(|_| live.owns(key)) else {
            return;
        };
        // A hopper can remove a finished record and refill the slot in
        // one pass. Invalidate even on a silent extraction so the next
        // song always uses its own length and comparator value.
        loaded.jukeboxes = None;
        loaded.container_changed(pos);
        if let Some(power) = power {
            power.game_event(
                chunks,
                pos.map(|i| f64::from(i) + 0.5),
                "minecraft:block_change",
                None,
            );
        }
        match self {
            Self::Start(song) => {
                let loaded = &chunks[&key];
                let current = loaded
                    .chunk
                    .read()
                    .unwrap()
                    .jukebox(pos, &sim.registry)
                    .ok();
                if current.is_some_and(|j| {
                    j.ticks.is_some() && j.song(&sim.registry).is_some_and(|s| s.id == song)
                }) {
                    loaded.effects.level_event_data(pos, 1010, song);
                }
            }
            Self::Stop => stop(sim, chunks, live, power, pos),
            Self::Silent => {}
        }
    }
}

pub(super) fn drop_origin([x, y, z]: Pos) -> io::Result<[f64; 3]> {
    farming::precipitation::with_level_random(|rng| {
        Ok([
            f64::from(x) + 0.5 + f64::from((rng.next_float() - 0.5) * 0.7),
            f64::from(y) + 1.01,
            f64::from(z) + 0.5 + f64::from((rng.next_float() - 0.5) * 0.7),
        ])
    })
}

impl World {
    pub(in crate::play) fn change_jukebox(
        &self,
        view: &View,
        pos @ [x, y, z]: Pos,
        slot: &roster::Slot,
        record: Option<&Item>,
    ) -> io::Result<bool> {
        let center = view.center;
        let key = ChunkPos::new(x >> 4, z >> 4);
        if !visible(center, key) || self.ground.get().is_none() {
            return Ok(false);
        }
        let (id, uuid) = (slot.id, slot.profile_id);
        let live = self.live.clone();
        let dirty = self.dirty.clone();
        let mobs = self.mobs.clone();
        let circuits = self.circuit.clone();
        let protection = self.spawn_protection.clone();
        let record = record.cloned();
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let (Some(loaded), Some(sim)) = (chunks.get(&key), mobs.get()) else {
                return claim.respond(false);
            };
            if !loaded.editable
                || loaded.writing.strong_count() != 0
                || protection.is_some_and(|p| p.applies(pos, uuid))
                || sim.players.shot_player(id, &live) != Some(uuid)
                || sim
                    .players
                    .block_user(id, Some(center), pos, 1.)
                    .is_none_or(|mode| mode == GameMode::Spectator)
            {
                return claim.respond(false);
            }
            let registry = &ground.registry;
            let mut snapshot = loaded.chunk.read().unwrap().clone();
            let Some(old) = snapshot.block(x, y, z).cloned() else {
                return claim.respond(false);
            };
            let Some(old_id) = registry.block_id(&old) else {
                return claim.respond(false);
            };
            let Ok(current) = snapshot.jukebox(pos, registry) else {
                return claim.respond(false);
            };
            let insert = record.is_some();
            if *old.name() != JUKEBOX
                || current.record.is_some() == insert
                || old.property("has_record").is_some_and(|s| *s == "true") == insert
            {
                return claim.respond(false);
            }
            let next = Jukebox {
                record,
                ticks: insert.then_some(0),
            };
            let state = BlockState::new(JUKEBOX)
                .with_property("has_record", if insert { "true" } else { "false" });
            let data = Arc::make_mut(&mut snapshot);
            if registry.block_id(&state).is_none()
                || data.set_jukebox(pos, &next, registry).is_err()
            {
                return claim.respond(false);
            }
            data.set_block(x, y, z, state.clone())
                .map_err(io::Error::other)?;
            let drops = match current.record {
                Some(item) => {
                    ground.prepare(chunks, ground::Source::Mob(drop_origin(pos)?), vec![item])?
                }
                None => Vec::new(),
            };
            // Publish the slot and its ejected item under one player delivery.
            // Generic game events and redstone callbacks run after releasing it.
            claim.commit(|| {
                let loaded = chunks.get_mut(&key).unwrap();
                loaded.replace(snapshot);
                dirty.mark(key, loaded);
                loaded.publish(pos, &old, &state);
                if !drops.is_empty() {
                    ground.publish(drops);
                }
                Ok(true)
            })?;
            let power = circuits.get();
            let playback = match next.song(registry) {
                Some(song) => Playback::Start(song.id),
                None if current.ticks.is_some() => Playback::Stop,
                None => Playback::Silent,
            };
            playback.publish(sim, chunks, &live, power, pos);
            if let Some(power) = power {
                power.notify(chunks, ground, pos, Some(old_id))?;
                if insert {
                    power.block_event(chunks, pos, "minecraft:block_change", uuid, &old);
                }
            }
            Ok(())
        })
    }
}

pub(super) fn stop(
    sim: &mobs::Simulation,
    chunks: &Chunks,
    live: &TickWorld,
    power: Option<&circuit::Simulation>,
    pos @ [x, _, z]: Pos,
) {
    if let Some(radius) = power.map_or(Some(10), |p| {
        p.jukebox_event(chunks, pos, "minecraft:jukebox_stop_play")
    }) {
        sim.dance_allays(chunks, live, pos, false, radius);
    }
    if let Some(loaded) = chunks.get(&ChunkPos::new(x >> 4, z >> 4)) {
        loaded.effects.level_event(pos, 1011);
    }
}

pub(super) fn tick(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    live: &TickWorld,
    ground: &ground::Ground,
    power: Option<&circuit::Simulation>,
) -> io::Result<()> {
    let mut events = Vec::new();
    let mut eggs = Vec::new();
    for &key in chunks.ticking_keys().iter() {
        let Some(loaded) = chunks.visible.get_mut(&key) else {
            continue;
        };
        if !live.owns(key)
            || !loaded.editable
            || (loaded.copied && !ground.in_place_java)
            || loaded.writing.strong_count() != 0
            || !live.tick_readiness(key).is_some_and(|c| {
                matches!(
                    c.status,
                    FullChunkStatus::BlockTicking | FullChunkStatus::EntityTicking
                )
            })
        {
            continue;
        }
        if let Some(power) = power {
            farming::sniffer::advance(loaded, power, &mut eggs)?;
        }
        if loaded.jukeboxes.as_ref().is_some_and(Vec::is_empty) {
            continue;
        }
        // Loading restores the clock without replaying the initial sound.
        let mut published = loaded.chunk.write().unwrap();
        let active = loaded
            .jukeboxes
            .get_or_insert_with(|| published.playing_jukeboxes(&ground.registry));
        if active.is_empty() {
            continue;
        }
        let data = Arc::make_mut(&mut published);
        active.retain(|&(pos, end)| {
            if !data.block(pos[0], pos[1], pos[2]).is_some_and(|s| {
                *s.name() == JUKEBOX && s.property("has_record").is_some_and(|v| *v == "true")
            }) {
                return false;
            }
            let Some(before) = data.advance_jukebox(pos, end) else {
                return false;
            };
            if before >= end {
                events.push((pos, false));
                return false;
            }
            if before % 20 == 0 {
                events.push((pos, true));
            }
            true
        });
        drop(published);
        sim.dirty.mark(key, loaded);
    }
    if let Some(power) = power {
        farming::sniffer::hatch(sim, chunks, ground, power, eggs)?;
    }
    for (pos @ [x, y, z], playing) in events {
        if !playing {
            stop(sim, chunks, live, power, pos);
            if let Some(power) = power {
                power.jukebox_stopped(chunks, ground, pos)?;
            }
            continue;
        }
        if let Some(radius) = power.map_or(Some(10), |p| {
            p.jukebox_event(chunks, pos, "minecraft:jukebox_play")
        }) {
            sim.dance_allays(chunks, live, pos, true, radius);
        }
        if let Some(note) = ground
            .registry
            .id("minecraft:particle_type", "minecraft:note")
        {
            let color =
                farming::precipitation::with_level_random(|r| Ok(r.next_bounded(4) as f32 / 24.))?;
            farming::particle(
                &sim.players,
                note,
                [
                    f64::from(x) + 0.5,
                    f64::from(y) + f64::from(1.2_f32),
                    f64::from(z) + 0.5,
                ],
                [color, 0., 0., 1., 1., 1.],
                0,
            );
        }
    }
    Ok(())
}

#[test]
fn completion_clears_only_the_clock_and_refill_restarts_at_zero() -> io::Result<()> {
    use crate::nbt::{Compound, Tag};
    let mut data = ChunkData::new_flat(ChunkPos::new(0, 0), 4, 1, &[], "minecraft:plains").unwrap();
    let pos = [1, 64, 2];
    data.set_block(
        1,
        64,
        2,
        BlockState::new(JUKEBOX).with_property("has_record", "true"),
    )
    .map_err(io::Error::other)?;
    let timer = "ticks_since_song_started";
    let mut fields = Compound::new();
    fields.insert("id", Tag::String(JUKEBOX.into()));
    fields.insert(
        "RecordItem",
        Item::new("minecraft:music_disc_cat", 1)?.compound(None),
    );
    fields.insert(timer, Tag::Long(1));
    data.install_template_record(pos, fields)?;
    assert_eq!(data.advance_jukebox(pos, 2), Some(1));
    assert_eq!(data.advance_jukebox(pos, 2), Some(2));
    assert_eq!(data.advance_jukebox(pos, 2), None);
    let mut slot = data.tile_record(pos, JUKEBOX)?.clone();
    assert!(slot.get("RecordItem").is_some());
    assert!(slot.get(timer).is_none());
    slot.insert(
        "RecordItem",
        Item::new("minecraft:music_disc_13", 1)?.compound(None),
    );
    slot.insert(timer, Tag::Long(0));
    data.replace_tile_record(pos, JUKEBOX, slot)?;
    assert_eq!(data.advance_jukebox(pos, 4), Some(0));
    assert_eq!(
        data.tile_record(pos, JUKEBOX)?.get(timer),
        Some(&Tag::Long(1))
    );
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn comparator_follows_the_disc_even_when_stopped() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut player = Jukebox::default();
    assert_eq!(player.signal(&registry), 0);
    for (id, signal) in [
        ("minecraft:music_disc_13", 1),
        ("minecraft:music_disc_cat", 2),
    ] {
        player.record = Some(Item::new(id, 1)?);
        for ticks in [Some(0), None] {
            player.ticks = ticks;
            assert_eq!(player.signal(&registry), signal);
        }
    }
    Ok(())
}
