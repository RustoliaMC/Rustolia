//! ExperienceCommand operates on the player directly, without orb pickup,
//! equipment repairs or a PlayerExpChangeEvent.
use super::{Experience, invalid, io};
use crate::commands::{ExperienceAction, ExperienceUnit};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// Query value, or one accepted target for add and set.
    pub result: i32,
    /// ServerPlayer invalidates lastSentExp even on a saturated nonzero add.
    pub sync: bool,
    /// First level eligible for a sound. The caller applies the tick cooldown.
    pub level_up: Option<i32>,
}

impl Experience {
    /// A rejected set-points target is skipped by Canvas's response tracker.
    /// Keep failed proposals atomic, including extreme Java float results
    /// that cannot be stored as valid player XP.
    pub fn command(
        &mut self,
        action: ExperienceAction,
        unit: ExperienceUnit,
    ) -> io::Result<Option<Outcome>> {
        use ExperienceAction::*;
        use ExperienceUnit::*;
        self.validate()?;
        let mut next = *self;
        let mut outcome = Outcome {
            result: 1,
            sync: false,
            level_up: None,
        };
        match (action, unit) {
            (Query, Levels) => outcome.result = self.level,
            (Query, Points) => {
                outcome.result = (self.progress * self.needed() as f32).floor() as i32;
            }
            (Set(amount), _) if amount < 0 => return Err(invalid("negative experience set")),
            (Set(amount), Levels) => {
                outcome.sync = self.level != amount;
                next.level = amount;
            }
            (Set(amount), Points) => {
                let cost = self.needed();
                if amount >= cost {
                    return Ok(None);
                }
                let limit = cost as f32;
                let value = (amount as f32 / limit).clamp(0., (limit - 1.) / limit);
                if value != self.progress {
                    next.progress = value;
                    outcome.sync = true;
                }
            }
            (Add(0), _) => (),
            (Add(amount), Levels) => {
                next.give_levels(amount);
                outcome.sync = true;
                if amount > 0 && next.level % 5 == 0 {
                    outcome.level_up = Some(next.level);
                }
            }
            (Add(amount), Points) => {
                outcome.level_up = next.apply_points(amount)?;
                outcome.sync = true;
            }
        }
        next.validate()?;
        *self = next;
        Ok(Some(outcome))
    }
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_experience_command_callbacks_and_sync() -> io::Result<()> {
    use std::process::Command;

    let dir = tempfile::tempdir()?;
    let trace = dir.path().join("experience.txt");
    let output = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "-I",
        "parity/experience/command.gradle",
        ":canvas-server:rustoliaExperienceCommandTrace",
    ])
    .arg(format!("-PrustoliaTrace={}", trace.display()))
    .output()?;
    assert!(
        output.status.success(),
        "Canvas experience command trace failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let mut count = 0;
    let mut unsavable = 0;
    for line in std::fs::read_to_string(trace)?.lines() {
        let row: [i32; 12] = line
            .split_whitespace()
            .map(|s| s.parse::<i32>().unwrap())
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        let [
            initial,
            unit,
            action,
            amount,
            accepted,
            result,
            level,
            bits,
            total,
            score,
            sync,
            sound,
        ] = row;
        let before = Experience {
            level: initial,
            progress: 0.625,
            total: i32::MAX - 17,
            score: i32::MAX - 5,
            seed: 476,
        };
        let action = match action {
            0 => ExperienceAction::Add(amount),
            1 => ExperienceAction::Set(amount),
            2 => ExperienceAction::Query,
            _ => unreachable!(),
        };
        let unit = [ExperienceUnit::Points, ExperienceUnit::Levels][unit as usize];
        let mut actual = before;
        let outcome = actual.command(action, unit);
        count += 1;
        // At extreme levels the Java calculation can divide by a wrapped
        // zero or round to 1.0. PlayerData rejects both kinds of fraction.
        if !(0.0..1.0).contains(&f32::from_bits(bits as u32)) {
            assert!(outcome.is_err(), "{line}");
            assert_eq!(actual, before);
            unsavable += 1;
            continue;
        }
        let expected = (accepted != 0).then_some(Outcome {
            result,
            sync: sync != 0,
            level_up: (sound != 0).then_some(sound),
        });
        assert_eq!(outcome?, expected, "{line}");
        assert_eq!(
            (
                actual.level,
                actual.progress.to_bits() as i32,
                actual.total,
                actual.score,
                actual.seed
            ),
            (level, bits, total, score, before.seed),
            "{line}"
        );
    }
    assert_eq!((count, unsavable), (393, 4));
    Ok(())
}
