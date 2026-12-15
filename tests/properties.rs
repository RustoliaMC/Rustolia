use rustolia::properties::{Difficulty, GameMode, ServerProperties};
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

#[test]
fn defaults_are_typed_and_do_not_create_a_file() {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("missing-{}.properties", std::process::id()));
    let p = ServerProperties::load(&path).unwrap();
    assert!(!path.exists());
    assert_eq!(p.iter().len(), 70);
    assert_eq!(p.port().unwrap(), 25565);
    assert_eq!(p.motd, "A Minecraft Server");
    assert!(p.enable_status && p.white_list && p.online_mode);
    assert!(!p.hide_online_players);
    assert_eq!(p.max_players, 20);
    assert_eq!(p.difficulty, Difficulty::Easy);
    assert_eq!(p.game_mode, GameMode::Survival);
    assert_eq!(p.pause_when_empty_seconds, -1);
    assert_eq!(p.get("level-seed"), Some(""));
    assert_eq!(p.get("rcon.ip"), None);
    assert_eq!(p.management_server_secret.len(), 40);
    assert!(
        p.management_server_secret
            .bytes()
            .all(|c| c.is_ascii_alphanumeric())
    );
}

#[test]
fn reload_normalizes_types_and_preserves_unknown_keys() {
    let p = ServerProperties::from_bytes(b"server-ip=127.0.0.1\nserver-port=-1\nmotd=one\ncustom\\ field =\\ one\\\r\n\t#two\\uD83D\\uDE03\n").unwrap();
    assert!(p.port().is_err());
    assert_eq!(p.rcon_ip, "127.0.0.1");
    let changed = p
        .with_overrides([
            ("server-port", "+0000"),
            ("motd", " two\nonline-mode=false"),
            ("difficulty", "-1"),
            ("gamemode", "2"),
            ("hide-online-players", "TRUE"),
            ("entity-broadcast-range-percentage", "0"),
            ("max-world-size", "-10"),
            ("op-permission-level", "99"),
            ("max-players", "42 "),
        ])
        .unwrap();
    assert_eq!(changed.port().unwrap(), 0);
    assert_eq!(changed.difficulty, Difficulty::Hard);
    assert_eq!(changed.game_mode, GameMode::Adventure);
    assert_eq!(changed.op_permission_level, 4);
    assert_eq!(changed.max_players, 20);
    assert_eq!(changed.max_world_size, 1);
    assert_eq!(changed.entity_broadcast_range_percentage, 10);
    assert!(changed.hide_online_players);
    assert_eq!(changed.get("custom field"), Some(" one#two😃"));
    let again = ServerProperties::from_bytes(&changed.to_bytes()).unwrap();
    assert!(again.online_mode);
    assert_eq!(again.motd, " two\nonline-mode=false");
    assert!(again.management_server_secret == p.management_server_secret);
    assert!(again.to_bytes() == changed.to_bytes());
    assert_eq!(p.motd, "one");
}

#[test]
fn malformed_values_fail_without_disclosing_the_input() {
    for input in [
        "bad=\\u123xprivate",
        "bad=\\uD800",
        "bad=\\u000",
        "generator-settings=[]",
        "generator-settings={private}",
        "entity-broadcast-range-percentage=private",
    ] {
        let error = ServerProperties::from_bytes(input.as_bytes())
            .err()
            .unwrap();
        assert_eq!(error.kind(), ErrorKind::InvalidData);
        assert!(!error.to_string().contains("private"));
    }
}

#[test]
fn legacy_values_are_consumed_and_latin_one_restarts_decoding() {
    let p = ServerProperties::from_bytes(b"motd=\xc3\xa9 \xe9\nannounce-player-achievements=yes\nresource-pack=pack\nresource-pack-hash=legacy\n").unwrap();
    assert_eq!(p.motd, "Ã© é");
    assert_eq!(p.announce_player_achievements, Some(false));
    assert_eq!(p.get("announce-player-achievements"), None);
    assert_eq!(p.get("resource-pack-hash"), None);
    assert!(p.resource_pack_sha1.is_empty());
    assert_eq!(p.resource_pack_hash, "legacy");
}

#[test]
fn explicit_store_replaces_regular_files_and_leaves_links_alone() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("store-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let file = dir.join("server.properties");
    fs::write(&file, "management-server-secret=\nother=unchanged\n").unwrap();
    let p = ServerProperties::load(&file).unwrap();
    let updated = p.with_overrides([("motd", "new")]).unwrap();
    updated.store(&file).unwrap();
    let after = ServerProperties::load(&file).unwrap();
    assert_eq!(after.motd, "new");
    assert_eq!(after.get("other"), Some("unchanged"));
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    assert!(p.store(&dir).is_err());
    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o077, 0);
        let link = dir.join("link");
        symlink(&file, &link).unwrap();
        assert_eq!(
            p.store(&link).unwrap_err().kind(),
            ErrorKind::PermissionDenied
        );
        assert!(link.is_symlink());
        fs::remove_file(link).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o400)).unwrap();
        assert_eq!(
            p.store(&file).unwrap_err().kind(),
            ErrorKind::PermissionDenied
        );
        assert_eq!(ServerProperties::load(&file).unwrap().motd, "new");
    }
    fs::remove_file(file).unwrap();
    fs::remove_dir(dir).unwrap();
}
