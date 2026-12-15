//! TreeFeatures.AZALEA_TREE. The two callers resolve blocks against a
//! generation grid or a captured live sapling footprint, respectively.
use super::*;

/// BendingTrunkPlacer with a TwoLayersFeatureSize(1,0,1) clearance.
/// Attachments are recorded even where a log cannot replace its target.
pub(crate) fn trunk(
    [x, y, z]: Pos,
    range: std::ops::Range<i32>,
    random: &mut impl RandomSource,
    clear: impl Fn(Pos) -> bool,
) -> Option<(Vec<Pos>, Vec<Pos>)> {
    let height = 4 + random.next_bounded(3) + random.next_bounded(1);
    if y <= range.start || y + height + 1 > range.end {
        return None;
    }
    for dy in 0..=height + 1 {
        let radius = i32::from(dy > 0);
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                if !clear([x + dx, y + dy, z + dz]) {
                    return None;
                }
            }
        }
    }
    let [dx, dz] = HORIZONTAL[random.next_bounded(4) as usize];
    let mut logs = Vec::new();
    let mut attachments = Vec::new();
    let mut p = [x, y, z];
    for i in 0..height {
        if i + 1 >= height - 1 + random.next_bounded(2) {
            p[0] += dx;
            p[2] += dz;
        }
        logs.push(p);
        if i >= 3 {
            attachments.push(p);
        }
        p[1] += 1;
    }
    for _ in 0..=random.next_int_inclusive(1, 2) {
        logs.push(p);
        attachments.push(p);
        p[0] += dx;
        p[2] += dz;
    }
    Some((logs, attachments))
}
