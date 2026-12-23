use super::bed_spawn::resolve;
use crate::chunk::BlockState;
use crate::nbt::{Limits, read_network};
use crate::player_data::{PlayerData, RespawnConfig};
use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::collections::HashMap;
use std::{fs, io};

#[derive(serde::Deserialize)]
struct Row {
    name: String,
    dimension: String,
    pos: [i32; 3],
    rotation: [f32; 2],
    forced: bool,
    respawn: Vec<u8>,
    config: Vec<u8>,
    ground: Option<i32>,
    #[serde(default)]
    blocks: Vec<(i32, i32, i32, u32)>,
    pose: Option<(f64, f64, f64, f32, f32)>,
}

fn player_config(row: &Row) -> io::Result<RespawnConfig> {
    let expected = RespawnConfig {
        dimension: row.dimension.clone(),
        pos: row.pos,
        rotation: row.rotation,
        forced: row.forced,
    };
    let base = PlayerData::new_creative("Sleeper", [1; 16], Default::default())?.into_nbt();
    let saved = read_network(&row.config, Limits::default()).unwrap();
    let mut imported = base.clone();
    imported.insert("respawn", saved.clone());
    let mut player = PlayerData::from_nbt(imported, [1; 16])?;
    let actual = player.respawn_config()?.unwrap();
    assert_eq!(actual, expected, "{}", row.name);
    player.set_respawn_config(None)?;
    assert_eq!(player.as_nbt(), &base);

    // The standalone LevelData.RespawnData codec has the same fields as
    // ServerPlayer.RespawnConfig with the optional forced flag omitted.
    let unforced = RespawnConfig {
        forced: false,
        ..expected.clone()
    };
    player.set_respawn_config(Some(&unforced))?;
    let data = read_network(&row.respawn, Limits::default()).unwrap();
    assert_eq!(player.as_nbt().get("respawn"), Some(&data), "{}", row.name);
    player.set_respawn_config(Some(&expected))?;
    assert_eq!(player.as_nbt().get("respawn"), Some(&saved), "{}", row.name);
    Ok(actual)
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas and the vanilla registry snapshot"]
fn personal_respawn_codec_and_bed_positions_match_canvas() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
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
        "parity/respawn/trace.gradle",
        ":canvas-server:rustoliaRespawnTrace",
    ])
    .arg(format!("-PrustoliaTrace={}", dir.path().display()))
    .output()?;
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let (mut codec_only, mut resolved, mut failed) = (0, 0, 0);
    let (mut anchors, mut rejected_anchors) = (0, 0);
    for line in fs::read_to_string(dir.path().join("trace.jsonl"))?.lines() {
        let row: Row = serde_json::from_str(line)?;
        let config = player_config(&row)?;
        let Some(ground) = row.ground else {
            codec_only += 1;
            continue;
        };
        let mut blocks = HashMap::new();
        for (x, y, z, id) in row.blocks {
            let state = registry.block_state(id).unwrap();
            let block = state
                .pairs()
                .fold(BlockState::new(state.name.as_str()), |s, (k, v)| {
                    s.with_property(k, v)
                });
            blocks.insert([x, y, z], block);
        }
        let border = crate::level::WorldBorder::default().at(0).edges(29_999_984);
        let pose = resolve(&config, border, &registry, |pos| {
            Some(blocks.get(&pos).cloned().unwrap_or_else(|| {
                BlockState::new(if pos[1] == ground {
                    "minecraft:stone"
                } else {
                    "minecraft:air"
                })
            }))
        });
        let actual = pose.map(|p| (p.pos, p.rotation));
        let expected = row
            .pose
            .map(|(x, y, z, yaw, pitch)| ([x, y, z], [yaw, pitch]));
        assert_eq!(actual, expected, "{}", row.name);
        match (row.name.starts_with("anchor_"), expected.is_some()) {
            (false, true) => resolved += 1,
            (false, false) => failed += 1,
            (true, true) => anchors += 1,
            (true, false) => rejected_anchors += 1,
        }
    }
    assert_eq!((codec_only, resolved, failed), (4, 58, 8));
    assert_eq!((anchors, rejected_anchors), (28, 3));
    Ok(())
}
