//! SnifferEggBlock. A moss block under the egg speeds up hatching.
use super::*;
use crate::random::RandomSource;

pub(in crate::play) const ID: &str = "minecraft:sniffer_egg";
const BOOST: &str = "minecraft:moss_block";

fn sound(patch: &Patch<'_>, pos: Pos, name: &str, volume: f32, pitch: f32) {
    patch
        .sim
        .play_sound(name, 4, pos.map(|v| f64::from(v) + 0.5), volume, pitch);
}

/// One random tick covers a third of a vanilla hatch stage on average. The
/// regular egg needs 24000 ticks to hatch and a boosted one 12000.
pub(super) fn random_tick(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    let boosted = patch
        .block(offset(pos, 0))
        .is_some_and(|below| *below.name() == BOOST);
    if random.next_bounded(if boosted { 3 } else { 6 }) != 0 {
        return Ok(());
    }
    let hatch = state
        .property("hatch")
        .and_then(|value| value.to_string_lossy().parse::<u8>().ok())
        .unwrap_or(0);
    if hatch < 2 {
        let next = state
            .clone()
            .with_property("hatch", (hatch + 1).to_string());
        if patch.set(pos, next)? {
            sound(
                patch,
                pos,
                "minecraft:block.sniffer_egg.crack",
                0.7,
                0.9 + random.next_float() * 0.2,
            );
        }
        return Ok(());
    }
    let air = BlockState::new("minecraft:air");
    if patch.set(pos, air)? {
        sound(
            patch,
            pos,
            "minecraft:block.sniffer_egg.hatch",
            0.7,
            0.9 + random.next_float() * 0.2,
        );
        if let Some(id) = patch.registry.block_id(state) {
            patch.batch.events.push((pos, 2001, id));
        }
    }
    Ok(())
}
