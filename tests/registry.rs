use rustolia::registry::RegistrySnapshot;
use std::io::ErrorKind;

fn header() -> Vec<u8> {
    let mut bytes = b"RREG".to_vec();
    for n in [RegistrySnapshot::FORMAT_VERSION, 777, 5023] {
        bytes.extend(n.to_be_bytes());
    }
    bytes
}

fn checked(mut bytes: Vec<u8>) -> Vec<u8> {
    let mut crc = flate2::Crc::new();
    crc.update(&bytes);
    bytes.extend(crc.sum().to_be_bytes());
    bytes
}

fn failure(bytes: &[u8]) -> String {
    let error = RegistrySnapshot::from_bytes(bytes)
        .err()
        .expect("snapshot should fail");
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    error.to_string()
}

#[test]
fn registry_export_refreshes_only_missing_or_intact_older_formats() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vanilla.bin");
    assert!(RegistrySnapshot::needs_export(&path).unwrap());

    let mut bytes = checked(header());
    std::fs::write(&path, &bytes).unwrap();
    assert!(!RegistrySnapshot::needs_export(&path).unwrap());
    assert!(RegistrySnapshot::load(&path).is_err()); // Missing registry tables.

    bytes[4..8].copy_from_slice(&6u32.to_be_bytes());
    std::fs::write(&path, &bytes).unwrap();
    assert!(RegistrySnapshot::needs_export(&path).is_err());
    bytes.truncate(bytes.len() - 4);
    std::fs::write(&path, checked(bytes)).unwrap();
    assert!(RegistrySnapshot::needs_export(&path).unwrap());
}

#[test]
fn invalid_snapshot_headers_and_byte_limits_are_rejected() {
    let valid = checked(header());
    for end in 0..valid.len() {
        failure(&valid[..end]);
    }
    let mut bytes = valid;
    bytes[5] ^= 1;
    assert!(failure(&bytes).contains("checksum"));
    for index in [0, 7, 11, 15] {
        let mut bytes = header();
        bytes[index] ^= 1;
        let message = failure(&checked(bytes));
        assert!(message.contains("version") || message.contains("format"));
    }
    let mut bytes = header();
    bytes.extend(u32::MAX.to_be_bytes());
    assert!(failure(&checked(bytes)).contains("limit"));
}

#[test]
fn registry_keys_and_ids_are_checked_before_indexing() {
    fn table(entries: &[&str]) -> Vec<u8> {
        let mut bytes = header();
        bytes.extend(1u32.to_be_bytes());
        bytes.extend(b"\x00\x0fminecraft:block");
        bytes.extend((entries.len() as u32).to_be_bytes());
        for name in entries {
            bytes.extend((name.len() as u16).to_be_bytes());
            bytes.extend(name.as_bytes());
        }
        checked(bytes)
    }
    for name in ["", "stone", "minecraft:", ":stone", "bad:Key", "a:b:c"] {
        assert!(failure(&table(&[name])).contains("name"));
    }
    assert!(failure(&table(&["a:b", "a:b"])).contains("duplicate"));
    assert!(failure(&table(&["a:b", "a:c"])).contains("missing"));
}
