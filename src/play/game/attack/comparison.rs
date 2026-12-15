//! Replay the assembled server's eligibility, charge and feedback decisions.
use super::super::life::players::allowed_by_team;
use super::*;
use crate::play::roster::combat::reachable;
use crate::registry::CollisionBox;

fn boolean(value: &str) -> bool {
    value.parse().unwrap()
}

fn compare_attack(row: &[&str], line: &str) {
    let [
        id,
        ticks,
        legacy,
        sprinting,
        falling,
        hurt,
        strength,
        damage,
        ticker,
        sounds,
    ] = row
    else {
        panic!("bad attack row {line}");
    };
    let combat = crate::config::Combat {
        restore_old_attack_delay_mechanics: boolean(legacy),
        ..Default::default()
    };
    let (base, modifier, _) = properties(id);
    let mut state = AttackState {
        since: Some(100),
        ..Default::default()
    };
    let now = 100 + ticks.parse::<i64>().unwrap();
    let charge = attack_scale(
        crate::effects::AttackSpeed::default().value(modifier),
        state.elapsed(now),
        combat.restore_old_attack_delay_mechanics,
        0.5,
    );
    assert_eq!(charge.to_bits(), strength.parse::<u32>().unwrap(), "{line}");
    let sprint = boolean(sprinting);
    // The fixture clears all environmental critical exclusions. Its speed
    // puts the attacker outside the sweep threshold on every weapon.
    let attack = Attack::new(charge, sprint, boolean(falling) && !sprint, &combat);
    let attempted = attack.damage(scaled_damage(base, 0., charge), &combat);
    assert_eq!(
        attempted.to_bits(),
        damage.parse::<u32>().unwrap(),
        "{line}"
    );
    state.on_attack(now);
    assert_eq!(state.elapsed(now), ticker.parse::<i64>().unwrap(), "{line}");
    let actual = attack
        .sounds(boolean(hurt), false, false)
        .collect::<Vec<_>>()
        .join(",");
    assert_eq!(actual, *sounds, "{line}");
}

#[test]
#[ignore = "requires JDK 25 and assembled Canvas"]
fn direct_attack_rules_charge_and_feedback_match_canvas() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("combat.txt");
    let output = std::process::Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "-I",
        "parity/combat/rules.gradle",
        ":canvas-server:rustoliaCombatRules",
    ])
    .arg(format!("-PrustoliaTrace={}", path.display()))
    .output()?;
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let mut counts = [0; 3];
    for line in std::fs::read_to_string(path)?.lines() {
        let row: Vec<_> = line.split_ascii_whitespace().collect();
        match row.as_slice() {
            ["team", pvp, team, friendly, same, expected] => {
                let policy = boolean(team).then(|| boolean(friendly));
                let allowed = allowed_by_team(boolean(pvp), policy, boolean(team) && boolean(same));
                assert_eq!(allowed, boolean(expected), "{line}");
                counts[0] += 1;
            }
            ["reach", creative, x, y, z, a, b, c, expected] => {
                let body = CollisionBox {
                    min: [x, y, z].map(|v| v.parse().unwrap()),
                    max: [a, b, c].map(|v| v.parse().unwrap()),
                };
                assert_eq!(
                    reachable([0.; 3], &body, attack_range(boolean(creative))),
                    boolean(expected),
                    "{line}"
                );
                counts[1] += 1;
            }
            ["attack", rest @ ..] => {
                compare_attack(rest, line);
                counts[2] += 1;
            }
            _ => panic!("bad combat row {line}"),
        }
    }
    assert_eq!(counts, [16, 40, 480]);
    Ok(())
}

#[test]
fn attack_charge_tracks_haste_and_fatigue_except_in_legacy_combat() -> io::Result<()> {
    use crate::effects::{ActiveEffects, Details, Kind};
    let mut effects = ActiveEffects::default();
    let effect = Details {
        duration: -1,
        amplifier: 1,
        ambient: false,
        visible: true,
        icon: true,
    };
    let speed = held_speed("minecraft:diamond_sword").unwrap();
    let charge =
        |e: &ActiveEffects, legacy| attack_scale(e.attack_speed().value(speed), 10, legacy, 0.5);
    assert!(charge(&effects, false) < 0.9);
    effects.give(Kind::Haste, effect)?;
    assert_eq!(charge(&effects, false), 1.);
    effects.give(
        Kind::MiningFatigue,
        Details {
            amplifier: 9,
            ..effect
        },
    )?;
    assert_eq!(charge(&effects, false), 0.);
    assert_eq!(charge(&effects, true), 1.);
    Ok(())
}
