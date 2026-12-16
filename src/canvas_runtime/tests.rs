use super::{
    ChangeType, FieldOrderPropertyUtils, NodeDiff, Part, Property, Resolver, Style, Token,
    YamlEntry, YamlMapping, YamlValue,
};
use std::cell::RefCell;
use std::collections::HashMap;

fn map(entries: impl IntoIterator<Item = (&'static str, YamlValue)>) -> YamlMapping {
    YamlMapping(
        entries
            .into_iter()
            .map(|(key, value)| YamlEntry::new(key, value))
            .collect(),
    )
}

#[test]
fn style_compiles_all_instructions_and_uses_java_regex_and_utf16_width() {
    let mut style = Style::create();
    style
        .end_line()
        .literal("😀")
        .word_wrap(&["\u{b}a\u{c}b", "c\u{a0}d"])
        .blank()
        .blank()
        .literal("before enum")
        .define_enum([
            ("FIRST".into(), "first description".into()),
            ("SECOND".into(), "second description".into()),
        ])
        .append(Style::wrap(&["long-word", "end"]))
        .literal("unflushed");
    assert_eq!(
        style.compile(4),
        [
            "😀 a",
            "b",
            "c\u{a0}d",
            "",
            "",
            "before enum",
            "Possible values(can be lowercase):",
            " - FIRST - first description",
            " - SECOND - second description",
            "long-word",
            "end",
            "unflushed",
        ]
    );
    assert_eq!(Style::wrap(&["abc", "d"]).compile(-1), ["abc", "d"]);
    assert_eq!(
        Style::wrap(&["", "\u{b}\t\r"]).compile(0),
        Vec::<String>::new()
    );
}

#[test]
fn tokens_keep_declared_order_and_inject_only_documented_mapping_keys() {
    assert_eq!(
        FieldOrderPropertyUtils::to_kebab_case("localİd"),
        "local-id"
    );
    assert_eq!(FieldOrderPropertyUtils::to_kebab_case("a𐐀Bc"), "a𐐀-bc");
    let child_fields = [Property::field("childName")];
    let mut child = Part::new(&child_fields);
    child
        .option("childName")
        .unwrap()
        .docs(Style::wrap(&["two words"]));
    let mut nested = HashMap::from([(
        "innerPart".into(),
        Token::build_tree(child, &mut HashMap::new()),
    )]);

    let mut constant = Property::field("constant");
    constant.is_final = true;
    let fields = [
        Property::field("innerPart"),
        constant,
        Property::field("raw"),
    ];
    let mut part = Part::new(&fields);
    let mut header = Style::create();
    header.literal("section").blank();
    part.option("innerPart").unwrap().docs(header.clone());
    let tokens = Token::build_tree(part, &mut nested);
    assert_eq!(
        tokens
            .iter()
            .map(|token| token.name.as_str())
            .collect::<Vec<_>>(),
        ["innerPart", "raw"]
    );
    assert!(nested.is_empty());
    assert!(tokens[0].parent_in(&tokens).is_none());
    assert!(std::ptr::eq(
        tokens[0].children[0].parent_in(&tokens).unwrap(),
        &tokens[0]
    ));

    assert_eq!(Token::compile_style(&header, 20), [" section", ""]);
    assert_eq!(
        Token::build_comment_lines(" \u{b}two words\nlast ", 5),
        [" two", " words", " last"]
    );
    assert_eq!(Token::to_comment_line("  indented"), "   indented");

    let mut edited = map([
        ("raw", YamlValue::Null),
        (
            "inner-part",
            YamlValue::Mapping(map([("child-name", YamlValue::Bool(true))])),
        ),
        ("innerPart", YamlValue::Null),
        ("inner-part", YamlValue::Null),
    ]);
    for entry in &mut edited.0 {
        entry.comments = vec!["existing".into()];
    }
    let mut node = YamlValue::Mapping(edited);
    Token::inject_node_comments(&tokens, &mut node, 5).unwrap();
    let YamlValue::Mapping(edited) = node else {
        unreachable!()
    };
    assert_eq!(edited.0[0].comments, ["existing"]);
    assert_eq!(edited.0[1].comments, ["section", ""]);
    assert_eq!(edited.0[2].comments, ["existing"]);
    assert_eq!(edited.0[3].comments, ["section", ""]);
    let YamlValue::Mapping(child) = &edited.0[1].value else {
        unreachable!()
    };
    assert_eq!(child.0[0].comments, ["two", "words"]);
    assert_eq!(
        Token::inject_node_comments(&tokens, &mut YamlValue::Null, 10),
        Err("Nodes that are not instanceof MappingNode are not supported")
    );
}

#[test]
fn node_diff_orders_changes_uses_last_duplicate_and_preserves_existing_values() {
    let mut file = map([
        ("section", YamlValue::Null),
        (
            "section",
            YamlValue::Mapping(map([
                ("keep", YamlValue::Integer(9)),
                ("obsolete", YamlValue::Null),
                ("obsolete", YamlValue::Null),
            ])),
        ),
        ("replace", YamlValue::Null),
        ("stale", YamlValue::Null),
    ]);
    file.0[1].comments = vec!["file comment".into()];
    let schema = map([
        (
            "section",
            YamlValue::Mapping(map([
                ("keep", YamlValue::Integer(1)),
                ("new", YamlValue::Integer(2)),
                ("new", YamlValue::Integer(3)),
            ])),
        ),
        (
            "replace",
            YamlValue::Mapping(map([("child-value", YamlValue::Bool(true))])),
        ),
    ]);
    let tokens = [Token {
        name: "replace".into(),
        style: Some(Style::wrap(&["section docs"])),
        children: vec![Token {
            name: "childValue".into(),
            style: Some(Style::wrap(&["child docs"])),
            children: vec![],
        }],
    }];

    let mut diff = NodeDiff::between(&mut file, &schema, &tokens, 7);
    assert_eq!(diff.size(), 5);
    assert!(diff.has_next());
    assert_eq!(
        diff.all()
            .iter()
            .map(|change| (change.kind, change.fully_qualified_name.as_str()))
            .collect::<Vec<_>>(),
        [
            (ChangeType::Add, "section.new"),
            (ChangeType::Remove, "section.obsolete"),
            (ChangeType::Remove, "replace"),
            (ChangeType::Add, "replace"),
            (ChangeType::Remove, "stale"),
        ]
    );
    assert_eq!(
        diff.all()[0].object_tuple.unwrap().value,
        YamlValue::Integer(3)
    );
    let events = RefCell::new(Vec::new());
    let add = |name: &str| events.borrow_mut().push(format!("+{name}"));
    let remove = |name: &str| events.borrow_mut().push(format!("-{name}"));
    diff.apply_next(add, remove).unwrap();
    assert!(diff.has_next());
    diff.apply_all(add, remove).unwrap();
    assert!(!diff.has_next());
    assert_eq!(diff.size(), 5);
    assert_eq!(
        diff.apply_next(add, remove),
        Err("No more changes to apply")
    );
    assert_eq!(
        events.into_inner(),
        [
            "+section.new",
            "-section.obsolete",
            "-replace",
            "+replace",
            "-stale"
        ]
    );
    assert_eq!(file.0[0].value, YamlValue::Null);
    assert_eq!(file.0[1].comments, ["file comment"]);
    assert_eq!(
        file.0[1].value,
        YamlValue::Mapping(map([
            ("keep", YamlValue::Integer(9)),
            ("new", YamlValue::Integer(3))
        ]))
    );
    assert!(
        file.to_yaml().ends_with(
            "# section\n# docs\nreplace:\n   # child\n   # docs\n   child-value: true\n"
        )
    );
}

#[test]
fn node_diff_keeps_original_parents_when_earlier_changes_shift_tuple_positions() {
    let mut file = map([
        ("legacy", YamlValue::Mapping(map([]))),
        ("kept", YamlValue::Mapping(map([]))),
        ("dotted.legacy", YamlValue::Null),
    ]);
    let schema = map([
        ("dotted.legacy", YamlValue::Mapping(map([]))),
        (
            "legacy",
            YamlValue::Mapping(map([("detached", YamlValue::Null)])),
        ),
        (
            "kept",
            YamlValue::Mapping(map([("added", YamlValue::Null)])),
        ),
    ]);
    let events = RefCell::new(Vec::new());
    NodeDiff::between(&mut file, &schema, &[], 80)
        .apply_all(
            |name| events.borrow_mut().push(format!("+{name}")),
            |name| events.borrow_mut().push(format!("-{name}")),
        )
        .unwrap();
    assert_eq!(
        events.into_inner(),
        [
            "-dotted.legacy",
            "+dotted.legacy",
            "+legacy.detached",
            "+kept.added"
        ]
    );
    assert_eq!(
        file.0
            .iter()
            .map(|entry| entry.key.as_str())
            .collect::<Vec<_>>(),
        ["kept", "dotted.legacy", "dotted.legacy"]
    );
    assert_eq!(
        file.0[0].value,
        YamlValue::Mapping(map([("added", YamlValue::Null)]))
    );
}

#[test]
fn node_diff_validates_root_nodes_in_canvas_order() {
    let mut scalar = YamlValue::Null;
    let mut mapping = YamlValue::Mapping(YamlMapping::default());
    let sequence = YamlValue::Sequence(vec![]);
    assert_eq!(
        NodeDiff::compute(&mut scalar, &sequence, &[], 10)
            .err()
            .as_deref(),
        Some("File node must be a MappingNode, found ScalarNode")
    );
    assert_eq!(
        NodeDiff::compute(&mut mapping, &sequence, &[], 10)
            .err()
            .as_deref(),
        Some("Object node must be a MappingNode, found SequenceNode")
    );
}

#[test]
fn patches_keep_comments_and_use_last_tuple_for_nested_updates() {
    let mut base = map([
        ("section", YamlValue::Null),
        (
            "section",
            YamlValue::Mapping(map([("old", YamlValue::Integer(1))])),
        ),
        ("scalar", YamlValue::Integer(1)),
        ("scalar", YamlValue::Integer(2)),
    ]);
    base.0[3].comments = vec!["base comment".into()];
    let mut patch = map([
        (
            "section",
            YamlValue::Mapping(map([("old", YamlValue::Integer(2))])),
        ),
        (
            "section",
            YamlValue::Mapping(map([
                ("old", YamlValue::Integer(3)),
                ("unknown", YamlValue::Null),
            ])),
        ),
        ("scalar", YamlValue::String("overridden".into())),
        ("unknown", YamlValue::Null),
    ]);
    patch.0[2].comments = vec!["patch comment".into()];
    base.merge(&patch);
    assert_eq!(base.0.len(), 4);
    assert_eq!(base.0[0].value, YamlValue::Null);
    assert_eq!(
        base.0[1].value,
        YamlValue::Mapping(map([("old", YamlValue::Integer(3))]))
    );
    assert_eq!(base.0[2].value, patch.0[2].value);
    assert_eq!(base.0[3].value, patch.0[2].value);
    assert_eq!(base.0[3].comments, ["base comment"]);
}

#[test]
fn yaml_quotes_special_characters_and_round_trips_nested_strings() {
    let value = "a\0\u{7}\u{8}\t\n\u{b}\u{c}\r\u{1b}\u{85}\u{a0}\u{2028}\u{2029}\u{feff}\"\\😀";
    let yaml = map([
        (
            "section",
            YamlValue::Mapping(map([
                ("yes", YamlValue::String(value.into())),
                ("line\nkey", YamlValue::String("value".into())),
            ])),
        ),
        (
            "list",
            YamlValue::Sequence(vec![YamlValue::Mapping(map([(
                "item",
                YamlValue::String(value.into()),
            )]))]),
        ),
    ])
    .to_yaml();
    assert!(yaml.contains(r#"\0\a\b\t\n\v\f\r\e\N\_\L\P\uFEFF\"\\😀"#));
    let parsed: serde_json::Value = serde_saphyr::from_str(&yaml).unwrap();
    assert_eq!(parsed["section"]["yes"], value);
    assert_eq!(parsed["section"]["line\nkey"], "value");
    assert_eq!(parsed["list"][0]["item"], value);
}

#[test]
fn failed_config_decode_runs_diff_callbacks_without_finish_callback() {
    struct Events(Vec<&'static str>);
    impl Resolver<()> for Events {
        fn on_diff_add(&mut self, _: &str) {
            self.0.push("add");
        }
        fn on_diff_remove(&mut self, _: &str) {
            self.0.push("remove");
        }
        fn on_finish_load(&mut self, _: &()) {
            self.0.push("finish");
        }
    }
    let mut events = Events(Vec::new());
    let result = YamlMapping::reload_with(
        Some(map([("old", YamlValue::Null)])),
        map([("new", YamlValue::Null)]),
        &[],
        80,
        &mut events,
        |_| Err::<(), _>("bad config"),
    );
    assert_eq!(result, Err("bad config"));
    assert_eq!(events.0, ["add", "remove"]);
}

#[test]
fn style_enum_descriptions_are_computed_in_order_at_compile_time() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let calls = Arc::new(AtomicUsize::new(0));
    let descriptor_calls = Arc::clone(&calls);
    let mut style = Style::create();
    style.literal("heading").define_enum_with(
        [("FIRST".into(), 10), ("SECOND".into(), 20)],
        move |value| {
            format!(
                "{value}:{}",
                descriptor_calls.fetch_add(1, Ordering::Relaxed)
            )
        },
    );
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    let cloned = style.clone();
    assert_eq!(style, cloned);
    assert_eq!(
        style.compile(1),
        [
            "heading",
            "Possible values(can be lowercase):",
            " - FIRST - 10:0",
            " - SECOND - 20:1"
        ]
    );
    assert_eq!(
        cloned.compile(1),
        [
            "heading",
            "Possible values(can be lowercase):",
            " - FIRST - 10:2",
            " - SECOND - 20:3"
        ]
    );
}

#[test]
fn configuration_preserves_complex_keys_without_treating_them_as_scalar_keys() {
    use std::collections::BTreeMap;

    let mut complex = YamlEntry::with_complex_key(
        YamlValue::Sequence(vec![YamlValue::String("group".into())]),
        YamlValue::String("kept".into()),
    )
    .unwrap();
    complex.comments.push("retained".into());
    let other = YamlEntry::with_complex_key(
        YamlValue::Mapping(map([("group", YamlValue::Null)])),
        YamlValue::String("ignored".into()),
    )
    .unwrap();
    let mut file = YamlMapping(vec![
        complex.clone(),
        YamlEntry::new("", YamlValue::Integer(1)),
    ]);
    let schema = YamlMapping(vec![
        other.clone(),
        YamlEntry::new("", YamlValue::Integer(2)),
    ]);
    let tokens = [Token {
        name: String::new(),
        children: vec![],
        style: Some(Style::wrap(&["only scalar"])),
    }];
    Token::inject_comments(&tokens, &mut file, 80);
    assert_eq!(file.0[0].comments, ["retained"]);
    assert_eq!(file.0[1].comments, ["only scalar"]);
    assert_eq!(NodeDiff::between(&mut file, &schema, &tokens, 80).size(), 0);
    file.merge(&schema);
    assert_eq!(file.0[0], complex);
    assert_eq!(file.0[1].value, YamlValue::Integer(2));

    let only_scalar = map([("new", YamlValue::Integer(3))]);
    let diff_events = RefCell::new(Vec::new());
    NodeDiff::between(&mut file, &only_scalar, &[], 80)
        .apply_all(
            |name| diff_events.borrow_mut().push(format!("+{name}")),
            |name| diff_events.borrow_mut().push(format!("-{name}")),
        )
        .unwrap();
    assert_eq!(diff_events.into_inner(), ["+new", "-"]);
    assert_eq!(file.0[0], complex);
    let yaml = YamlMapping(vec![complex]).to_yaml();
    assert_eq!(yaml, "# retained\n?\n- \"group\"\n: \"kept\"\n");
    let decoded: BTreeMap<Vec<String>, String> = serde_saphyr::from_str(&yaml).unwrap();
    assert_eq!(
        decoded,
        BTreeMap::from([(vec!["group".into()], "kept".into())])
    );
    assert_eq!(other.scalar_key(), None);
    assert!(YamlEntry::with_complex_key(YamlValue::Null, YamlValue::Null).is_err());
}

mod utility_parity {
    use crate::canvas_runtime::util::map::{
        ACTIVITY_SIZE, ActivityArrayMap, ActivityBitSet, BehaviorControlArraySet, CursorError,
    };
    use crate::canvas_runtime::util::{LockedReference, WeakConcurrentCollection};
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::{Arc, mpsc};
    use std::thread;
    use std::time::Duration;

    #[test]
    fn activity_bits_track_exact_transitions_and_iterate_by_registry_id() {
        let mut set = ActivityBitSet::default();
        assert!(set.unset_dirty());
        for id in (0..ACTIVITY_SIZE).rev() {
            assert!(set.add(id));
            assert!(!set.add(id));
        }
        assert!(set.unset_dirty());
        assert_eq!(set.bits(), (1_u32 << ACTIVITY_SIZE) - 1);
        assert_eq!(set.len(), ACTIVITY_SIZE as usize);
        assert!(!set.remove(ACTIVITY_SIZE));
        assert!(!set.remove(-1));
        assert!(!set.unset_dirty());
        assert!(set.remove(0));
        assert!(set.remove(ACTIVITY_SIZE - 1));
        assert!(set.unset_dirty());

        let mut iter = set.iter();
        for id in 1..ACTIVITY_SIZE - 1 {
            assert!(iter.has_next());
            assert_eq!(iter.next_activity(), Ok(id));
        }
        assert!(!iter.has_next());
        assert_eq!(iter.len(), 0);
        assert_eq!(iter.next_activity(), Err(CursorError::Exhausted));
        assert_eq!(iter.next(), None);

        let mut same_bits = set.clone();
        same_bits.clear();
        for id in 1..ACTIVITY_SIZE - 1 {
            same_bits.add(id);
        }
        assert_eq!(same_bits, set);
        assert_eq!(same_bits.java_hash(), set.java_hash());
        assert!(same_bits.unset_dirty());
        assert!(!set.unset_dirty());
    }

    #[test]
    fn activity_map_grows_in_canvas_steps_and_compacts_backed_views() {
        let mut map = ActivityArrayMap::with_capacity(1);
        assert_eq!(map.capacity(), 1);
        for (id, capacity) in [(5, 1), (4, 2), (3, 3), (2, 4), (1, 6)] {
            assert_eq!(map.put(id, Some(id)), None);
            assert_eq!(map.capacity(), capacity);
        }
        assert_eq!(map.raw(), [(5, 5), (4, 4), (3, 3), (2, 2), (1, 1)]);
        assert_eq!(map.put(4, Some(40)), Some(4));
        assert!(map.contains_entry(4, &40));
        assert!(!map.remove_entry(4, &4));
        assert_eq!(map.get_value(4), Some(&40));
        assert_eq!(map.get_value(36), None);

        let mut cursor = map.cursor();
        assert_eq!(cursor.remove_last(), Err(CursorError::NoCurrent));
        assert_eq!(cursor.next_key(), Ok(5));
        assert_eq!(cursor.remove_last(), Ok(5));
        assert_eq!(cursor.next_value(), Ok(&40));
        assert_eq!(cursor.next_entry(), Ok((3, &3)));
        assert_eq!(cursor.remove_last(), Ok(3));
        assert_eq!(cursor.next_key(), Ok(2));
        assert_eq!(cursor.next_key(), Ok(1));
        assert_eq!(cursor.next_key(), Err(CursorError::Exhausted));
        assert_eq!(cursor.remove_last(), Ok(1));
        assert!(!cursor.has_next());

        assert_eq!(map.keys().collect::<Vec<_>>(), [4, 2]);
        map.put_all([(2, None), (0, Some(40)), (3, Some(30))]);
        assert!(map.remove_value(&40));
        assert_eq!(map.keys().collect::<Vec<_>>(), [0, 3]);
        assert!(map.remove_entry(3, &30));
        assert_eq!(map.values().copied().collect::<Vec<_>>(), [40]);
        let capacity = map.capacity();
        map.clear();
        assert_eq!(map.capacity(), capacity);
        assert!(!map.contains_key(0));
        assert!(map.is_empty());
    }

    #[test]
    fn activity_map_entry_snapshots_write_through_by_key() {
        let mut map = ActivityArrayMap::default();
        map.put_all([(0, Some(10)), (25, Some(20))]);
        let mut reordered = ActivityArrayMap::default();
        reordered.put_all([(25, Some(20)), (0, Some(10))]);
        assert_eq!(map, reordered);
        assert_eq!(
            map.java_hash(|value| *value),
            reordered.java_hash(|value| *value)
        );

        let mut entry = map.cursor().next_snapshot().unwrap();
        assert_eq!(entry.key(), 0);
        assert_eq!(entry.to_string(), "0=10");
        assert_eq!(entry.java_hash(|value| *value), 3_059_615 ^ 10);
        assert_eq!(map.put(0, None), Some(10));
        assert_eq!(entry.value(), Some(&10));
        assert_eq!(entry.set_value(&mut map, Some(11)), Some(10));
        assert_eq!(map.keys().collect::<Vec<_>>(), [25, 0]);
        assert_eq!(entry.set_value(&mut map, None), Some(11));
        assert_eq!(entry.to_string(), "0=null");
        assert!(!map.contains_key(0));
    }

    #[test]
    fn behavior_set_preserves_capacity_slots_arrays_and_cursor_contract() {
        let mut set = BehaviorControlArraySet::default();
        set.dec();
        assert!(set.running());
        assert_eq!(set.capacity(), 0);
        for (value, capacity) in [("a", 2), ("b", 2), ("c", 4), ("d", 4), ("e", 8)] {
            assert!(set.add(value));
            assert_eq!(set.capacity(), capacity);
        }
        assert!(!set.add("c"));
        assert_eq!(set.raw(), ["a", "b", "c", "d", "e"]);

        let mut cursor = set.cursor();
        assert_eq!(cursor.remove_last(), Err(CursorError::NoCurrent));
        assert_eq!(
            cursor.skip(-2),
            Err("Argument must be nonnegative: -2".into())
        );
        assert_eq!(cursor.skip(2), Ok(2));
        assert_eq!(cursor.remove_last(), Ok("b"));
        assert_eq!(cursor.next_control(), Ok(&"c"));
        let mut visited = Vec::new();
        cursor.for_each_remaining(|value| visited.push(*value));
        assert_eq!(visited, ["d", "e"]);
        assert_eq!(cursor.next_control(), Err(CursorError::Exhausted));
        assert_eq!(cursor.remove_last(), Ok("e"));
        assert_eq!(cursor.skip(10), Ok(0));
        assert_eq!(cursor.remove_last(), Err(CursorError::NoCurrent));

        let mut only_traversed = set.cursor();
        only_traversed.for_each_remaining(|_| {});
        assert_eq!(only_traversed.remove_last(), Err(CursorError::NoCurrent));
        assert_eq!(
            set.raw_slots()
                .map(|value| value.copied())
                .collect::<Vec<_>>(),
            [
                Some("a"),
                Some("c"),
                Some("d"),
                None,
                None,
                None,
                None,
                None
            ]
        );
        assert_eq!(set.to_array(), ["a", "c", "d"]);
        let mut small = vec![None];
        set.to_array_into(&mut small);
        assert_eq!(small, [Some("a"), Some("c"), Some("d")]);
        let mut larger = vec![Some("tail"); 5];
        set.to_array_into(&mut larger);
        assert_eq!(
            larger,
            [Some("a"), Some("c"), Some("d"), None, Some("tail")]
        );
        assert_eq!(set.java_hash(|value| i32::from(value.as_bytes()[0])), 296);
        set.clear();
        assert_eq!(set.capacity(), 8);
        assert!(set.raw_slots().all(|slot| slot.is_none()));
        assert!(set.running());
        set.inc();
        assert!(!set.running());
    }

    #[test]
    fn locked_reference_readers_see_published_values_during_a_queued_update() {
        let reference = LockedReference::new(Some(Arc::new(1)));
        let original = reference.as_optional().unwrap();
        let (entered, wait_for_entry) = mpsc::channel();
        let (release, wait_for_release) = mpsc::channel();
        thread::scope(|scope| {
            let reference = &reference;
            scope.spawn(move || {
                reference.swap_with(|previous| {
                    assert_eq!(previous.as_deref(), Some(&1));
                    entered.send(()).unwrap();
                    wait_for_release.recv().unwrap();
                    Some(Arc::new(2))
                });
            });
            wait_for_entry.recv().unwrap();

            let (observed, wait_for_reader) = mpsc::channel();
            scope.spawn(move || {
                observed.send(reference.get_value()).unwrap();
            });
            let snapshot = wait_for_reader.recv_timeout(Duration::from_secs(5));
            release.send(()).unwrap();
            assert_eq!(snapshot.unwrap().as_deref(), Some(&1));
        });
        assert_eq!(*original, 1);
        assert_eq!(reference.as_optional().as_deref(), Some(&2));
    }

    #[test]
    fn locked_reference_reentrant_updates_publish_even_if_outer_operator_panics() {
        let reference = LockedReference::default();
        assert!(reference.as_optional().is_none());
        let failure = catch_unwind(AssertUnwindSafe(|| {
            reference.swap_with(|_| {
                reference.swap_value(Some(Arc::new(4)));
                assert_eq!(reference.get_value().as_deref(), Some(&4));
                panic!("outer update failed");
            });
        }));
        assert!(failure.is_err());
        assert_eq!(
            reference
                .swap_and_get(|current| current.map(|v| Arc::new(*v + 1)))
                .as_deref(),
            Some(&5)
        );
        assert!(reference.is_set());
        reference.unset();
        assert!(!reference.is_set());
    }

    #[test]
    fn weak_collection_bulk_operations_keep_duplicates_and_typed_array_terminator() {
        let collection = WeakConcurrentCollection::default();
        let one = Arc::new(1);
        let two = Arc::new(2);
        let another_two = Arc::new(2);
        assert!(!collection.add_all([]));
        assert!(collection.add_all([&two, &one, &another_two]));
        assert!(collection.contains_all([&1, &2]));
        assert!(!collection.contains_all([&1, &3]));
        assert_eq!(
            collection.to_array(),
            [Arc::clone(&two), Arc::clone(&one), Arc::clone(&another_two)]
        );

        let tail = Arc::new(9);
        let mut target = vec![Some(Arc::clone(&tail)); 5];
        collection.to_array_into(&mut target);
        assert!(target[3].is_none());
        assert!(Arc::ptr_eq(target[4].as_ref().unwrap(), &tail));
        drop(target);
        assert!(collection.retain_all(&[2]));
        assert_eq!(collection.len(), 2);
        assert!(collection.remove_all(&[2]));
        assert!(!collection.remove_all(&[2]));
        assert!(collection.is_empty());
    }

    #[test]
    fn weak_iterator_prefetch_survives_clear_and_removes_first_equal_entry() {
        let collection = WeakConcurrentCollection::default();
        let earlier = Arc::new(7);
        let later = Arc::new(7);
        collection.add_all([&earlier, &later]);
        let mut snapshot = collection.iter();
        assert_eq!(
            snapshot.try_remove_last(),
            Err("No element to remove, call next() first")
        );
        assert!(Arc::ptr_eq(&snapshot.next_value().unwrap(), &earlier));
        assert!(snapshot.has_next());
        assert!(snapshot.has_next());
        collection.clear();
        collection.add(&earlier);
        assert!(Arc::ptr_eq(&snapshot.next_value().unwrap(), &later));
        snapshot.try_remove_last().unwrap();
        assert!(collection.is_empty());
        assert_eq!(snapshot.next_value(), Err(CursorError::Exhausted));
        assert_eq!(snapshot.remove_last(), None);
    }

    #[test]
    fn weak_collection_does_not_pin_unvisited_referents_or_include_later_additions() {
        let collection = WeakConcurrentCollection::default();
        let dead = Arc::new(1);
        let live = Arc::new(2);
        collection.add(&dead);
        collection.add(&live);
        let mut snapshot = collection.iter();
        drop(dead);
        let later = Arc::new(3);
        thread::scope(|scope| {
            scope.spawn(|| {
                collection.add(&later);
                collection.compact();
            });
        });
        assert!(Arc::ptr_eq(&snapshot.next_value().unwrap(), &live));
        assert!(!snapshot.has_next());
        assert_eq!(collection.to_array(), [live, later]);
    }
}

mod utility_contracts {
    use crate::canvas_runtime::util::{
        CanonicalReference, CanonicalReferenceError, CollectingList, CollectingListError,
        GuardSeverity, ServerLocation, SilentLogLevel, SilentLogger, TickCheckContext,
        TickDiagnostic, TickGuard, TickLogCause, TickLogLevel, TickThread,
    };
    use std::cell::{Cell, RefCell};
    use std::hash::{DefaultHasher, Hash, Hasher};
    use std::panic::catch_unwind;

    #[test]
    fn canonical_reference_preserves_null_and_reports_both_illegal_states() {
        let empty = CanonicalReference::<i32>::from_optional(None);
        assert!(!empty.is_set());
        assert_eq!(empty.value_safe(), None);
        assert_eq!(empty.require_value(), Err(CanonicalReferenceError::NotSet));
        assert_eq!(
            empty.require_value().unwrap_err().to_string(),
            "Value not set"
        );
        assert_eq!(empty.set_optional(None), Ok(None));
        assert_eq!(empty.get_or_set_optional(|| None), Ok(None));
        assert!(!empty.is_set());

        assert_eq!(empty.set_optional(Some(4)), Ok(Some(&4)));
        assert_eq!(empty.require_value(), Ok(&4));
        assert_eq!(empty.set_value(5), Err(5));
        assert_eq!(
            empty.set_optional(None).unwrap_err().to_string(),
            "Value already set"
        );
        assert_eq!(
            empty.get_or_set_optional(|| panic!("supplier called")),
            Ok(Some(&4))
        );
        assert!(std::ptr::eq(
            empty.get_or_set(|| 6),
            empty.require_value().unwrap()
        ));

        let populated = CanonicalReference::from_optional(Some(9));
        assert_eq!(populated.value_safe(), Some(&9));
    }

    #[test]
    fn canonical_reference_checks_again_after_running_the_supplier() {
        let reference = CanonicalReference::default();
        let result = reference.get_or_set_optional(|| {
            assert_eq!(reference.set_optional(Some(1)), Ok(Some(&1)));
            Some(2)
        });
        assert_eq!(result, Err(CanonicalReferenceError::AlreadySet));
        assert_eq!(reference.require_value(), Ok(&1));

        let retry = CanonicalReference::<i32>::default();
        assert!(catch_unwind(|| retry.get_or_set(|| panic!("supplier failed"))).is_err());
        assert!(!retry.is_set());
        assert_eq!(retry.get_or_set(|| 8), &8);
    }

    #[test]
    fn collecting_list_preserves_duplicates_order_and_stable_sorting() {
        let mut list = CollectingList::default();
        list.add((2, "two"))
            .add_all([(1, "first"), (1, "second"), (1, "first")])
            .add_all_not_present([(1, "second"), (3, "three"), (3, "three")])
            .remove(&(1, "first"))
            .sort(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            list.copy_of(),
            [(1, "second"), (1, "first"), (2, "two"), (3, "three")]
        );
        let mut copy = list.copy_of();
        copy.clear();
        assert!(!list.is_empty());
        assert_eq!(list.len(), 4);
        assert_eq!(list.get_first(), Ok(&(1, "second")));
        assert_eq!(list.get_last(), Ok(&(3, "three")));
        assert_eq!(list.get_at(2), Ok(&(2, "two")));
        assert_eq!(
            list.get_at(-1),
            Err(CollectingListError::IndexOutOfBounds { index: -1, len: 4 })
        );
        assert_eq!(
            list.get_at(4).unwrap_err().to_string(),
            "Index (4) is greater than or equal to list size (4)"
        );
        assert_eq!(
            list.sort_natural().iter().copied().collect::<Vec<_>>(),
            [(1, "first"), (1, "second"), (2, "two"), (3, "three")]
        );
        list.clear();
        assert!(list.is_empty());
        assert_eq!(list.get_first(), Err(CollectingListError::NoSuchElement));
        assert_eq!(list.get_last(), Err(CollectingListError::NoSuchElement));
    }

    #[test]
    fn collecting_list_cast_stops_on_error_and_cursor_removes_only_current_item() {
        let mut list = CollectingList::default();
        list.add_all(["1", "bad", "3"]);
        let mut visited = Vec::new();
        let converted = list.cast_all_to(|text| {
            visited.push(*text);
            text.parse::<i32>()
        });
        assert!(converted.is_err());
        assert_eq!(visited, ["1", "bad"]);
        assert_eq!(list.copy_of(), ["1", "bad", "3"]);

        let mut cursor = list.cursor();
        assert_eq!(
            cursor.remove_last(),
            Err(CollectingListError::NoCurrentElement)
        );
        assert_eq!(cursor.next_item(), Ok(&"1"));
        assert_eq!(cursor.next_item(), Ok(&"bad"));
        assert_eq!(cursor.remove_last(), Ok("bad"));
        assert!(cursor.has_next());
        assert_eq!(cursor.next_item(), Ok(&"3"));
        assert_eq!(cursor.next_item(), Err(CollectingListError::NoSuchElement));
        assert!(!cursor.has_next());
        let numbers = list.cast_all_to(|text| text.parse::<i32>()).unwrap();
        assert_eq!((&numbers).into_iter().copied().collect::<Vec<_>>(), [1, 3]);
        assert_eq!(numbers.into_iter().collect::<Vec<_>>(), [1, 3]);
    }

    #[test]
    fn server_location_formats_java_numbers_world_names_and_missing_world_error() {
        let location = ServerLocation::from_bukkit(
            Some("minecraft:world/sub"),
            [10_000_000.0, -0.0, f64::from_bits(1)],
            f32::from_bits(1),
            f32::NEG_INFINITY,
        )
        .unwrap();
        assert_eq!(location.level(), &"minecraft:world/sub");
        assert_eq!(location.pos(), [10_000_000.0, -0.0, f64::from_bits(1)]);
        assert_eq!(location.yaw().to_bits(), 1);
        assert_eq!(location.pitch(), f32::NEG_INFINITY);
        assert_eq!(
            location.to_string(),
            "ServerLocation=[world=world_sub,pos=(1.0E7, -0.0, 4.9E-324),yaw=1.4E-45,pitch=-Infinity]"
        );

        let other = ServerLocation::from_location(
            Some("canvas:space/moon"),
            [0.001, -0.0001, f64::INFINITY],
            f32::NAN,
            1.5,
        )
        .unwrap();
        assert_eq!(
            other.to_string(),
            "ServerLocation=[world=canvas_space_moon,pos=(0.001, -1.0E-4, Infinity),yaw=NaN,pitch=1.5]"
        );
        assert_eq!(
            ServerLocation::<&str>::from_bukkit(None, [0.0; 3], 0.0, 0.0)
                .unwrap_err()
                .to_string(),
            "Cannot pass location with null world to server location construction"
        );
    }

    #[test]
    fn server_location_equality_and_hash_canonicalize_nan_and_distinguish_signed_zero() {
        fn hash(value: &impl Hash) -> u64 {
            let mut state = DefaultHasher::new();
            value.hash(&mut state);
            state.finish()
        }

        let a = ServerLocation::from_location(Some("world"), [f64::NAN, -0.0, 1.0], 0.0, f32::NAN)
            .unwrap();
        let mut b = a.clone();
        b.position[0] = f64::from_bits(0x7ff0_0000_0000_0001);
        b.pitch = f32::from_bits(0xff80_0001);
        assert_eq!(a, b);
        assert_eq!(hash(&a), hash(&b));
        assert_eq!(a.java_hash(|_| 7), b.java_hash(|_| 7));

        b.yaw = -0.0;
        assert_ne!(a, b);
        b.yaw = 0.0;
        b.position[1] = 0.0;
        assert_ne!(a, b);
        let origin = ServerLocation::from_location(Some("world"), [0.0; 3], 0.0, 0.0).unwrap();
        assert_eq!(origin.java_hash(|_| 7), 208_537);
    }

    #[test]
    fn silent_logger_disables_every_level_with_or_without_a_marker() {
        struct NoFormatting;

        impl std::fmt::Debug for NoFormatting {
            fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                panic!("silent logger formatted an argument");
            }
        }

        let logger = SilentLogger;
        assert_eq!(
            logger.fully_qualified_caller_name(),
            "io.canvasmc.canvas.util.SilentLogger"
        );
        assert_eq!(logger.name(), None);
        assert!(!logger.enabled());
        let cause = std::io::Error::other("unused");
        for marker in [None, Some("test")] {
            assert!(!logger.is_trace_enabled(marker));
            assert!(!logger.is_debug_enabled(marker));
            assert!(!logger.is_info_enabled(marker));
            assert!(!logger.is_warn_enabled(marker));
            assert!(!logger.is_error_enabled(marker));
            for level in [
                SilentLogLevel::Trace,
                SilentLogLevel::Debug,
                SilentLogLevel::Info,
                SilentLogLevel::Warn,
                SilentLogLevel::Error,
            ] {
                assert!(!logger.is_enabled(level, marker));
                logger.handle_normalized_logging_call(
                    level,
                    marker,
                    "{}",
                    &[&NoFormatting],
                    Some(&cause),
                );
            }
        }
        logger.log(format_args!("{NoFormatting:?}"));
    }

    #[test]
    fn tick_guard_chunks_check_in_canvas_order_and_log_at_the_right_level() {
        let diagnostics = RefCell::new(Vec::new());
        let context = TickCheckContext {
            is_tick_thread: true,
            thread_context: "region-thread",
        };
        assert!(
            TickGuard::guard_chunk(
                GuardSeverity::Silent,
                context,
                "overworld",
                [0, 0],
                "silent",
                |_, _| panic!("ownership must be skipped"),
                |_| panic!("silent logged"),
            )
            .is_ok()
        );

        TickGuard::guard_block(
            GuardSeverity::Log,
            context,
            "overworld",
            [-1, 100, -17],
            "block update",
            |world, chunk| {
                assert_eq!(world, "overworld");
                assert_eq!(chunk, [-1, -2]);
                false
            },
            |event| diagnostics.borrow_mut().push(event),
        )
        .unwrap();
        let expect = "Thread failed main thread check: block update, context=region-thread, world=overworld, chunk_pos=[-1, -2]";
        assert_eq!(
            *diagnostics.borrow(),
            [TickDiagnostic {
                level: TickLogLevel::Warn,
                message: expect.into(),
                cause: TickLogCause::Throwable,
            }]
        );

        let other = TickCheckContext {
            is_tick_thread: false,
            thread_context: "async",
        };
        for severity in [GuardSeverity::Silent, GuardSeverity::Log] {
            let error = TickGuard::guard_chunk(
                severity,
                other,
                "overworld",
                [1, 2],
                "chunk check",
                |_, _| panic!("general thread check must run first"),
                |event| diagnostics.borrow_mut().push(event),
            )
            .unwrap_err();
            assert_eq!(error.to_string(), "chunk check");
        }
        let error = TickGuard::guard_chunk(
            GuardSeverity::Throw,
            other,
            "overworld",
            [1, 2],
            "chunk check",
            |_, _| false,
            |event| diagnostics.borrow_mut().push(event),
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "Thread failed main thread check: chunk check, context=async, world=overworld, chunk_pos=[1, 2]"
        );
        let diagnostics = diagnostics.into_inner();
        for event in &diagnostics[1..3] {
            assert_eq!(event.level, TickLogLevel::Error);
            assert_eq!(event.cause, TickLogCause::Throwable);
            assert_eq!(
                event.message,
                "Thread failed main thread check: chunk check, context=async"
            );
        }
        assert_eq!(diagnostics[3].cause, TickLogCause::ThreadViolationException);
        assert_eq!(diagnostics[3].message, error.to_string());
    }

    #[test]
    fn tick_guard_entity_and_phase_diagnostics_follow_canvas_rules() {
        let other = TickCheckContext {
            is_tick_thread: false,
            thread_context: "pool-worker",
        };
        TickGuard::guard_entity(
            GuardSeverity::Throw,
            other,
            None,
            "null entity",
            || panic!("null entity always passes strict ownership"),
            |_| panic!("no diagnostic"),
        )
        .unwrap();
        let diagnostics = RefCell::new(Vec::new());
        let error = TickGuard::guard_entity(
            GuardSeverity::Throw,
            other,
            Some("Player[Alex]"),
            "move",
            || false,
            |event| diagnostics.borrow_mut().push(event),
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "Thread failed main thread check: move, context=pool-worker, entity=Player[Alex]"
        );

        for started in [false, true] {
            TickGuard::ensure_global_or_startup_with_log(
                started,
                TickThread::Shutdown,
                "shutdown",
                "",
                |_| panic!("shutdown thread owns the server"),
            )
            .unwrap();
        }
        TickGuard::ensure_global_or_startup(false, TickThread::Startup, "startup").unwrap();
        TickGuard::ensure_global_or_startup(true, TickThread::Global, "global").unwrap();
        for started in [false, true] {
            assert_eq!(
                TickGuard::ensure_global_or_startup_with_log(
                    started,
                    TickThread::Region,
                    "region",
                    "load",
                    |event| {
                        diagnostics.borrow_mut().push(event);
                    }
                )
                .unwrap_err()
                .to_string(),
                "load"
            );
        }
        TickGuard::hard_throw_if_started(false, || panic!("not started"), "off-thread").unwrap();
        assert_eq!(
            TickGuard::hard_throw_if_started_with_log(
                true,
                || false,
                "async",
                "off-thread",
                |event| {
                    diagnostics.borrow_mut().push(event);
                }
            )
            .unwrap_err()
            .to_string(),
            "off-thread"
        );
        let diagnostics = diagnostics.into_inner();
        assert_eq!(
            diagnostics[1].message,
            "Thread failed startup thread check: load, context=region"
        );
        assert_eq!(diagnostics[2].message, "load");
        assert_eq!(
            diagnostics[3].message,
            "Thread failed main thread check: off-thread, context=async"
        );
        assert!(
            diagnostics
                .iter()
                .all(|event| event.level == TickLogLevel::Error)
        );
    }

    #[test]
    fn tick_guard_scope_is_thread_local_and_resets_after_unwinding() {
        let entered = Cell::new(false);
        let result = catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = TickGuard::enter().unwrap();
            entered.set(TickGuard::is_inside_tick());
            assert!(TickGuard::enter().is_err());
            assert!(TickGuard::is_inside_tick());
            assert!(
                !std::thread::spawn(TickGuard::is_inside_tick)
                    .join()
                    .unwrap()
            );
            panic!("test unwind");
        }));
        assert!(result.is_err());
        assert!(entered.get());
        assert!(!TickGuard::is_inside_tick());
    }
}

mod configuration_provider_contracts {
    use super::map;
    use crate::canvas_runtime::configuration::{
        ConfigurationCodec, ConfigurationProvider, FieldKind, Part, PartDescriptor, PatchEvent,
        Property, Resolver, Style, Token, Undocumented, Validator, ValidatorError, YamlDocument,
        YamlMapping, YamlValue,
    };
    use std::cell::{Cell, RefCell};
    use std::fs;
    use std::io;
    use std::sync::{Arc, Mutex};

    struct MappingCodec {
        decodes: Cell<usize>,
        fail_decode: bool,
    }

    impl MappingCodec {
        fn new() -> Self {
            Self {
                decodes: Cell::new(0),
                fail_decode: false,
            }
        }
    }

    impl ConfigurationCodec<YamlMapping> for MappingCodec {
        fn represent(&self, value: &YamlMapping) -> io::Result<YamlValue> {
            Ok(YamlValue::Mapping(value.clone()))
        }

        fn decode(&self, source: &str, _: &YamlMapping) -> io::Result<YamlMapping> {
            self.decodes.set(self.decodes.get() + 1);
            if self.fail_decode {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "decode failed"));
            }
            match YamlDocument::compose(source)? {
                Some(YamlDocument {
                    root: YamlValue::Mapping(mapping),
                    ..
                }) => Ok(mapping),
                _ => Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "expected mapping",
                )),
            }
        }
    }

    #[derive(Default)]
    struct Events {
        entries: Vec<String>,
        discard: bool,
    }

    impl Resolver<YamlMapping> for Events {
        fn on_diff_add(&mut self, key: &str) {
            self.entries.push(format!("+{key}"));
        }

        fn on_diff_remove(&mut self, key: &str) {
            self.entries.push(format!("-{key}"));
        }

        fn on_finish_load(&mut self, _: &YamlMapping) {
            self.entries.push("finish".into());
        }

        fn resolve(&mut self, instance: YamlMapping) -> Option<YamlMapping> {
            self.on_finish_load(&instance);
            (!self.discard).then_some(instance)
        }
    }

    #[test]
    fn part_replaces_definitions_then_harvests_in_declaration_order() {
        let mut final_field = Property::field("constant");
        final_field.is_final = true;
        let fields = [
            Property::field("firstOption"),
            final_field,
            Property::field("last"),
        ];
        let mut part = Part::new(&fields);
        let invalid = part.option("inherited").err().unwrap();
        assert_eq!(invalid, "Target 'inherited' doesn't exist");
        part.option("firstOption")
            .unwrap()
            .docs_text(&["discarded"]);
        part.option("firstOption")
            .unwrap()
            .docs_text(&["first"])
            .greater_than(0.0);
        part.option("constant")
            .unwrap()
            .docs_text(&["final remains in harvest"]);
        let order = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&order);
        part.stream(move |name, definition| {
            seen.lock().unwrap().push(name.to_owned());
            if name == "firstOption" {
                definition.docs_text(&["appended"]);
            }
        })
        .unwrap();
        assert_eq!(part.stream(|_, _| {}), Err("Value already set"));

        let definitions = part.harvest();
        assert_eq!(*order.lock().unwrap(), ["firstOption", "constant", "last"]);
        assert_eq!(
            definitions["firstOption"]
                .comment_style()
                .unwrap()
                .compile(40),
            ["first", "appended"]
        );
        assert_eq!(
            definitions["firstOption"].validate(&YamlValue::Integer(0)),
            Err("Expected value > 0.0, got 0.0".into())
        );
        assert!(definitions["last"].comment_style().is_none());
    }

    #[test]
    fn undocumented_exemption_is_inherited_and_field_override_takes_priority() {
        let inherited = Property::field("inherited");
        let mut blank = Property::field("blank");
        blank.undocumented = Some(Undocumented("\u{001c}\t"));
        let mut justified = Property::field("justified");
        justified.undocumented = Some(Undocumented("self describing"));
        let fields = [inherited, blank, justified];
        let mut part = Part::new(&fields);
        part.undocumented = Some(Undocumented("class exemption"));
        assert_eq!(part.documentation_exemption(&inherited), part.undocumented);
        assert_eq!(
            part.documentation_exemption(&justified),
            justified.undocumented
        );
        assert_eq!(
            part.documentation_issues("Config"),
            ["Config.blank is annotated with @Undocumented but has an empty \"because\" field"]
        );
        let required = [Property::field("missing"), Property::field("noDocs")];
        let mut part = Part::new(&required);
        part.option("noDocs").unwrap().greedy_string();
        assert_eq!(
            part.documentation_issues("Config"),
            [
                "Config.missing is missing the required option(\"missing\") definition",
                "Config.noDocs is missing the required docs(...) documentation definition",
            ]
        );
    }

    #[test]
    fn validator_traverses_nested_parts_and_sequences_before_parent_callbacks() {
        let root_fields = [Property::field("section"), Property::field("items")];
        let child_fields = [Property::field("words")];
        let mut child = Part::new(&child_fields);
        let mut root = Part::new(&root_fields);
        let events = Arc::new(Mutex::new(Vec::new()));
        let record = |label| {
            let events = Arc::clone(&events);
            move |value: &YamlValue| {
                events.lock().unwrap().push((label, value.clone()));
                Ok(())
            }
        };
        child
            .option("words")
            .unwrap()
            .validation(record("word"))
            .word();
        root.option("section").unwrap().validation(record("parent"));
        root.option("items").unwrap().validation(record("item"));
        let mut child = PartDescriptor::new("Nested", child);
        child.set_kind("words", FieldKind::Array).unwrap();
        let mut root = PartDescriptor::new("Root", root);
        root.set_kind("section", FieldKind::Nested(Box::new(child)))
            .unwrap();
        root.set_kind("items", FieldKind::List).unwrap();
        let nested = YamlValue::Mapping(map([(
            "words",
            YamlValue::Sequence(vec![
                YamlValue::String("one".into()),
                YamlValue::String("two".into()),
            ]),
        )]));
        let value = YamlValue::Mapping(map([
            (
                "items",
                YamlValue::Sequence(vec![YamlValue::Integer(1), YamlValue::Null]),
            ),
            ("section", nested.clone()),
        ]));
        Validator::validate_object(root, &value).unwrap();
        assert_eq!(
            *events.lock().unwrap(),
            [
                ("word", YamlValue::String("one".into())),
                ("word", YamlValue::String("two".into())),
                ("parent", nested),
                ("item", YamlValue::Integer(1)),
                ("item", YamlValue::Null),
            ]
        );
    }

    #[test]
    fn validator_skips_final_and_null_arrays_and_wraps_first_failed_element() {
        let mut final_field = Property::field("constant");
        final_field.is_final = true;
        let fields = [
            final_field,
            Property::field("ignoredArray"),
            Property::field("weights"),
        ];
        let mut part = Part::new(&fields);
        part.option("constant")
            .unwrap()
            .validation(|_| panic!("final field"));
        part.option("ignoredArray")
            .unwrap()
            .validation(|_| panic!("null array"));
        part.option("weights")
            .unwrap()
            .between(1.0, 2.0)
            .validation(|value| {
                if *value == YamlValue::Integer(2) {
                    panic!("second validation rejected value");
                }
                Ok(())
            });
        let mut descriptor = PartDescriptor::new("Config", part);
        descriptor
            .set_kind("ignoredArray", FieldKind::Array)
            .unwrap();
        descriptor.set_kind("weights", FieldKind::Array).unwrap();
        let value = YamlValue::Mapping(map([
            ("constant", YamlValue::Null),
            ("ignored-array", YamlValue::Null),
            (
                "weights",
                YamlValue::Sequence(vec![
                    YamlValue::Integer(1),
                    YamlValue::Integer(2),
                    YamlValue::Integer(3),
                ]),
            ),
        ]));
        let error = Validator::validate_object(descriptor, &value).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Validation failed for field 'weights[1]': second validation rejected value"
        );
        assert_eq!(
            error,
            ValidatorError::Validation {
                field: "weights[1]".into(),
                cause: "second validation rejected value".into()
            }
        );
        let descriptor = PartDescriptor::new("String", Part::new(&[]));
        assert_eq!(
            Validator::validate_object(descriptor, &YamlValue::Null)
                .unwrap_err()
                .to_string(),
            "Object of class 'String' does not extend Part"
        );
    }

    #[test]
    fn yaml_composition_retains_order_duplicates_and_header_comments() {
        let source =
            "# header\n\n# first\nkey: 1\nkey: 2\nsection:\n  child: \"a # literal\"\n# tail\n";
        let doc = YamlDocument::compose(source).unwrap().unwrap();
        assert_eq!(doc.leading_comments, "# header\n\n");
        assert_eq!(doc.trailing_comments, "# tail\n");
        let YamlValue::Mapping(entries) = &doc.root else {
            unreachable!()
        };
        assert_eq!(entries.0[0].comments, ["first"]);
        assert_eq!(entries.0[0].value, YamlValue::Integer(1));
        assert_eq!(entries.0[1].value, YamlValue::Integer(2));
        assert_eq!(YamlDocument::compose(&doc.to_yaml()).unwrap().unwrap(), doc);
        assert!(YamlDocument::compose("").unwrap().is_none());
        assert!(YamlDocument::compose("a: 1\n---\nb: 2\n").is_err());
    }

    #[test]
    fn solid_provider_floods_then_reconciles_and_reloads_the_written_file() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("config").join("solid.yml");
        let codec = MappingCodec::new();
        let defaults = || {
            map([
                ("keep", YamlValue::Integer(1)),
                ("new-key", YamlValue::Bool(true)),
            ])
        };
        let tokens = [Token {
            name: "newKey".into(),
            style: Some(Style::wrap(&["new field"])),
            children: vec![],
        }];
        let mut events = Events::default();
        let first = ConfigurationProvider::build_solid_configuration(
            &path,
            defaults,
            &tokens,
            40,
            Some(&mut events),
            &["literal header"],
            &codec,
        )
        .unwrap()
        .unwrap();
        assert_eq!(first, defaults());
        assert_eq!(events.entries, ["finish"]);
        assert_eq!(codec.decodes.get(), 0);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "# literal header\n\nkeep: 1\n# new field\nnew-key: true\n"
        );

        fs::write(
            &path,
            "# edited header\n\n# edited field\nkeep: 9\nold: null\n",
        )
        .unwrap();
        events.entries.clear();
        events.discard = true;
        let second = ConfigurationProvider::build_solid_configuration(
            &path,
            defaults,
            &tokens,
            40,
            Some(&mut events),
            &["never written"],
            &codec,
        )
        .unwrap();
        assert!(second.is_none());
        assert_eq!(events.entries, ["+new-key", "-old", "finish"]);
        assert_eq!(codec.decodes.get(), 1);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "# edited header\n\n# edited field\nkeep: 9\n# new field\nnew-key: true\n"
        );
    }

    #[test]
    fn solid_provider_rejects_nonmapping_and_does_not_finish_on_decode_error() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("solid.yml");
        let mut events = Events::default();
        let codec = MappingCodec {
            decodes: Cell::new(0),
            fail_decode: true,
        };
        fs::write(&path, "- item\n").unwrap();
        let error = ConfigurationProvider::build_solid_configuration(
            &path,
            YamlMapping::default,
            &[],
            80,
            Some(&mut events),
            &[],
            &codec,
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "File node must be a MappingNode, found SequenceNode"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "- item\n");
        assert!(events.entries.is_empty());

        fs::write(&path, "old: null\n").unwrap();
        let error = ConfigurationProvider::build_solid_configuration(
            &path,
            YamlMapping::default,
            &[],
            80,
            Some(&mut events),
            &[],
            &codec,
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "decode failed");
        assert_eq!(events.entries, ["-old"]);
        assert_eq!(fs::read_to_string(&path).unwrap(), "{}\n");
    }

    #[test]
    fn solid_provider_preserves_comment_only_files_when_defaults_cannot_be_applied() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("solid.yml");
        let source = "# do not overwrite my notes\n\n";
        fs::write(&path, source).unwrap();
        let codec = MappingCodec::new();
        let mut events = Events::default();
        let error = ConfigurationProvider::build_solid_configuration(
            &path,
            || map([("default", YamlValue::Bool(true))]),
            &[],
            80,
            Some(&mut events),
            &[],
            &codec,
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Unsupported);
        assert_eq!(fs::read_to_string(&path).unwrap(), source);
        assert!(events.entries.is_empty());
    }

    #[test]
    fn patch_provider_creates_header_and_merges_only_existing_keys_without_writing() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().join("base.yml");
        let patch = temp.path().join("dimension").join("patch.yml");
        let mut events = Events::default();
        let codec = MappingCodec::new();
        let calls = Cell::new(0);
        let defaults = || {
            calls.set(calls.get() + 1);
            YamlMapping::default()
        };
        let missing = ConfigurationProvider::build_patchable_configuration(
            &patch,
            &base,
            defaults,
            &mut events,
            &[],
            &codec,
            |_, _| {},
        )
        .unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        assert_eq!(calls.get(), 0);
        let base_text = "section:\n   keep: 5\n   replace: 1\n";
        fs::write(&base, base_text).unwrap();
        ConfigurationProvider::build_patchable_configuration(
            &patch,
            &base,
            defaults,
            &mut events,
            &["patch header"],
            &codec,
            |_, _| {},
        )
        .unwrap();
        assert_eq!(fs::read_to_string(&patch).unwrap(), "# patch header\n\n");
        assert_eq!(calls.get(), 1);
        let patch_text = "section:\n   replace: 2\n   extra: 3\n";
        fs::write(&patch, patch_text).unwrap();
        let report = RefCell::new(Vec::new());
        let loaded = ConfigurationProvider::build_patchable_configuration(
            &patch,
            &base,
            defaults,
            &mut events,
            &[],
            &codec,
            |kind, name| report.borrow_mut().push((kind, name.to_owned())),
        )
        .unwrap()
        .unwrap();
        assert_eq!(loaded.to_yaml(), "section:\n   keep: 5\n   replace: 2\n");
        assert_eq!(calls.get(), 3);
        assert_eq!(
            report.into_inner(),
            [
                (PatchEvent::Override, "section.replace".into()),
                (PatchEvent::UnknownKey, "section.extra".into()),
            ]
        );
        assert_eq!(events.entries, ["finish", "finish"]);
        assert_eq!(fs::read_to_string(&base).unwrap(), base_text);
        assert_eq!(fs::read_to_string(&patch).unwrap(), patch_text);
    }

    #[test]
    fn part_save_preserves_comments_unknown_keys_and_existing_order() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("nested").join("config.yml");
        let live = YamlValue::Mapping(map([
            ("keep", YamlValue::Integer(2)),
            ("new", YamlValue::Null),
        ]));
        let error = Part::save_document(&path, &live, YamlDocument::compose).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Unable to save because save target doesn't exist. Deleted?"
        );
        assert!(path.parent().unwrap().is_dir());
        fs::write(&path, "").unwrap();
        assert!(
            Part::save_document(&path, &live, YamlDocument::compose)
                .unwrap_err()
                .to_string()
                .contains("Composed file cannot be null")
        );
        fs::write(&path, "# existing\nkeep: 1\nunknown: true\n").unwrap();
        Part::save_document(&path, &live, YamlDocument::compose).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "# existing\nkeep: 2\nunknown: true\n"
        );
    }
}

#[test]
fn field_property_names_follow_java_acronym_and_utf16_case_rules() {
    for (input, output) in [
        ("", ""),
        ("HTTPServer", "http-server"),
        ("URL", "url"),
        ("http2URL", "http2-url"),
        ("foo_URLName", "foo_-url-name"),
        ("İd", "id"),
        ("a𐐀Bc", "a𐐀-bc"),
    ] {
        assert_eq!(FieldOrderPropertyUtils::to_kebab_case(input), output);
    }
    for (input, output) in [
        ("", ""),
        ("--foo--bar--", "FooBar"),
        ("http--server-", "httpServer"),
        ("unchanged", "unchanged"),
        ("a-ß", "aß"),
        ("a-ᾀ", "aᾈ"),
        ("a-𐐨b", "a𐐨b"),
    ] {
        assert_eq!(FieldOrderPropertyUtils::to_camel_case(input), output);
    }
}

#[test]
fn field_properties_use_hierarchy_order_and_retain_alias_metadata() {
    let mut static_field = Property::field("baseOnly");
    static_field.is_static = true;
    let mut final_shadow = Property::field("shadowed");
    final_shadow.is_final = true;
    let mut option = Property::field("otherOption");
    option.undocumented = Some(crate::canvas_runtime::configuration::Undocumented(
        "self describing",
    ));
    let derived = [
        static_field,
        option,
        final_shadow,
        Property::field("httpURL"),
    ];
    let inherited = [
        Property::field("processor"),
        Property::field("baseOnly"),
        Property::field("shadowed"),
        Property::field("httpUrl"),
        Property::field("lastField"),
    ];
    let ordered = FieldOrderPropertyUtils::ordered_fields(&[&derived, &inherited]);
    assert_eq!(
        ordered.iter().map(Property::yaml_name).collect::<Vec<_>>(),
        ["other-option", "http-url", "base-only", "last-field"]
    );
    assert_eq!(ordered[0].undocumented, option.undocumented);
    assert_eq!(
        FieldOrderPropertyUtils::get_property(&derived, "other-option"),
        Some(&option)
    );
    assert_eq!(
        FieldOrderPropertyUtils::get_property(&derived, "base-only"),
        None
    );
    assert_eq!(
        FieldOrderPropertyUtils::require_property(&derived, "CanvasConfig", "http-url")
            .unwrap_err(),
        "Unable to find property 'http-url' on class: CanvasConfig"
    );
    assert_eq!(
        FieldOrderPropertyUtils::require_property(&derived, "CanvasConfig", "httpURL"),
        Ok(&derived[3])
    );
    let unordered = [
        Property::field("unknownZ"),
        Property::field("known"),
        Property::field("unknownA"),
    ];
    assert_eq!(
        FieldOrderPropertyUtils::ordered_properties(&[&["known"]], &unordered)
            .iter()
            .map(|property| property.name)
            .collect::<Vec<_>>(),
        ["known", "unknownA", "unknownZ"]
    );
}

mod migration_notice_contracts {
    use crate::canvas_runtime::util::migration::{
        CanvasFileMigration, MigrationHost, MigrationLogLevel,
    };
    use std::io;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[derive(Default)]
    struct InterruptedHost {
        failed: bool,
        events: Vec<String>,
    }

    impl MigrationHost for InterruptedHost {
        fn log(&mut self, _: MigrationLogLevel, message: &str) {
            self.events.push(message.into());
        }

        fn migration_delay_disabled(&self) -> bool {
            false
        }

        fn wait_for_migration(&mut self, duration: Duration) -> io::Result<()> {
            assert_eq!(duration, Duration::from_secs(8));
            self.events.push("wait".into());
            self.failed = true;
            Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "interrupted by host",
            ))
        }

        fn restore_interrupt(&mut self) {
            assert!(self.failed);
            self.events.push("restore".into());
        }
    }

    #[test]
    fn interrupted_notice_restores_host_interrupt_and_is_not_repeated() {
        let coordinator = CanvasFileMigration::default();
        let mut host = InterruptedHost::default();
        let error = coordinator
            .import_pearls::<()>(&mut host, || panic!("interrupted import ran"))
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        assert_eq!(
            error.to_string(),
            "Interrupted while waiting before startup Canvas file migration"
        );
        assert!(host.events.ends_with(&["wait".into(), "restore".into()]));
        assert!(
            !host
                .events
                .iter()
                .any(|line| line == "Conducting PEARLS migration")
        );

        host.events.clear();
        assert_eq!(coordinator.import_pearls(&mut host, || Ok(42)).unwrap(), 42);
        assert_eq!(host.events.len(), 4);
        assert!(!host.events.iter().any(|line| line == "wait"));
    }

    struct NoticeHost<'a> {
        waits: &'a AtomicUsize,
        warnings: &'a AtomicUsize,
    }

    impl MigrationHost for NoticeHost<'_> {
        fn log(&mut self, level: MigrationLogLevel, _: &str) {
            if level == MigrationLogLevel::Warn {
                self.warnings.fetch_add(1, Ordering::Relaxed);
            }
        }

        fn migration_delay_disabled(&self) -> bool {
            false
        }

        fn wait_for_migration(&mut self, duration: Duration) -> io::Result<()> {
            assert_eq!(duration, Duration::from_secs(8));
            self.waits.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
    }

    #[test]
    fn migration_notice_is_claimed_once_for_overlapping_imports() {
        let coordinator = CanvasFileMigration::default();
        let waits = AtomicUsize::new(0);
        let warnings = AtomicUsize::new(0);
        let calls = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    let mut host = NoticeHost {
                        waits: &waits,
                        warnings: &warnings,
                    };
                    coordinator
                        .import_pearls(&mut host, || {
                            calls.fetch_add(1, Ordering::Relaxed);
                            Ok(())
                        })
                        .unwrap();
                });
            }
        });
        assert_eq!(calls.load(Ordering::Relaxed), 4);
        assert_eq!(waits.load(Ordering::Relaxed), 1);
        assert_eq!(warnings.load(Ordering::Relaxed), 2);
    }
}

mod pearl_cleanup_contracts {
    use crate::canvas_runtime::util::migration::{
        CanvasFileMigration, LegacyPearlsCleanup, MigrationHost, MigrationLogLevel,
        PearlsMigration, WorldMigrationContext,
    };
    use std::fs;
    use std::io;

    #[test]
    fn legacy_pearls_remain_after_failed_write_and_are_deleted_after_success() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let context = WorldMigrationContext::new(folder.path(), folder.path())?;
        let source = context.old_pearls_path();
        let target = context.new_pearls_path();
        fs::write(source, "legacy")?;
        fs::create_dir_all(target.parent().unwrap())?;
        let cleanup = LegacyPearlsCleanup::DeleteAfterWrite(&context);

        let error = PearlsMigration::write_then_cleanup::<()>(cleanup, || {
            Err(io::Error::other("write failed"))
        })
        .unwrap_err();
        assert_eq!(error.to_string(), "write failed");
        assert_eq!(fs::read_to_string(source)?, "legacy");
        assert!(!target.exists());

        let imported = PearlsMigration::write_then_cleanup(cleanup, || {
            assert!(source.is_file());
            fs::write(target, "modern")?;
            Ok(7)
        })?;
        assert_eq!(imported, 7);
        assert!(!source.exists());
        assert_eq!(fs::read_to_string(target)?, "modern");
        Ok(())
    }

    #[test]
    fn cleanup_preserves_the_destination_when_both_paths_are_the_same() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let destination_dir = folder.path().join("data/canvas");
        fs::create_dir_all(&destination_dir)?;
        let context = WorldMigrationContext::new(folder.path(), &destination_dir)?;
        assert_eq!(context.old_pearls_path(), context.new_pearls_path());
        PearlsMigration::write_then_cleanup(
            LegacyPearlsCleanup::DeleteAfterWrite(&context),
            || fs::write(context.new_pearls_path(), "modern"),
        )?;
        assert_eq!(fs::read_to_string(context.new_pearls_path())?, "modern");
        Ok(())
    }

    #[derive(Default)]
    struct Host(Vec<String>);

    impl MigrationHost for Host {
        fn log(&mut self, _: MigrationLogLevel, message: &str) {
            self.0.push(message.into());
        }

        fn migration_delay_disabled(&self) -> bool {
            true
        }
    }

    #[test]
    fn live_import_always_commits_before_cleanup_and_reports_delete_failure() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let context = WorldMigrationContext::new(folder.path(), folder.path())?;
        let source = context.old_pearls_path();
        let target = context.new_pearls_path();
        fs::write(source, "legacy")?;
        fs::create_dir_all(target.parent().unwrap())?;

        let coordinator = CanvasFileMigration::default();
        let mut host = Host::default();
        coordinator.import_pearls(&mut host, || fs::write(target, "copied"))?;
        assert_eq!(fs::read_to_string(source)?, "legacy");
        assert_eq!(fs::read_to_string(target)?, "copied");

        fs::remove_file(source)?;
        host.0.clear();
        let error = coordinator
            .import_pearls_with_cleanup(
                &mut host,
                LegacyPearlsCleanup::DeleteAfterWrite(&context),
                || fs::write(target, "committed"),
            )
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert_eq!(error.to_string(), "Couldn't conduct pearl migration");
        assert_eq!(fs::read_to_string(target)?, "committed");
        assert_eq!(
            host.0.last().map(String::as_str),
            Some("Conducting PEARLS migration")
        );
        Ok(())
    }
}
