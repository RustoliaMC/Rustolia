//! LightningBolt first sets fire, then powers a rod, then clears copper.
//! Publish each phase before the next reads the block at the strike.
use super::copper::Copper;
use super::*;
use crate::auxiliary::EntityPose;
use crate::properties::Difficulty;
use crate::random::RandomSource;

type Bolt = (i32, [u8; 16], EntityPose);

#[expect(
    clippy::too_many_arguments,
    reason = "Keep owner-local state and inputs explicit at the simulation call site"
)]
pub(in crate::play::world) fn lightning(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    flow: Option<&liquid::Simulation>,
    bolt: Bolt,
    visual_only: bool,
    first: bool,
    random: &mut impl RandomSource,
) -> io::Result<i32> {
    let mut fires = 0;
    let [x, y, z] = bolt.2.pos;
    let origin = [x.floor() as i32, y.floor() as i32, z.floor() as i32];
    let circuit = sim.circuit.upgrade();
    let power = circuit.as_ref().and_then(|c| c.get());
    if !visual_only && (!first || matches!(sim.difficulty(), Difficulty::Normal | Difficulty::Hard))
    {
        let mut patch = Patch::new(sim, chunks, ground);
        fire::strike(&mut patch, origin, bolt, first, random)?;
        if !patch.batch.edits.is_empty() {
            fires = patch
                .batch
                .edits
                .iter()
                .filter(|edit| {
                    *edit.new.name() == "minecraft:fire"
                        || *edit.new.name() == "minecraft:soul_fire"
                })
                .count() as i32;
            patch
                .finish(chunks)?
                .publish(sim, chunks, ground, flow, power)?;
        }
    }
    if !first {
        return Ok(fires);
    }

    // BlockPos.containing at a non-integral height may still be the
    // entity's own block. Only step below on the Y boundary.
    let pos = [origin[0], (y - 1.0e-6).floor() as i32, origin[2]];
    let key = cell(pos);
    let Some(owner) = sim.owner.upgrade() else {
        return Ok(fires);
    };
    let Some(loaded) = chunks
        .get(&key)
        .filter(|c| owner.owns(key) && c.editable && !c.copied && c.writing.strong_count() == 0)
    else {
        return Ok(fires);
    };
    let struck = loaded
        .chunk
        .read()
        .unwrap()
        .block(pos[0], pos[1], pos[2])
        .cloned();
    let Some(metal) = struck.as_ref().and_then(Copper::from_state) else {
        return Ok(fires);
    };
    if metal.family == "lightning_rod"
        && let Some(receiver) = power
    {
        receiver.lightning_strike(chunks, ground, pos)?;
    }

    let mut patch = Patch::new(sim, chunks, ground);
    if !metal.waxed {
        change(&mut patch, pos, &metal, 0, bolt)?;
    }
    // A waxed block starts walks but cannot be changed by one. A first
    // stage block is still a valid step and emits the electrical spark.
    precipitation::with_level_random(|random| {
        for _ in 0..random.next_bounded(3) + 3 {
            let mut step = pos;
            for _ in 0..random.next_bounded(8) + 1 {
                let mut next = None;
                for _ in 0..10 {
                    let p = step.map(|n| n + random.next_bounded(3) - 1);
                    if !owner.owns(cell(p)) || patch.writing.contains(&cell(p)) {
                        continue;
                    }
                    let Some(found) = patch
                        .block(p)
                        .as_ref()
                        .and_then(Copper::from_state)
                        .filter(|c| !c.waxed)
                    else {
                        continue;
                    };
                    if found.stage > 0 {
                        change(&mut patch, p, &found, found.stage - 1, bolt)?;
                    }
                    patch.batch.events.push((p, 3002, u32::MAX));
                    next = Some(p);
                    break;
                }
                let Some(p) = next else { break };
                step = p;
            }
        }
        Ok(())
    })?;
    patch
        .finish(chunks)?
        .publish(sim, chunks, ground, flow, power)?;
    Ok(fires)
}

fn change(
    patch: &mut Patch<'_>,
    pos: Pos,
    metal: &Copper,
    stage: usize,
    bolt: Bolt,
) -> io::Result<()> {
    let key = cell(pos);
    let Some(old) = patch.block(pos) else {
        return Ok(());
    };
    let new = metal.state(&old, stage, false);
    if patch.registry.chunk_metadata(&new).is_none() {
        return Ok(());
    }
    if let Some(handler) = &patch.sim.entity_change_block_events {
        let Some(owner) = patch.sim.owner.upgrade() else {
            return Ok(());
        };
        if !handler(crate::play::EntityChangeBlockEvent {
            source: crate::play::EntityChangeSource::Lightning(bolt),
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
    metal.apply(patch, pos, &old, new)?;
    Ok(())
}
