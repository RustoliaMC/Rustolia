use super::{put_varint, send_update, time};
use crate::play::{LocalServer, RegistrySnapshot, TickRate, World};
use std::process::Command;
use std::sync::Arc;
use std::{fs, io};
use time::ScoreCursor;

pub(super) fn trace(script: &str, task: &str) -> io::Result<tempfile::TempDir> {
    let trace = tempfile::tempdir()?;
    let dir = trace.path();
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
    ])
    .arg(format!("parity/level/{script}"))
    .arg(format!(":canvas-server:{task}"))
    .arg(format!("-PrustoliaTrace={}", dir.display()))
    .output()?;
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let root = dir.join("world");
    let (world, executor) = World::open(&root, TickRate::default())?;
    executor.shutdown().unwrap();
    drop(world);
    let path = root.join("data/minecraft/scoreboard.dat");
    fs::create_dir_all(path.parent().unwrap())?;
    fs::copy(dir.join("seed.dat"), path)?;
    Ok(trace)
}

pub(super) fn packets(time: &time::Time, cursor: &mut ScoreCursor) -> io::Result<Vec<String>> {
    let mut packets = Vec::new();
    if let Some(update) = time.scoreboard(cursor) {
        send_update(update, |id, body| {
            use std::fmt::Write;
            let mut data = Vec::new();
            put_varint(&mut data, id as usize);
            data.extend(body);
            let mut hex = String::with_capacity(data.len() * 2);
            for value in data {
                write!(hex, "{value:02x}").unwrap();
            }
            packets.push(hex);
            Ok(())
        })?;
    }
    Ok(packets)
}

#[test]
#[ignore = "requires vanilla registry, JDK 25 and assembled Canvas classes"]
fn team_packets_and_saves_match_canvas() -> io::Result<()> {
    use crate::level::read_gzip;
    use crate::nbt::Tag;
    use time::teams::{TeamAction::*, TeamOption::*};

    let trace = trace("team_packets.gradle", "rustoliaTeamPackets")?;
    let dir = trace.path();
    let rows = fs::read_to_string(dir.join("packets.tsv"))?;
    let phase = |name: &str| {
        rows.lines()
            .map(|line| line.split_once('\t').unwrap())
            .filter_map(|(phase, body)| (phase == name).then_some(body))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ["join", "modify", "members", "change", "rejoin"].map(|name| phase(name).len()),
        [5, 9, 3, 6, 5]
    );
    let root = dir.join("world");
    let path = root.join("data/minecraft/scoreboard.dat");
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let start = || LocalServer::with_settings(&root, 0, registry.clone(), Default::default());
    let live = start()?;
    let time = &live.time;
    let mut cursor = ScoreCursor::default();
    // getPlayerTeams() iteration sends gold before plain. packPlayerTeams()
    // uses the opposite traversal, so keep list order in both comparisons.
    assert_eq!(packets(time, &mut cursor)?, phase("join"));
    let apply = |action| -> io::Result<()> {
        assert!(time.change_team(&time.teams(), action)?.is_some());
        Ok(())
    };
    for option in [
        Display(Tag::String("Trail".into())),
        Prefix(Tag::String("[T] ".into())),
        Suffix(Tag::String(" !".into())),
        Color(Some(10)),
        FriendlyFire(false),
        SeeInvisibles(false),
        NameTag(2),
        DeathMessage(3),
        Collision(3),
    ] {
        apply(Modify("plain".into(), option))?;
    }
    assert_eq!(packets(time, &mut cursor)?, phase("modify"));
    for member in ["Xiu", "Kai", "Ada"] {
        apply(Join("plain".into(), member.into()))?;
    }
    // The one-argument leave removes Ben silently. The existing dirty
    // snapshot still needs to contain that removal at the next save.
    apply(Leave("Ben".into()))?;
    assert_eq!(packets(time, &mut cursor)?, phase("members"));
    time.save()?;
    assert_eq!(read_gzip(&path)?, read_gzip(&dir.join("modified.dat"))?);

    apply(Modify("plain".into(), Color(None)))?;
    apply(Add("temp".into(), None))?;
    apply(Join("temp".into(), "Mira".into()))?;
    apply(Join("temp".into(), "Neo".into()))?;
    apply(Remove("temp".into()))?;
    assert_eq!(packets(time, &mut cursor)?, phase("change"));
    live.shutdown()?;
    assert_eq!(read_gzip(&path)?, read_gzip(&dir.join("final.dat"))?);
    let live = start()?;
    assert_eq!(
        packets(&live.time, &mut ScoreCursor::default())?,
        phase("rejoin")
    );
    live.shutdown()
}
