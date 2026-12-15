use rustolia::chunk::DATA_VERSION;
use rustolia::level::{Dimension, WorldBorder, dimension_path};
use rustolia::nbt::{self, Compound, Tag};
use rustolia::storage::Compression;
use std::fs;
use std::io::Read;
use std::path::Path;

fn dimension(root: &Path) -> Dimension {
    let id = "minecraft:overworld".to_owned();
    Dimension {
        path: dimension_path(root, &id).unwrap(),
        id,
    }
}

fn saved(ticks: i64) -> Compound {
    let double = |n: f64| Tag::Double(n.to_bits());
    let data: Compound = [
        ("center_x", double(-80.25)),
        ("center_z", double(2.5)),
        ("size", double(1024.)),
        ("lerp_time", Tag::Long(ticks)),
        ("lerp_target", double(256.)),
        ("warning_time", Tag::Int(500)),
        ("warning_blocks", Tag::Int(6)),
        ("damage_per_block", double(0.25)),
        ("safe_zone", double(6.25)),
        ("plugin:extra", Tag::String("preserve this".into())),
    ]
    .into_iter()
    .collect();
    [
        ("DataVersion", Tag::Int(DATA_VERSION)),
        ("data", Tag::Compound(data)),
    ]
    .into_iter()
    .collect()
}

#[test]
fn static_initialization_and_remaining_game_ticks_use_the_current_settings() {
    let default = WorldBorder::default().at(i64::MAX);
    assert_eq!((default.warning_blocks, default.warning_time), (5, 300));
    assert_eq!(default.size, 59_999_968.);
    assert_eq!(default.size, default.lerp_target);
    for duration in [0, -300] {
        let border = WorldBorder::from_nbt(&saved(duration), 400).unwrap();
        let state = border.at(600);
        assert_eq!(
            (state.lerp_time, state.lerp_target, state.size),
            (0, 1024., 1024.)
        );
    }
    let border = WorldBorder::from_nbt(&saved(400), 1100).unwrap();
    let start = border.at(1100);
    assert_eq!(border.at(0), start);
    assert_eq!((start.center_x, start.center_z), (-80.25, 2.5));
    assert_eq!((start.warning_time, start.warning_blocks), (500, 6));
    assert_eq!((start.damage_per_block, start.safe_zone), (0.25, 6.25));
    let half = border.at(1300);
    assert_eq!(
        (half.size, half.lerp_target, half.lerp_time),
        (640., 256., 200)
    );
    let end = border.at(1500);
    assert_eq!((end.size, end.lerp_target, end.lerp_time), (256., 256., 0));
    assert_eq!(end, border.at(i64::MAX));
    assert_eq!(border.at(1100), start);
}

#[test]
fn border_read_is_dimension_scoped_bounded_and_preserves_gzip_or_raw_bytes() {
    let root = tempfile::tempdir().unwrap();
    let dimension = dimension(root.path());
    fs::create_dir_all(&dimension.path).unwrap();
    assert_eq!(dimension.world_border(42).unwrap(), None);
    assert!(!dimension.data_dir().exists());
    let path = dimension.world_border_path();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let raw = nbt::write_file(&saved(40)).unwrap();
    for bytes in [Compression::Gzip.encode(&raw).unwrap(), raw] {
        fs::write(&path, &bytes).unwrap();
        let border = dimension.world_border(42).unwrap().unwrap();
        assert_eq!(border.initial_game_time(), 42);
        assert_eq!(border.at(52).lerp_time, 30);
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    for bytes in [
        vec![0],
        vec![0x1f, 0x8b, 0],
        Compression::Gzip
            .encode(&vec![0; 2 * 1024 * 1024 + 1])
            .unwrap(),
    ] {
        fs::write(&path, &bytes).unwrap();
        assert!(dimension.world_border(42).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

#[cfg(unix)]
#[test]
fn symlinked_saved_data_is_rejected_instead_of_falling_back() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let dimension = dimension(root.path());
    let path = dimension.world_border_path();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let donor = root.path().join("donor.dat");
    fs::write(&donor, nbt::write_file(&saved(3)).unwrap()).unwrap();
    symlink(&donor, &path).unwrap();
    assert!(dimension.world_border(9).is_err());
    let namespace = dimension.data_dir().join("minecraft");
    fs::rename(&namespace, root.path().join("mc")).unwrap();
    symlink(root.path().join("mc"), namespace).unwrap();
    assert!(dimension.world_border(9).is_err());
}

#[test]
fn old_versions_missing_fields_bad_centers_and_nonfinite_values_fail_closed() {
    for version in [DATA_VERSION - 1, DATA_VERSION + 1] {
        let mut root = saved(30);
        root.insert("DataVersion", Tag::Int(version));
        assert!(WorldBorder::from_nbt(&root, 0).is_err());
    }
    for (key, bad) in [
        ("size", Tag::Double(f64::NAN.to_bits())),
        ("center_z", Tag::Double((-29_999_985f64).to_bits())),
        ("center_x", Tag::Double(29_999_985f64.to_bits())),
        ("warning_time", Tag::String("bad".into())),
        ("lerp_time", Tag::Int(20)),
        ("lerp_target", Tag::Double(f64::NEG_INFINITY.to_bits())),
        ("damage_per_block", Tag::Double(f64::INFINITY.to_bits())),
        ("safe_zone", Tag::Double(f64::NAN.to_bits())),
        ("warning_blocks", Tag::Float(0)),
    ] {
        let mut root = saved(20);
        let Some(Tag::Compound(data)) = root.get_mut("data") else {
            unreachable!()
        };
        data.insert(key, bad);
        assert!(WorldBorder::from_nbt(&root, 0).is_err(), "{key}");
        let Some(Tag::Compound(data)) = root.get_mut("data") else {
            unreachable!()
        };
        data.remove(key);
        assert!(WorldBorder::from_nbt(&root, 0).is_err(), "{key}");
    }
}

fn read<const N: usize>(input: &mut &[u8]) -> [u8; N] {
    let mut result = [0; N];
    input.read_exact(&mut result).unwrap();
    result
}

#[test]
#[ignore = "requires compiled Canvas"]
fn canvas_border_storage_initialization_and_moving_packet_bodies_match_at_every_sample() {
    let dir = tempfile::tempdir().unwrap();
    let trace = std::process::Command::new("./gradlew")
        .args([
            "--quiet",
            "--console=plain",
            "--no-configuration-cache",
            "-I",
            "parity/level/border.gradle",
            ":canvas-server:rustoliaBorderTrace",
        ])
        .arg(format!("-PrustoliaTrace={}", dir.path().display()))
        .output()
        .unwrap();
    assert!(
        trace.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&trace.stdout),
        String::from_utf8_lossy(&trace.stderr)
    );
    let bytes = fs::read(dir.path().join("border.bin")).unwrap();
    let input = &mut bytes.as_slice();
    assert_eq!(i32::from_be_bytes(read(input)), 7);
    let mut total = 0;
    for i in 0..7 {
        let at = i64::from_be_bytes(read(input));
        let max = i32::from_be_bytes(read(input));
        let count = i32::from_be_bytes(read(input));
        let world = dir.path().join(format!("world{i}"));
        let dim = dimension(&world);
        let original = fs::read(dim.world_border_path()).unwrap();
        // Only the first save has no Paper override.
        let border = dim
            .world_border(if i == 0 { at } else { -1 })
            .unwrap()
            .unwrap();
        assert_eq!(border.initial_game_time(), at, "world {i}");
        if i == 0 {
            assert_eq!(border.at(at), WorldBorder::default().at(0))
        }
        if i == 2 {
            assert_eq!(border.at(at).lerp_time, 89)
        }
        for _ in 0..count {
            let elapsed = i32::from_be_bytes(read(input));
            let actual = border.at(at.wrapping_add(i64::from(elapsed)));
            assert_eq!(actual.damage_per_block, f64::from_be_bytes(read(input)));
            assert_eq!(actual.safe_zone, f64::from_be_bytes(read(input)));
            let n = u32::from_be_bytes(read(input)) as usize;
            assert_eq!(
                actual.initialize_body(max),
                &input[..n],
                "world {i} after {elapsed} ticks"
            );
            *input = &input[n..];
            total += 1;
        }
        assert_eq!(fs::read(dim.world_border_path()).unwrap(), original);
    }
    assert_eq!(total, 91);
    assert!(input.is_empty());
}
