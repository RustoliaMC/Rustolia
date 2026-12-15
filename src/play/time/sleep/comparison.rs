use super::super::tests::test_time;
use super::{Sleep, Time};
use crate::clocks::OVERWORLD;
use crate::level::WeatherData;
use crate::weather::WeatherClock;
use serde::Deserialize;
use std::{fs, io};

#[derive(Deserialize)]
struct Vote {
    active: i32,
    spectators: i32,
    sleeping: i32,
    shallow: i32,
    percent: i32,
    day: i64,
    ticks: i64,
    advance_time: bool,
    advance_weather: bool,
    raining: bool,
    thundering: bool,
    rain_stops: bool,
    thunder_stops: bool,
    needed: i32,
    enough: bool,
    deep: bool,
    target: i64,
    after_rain: bool,
    after_thunder: bool,
    woke: bool,
}

#[derive(Deserialize)]
struct Light {
    day: i64,
    raining: bool,
    thundering: bool,
    darkening: u8,
    can_sleep: bool,
}

fn reset(time: &Time, day: i64, raining: bool, thundering: bool) -> io::Result<()> {
    let mut state = time.0.lock().unwrap();
    state.sleep = Sleep::default();
    state.clocks.set_total_ticks(OVERWORLD, day)?;
    state.weather.clock = WeatherClock::new(WeatherData {
        rain_time: 1000,
        thunder_time: 1000,
        clear_weather_time: 0,
        raining,
        thundering,
    });
    Ok(())
}

fn replay(time: &Time, row: &str) -> io::Result<()> {
    let v: Vote = serde_json::from_str(row)?;
    reset(time, v.day, v.raining, v.thundering)?;
    {
        let mut state = time.0.lock().unwrap();
        state.clocks.set_advance_time(v.advance_time);
        state.rules.values.advance_time = v.advance_time;
        state.rules.values.advance_weather = v.advance_weather;
        state.rules.values.players_sleeping_percentage = v.percent;
        state.sleeping.rain_stops_after_sleep = v.rain_stops;
        state.sleeping.thunder_stops_after_sleep = v.thunder_stops;
    }
    let players = v.active + v.spectators;
    for id in 0..players {
        time.sleep_join(id, id >= v.active);
    }
    for id in 0..v.sleeping {
        assert!(time.begin_sleep(id, false, false), "{row}");
    }
    for tick in 1..v.ticks {
        time.0.lock().unwrap().tick(tick, true);
    }
    let total = v.sleeping + v.shallow;
    for id in v.sleeping..total {
        assert!(time.begin_sleep(id, false, false), "{row}");
    }
    let notice = (total > 0 && v.percent <= 100).then_some((total, v.needed));
    for id in 0..players {
        assert_eq!(time.poll_sleep(id), (false, notice), "{row}");
    }
    {
        let mut state = time.0.lock().unwrap();
        let needed = state.sleep.needed(v.percent);
        assert_eq!(needed, v.needed, "{row}");
        assert_eq!(state.sleep.timers.len() as i32 >= needed, v.enough, "{row}");
        state.tick(v.ticks, true);
        assert_eq!(
            state.clocks.state(OVERWORLD)?.total_ticks,
            v.target,
            "{row}"
        );
        assert_eq!(state.weather.clock.data.raining, v.after_rain, "{row}");
        assert_eq!(
            state.weather.clock.data.thundering, v.after_thunder,
            "{row}"
        );
        assert_eq!(state.sleep.timers.is_empty() && total > 0, v.deep, "{row}");
    }
    for id in 0..players {
        assert_eq!(time.poll_sleep(id), (v.woke && id < total, None), "{row}");
        assert_eq!(time.poll_sleep(id), (false, None), "{row}");
    }
    Ok(())
}

#[test]
#[ignore = "requires vanilla registry, JDK 25 and assembled Canvas classes"]
fn sleep_votes_wake_clock_weather_and_bed_brightness_match_canvas() -> io::Result<()> {
    let trace = tempfile::tempdir()?;
    let gradle = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    };
    let status = std::process::Command::new(gradle)
        .args([
            "--quiet",
            "--no-configuration-cache",
            "--console=plain",
            "-I",
            "parity/respawn/sleep.gradle",
            ":canvas-server:rustoliaSleepTrace",
        ])
        .arg(format!("-PrustoliaTrace={}", trace.path().display()))
        .status()?;
    assert!(status.success());
    let time = test_time();
    let votes = fs::read_to_string(trace.path().join("trace.jsonl"))?;
    let light = fs::read_to_string(trace.path().join("light.jsonl"))?;
    assert_eq!((votes.lines().count(), light.lines().count()), (19, 57));
    for row in votes.lines() {
        replay(&time, row)?;
    }
    for row in light.lines() {
        let v: Light = serde_json::from_str(row)?;
        reset(&time, v.day, v.raining, v.thundering)?;
        let (day, levels) = time.climate();
        let dark = crate::mobs::sky_darkening(day, levels.rain, levels.thunder);
        assert_eq!(dark, v.darkening, "{row}");
        assert_eq!(time.is_dark_outside(), v.can_sleep, "{row}");
        time.sleep_join(1, false);
        assert_eq!(time.begin_sleep(1, false, false), v.can_sleep, "{row}");
    }
    Ok(())
}

#[test]
#[ignore = "requires vanilla registry"]
fn deep_sleep_waits_for_the_owner_and_rearms_on_entry() -> io::Result<()> {
    let time = test_time();
    reset(&time, 15_000, false, false)?;
    time.sleep_join(1, false);
    assert!(time.begin_sleep(1, false, true));
    let mut cursor = super::super::Cursor::default();
    for tick in 1..=102 {
        let mut state = time.0.lock().unwrap();
        state.tick(tick, true);
        state.sleep.snapshot(&mut cursor, 1);
        assert_eq!(cursor.check_deep, tick >= 100);
        assert_eq!(cursor.sleep_ticks, tick.min(100) as i32);
    }
    assert!(!time.poll_sleep(1).0);
    time.finish_deep_sleep(1, true);
    for tick in 103..=205 {
        let mut state = time.0.lock().unwrap();
        state.tick(tick, true);
        state.sleep.snapshot(&mut cursor, 1);
        assert!(!cursor.check_deep);
        assert_eq!(cursor.sleep_ticks, i32::MIN + (tick - 102) as i32);
    }
    assert!(!time.poll_sleep(1).0);
    time.stop_sleep(1);
    assert!(time.begin_sleep(1, false, true));
    for tick in 206..=305 {
        time.0.lock().unwrap().tick(tick, true);
    }
    time.0.lock().unwrap().sleep.snapshot(&mut cursor, 1);
    assert!(cursor.check_deep);
    time.finish_deep_sleep(1, false);
    time.0.lock().unwrap().tick(306, true);
    assert!(time.poll_sleep(1).0);
    Ok(())
}

#[test]
#[ignore = "requires vanilla registry"]
fn sleep_votes_follow_mode_changes_disconnects_and_natural_dawn() -> io::Result<()> {
    let time = test_time();
    reset(&time, 15_000, false, false)?;
    for id in 1..=3 {
        time.sleep_join(id, false);
    }
    assert!(time.begin_sleep(1, false, false));
    assert_eq!(time.poll_sleep(3), (false, Some((1, 3))));
    time.sleep_join(2, true);
    assert!(!time.begin_sleep(2, false, false));
    assert_eq!(time.poll_sleep(2), (false, Some((1, 2))));
    for tick in 1..=100 {
        time.sleep_join(1, false);
        time.0.lock().unwrap().tick(tick, tick != 50);
    }
    time.sleep_leave(3);
    assert_eq!(time.poll_sleep(1), (false, Some((1, 1))));
    time.0.lock().unwrap().tick(101, true);
    assert_eq!(time.poll_sleep(1), (true, None));
    assert_eq!(
        time.0.lock().unwrap().clocks.state(OVERWORLD)?.total_ticks,
        24_000
    );

    reset(&time, 23_000, false, false)?;
    time.sleep_join(1, false);
    time.sleep_join(2, false);
    assert!(time.begin_sleep(1, false, false));
    assert!(time.begin_sleep(2, false, false));
    time.stop_sleep(2);
    for tick in 1..=1000 {
        time.0.lock().unwrap().tick(tick, true);
    }
    assert_eq!(time.poll_sleep(1), (true, None));
    assert_eq!(time.poll_sleep(2), (false, None));
    assert_eq!(
        time.0.lock().unwrap().clocks.state(OVERWORLD)?.total_ticks,
        24_000
    );
    Ok(())
}
