//! Level inputs for FireBlock.tick on the current region owner.
use super::*;

pub(super) fn can_spread(patch: &Patch<'_>, pos: Pos) -> bool {
    // Snapshot the rule and local players once for this batch of fire ticks.
    // mob_targets excludes spectators and inactive peers, including players
    // still loading. Creative players count even though they are invulnerable.
    let (radius, players) = patch.fire_players.get_or_init(|| {
        let radius = patch.sim.clock.rules().fire_spread_radius_around_player;
        let players = if radius > 0 {
            patch
                .sim
                .players
                .mob_targets()
                .into_iter()
                .map(|player| player.pos)
                .filter(|pos| {
                    patch
                        .terrain
                        .contains_key(&cell(pos.map(|n| n.floor() as i32)))
                })
                .collect()
        } else {
            Vec::new()
        };
        (radius, players)
    });
    in_range(pos, *radius, players)
}

fn in_range(pos: Pos, radius: i32, players: &[[f64; 3]]) -> bool {
    // ChunkMap.anyPlayerCloseEnoughTo uses new Vec3(pos), the integer
    // corner, with a strict three-dimensional distanceTo comparison.
    let [x, y, z] = pos.map(f64::from);
    radius == -1
        || players.iter().any(|&[px, py, pz]| {
            let (dx, dy, dz) = (x - px, y - py, z - pz);
            (dx * dx + dy * dy + dz * dz).sqrt() < f64::from(radius)
        })
}

pub(super) fn increased_burnout(patch: &Patch<'_>, pos @ [x, y, z]: Pos) -> bool {
    // INCREASED_FIRE_BURNOUT uses getNoiseBiomeAtPosition. This gameplay
    // attribute is absent from the synchronized registry. These are the
    // pinned OverworldBiomes overrides, with no custom data pack support.
    const BIOMES: [&str; 8] = [
        "minecraft:jungle",
        "minecraft:bamboo_jungle",
        "minecraft:mushroom_fields",
        "minecraft:swamp",
        "minecraft:mangrove_swamp",
        "minecraft:frozen_peaks",
        "minecraft:jagged_peaks",
        "minecraft:snowy_slopes",
    ];
    patch
        .terrain
        .get(&cell(pos))
        .and_then(|chunk| chunk.biome(x, y.clamp(-64, 319), z))
        .is_some_and(|biome| BIOMES.iter().any(|&name| *biome == name))
}

pub(super) fn difficulty(patch: &Patch<'_>) -> u32 {
    patch.sim.difficulty() as u32
}

#[test]
fn spread_radius_is_strict_and_measured_from_the_block_corner() {
    let pos = [-4, 64, 7];
    assert!(in_range(pos, -1, &[]));
    assert!(!in_range(pos, 128, &[]));
    assert!(!in_range(pos, 0, &[[-4., 64., 7.]]));
    assert!(!in_range(pos, 5, &[[-1., 68., 7.]]));
    assert!(in_range(pos, 5, &[[-1., 68., 7.], [-4., 64., 2.1]]));
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn fire_uses_level_difficulty_and_the_current_noise_biome() -> io::Result<()> {
    let settings = crate::play::PlaySettings {
        difficulty: crate::properties::Difficulty::Hard,
        ..Default::default()
    };
    crops::with_owner(settings, |patch| {
        let pos = [47, 67, 47];
        assert_eq!(difficulty(patch), 3);
        assert!(!can_spread(patch, pos));
        for (name, expected) in [
            ("minecraft:jungle", true),
            ("minecraft:sparse_jungle", false),
            ("minecraft:frozen_peaks", true),
            ("minecraft:stony_peaks", false),
        ] {
            Arc::make_mut(patch.terrain.get_mut(&cell(pos)).unwrap())
                .set_biome(44, 64, 44, name)
                .map_err(io::Error::other)?;
            assert_eq!(increased_burnout(patch, pos), expected, "{name}");
            assert!(!increased_burnout(patch, [48, 67, 47]));
            assert!(!increased_burnout(patch, [47, 68, 47]));
        }
        Ok(())
    })
}
