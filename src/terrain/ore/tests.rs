use super::*;

pub(super) fn decorator() -> OreDecorator {
    OreDecorator {
        seed: -9123432,
        zoom: BiomeZoom::new(-9123432),
        crabgen_zoom: crabgen_engine::BiomeZoom::java_26_3(-9123432),
        min_y: 0,
        height: 16,
        noise_height: 16,
        biome_count: 2,
        states: (0..3)
            .map(|block| State {
                block,
                motion: block != 0,
                air: block == 0,
                water: false,
                plant: Default::default(),
                solid_render: block != 0,
                legacy_solid: block != 0,
                motion_blocking: block != 0,
            })
            .collect(),
        features: vec![Placed {
            step: 6,
            index: 31,
            count: Count::Fixed(4),
            biomes: vec![true, false],
            placement: Placement::Range(Height {
                low: 4,
                high: 12,
                plateau: Some(0),
            }),
            kind: Feature::Ore(Ore {
                size: 64,
                scattered: false,
                discard: 0.5,
                targets: vec![(Rule::Blocks(vec![1]), 2)],
            }),
        }],
    }
}

pub(super) fn volume() -> CarvedVolume {
    CarvedVolume {
        cells: SurfaceChunk {
            states: vec![1; 4096],
            updates: vec![false; 4096],
        },
        biomes: vec![[0; 64]],
    }
}

#[test]
fn overlapping_veins_are_repeatable_and_never_written_to_cache() {
    let sample = decorator();
    let cached = Arc::new(volume());
    let get = |_, _| Ok(Arc::clone(&cached));
    let target = sample.decorate_target(-2, 8, get).unwrap();
    let second = sample.decorate_target(-2, 8, get).unwrap();
    assert_eq!(target.cells.states, second.cells.states);
    assert!(target.cells.states.contains(&2));
    assert!(cached.cells.states.iter().all(|&id| id == 1));
    let mut grid = vec![volume(); 25];
    let mut chunks = grid
        .iter_mut()
        .map(CarvedVolume::as_decoration_chunk)
        .collect::<Vec<_>>();
    let result = sample.decorate_grid(-4, 6, 5, &mut chunks).unwrap();
    assert_eq!(result.active, 9);
    assert!(result.neighbor_blocks > 0);
    assert_eq!(
        result.blocks,
        grid.iter()
            .flat_map(|v| &v.cells.states)
            .filter(|&&id| id == 2)
            .count()
    );
    assert_eq!(grid[12].cells.states, target.cells.states);
}

#[test]
fn an_ore_above_the_generation_floor_skips_all_sphere_draws() {
    let mut sample = decorator();
    sample.min_y = -16;
    let placed = &mut sample.features[0];
    placed.count = Count::Fixed(1);
    placed.placement = Placement::Fixed([-4, -4, -19]);
    let Feature::Ore(ore) = &mut placed.kind else {
        unreachable!()
    };
    ore.size = 4;
    ore.discard = 0.;
    let draws = |floor| {
        let mut volumes = vec![volume(); 9];
        let mut chunks = volumes
            .iter_mut()
            .map(CarvedVolume::as_decoration_chunk)
            .collect::<Vec<_>>();
        let maps = vec![Arc::new(crate::terrain::GenerationHeights::flat(floor)); 9];
        sample
            .run_grid_with_floors(-2, -3, 3, &mut chunks, None, &maps)
            .unwrap()
            .stats
            .random_draws
    };
    // Geometry starts at -4 - 2 - ceil(4/16 + 0.5) = -7. The equality
    // boundary accepts four nextDouble draws from the counted stream.
    assert_eq!(draws(-7), draws(-8) + 8);
}

#[test]
fn validate_whole_grid_before_first_source_writes() {
    let sample = decorator();
    let mut grid = vec![volume(); 20];
    let mut chunks = grid
        .iter_mut()
        .map(CarvedVolume::as_decoration_chunk)
        .collect::<Vec<_>>();
    assert!(sample.decorate_grid(0, 0, 0, &mut chunks).is_err());
    assert!(sample.decorate_grid(0, 0, 3, &mut chunks).is_err());
    assert!(sample.decorate_grid(i32::MAX, 0, 4, &mut chunks).is_err());
    assert!(
        sample
            .decorate_target(0, i32::MIN, |_, _| unreachable!())
            .is_err()
    );
    chunks[19].cells.states[4095] = 3;
    assert!(sample.decorate_grid(0, 0, 4, &mut chunks).is_err());
    assert!(!chunks.iter().any(|c| c.cells.states.contains(&2)));
    chunks[19].cells.states[4095] = 1;
    chunks[19].cells.updates.pop();
    assert!(sample.decorate_grid(0, 0, 4, &mut chunks).is_err());
    assert!(
        sample
            .decorate_target(0, 0, |_, _| Err(io::Error::other("missing volume")))
            .is_err()
    );
}

#[test]
fn biome_filter_checks_each_origin_after_neighbor_selection() {
    let sample = decorator();
    let mut grid = vec![volume(); 9];
    for volume in &mut grid {
        volume.biomes.fill([1; 64]);
    }
    for (selected, active) in [(1, 0), (0, 1)] {
        // A corner quart far enough from the center to never win a sample.
        grid[0].biomes[0][0] = selected;
        let mut chunks = grid
            .iter_mut()
            .map(CarvedVolume::as_decoration_chunk)
            .collect::<Vec<_>>();
        let stats = sample.decorate_grid(-1, -1, 3, &mut chunks).unwrap();
        assert_eq!(stats.active, active);
        assert_eq!(stats.successful, 0);
        assert_eq!(stats.blocks, 0);
        assert_eq!(stats.random_draws > 4, active == 1);
    }
}

#[test]
fn tuff_replacement_ranges_overlap_and_keep_their_order() {
    let stone = Rule::All(vec![Rule::Blocks(vec![1]), Rule::Height(0, 2031)]);
    let deep = Rule::All(vec![Rule::Blocks(vec![1]), Rule::Height(-2032, 8)]);
    let mut sample = decorator();
    let Feature::Ore(ore) = &mut sample.features[0].kind else {
        unreachable!()
    };
    ore.targets = vec![(stone, 2), (deep, 0)];
    ore.discard = 0.;
    let result = sample
        .decorate_target(2, -7, |_, _| Ok(Arc::new(volume())))
        .unwrap();
    assert!(result.cells.states.contains(&2));
    assert!(!result.cells.states.contains(&0));
}

#[test]
fn target_replay_loads_the_outside_border_halo() {
    let sample = decorator();
    let mut seen = vec![];
    sample
        .decorate_target(-1_875_002, 1_875_002, |x, z| {
            seen.push((x, z));
            Ok(Arc::new(volume()))
        })
        .unwrap();
    assert_eq!(seen.len(), 25);
    assert_eq!(seen.first(), Some(&(-1_875_004, 1_875_000)));
    assert_eq!(seen.last(), Some(&(-1_875_000, 1_875_004)));
    assert!(
        sample
            .decorate_target(1_875_003, 0, |_, _| unreachable!())
            .is_err()
    );
}

#[test]
fn nether_noise_expansion_preserves_each_column_and_pending_fluid_bit() {
    let mut d = decorator();
    d.noise_height = 128;
    d.height = 256;
    let mut cells = SurfaceChunk {
        states: (0..128 * 256).map(|i| i + 1).collect(),
        updates: (0..128 * 256).map(|i| i % 7 == 0).collect(),
    };
    d.expand(&mut cells);
    for i in 0..256 * 256 {
        if i % 256 < 128 {
            let old = i / 256 * 128 + i % 256;
            assert_eq!(cells.states[i], old as u32 + 1);
            assert_eq!(cells.updates[i], old % 7 == 0);
        } else {
            assert_eq!(cells.states[i], 0);
            assert!(!cells.updates[i]);
        }
    }
}

mod history;
mod planned;
pub(super) use history::History;
