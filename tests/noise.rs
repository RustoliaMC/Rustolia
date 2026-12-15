use rustolia::noise::*;
use rustolia::random::{LegacyRandomSource, RandomSource, XoroshiroRandomSource};

#[test]
fn legacy_stream_keeps_the_pinned_gradient_and_octave_sequence() {
    let mut source = LegacyRandomSource::new(0);
    let perlin = PerlinNoise::new(&mut source);
    let mut derivative = [0.125, 0., -0.25];
    let value = perlin.noise_with_derivative(0., 0., 0., &mut derivative);
    assert_eq!(value.to_bits() as i32, -1111233614);
    assert_eq!(value, perlin.get_2d(0., 0.));
    assert_eq!(
        derivative.map(|x| x.to_bits() as i32),
        [-1129270304, -1080410961, -1100244194]
    );
    let simplex = SimplexNoise::new(&mut source);
    assert_eq!(simplex.get_2d(0., 0.).to_bits(), 1042479448);
    assert_eq!(simplex.get(0., 0., 0.).to_bits() as i32, -1095024821);
    let at_origin = SimplexNoise::with_discarded_offset(&mut source, true);
    assert_eq!(at_origin.get(0., 0., 0.), 0.);
    let parity = NormalNoise::create_parity(-6, &[1., 0., 0.25, 1.5, 0.5]).unwrap();
    assert_eq!(parity.range()[1].to_bits(), 1071026117);
    assert_eq!(
        parity.create(&mut source).get_2d(0., 0.).to_bits() as i32,
        -1113386456
    );
    let nether = parity.create_for_legacy_nether_biome(&mut source).unwrap();
    assert_eq!(nether.get_2d(0., 0.).to_bits(), 1026025372);
}

#[test]
fn repeated_periods_and_discarded_offsets_obey_java_conventions() {
    let mut source = XoroshiroRandomSource::new(-44);
    let perlin = PerlinNoise::new(&mut source);
    let base = perlin.get(-4.5, 7.25, 33.);
    assert_eq!(perlin.get(-4.5 + 33554432., 7.25, 33. - 33554432.), base);
    let mut other = source.clone();
    SimplexNoise::new(&mut source);
    SimplexNoise::with_discarded_offset(&mut other, true);
    assert_eq!(source.state(), other.state());
    let zero = NormalNoise::create_parity(0, &[0.])
        .unwrap()
        .create(&mut source);
    other.fork_positional();
    other.fork_positional();
    assert_eq!(source.state(), other.state());
    assert_eq!(zero.get(12., -13., 14.), 0.);
}

#[test]
fn volume_uses_y_then_x_then_z_and_validates_before_writes() {
    let noise = PerlinNoise::new(&mut LegacyRandomSource::new(5));
    let volume = DensityVolume::new([2, 3, 4], [-17, -63, 32], [4, 8, 3]).unwrap();
    let mut values = [0.25; 24];
    assert_eq!(
        noise.add_to_volume(&mut values[..23], volume, 1., 1., 1.),
        Err(NoiseError::BufferSize)
    );
    assert_eq!(values, [0.25; 24]);
    noise
        .add_to_volume(&mut values, volume, 0.25, -0.5, 0.75)
        .unwrap();
    for z in 0..4 {
        for x in 0..2 {
            for y in 0..3 {
                let sample = noise.get(
                    (-17. + x as f64 * 4.) * 0.25,
                    (-63. + y as f64 * 8.) * (-0.5),
                    (32. + z as f64 * 3.) * 0.25,
                );
                assert_eq!(values[y + 3 * (x + 2 * z)], 0.25 + 0.75 * sample);
            }
        }
    }
}

#[test]
fn shape_and_parameter_limits_reject_bad_input_without_consuming_randomness() {
    assert!(DensityVolume::new([0, 1, 1], [0; 3], [1; 3]).is_err());
    assert!(DensityVolume::new([usize::MAX; 3], [0; 3], [1; 3]).is_err());
    assert!(DensityVolume::new([2; 3], [i32::MAX; 3], [1; 3]).is_err());
    assert!(DensityVolume::new([2; 3], [0; 3], [1, -1, 1]).is_err());
    assert!(NormalNoise::create_parity(0, &[]).is_err());
    assert!(NormalNoise::create_parity(-33, &[1.]).is_err());
    assert!(NormalNoise::create_parity(0, &[1.; 33]).is_err());
    for value in [-1., 1_000_001., f64::NAN, f64::INFINITY] {
        assert!(NormalNoise::create_parity(0, &[value]).is_err());
        assert!(NormalNoise::new(0, value, &[1.], Normalization::Enabled).is_err());
    }
    let mut source = LegacyRandomSource::new(777);
    let before = source.state();
    let p = NormalNoise::create_parity(-1, &[1.; 3]).unwrap();
    assert!(matches!(
        p.create_for_legacy_nether_biome(&mut source),
        Err(NoiseError::PositiveLegacyOctave)
    ));
    assert_eq!(source.state(), before);
}
