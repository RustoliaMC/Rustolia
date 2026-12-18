//! SpeleothemBlock placement and owner-side pointed dripstone shape updates.
use super::*;

pub(in crate::play) const ID: &str = dripstone::POINTED;
const MERGED: &str = "tip_merge";

fn downward(state: &BlockState) -> bool {
    state
        .property("vertical_direction")
        .is_some_and(|d| *d == "down")
}
fn spike(state: &BlockState) -> bool {
    *state.name() == ID || *state.name() == "minecraft:sulfur_spike"
}
fn merged(state: &BlockState) -> bool {
    state.property("thickness").is_some_and(|t| *t == MERGED)
}

fn shape(
    registry: &RegistrySnapshot,
    sides: [Option<&BlockState>; 2],
    down: bool,
    merge: bool,
    wet: bool,
) -> Option<BlockState> {
    let face = usize::from(!down);
    let behind = sides[face ^ 1]?;
    let same = |s: &BlockState| spike(s) && downward(s) == down;
    if (*behind.name() != ID || !same(behind))
        && registry.chunk_metadata(behind)?.sturdy_faces & (1 << face) == 0
    {
        return None;
    }
    let thickness = match sides[face] {
        Some(front) if *front.name() == ID && downward(front) != down => {
            if merge || merged(front) {
                MERGED
            } else {
                "tip"
            }
        }
        Some(front) if same(front) => {
            if front
                .property("thickness")
                .is_none_or(|t| *t == "tip" || *t == MERGED)
            {
                "frustum"
            } else if same(behind) {
                "middle"
            } else {
                "base"
            }
        }
        _ => "tip",
    };
    Some(
        BlockState::new(ID)
            .with_property("vertical_direction", if down { "down" } else { "up" })
            .with_property("thickness", thickness)
            .with_property("waterlogged", if wet { "true" } else { "false" }),
    )
}

pub(in crate::play) fn placement(
    registry: &RegistrySnapshot,
    pos: Pos,
    pitch: f32,
    secondary: bool,
    wet: bool,
    read: impl Fn(Pos) -> Option<BlockState>,
) -> Option<BlockState> {
    let states = [0, 1].map(|dir| read(offset(pos, dir)));
    let sides = states.each_ref().map(Option::as_ref);
    // Vertical facing is UP only when pitch < 0, then the tip is opposite.
    let down = pitch < 0.;
    shape(registry, sides, down, !secondary, wet)
        .or_else(|| shape(registry, sides, !down, !secondary, wet))
}

fn update(
    registry: &RegistrySnapshot,
    chunk: &ChunkData,
    pos: Pos,
    state: &BlockState,
) -> Option<BlockState> {
    let sides = [0, 1].map(|dir| {
        let [x, y, z] = offset(pos, dir);
        chunk.block(x, y, z)
    });
    let wet = state.property("waterlogged").is_some_and(|v| *v == "true");
    shape(registry, sides, downward(state), merged(state), wet)
}

pub(in crate::play::world) fn survives(
    registry: &RegistrySnapshot,
    chunk: &ChunkData,
    pos: Pos,
    state: &BlockState,
) -> bool {
    update(registry, chunk, pos, state).is_some()
}

pub(in crate::play::world) fn valid(
    registry: &RegistrySnapshot,
    chunk: &ChunkData,
    pos: Pos,
    state: &BlockState,
) -> bool {
    // The destination was compared by World::modify. Re-read the
    // dependencies on this same owner before BlockPlaceEvent.
    update(registry, chunk, pos, state).is_some_and(|next| next == *state)
}

// The snapshot's empty-context box includes the offset at BlockPos.ZERO.
// Adjust only its horizontal displacement to the actual placement column.
pub(in crate::play) fn origin([x, y, z]: Pos) -> [f64; 3] {
    let seed = crate::random::position_seed(x, 0, z);
    let delta = |shift: u32| {
        let v = f64::from(((seed >> shift) & 15) as f32 / 15.);
        ((v - 0.5) * 0.5).clamp(-0.125, 0.125) + 0.125
    };
    [
        f64::from(x) + delta(0),
        f64::from(y),
        f64::from(z) + delta(8),
    ]
}

pub(super) fn notify(
    loaded: &mut Loaded,
    power: &circuit::Simulation,
    pos: Pos,
    sides: u8,
    immediate: &mut Vec<Pos>,
) -> io::Result<()> {
    let Some(registry) = loaded.registry.as_deref() else {
        return Ok(());
    };
    let chunk = loaded.chunk.read().unwrap().clone();
    let [x, y, z] = pos;
    let Some(state) = chunk.block(x, y, z) else {
        return Ok(());
    };
    let down = downward(state);
    if down && loaded.has_scheduled_tick(pos, ID)? {
        return Ok(());
    }
    if let Some(next) = update(registry, &chunk, pos, state) {
        if registry.block_id(&next) != registry.block_id(state) {
            immediate.push(pos);
        }
    } else if sides & (1 << usize::from(down)) != 0 {
        loaded.schedule(pos, ID, if down { 2 } else { 1 }, 0, power)?;
    }
    Ok(())
}

pub(super) fn grow(p: &mut Patch<'_>, from: Pos, direction: usize) -> io::Result<()> {
    let to = offset(from, direction);
    let Some(old) = p.block(to) else {
        return Ok(());
    };
    if *old.name() == ID && downward(&old) != (direction == 0) {
        let Some(source) = p.block(from).filter(|state| *state.name() == ID) else {
            return Ok(());
        };
        let merged_target = old.with_property("thickness", MERGED);
        let merged_source = source.with_property("thickness", MERGED);
        if let (Some(target), Some(source)) = (
            fire::spread_proposal(p, from, to, merged_target),
            fire::spread_proposal(p, from, from, merged_source),
        ) && p.set(to, target)?
        {
            p.set(from, source)?;
        }
    } else if p.registry.is_air(&old) {
        let tip = BlockState::new(ID)
            .with_property(
                "vertical_direction",
                if direction == 0 { "down" } else { "up" },
            )
            .with_property("thickness", "tip")
            .with_property("waterlogged", "false");
        if let Some(approved) = fire::spread_proposal(p, from, to, tip)
            && p.set(to, approved)?
        {
            let mut at = from;
            while let Some(state) = p
                .block(at)
                .filter(|s| *s.name() == ID && downward(s) == (direction == 0))
            {
                refresh(p, at, &state)?;
                at = offset(at, direction ^ 1);
            }
        }
    }
    Ok(())
}

pub(super) fn refresh(p: &mut Patch<'_>, pos: Pos, state: &BlockState) -> io::Result<()> {
    if let Some(next) = update(p.registry, &p.terrain[&cell(pos)], pos, state)
        && p.registry.block_id(&next) != p.registry.block_id(state)
    {
        p.set(pos, next)?;
    }
    Ok(())
}

pub(super) fn tick(p: &mut Patch<'_>, mut pos: Pos, state: &BlockState) -> io::Result<()> {
    let down = downward(state);
    // A repaired stalagmite survives. A scheduled hanging column is
    // already committed to falling, even if its support was restored.
    if !down && update(p.registry, &p.terrain[&cell(pos)], pos, state).is_some() {
        return Ok(());
    }
    let top = pos[1];
    while let Some(piece) = p
        .block(pos)
        .filter(|s| *s.name() == ID && downward(s) == down)
    {
        let replacement = if piece.property("waterlogged").is_some_and(|v| *v == "true") {
            BlockState::new("minecraft:water").with_property("level", "0")
        } else {
            BlockState::new("minecraft:air")
        };
        if !down {
            if p.set(pos, replacement)? {
                if let Some(id) = p.registry.block_id(&piece) {
                    p.batch.events.push((pos, 2001, id));
                }
                p.drops
                    .push((ground::Source::Block(pos), Item::new(ID, 1)?));
            }
            break;
        }
        if p.writing.contains(&cell(pos)) || !p.terrain[&cell(pos)].bed_space(pos) {
            break;
        }
        let tip = piece
            .property("thickness")
            .is_none_or(|t| *t == "tip" || *t == MERGED);
        let hurt = if tip {
            (1 + top - pos[1]).max(6) as f32
        } else {
            0.
        };
        let falling = p.sim.falling(
            pos,
            piece.clone().with_property("waterlogged", "false"),
            hurt,
        )?;
        if falling.approved(p.sim, &p.terrain[&cell(pos)], pos, &piece, &replacement) {
            if !p.set(pos, replacement)? {
                break;
            }
            p.batch.falling.push(falling);
        }
        if tip {
            break;
        }
        pos = offset(pos, 0);
    }
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn pointed_hanging_chain_merges_and_releases_water_on_delayed_break() -> io::Result<()> {
    crops::with_owner(Default::default(), |p| {
        let roof = [40, 70, 40];
        let at = [40, 69, 40];
        let lower = [40, 68, 40];
        p.set(roof, BlockState::new("minecraft:stone"))?;
        let first = placement(p.registry, at, 20., false, false, |q| p.block(q)).unwrap();
        assert!(downward(&first)); // Preferred upward placement lacks a floor.
        assert!(valid(p.registry, &p.terrain[&cell(at)], at, &first));
        p.set(at, first.clone())?;
        let second = placement(p.registry, lower, -20., false, true, |q| p.block(q)).unwrap();
        p.set(lower, second)?;
        refresh(p, at, &first)?;
        let thick = p.block(at).unwrap();
        assert_eq!(*thick.property("thickness").unwrap(), "frustum");
        let opposing = offset(lower, 0);
        p.set(offset(opposing, 0), BlockState::new("minecraft:stone"))?;
        for secondary in [false, true] {
            let up =
                placement(p.registry, opposing, 20., secondary, false, |q| p.block(q)).unwrap();
            assert_eq!(merged(&up), !secondary);
            p.set(opposing, up.clone())?;
            tick(p, opposing, &up)?;
            assert_eq!(p.block(opposing), Some(up));
            p.set(opposing, BlockState::new("minecraft:air"))?;
            assert!(p.drops.is_empty());
        }
        tick(p, at, &thick)?;
        assert_eq!(*p.block(at).unwrap().name(), "minecraft:air");
        assert_eq!(*p.block(lower).unwrap().name(), "minecraft:water");
        assert!(p.drops.is_empty());
        assert_eq!(
            p.batch
                .falling
                .iter()
                .map(|entity| entity.start)
                .collect::<Vec<_>>(),
            [at, lower]
        );
        assert_eq!(p.batch.falling[0].hurt, 0.);
        assert_eq!(p.batch.falling[1].hurt, 6.);
        assert!(p.batch.falling.iter().all(|entity| {
            downward(&entity.state)
                && entity
                    .state
                    .property("waterlogged")
                    .is_some_and(|v| *v == "false")
        }));
        Ok(())
    })
}

fn fast_trident(motion: [f64; 3]) -> bool {
    motion.into_iter().map(|v| v * v).sum::<f64>() > 0.6 * 0.6
}

// Embedding clears the incoming velocity. Retain only the ray for the
// next flight step, never an entity or a writable chunk reference.
struct Ray {
    ticks: i32,
    pose: EntityPose,
    seen: i64,
}

#[derive(Default)]
pub(in crate::play::world) struct Rays {
    incoming: Mutex<HashMap<[u8; 16], Ray>>,
    cleaned: std::sync::atomic::AtomicI64,
}

pub(in crate::play::world) fn impact(
    sim: &mobs::Simulation,
    chunks: &Chunks,
    shot: &crate::thrown::Thrown,
) -> Option<crate::targeting::Hit> {
    let crate::thrown::Kind::Arrow(arrow) = shot.kind else {
        return None;
    };
    let tracker = &chunks.get(&shot.pose.chunk())?.effects.pistons.tridents;
    let now = sim.clock.global_tick();
    let mut rays = tracker.incoming.lock().unwrap();
    if tracker.cleaned.swap(now, Ordering::Relaxed) != now {
        rays.retain(|_, r| now.saturating_sub(r.seen) < 100);
    }
    if !arrow.embedded {
        if fast_trident(shot.pose.motion) && !arrow.returning {
            rays.insert(
                shot.uuid,
                Ray {
                    ticks: shot.ticks,
                    pose: shot.pose,
                    seen: now,
                },
            );
        } else {
            rays.remove(&shot.uuid);
        }
        return None;
    }
    let ray = rays.remove(&shot.uuid)?;
    drop(rays);
    if ray.ticks.checked_add(1) != Some(shot.ticks)
        || arrow.shake != 7
        || !shot.last_state.as_ref().is_some_and(|s| *s.name() == ID)
    {
        return None;
    }
    let owner = sim.owner.upgrade()?;
    let end = std::array::from_fn(|i| ray.pose.pos[i] + ray.pose.motion[i]);
    let hit = crate::targeting::clip_path(&sim.registry, ray.pose.pos, end, |pos @ [x, y, z]| {
        let key = cell(pos);
        if !owner.owns(key) {
            return None;
        }
        sim.registry
            .block_id(chunks.get(&key)?.chunk.read().unwrap().block(x, y, z)?)
    })??;
    // The embedded pose is backed off by 0.05 along each moving axis.
    (sim.registry.block_state(hit.state)?.name == ID
        && (0..3).all(|i| (hit.location[i] - shot.pose.pos[i]).abs() <= 0.051))
    .then_some(hit)
}

pub(in crate::play::world) fn shatter(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    power: &circuit::Simulation,
    pos: Pos,
    source: Option<crate::play::EntityChangeSource>,
) -> io::Result<()> {
    let key = cell(pos);
    let Some(owner) = sim.owner.upgrade().filter(|o| o.owns(key)) else {
        return Ok(());
    };
    let mut patch = Patch::new(sim, chunks, ground);
    if patch.writing.contains(&key) {
        return Ok(());
    }
    let Some(old) = patch.block(pos).filter(|s| *s.name() == ID) else {
        return Ok(());
    };
    let new = if old.property("waterlogged").is_some_and(|v| *v == "true") {
        BlockState::new("minecraft:water").with_property("level", "0")
    } else {
        BlockState::new("minecraft:air")
    };
    if let Some(handler) = &sim.entity_change_block_events {
        let Some(source) = source else { return Ok(()) };
        if !handler(crate::play::EntityChangeBlockEvent {
            source,
            default_cancelled: false,
            pos,
            old: old.clone(),
            new: new.clone(),
            chunk: patch.terrain[&key].clone(),
            owner,
        }) {
            return Ok(());
        }
    }
    // Level event 2001 carries the original state's break sound and debris.
    if !patch.set(pos, new)? {
        return Ok(());
    }
    if let Some(id) = patch.registry.block_id(&old) {
        patch.batch.events.push((pos, 2001, id));
    }
    patch
        .drops
        .push((ground::Source::Block(pos), Item::new(ID, 1)?));
    patch.finish(chunks)?.publish(
        sim,
        chunks,
        ground,
        power.collision_flow().as_ref().and_then(|f| f.get()),
        Some(power),
    )
}

#[test]
fn trident_threshold_is_strict_and_uses_every_axis() {
    assert!(!fast_trident([0., -0.6, 0.]));
    assert!(!fast_trident([0.3, 0.3, 0.3]));
    assert!(fast_trident([-0.5, 0., 0.4]));
}
