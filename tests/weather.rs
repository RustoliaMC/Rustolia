use rustolia::level::WeatherData;
use rustolia::random::{LegacyRandomSource, RandomSource};
use rustolia::weather::{WeatherClock, WeatherLevels};

fn storm() -> WeatherData {
    WeatherData {
        clear_weather_time: 0,
        rain_time: 1,
        thunder_time: 1,
        raining: true,
        thundering: true,
    }
}

#[test]
fn disabled_rule_freezes_timers_but_raw_levels_and_threshold_events_continue() {
    let mut rng = LegacyRandomSource::new(73);
    let seed = rng.state();
    let mut clock = WeatherClock::new(storm());
    clock.tick(true, &mut rng);
    assert_eq!(clock.data, WeatherData::default());
    for tick in 2..=105 {
        let old = clock.levels;
        clock.tick(false, &mut rng);
        let events: Vec<_> = clock
            .levels
            .changes_since(old)
            .map(|body| body[0])
            .collect();
        assert_eq!(
            events,
            match tick {
                81 => vec![1, 7, 8],
                102.. => vec![],
                _ => vec![7, 8],
            }
        );
    }
    assert_eq!(clock.levels, WeatherLevels::default());
    assert_eq!(clock.data, WeatherData::default());
    assert_eq!(rng.state(), seed);
    clock.tick(true, &mut rng);
    let mut expected = LegacyRandomSource::new(73);
    assert_eq!(
        clock.data.thunder_time,
        expected.next_int_inclusive(12_000, 180_000)
    );
    assert_eq!(
        clock.data.rain_time,
        expected.next_int_inclusive(12_000, 180_000)
    );
}

#[test]
fn clear_override_and_sleep_use_distinct_reset_rules() {
    let mut clock = WeatherClock::new(WeatherData {
        clear_weather_time: 3,
        ..storm()
    });
    let mut rng = LegacyRandomSource::new(91);
    let start = clock;
    clock.sleep(false, true, true);
    assert_eq!(clock, start);
    clock.sleep(true, true, false);
    assert_eq!(clock.levels, start.levels);
    assert_eq!(clock.data.rain_time, 0);
    assert!(!clock.data.raining && clock.data.thundering);
    assert_eq!(clock.data.clear_weather_time, 3);
    for (clear, thunder) in [(2, 0), (1, 1), (0, 1)] {
        clock.tick(true, &mut rng);
        assert_eq!(clock.data.clear_weather_time, clear);
        assert_eq!(clock.data.thunder_time, thunder);
        assert_eq!(clock.data.rain_time, 1);
        assert!(!clock.data.raining && !clock.data.thundering);
    }
    clock.tick(true, &mut rng);
    assert!(clock.data.raining && clock.data.thundering);
    assert_eq!((clock.data.rain_time, clock.data.thunder_time), (0, 0));
}

#[test]
fn raw_thunder_changes_even_when_rain_is_absent() {
    let mut rng = LegacyRandomSource::new(1);
    let mut clock = WeatherClock::new(WeatherData {
        raining: false,
        rain_time: 500,
        thunder_time: 500,
        ..storm()
    });
    assert_eq!(clock.levels, WeatherLevels::default());
    for _ in 0..103 {
        clock.tick(true, &mut rng);
        assert!(!clock.levels.is_thundering());
    }
    assert_eq!(clock.levels.thunder, 1.);
    let mut events = clock.levels.changes_since(WeatherLevels::default());
    assert_eq!(events.next(), Some([8, 63, 128, 0, 0]));
    assert_eq!(events.next(), None);
    assert_eq!(
        WeatherClock::new(clock.data).levels,
        WeatherLevels::default()
    );
}

fn check_trace(mut input: &[u8]) {
    fn take<const N: usize>(input: &mut &[u8]) -> [u8; N] {
        let (head, tail) = input.split_first_chunk().unwrap();
        *input = tail;
        *head
    }
    fn number(input: &mut &[u8]) -> i32 {
        i32::from_be_bytes(take(input))
    }
    fn data(input: &mut &[u8]) -> WeatherData {
        WeatherData {
            clear_weather_time: number(input),
            rain_time: number(input),
            thunder_time: number(input),
            raining: take::<1>(input) == [1],
            thundering: take::<1>(input) == [1],
        }
    }
    let cases = number(&mut input);
    assert_eq!(cases, 15);
    let mut actions = 0;
    let mut packets = 0;
    for case in 0..cases {
        let mut rng = LegacyRandomSource::new(i64::from_be_bytes(take(&mut input)));
        let mut clock = WeatherClock::new(data(&mut input));
        for step in 1..=number(&mut input) {
            actions += 1;
            let [flags] = take(&mut input);
            let old = clock.levels;
            let enabled = flags & 1 == 0;
            if flags & 4 != 0 {
                clock.sleep(enabled, flags & 8 != 0, flags & 16 != 0);
            } else if flags & 2 == 0 {
                clock.tick(enabled, &mut rng);
            }
            assert_eq!(clock.data, data(&mut input), "case {case}, step {step}");
            for level in [clock.levels.rain, clock.levels.thunder] {
                assert_eq!(
                    level.to_be_bytes(),
                    take(&mut input),
                    "case {case}, step {step}"
                );
            }
            for visible in [clock.levels.is_raining(), clock.levels.is_thundering()] {
                assert_eq!(
                    [u8::from(visible)],
                    take(&mut input),
                    "case {case}, step {step}"
                );
            }
            let [count] = take(&mut input);
            let mut events = clock.levels.changes_since(old);
            packets += usize::from(count);
            for _ in 0..count {
                assert_eq!(number(&mut input), 6);
                assert_eq!(take::<1>(&mut input), [39]);
                assert_eq!(
                    events.next(),
                    Some(take(&mut input)),
                    "case {case}, step {step}"
                );
            }
            assert_eq!(events.next(), None, "case {case}, step {step}");
        }
    }
    assert!(input.is_empty());
    assert_eq!((actions, packets), (363, 532));
}

#[test]
#[ignore = "requires pinned Canvas classes and Java 25"]
fn weather_cycle_matches_canvas_global_gate_sleep_and_client_packets() {
    let dir = tempfile::tempdir().unwrap();
    let trace = dir.path().join("cycle.bin");
    let result = std::process::Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--no-configuration-cache",
        "--console=plain",
        "-I",
        "parity/weather/trace.gradle",
        ":canvas-server:rustoliaWeatherCycleTrace",
    ])
    .arg(format!("-PrustoliaTrace={}", trace.display()))
    .output()
    .unwrap();
    assert!(
        result.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    check_trace(&std::fs::read(trace).unwrap());
}
