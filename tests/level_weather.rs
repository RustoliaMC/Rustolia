use rustolia::chunk::DATA_VERSION;
use rustolia::level::{Dimension, WeatherData, dimension_path};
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
fn weather(raining: bool, thundering: bool) -> Compound {
    let fields: Compound = [
        ("clear_weather_time", Tag::Int(123)),
        ("rain_time", Tag::Int(-512)),
        ("thunder_time", Tag::Int(3000)),
        ("raining", Tag::Byte(raining.into())),
        ("thundering", Tag::Byte(thundering.into())),
        ("test:private", Tag::ByteArray(vec![8; 35])),
    ]
    .into_iter()
    .collect();
    [
        ("DataVersion", Tag::Int(DATA_VERSION)),
        ("data", Tag::Compound(fields)),
    ]
    .into_iter()
    .collect()
}

#[test]
fn thunder_without_rain_is_saved_but_not_initially_visible() {
    for (rain, thunder, expected) in [
        (false, false, (0., 0.)),
        (false, true, (0., 0.)),
        (true, false, (1., 0.)),
        (true, true, (1., 1.)),
    ] {
        let data = WeatherData::from_nbt(&weather(rain, thunder)).unwrap();
        assert_eq!(data.initial_levels(), expected);
        assert_eq!((data.raining, data.thundering), (rain, thunder));
        assert_eq!(
            (data.clear_weather_time, data.rain_time, data.thunder_time),
            (123, -512, 3000)
        );
    }
}

#[test]
fn weather_from_current_dimension_preserves_bytes_and_rejects_damaged_records() {
    let root = tempfile::tempdir().unwrap();
    let dimension = dimension(root.path());
    fs::create_dir_all(&dimension.path).unwrap();
    assert_eq!(dimension.weather().unwrap(), None);
    assert!(!dimension.data_dir().exists());
    let path = dimension.weather_path();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let raw = nbt::write_file(&weather(true, true)).unwrap();
    for bytes in [Compression::Gzip.encode(&raw).unwrap(), raw] {
        fs::write(&path, &bytes).unwrap();
        let data = dimension.weather().unwrap().unwrap();
        assert_eq!(data.initial_levels(), (1., 1.));
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    let mut old = weather(true, false);
    old.insert("DataVersion", Tag::Int(4903));
    let old_bytes = nbt::write_file(&old).unwrap();
    fs::write(&path, &old_bytes).unwrap();
    assert_eq!(
        dimension.weather().unwrap().unwrap().initial_levels(),
        (1., 0.)
    );
    assert_eq!(fs::read(&path).unwrap(), old_bytes);
    let mut future = weather(true, false);
    future.insert("DataVersion", Tag::Int(DATA_VERSION + 1));
    fs::write(&path, nbt::write_file(&future).unwrap()).unwrap();
    assert!(dimension.weather().is_err());
    for key in [
        "raining",
        "thundering",
        "clear_weather_time",
        "rain_time",
        "thunder_time",
    ] {
        let mut bad = weather(true, false);
        let Some(Tag::Compound(fields)) = bad.get_mut("data") else {
            unreachable!()
        };
        fields.insert(key, Tag::String("broken".into()));
        assert!(WeatherData::from_nbt(&bad).is_err(), "{key}");
        let Some(Tag::Compound(fields)) = bad.get_mut("data") else {
            unreachable!()
        };
        fields.remove(key);
        assert!(WeatherData::from_nbt(&bad).is_err(), "{key}");
    }
}

fn read<const N: usize>(bytes: &mut &[u8]) -> [u8; N] {
    let mut result = [0; N];
    bytes.read_exact(&mut result).unwrap();
    result
}

#[test]
#[ignore = "requires compiled Canvas"]
fn canvas_saved_weather_and_server_level_initialization_match_all_flag_combinations() {
    let dir = tempfile::tempdir().unwrap();
    let trace = std::process::Command::new("./gradlew")
        .args([
            "--quiet",
            "--console=plain",
            "--no-configuration-cache",
            "-I",
            "parity/level/weather.gradle",
            ":canvas-server:rustoliaWeatherTrace",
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
    let bytes = fs::read(dir.path().join("weather.bin")).unwrap();
    let input = &mut bytes.as_slice();
    assert_eq!(i32::from_be_bytes(read(input)), 5);
    for i in 0..5 {
        let dim = dimension(&dir.path().join(format!("world{i}")));
        let original = fs::read(dim.weather_path()).unwrap();
        let loaded = dim.weather().unwrap().unwrap();
        if i == 0 {
            assert_eq!(loaded, WeatherData::default())
        }
        assert_eq!(loaded.clear_weather_time, i32::from_be_bytes(read(input)));
        assert_eq!(loaded.rain_time, i32::from_be_bytes(read(input)));
        assert_eq!(loaded.thunder_time, i32::from_be_bytes(read(input)));
        assert_eq!([loaded.raining as u8, loaded.thundering as u8], read(input));
        let (rain, thunder) = loaded.initial_levels();
        assert_eq!(rain, f32::from_be_bytes(read(input)));
        assert_eq!(thunder, f32::from_be_bytes(read(input)));
        assert_eq!([(rain > 0.2) as u8, (thunder > 0.9) as u8], read(input));
        assert_eq!(fs::read(dim.weather_path()).unwrap(), original);
    }
    assert!(input.is_empty());
}
