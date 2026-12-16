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
