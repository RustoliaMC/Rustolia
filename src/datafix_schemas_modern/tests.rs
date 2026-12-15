use super::legacy_component_data_fix_utils as component;
use super::*;
use crate::nbt::{Compound, NbtString, Tag};
use std::cell::Cell;
use std::convert::Infallible;

fn tag(fields: impl IntoIterator<Item = (&'static str, Tag)>) -> Tag {
    let mut compound = Compound::new();
    for (key, value) in fields {
        compound.insert(key, value);
    }
    Tag::Compound(compound)
}

#[test]
fn packed_storage_round_trips_every_width() {
    for width in 1..=32 {
        let mut packed = PackedBitStorage::new(width, 137).unwrap();
        let mask = (1_u64 << width.min(31)) - 1;
        let mut expected_words = vec![0_u64; packed.raw().len()];
        for index in 0..packed.len() {
            let value = ((index as u64 * 0x4c95_31f3) & mask) as i32;
            packed.set(index, value).unwrap();
            for bit in 0..width as usize {
                if u64::from(value as u32) & (1 << bit) != 0 {
                    let position = index * width as usize + bit;
                    expected_words[position / 64] |= 1 << (position % 64);
                }
            }
        }
        assert_eq!(packed.raw(), expected_words);
        let mut packed =
            PackedBitStorage::from_raw(width, packed.len(), packed.into_raw()).unwrap();
        for index in 0..packed.len() {
            assert_eq!(
                packed.get(index),
                Ok(((index as u64 * 0x4c95_31f3) & mask) as i32)
            );
            packed.set(index, 0).unwrap();
        }
        assert!(packed.raw().iter().all(|&word| word == 0));
    }
}

#[test]
fn packed_storage_preserves_java_words_and_padding() {
    let mut packed = PackedBitStorage::from_raw(5, 13, vec![u64::MAX, u64::MAX]).unwrap();
    packed.set(12, 2).unwrap();
    assert_eq!(packed.raw(), &[0x2fff_ffff_ffff_ffff, u64::MAX - 1]);
    assert_eq!(packed.get(12), Ok(2));
    let signed = PackedBitStorage::from_raw(32, 2, vec![0x8000_0000_ffff_ffff]).unwrap();
    assert_eq!(signed.get(0), Ok(-1));
    assert_eq!(signed.get(1), Ok(i32::MIN));
}

#[test]
fn packed_storage_rejects_invalid_inputs() {
    use PackedBitStorageError::*;
    assert_eq!(PackedBitStorage::new(0, 1), Err(InvalidWidth(0)));
    assert_eq!(PackedBitStorage::new(33, 0), Err(InvalidWidth(33)));
    assert_eq!(PackedBitStorage::new(32, usize::MAX), Err(SizeOverflow));
    assert_eq!(
        PackedBitStorage::from_raw(5, 20, vec![0]),
        Err(WrongWordCount {
            expected: 2,
            actual: 1
        })
    );
    let empty = PackedBitStorage::new(1, 0).unwrap();
    assert!(empty.is_empty());
    assert_eq!(empty.get(0), Err(IndexOutOfBounds { index: 0, len: 0 }));
    let mut storage = PackedBitStorage::new(3, 1).unwrap();
    assert_eq!(
        storage.set(1, 0),
        Err(IndexOutOfBounds { index: 1, len: 1 })
    );
    assert_eq!(
        storage.set(0, -1),
        Err(ValueOutOfRange { value: -1, bits: 3 })
    );
    assert_eq!(
        storage.set(0, 8),
        Err(ValueOutOfRange { value: 8, bits: 3 })
    );
    assert_eq!(storage.raw(), &[0]);
}

#[test]
fn legacy_component_rewrites_match_canvas() {
    for (input, output) in [
        ("", r#"{"text":""}"#),
        ("null", r#"{"text":""}"#),
        (" null ", r#"{"text":" null "}"#),
        ("\u{a7}cName", r#"{"text":"§cName"}"#),
        (r#""quoted\ntext""#, r#"{"text":"quoted\ntext"}"#),
        (
            r#"{"z":null,"a":{"y":2,"x":1}}"#,
            r#"{"a":{"x":1,"y":2},"z":null}"#,
        ),
        (
            "{z:TRUE; a=>'literal', x:[1,,3,]}",
            r#"{"a":"literal","x":[1,null,3,null],"z":true}"#,
        ),
        (
            "[/* skip */ -0, 1e+007, 01, NaN]",
            r#"[-0,1e+007,"01","NaN"]"#,
        ),
        ("[184467440737095516160]", r#"["184467440737095516160"]"#),
        ("{broken:", r#"{"text":"{broken:"}"#),
        ("{'x':1,}", r#"{"text":"{'x':1,}"}"#),
        (
            "{\"text\":\"first\",\"text\":\"last\"}",
            r#"{"text":"last"}"#,
        ),
        (r#"{"\ue000":0,"\ud83d\ude00":1}"#, r#"{"😀":1,"":0}"#),
        (r#""\ud800""#, r#"{"text":"\ud800"}"#),
    ] {
        assert_eq!(component::rewrite_from_lenient(input), output, "{input:?}");
    }
    assert_eq!(
        component::create_text_component_json("<&\u{2028}"),
        r#"{"text":"<&\u2028"}"#
    );
    assert_eq!(
        component::create_translatable_component_json("a.b"),
        r#"{"translate":"a.b"}"#
    );
    assert_eq!(
        component::create_plain_text_component(""),
        component::create_empty_component()
    );
    assert_eq!(
        component::create_translatable_component("a.b"),
        Tag::String(r#"{"translate":"a.b"}"#.into())
    );
    let input = NbtString::from(r#""\ud800""#);
    let output = component::rewrite_from_lenient_nbt(&input);
    assert!(output.as_utf16().contains(&0xd800));
}

#[test]
fn legacy_component_validation_and_translation() {
    for strict in [
        "",
        "  ",
        "null true",
        "\u{feff}{}",
        r#"{"translate":"key"}"#,
        r#""\ud800""#,
    ] {
        assert!(component::is_strict_json(strict), "{strict:?}");
    }
    for invalid in [
        "True",
        "{translate:'key'}",
        "{\"z\":1,}",
        "null#bad",
        "[] /* why */",
        "1 2",
        "[01]",
        "\"bad\nline\"",
    ] {
        assert!(!component::is_strict_json(invalid), "{invalid:?}");
    }
    assert!(!component::is_strictly_valid_json(&Tag::Int(1)));
    for (input, expected) in [
        ("{translate:'key'}", Some("key")),
        ("{translate=1e+3}", Some("1e+3")),
        ("{translate:TrUe}", Some("true")),
        ("{translate:null}", None),
        ("{translate:[1]}", None),
        ("{translate:word} # comment", None),
        (")]}'\n{translate:word}", Some("word")),
        ("[{\"translate\":\"key\"}]", None),
    ] {
        assert_eq!(
            component::extract_translation_string(input).as_deref(),
            expected,
            "{input:?}"
        );
    }
    assert!(component::is_strict_json(&format!(
        "{}0{}",
        "[".repeat(255),
        "]".repeat(255)
    )));
    assert!(!component::is_strict_json(&format!(
        "{}0{}",
        "[".repeat(256),
        "]".repeat(256)
    )));
}

#[test]
fn extra_helpers_use_nbt_numeric_and_string_semantics() {
    let coords = tag([
        ("X", Tag::Long(0x1_0000_0001)),
        ("Y", Tag::Float((-2.9_f32).to_bits())),
        ("Z", Tag::Short(3)),
        ("keep", Tag::Byte(1)),
    ]);
    assert_eq!(fix_block_pos(coords.clone()), Tag::IntArray(vec![1, -2, 3]));
    assert_eq!(
        fix_inline_block_pos(coords.clone(), "X", "Y", "Z", "X"),
        tag([("keep", Tag::Byte(1)), ("X", Tag::IntArray(vec![1, -2, 3]))])
    );
    assert_eq!(
        fix_inline_block_pos(coords.clone(), "X", "keep", "W", "pos"),
        coords
    );
    let mut input = tag([("translate", Tag::String("key".into()))]);
    fix_string_field(&mut input, "translate", |key| {
        key.to_string_lossy().to_uppercase().into()
    });
    assert_eq!(get_plain_translation_key(&input), Some(&"KEY".into()));
    assert_eq!(
        get_plain_translation_key(&tag([("translate", Tag::Int(1))])),
        None
    );
    assert_eq!(
        get_plain_translation_key(&tag([
            ("translate", Tag::String("key".into())),
            ("extra", Tag::List(vec![]))
        ])),
        None
    );
    assert_eq!(dye_color_id_to_name(-1), "white");
    assert_eq!(dye_color_id_to_name(8), "light_gray");
    assert_eq!(dye_color_id_to_name(15), "black");
    assert_eq!(dye_color_id_to_name(16), "white");
    let filter = chain_all_filters([|n| n + 1, |n| n * 2]);
    assert_eq!(filter(3), 8);
    assert_eq!(filter(5), 12);
}

#[test]
fn data_fix_types_wrap_and_update_versioned_compounds() {
    struct Fixer(Cell<i32>);
    impl DataFixer<Tag> for Fixer {
        type Error = Infallible;
        fn update(
            &self,
            reference: &'static str,
            input: Tag,
            from: i32,
            to: i32,
        ) -> Result<Tag, Self::Error> {
            assert_eq!(reference, "lightweight_level");
            assert_eq!(to, DATA_VERSION);
            self.0.set(from);
            Ok(input)
        }
    }

    assert_eq!(DATA_VERSION, 5023);
    assert_eq!(DataFixTypes::ALL.len(), 32);
    assert_eq!(TYPES_FOR_LEVEL_LIST, &["lightweight_level"]);
    assert_eq!(
        DataFixTypes::SavedDataForcedChunks.type_reference(),
        Some("saved_data/tickets")
    );
    assert_eq!(
        DataFixTypes::SavedDataMapIndex.type_reference(),
        Some("saved_data/idcounts")
    );

    let fixer = Fixer(Cell::new(-1));
    let codec = DataFixTypes::LevelSummary.wrap_codec(&fixer, 100);
    let input = codec
        .encode((), |_| Ok::<_, Infallible>(Compound::new()))
        .unwrap();
    assert_eq!(input.get("DataVersion"), Some(&Tag::Int(DATA_VERSION)));
    let output = codec
        .decode(Tag::Compound(input), Ok::<_, Infallible>)
        .unwrap();
    assert_eq!(output, tag([]));
    assert_eq!(fixer.0.get(), DATA_VERSION);
    codec
        .decode(
            tag([("DataVersion", Tag::String("bad".into()))]),
            Ok::<_, Infallible>,
        )
        .unwrap();
    assert_eq!(fixer.0.get(), 100);
    assert_eq!(
        DataFixTypes::None.update(&fixer, Tag::Int(5), 1, 2),
        Ok(Tag::Int(5))
    );
    assert_eq!(fixer.0.get(), 100);
}

#[test]
fn schema_milestones_match_canvas_choices() {
    fn fingerprint<'a>(names: impl IntoIterator<Item = &'a str>) -> u64 {
        names
            .into_iter()
            .flat_map(|name| name.bytes().chain([0]))
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
            })
    }

    // Counts and fingerprints of sorted choice keys from the Canvas builder.
    for (version, entities, entity_hash, blocks, block_hash) in [
        (2501, 101, 0x023b_8b87_6841_d271, 34, 0xcf76_2399_1186_8751),
        (2831, 111, 0xcd23_4a20_60e9_47b0, 35, 0x1316_1743_5c0e_d3b3),
        (3818, 127, 0xcaf8_a5cb_b733_d89a, 45, 0x4608_e221_5091_58f2),
        (4307, 149, 0x54f7_2d68_6661_1861, 48, 0x6d52_59b6_5686_f04a),
        (5016, 160, 0xea1a_8e50_fffb_015a, 50, 0x15c4_2956_a00d_6ee8),
    ] {
        let schema = Schema::exact(version.into()).unwrap();
        let entity_choices = schema.choices(ChoiceRegistry::Entity);
        let block_choices = schema.choices(ChoiceRegistry::BlockEntity);
        assert_eq!(
            (
                entity_choices.len(),
                fingerprint(entity_choices.keys().copied())
            ),
            (entities, entity_hash)
        );
        assert_eq!(
            (
                block_choices.len(),
                fingerprint(block_choices.keys().copied())
            ),
            (blocks, block_hash)
        );
    }
}

#[test]
fn schema_templates_change_at_the_canvas_versions() {
    use TypeTemplate::{CompoundList, List, NamespacedString, Ref, Remainder};

    let schema = |major: i32, subversion| schema_at(SchemaVersion::new(major, subversion)).unwrap();
    let baseline = schema(2500, 0);
    let furnaces = schema(2501, 0);
    for id in ["furnace", "smoker", "blast_furnace"] {
        let recipes = furnaces
            .block_entity(id)
            .and_then(|ty| ty.field("RecipesUsed"));
        assert!(
            matches!(recipes, Some(CompoundList(key, value)) if **key == Ref("recipe") && **value == TypeTemplate::Int)
        );
        assert!(
            baseline
                .block_entity(id)
                .unwrap()
                .field("RecipesUsed")
                .is_none()
        );
    }

    let at_2831 = schema(2831, 0);
    let spawner = &at_2831
        .type_registration("untagged_spawner")
        .unwrap()
        .template;
    assert_eq!(
        spawner.field("SpawnData").and_then(|ty| ty.field("entity")),
        Some(&Ref("entity_tree"))
    );
    assert!(
        matches!(spawner.field("SpawnPotentials"), Some(List(item)) if item.field("data").and_then(|ty| ty.field("entity")) == Some(&Ref("entity_tree")))
    );

    let hive = schema(3818, 0).block_entity("beehive").unwrap();
    assert!(hive.field("Bees").is_none());
    assert!(
        matches!(hive.field("bees"), Some(List(bee)) if bee.field("entity_data") == Some(&Ref("entity_tree")))
    );
    assert!(schema(3818, 2).components().is_empty());
    assert_eq!(
        schema(3818, 3).component("block_entity_data"),
        Some(&Ref("block_entity"))
    );
    assert_eq!(
        schema(3818, 3).component("entity_data"),
        Some(&Ref("entity_tree"))
    );

    let at_4307 = schema(4307, 0);
    for id in ["can_break", "can_place_on"] {
        assert!(matches!(
            at_4307.component(id),
            Some(TypeTemplate::Or(one, many))
                if one.field("blocks").is_some() && **many == List(one.clone())
        ));
        assert!(
            schema(4306, 0)
                .component(id)
                .unwrap()
                .field("predicates")
                .is_some()
        );
        assert!(
            schema(5016, 0)
                .component(id)
                .unwrap()
                .field("predicates")
                .is_some()
        );
    }
    let latest = schema(5016, 0);
    assert_eq!(latest.block_name(), Some(&NamespacedString));
    assert_eq!(latest.item_name(), Some(&NamespacedString));
    assert_eq!(latest.entity("cushion"), Some(&Remainder));
    assert_eq!(latest.block_entity("potent_sulfur"), Some(&Remainder));
    assert!(latest.block_entity("bed").is_none());
    assert!(latest.entity("zombie_pigman").is_none());
    assert_eq!(latest.entity("zombified_piglin"), Some(&Remainder));
    assert_eq!(
        latest.component("pot_decorations").unwrap().field("front"),
        Some(&Ref("item_stack"))
    );
    assert_eq!(
        latest.type_registration("level").unwrap().template,
        Ref("lightweight_level")
    );
    assert_eq!(
        SchemaHook::unpack_plain_item_id(Tag::String("minecraft:stone".into())),
        tag([
            ("id", Tag::String("minecraft:stone".into())),
            ("count", Tag::Int(1))
        ]),
    );
    assert_eq!(SchemaHook::unpack_plain_item_id(Tag::Int(2)), Tag::Int(2));
}

#[test]
fn schema_chain_covers_every_modern_source_and_keeps_subversions() {
    let latest = Schema::exact(5016.into()).unwrap();
    assert_eq!(schema_at(5023.into()), Some(latest));
    assert_eq!(schema_at(5024.into()), None);
    let chain: Vec<_> = latest.ancestors().collect();
    assert_eq!(chain.len(), 212);
    assert_eq!(chain.last().unwrap().version(), 2218.into());
    let custom_sources = chain
        .iter()
        .filter(|s| matches!(s.entry().source, SchemaSource::Custom(_)));
    assert_eq!(custom_sources.count(), 78);
    for pair in chain.windows(2) {
        assert!(pair[0].version() > pair[1].version());
        assert_eq!(Schema::exact(pair[1].version()), Some(pair[1]));
    }
    // DFU replaces 4997's first registration and chooses the previous key
    // (4996.1) as the parent of the replacement.
    assert_eq!(
        Schema::exact(4997.into())
            .unwrap()
            .parent()
            .unwrap()
            .version(),
        SchemaVersion::new(4996, 1)
    );
    let blending = upgrade_pipeline(4996, 4997);
    assert_eq!(blending.len(), 2);
    assert_eq!(blending[0].data_fixes, ["BlendingDataFix"]);
    assert_eq!(blending[1].data_fixes, ["AddNewChoices"]);
    assert_eq!(upgrade_pipeline(5016, DATA_VERSION), &[]);
    assert_eq!(PIPELINE.len(), 313);
    assert_eq!(
        PIPELINE
            .iter()
            .map(|entry| entry.data_fixes.len())
            .sum::<usize>(),
        425
    );
    assert_eq!(
        PIPELINE
            .iter()
            .map(|entry| entry.file_fixes.len())
            .sum::<usize>(),
        8
    );
}

#[test]
fn subtype_patch_rewrites_nested_matches() {
    let input = TypeTemplate::And(vec![
        TypeTemplate::Ref("item_name"),
        TypeTemplate::List(Box::new(TypeTemplate::Ref("item_name"))),
        TypeTemplate::Remainder,
    ]);
    assert_eq!(
        patch_sub_type(
            &input,
            &TypeTemplate::Ref("item_name"),
            &TypeTemplate::NamespacedString
        ),
        TypeTemplate::And(vec![
            TypeTemplate::NamespacedString,
            TypeTemplate::List(Box::new(TypeTemplate::NamespacedString)),
            TypeTemplate::Remainder,
        ])
    );
}
