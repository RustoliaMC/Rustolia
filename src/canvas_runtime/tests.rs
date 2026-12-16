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
