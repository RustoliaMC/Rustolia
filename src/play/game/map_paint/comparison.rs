use super::*;
use crate::maps::colors::VANILLA_MAP_COLORS;
use crate::registry::VANILLA_SNAPSHOT;
use std::fs;
use std::path::Path;

#[derive(serde::Deserialize)]
struct Row {
    scale: u8,
    x: i32,
    z: i32,
    pose: [f64; 2],
    step: u8,
    owned: bool,
    changes: Vec<(usize, u8)>,
}

fn gradle(script: &str, task: &str, dir: &Path) -> io::Result<()> {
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
        script,
        task,
    ])
    .arg(format!("-PrustoliaTrace={}", dir.display()))
    .output()?;
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas and the vanilla registry snapshot"]
fn map_surface_painting_and_incremental_pixels_match_canvas() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    if !Path::new(VANILLA_MAP_COLORS).exists() {
        gradle(
            "parity/registry/map_colors.gradle",
            ":canvas-server:rustoliaMapColorsDump",
            dir.path(),
        )?;
    }
    gradle(
        "parity/crafting/map_paint.gradle",
        ":canvas-server:rustoliaMapPaint",
        dir.path(),
    )?;
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let colors = Colors::load(VANILLA_MAP_COLORS, &registry)?;
    // The Java fixture supplies only block states, from top to bottom.
    // Both implementations must determine surface color and depth.
    let mut chunks = HashMap::new();
    let columns = fs::read_to_string(dir.path().join("columns.jsonl"))?;
    assert_eq!(columns.lines().count(), 6400);
    for line in columns.lines() {
        let (x, z, y, ids): (i32, i32, i32, Vec<u32>) = serde_json::from_str(line)?;
        let pos = ChunkPos::new(x >> 4, z >> 4);
        let chunk = chunks
            .entry(pos)
            .or_insert_with(|| ChunkData::new_flat(pos, -4, 24, &[], "minecraft:plains").unwrap());
        for (dy, id) in ids.into_iter().enumerate() {
            let state = registry.block_state(id).unwrap();
            let block = state
                .pairs()
                .fold(BlockState::new(state.name.as_str()), |block, (k, v)| {
                    block.with_property(k, v)
                });
            chunk.set_block(x, y - dy as i32, z, block).unwrap();
        }
    }
    assert_eq!(chunks.len(), 25);
    let mut surfaces: HashMap<_, _> = chunks
        .into_iter()
        .map(|(pos, chunk)| {
            let surface = Surface::new(&Arc::new(chunk), &registry, &colors, false).unwrap();
            (pos, surface)
        })
        .collect();
    let mut maps = HashMap::new();
    let mut steps = [0usize; 5];
    let mut painted = [0; 5];
    for line in fs::read_to_string(dir.path().join("trace.jsonl"))?.lines() {
        let row: Row = serde_json::from_str(line)?;
        let map = maps.entry(row.scale).or_insert_with(|| MapData {
            x: row.x,
            z: row.z,
            scale: row.scale,
            colors: vec![0; 128 * 128],
            locked: false,
            tracking: true,
            unlimited: false,
            dimension: OVERWORLD.into(),
        });
        let step = &mut steps[usize::from(row.scale)];
        assert_eq!(row.step, [1, 2, 4, 8, 12, 15, 16][*step]);
        assert_eq!(row.owned, row.step != 1);
        *step += 1;
        // Expose only the columns the Java owner was allowed to sample.
        let skipped = ChunkPos::new(0, 0);
        let absent = (!row.owned).then(|| surfaces.remove(&skipped).unwrap());
        let [x, z] = row.pose;
        let mut changes = pixels(map, [x, 64., z], row.step, &surfaces);
        if let Some(surface) = absent {
            surfaces.insert(skipped, surface);
        }
        changes.sort_unstable();
        for (actual, expected) in changes.iter().zip(&row.changes) {
            assert_eq!(actual, expected, "scale {} step {}", row.scale, row.step);
        }
        assert_eq!(
            changes.len(),
            row.changes.len(),
            "scale {} step {}",
            row.scale,
            row.step
        );
        painted[usize::from(row.scale)] += changes.len();
        for (i, color) in changes {
            map.colors[i] = color;
        }
    }
    assert_eq!(steps, [7; 5]);
    assert_eq!(painted, [6399, 1600, 400, 100, 25]);
    Ok(())
}
