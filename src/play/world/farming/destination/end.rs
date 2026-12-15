//! EndPlatformFeature and EnderEyeItem use Level.destroyBlock before
//! placing the final state. Leave item publication to the grouped patch.
use super::*;

pub(in crate::play::world::farming) fn destroy(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
) -> io::Result<()> {
    let id = patch
        .registry
        .block_id(state)
        .ok_or_else(|| invalid("unknown End platform block"))?;
    if patch
        .registry
        .block_metadata(id)
        .ok_or_else(|| invalid("missing End block metadata"))?
        .is_air
    {
        return Ok(());
    }
    patch.batch.events.push((pos, 2001, id));
    if patch.sim.clock.rules().block_drops {
        let tables = patch
            .sim
            .loot
            .as_ref()
            .ok_or_else(|| invalid("missing End platform loot"))?;
        let (items, xp) = tables
            .destroyed(
                patch.registry,
                state,
                &mut reward_random()?,
                &mut reward_random()?,
            )
            .ok_or_else(|| invalid("unsupported End platform loot"))?;
        if xp > 0 {
            patch.batch.experience.push((
                pos.map(|v| f64::from(v) + 0.5),
                xp,
                crate::experience::OrbOrigin::BlockBreak(None),
            ));
        }
        patch.drops.extend(
            items
                .into_iter()
                .map(|item| (ground::Source::Block(pos), item)),
        );
    }
    Ok(())
}
