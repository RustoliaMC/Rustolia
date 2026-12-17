use super::*;
use crate::terrain::ore::tests::{decorator, volume};

#[test]
fn closed_springs_only_report_ticks_in_the_target() {
    let mut sample = decorator();
    let placed = &mut sample.features[0];
    placed.count = Count::Fixed(1);
    placed.placement = Placement::Range(Height {
        low: 7,
        high: 7,
        plateau: None,
    });
    placed.kind = Feature::Spring(Spring {
        valid: vec![1],
        state: 2,
        below: true,
        rock_count: 5,
        hole_count: 0,
    });
    let mixed = TerrainDecorator(sample);
    let target = mixed
        .decorate_target(-2, 7, |_, _| Ok(Arc::new(volume())))
        .unwrap();
    let [tick] = &target.fluid_ticks[..] else {
        panic!("expected one fluid tick")
    };
    let [x, y, z] = tick.pos;
    assert_eq!((x >> 4, y, z >> 4, tick.state), (-2, 7, 7, 2));
    let i = ((z & 15) * 256 + (x & 15) * 16 + y) as usize;
    assert_eq!(target.volume.cells.states[i], 2);
    assert!(target.post_processing.is_empty());
}

#[test]
fn submerged_disk_marks_two_blocks_above_each_column() {
    let mut sample = decorator();
    sample.states[2].motion = false;
    sample.states[2].water = true;
    let placed = &mut sample.features[0];
    placed.count = Count::Fixed(1);
    placed.placement = Placement::Heightmap {
        motion: false,
        dy: 0,
        filter: Predicate::Water(0),
    };
    placed.kind = Feature::Disk(Disk {
        min_radius: 2,
        max_radius: 2,
        half_height: 1,
        target: Predicate::Block(0, vec![1]),
        rules: vec![],
        fallback: 0,
    });
    let mixed = TerrainDecorator(sample);
    let mut underwater = volume();
    for column in underwater.cells.states.as_chunks_mut::<16>().0 {
        column[14..].fill(2);
    }
    let mut volumes = vec![underwater; 9];
    let mut chunks = volumes
        .iter_mut()
        .map(CarvedVolume::as_decoration_chunk)
        .collect::<Vec<_>>();
    let report = mixed.decorate_grid(-1, -1, 3, &mut chunks).unwrap();
    assert_eq!(report.stats.blocks, 13);
    assert!(report.fluid_ticks.is_empty());
    assert_eq!(report.post_processing.len(), 26);
    for &[[x, y, z], above] in report.post_processing.as_chunks::<2>().0 {
        assert_eq!(y, 14);
        assert_eq!(above, [x, 15, z]);
    }
}

#[test]
fn a_later_disk_uses_the_frozen_floor_below_new_ice() {
    let mut sample = decorator();
    sample.min_y = -16;
    sample.states[2].motion = false;
    sample.states[2].water = true;
    let mut underwater = volume();
    for column in underwater.cells.states.as_chunks_mut::<16>().0 {
        column[8..].fill(2);
    }
    let disk = |target, replacement| {
        Feature::Disk(Disk {
            min_radius: 0,
            max_radius: 0,
            half_height: 0,
            target: Predicate::Block(0, vec![target]),
            rules: vec![],
            fallback: replacement,
        })
    };
    // The fixed write stands in for the iceberg directly above the later
    // placement. For this seed step 6, index 31 chooses local X=12, Z=13.
    let placed = &mut sample.features[0];
    placed.count = Count::Fixed(1);
    placed.placement = Placement::Heightmap {
        motion: false,
        dy: -1,
        filter: Predicate::Block(0, vec![1]),
    };
    placed.kind = disk(1, 0);
    sample.features.insert(
        0,
        Placed {
            step: 2,
            index: 0,
            biomes: vec![true, false],
            count: Count::Fixed(1),
            placement: Placement::Fixed([-4, -5, -19]),
            kind: disk(2, 1),
        },
    );
    let column = 13 * 16 + 12;
    let run = |maps: &[GenerationFloor]| {
        let mut volumes = vec![underwater.clone(); 9];
        let mut chunks = volumes
            .iter_mut()
            .map(CarvedVolume::as_decoration_chunk)
            .collect::<Vec<_>>();
        sample.run_grid_with_floors(-2, -3, 3, &mut chunks, None, maps)?;
        Ok::<_, io::Error>(
            volumes.swap_remove(4).cells.states[column * 16..column * 16 + 16].to_vec(),
        )
    };
    let mut maps = vec![Arc::new(GenerationHeights::flat(-16)); 9];
    Arc::make_mut(&mut maps[4]).ocean[column] = -8;
    let frozen = run(&maps).unwrap();
    assert_eq!((frozen[7], frozen[11]), (0, 1));
    let legacy = run(&[]).unwrap();
    assert_eq!((legacy[7], legacy[11]), (1, 0));
    assert!(run(&maps[..8]).is_err());
    Arc::make_mut(&mut maps[4]).surface[column] = 1;
    assert!(run(&maps).is_err());
    Arc::make_mut(&mut maps[4]).surface[column] = -8;
    Arc::make_mut(&mut maps[4]).ocean[column] = 1;
    assert!(run(&maps).is_err());
}

#[test]
fn bound_biome_filter_uses_the_26_3_near_tie_quart() {
    // Direct 26.3 BiomeManager chooses (43141,13,73) here. The existing
    // X-first resolver chooses (43142,12,73). Give them opposite biomes.
    let at = [172_568, 52, 292];
    let mut sample = decorator();
    sample.seed = 0;
    sample.min_y = 48;
    sample.zoom = BiomeZoom::new(sample.seed);
    sample.crabgen_zoom = crabgen_engine::BiomeZoom::java_26_3(sample.seed);
    let placed = &mut sample.features[0];
    placed.count = Count::Fixed(1);
    placed.placement = Placement::Fixed(at);
    placed.kind = Feature::Spring(Spring {
        valid: vec![1],
        state: 2,
        below: true,
        rock_count: 5,
        hole_count: 0,
    });

    let run = |floors: &[GenerationFloor]| {
        let mut volumes = vec![volume(); 9];
        volumes[4].biomes[0][6] = 1;
        let mut chunks = volumes
            .iter_mut()
            .map(CarvedVolume::as_decoration_chunk)
            .collect::<Vec<_>>();
        sample
            .run_grid_with_floors(10_784, 17, 3, &mut chunks, None, floors)
            .unwrap()
            .fluid_ticks
    };
    let paired = vec![Arc::new(GenerationHeights::flat(64)); 9];
    assert_eq!(run(&paired), [SpringTick::immediate(at, 2)]);
    assert!(run(&[]).is_empty());
}
