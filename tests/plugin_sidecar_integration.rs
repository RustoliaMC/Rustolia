use flate2::{Compression, Crc, write::DeflateEncoder};
use rustolia::paper_plugin_lifecycle::metadata::{DependencyPhase, PluginKind};
use rustolia::plugin_host::{
    SidecarLaunchSpec, preflight_plugins, preflight_server_plugins, read_jar_descriptors,
};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

const BUKKIT: &str = "plugin.yml";
const PAPER: &str = "paper-plugin.yml";
const DESCRIPTOR_LIMIT: usize = 256 * 1024;

#[derive(Clone, Copy)]
enum Method {
    Stored = 0,
    Deflated = 8,
}

fn put16(bytes: &mut Vec<u8>, value: u16) {
    bytes.extend(value.to_le_bytes());
}

fn put32(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend(value.to_le_bytes());
}

fn jar(dir: &Path, filename: &str, entries: &[(&str, &str, Method)]) -> PathBuf {
    let mut local = Vec::new();
    let mut central = Vec::new();
    for &(name, yaml, method) in entries {
        let flags = match method {
            Method::Stored => 0,
            Method::Deflated => 8, // Exercise trailing ZIP data descriptors.
        };
        let payload = match method {
            Method::Stored => yaml.as_bytes().to_vec(),
            Method::Deflated => {
                let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
                encoder.write_all(yaml.as_bytes()).unwrap();
                encoder.finish().unwrap()
            }
        };
        let mut crc = Crc::new();
        crc.update(yaml.as_bytes());
        let sizes = [crc.sum(), payload.len() as u32, yaml.len() as u32];
        let offset = local.len() as u32;
        let name_len = name.len() as u16;

        local.extend(b"PK\x03\x04");
        for value in [20, flags, method as u16, 0, 0] {
            put16(&mut local, value);
        }
        for value in if flags == 0 { sizes } else { [0; 3] } {
            put32(&mut local, value);
        }
        put16(&mut local, name_len);
        put16(&mut local, 0);
        local.extend(name.as_bytes());
        local.extend(&payload);
        if flags != 0 {
            local.extend(b"PK\x07\x08");
            for value in sizes {
                put32(&mut local, value);
            }
        }

        central.extend(b"PK\x01\x02");
        for value in [20, 20, flags, method as u16, 0, 0] {
            put16(&mut central, value);
        }
        for value in sizes {
            put32(&mut central, value);
        }
        put16(&mut central, name_len);
        for _ in 0..4 {
            put16(&mut central, 0);
        }
        put32(&mut central, 0);
        put32(&mut central, offset);
        central.extend(name.as_bytes());
    }

    let (offset, length) = (local.len() as u32, central.len() as u32);
    local.extend(central);
    local.extend(b"PK\x05\x06");
    for value in [0, 0, entries.len() as u16, entries.len() as u16] {
        put16(&mut local, value);
    }
    put32(&mut local, length);
    put32(&mut local, offset);
    let comment = b"ZIP fixture comment";
    put16(&mut local, comment.len() as u16);
    local.extend(comment);
    let path = dir.join(filename);
    std::fs::write(&path, local).unwrap();
    path
}

fn descriptor(name: &str, fields: &str) -> String {
    format!("name: {name}\nmain: example.Plugin\nversion: 1.0\napi-version: '26.3'\n{fields}\n")
}

fn bukkit(dir: &Path, name: &str, fields: &str) -> PathBuf {
    jar(
        dir,
        &format!("{name}.jar"),
        &[(BUKKIT, &descriptor(name, fields), Method::Stored)],
    )
}

fn plan_names(plan: &rustolia::plugin_host::PluginPreflightPlan) -> Vec<&str> {
    plan.ordered
        .iter()
        .map(|plugin| plugin.name.as_str())
        .collect()
}

#[test]
fn mixed_graph_prefers_paper_and_resolves_legacy_aliases_case_insensitively() {
    let temp = tempfile::tempdir().unwrap();
    let base_paper = descriptor("base", "folia-supported: true\nprovides: [Foundation]");
    let base_bukkit = descriptor("base", "folia-supported: true");
    let base = jar(
        temp.path(),
        "z base.jar",
        &[
            ("data/plugin.yml", "ignored", Method::Stored),
            (PAPER, &base_paper, Method::Deflated),
            (BUKKIT, &base_bukkit, Method::Stored),
        ],
    );
    let consumer = jar(
        temp.path(),
        "a consumer.jar",
        &[(
            BUKKIT,
            &descriptor("consumer", "canvas-supported: true\ndepend: [fOuNdAtIoN]"),
            Method::Deflated,
        )],
    );
    let raw = read_jar_descriptors(&base).unwrap();
    assert_eq!(raw.paper.as_deref(), Some(base_paper.as_str()));
    assert_eq!(raw.bukkit.as_deref(), Some(base_bukkit.as_str()));

    let plan =
        preflight_plugins(&[consumer.clone(), base.clone()], DependencyPhase::Server).unwrap();
    assert_eq!(plan_names(&plan), ["base", "consumer"]);
    assert_eq!(plan.ordered[0].kind, PluginKind::Paper);
    assert_eq!(plan.ordered[0].version, "1.0");
    assert!(plan.ordered[0].folia_supported && !plan.ordered[0].canvas_supported);
    assert_eq!(plan.ordered[1].kind, PluginKind::Spigot);
    assert!(!plan.ordered[1].folia_supported && plan.ordered[1].canvas_supported);

    let root = temp.path().join("server config");
    let spec = SidecarLaunchSpec::build(&root, &plan).unwrap().unwrap();
    let command = spec.command();
    assert_eq!(command.get_program(), "bash");
    let args: Vec<_> = command.get_args().collect();
    assert!(Path::new(args[0]).ends_with("parity/plugins/launch.sh"));
    assert_eq!(
        &args[1..],
        [
            "--plugin".as_ref(),
            base.as_os_str(),
            "--plugin".as_ref(),
            consumer.as_os_str()
        ]
    );
    let envs: Vec<_> = command.get_envs().collect();
    assert_eq!(
        envs[0],
        ("RUSTOLIA_PLUGIN_CONFIG".as_ref(), Some(root.as_os_str()))
    );
    match &envs[1..] {
        [] => {}
        [(key, Some(value))] => {
            assert_eq!(*key, "RUSTOLIA_PLUGIN_REGISTRY");
            assert!(Path::new(value).ends_with("vanilla.bin"), "{value:?}");
        }
        other => panic!("unexpected sidecar environment variables: {other:?}"),
    }
}

#[test]
fn rejects_missing_dependencies_cycles_and_collisions() {
    let temp = tempfile::tempdir().unwrap();
    let result = |paths: &[PathBuf]| {
        preflight_plugins(paths, DependencyPhase::Server)
            .unwrap_err()
            .to_string()
    };
    let base = bukkit(
        temp.path(),
        "base",
        "folia-supported: true\nprovides: [Library]",
    );
    let alias = bukkit(temp.path(), "LIBRARY", "canvas-supported: true");
    let same_name = bukkit(temp.path(), "BASE", "canvas-supported: true");
    let alias_collision = bukkit(
        temp.path(),
        "other",
        "folia-supported: true\nprovides: [library]",
    );
    let missing = bukkit(
        temp.path(),
        "missing",
        "folia-supported: true\ndepend: [absent]",
    );
    let first = bukkit(
        temp.path(),
        "first",
        "folia-supported: true\ndepend: [SECOND]",
    );
    let second = bukkit(
        temp.path(),
        "second",
        "folia-supported: true\ndepend: [first]",
    );
    for duplicate in [alias, same_name, alias_collision] {
        assert!(result(&[base.clone(), duplicate]).contains("duplicate plugin name or alias"));
    }
    assert!(result(&[missing]).contains("missing requires absent"));
    assert!(result(&[first, second]).contains("cyclic plugin dependencies"));
}

#[test]
fn paper_dependencies_use_the_requested_phase() {
    let temp = tempfile::tempdir().unwrap();
    let paper = jar(
        temp.path(),
        "base.jar",
        &[(
            PAPER,
            &descriptor("base", "canvas-supported: true"),
            Method::Stored,
        )],
    );
    let consumer = jar(
        temp.path(),
        "consumer.jar",
        &[(
            PAPER,
            &descriptor(
                "consumer",
                "folia-supported: true\ndependencies:\n  server: {base: {load: BEFORE}}\n  bootstrap: {absent: {load: BEFORE}}",
            ),
            Method::Deflated,
        )],
    );
    let paths = [consumer, paper];
    assert_eq!(
        plan_names(&preflight_plugins(&paths, DependencyPhase::Server).unwrap()),
        ["base", "consumer"]
    );
    let error = preflight_server_plugins(&paths).unwrap_err().to_string();
    assert!(
        error.contains("consumer requires absent (Bootstrap phase)"),
        "{error}"
    );
}

#[test]
fn every_present_descriptor_is_checked() {
    let temp = tempfile::tempdir().unwrap();
    let supported = descriptor("supported", "folia-supported: true");
    let unsupported = descriptor("unsupported", "folia-supported: false");
    let malformed = "name: [unterminated";
    for (entries, expected) in [
        (
            vec![(BUKKIT, unsupported.as_str(), Method::Stored)],
            "not marked as supporting Folia",
        ),
        (
            vec![
                (PAPER, malformed, Method::Deflated),
                (BUKKIT, supported.as_str(), Method::Stored),
            ],
            "paper-plugin.yml: invalid descriptor YAML",
        ),
        (
            vec![
                (PAPER, supported.as_str(), Method::Stored),
                (BUKKIT, malformed, Method::Deflated),
            ],
            "plugin.yml: invalid descriptor YAML",
        ),
        (
            vec![
                (PAPER, supported.as_str(), Method::Stored),
                (BUKKIT, unsupported.as_str(), Method::Deflated),
            ],
            "plugin.yml: unsupported is not marked",
        ),
        (vec![], "missing paper-plugin.yml or plugin.yml"),
    ] {
        let path = jar(temp.path(), "broken.jar", &entries);
        let error = preflight_plugins(&[path], DependencyPhase::Server)
            .unwrap_err()
            .to_string();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn rejects_oversized_and_inconsistent_zip_entries() {
    let temp = tempfile::tempdir().unwrap();
    let payload = "x".repeat(DESCRIPTOR_LIMIT + 1);
    for method in [Method::Stored, Method::Deflated] {
        let path = jar(temp.path(), "big.jar", &[(BUKKIT, &payload, method)]);
        let error = preflight_plugins(&[path], DependencyPhase::Server)
            .unwrap_err()
            .to_string();
        assert!(error.contains("256 KiB size limit"), "{error}");
    }
    let path = jar(
        temp.path(),
        "false-size.jar",
        &[(BUKKIT, &payload, Method::Deflated)],
    );
    let mut bytes = std::fs::read(&path).unwrap();
    let central = bytes
        .windows(4)
        .position(|bytes| bytes == b"PK\x01\x02")
        .unwrap();
    bytes[central + 24..central + 28].copy_from_slice(&5_u32.to_le_bytes());
    std::fs::write(&path, bytes).unwrap();
    assert_eq!(
        read_jar_descriptors(&path).unwrap_err().kind(),
        std::io::ErrorKind::InvalidData
    );

    let meta = descriptor("good", "folia-supported: true");
    let duplicate = jar(
        temp.path(),
        "duplicate.jar",
        &[
            (BUKKIT, &meta, Method::Stored),
            (BUKKIT, &meta, Method::Deflated),
        ],
    );
    assert!(
        read_jar_descriptors(&duplicate)
            .unwrap_err()
            .to_string()
            .contains("duplicate ZIP entry")
    );
    std::fs::write(&path, b"not a ZIP archive").unwrap();
    assert!(read_jar_descriptors(&path).is_err());
}

#[test]
fn batch_budget_accepts_four_mib_and_counts_both_descriptors() {
    let temp = tempfile::tempdir().unwrap();
    let mut paths = Vec::new();
    for i in 0..8 {
        let name = format!("base{i}");
        let mut meta = descriptor(&name, "canvas-supported: true");
        meta.push('#');
        meta.extend(std::iter::repeat_n('x', DESCRIPTOR_LIMIT - meta.len()));
        paths.push(jar(
            temp.path(),
            &format!("{name}.jar"),
            &[
                (PAPER, &meta, Method::Deflated),
                (BUKKIT, &meta, Method::Deflated),
            ],
        ));
    }
    assert_eq!(
        preflight_plugins(&paths, DependencyPhase::Server)
            .unwrap()
            .ordered
            .len(),
        8
    );
    paths.push(bukkit(temp.path(), "overflow", "folia-supported: true"));
    let error = preflight_plugins(&paths, DependencyPhase::Server)
        .unwrap_err()
        .to_string();
    assert!(error.contains("4 MiB batch size limit"), "{error}");
}

#[test]
fn discovery_is_top_level_sorted_and_empty_plans_stay_native() {
    use rustolia::plugin_host::discover_plugin_jars;

    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("plugins");
    std::fs::create_dir(&folder).unwrap();
    let plan = preflight_plugins(std::slice::from_ref(&folder), DependencyPhase::Server).unwrap();
    assert!(plan.ordered.is_empty());
    assert!(
        SidecarLaunchSpec::build(temp.path(), &plan)
            .unwrap()
            .is_none()
    );

    let z = bukkit(&folder, "z", "folia-supported: true");
    let a = bukkit(&folder, "a", "canvas-supported: true");
    let nested = folder.join("nested");
    std::fs::create_dir(&nested).unwrap();
    bukkit(&nested, "b", "folia-supported: true");
    std::fs::write(folder.join("ignore.txt"), b"").unwrap();
    assert_eq!(
        discover_plugin_jars(std::slice::from_ref(&folder)).unwrap(),
        [a, z]
    );
    std::fs::create_dir(folder.join("bad.jar")).unwrap();
    assert!(
        discover_plugin_jars(&[folder])
            .unwrap_err()
            .to_string()
            .contains("regular plugin JAR")
    );
}

#[cfg(unix)]
#[test]
fn discovery_follows_only_jar_symlinks_to_regular_files() {
    use rustolia::plugin_host::discover_plugin_jars;
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir().unwrap();
    let source = bukkit(temp.path(), "original", "folia-supported: true");
    let link = temp.path().join("valid.jar");
    symlink(&source, &link).unwrap();
    assert_eq!(
        discover_plugin_jars(std::slice::from_ref(&link)).unwrap(),
        [link]
    );
    let invalid = temp.path().join("invalid.jar");
    symlink(temp.path().join("missing"), &invalid).unwrap();
    assert!(discover_plugin_jars(std::slice::from_ref(&invalid)).is_err());
    std::fs::remove_file(&invalid).unwrap();
    symlink(temp.path(), &invalid).unwrap();
    assert!(discover_plugin_jars(&[invalid]).is_err());
}

#[test]
fn cli_preflight_accepts_supported_jars_and_rejects_unsupported_jars() {
    let temp = tempfile::tempdir().unwrap();
    bukkit(temp.path(), "base", "canvas-supported: true");
    let cli = || {
        Command::new(env!("CARGO_BIN_EXE_rustolia"))
            .arg("preflight-plugins")
            .arg(temp.path())
            .env("PATH", "")
            .output()
            .unwrap()
    };
    let valid = cli();
    assert!(valid.status.success(), "{valid:?}");
    assert!(String::from_utf8_lossy(&valid.stdout).contains("Validated 1 plugin JARs"));
    bukkit(temp.path(), "unsupported", "folia-supported: false");
    let invalid = cli();
    assert!(!invalid.status.success(), "{invalid:?}");
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("not marked as supporting Folia"));
}

#[cfg(unix)]
#[test]
fn server_hands_off_only_a_valid_non_empty_plan() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempfile::tempdir().unwrap();
    let bin = temp.path().join("bash");
    std::fs::write(
        &bin,
        "#!/bin/sh\nprintf 'ADAPTER\\n%s\\n' \"$RUSTOLIA_PLUGIN_CONFIG\" \"$@\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700)).unwrap();
    let plugins = temp.path().join("plugin files");
    std::fs::create_dir(&plugins).unwrap();
    let root = temp.path().join("server root");
    let bad_data = temp.path().join("bad-data");
    std::fs::create_dir(&bad_data).unwrap();
    std::fs::write(bad_data.join("vanilla.bin"), b"invalid").unwrap();
    let run = |with_plugins: bool| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rustolia"));
        command
            .current_dir(temp.path())
            .env("PATH", temp.path())
            .env("RUSTOLIA_DATA_DIR", &bad_data)
            .arg("server")
            .arg(&root);
        if with_plugins {
            command.arg("--plugins").arg(&plugins);
        }
        command.output().unwrap()
    };
    for output in [run(false), run(true)] {
        assert!(String::from_utf8_lossy(&output.stderr).contains("Cannot load"));
        assert!(!String::from_utf8_lossy(&output.stdout).contains("ADAPTER"));
    }

    let consumer = bukkit(
        &plugins,
        "a_consumer",
        "canvas-supported: true\ndepend: [Z_BASE]",
    );
    let rejected = run(true);
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("a_consumer requires Z_BASE"));
    assert!(!String::from_utf8_lossy(&rejected.stdout).contains("ADAPTER"));
    assert!(!root.join("world").exists());

    let base = bukkit(&plugins, "z_base", "folia-supported: true");
    let accepted = run(true);
    assert!(accepted.status.success(), "{accepted:?}");
    let stdout = String::from_utf8(accepted.stdout).unwrap();
    let lines: Vec<_> = stdout.lines().collect();
    // printf repeats its format for every argument.
    assert_eq!(lines[1], root.to_str().unwrap());
    assert!(lines[3].ends_with("parity/plugins/launch.sh"));
    assert_eq!(
        [lines[5], lines[7], lines[9], lines[11]],
        [
            "--plugin",
            base.to_str().unwrap(),
            "--plugin",
            consumer.to_str().unwrap()
        ]
    );
}
