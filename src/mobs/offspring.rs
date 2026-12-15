use crate::random::RandomSource;

/// DyeColor.getMixedColor looks up a two-input shapeless recipe. These
/// are the nine vanilla recipes in dye ID order. With no recipe the level
/// draws once, even when both sheep have the same wool.
pub(crate) fn offspring_color(a: u8, b: u8, rng: &mut impl RandomSource) -> u8 {
    match (a.min(b), a.max(b)) {
        (0, 7) => 8,    // white + gray
        (0, 11) => 3,   // white + blue
        (0, 13) => 5,   // white + green
        (0, 14) => 6,   // white + red
        (0, 15) => 7,   // white + black
        (4, 14) => 1,   // yellow + red
        (6, 10) => 2,   // pink + purple
        (11, 13) => 9,  // blue + green
        (11, 14) => 10, // blue + red
        _ if rng.next_boolean() => a,
        _ => b,
    }
}
