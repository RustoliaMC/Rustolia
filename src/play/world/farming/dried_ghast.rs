//! DriedGhastBlock schedules each hydration step on a random tick. The
//! saved tick reads the water at execution time, including after a bucket
//! pickup, and a cancelled step needs another random tick to try again.
use super::*;

pub(in crate::play) const ID: &str = "minecraft:dried_ghast";
const DELAY: i32 = 5000;

fn wet(state: &BlockState) -> bool {
    state.property("waterlogged").is_some_and(|s| *s == "true")
}

fn hydration(state: &BlockState) -> u8 {
    state
        .property("hydration")
        .and_then(|s| s.to_string_lossy().parse().ok())
        .unwrap_or(0)
}

pub(super) fn random_tick(patch: &mut Patch<'_>, pos: Pos, state: &BlockState) {
    if wet(state) || hydration(state) > 0 {
        // schedule_block admits a single saved tick per position and type.
        patch.batch.plant_ticks.push((pos, ID, DELAY));
    }
}

pub(super) fn tick(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    power: &circuit::Simulation,
    flow: Option<&liquid::Simulation>,
    pos: Pos,
) -> io::Result<()> {
    let mut patch = Patch::new(sim, chunks, ground);
    let Some(old) = patch.block(pos).filter(|s| *s.name() == ID) else {
        return Ok(());
    };
    let n = hydration(&old);
    let rising = wet(&old);
    if rising && n == 3 {
        let water = BlockState::new("minecraft:water").with_property("level", "0");
        if !patch.allow_decay(pos, &old, Some(water.clone())) || !patch.set(pos, water)? {
            return Ok(());
        }
        patch.batch.notify_neighbors.push(0);
        patch
            .finish(chunks)?
            .publish(sim, chunks, ground, flow, Some(power))?;
        // CraftBukkit removes the block before CreatureSpawnEvent, which
        // can veto the new entity independently of BlockFadeEvent.
        let yaw = match old
            .property("facing")
            .map(|v| v.to_string_lossy())
            .as_deref()
        {
            Some("south") => 0.,
            Some("east") => -90.,
            Some("west") => 90.,
            _ => 180.,
        };
        return sim.hatch_ghastling(&chunks[&cell(pos)], pos, yaw);
    }
    let new = if rising {
        let proposal = old.clone().with_property("hydration", (n + 1).to_string());
        let Some(new) = fire::grow_proposal(&patch, pos, proposal) else {
            return Ok(());
        };
        new
    } else if n > 0 {
        old.clone().with_property("hydration", (n - 1).to_string())
    } else {
        return Ok(());
    };
    if old != new && !patch.set(pos, new)? {
        return Ok(());
    }
    patch
        .finish(chunks)?
        .publish(sim, chunks, ground, flow, Some(power))?;
    let point = pos.map(|n| f64::from(n) + 0.5);
    if rising {
        sim.play_sound("minecraft:block.dried_ghast.transition", 4, point, 1., 1.);
    }
    power.game_event(chunks, point, "minecraft:block_change", None);
    Ok(())
}
