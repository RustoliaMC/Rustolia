use super::{team_comparison::packets, time};
use crate::nbt::Tag;
use crate::play::LocalServer;
use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::process::Command;
use std::sync::Arc;
use std::{fs, io};
use time::{ScoreCursor, edit::BoardAction};

#[test]
#[ignore = "requires vanilla registry, JDK 25 and assembled Canvas classes"]
fn scoreboard_live_edits_resets_and_slot_switches_match_canvas() -> io::Result<()> {
    use crate::commands::TriggerAction;
    use BoardAction::*;

    let dir = tempfile::tempdir()?;
    let gradle = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    };
    let output = Command::new(gradle)
        .args([
            "--quiet",
            "--console=plain",
            "--no-configuration-cache",
            "-I",
            "parity/scoreboard/display_edits.gradle",
            ":canvas-server:rustoliaScoreboardDisplayEdits",
        ])
        .arg(format!("-PrustoliaTrace={}", dir.path().display()))
        .output()?;
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let trace = fs::read_to_string(dir.path().join("edits.tsv"))?;
    let states = fs::read_to_string(dir.path().join("trigger.tsv"))?;
    assert_eq!(states.lines().count(), 13);
    assert_eq!(trace.lines().count(), 38);
    assert_eq!(trace.matches('\t').count(), 53);
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let live =
        LocalServer::with_settings(dir.path().join("world"), 0, registry, Default::default())?;
    let time = &live.time;
    let mut viewer = ScoreCursor::default();
    let mut delayed = ScoreCursor::default();
    let mut backlog = Vec::new();
    let mut rows = trace.lines();
    let mut step = |name: &str, actions: Vec<BoardAction>| -> io::Result<()> {
        let mut columns = rows.next().unwrap().split('\t');
        assert_eq!(columns.next(), Some(name));
        let expected = columns.collect::<Vec<_>>();
        for action in actions {
            let result = time.change_scoreboard(&time.objectives(), action);
            if matches!(name, "missing" | "already_enabled" | "relocked") {
                assert!(result.is_err(), "{name}");
            } else {
                assert!(result?, "{name}");
            }
        }
        // A new viewer sees a full snapshot. These packets do not also go
        // to clients that already received the live edits.
        if matches!(name, "rejoin" | "empty" | "primed_join" | "locked_join") {
            assert_eq!(
                packets(time, &mut ScoreCursor::default())?,
                expected,
                "{name}"
            );
        } else {
            assert_eq!(packets(time, &mut viewer)?, expected, "{name}");
            if name == "join" {
                assert_eq!(packets(time, &mut delayed)?, expected);
            } else {
                backlog.extend(expected);
            }
        }
        assert!(packets(time, &mut viewer)?.is_empty(), "{name}");
        Ok(())
    };
    let dummy =
        |name: &str, label: &str| Add(name.into(), "dummy".into(), Tag::String(label.into()));
    let display = |slot: &str, objective: &str| Display(slot.into(), Some(objective.into()));
    let set = |player: &str, objective: &str, n| Set(player.into(), objective.into(), n);
    let reset = |player: &str| Reset(player.into(), Some("wins".into()));
    step("join", vec![])?;
    step(
        "hidden",
        vec![
            dummy("wins", "Wins"),
            dummy("coins", "Coins"),
            set("Ada", "wins", 0),
            set("Ben", "wins", -9),
            set("Ada", "coins", 7),
        ],
    )?;
    step("sidebar", vec![display("sidebar", "wins")])?;
    step("shared", vec![display("list", "wins")])?;
    step("replace_shared", vec![display("sidebar", "coins")])?;
    step("third", vec![display("below_name", "wins")])?;
    step("both_tracked", vec![display("below_name", "coins")])?;
    step("clear_shared", vec![Display("below_name".into(), None)])?;
    step("unchanged", vec![set("Ada", "wins", 0)])?;
    step(
        "scores",
        vec![
            AddScore("Ada".into(), "wins".into(), 6),
            RemoveScore("Ben".into(), "wins".into(), 4),
            set("Ben", "coins", 0),
            set("Cam", "wins", 100),
        ],
    )?;
    step("rejoin", vec![])?;
    step("single", vec![reset("Ada")])?;
    step("last", vec![reset("Cam")])?;
    step("all", vec![Reset("Ben".into(), None)])?;
    step("replace_last", vec![display("sidebar", "wins")])?;
    step("clear_list", vec![Display("list".into(), None)])?;
    step("replace_untracked", vec![display("sidebar", "coins")])?;
    step("hidden_single", vec![set("Ada", "wins", 17), reset("Ada")])?;
    step("hidden_last", vec![set("Cam", "wins", 17), reset("Cam")])?;
    step("share_again", vec![display("list", "coins")])?;
    step("remove_shared", vec![Remove("coins".into())])?;
    step("remove_hidden", vec![Remove("wins".into())])?;
    step("empty", vec![])?;

    step(
        "vote",
        vec![
            Add("vote".into(), "trigger".into(), Tag::String("Vote".into())),
            display("sidebar", "vote"),
        ],
    )?;
    // An unchanged set consumes the trigger with no packet. Compare
    // priming and stored values independently of visible score edits.
    let mut states = states.lines();
    let mut vote = |name: &str, actions: Vec<BoardAction>| -> io::Result<()> {
        step(name, actions)?;
        let current = time.objectives();
        let value = current
            .score("Ada", "vote")
            .map_or_else(|| "-".into(), |n| n.to_string());
        let primed = current.primed("Ada", "vote");
        assert_eq!(states.next().unwrap(), format!("{name}\t{value}\t{primed}"));
        Ok(())
    };
    let enable = || vec![Enable("Ada".into(), "vote".into())];
    let trigger = |action| vec![Trigger("Ada".into(), "vote".into(), action)];
    vote("missing", trigger(TriggerAction::Simple))?;
    vote("enable", enable())?;
    vote("already_enabled", enable())?;
    vote("simple", trigger(TriggerAction::Simple))?;
    vote("relocked", trigger(TriggerAction::Simple))?;
    vote("reenable", enable())?;
    vote("same_value", trigger(TriggerAction::Set(1)))?;
    vote("enable_add", enable())?;
    vote("negative_add", trigger(TriggerAction::Add(-7)))?;
    vote("enable_set", enable())?;
    vote("primed_join", vec![])?;
    vote("negative_set", trigger(TriggerAction::Set(-20)))?;
    vote("locked_join", vec![])?;
    step("remove_vote", vec![Remove("vote".into())])?;
    assert_eq!(rows.next(), None);
    assert_eq!(states.next(), None);
    // An idle client must still receive the intermediate score values and
    // slot assignments after the underlying objectives have been deleted.
    assert_eq!(packets(time, &mut delayed)?, backlog);
    assert!(packets(time, &mut delayed)?.is_empty());
    live.shutdown()
}
