//! Compare the same default item stacks, standing dimensions, sheep
//! and strider transitions, golden dandelion locks, and recipe-backed color choices against the pinned server.
use super::{Kind, Mob, offspring::offspring_color};
use crate::auxiliary::EntityPose;
use crate::random::{LegacyRandomSource, RandomSource};
use std::io;
use std::str::{FromStr, SplitAsciiWhitespace};

fn canvas() -> io::Result<String> {
    let dir = tempfile::tempdir()?;
    let trace = dir.path().join("animals.txt");
    let gradle = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    };
    let output = std::process::Command::new(gradle)
        .args([
            "--quiet",
            "--no-configuration-cache",
            "--console=plain",
            "-I",
            "parity/animals/trace.gradle",
            ":canvas-server:rustoliaAnimalTrace",
        ])
        .arg(format!("-PrustoliaTrace={}", trace.display()))
        .output()?;
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(trace)
}

fn take<T: FromStr>(fields: &mut SplitAsciiWhitespace<'_>) -> T
where
    T::Err: std::fmt::Debug,
{
    fields.next().unwrap().parse().unwrap()
}

fn animal(kind: Kind, age: i32) -> Mob {
    let mut mob = Mob::with_uuid(1, [2; 16], kind, EntityPose::default(), false);
    mob.age = age;
    mob
}

fn step(kind: Kind, action: &str, fields: &mut SplitAsciiWhitespace<'_>, line: &str) {
    let actor = 1u128.to_be_bytes();
    let mut subject = animal(kind, take(fields));
    subject.forced_age = take(fields);
    subject.in_love = take(fields);
    subject.age_locked = take(fields);
    subject.love_cause = (subject.in_love > 0).then_some(actor);
    let mut fed = false;
    match action {
        "feed" => fed = subject.feed(actor),
        "tick" => subject.age_tick(),
        "reset" => subject.reset_love(),
        "graze" => subject.graze_growth(),
        _ => panic!("unexpected animal operation {line}"),
    }
    assert_eq!(
        (
            fed,
            subject.age,
            subject.forced_age,
            subject.baby(),
            subject.in_love,
            subject.love_cause
        ),
        (
            take::<bool>(fields),
            take::<i32>(fields),
            take::<i32>(fields),
            take::<bool>(fields),
            take::<i32>(fields),
            take::<bool>(fields).then_some(actor)
        ),
        "{line}"
    );
}

// Natural generation supplies striders without enabling new /summon targets.
fn species(id: &str) -> Kind {
    match id {
        "minecraft:strider" => Kind::Strider,
        _ => Kind::from_id(id).unwrap(),
    }
}

fn toggle(fields: &mut SplitAsciiWhitespace<'_>, line: &str) -> bool {
    let kind = species(fields.next().unwrap());
    let mut mob = animal(kind, take(fields));
    mob.forced_age = take(fields);
    mob.age_locked = take(fields);
    mob.persistent = mob.age_locked;
    mob.brain.age_lock_timer = take(fields);
    let ticks = take::<u8>(fields);
    let used = take::<bool>(fields);
    assert_eq!(mob.can_toggle_age_lock(), used, "{line}");
    let result = mob.toggle_age_lock();
    for _ in 0..ticks {
        mob.age_tick();
    }
    let age = take::<i32>(fields);
    let forced = take::<i32>(fields);
    let locked = take::<bool>(fields);
    assert_eq!(result, used.then_some(locked), "{line}");
    assert_eq!(
        (
            mob.age,
            mob.forced_age,
            mob.age_locked,
            mob.brain.age_lock_timer,
            mob.persistent
        ),
        (
            age,
            forced,
            locked,
            take::<u8>(fields),
            take::<bool>(fields)
        ),
        "{line}"
    );
    used
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn farm_animals_match_canvas() -> io::Result<()> {
    let mut locks = [0; 2];
    let mut foods = [0; 2];
    let (mut sizes, mut steps, mut colors) = (0, 0, 0);
    for line in canvas()?.lines() {
        let mut fields = line.split_ascii_whitespace();
        match fields.next().unwrap() {
            "food" => {
                let kind = species(fields.next().unwrap());
                let id = fields.next().unwrap();
                let expected = take::<bool>(&mut fields);
                assert!(kind.farm_animal(), "{line}");
                assert_eq!(kind.is_food(id), expected, "{line}");
                foods[usize::from(expected)] += 1;
            }
            "size" => {
                let kind = species(fields.next().unwrap());
                let mob = animal(kind, take(&mut fields));
                let expected = [take::<f32>(&mut fields), take::<f32>(&mut fields)].map(f64::from);
                assert_eq!(mob.dimensions(), expected, "{line}");
                sizes += 1;
            }
            "lock" => locks[usize::from(toggle(&mut fields, line))] += 1,
            "mix" => {
                let a = take(&mut fields);
                let b = take(&mut fields);
                let mut random = LegacyRandomSource::new(take(&mut fields));
                assert_eq!(
                    offspring_color(a, b, &mut random),
                    take::<u8>(&mut fields),
                    "{line}"
                );
                assert_eq!(random.next_long(), take::<i64>(&mut fields), "{line}");
                colors += 1;
            }
            "strider" => {
                step(Kind::Strider, fields.next().unwrap(), &mut fields, line);
                steps += 1;
            }
            action => {
                step(Kind::Sheep, action, &mut fields, line);
                steps += 1;
            }
        }
        assert!(fields.next().is_none(), "{line}");
    }
    assert_eq!(locks, [15, 18]);
    assert_eq!(foods, [8278, 12]);
    assert_eq!((sizes, steps, colors), (10, 107, 512));
    Ok(())
}
