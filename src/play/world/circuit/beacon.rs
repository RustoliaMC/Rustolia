//! BeaconBlockEntity checks up to ten blocks per tick. The previous completed
//! beam, never a partially scanned column, controls the 80 tick aura refresh.
use super::*;
use crate::chunk::{BEACON, Beacon};
use crate::effects::Kind as Power;
use crate::nbt::{Tag, write_network};
use crate::play::{BeaconAction, BeaconEvent};
use crate::protocol::{Packet, pack_position, put_varint};

#[derive(Clone, Copy)]
pub(super) struct Scan {
    pos: Pos,
    next: i32,
    revision: Option<u64>,
    top: i32,
    beam: bool,
    active: bool,
}

impl Scan {
    fn new(pos: Pos) -> Self {
        Self {
            pos,
            next: pos[1],
            revision: None,
            top: pos[1],
            beam: false,
            active: false,
        }
    }

    fn discover(data: &ChunkData) -> Box<[Self]> {
        let mut scans = Vec::new();
        if let Ok(entries) = data.block_entities() {
            for tag in entries {
                let Tag::Compound(fields) = tag else { continue };
                if !matches!(fields.get("id"), Some(Tag::String(id)) if *id == BEACON) {
                    continue;
                }
                if let (Some(&Tag::Int(x)), Some(&Tag::Int(y)), Some(&Tag::Int(z))) =
                    (fields.get("x"), fields.get("y"), fields.get("z"))
                {
                    let pos = [x, y, z];
                    if chunk(pos) == data.pos() && data.beacon(pos).is_ok() {
                        scans.push(Self::new(pos));
                    }
                }
            }
        }
        scans.into_boxed_slice()
    }

    fn check_column(&mut self, data: &ChunkData, registry: &RegistrySnapshot, max_y: i32) -> bool {
        let [x, y, z] = self.pos;
        if self.revision != Some(data.block_revision()) {
            self.revision = Some(data.block_revision());
            // Edits can invalidate a stored surface height. Derive the first
            // free block from this exact revision, once per column change.
            self.top = (y..max_y)
                .rev()
                .find(|&h| {
                    data.block(x, h, z)
                        .is_some_and(|block| !registry.is_air(block))
                })
                .unwrap_or(y)
                + 1;
        }
        for _ in 0..10 {
            if self.next > self.top {
                break;
            }
            if self.next != y
                && self.next < max_y
                && let Some(block) = data.block(x, self.next, z)
                && *block.name() != "minecraft:bedrock"
                && *block.name() != BEACON
                && registry
                    .chunk_metadata(block)
                    .is_none_or(|meta| meta.opacity >= 15)
            {
                // Stained glass and its panes are BeaconBeamBlocks. Their
                // RGB transitions are computed by the client world.
                let name = block.name().to_string_lossy();
                if !name.ends_with("_stained_glass") && !name.ends_with("_stained_glass_pane") {
                    self.beam = false;
                    self.next = y;
                    return true;
                }
            }
            self.next += 1;
        }
        if self.next > self.top {
            self.beam = true;
            self.next = y;
            true
        } else {
            false
        }
    }
}

impl Queue {
    pub(in crate::play::world) fn beacon_change(&mut self, pos: Pos, placed: bool) -> bool {
        let Some(group) = self.beacons.take() else {
            return false;
        };
        let mut scans = group.into_vec();
        let mut deactivate = false;
        scans.retain(|s| {
            if s.pos != pos {
                return true;
            }
            deactivate = s.active && s.beam;
            false
        });
        if placed {
            scans.push(Scan::new(pos));
        }
        self.beacons = Some(scans.into_boxed_slice());
        deactivate
    }
}

fn layers(chunks: &Chunks, live: &TickWorld, [x, y, z]: Pos, min_y: i32) -> Option<i32> {
    let mut levels = 0;
    for step in 1..=4 {
        let by = y - step;
        if by < min_y {
            break;
        }
        for bx in x - step..=x + step {
            for bz in z - step..=z + step {
                let key = chunk([bx, by, bz]);
                if !live.owns(key) {
                    return None;
                }
                let data = chunks.get(&key)?.chunk.read().unwrap();
                let Some(block) = data.block(bx, by, bz) else {
                    return Some(levels);
                };
                let name = block.name();
                if !(*name == "minecraft:iron_block"
                    || *name == "minecraft:gold_block"
                    || *name == "minecraft:diamond_block"
                    || *name == "minecraft:emerald_block"
                    || *name == "minecraft:netherite_block")
                {
                    return Some(levels);
                }
            }
        }
        levels += 1;
    }
    Some(levels)
}

impl mobs::Simulation {
    fn beacon_event(
        &self,
        pos: Pos,
        data: &Arc<ChunkData>,
        player: Option<i32>,
        action: BeaconAction,
    ) -> Option<BeaconAction> {
        let Some(hook) = &self.beacon_events else {
            return Some(action);
        };
        hook(BeaconEvent {
            pos,
            player,
            chunk: data.clone(),
            owner: self.owner.upgrade()?,
            action,
        })
    }

    pub(in crate::play::world) fn beacon_removed(&self, pos: Pos, data: Arc<ChunkData>) {
        self.beacon_event(pos, &data, None, BeaconAction::Active(false));
    }
}

impl Simulation {
    fn beacon_sound(&self, loaded: &Loaded, pos: Pos, name: &str) {
        if let Some(id) = self.registry.id("minecraft:sound_event", name) {
            loaded.effects.block_sound(pos, id, 1., 1., None);
        }
    }

    fn save_beacon(
        &self,
        loaded: &mut Loaded,
        sim: &mobs::Simulation,
        pos: Pos,
        beacon: Beacon,
    ) -> io::Result<()> {
        let mut payload = pack_position(pos).to_be_bytes().to_vec();
        let id = self
            .registry
            .block_entity_id(BEACON)
            .ok_or_else(|| invalid("missing beacon type"))?;
        put_varint(&mut payload, id as usize);
        {
            let mut current = loaded.chunk.write().unwrap();
            let data = Arc::make_mut(&mut current);
            data.set_beacon(pos, beacon)?;
            payload.extend(
                write_network(&data.beacon_update(pos)?)
                    .map_err(|_| invalid("invalid beacon tag"))?,
            );
        }
        self.dirty.mark(chunk(pos), loaded);
        sim.players
            .broadcast_chunk(chunk(pos), [Packet { id: 6, payload }]);
        Ok(())
    }

    pub(super) fn tick_beacons(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        sim: &mobs::Simulation,
        time: i64,
    ) -> io::Result<()> {
        let bounds = sim.dimension.build_range();
        let mut due = Vec::new();
        for (&key, loaded) in chunks.iter_mut() {
            if !loaded.editable || !self.allows_chunk(loaded) || loaded.writing.strong_count() != 0
            {
                continue;
            }
            let group = loaded
                .circuit
                .beacons
                .get_or_insert_with(|| Scan::discover(&loaded.chunk.read().unwrap()));
            if group.is_empty()
                || !live.owns(key)
                || !live.tick_readiness(key).is_some_and(|s| {
                    matches!(
                        s.status,
                        FullChunkStatus::BlockTicking | FullChunkStatus::EntityTicking
                    )
                })
            {
                continue;
            }
            let snapshot = loaded.chunk.read().unwrap();
            for scan in group.iter_mut() {
                let apply = scan.beam && time % 80 == 0;
                let completed = scan.check_column(&snapshot, &self.registry, bounds.end);
                if apply {
                    due.push((scan.pos, completed));
                }
            }
        }
        for (pos, completed) in due {
            let Some(levels) = layers(chunks, live, pos, bounds.start) else {
                continue;
            };
            let loaded = chunks.get_mut(&chunk(pos)).unwrap();
            let Ok(mut beacon) = loaded.chunk.read().unwrap().beacon(pos) else {
                continue;
            };
            let previous = beacon.levels;
            if levels != previous {
                beacon.levels = levels;
                self.save_beacon(loaded, sim, pos, beacon)?;
            }
            let data = loaded.chunk.read().unwrap().clone();
            let active = levels > 0;
            if let Some(scan) = loaded
                .circuit
                .beacons
                .as_deref_mut()
                .and_then(|group| group.iter_mut().find(|s| s.pos == pos))
            {
                scan.active = active;
            }
            if active {
                sim.players.beacon_power(
                    pos,
                    beacon,
                    bounds.end - bounds.start,
                    live,
                    |id, primary, kind, details| match sim.beacon_event(
                        pos,
                        &data,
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
                self.beacon_sound(loaded, pos, "minecraft:block.beacon.ambient");
            }
            if active != (previous > 0) {
                sim.beacon_event(pos, &data, None, BeaconAction::Active(active));
                if completed {
                    self.beacon_sound(
                        loaded,
                        pos,
                        if active {
                            "minecraft:block.beacon.activate"
                        } else {
                            "minecraft:block.beacon.deactivate"
                        },
                    );
                    if active {
                        sim.players.construct_beacon(pos, levels);
                    }
                }
            }
        }
        Ok(())
    }
}

impl World {
    pub(in crate::play) fn select_beacon(
        &self,
        view: &View,
        pos: Pos,
        player: i32,
        primary: Option<Power>,
        secondary: Option<Power>,
    ) -> io::Result<Option<(Beacon, bool)>> {
        let center = view.center;
        let key = chunk(pos);
        if (self.save.is_copy() && !self.in_place_java()) || !visible(center, key) {
            return Ok(None);
        }
        let (mobs, circuit, live) = (self.mobs.clone(), self.circuit.clone(), self.live.clone());
        self.call(center, move |chunks| {
            let (Some(sim), Some(power), Some(loaded)) =
                (mobs.get(), circuit.get(), chunks.get_mut(&key))
            else {
                return Ok(None);
            };
            if !live.owns(key)
                || !loaded.editable
                || !power.allows_chunk(loaded)
                || loaded.writing.strong_count() != 0
                || sim
                    .players
                    .block_user(player, Some(center), pos, 4.)
                    .is_none()
            {
                return Ok(None);
            }
            let data = loaded.chunk.read().unwrap().clone();
            let Ok(mut beacon) = data.beacon_menu(pos) else {
                return Ok(None);
            };
            if !beacon.accepts(primary, secondary) {
                return Err(invalid("invalid beacon selection"));
            }
            let Some(BeaconAction::Change {
                primary,
                secondary,
                consume,
            }) = sim.beacon_event(
                pos,
                &data,
                Some(player),
                BeaconAction::Change {
                    primary,
                    secondary,
                    consume: true,
                },
            )
            else {
                return Ok(None);
            };
            let valid = |kind: &Power| {
                matches!(
                    kind,
                    Power::Speed
                        | Power::Haste
                        | Power::Resistance
                        | Power::JumpBoost
                        | Power::Strength
                        | Power::Regeneration
                )
            };
            beacon.primary = primary.filter(valid);
            beacon.secondary = secondary.filter(valid);
            drop(data);
            power.save_beacon(loaded, sim, pos, beacon)?;
            if loaded
                .circuit
                .beacons
                .as_deref()
                .is_some_and(|group| group.iter().any(|s| s.pos == pos && s.beam))
            {
                power.beacon_sound(loaded, pos, "minecraft:block.beacon.power_select");
            }
            Ok(Some((beacon, consume)))
        })?
    }
}
