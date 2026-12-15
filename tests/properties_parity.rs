//! Compare every normalized property with Canvas's DedicatedServerProperties.

use rustolia::properties::ServerProperties;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

const CASES: &[(&str, &[u8])] = &[
    ("defaults", b""),
    ("syntax", b" \t# ignored\r ! ignored\r\nkey:one\rkey two\nhello\\ world = \\ value \\t\nx\\:\\=y:n\\n\\r\\f\\q\n!ignored\n=empty key\nno-value\n"),
    ("continue", b"motd=part1\\\r\n\t part2\\\n  #part3\nlast=slash\\\\\r\nend=tail\\"),
    ("latin", b"motd=caf\xe9\nother=\xc3\xa9\n"),
    ("unicode", "motd=§a欢迎\\uD83D\\uDE03\nlevel-seed=🌎🌲\n💫=🎁\n".as_bytes()),
    ("bounds", b"max-world-size=-1\nentity-broadcast-range-percentage=1111\nop-permission-level=-50\nfunction-permission-level=6\ndifficulty=-1\ngamemode=2\n"),
    ("booleans", b"online-mode=1\nenable-status=TRUE \nwhite-list=TrUe\nsync-chunk-writes=TRUE\nannounce-player-achievements=tRuE\ndifficulty=HARD\ngamemode=creative\n"),
    ("numbers", b"server-port=+00002\nmax-tick-time=-9223372036854775808\nmax-world-size=40000000\nentity-broadcast-range-percentage=-10\nlevel-seed=\\ 0123 \ngamemode=44\ndifficulty=4\n"),
    ("fallback", b"server-port=99999999999\nmax-players=42 \nmax-tick-time=9223372036854775808\nop-permission-level=bad\ndifficulty=hard\nrcon.ip=::1\nmanagement-server-secret=\n"),
    ("packs", b"server-ip=localhost\nresource-pack=https://example.invalid/pack.zip\nresource-pack-hash=old\ninitial-enabled-packs=a , b,c ,,\ninitial-disabled-packs= demo, b\n"),
    ("modern", b"resource-pack=https://example.invalid/pack.zip\nresource-pack-sha1=new\nresource-pack-hash=old\nannounce-player-achievements=no\n"),
    ("generator", b"generator-settings={\"z\": [true,null,1.50], \"a\": \"ok\", \"z\":42}\nlevel-type=MINECRAFT:FLAT\n"),
    ("generator_tail", b"generator-settings={ \"b\": 2, \"a\":1 } trailing\n"),
    ("blank_generator", b"generator-settings=\n"),
    ("bad_generator", b"generator-settings=[0,1]\n"),
    ("bad_json", b"generator-settings={\"k\":2,}\n"),
    ("bad_escape", b"motd=\\u12q4\n"),
    ("bad_range", b"entity-broadcast-range-percentage=unknown\n"),
];

type Fields = BTreeMap<String, String>;

fn rust_trace(bytes: &[u8]) -> Option<Fields> {
    let properties = ServerProperties::from_bytes(bytes).ok()?;
    let mut out: Fields = properties
        .iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    // The only explicitly supplied secret in these fixtures is empty.
    if !properties.management_server_secret.is_empty() {
        assert_eq!(properties.management_server_secret.len(), 40);
        assert!(
            properties
                .management_server_secret
                .bytes()
                .all(|b| b.is_ascii_alphanumeric())
        );
        out.insert("management-server-secret".into(), "<generated>".into());
    }
    out.insert("@rcon".into(), properties.rcon_ip.clone());
    out.insert(
        "@announce".into(),
        properties
            .announce_player_achievements
            .map_or("null".into(), |b| b.to_string()),
    );
    out.insert("@sync".into(), properties.sync_chunk_writes.to_string());
    out.insert(
        "@enabled".into(),
        properties.initial_enabled_packs.join("|"),
    );
    out.insert(
        "@disabled".into(),
        properties.initial_disabled_packs.join("|"),
    );
    out.insert("@sha1".into(), properties.resource_pack_hash.clone());
    if !out["level-seed"].trim().is_empty() {
        out.insert("@seed".into(), properties.world_seed.to_string());
    }
    Some(out)
}

fn decode(hex: &str) -> String {
    let bytes = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    String::from_utf8(bytes).unwrap()
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn server_properties_match_canvas() {
    let dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("properties-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let mut expected = BTreeMap::new();
    for &(name, bytes) in CASES {
        fs::write(dir.join(name), bytes).unwrap();
        expected.insert(name, rust_trace(bytes));
    }
    // Exercise the Rust writer with Java's reader. Use a deliberately blank
    // management key, never a generated credential, in the temporary file.
    let props = ServerProperties::from_bytes(b"management-server-secret=\n")
        .unwrap()
        .with_overrides([(" a:=!#\\\t", "  one\nserver-port=1\r😁")])
        .unwrap();
    let bytes = props.to_bytes();
    props.store(dir.join("stored")).unwrap();
    let stored = rust_trace(&bytes).unwrap();
    assert_eq!(stored[" a:=!#\\\t"], "  one\nserver-port=1\r😁");
    assert_eq!(stored["server-port"], "25565");
    expected.insert("stored", Some(stored));

    let result = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "-I",
        "parity/properties/trace.gradle",
        ":canvas-server:rustoliaPropertiesTrace",
    ])
    .arg(format!("-PrustoliaTrace={}", dir.display()))
    .output();
    for name in expected.keys() {
        fs::remove_file(dir.join(name)).unwrap();
    }
    fs::remove_dir(dir).unwrap();
    let output = result.expect("launch Gradle wrapper");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "Canvas properties driver failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    for trace in stdout
        .lines()
        .filter_map(|s| s.split_once("TRACE ").map(|(_, s)| s))
    {
        let (name, serialized) = trace.trim().split_once(' ').unwrap();
        let java: Option<Fields> = (serialized != "invalid").then(|| {
            serialized
                .split(',')
                .map(|entry| {
                    let (key, value) = entry.split_once('=').unwrap();
                    (decode(key), decode(value))
                })
                .collect()
        });
        assert_eq!(expected.remove(name).unwrap(), java, "fixture {name}");
    }
    assert!(
        expected.is_empty(),
        "missing Java cases: {:?}",
        expected.keys()
    );
}
