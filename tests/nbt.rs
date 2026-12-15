use rustolia::nbt::*;

fn parse(bytes: &[u8]) -> Result<Tag, Error> {
    read_network(bytes, Limits::default())
}

#[test]
fn every_tag_round_trips_without_losing_float_payloads() {
    let mut root = Compound::new();
    for tag in [
        Tag::Byte(-1),
        Tag::Short(-255),
        Tag::Int(i32::MAX),
        Tag::Long(i64::MIN),
        Tag::Float(0xff80_0123),
        Tag::Double(0x7ff8_0123_4567_89ab),
        Tag::ByteArray(vec![0, 0xff, 1]),
        Tag::String("a\0🚀".into()),
        Tag::List(vec![
            Tag::List(vec![]),
            Tag::List(vec![Tag::Double((-0.0f64).to_bits())]),
        ]),
        Tag::Compound(Compound::new()),
        Tag::IntArray(vec![-2, 0, 2]),
        Tag::LongArray(vec![i64::MIN, 0, i64::MAX]),
    ] {
        let bytes = write_network(&tag).unwrap();
        assert_eq!(bytes[0], tag.id());
        assert_eq!(parse(&bytes).unwrap(), tag);
        root.insert(tag.id().to_string(), tag);
    }
    let bytes = write_file(&root).unwrap();
    assert_eq!(read_file(&bytes, Limits::default()).unwrap(), root);
    for offset in 0..bytes.len() {
        assert!(
            read_file(&bytes[..offset], Limits::default()).is_err(),
            "{offset}"
        );
    }
    assert_eq!(parse(&[0]).unwrap(), Tag::End);
    assert_eq!(write_named(&"ignored".into(), &Tag::End).unwrap(), [0]);
}

#[test]
fn named_and_network_roots_consume_only_the_first_field_in_prefix_mode() {
    let tag = Tag::Short(0x1234);
    let name = NbtString::from("a");
    let mut packet = write_named(&name, &tag).unwrap();
    assert_eq!(packet, [2, 0, 1, b'a', 0x12, 0x34]);
    packet.extend([4, 5]);
    assert_eq!(
        read_named_prefix(&packet, Limits::default()).unwrap(),
        (name, tag.clone(), 6)
    );
    assert_eq!(
        read_named(&packet, Limits::default()),
        Err(Error::TrailingData { offset: 6 })
    );
    assert_eq!(
        read_file(&packet, Limits::default()),
        Err(Error::RootNotCompound(2))
    );
    assert_eq!(
        read_network_prefix(&[2, 0x12, 0x34, 0], Limits::default()).unwrap(),
        (tag, 3)
    );
    assert_eq!(parse(&[0, 0]), Err(Error::TrailingData { offset: 1 }));
    // NbtIo.read skips the file's root name even if its bytes are invalid.
    let bad_name = [10, 0, 1, 0xff, 0];
    assert_eq!(
        read_file(&bad_name, Limits::default()).unwrap(),
        Compound::new()
    );
    assert_eq!(
        read_named(&bad_name, Limits::default()),
        Err(Error::MalformedUtf { offset: 3 })
    );
}

#[test]
fn modified_utf_uses_java_code_units_for_values_and_keys() {
    let units = [0, 0xd800, 65, 0xdc00, 0xd83d, 0xde80];
    let value = NbtString::from_utf16(&units);
    let tag = Tag::String(value.clone());
    let expected = [
        8, 0, 15, 0xc0, 0x80, 0xed, 0xa0, 0x80, 65, 0xed, 0xb0, 0x80, 0xed, 0xa0, 0xbd, 0xed, 0xba,
        0x80,
    ];
    assert_eq!(write_network(&tag).unwrap(), expected);
    assert_eq!(parse(&expected).unwrap(), tag);
    assert_eq!(value.to_string_lossy(), "\0�A�🚀");
    let mut file = Compound::new();
    file.insert(value, tag.clone());
    let mut parsed = read_file(&write_file(&file).unwrap(), Limits::default()).unwrap();
    assert_eq!(parsed.get_utf16(&units), Some(&tag));
    assert_eq!(parsed.remove_utf16(&units), Some(tag));
    assert!(parsed.is_empty());
    // Java's readUTF accepts literal NUL and overlong forms.
    assert_eq!(
        parse(&[8, 0, 3, 0, 0xc1, 0x81]).unwrap(),
        Tag::String("\0A".into())
    );
    for invalid in [
        &[8, 0, 1, 0x80][..],
        &[8, 0, 2, 0xc0, 1],
        &[8, 0, 2, 0xed, 0x80],
        &[8, 0, 4, 0xf0, 0x9f, 0x9a, 0x80],
    ] {
        assert!(matches!(parse(invalid), Err(Error::MalformedUtf { .. })));
    }
}

#[test]
fn utf_lengths_measure_encoded_bytes_and_file_fallback_is_explicit() {
    let max = Tag::String("界".repeat(21_845).into());
    let bytes = write_network(&max).unwrap();
    assert_eq!(&bytes[..3], &[8, 255, 255]);
    assert_eq!(parse(&bytes).unwrap(), max);
    let oversized = Tag::String("\0".repeat(32_768).into());
    assert_eq!(write_network(&oversized), Err(Error::StringTooLong));
    let root = [("long", oversized)].into_iter().collect();
    assert_eq!(write_file(&root), Err(Error::StringTooLong));
    let fallback = write_file_with_fallback(&root).unwrap();
    let decoded = read_file(&fallback, Limits::default()).unwrap();
    assert_eq!(decoded.get("long"), Some(&Tag::String("".into())));
}

#[test]
fn mixed_lists_wrap_values_and_escape_actual_empty_key_compounds() {
    let wrapper = Tag::Compound([("", Tag::Byte(3))].into_iter().collect());
    let mixed = Tag::List(vec![
        Tag::Byte(1),
        Tag::Compound(Compound::new()),
        wrapper.clone(),
    ]);
    let expected = [
        9, 10, 0, 0, 0, 3, 1, 0, 0, 1, 0, 0, 10, 0, 0, 1, 0, 0, 3, 0, 0,
    ];
    assert_eq!(write_network(&mixed).unwrap(), expected);
    assert_eq!(parse(&expected).unwrap(), mixed);
    let homogeneous = Tag::List(vec![wrapper]);
    assert_eq!(
        parse(&write_network(&homogeneous).unwrap()).unwrap(),
        homogeneous
    );
    assert_eq!(
        write_network(&Tag::List(vec![])).unwrap(),
        [9, 0, 0, 0, 0, 0]
    );
    assert_eq!(parse(&[9, 255, 0, 0, 0, 0]).unwrap(), Tag::List(vec![]));
    assert_eq!(
        write_network(&Tag::List(vec![Tag::End])),
        Err(Error::UnexpectedEnd)
    );
    let root = [("end", Tag::End)].into_iter().collect();
    assert_eq!(write_file(&root), Err(Error::UnexpectedEnd));
}

#[test]
fn duplicate_keys_pay_for_both_values_and_one_map_entry() {
    let bytes = [10, 1, 0, 1, b'x', 7, 3, 0, 1, b'x', 0, 0, 0, 8, 0];
    let budget = |max_bytes| Limits {
        max_bytes,
        ..Limits::default()
    };
    let Tag::Compound(mut root) = read_network(&bytes, budget(165)).unwrap() else {
        panic!()
    };
    assert_eq!(root.get("x"), Some(&Tag::Int(8)));
    assert_eq!(
        read_network(&bytes, budget(164)),
        Err(Error::QuotaExceeded { limit: 164 })
    );
    root.insert("b", Tag::Byte(2));
    root.insert("c", Tag::Byte(3));
    assert_eq!(root.remove("x"), Some(Tag::Int(8)));
    *root.get_mut("c").unwrap() = Tag::Byte(4);
    let reverse: Compound = [("c", Tag::Byte(4)), ("b", Tag::Byte(2))]
        .into_iter()
        .collect();
    assert_eq!(root, reverse);
    assert_ne!(write_file(&root).unwrap(), write_file(&reverse).unwrap());
}

#[test]
fn malformed_lengths_and_unknown_ids_fail_before_bulk_allocation() {
    for id in [7, 11, 12] {
        assert_eq!(
            parse(&[id, 255, 255, 255, 255]),
            Err(Error::NegativeLength(-1))
        );
        assert_eq!(parse(&[id, 1, 0, 0, 0]), Err(Error::ArrayTooLong(1 << 24)));
        assert!(matches!(
            parse(&[id, 0, 255, 255, 255]),
            Err(Error::QuotaExceeded { .. })
        ));
    }
    assert_eq!(
        parse(&[9, 1, 255, 255, 255, 255]),
        Err(Error::NegativeLength(-1))
    );
    assert_eq!(parse(&[9, 0, 0, 0, 0, 1]), Err(Error::UnexpectedEnd));
    assert_eq!(
        parse(&[10, 13]),
        Err(Error::InvalidTag { id: 13, offset: 1 })
    );
    assert_eq!(
        parse(&[9, 13, 0, 0, 0, 1]),
        Err(Error::InvalidTag { id: 13, offset: 1 })
    );
    let limits = Limits {
        max_tags: 10,
        max_bytes: u64::MAX,
        ..Limits::default()
    };
    let huge = [9, 10, 0x7f, 255, 255, 255];
    assert_eq!(
        read_network(&huge, limits),
        Err(Error::TooManyTags { limit: 10 })
    );
    let relaxed = Limits {
        max_tags: usize::MAX,
        ..limits
    };
    assert_eq!(
        read_network(&huge, relaxed),
        Err(Error::UnexpectedEof { offset: 6 })
    );
}

#[test]
fn depth_limit_counts_containers_including_wire_wrappers() {
    let nested = |depth| {
        let mut bytes = vec![9];
        for _ in 1..depth {
            bytes.extend([9, 0, 0, 0, 1]);
        }
        bytes.extend([0; 5]);
        bytes
    };
    let exact = nested(MAX_DEPTH);
    let value = parse(&exact).unwrap();
    assert_eq!(write_network(&value).unwrap(), exact);
    assert_eq!(
        write_network(&Tag::List(vec![value])),
        Err(Error::DepthExceeded { limit: MAX_DEPTH })
    );
    let raised = Limits {
        max_depth: usize::MAX,
        ..Limits::default()
    };
    assert_eq!(
        read_network(&nested(MAX_DEPTH + 1), raised),
        Err(Error::DepthExceeded { limit: MAX_DEPTH })
    );
    let shallow = Limits {
        max_depth: 1,
        ..Limits::default()
    };
    let mixed = Tag::List(vec![Tag::Int(1), Tag::Short(2)]);
    assert_eq!(
        read_network(&write_network(&mixed).unwrap(), shallow),
        Err(Error::DepthExceeded { limit: 1 })
    );
}

#[test]
fn compound_index_preserves_duplicates_order_and_surrogates_across_growth() {
    let mut root = Compound::new();
    let lone = NbtString::from_utf16(&[0xd800]);
    for _ in 0..2 {
        root.insert(lone.clone(), Tag::Int(-1));
        for i in 0..64 {
            let key = format!("k{i}");
            assert_eq!(root.insert(key.as_str(), Tag::Int(i)), None);
            assert_eq!(
                root.insert(key.as_str(), Tag::Long(i as i64)),
                Some(Tag::Int(i))
            );
            assert_eq!(root.get(&key), Some(&Tag::Long(i as i64)));
            *root.get_mut(&key).unwrap() = Tag::Int(i + 10);
            assert_eq!(root.get_utf16(lone.as_utf16()), Some(&Tag::Int(-1)));
            assert_eq!(root.iter().last().unwrap().0.to_string_lossy(), key);
        }
        *root.get_mut_utf16(lone.as_utf16()).unwrap() = Tag::Byte(3);
        let bytes = write_file(&root).unwrap();
        let decoded = read_file(&bytes, Limits::default()).unwrap();
        assert_eq!(decoded, root);
        assert_eq!(write_file(&decoded).unwrap(), bytes);
        assert_eq!(root.remove_utf16(lone.as_utf16()), Some(Tag::Byte(3)));
        for i in 0..64 {
            assert_eq!(root.remove(&format!("k{i}")), Some(Tag::Int(i + 10)));
        }
        assert!(root.is_empty());
    }
}

#[test]
fn short_ascii_and_modified_utf_share_java_string_semantics() {
    for n in [0, 1, 2, 63, 64, 65, 127] {
        for end in ["", "\0", "🦀", "β"] {
            let tag = Tag::String(format!("{}{end}", "x".repeat(n)).into());
            assert_eq!(parse(&write_network(&tag).unwrap()).unwrap(), tag);
        }
    }
}
