use rustolia::climate::*;

fn point(n: i64, biome: u32) -> ParameterPoint {
    let mut axes = [Parameter::point(0.); 6];
    axes[0] = Parameter { min: n, max: n };
    ParameterPoint {
        axes,
        biome,
        offset: 0,
    }
}

#[test]
fn quantization_and_inclusive_intervals_follow_float_and_signed_java_rules() {
    assert_eq!(quantize(-0.00019), -1);
    assert_eq!(quantize(0.00019), 1);
    assert_eq!(unquantize(-2000), -0.2);
    assert_eq!(quantize(-0.78), -7799);
    let axis = Parameter::span(-0.5, 0.25).unwrap();
    for value in [-5000, -1, 0, 2500] {
        assert_eq!(axis.distance(value), 0);
    }
    assert_eq!(axis.distance(-5001), 1);
    assert_eq!(axis.distance(3000), 500);
    let mut entry = point(1000, 0);
    entry.offset = 500;
    assert_eq!(entry.fitness(TargetPoint([0; 6])), 1_250_000);
}

#[test]
fn previous_leaf_breaks_ties_per_searcher_until_reset() {
    let list = ParameterList::new(vec![point(0, 5), point(4000, 9)]).unwrap();
    let mid = TargetPoint::new([0.2, 0., 0., 0., 0., 0.]);
    let mut a = list.searcher();
    let mut b = list.searcher();
    assert_eq!(a.find(mid), 5);
    assert_eq!(a.find(TargetPoint::new([0.4, 0., 0., 0., 0., 0.])), 9);
    assert_eq!(a.find(mid), 9);
    assert_eq!(b.find(mid), 5);
    assert_eq!(list.brute_force(mid), 5);
    a.reset();
    assert_eq!(a.find(mid), 5);
}

#[test]
fn stable_bucket_partitions_have_the_minimum_brute_force_distance() {
    for count in [1, 19, 20, 361, 362, 999] {
        let values = (0..count)
            .map(|v| {
                let mut p = point(i64::from((v * 83) % 9999) - 4000, v);
                p.offset = i64::from((v * 13) % 1999);
                p.axes[4] = Parameter::span(-0.15, 0.55).unwrap();
                p
            })
            .collect();
        let list = ParameterList::new(values).unwrap();
        let mut search = list.searcher();
        for i in -40..40 {
            let target = TargetPoint([i * 157, i * 300, 13, -99, i * 500, 50]);
            let nearest = search.nearest(target).fitness(target);
            let brute = list.points()[list.brute_force(target) as usize].fitness(target);
            assert_eq!(nearest, brute);
        }
    }
}

#[test]
fn chunk_grid_uses_y_fastest_and_quart_positions_convert_to_blocks() {
    let temperature = [0., 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7];
    let zero = [0.; 8];
    let grid = ClimateGrid::new(
        [-2, -16, 3],
        [2; 3],
        [&temperature, &zero, &zero, &zero, &zero, &zero],
    )
    .unwrap();
    assert_eq!(grid.target([-2, -15, 3]).unwrap().0[0], 1000);
    assert_eq!(grid.target([-1, -16, 3]).unwrap().0[0], 2000);
    assert_eq!(grid.target([-2, -16, 4]).unwrap().0[0], 4000);
    assert_eq!(grid.target([-3, -16, 3]), None);
    assert_eq!(grid.target([-2, -14, 3]), None);
    let list = ParameterList::new(vec![point(0, 5), point(4000, 9)]).unwrap();
    assert_eq!(
        list.searcher().sample_quart([-2, -16, 4], |block| {
            assert_eq!(block, [-8, -64, 16]);
            [0.4, 0., 0., 0., 0., 0.]
        }),
        9
    );
}

#[test]
fn malformed_points_and_grids_are_rejected() {
    assert!(ParameterList::new(vec![]).is_err());
    assert!(ParameterList::new(vec![point(20001, 0)]).is_err());
    assert!(Parameter::span(0.5, 0.2).is_err());
    assert!(Parameter::span(f32::NAN, 0.2).is_err());
    let mut p = point(0, 0);
    p.offset = -1;
    assert!(ParameterList::new(vec![p]).is_err());
    assert!(ClimateGrid::new([0; 3], [usize::MAX; 3], [&[]; 6]).is_err());
    assert!(ClimateGrid::new([0; 3], [2; 3], [&[1.]; 6]).is_err());
}
