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
