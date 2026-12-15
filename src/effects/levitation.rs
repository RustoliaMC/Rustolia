//! Replay real LivingEntity.travelInAir and MobEffectInstance.tickServer
//! through normal mob travel and timed effect delivery.
use super::*;
use crate::auxiliary::EntityPose;
use crate::mobs::{Kind as MobKind, Mob};
use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};

fn details(duration: i32, amplifier: &str) -> Details {
    Details {
        duration,
        amplifier: amplifier.parse().unwrap(),
        ambient: false,
        visible: true,
        icon: true,
    }
}

fn compare(registry: &RegistrySnapshot, trace: &str) -> io::Result<()> {
    let air = registry.default_block_state("minecraft:air").unwrap();
    let template = Mob::new(1, MobKind::Zombie, EntityPose::default(), false)?;
    let mut active = ActiveEffects::default();
    let mut counts = [0; 3];
    for row in trace.lines() {
        let fields: Vec<_> = row.split_whitespace().collect();
        match fields.as_slice() {
            ["air", amp, y, result] => {
                let mut mob = template.clone();
                mob.pose.pos = [8.5, 128., 8.5];
                mob.pose.motion[1] = y.parse().unwrap();
                mob.effects.give(Kind::Levitation, details(200, amp))?;
                mob.travel(registry, None, &|_, _, _| Some(air), [0.; 2], false)?;
                assert_eq!(
                    mob.pose.motion[1].to_bits(),
                    result.parse::<f64>().unwrap().to_bits(),
                    "{row}"
                );
                counts[0] += 1;
            }
            [
                "tick",
                amp,
                inverted,
                harm,
                duration,
                age,
                action,
                amount,
                keep,
                remaining,
            ] => {
                let age: u32 = age.parse().unwrap();
                let kind = if harm.parse().unwrap() {
                    Kind::InstantDamage
                } else {
                    Kind::InstantHealth
                };
                if age == 0 {
                    active = ActiveEffects::default();
                    assert_eq!(
                        active.give(kind, details(duration.parse().unwrap(), amp))?,
                        Some(Event::Added(kind))
                    );
                }
                let mut expected = Vec::new();
                match *action {
                    "heal" => expected.push(Event::Heal(amount.parse().unwrap())),
                    "magic" => expected.push(Event::MagicDamage(amount.parse().unwrap())),
                    "none" => counts[2] += 1,
                    _ => panic!("{row}"),
                }
                if !keep.parse::<bool>().unwrap() {
                    expected.push(Event::Removed(kind));
                }
                assert_eq!(
                    active.tick_living(age, inverted.parse().unwrap()),
                    expected,
                    "{row}"
                );
                assert_eq!(
                    active
                        .get(kind)
                        .map_or(0, |effect| effect.current().duration),
                    remaining.parse::<i32>().unwrap(),
                    "{row}"
                );
                counts[1] += 1;
            }
            _ => panic!("{row}"),
        }
    }
    assert_eq!(counts, [1792, 4096, 1024]);
    Ok(())
}

#[test]
#[ignore = "requires JDK 25, the vanilla registry snapshot and assembled Canvas"]
fn levitation_and_timed_instant_effects_match_canvas() -> io::Result<()> {
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let dir = tempfile::tempdir()?;
    let trace = dir.path().join("levitation.txt");
    let run = std::process::Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--no-configuration-cache",
        "--console=plain",
        "-I",
        "parity/effects/levitation.gradle",
        ":canvas-server:rustoliaLevitation",
    ])
    .arg(format!("-PrustoliaTrace={}", trace.display()))
    .output()?;
    assert!(
        run.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    compare(&registry, &std::fs::read_to_string(trace)?)
}
