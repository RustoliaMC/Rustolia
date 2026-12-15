use std::{collections::HashMap, io};

use serde_json::{Value, json};

use crate::{
    chat::{ClickEvent, Component},
    components::ComponentValueCodec,
    nbt::{self, Compound, Tag},
};

use super::{
    action::{Action, ActionTypes, ParsedTemplate, ValueGetter},
    body::{DialogBody, DialogBodyTypes},
    codec::{Codec, Ops, Source},
    input::{InputControl, InputControlTypes, format_range_value},
    registry::*,
    *,
};

fn round_trip<T: Codec + std::fmt::Debug + PartialEq>(json: Value) -> T {
    let registry = crate::components::NbtValues;
    let value = T::decode(Source::Json(&json), &registry).unwrap();
    let encoded = value.encode(Ops::Json, &registry).unwrap();
    assert_eq!(T::decode(encoded.source(), &registry).unwrap(), value);
    let tag = value.encode(Ops::Nbt, &registry).unwrap().into_nbt();
    let binary = nbt::write_network(&tag).unwrap();
    let tag = nbt::read_network(&binary, nbt::Limits::default()).unwrap();
    assert_eq!(T::decode(Source::Nbt(&tag), &registry).unwrap(), value);
    value
}

#[test]
fn every_dialog_type_and_cancel_action() {
    let notice: Dialog = round_trip(json!({"type":"notice", "title":"Notice"}));
    let Dialog::Notice(notice) = notice else {
        panic!()
    };
    assert_eq!(notice.main_actions(), [&NoticeDialog::default_action()]);
    assert_eq!(notice.common.compute_external_title(), &notice.common.title);
    assert!(notice.common.can_close_with_escape && notice.common.pause);
    assert_eq!(notice.common.after_action, DialogAction::Close);

    let cancel = json!({
        "label":"Back", "tooltip":"Go back", "width":1024,
        "action":{"type":"run_command", "command":"say bye"}
    });
    let confirmation: Dialog = round_trip(json!({
        "type":"confirmation", "title":"Continue?", "external_title":"Prompt",
        "yes":{"label":"Yes"}, "no":cancel,
        "can_close_with_escape":false, "after_action":"wait_for_response"
    }));
    let expected = ClickEvent::RunCommand("say bye".into());
    assert_eq!(
        confirmation
            .on_cancel()
            .unwrap()
            .create_action(&HashMap::<String, String>::new())
            .unwrap(),
        expected
    );

    let links: Dialog = round_trip(json!({
        "type":"server_links", "title":"Links", "exit_action":cancel,
        "columns":1, "button_width":1, "pause":false, "after_action":"none"
    }));
    assert_eq!(links.on_cancel(), confirmation.on_cancel());
    let multi: Dialog = round_trip(json!({
        "type":"multi_action", "title":"Menu", "actions":[{"label":"One"}],
        "exit_action":cancel, "columns":2147483647
    }));
    assert_eq!(multi.on_cancel(), confirmation.on_cancel());
    let list: Dialog = round_trip(json!({
        "type":"dialog_list", "title":"Submenus", "dialogs":[
            "test:other", {"type":"notice", "title":"Inline"}
        ], "body":{"type":"plain_message", "contents":"single"},
        "inputs":[{"key":"ok", "type":"boolean", "label":"OK"}]
    }));
    let output = list.to_json().unwrap();
    assert!(output["body"].is_object());
    assert_eq!(output["inputs"][0]["key"], "ok");
    assert_eq!(output["inputs"][0]["type"], "minecraft:boolean");
    let list: Dialog = round_trip(json!({
        "type":"dialog_list", "title":"Submenus", "dialogs":[{"type":"notice", "title":"Inline"}]
    }));
    assert!(list.to_json().unwrap()["dialogs"].is_object());

    for invalid in [
        json!({"type":"notice","title":"X","after_action":"none"}),
        json!({"type":"notice","title":"X","after_action":"wait"}),
        json!({"type":"notice","title":"X","action":{"label":"Y","width":0}}),
        json!({"type":"notice","title":"X","inputs":[{"key":"x-y","type":"boolean","label":"Y"}]}),
        json!({"type":"confirmation","title":"X","yes":{"label":"Y"}}),
        json!({"type":"server_links","title":"X","columns":0}),
        json!({"type":"server_links","title":"X","button_width":1025}),
        json!({"type":"multi_action","title":"X","actions":[]}),
        json!({"type":"dialog_list","title":"X","dialogs":"#Invalid"}),
        json!({"type":"other:notice","title":"X"}),
    ] {
        assert!(Dialog::from_json(&invalid).is_err(), "{invalid}");
    }
}

#[test]
fn every_static_action_and_dynamic_actions() {
    for json in [
        json!({"type":"open_url","url":"https://example.com"}),
        json!({"type":"run_command","command":"/say hello"}),
        json!({"type":"suggest_command","command":"/say "}),
        json!({"type":"change_page","page":2}),
        json!({"type":"copy_to_clipboard","value":"copy"}),
        json!({"type":"show_dialog","dialog":"minecraft:server_links"}),
        json!({"type":"show_dialog","dialog":{"type":"notice","title":"Nested"}}),
        json!({"type":"custom","id":"test:x","payload":{"numbers":[1,2.5],"on":true}}),
    ] {
        assert!(matches!(round_trip::<Action>(json), Action::Static(_)));
    }
    for invalid in [
        json!({"type":"open_file","path":"abc"}),
        json!({"type":"open_url","url":"file:///tmp"}),
        json!({"type":"change_page","page":0}),
        json!({"type":"show_dialog","dialog":{"type":"unknown","title":"Nested"}}),
        json!({"type":"run_command","command":"say a\nb"}),
    ] {
        assert!(Action::from_json(&invalid).is_err(), "{invalid}");
    }
    let command: Action =
        round_trip(json!({"type":"dynamic/run_command","template":"say $(message) $(absent)"}));
    let values = HashMap::from([("message".into(), "hello".to_owned())]);
    assert_eq!(
        command.create_action(&values).unwrap(),
        ClickEvent::RunCommand("say hello ".into())
    );

    let custom: Action = round_trip(json!({
        "type":"dynamic/custom","id":"test:submit","additions":{"message":"old","other":1}
    }));
    let event = custom.create_action(&values).unwrap();
    assert_eq!(
        event,
        ClickEvent::Custom {
            id: "test:submit".into(),
            payload: Some(Tag::Compound(
                [
                    ("message", Tag::String("hello".into())),
                    ("other", Tag::Byte(1)),
                ]
                .into_iter()
                .collect::<Compound>()
            )),
        }
    );
    let Action::CustomAll(custom) = custom else {
        panic!()
    };
    assert_eq!(
        custom.additions.unwrap().get("message"),
        Some(&Tag::String("old".into()))
    );
    assert!(
        Action::from_json(&json!({"type":"dynamic/custom","id":"test:submit","additions":5}))
            .is_err()
    );
}

#[test]
fn templates_match_java_names_and_substitute_once() {
    let template: ParsedTemplate = round_trip(json!("$$()$(a)$(é٢_9)$(a) $ tail"));
    assert_eq!(
        template.variables().collect::<Vec<_>>(),
        ["", "a", "é٢_9", "a"]
    );
    let arguments = HashMap::from([
        ("".into(), "_".into()),
        ("a".into(), "$(nested)".into()),
        ("nested".into(), "unused".into()),
    ]);
    assert_eq!(
        template.instantiate(&arguments).unwrap(),
        "$_$(nested)$(nested) $ tail"
    );
    for valid in ["", "1", "Å_漢", "a٣"] {
        assert!(ParsedTemplate::is_valid_variable_name(valid), "{valid}");
    }
    for invalid in ["a-b", "a b", "a\u{0301}", "Ⅳ", "²", "𐐀", "🙂"] {
        assert!(
            !ParsedTemplate::is_valid_variable_name(invalid),
            "{invalid}"
        );
    }
    for (invalid, error) in [
        ("literal $", "No variables"),
        ("$(unfinished", "Unterminated"),
        ("$((nested))", "Invalid macro variable name"),
    ] {
        assert!(
            ParsedTemplate::parse(invalid)
                .unwrap_err()
                .to_string()
                .contains(error)
        );
    }
    let template = ParsedTemplate::parse("$(a)").unwrap();
    let mut values = HashMap::from([("a".to_owned(), "🙂".repeat(1_000_000))]);
    assert!(template.instantiate(&values).is_ok());
    values.get_mut("a").unwrap().push('a');
    assert!(template.instantiate(&values).is_err());
}

#[test]
fn both_bodies_and_item_template_bounds() {
    let plain: DialogBody = round_trip(json!({"type":"plain_message","contents":"Read me"}));
    assert_eq!(
        plain.to_json().unwrap(),
        json!({"type":"minecraft:plain_message","contents":"Read me"})
    );
    let body: DialogBody = round_trip(json!({
        "type":"item", "item":{
            "id":"stone","count":99,"components":{
                "minecraft:damage":3,
                "!minecraft:custom_name":{},
                "minecraft:item_name":{"text":"Named","italic":false},
                "minecraft:enchantment_glint_override":true
            }
        }, "description":"Stone", "width":1,"height":256,
        "show_tooltip":false, "show_decorations":false
    }));
    let output = body.to_json().unwrap();
    assert_eq!(output["description"], json!({"contents":"Stone"}));
    assert_eq!(output["item"]["id"], "minecraft:stone");
    assert_eq!(
        output["item"]["components"]["minecraft:enchantment_glint_override"],
        true
    );
    assert_eq!(
        output["item"]["components"]["minecraft:item_name"]["italic"],
        false
    );
    let item: DialogBody = round_trip(json!({"type":"item","item":"stone"}));
    assert_eq!(
        item.to_json().unwrap()["item"],
        json!({"id":"minecraft:stone"})
    );
    for invalid in [
        json!({"type":"plain_message","contents":"X","width":1025}),
        json!({"type":"item","item":"stone","width":257}),
        json!({"type":"item","item":"stone","height":0}),
        json!({"type":"item","item":"air"}),
        json!({"type":"item","item":{"id":"stone","count":0}}),
        json!({"type":"item","item":{"id":"stone","count":100}}),
    ] {
        assert!(DialogBody::from_json(&invalid).is_err(), "{invalid}");
    }
}

#[test]
fn boolean_single_option_and_text_inputs() {
    let boolean: InputControl = round_trip(json!({
        "type":"boolean", "label":"Enabled?", "initial":true, "on_true":"yes", "on_false":"no"
    }));
    assert_eq!(boolean.to_json().unwrap()["initial"], true);
    let InputControl::Boolean(value) = boolean else {
        panic!()
    };
    assert_eq!(
        value.submitted_value(true).as_template_substitution(),
        "yes"
    );
    assert_eq!(value.submitted_value(false).as_tag(), Tag::Byte(0));
    let default_boolean = InputControl::from_json(&json!({"type":"boolean","label":"B"})).unwrap();
    let InputControl::Boolean(value) = default_boolean else {
        panic!()
    };
    assert!(!value.initial);
    assert_eq!(
        (value.on_true.as_str(), value.on_false.as_str()),
        ("true", "false")
    );
    let options: InputControl = round_trip(json!({
        "type":"single_option","width":1024,"label":"Pick","label_visible":false,
        "options":["one",{"id":"two","display":"Second","initial":true}]
    }));
    let InputControl::SingleOption(value) = options else {
        panic!()
    };
    assert_eq!(value.initial().unwrap().id, "two");
    assert_eq!(
        value.entries[0].display_or_default(),
        Component::literal("one")
    );
    let text: InputControl = round_trip(json!({
        "type":"text","width":1,"label":"Text","label_visible":false,"max_length":2,
        "initial":"🙂","multiline":{"max_lines":1,"height":512}
    }));
    assert_eq!(text.to_json().unwrap()["multiline"]["height"], 512);
    let _: InputControl = round_trip(json!({"type":"text","label":"Default","multiline":{}}));

    for invalid in [
        json!({"type":"boolean","label":"X","initial":1}),
        json!({"type":"single_option","label":"X","options":[]}),
        json!({"type":"single_option","label":"X","options":[{"id":"x","initial":true},{"id":"y","initial":true}]}),
        json!({"type":"text","label":"X","initial":"🙂","max_length":1}),
        json!({"type":"text","label":"X","max_length":0}),
        json!({"type":"text","label":"X","width":1025}),
        json!({"type":"text","label":"X","multiline":{"height":513}}),
        json!({"type":"text","label":"X","multiline":{"height":0}}),
        json!({"type":"text","label":"X","multiline":{"max_lines":0}}),
    ] {
        assert!(InputControl::from_json(&invalid).is_err(), "{invalid}");
    }
}

#[test]
fn slider_validation_step_and_client_formatting() {
    let range: InputControl = round_trip(json!({
        "type":"number_range","label":"Speed","label_format":"demo.speed",
        "start":10,"end":0,"initial":4,"step":2.5
    }));
    let InputControl::NumberRange(range) = range else {
        panic!()
    };
    assert_eq!(range.range_info.initial_slider_value(), 0.6);
    assert_eq!(range.slider_value(0.0).0, 9.0);
    assert_eq!(range.slider_value(1.0).0, 1.5);
    assert_eq!(range.slider_value(0.75).as_template_substitution(), "1.5");
    assert_eq!(
        range.slider_value(0.75).as_tag(),
        Tag::Float(1.5f32.to_bits())
    );
    assert_eq!(
        range.compute_label("1.5"),
        Component::translatable(
            "demo.speed",
            vec![
                Component::literal("Speed").into(),
                crate::chat::TranslationArg::String("1.5".into())
            ]
        )
    );
    let equal: InputControl = round_trip(json!({
        "type":"number_range","label":"X","start":1,"end":1,"step":50,"label_format":""
    }));
    let InputControl::NumberRange(equal) = equal else {
        panic!()
    };
    assert_eq!(equal.range_info.initial_slider_value(), 0.5);
    assert_eq!(equal.range_info.compute_scaled_value(0.1), 1.0);
    for extra in [
        json!({"step":0}),
        json!({"step":-0.5}),
        json!({"step":1e40}),
        json!({"initial":11}),
        json!({"initial":-1}),
        json!({"width":0}),
        json!({"label_format":12}),
    ] {
        let mut value = json!({"type":"number_range","label":"X","start":10,"end":0});
        value
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        assert!(InputControl::from_json(&value).is_err(), "{value}");
    }
    for (value, expected) in [
        (-0.0, "0"),
        (1.25, "1.25"),
        (-0.012, "-0.012"),
        (0.001, "0.001"),
        (0.0001, "1.0E-4"),
        (f32::from_bits(1), "1.4E-45"),
        (f32::MAX, "3.4028235E38"),
        (2147483648.0, "2147483647"),
        (f32::NAN, "NaN"),
        (f32::INFINITY, "Infinity"),
    ] {
        assert_eq!(format_range_value(value), expected);
    }
    let value = InputControl::from_json(&json!({
        "type":"number_range","label":"X","start":0,"end":1
    }))
    .unwrap();
    let Tag::Compound(mut fields) = value.to_nbt().unwrap() else {
        panic!()
    };
    for step in [f32::NAN, f32::INFINITY, -0.0] {
        fields.insert("step", Tag::Float(step.to_bits()));
        assert!(InputControl::from_nbt(&Tag::Compound(fields.clone())).is_err());
    }
}

#[test]
fn built_in_registries_and_vanilla_bootstrap() {
    assert_eq!(Dialogs::REGISTRY, "minecraft:dialog");
    assert_eq!(DialogTypes::REGISTRY, "minecraft:dialog_type");
    assert_eq!(ActionTypes::REGISTRY, "minecraft:dialog_action_type");
    assert_eq!(DialogBodyTypes::REGISTRY, "minecraft:dialog_body_type");
    assert_eq!(InputControlTypes::REGISTRY, "minecraft:input_control_type");
    assert_eq!(
        DialogTypes::IDS,
        [
            "minecraft:notice",
            "minecraft:server_links",
            "minecraft:dialog_list",
            "minecraft:multi_action",
            "minecraft:confirmation"
        ]
    );

    let builtins = Dialogs::bootstrap();
    assert_eq!(
        builtins.each_ref().map(|(id, _)| *id),
        [
            "minecraft:server_links",
            "minecraft:custom_options",
            "minecraft:quick_actions"
        ]
    );
    for (id, dialog) in builtins {
        let name = id.strip_prefix("minecraft:").unwrap();
        let output = dialog.to_json().unwrap();
        assert_eq!(
            output["title"],
            json!({"translate": format!("menu.{name}.title")})
        );
        assert_eq!(
            output["external_title"],
            json!({"translate": format!("menu.{name}")})
        );
        assert_eq!(
            output["exit_action"],
            json!({"label":{"translate":"gui.back"},"width":200})
        );
        assert_eq!(output["columns"], 1);
        assert_eq!(output["button_width"], 310);
        assert!(dialog.common().pause);
        let decoded: Dialog = round_trip(output.clone());
        assert_eq!(decoded, dialog);
        match name {
            "custom_options" => assert_eq!(output["dialogs"], "#minecraft:pause_screen_additions"),
            "quick_actions" => assert_eq!(output["dialogs"], "#minecraft:quick_actions"),
            _ => assert_eq!(output["type"], "minecraft:server_links"),
        }
    }
}

#[test]
fn registry_validation_and_context_free_stream() {
    struct Registry;
    impl ComponentValueCodec for Registry {
        fn validate_holder(&self, registry: &str, id: &str, is_tag: bool) -> io::Result<()> {
            match (registry, id, is_tag) {
                (DIALOG_REGISTRY, "test:list", true)
                | (DIALOG_REGISTRY, "test:notice", false)
                | ("minecraft:item", "minecraft:stone", false) => Ok(()),
                _ => Err(io::Error::other("missing holder")),
            }
        }
    }
    let json = json!({"type":"dialog_list", "title":"List", "dialogs":"#test:list"});
    assert!(Dialog::from_json_with(&json, &Registry).is_ok());
    assert!(
        Dialog::from_json_with(
            &json!({
                "type":"dialog_list", "title":"List", "dialogs":"test:unknown"
            }),
            &Registry
        )
        .is_err()
    );
    assert!(
        DialogBody::from_json_with(&json!({"type":"item","item":"test:unknown"}), &Registry)
            .is_err()
    );

    let inline = Dialog::from_json(&json!({"type":"notice","title":"Notice"})).unwrap();
    let mut bytes = inline.write_network().unwrap();
    bytes.push(63);
    let mut input = bytes.as_slice();
    assert_eq!(
        Dialog::read_network(&mut input, nbt::Limits::default()).unwrap(),
        inline
    );
    assert_eq!(input, &[63]);

    let mut bytes = Vec::new();
    DialogAction::WaitForResponse.write_network(&mut bytes);
    assert_eq!(bytes, [2]);
    assert_eq!(
        DialogAction::read_network(&mut bytes.as_slice()).unwrap(),
        DialogAction::WaitForResponse
    );
    assert_eq!(
        DialogAction::read_network(&mut [3].as_slice()).unwrap(),
        DialogAction::Close
    );
}
