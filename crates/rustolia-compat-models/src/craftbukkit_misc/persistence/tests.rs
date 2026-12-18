use super::*;

#[test]
fn every_primitive_and_nested_list_survives_binary_nbt() {
    fn roundtrip<T: PersistentDataType + Clone + std::fmt::Debug + PartialEq>(value: T) {
        let key = "test:value".parse().unwrap();
        let mut container = CraftPersistentDataContainer::default();
        container.set(&key, value.clone());
        let mut decoded = CraftPersistentDataContainer::default();
        decoded
            .read_from_bytes(&container.serialize_to_bytes().unwrap(), true)
            .unwrap();
        assert_eq!(decoded.get::<T>(&key), Ok(Some(value)));
        assert_eq!(decoded, container);
    }
    roundtrip(-5i8);
    roundtrip(-100i16);
    roundtrip(-1024i32);
    roundtrip(i64::MAX);
    roundtrip(-0.25f32);
    roundtrip(1.25f64);
    roundtrip(true);
    roundtrip("nul\0 and 🦀".to_owned());
    roundtrip(vec![0u8, 255]);
    roundtrip(vec![i32::MIN]);
    roundtrip(vec![i64::MAX]);
    let nested =
        CraftPersistentDataContainer::from_compound(Compound::from([("".into(), Tag::Byte(1))]));
    roundtrip(nested.clone());
    roundtrip(ContainerArray(vec![nested]));
    roundtrip(List(vec![List(vec![1i32]), List(vec![])]));
    roundtrip(List(vec![true, false]));
}

#[test]
fn vanilla_binary_fixture_and_type_mismatches() {
    let key = "x:a".parse().unwrap();
    let mut data = CraftPersistentDataContainer::default();
    data.set(&key, true);
    assert_eq!(
        data.serialize_to_bytes().unwrap(),
        [10, 0, 0, 1, 0, 3, b'x', b':', b'a', 1, 0]
    );
    assert_eq!(data.get::<i8>(&key), Ok(Some(1)));
    assert!(!data.has::<i32>(&key));
    assert!(data.get::<i32>(&key).is_err());
    data.set(&key, List::<i32>(vec![]));
    assert_eq!(data.get::<List<String>>(&key), Ok(Some(List(vec![]))));
    data.set(&key, List(vec![List(vec![1i32])]));
    assert!(data.get::<List<List<String>>>(&key).is_err());
    assert!(data.read_from_bytes(&[10, 0], false).is_err());
    assert_eq!(data.len(), 1);
    assert!(data.read_from_bytes(&[10, 0], true).is_err());
    assert!(data.is_empty());
}

#[test]
fn mixed_list_wrappers_and_dirty_updates() {
    let bytes = [
        10, 0, 0, 9, 0, 1, b'a', 10, 0, 0, 0, 2, 1, 0, 0, 7, 0, 10, 0, 0, 1, 0, 0, 9, 0, 0, 0,
    ];
    let tags = decode(&bytes).unwrap();
    assert_eq!(
        tags.get("a").unwrap(),
        &Tag::List(vec![
            Tag::Byte(7),
            Tag::Compound(Compound::from([("".into(), Tag::Byte(9))]))
        ])
    );
    assert_eq!(encode(&tags).unwrap(), bytes);
    let mut dirty = DirtyCraftPersistentDataContainer::default();
    assert!(!dirty.dirty);
    dirty.put_all(tags);
    assert!(dirty.dirty);
}

#[test]
fn pretty_snbt_uses_paper_numeric_suffixes_and_escaping() {
    let mut data = CraftPersistentDataContainer::default();
    data.put("test:bytes".into(), Tag::ByteArray(vec![255, 1]));
    data.put("test:double".into(), Tag::Double(1.0f64.to_bits()));
    data.put("test:text".into(), Tag::String("a\"b\n".into()));
    assert_eq!(
        data.serialize_snbt(),
        "{\n    \"test:bytes\": [B; -1B, 1B],\n    \"test:double\": 1.0d,\n    \"test:text\": 'a\"b\\n'\n}"
    );
}

#[test]
fn isolated_surrogates_survive_java_modified_utf_in_values_and_keys() {
    let mut compound = Compound::new();
    let key = NbtString::from_utf16(vec![0xd800]);
    let value = Tag::String(NbtString::from_utf16(vec![0xdfff]));
    compound.insert_nbt(key.clone(), value.clone());
    let bytes = [
        10, 0, 0, 8, 0, 3, 0xed, 0xa0, 0x80, 0, 3, 0xed, 0xbf, 0xbf, 0,
    ];
    assert_eq!(encode(&compound).unwrap(), bytes);
    let decoded = decode(&bytes).unwrap();
    assert_eq!(decoded.get_nbt(&key), Some(&value));
    assert_eq!(decoded, compound);
}

#[test]
fn canvas_nbt_retains_float_nan_payload_bits() {
    let fixture = [
        10, 0, 0, 5, 0, 3, b'n', b'a', b'n', 0x7f, 0xc0, 0x00, 0x55, 0,
    ];
    let compound = decode(&fixture).unwrap();
    assert_eq!(compound.get("nan"), Some(&Tag::Float(0x7fc0_0055)));
    assert_eq!(encode(&compound).unwrap(), fixture);
}
