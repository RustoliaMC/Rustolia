//! Owner-local charging, Nether spawn binding and bad respawn explosions.
mod water;
use super::*;
use crate::chunk_wire::ChunkIds;
use crate::level::BuiltinDimension;
use crate::player_data::Item;

const ANCHOR: &str = "minecraft:respawn_anchor";

pub(in crate::play) enum AnchorUse {
    Pass,
    Activate,
    Charge { consume: bool },
}

fn charges(state: &BlockState) -> Option<u8> {
    if *state.name() != ANCHOR {
        return None;
    }
    match state.property("charges") {
        None => Some(0), // A bare palette entry is the default state.
        Some(level) => level.to_string_lossy().parse().ok().filter(|n| *n <= 4),
    }
}

pub(super) fn charged(state: &BlockState) -> Option<BlockState> {
    let level = charges(state)?;
    (level < 4).then(|| {
        state
            .clone()
            .with_property("charges", (level + 1).to_string())
    })
}

impl AnchorUse {
    pub(in crate::play) fn decide(
        state: &BlockState,
        hand: u32,
        main: Option<&Item>,
        off: Option<&Item>,
        creative: bool,
    ) -> Self {
        let Some(level) = charges(state) else {
            return Self::Pass;
        };
        let fuel = |item: Option<&Item>| {
            item.is_some_and(|s| s.count > 0 && s.id == "minecraft:glowstone")
        };
        if level < 4 {
            if fuel(if hand == 0 { main } else { off }) {
                return Self::Charge { consume: !creative };
            }
            // PASS bypasses useWithoutItem and permits the main item's own use.
            if hand == 0 && fuel(off) {
                return Self::Pass;
            }
        }
        if hand == 0 && level > 0 {
            Self::Activate
        } else {
            Self::Pass
        }
    }
}

/// Keep the source owner available through a cross-chunk landing or listener
/// redirect. Dropping a proposal before placement never spends a charge.
pub(in crate::play) struct AnchorCharge {
    source: Arc<Window>,
    pos: [i32; 3],
    expected: BlockState,
}

impl View {
    pub(in crate::play) fn anchor_charge(
        &self,
        pos: [i32; 3],
        expected: &BlockState,
    ) -> AnchorCharge {
        AnchorCharge {
            source: self.window.clone(),
            pos,
            expected: expected.clone(),
        }
    }
}

impl World {
    pub(in crate::play) fn deplete_anchor(&self, charge: AnchorCharge) -> io::Result<bool> {
        let AnchorCharge {
            source,
            pos: pos @ [x, y, z],
            expected,
        } = charge;
        let key = ChunkPos::new(x >> 4, z >> 4);
        let Some(level) = charges(&expected).filter(|level| *level > 0) else {
            return Ok(false);
        };
        if self.dimension() != BuiltinDimension::Nether
            || self.copied()
            || !Arc::ptr_eq(&source.live, &self.live)
            || key != source.center
        {
            return Ok(false);
        }
        let dirty = self.dirty.clone();
        let ground = self.ground.clone();
        let circuit = self.circuit.clone();
        self.call(key, move |chunks| {
            let _ticket = source;
            let Some(loaded) = chunks.get_mut(&key) else {
                return Ok(false);
            };
            if !loaded.editable || loaded.copied || loaded.writing.strong_count() != 0 {
                return Ok(false);
            }
            let Some(ground) = ground.get() else {
                return Ok(false);
            };
            let Some(old_id) = ground.registry.block_id(&expected) else {
                return Ok(false);
            };
            let next = expected
                .clone()
                .with_property("charges", (level - 1).to_string());
            {
                let mut snapshot = loaded.chunk.write().unwrap();
                // A replacement, recharge or writer acquired during the event
                // takes precedence over the captured pre-event state.
                if snapshot.block(x, y, z) != Some(&expected)
                    || !snapshot.bed_space(pos)
                    || ground.registry.block_id(&next).is_none()
                {
                    return Ok(false);
                }
                Arc::make_mut(&mut snapshot)
                    .set_block(x, y, z, next.clone())
                    .map_err(io::Error::other)?;
            }
            dirty.mark(key, loaded);
            loaded.broadcast(pos, &expected, &next, false);
            if let Some(power) = circuit.get()
                && let Err(error) = power.notify(chunks, ground, pos, Some(old_id))
            {
                eprintln!("Respawn anchor redstone update failed at {pos:?}: {error}");
            }
            Ok(true)
        })?
    }

    pub(in crate::play) fn can_bind_anchor(
        &self,
        view: &View,
        pos: [i32; 3],
        slot: &roster::Slot,
        expected: &BlockState,
    ) -> io::Result<bool> {
        if self.dimension() != BuiltinDimension::Nether
            || charges(expected).unwrap_or_default() == 0
        {
            return Ok(false);
        }
        self.edit_anchor(view, pos, slot, expected, None)
    }

    pub(in crate::play) fn charge_anchor(
        &self,
        view: &View,
        pos: [i32; 3],
        slot: &roster::Slot,
        expected: &BlockState,
    ) -> io::Result<bool> {
        let Some(next) = charged(expected) else {
            return Ok(false);
        };
        self.edit_anchor(view, pos, slot, expected, Some(next))
    }

    pub(in crate::play) fn activate_anchor(
        &self,
        view: &View,
        pos: [i32; 3],
        slot: &roster::Slot,
        expected: &BlockState,
    ) -> io::Result<bool> {
        // The Nether alone has RESPAWN_ANCHOR_WORKS in the vanilla
        // dimension presets. Both other presets use the water calculator.
        if self.dimension() == BuiltinDimension::Nether
            || charges(expected).unwrap_or_default() == 0
        {
            return Ok(false);
        }
        self.edit_anchor(
            view,
            pos,
            slot,
            expected,
            Some(BlockState::new("minecraft:air")),
        )
    }

    pub(in crate::play) fn detonate_bed(
        &self,
        view: &View,
        slot: &roster::Slot,
        bed: crate::chunk::Bed,
    ) -> io::Result<bool> {
        // PlayerBedFailEnterEvent may request an explosion outside the
        // default dimension rule. Straw uses a separate non-explosive removal.
        if bed.straw() {
            return Ok(false);
        }
        let [_, head] = bed.states();
        self.edit_anchor(
            view,
            bed.head,
            slot,
            &head,
            Some(BlockState::new("minecraft:air")),
        )
    }

    fn edit_anchor(
        &self,
        view: &View,
        pos @ [x, y, z]: [i32; 3],
        slot: &roster::Slot,
        expected: &BlockState,
        next: Option<BlockState>,
    ) -> io::Result<bool> {
        let center = view.center;
        let key = ChunkPos::new(x >> 4, z >> 4);
        if !Arc::ptr_eq(&self.live, &view.window.live)
            || !visible(center, key)
            || self.registry.is_none()
            || self.copied()
            || self.ground.get().is_none()
        {
            return Ok(false);
        }
        let live = self.live.clone();
        let liquid = self.liquid.clone();
        let mobs = self.mobs.clone();
        let old = expected.clone();
        let (id, uuid) = (slot.id, slot.profile_id);
        let dirty = self.dirty.clone();
        let power = self.circuit.clone();
        let protection = self.spawn_protection.clone();
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let Some(loaded) = chunks.get(&key) else {
                return claim.respond(false);
            };
            if !loaded.editable
                || loaded.copied
                || loaded.writing.strong_count() != 0
                || protection.is_some_and(|p| p.applies(pos, uuid))
                || loaded
                    .effects
                    .recipients
                    .get()
                    .and_then(|p| p.block_user(id, Some(center), pos, 1.))
                    .is_none()
            {
                return claim.respond(false);
            }
            let mut snapshot = loaded.chunk.read().unwrap().clone();
            let registry = &ground.registry;
            let Some(old_id) = registry.block_id(&old) else {
                return claim.respond(false);
            };
            if snapshot.block(x, y, z) != Some(&old) {
                return claim.respond(false);
            }
            let Some(next) = next else {
                return claim.respond(snapshot.bed_space(pos));
            };
            if registry.block_id(&next).is_none() {
                return claim.respond(false);
            }
            let bed = crate::chunk::Bed::from_half(pos, &old);
            let activation = if *next.name() == "minecraft:air" {
                let (Some(flow), Some(sim), Some(circuit)) =
                    (liquid.get(), mobs.get(), power.get())
                else {
                    return claim.respond(false);
                };
                let Some(water) = water::ready(pos, registry, &flow.tables, chunks, &live) else {
                    return claim.respond(false);
                };
                let protected = water && bed.is_none();
                if !snapshot.bed_space(pos)
                    || (!protected
                        && registry
                            .block_metadata(old_id)
                            .is_none_or(|s| s.blast.is_none()))
                {
                    return claim.respond(false);
                }
                Some((flow, sim, circuit, protected))
            } else {
                None
            };
            Arc::make_mut(&mut snapshot)
                .set_block(x, y, z, next.clone())
                .map_err(io::Error::other)?;
            // BedBlock removes the head and foot before sampling cover.
            // Reserve the other writer before exchanging either half.
            let partner = if bed.is_some() {
                let Some(other) = bed_pair::PartnerEdit::prepare(
                    chunks,
                    Arc::make_mut(&mut snapshot),
                    pos,
                    &old,
                    &next,
                    registry,
                )?
                else {
                    return claim.respond(false);
                };
                Some(other)
            } else {
                None
            };
            let extra = partner
                .as_ref()
                .map(|e| (e.pos, registry.block_id(&e.previous)));
            claim.commit(|| {
                let loaded = chunks.get_mut(&key).unwrap();
                *loaded.chunk.write().unwrap() = snapshot;
                dirty.mark(key, loaded);
                Ok(true)
            })?;
            let loaded = chunks.get_mut(&key).unwrap();
            if let Some((flow, sim, circuit, protected)) = activation {
                loaded.broadcast(pos, &old, &next, false);
                if let Some(other) = partner {
                    let [x, _, z] = other.pos;
                    let partner_key = ChunkPos::new(x >> 4, z >> 4);
                    other.publish(chunks);
                    if partner_key != key {
                        dirty.mark(partner_key, &chunks[&partner_key]);
                    }
                }
                if let Some((other, Some(prior))) = extra {
                    for result in [
                        flow.notify(chunks, ground, other),
                        circuit.notify(chunks, ground, other, Some(prior)),
                        circuit.support_loss(chunks, ground, other, prior),
                    ] {
                        if let Err(err) = result {
                            eprintln!("Bed support update at {other:?} failed: {err}");
                        }
                    }
                }
                // The receipt is final. Run every consequence in order, even
                // if an earlier notification failed. Claim::finish returns
                // the committed result, so report any failures on this owner.
                for (effect, result) in [
                    ("fluid update", flow.notify(chunks, ground, pos)),
                    (
                        "redstone update",
                        circuit.notify(chunks, ground, pos, Some(old_id)),
                    ),
                    (
                        "support loss",
                        circuit.support_loss(chunks, ground, pos, old_id),
                    ),
                    (
                        "explosion",
                        farming::blast::detonate(sim, chunks, ground, flow, pos, old_id, protected),
                    ),
                ] {
                    if let Err(error) = result {
                        eprintln!("Respawn block {effect} failed at {pos:?}: {error}");
                    }
                }
                return Ok(());
            }
            if let Some(sound) = registry.id(
                "minecraft:sound_event",
                "minecraft:block.respawn_anchor.charge",
            ) {
                loaded.effects.block_sound(pos, sound, 1., 1., None);
            }
            loaded.broadcast(pos, &old, &next, false);
            if let Some(power) = power.get()
                && let Err(error) = power.notify(chunks, ground, pos, Some(old_id))
            {
                eprintln!("Respawn anchor redstone update failed at {pos:?}: {error}");
            }
            Ok(())
        })
    }
}

#[test]
#[ignore = "requires JDK 25 and assembled Canvas classes"]
fn anchor_hands_charge_and_consumption_match_canvas() -> io::Result<()> {
    let trace = farming::comparisons::canvas(
        "parity/anchor/trace.gradle",
        ":canvas-server:rustoliaAnchorTrace",
    )?;
    let stick = Item::new("stick", 2)?;
    let fuel = Item::new("glowstone", 2)?;
    let items = [None, Some(&stick), Some(&fuel)];
    assert_eq!(trace.lines().count(), 180);
    for line in trace.lines() {
        let fields: Vec<_> = line.split_ascii_whitespace().collect();
        let [level, hand, main, off, creative, expected, after, left] = fields[..] else {
            panic!("unexpected row {line}");
        };
        let state = BlockState::new(ANCHOR).with_property("charges", level);
        let hand = hand.parse().unwrap();
        let main = items[main.parse::<usize>().unwrap()];
        let off = items[off.parse::<usize>().unwrap()];
        let count = (if hand == 0 { main } else { off }).map_or(0, |s| s.count);
        let (action, new, remaining) =
            match AnchorUse::decide(&state, hand, main, off, creative == "true") {
                AnchorUse::Pass => ("pass", state, count),
                AnchorUse::Activate => ("activate", state, count),
                AnchorUse::Charge { consume } => (
                    "charge",
                    charged(&state).unwrap(),
                    count - u8::from(consume),
                ),
            };
        assert_eq!(action, expected, "{line}");
        assert_eq!(
            charges(&new).unwrap(),
            after.parse::<u8>().unwrap(),
            "{line}"
        );
        assert_eq!(remaining, left.parse::<u8>().unwrap(), "{line}");
    }
    Ok(())
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn anchor_charge_rechecks_the_owner_and_publishes_each_level_once() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
    world.registry = Some(registry.clone());
    world.install_ground(dir.path(), registry, Default::default(), Default::default())?;
    let roster = Roster::default();
    world.effects.attach(roster.entities())?;
    let (view, _) = world.watch(CENTER)?;
    let pos = [42, 64, 40];
    let slot = roster
        .reserve(
            &world,
            &Profile {
                name: "Charger".into(),
                id: [19; 16],
                properties: Vec::new(),
            },
        )?
        .unwrap();
    slot.stage(
        Default::default(),
        Default::default(),
        GameMode::Survival,
        Default::default(),
    );
    let empty = BlockState::new(ANCHOR);
    assert!(world.set_block(&view, pos, empty.clone())?);
    let (peer, _) = world.watch(CENTER)?;
    let charge = |before: &BlockState| world.charge_anchor(&view, pos, &slot, before);
    slot.set_mob_active(false);
    assert!(!charge(&empty)?);
    slot.set_mob_active(true);
    let writer = world.call(CENTER, |chunks| {
        chunks.get_mut(&CENTER).unwrap().begin_write()
    })?;
    assert!(!charge(&empty)?);
    drop(writer);
    for level in 0..4 {
        let old = view.block(pos).unwrap();
        assert_eq!(charges(&old), Some(level));
        assert!(charge(&old)?);
        assert!(!charge(&old)?);
    }
    assert!(!charge(&view.block(pos).unwrap())?);
    let updates: Vec<_> = peer
        .changes()?
        .map(|c| {
            assert_eq!(c.pos, pos);
            assert!(c.relight);
            charges(&c.state).unwrap()
        })
        .collect();
    assert_eq!(updates, [1, 2, 3, 4]);
    world.save_chunks()?;
    let mut file = crate::storage::RegionFile::open(dir.path(), super::save::REGION)?;
    let stored = file.read_chunk(CENTER)?.unwrap();
    assert_eq!(charges(stored.block(42, 64, 40).unwrap()), Some(4));
    drop(slot);
    executor.shutdown().unwrap();
    Ok(())
}
