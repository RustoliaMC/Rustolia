// SPDX-License-Identifier: GPL-3.0-only
// Pyramid traversal adapted from Pumpkin contributors, 8fd9194, block/entities/beacon.rs.
//! Region-local aura dispatch. The circuit clocks own ordinary beams,
//! conduit frame validation, attack targets, sounds and sulfur vents.
#![forbid(unsafe_code)]
use super::*;
use crate::chunk::BEACON;
use crate::chunk_wire::ChunkIds;
use crate::nbt::write_network;
use crate::play::{BeaconAction, BeaconEvent};
use crate::protocol::{Packet, pack_position, put_varint};

type Pos = [i32; 3];

fn pyramid([x, y, z]: Pos, min: i32, mut base: impl FnMut(Pos) -> Option<bool>) -> Option<i32> {
    for level in 1..=4 {
        let by = y - level;
        if by < min {
            return Some(level - 1);
        }
        for bx in x - level..=x + level {
            for bz in z - level..=z + level {
                if !base([bx, by, bz])? {
                    return Some(level - 1);
                }
            }
        }
    }
    Some(4)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Beam {
    Ordinary,
    Tinted,
    Blocked,
}

fn opaque(name: &str) -> Beam {
    match name {
        "minecraft:tinted_glass" => Beam::Tinted,
        "minecraft:bedrock" | "minecraft:glass" | BEACON => Beam::Ordinary,
        n if n.ends_with("_stained_glass") || n.ends_with("_stained_glass_pane") => Beam::Ordinary,
        _ => Beam::Blocked,
    }
}

fn column(blocks: impl Iterator<Item = Beam>) -> Beam {
    let mut result = Beam::Ordinary;
    for block in blocks {
        match block {
            Beam::Blocked => return Beam::Blocked,
            Beam::Tinted => result = Beam::Tinted,
            Beam::Ordinary => {}
        }
    }
    result
}

impl World {
    pub(in crate::play) fn mounted_machine_snapshot(
        &self,
        view: &View,
        pos: [i32; 3],
    ) -> io::Result<Option<Arc<ChunkData>>> {
        let key = ChunkPos::new(pos[0] >> 4, pos[2] >> 4);
        if !self.in_place_java() || view.chunk(key).is_none() {
            return Ok(None);
        }
        self.call(view.center, move |chunks| {
            let loaded = chunks.get(&key)?;
            (loaded.editable && loaded.writing.strong_count() == 0)
                .then(|| loaded.chunk.read().unwrap().clone())
        })
    }
}

pub(super) fn tick(
    power: &circuit::Simulation,
    chunks: &mut Chunks,
    live: &TickWorld,
    sim: &mobs::Simulation,
    ground: &ground::Ground,
    time: i64,
) -> io::Result<()> {
    // Keep one conduit pulse and one mob damage transaction per clock.
    if time % 80 == 0 {
        tinted(power, chunks, live, sim)?;
    }
    power.tick_conduits(chunks, live, sim, ground, time)
}

// Light opacity makes tinted glass opaque to the incremental circuit
// scanner. Only take over beams which that scanner cannot service.
fn tinted(
    power: &circuit::Simulation,
    chunks: &mut Chunks,
    live: &TickWorld,
    sim: &mobs::Simulation,
) -> io::Result<()> {
    let bounds = sim.dimension.build_range();
    let mut due = Vec::new();
    for &key in chunks.ticking_keys().iter() {
        let Some(loaded) = chunks.visible.get_mut(&key) else {
            continue;
        };
        if !live.owns(key)
            || !loaded.editable
            || !power.allows_chunk(loaded)
            || loaded.writing.strong_count() != 0
            || !live.tick_readiness(key).is_some_and(|s| {
                matches!(
                    s.status,
                    FullChunkStatus::BlockTicking | FullChunkStatus::EntityTicking
                )
            })
        {
            continue;
        }
        loaded.tick_entities.refresh(&loaded.chunk);
        if loaded.tick_entities.beacons.is_empty() {
            continue;
        }
        let data = loaded.chunk.read().unwrap();
        for &pos @ [x, y, z] in &loaded.tick_entities.beacons {
            if !bounds.contains(&y) {
                continue;
            }
            let beam = column((y + 1..bounds.end).filter_map(|h| {
                let b = data.block(x, h, z)?;
                if sim
                    .registry
                    .chunk_metadata(b)
                    .is_some_and(|m| m.opacity < 15)
                {
                    return None;
                }
                Some(opaque(&b.name().to_string_lossy()))
            }));
            if beam == Beam::Tinted
                && let Ok(beacon) = data.beacon(pos)
            {
                due.push((key, pos, beacon));
            }
        }
    }
    for (key, pos, mut beacon) in due {
        let Some(levels) = pyramid(pos, bounds.start, |[x, y, z]| {
            let cell = ChunkPos::new(x >> 4, z >> 4);
            if !live.owns(cell) {
                return None;
            }
            let data = chunks.get(&cell)?.chunk.read().unwrap();
            Some(data.block(x, y, z).is_some_and(|b| {
                matches!(
                    b.name().to_string_lossy().as_str(),
                    "minecraft:iron_block"
                        | "minecraft:gold_block"
                        | "minecraft:diamond_block"
                        | "minecraft:emerald_block"
                        | "minecraft:netherite_block"
                )
            }))
        }) else {
            continue;
        };
        let loaded = chunks.get_mut(&key).unwrap();
        // Drop any previously completed clear beam before the ordinary pass.
        loaded.circuit.beacon_change(pos, true);
        let previous = beacon.levels;
        if previous != levels {
            beacon.levels = levels;
            let mut payload = pack_position(pos).to_be_bytes().to_vec();
            put_varint(
                &mut payload,
                sim.registry
                    .block_entity_id(BEACON)
                    .ok_or_else(|| invalid("missing beacon type"))? as usize,
            );
            {
                let mut current = loaded.chunk.write().unwrap();
                let data = Arc::make_mut(&mut current);
                data.set_beacon(pos, beacon)?;
                payload.extend(
                    write_network(&data.beacon_update(pos)?)
                        .map_err(|_| invalid("invalid beacon update"))?,
                );
            }
            sim.dirty.mark(key, loaded);
            sim.players
                .broadcast_chunk(key, [Packet { id: 6, payload }]);
        }
        let snapshot = loaded.chunk.read().unwrap().clone();
        let event = |player, action| {
            let Some(hook) = &sim.beacon_events else {
                return Some(action);
            };
            hook(BeaconEvent {
                pos,
                player,
                chunk: snapshot.clone(),
                owner: sim.owner.upgrade()?,
                action,
            })
        };
        if (previous > 0) != (levels > 0) {
            let _ = event(None, BeaconAction::Active(levels > 0));
            if levels > 0 {
                sim.players.construct_beacon(pos, levels);
            }
        }
        if levels > 0 {
            sim.players.beacon_power(
                pos,
                beacon,
                0,
                live,
                |id, primary, kind, details| match event(
                    Some(id),
                    BeaconAction::Effect {
                        primary,
                        kind,
                        details,
                    },
                )? {
                    BeaconAction::Effect { kind, details, .. } => Some((kind, details)),
                    _ => None,
                },
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_complete_contiguous_layers_count() {
        for tier in 0..=4 {
            assert_eq!(
                pyramid([0, 64, 0], 0, |[x, y, z]| Some(
                    y >= 64 - tier || x != 64 - y || z != 64 - y
                )),
                Some(tier)
            );
        }
        assert_eq!(pyramid([0, 64, 0], 62, |_| Some(true)), Some(2));
        assert_eq!(pyramid([0, 64, 0], 0, |_| None), None);
    }
    #[test]
    fn nether_roof_and_glass_pass_but_stone_stops_beam() {
        let roof = [
            "minecraft:glass",
            "minecraft:red_stained_glass",
            "minecraft:bedrock",
        ];
        assert_eq!(column(roof.into_iter().map(opaque)), Beam::Ordinary);
        let glass = opaque("minecraft:tinted_glass");
        assert_eq!(
            column([glass, opaque("minecraft:bedrock")].into_iter()),
            Beam::Tinted
        );
        assert_eq!(
            column([glass, opaque("minecraft:stone")].into_iter()),
            Beam::Blocked
        );
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn owner_tick_delivers_frame_and_pyramid_pulses() -> io::Result<()> {
        use crate::effects::Kind;
        let root = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let (mut world, executor) = World::open(root.path(), TickRate::new(50.).unwrap())?;
        world.registry = Some(registry.clone());
        world.install_ground(
            root.path(),
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        world.time = Some(time::Time::start(root.path(), &registry, &world, None)?);
        world.install_circuit(false, 1_000_000, None);
        let mut roster = Roster::default();
        roster.configure_limit(8, None, Default::default());
        world.install_mobs(
            root.path(),
            registry,
            roster.entities(),
            &PlaySettings::default(),
            false,
        )?;
        let (view, _) = world.watch(CENTER)?;
        let mut slots = Vec::new();
        for distance in [0u8, 31, 32, 95, 96] {
            let slot = roster
                .reserve(
                    &world,
                    &Profile {
                        name: format!("Aura{distance}"),
                        id: [distance + 1; 16],
                        properties: Vec::new(),
                    },
                )?
                .unwrap();
            slot.stage(
                roster::Pose {
                    pos: [40.5, 100. + f64::from(distance), 40.5],
                    ..Default::default()
                },
                Default::default(),
                GameMode::Survival,
                Default::default(),
            );
            slot.set_mob_active(true);
            slots.push(slot);
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while roster.entities().mob_targets().len() != slots.len() {
            assert!(Instant::now() < deadline);
            world.call(CENTER, |_| ())?;
        }
        let control = world.live.control(CENTER).unwrap();
        control.post(crate::tick::Action::Pause).unwrap();
        while !control.is_frozen() {
            assert!(Instant::now() < deadline);
            world.call(CENTER, |_| ())?;
        }
        let pulse = |time| {
            let (power, live, mobs, ground) = (
                world.circuit.clone(),
                world.live.clone(),
                world.mobs.clone(),
                world.ground.clone(),
            );
            world.call(CENTER, move |chunks| {
                tick(
                    power.get().unwrap(),
                    chunks,
                    &live,
                    mobs.get().unwrap(),
                    ground.get().unwrap(),
                    time,
                )
            })?
        };
        let mut rings = Vec::new();
        for x in -2i32..=2 {
            for y in -2i32..=2 {
                for z in -2i32..=2 {
                    let p = [40 + x, 100 + y, 40 + z];
                    if x.abs().max(y.abs()).max(z.abs()) < 2 {
                        let b = if p == [40, 100, 40] {
                            BlockState::new("minecraft:conduit")
                                .with_property("waterlogged", "true")
                        } else {
                            BlockState::new("minecraft:water").with_property("level", "0")
                        };
                        world.set_block(&view, p, b)?;
                    } else if [x, y, z].contains(&0) {
                        rings.push(p);
                    }
                }
            }
        }
        assert_eq!(rings.len(), 42);
        for (i, p) in rings.into_iter().enumerate() {
            world.set_block(&view, p, BlockState::new("minecraft:sea_lantern"))?;
            if matches!(i + 1, 15 | 16 | 41 | 42) {
                pulse(39)?;
                assert!(slots.iter().all(|slot| !slot.effects.take_conduit_power()));
                pulse(40)?;
                let hits: Vec<_> = slots
                    .iter()
                    .map(|slot| slot.effects.take_conduit_power())
                    .collect();
                let radius = if i + 1 < 16 { 0 } else { (i + 1) / 7 * 16 };
                assert_eq!(hits, [0, 31, 32, 95, 96].map(|d| d < radius));
            }
        }
        world.set_block(&view, [41, 100, 40], BlockState::new("minecraft:air"))?;
        pulse(40)?;
        assert!(!slots[0].effects.take_conduit_power());

        let pos = [40, 110, 40];
        world.set_block(&view, pos, BlockState::new(BEACON))?;
        world.set_block(
            &view,
            [40, 111, 40],
            BlockState::new("minecraft:tinted_glass"),
        )?;
        world.call(CENTER, move |chunks| {
            let mut data = chunks[&CENTER].chunk.write().unwrap();
            let mut beacon = data.beacon(pos)?;
            beacon.primary = Some(Kind::Speed);
            beacon.secondary = Some(Kind::Speed);
            Arc::make_mut(&mut data).set_beacon(pos, beacon)
        })??;
        for level in 1..=4 {
            for x in 40 - level..=40 + level {
                for z in 40 - level..=40 + level {
                    world.set_block(
                        &view,
                        [x, 110 - level, z],
                        BlockState::new("minecraft:iron_block"),
                    )?;
                }
            }
            pulse(79)?;
            assert!(slots[0].effects.take_beacon_power().is_empty());
            pulse(80)?;
            let effects = slots[0].effects.take_beacon_power();
            assert_eq!(effects.len(), 1);
            assert_eq!(effects[0].0, Kind::Speed);
            assert_eq!(effects[0].1.duration, (9 + level * 2) * 20);
            assert_eq!(effects[0].1.amplifier, u8::from(level == 4));
            assert_eq!(
                slots[1].effects.take_beacon_power().len(),
                usize::from(level >= 2)
            );
        }
        drop(view);
        executor.shutdown().unwrap();
        Ok(())
    }
}

#[test]
fn discovery_tracks_block_entity_only_writes() {
    let key = ChunkPos::new(0, 0);
    let data = ChunkData::new_flat(
        key,
        0,
        1,
        &[(1, BlockState::new(BEACON))],
        "minecraft:plains",
    )
    .unwrap();
    let snapshot = Snapshot::new(Arc::new(data), false);
    let mut entities = TickEntities::default();
    entities.refresh(&snapshot);
    assert!(entities.beacons.is_empty());

    let pos = [1, 0, 1];
    {
        let mut data = snapshot.write().unwrap();
        Arc::make_mut(&mut data).place_beacon(pos).unwrap();
        assert_eq!(data.block_revision(), 0);
    }
    entities.refresh(&snapshot);
    assert_eq!(entities.beacons, [pos]);

    {
        let mut data = snapshot.try_write().unwrap();
        Arc::make_mut(&mut data).remove_beacon(pos).unwrap();
        assert_eq!(data.block_revision(), 0);
    }
    entities.refresh(&snapshot);
    assert!(entities.beacons.is_empty());
}
