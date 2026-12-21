//! Literal sign storage, packet bodies, and placement compared with the
//! assembled server. The Java listener stops at its text filter.
use super::{front, hanging, placed};
use crate::chunk::{BlockState, Sign, SignText};
use crate::chunk_wire::ChunkIds;
use crate::nbt::{self, Limits};
use crate::protocol::sign;
use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use serde::{Deserialize, de::DeserializeOwned};
use std::path::Path;
use std::process::Command;
use std::{fs, io};

#[derive(Deserialize)]
struct Side {
    lines: [String; 4],
    filtered: Option<[String; 4]>,
    color: String,
    glowing: bool,
}

impl From<Side> for SignText {
    fn from(side: Side) -> Self {
        let mut text = Self::default();
        text.lines = side.lines;
        text.filtered = side.filtered;
        text.color = side.color;
        text.glowing = side.glowing;
        text
    }
}

#[derive(Deserialize)]
struct Saved {
    pos: [i32; 3],
    state: u32,
    front: Side,
    back: Side,
    waxed: bool,
    update: String,
}

#[derive(Deserialize)]
struct Edit {
    pos: [i32; 3],
    front: bool,
    open: String,
    submit: String,
    lines: [String; 4],
}

#[derive(Deserialize, Debug)]
struct Facing {
    state: u32,
    pos: [i32; 3],
    eye: [f64; 2],
    front: bool,
}

#[derive(Deserialize, Debug)]
struct Place {
    clicked: Option<usize>,
    rotation: [f32; 2],
    wet: bool,
    solid: u8,
    state: Option<u32>,
}

#[derive(Deserialize, Debug)]
struct Chain {
    state: u32,
    face: usize,
    chains: bool,
}

#[derive(Deserialize, Debug)]
struct Hanging {
    pos: [i32; 3],
    face: usize,
    replace: bool,
    rotation: [f32; 2],
    wet: bool,
    secondary: bool,
    neighbors: [u32; 6],
    state: Option<u32>,
}

fn block(registry: &RegistrySnapshot, id: u32) -> BlockState {
    let entry = registry.block_state(id).unwrap();
    entry
        .pairs()
        .fold(BlockState::new(entry.name.as_str()), |state, (k, v)| {
            state.with_property(k, v)
        })
}

fn rows<T: DeserializeOwned>(root: &Path, file: &str, count: usize) -> io::Result<Vec<T>> {
    let data = fs::read_to_string(root.join(file))?;
    assert_eq!(data.lines().count(), count, "{file}");
    data.lines()
        .map(|row| Ok(serde_json::from_str(row)?))
        .collect()
}

fn packet(id: u32, hex: &str) -> Vec<u8> {
    assert!(hex.len().is_multiple_of(2));
    let mut bytes = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap());
    assert_eq!(u32::from(bytes.next().unwrap()), id);
    bytes.collect()
}

#[test]
#[ignore = "requires vanilla registry, JDK 25 and assembled Canvas classes"]
fn sign_storage_editor_sides_and_placement_match_canvas() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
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
            "parity/signs/trace.gradle",
            ":canvas-server:rustoliaSignTrace",
        ])
        .arg(format!("-PrustoliaTrace={}", root.display()))
        .output()?;
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    for (i, row) in rows::<Saved>(root, "signs.jsonl", 6)?
        .into_iter()
        .enumerate()
    {
        let bytes = fs::read(root.join(format!("{i}.nbt")))?;
        let tag = nbt::read_file(&bytes, Limits::default()).unwrap();
        let expected = Sign {
            front: row.front.into(),
            back: row.back.into(),
            waxed: row.waxed,
        };
        let kind = Sign::entity_id(&registry.block_state(row.state).unwrap().name).unwrap();
        assert_eq!(Sign::from_nbt_for(&tag, kind)?, expected, "sign {i}");
        assert_eq!(
            nbt::write_file(&expected.to_nbt_for(row.pos, kind)?).unwrap(),
            bytes,
            "sign {i}"
        );
        assert_eq!(
            sign::block_entity_for(&registry, row.pos, &expected, kind)?,
            packet(sign::BLOCK_ENTITY_DATA, &row.update),
            "sign {i}"
        );
    }
    for row in rows::<Edit>(root, "edits.jsonl", 6)? {
        assert_eq!(
            sign::open_editor(row.pos, row.front),
            packet(sign::OPEN_EDITOR, &row.open)
        );
        let update = sign::read(&packet(sign::SIGN_UPDATE, &row.submit))?;
        assert_eq!(update.pos, row.pos);
        assert_eq!(update.front, row.front);
        assert_eq!(update.lines, row.lines);
    }
    for row in rows::<Facing>(root, "facing.jsonl", 520)? {
        let state = block(&registry, row.state);
        assert_eq!(front(&state, row.pos, row.eye), row.front, "{row:?}");
    }
    for row in rows::<Place>(root, "placement.jsonl", 80)? {
        let state = placed(
            "minecraft:oak_sign",
            row.clicked,
            row.rotation,
            row.wet,
            |side| row.solid & (1 << side) != 0,
        );
        assert_eq!(
            state.map(|s| registry.block_id(&s).unwrap()),
            row.state,
            "{row:?}"
        );
    }
    for row in rows::<Chain>(root, "chains.jsonl", 120)? {
        assert_eq!(
            hanging::chains(&block(&registry, row.state), row.face),
            row.chains,
            "{row:?}"
        );
    }
    for row in rows::<Hanging>(root, "hanging.jsonl", 240)? {
        let context = hanging::Placement {
            pos: row.pos,
            face: row.face,
            replace_clicked: row.replace,
            rotation: row.rotation,
            wet: row.wet,
            secondary: row.secondary,
        };
        let state = hanging::placed(&registry, "minecraft:oak_hanging_sign", context, |pos| {
            (0..6)
                .find(|&side| crate::redstone::offset(row.pos, side) == pos)
                .map(|side| block(&registry, row.neighbors[side]))
        });
        assert_eq!(
            state.map(|s| registry.block_id(&s).unwrap()),
            row.state,
            "{row:?}"
        );
    }
    Ok(())
}
