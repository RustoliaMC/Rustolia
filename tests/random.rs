use rustolia::random::*;

#[test]
fn pinned_stream_vectors_keep_signed_low_words_and_float_rounding() {
    let mut legacy = LegacyRandomSource::new(0);
    assert_eq!(legacy.next_int(), -1155484576);
    assert_eq!(legacy.next_long(), -3109364765729502342);
    assert!(legacy.next_boolean());
    assert_eq!(legacy.next_float().to_bits(), 1059270089);
    assert_eq!(legacy.next_double().to_bits(), 4599238979865280512);
    let mut xor = XoroshiroRandomSource::new(0);
    assert_eq!(xor.next_int(), -160476802);
    assert_eq!(xor.next_long(), -3694039286755638414);
    assert!(!xor.next_boolean());
    assert_eq!(xor.next_float().to_bits(), 1039130408);
    assert_eq!(xor.next_double().to_bits(), 4591849461788966912);
}

fn checkpoint<R: RandomSource>(mut stream: R) {
    stream.next_gaussian();
    let mut restored = R::from_state(stream.state()).unwrap();
    for _ in 0..100 {
        assert_eq!(
            restored.next_gaussian().to_bits(),
            stream.next_gaussian().to_bits()
        );
        assert_eq!(restored.next_long(), stream.next_long());
        assert_eq!(
            restored.next_bounded(1073741825),
            stream.next_bounded(1073741825)
        );
    }
}

#[test]
fn checkpoints_preserve_gaussian_cache_and_wrapped_count() {
    checkpoint(LegacyRandomSource::new(123));
    checkpoint(XoroshiroRandomSource::new(456));
    checkpoint(WorldgenRandom::new(LegacyRandomSource::new(-789)));
    checkpoint(WorldgenRandom::new(XoroshiroRandomSource::new(i64::MIN)));
    let mut world = WorldgenRandom::new(XoroshiroRandomSource::new(-1));
    world.next_long();
    assert_eq!(world.count(), 2);
    world.next_gaussian();
    let count = world.count();
    let cached = world.state().gaussian.unwrap();
    world.set_seed(123);
    assert_eq!(world.next_gaussian().to_bits(), cached.to_bits());
    world.fork_positional();
    assert_eq!(world.count(), count);
    let mut state = world.state();
    state.count = i32::MAX;
    let mut restored = WorldgenRandom::<XoroshiroRandomSource>::from_state(state).unwrap();
    restored.next_int();
    assert_eq!(restored.count(), i32::MIN);
}

#[test]
fn noncanonical_checkpoints_are_rejected() {
    assert!(
        LegacyRandomSource::from_state(RandomState {
            seed: 1 << 48,
            gaussian: None
        })
        .is_none()
    );
    assert!(
        XoroshiroRandomSource::from_state(RandomState {
            seed: [0; 2],
            gaussian: None
        })
        .is_none()
    );
    assert!(
        LegacyRandomSource::from_state(RandomState {
            seed: 0,
            gaussian: Some(f64::NAN)
        })
        .is_none()
    );
    assert_ne!(
        XoroshiroRandomSource::from_pair([0; 2]).state().seed,
        [0; 2]
    );
}

#[test]
fn forks_are_reproducible_independent_of_sampling_order() {
    let factory = XoroshiroRandomSource::new(-9).fork_positional();
    let mut first = factory.at(2, -64, 3);
    let mut second = factory.at(2, -64, 3);
    assert_eq!(first.next_double(), second.next_double());
    factory.from_hash_of("minecraft:terrain").consume_count(500);
    assert_eq!(first.next_long(), second.next_long());
    let mut legacy = LegacyRandomSource::new(7);
    assert_eq!(
        legacy.fork_positional().from_seed(42).next_int(),
        LegacyRandomSource::new(42).next_int()
    );
}

#[test]
#[should_panic(expected = "bound must be positive")]
fn invalid_bound_fails_before_sampling() {
    LegacyRandomSource::new(0).next_bounded(0);
}
