use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::{
    components::{DataComponentGetter, DataComponentMap, NbtValues},
    environment_attributes::{AttributeType, AttributeValue, EnvironmentAttribute, Position},
    nbt::{Compound, Tag, snbt},
    predicates::{
        entity::{EntityFlags, EntityView},
        world::BlockEntityView,
    },
    random::{LegacyRandomSource, RandomSource},
    triggers::loot::{EntityTarget, LootCondition},
};

use super::{
    floats::{ContextFloatProviderTypes, ContextFloatProviders, LevelBasedValue},
    ints::{ContextIntProviderTypes, ContextIntProviders},
    nbt::NbtProviders,
    number::{NumberProvider, ProviderCondition},
    score::ScoreboardNameProviders,
    validation::Validation,
    *,
};

struct Fixture {
    storage: Compound,
    components: DataComponentMap,
    origin: Option<Position>,
}

impl Default for Fixture {
    fn default() -> Self {
        Self {
            storage: snbt::compound("{x:-3.75d,b:[B;-5b],ints:[I;4,9],longs:[L;4294967297L],many:[1,2],nested:[{kind:'a',n:4},{kind:'b',n:7}],\"a.b\":5}").unwrap(),
            components: DataComponentMap::default(),
            origin: Some([1.0, 2.0, 3.0]),
        }
    }
}

impl ProviderContext<LegacyRandomSource> for Fixture {
    fn test_condition(
        &self,
        condition: &ProviderCondition,
        _: &mut Evaluation<'_, LegacyRandomSource, Self>,
    ) -> bool {
        match condition.condition() {
            LootCondition::Weather {
                raining,
                thundering,
            } => {
                raining.is_none_or(|expected| expected)
                    && thundering.is_none_or(|expected| !expected)
            }
            LootCondition::Reference(key) => key == "minecraft:block/fast_cooking",
            _ => false,
        }
    }

    fn storage(&self, id: &str) -> Option<&Compound> {
        (id == "demo:values").then_some(&self.storage)
    }

    fn entity(&self, target: EntityTarget) -> Option<&dyn EntityView> {
        matches!(target, EntityTarget::This).then_some(self)
    }

    fn block_entity(&self) -> Option<&dyn BlockEntityView> {
        Some(self)
    }

    fn score_holder(&self, target: EntityTarget) -> Option<&str> {
        matches!(target, EntityTarget::This).then_some("Player")
    }

    fn score(&self, holder: &str, objective: &str) -> Option<i32> {
        (holder == "Player" && objective == "test").then_some(12)
    }

    fn enchantment_level(&self) -> Option<i32> {
        Some(3)
    }
    fn origin(&self) -> Option<Position> {
        self.origin
    }

    fn attribute(
        &self,
        attribute: &EnvironmentAttribute,
        origin: Option<Position>,
    ) -> AttributeValue {
        assert_eq!(
            origin,
            if attribute.positional {
                self.origin
            } else {
                None
            }
        );
        match attribute.attribute_type {
            AttributeType::Integer => AttributeValue::Integer(42),
            _ => AttributeValue::Float(0.25),
        }
    }
}

impl BlockEntityView for Fixture {
    fn save_with_full_metadata(&self) -> Compound {
        snbt::compound("{id:'minecraft:furnace',x:1,y:2,z:3}").unwrap()
    }

    fn components(&self) -> &dyn DataComponentGetter {
        &self.components
    }
}

impl EntityView for Fixture {
    fn entity_type(&self) -> &str {
        "minecraft:player"
    }
    fn position(&self) -> Position {
        [1.0, 2.0, 3.0]
    }
    fn components(&self) -> &dyn DataComponentGetter {
        &self.components
    }
    fn flags(&self) -> EntityFlags {
        EntityFlags::default()
    }
    fn known_movement(&self) -> Position {
        [0.0; 3]
    }
    fn fall_distance(&self) -> f64 {
        0.0
    }
    fn tick_count(&self) -> i32 {
        0
    }
    fn stepping_on(&self) -> [i32; 3] {
        [1, 1, 3]
    }
    fn movement_affected_by(&self) -> [i32; 3] {
        [1, 1, 3]
    }

    fn save_without_id(&self) -> Compound {
        snbt::compound("{Health:20f}").unwrap()
    }

    fn selected_item_nbt(&self) -> Option<Tag> {
        Some(Tag::Compound(
            snbt::compound("{id:'minecraft:stick'}").unwrap(),
        ))
    }
}

static INTEGER_ATTRIBUTE: EnvironmentAttribute =
    EnvironmentAttribute::new("demo:integer", AttributeType::Integer, || {
        AttributeValue::Integer(7)
    });

fn decode_context() -> DecodeContext<'static, NbtValues> {
    DecodeContext {
        attribute: |key| {
            if key == "demo:integer" {
                Some(&INTEGER_ATTRIBUTE)
            } else {
                crate::environment_attributes::EnvironmentAttributes::get(key)
            }
        },
        ..DecodeContext::new(&NbtValues)
    }
}

fn evaluate<P: NumberProvider>(value: Value) -> Result<P::Output, EvaluationError> {
    let context = Fixture::default();
    let registry = ProviderRegistry::default();
    let mut random = LegacyRandomSource::new(0);
    Holder::<P>::from_json_with(&value, &decode_context())
        .unwrap()
        .evaluate(&mut Evaluation::new(&mut random, &context, &registry))
}

#[test]
fn every_float_type_decodes_encodes_and_evaluates() {
    let yes = json!({"type":"weather_check","raining":true});
    let no = json!({"type":"weather_check","raining":false});
    let mut random = LegacyRandomSource::new(0);
    let uniform = random.next_float() * 4.0 - 1.0;

    let cases = [
        (json!({"type":"constant","value":3.25}), 3.25),
        (json!({"type":"abs","input":-3.25}), 3.25),
        (json!({"type":"avg","inputs":[2,5]}), 3.5),
        (json!({"type":"ceil","input":-2.25}), -2.0),
        (
            json!({"type":"conditional","condition":yes,"on_true":5,"on_false":"demo:unused"}),
            5.0,
        ),
        (json!({"type":"cos","input":0}), 1.0),
        (json!({"type":"sub","left":2,"right":5}), -3.0),
        (
            json!({"type":"enchantment_level","amount":{"type":"linear","base":1,"per_level_above_first":2}}),
            5.0,
        ),
        (
            json!({"type":"environment_attribute","attribute":"visual/sky_light_factor"}),
            0.25,
        ),
        (json!({"type":"floor","input":-2.25}), -3.0),
        (
            json!({"type":"from_int","input":{"type":"add","inputs":[1,2]}}),
            3.0,
        ),
        (json!({"type":"length","inputs":[3,4]}), 5.0),
        (json!({"type":"max","inputs":[-4,2]}), 2.0),
        (json!({"type":"min","inputs":[-4,2]}), -4.0),
        (json!({"type":"mod","left":-5.5,"right":3}), -2.5),
        (json!({"type":"negate","input":-4}), 4.0),
        (
            json!({"type":"number_dispatcher","cases":[
            {"condition":no,"value":"demo:unused"},
            {"condition":yes,"value":7},
            {"condition":yes,"value":"demo:unused"}
        ],"default":"demo:unused"}),
            7.0,
        ),
        (json!({"type":"pow","base":4,"exponent":0.5}), 2.0),
        (json!({"type":"mul","inputs":[-1.5,2,3]}), -9.0),
        (json!({"type":"div","left":7,"right":2}), 3.5),
        (json!({"type":"round","input":-2.5}), -2.0),
        (json!({"type":"sin","input":1.5707964}), 1.0),
        (json!({"type":"sqrt","input":16}), 4.0),
        (
            json!({"type":"storage","storage":"demo:values","path":"x"}),
            -3.75,
        ),
        (json!({"type":"add","inputs":2.5}), 2.5),
        (json!({"type":"truncate","input":-2.75}), -2.0),
        (json!({"type":"uniform","min":-1,"max":3}), uniform),
        (
            json!({"type":"weighted_list","distribution":[{"weight":0,"data":"demo:unused"},{"weight":1,"data":2.5}]}),
            2.5,
        ),
    ];
    let mut types = BTreeSet::new();
    for (value, expected) in cases {
        let provider = ContextFloatProvider::decode(&value, &decode_context()).unwrap();
        assert!(types.insert(provider.provider_type().id()));
        let encoded = provider.to_json().unwrap();
        let decoded = ContextFloatProviders::direct_from_json(&encoded, &NbtValues).unwrap();
        assert_eq!(decoded.provider_type(), provider.provider_type(), "{value}");
        assert_eq!(
            evaluate::<ContextFloatProvider>(encoded).unwrap().to_bits(),
            expected.to_bits(),
            "{value}"
        );
    }
    assert_eq!(
        types,
        ContextFloatProviderTypes::ALL
            .iter()
            .map(|kind| kind.id())
            .collect()
    );
    assert_eq!(evaluate::<ContextFloatProvider>(json!(3.25)).unwrap(), 3.25);
}

#[test]
fn every_int_type_decodes_encodes_and_evaluates() {
    let yes = json!({"type":"weather_check","raining":true});
    let no = json!({"type":"weather_check","raining":false});
    let mut random = LegacyRandomSource::new(0);
    let uniform = random.next_int_inclusive(-3, 3);
    let mut random = LegacyRandomSource::new(0);
    let binomial = (0..6).filter(|_| random.next_float() < 0.5).count() as i32;
    let cases = [
        (json!({"type":"constant","value":6}), 6),
        (json!({"type":"abs","input":-3}), 3),
        (json!({"type":"avg","inputs":[-3,-4]}), -3),
        (json!({"type":"binomial","n":6,"p":0.5}), binomial),
        (
            json!({"type":"conditional","condition":no,"on_true":"demo:unused","on_false":8}),
            8,
        ),
        (json!({"type":"sub","left":2,"right":5}), -3),
        (
            json!({"type":"environment_attribute","attribute":"demo:integer"}),
            42,
        ),
        (json!({"type":"from_float","input":-2.9}), -2),
        (json!({"type":"max","inputs":[-4,2]}), 2),
        (json!({"type":"min","inputs":[-4,2]}), -4),
        (json!({"type":"floor_mod","left":5,"right":-3}), -1),
        (json!({"type":"floor_div","left":5,"right":-3}), -2),
        (json!({"type":"mod","left":-5,"right":3}), -2),
        (json!({"type":"div","left":5,"right":-3}), -1),
        (json!({"type":"negate","input":4}), -4),
        (
            json!({"type":"number_dispatcher","cases":[{"condition":yes,"value":3}]}),
            3,
        ),
        (json!({"type":"pow","base":-2,"exponent":3}), -8),
        (json!({"type":"mul","inputs":[2,3]}), 6),
        (
            json!({"type":"score","target":"this","score":"test","fallback":"demo:unused"}),
            12,
        ),
        (
            json!({"type":"storage","storage":"demo:values","path":"x"}),
            -3,
        ),
        (json!({"type":"add","inputs":2}), 2),
        (json!({"type":"uniform","min":-3,"max":3}), uniform),
        (
            json!({"type":"weighted_list","distribution":[{"weight":0,"data":"demo:unused"},{"weight":3,"data":2}]}),
            2,
        ),
    ];
    let mut types = BTreeSet::new();
    for (value, expected) in cases {
        let provider = ContextIntProvider::decode(&value, &decode_context()).unwrap();
        assert!(types.insert(provider.provider_type().id()));
        let encoded = provider.to_json().unwrap();
        let decoded = ContextIntProvider::decode(&encoded, &decode_context()).unwrap();
        assert_eq!(decoded.provider_type(), provider.provider_type(), "{value}");
        assert_eq!(
            evaluate::<ContextIntProvider>(encoded).unwrap(),
            expected,
            "{value}"
        );
    }
    assert_eq!(
        types,
        ContextIntProviderTypes::ALL
            .iter()
            .map(|kind| kind.id())
            .collect()
    );
    assert_eq!(evaluate::<ContextIntProvider>(json!(-3.75)).unwrap(), -3);
    assert_eq!(
        evaluate::<ContextIntProvider>(json!(4_294_967_297i64)).unwrap(),
        1
    );
    assert_eq!(
        evaluate::<ContextIntProvider>(serde_json::from_str("42949672979999e-4").unwrap()).unwrap(),
        1
    );
}

#[test]
fn integer_overflow_and_division_follow_each_java_operator() {
    use EvaluationError::*;
    for kind in ["div", "mod", "floor_div", "floor_mod"] {
        assert_eq!(
            evaluate::<ContextIntProvider>(json!({"type":kind,"left":1,"right":0})),
            Err(DivisionByZero)
        );
    }
    for (kind, expected) in [
        ("div", Ok(i32::MIN)),
        ("floor_div", Err(Overflow)),
        ("mod", Ok(0)),
        ("floor_mod", Ok(0)),
    ] {
        assert_eq!(
            evaluate::<ContextIntProvider>(json!({"type":kind,"left":i32::MIN,"right":-1})),
            expected
        );
    }
    for (value, error) in [
        (json!({"type":"abs","input":i32::MIN}), Overflow),
        (json!({"type":"negate","input":i32::MIN}), Overflow),
        (json!({"type":"sub","left":i32::MIN,"right":1}), Overflow),
        (json!({"type":"add","inputs":[i32::MAX,1]}), Overflow),
        (json!({"type":"mul","inputs":[i32::MIN,2]}), Overflow),
        (json!({"type":"avg","inputs":[]}), DivisionByZero),
        (json!({"type":"pow","base":0,"exponent":0}), InvalidPower),
        (json!({"type":"pow","base":2,"exponent":-1}), InvalidPower),
        (json!({"type":"pow","base":2,"exponent":31}), Overflow),
        (json!({"type":"from_float","input":2147483648.0}), Overflow),
        (
            json!({"type":"from_float","input":{"type":"sqrt","input":-1}}),
            NonFinite,
        ),
        (
            json!({"type":"binomial","n":0,"p":{"type":"div","left":1,"right":0}}),
            NonFinite,
        ),
        (
            json!({"type":"uniform","min":i32::MIN,"max":i32::MAX}),
            InvalidRandomBound(0),
        ),
    ] {
        assert_eq!(
            evaluate::<ContextIntProvider>(value.clone()),
            Err(error),
            "{value}"
        );
    }
    for (value, result) in [
        (json!({"type":"pow","base":-2,"exponent":31}), i32::MIN),
        (json!({"type":"mul","inputs":[i32::MIN,i32::MIN,4,5]}), 0),
        (json!({"type":"add","inputs":[i32::MAX,1,-1]}), i32::MAX),
        (json!({"type":"avg","inputs":[i32::MAX,i32::MAX]}), i32::MAX),
        (json!({"type":"floor_div","left":-5,"right":3}), -2),
        (json!({"type":"floor_mod","left":-5,"right":3}), 1),
        (json!({"type":"floor_mod","left":5,"right":-3}), -1),
    ] {
        assert_eq!(
            evaluate::<ContextIntProvider>(value.clone()),
            Ok(result),
            "{value}"
        );
    }
    let fixture = Fixture::default();
    let registry = ProviderRegistry::default();
    let mut random = LegacyRandomSource::new(0);
    let holder =
        ContextIntProviders::from_json(&json!({"type":"div","left":1,"right":0}), &NbtValues)
            .unwrap();
    assert_eq!(
        holder.get(&mut Evaluation::new(&mut random, &fixture, &registry)),
        Ok(0)
    );
}

#[test]
fn float_nonfinite_results_and_signed_zero_are_preserved_until_checked() {
    use EvaluationError::NonFinite;
    let fixture = Fixture::default();
    let registry = ProviderRegistry::default();
    let mut random = LegacyRandomSource::new(0);
    let mut eval = Evaluation::new(&mut random, &fixture, &registry);
    for value in [
        json!({"type":"div","left":0,"right":0}),
        json!({"type":"mod","left":"demo:unreachable","right":0}),
        json!({"type":"sqrt","input":-1}),
        json!({"type":"avg","inputs":[]}),
        json!({"type":"pow","base":-0.0,"exponent":0}),
        json!({"type":"max","inputs":[1,{"type":"sqrt","input":-1},5]}),
        json!({"type":"min","inputs":[1,{"type":"sqrt","input":-1},5]}),
        json!({"type":"pow","base":1,"exponent":{"type":"div","left":1,"right":0}}),
    ] {
        let provider = ContextFloatProviders::direct_from_json(&value, &NbtValues).unwrap();
        assert!(provider.evaluate(&mut eval).unwrap().is_nan(), "{value}");
        assert_eq!(provider.get_float_or_throw(&mut eval), Err(NonFinite));
        assert_eq!(provider.get_float(&mut eval), Ok(0.0));
    }
    for (value, expected) in [
        (json!({"type":"div","left":7,"right":0}), f32::INFINITY),
        (
            json!({"type":"ceil","input":{"type":"div","left":1,"right":0}}),
            i32::MAX as f32,
        ),
        (
            json!({"type":"ceil","input":{"type":"sqrt","input":-1}}),
            0.0,
        ),
        (json!({"type":"round","input":0.49999997}), 0.0),
        (json!({"type":"min","inputs":[-0.0,0.0]}), -0.0),
        (json!({"type":"max","inputs":[-0.0,0.0]}), 0.0),
        (json!({"type":"truncate","input":-0.75}), -0.0),
        (json!({"type":"sin","input":-0.00001}), 0.0),
    ] {
        assert_eq!(
            evaluate::<ContextFloatProvider>(value.clone())
                .unwrap()
                .to_bits(),
            expected.to_bits(),
            "{value}"
        );
    }
}

#[test]
fn codecs_validate_weights_attributes_defaults_and_dispatch() {
    for value in [
        json!({"type":"weighted_list","distribution":[{"weight":0,"data":5}]}),
        json!({"type":"weighted_list","distribution":[{"weight":-1,"data":5}]}),
        json!({"type":"weighted_list","distribution":[{"weight":i32::MAX,"data":5},{"weight":1,"data":5}]}),
        json!({"type":"weighted_list","distribution":[{"weight":1,"value":5}]}),
        json!({"type":"weighted_list","distribution":[]}),
        json!({"type":"environment_attribute","attribute":"gameplay/can_start_raid"}),
        json!({"type":"difference","left":5,"right":1}),
    ] {
        assert!(
            ContextFloatProviders::direct_from_json(&value, &NbtValues).is_err(),
            "{value}"
        );
        assert!(
            ContextIntProviders::direct_from_json(&value, &NbtValues).is_err(),
            "{value}"
        );
    }
    let value = json!({"type":"environment_attribute","attribute":"gameplay/sky_light_level"});
    assert!(ContextIntProviders::direct_from_json(&value, &NbtValues).is_err());
    let value = json!({"type":"environment_attribute","attribute":"visual/sky_light_factor"});
    let fixture = Fixture {
        origin: None,
        ..Fixture::default()
    };
    let registry = ProviderRegistry::default();
    let mut random = LegacyRandomSource::new(0);
    let provider = ContextFloatProviders::direct_from_json(&value, &NbtValues).unwrap();
    assert_eq!(
        provider.get_float(&mut Evaluation::new(&mut random, &fixture, &registry)),
        Ok(1.0)
    );
    let mut validation = Validation::new(&registry);
    validation.allowed_parameters = Some(&[]);
    assert!(provider.validate(&mut validation).is_err());
    let value = json!({"type":"number_dispatcher","cases":[],"default":null});
    let provider = ContextIntProviders::direct_from_json(&value, &NbtValues).unwrap();
    assert_eq!(
        provider.to_json().unwrap(),
        json!({"type":"minecraft:number_dispatcher","cases":[]})
    );
    assert_eq!(evaluate::<ContextIntProvider>(value), Ok(0));
    let value = json!({"type":"conditional","condition":{"type":"weather_check","raining":false},"on_true":5});
    assert_eq!(evaluate::<ContextFloatProvider>(value), Ok(0.0));
    let value = json!({"type":"score","target":"attacker","score":"test","fallback":4});
    assert_eq!(evaluate::<ContextIntProvider>(value), Ok(4));
    let value = json!({"type":"score","target":{"type":"fixed","name":"Player"},"score":"missing"});
    assert_eq!(evaluate::<ContextIntProvider>(value), Ok(0));
}

#[test]
fn storage_paths_require_one_numeric_result_and_use_boxed_java_number_conversions() {
    for (path, expected) in [
        ("x", -3),
        ("b[]", -5),
        ("ints[-1]", 9),
        ("longs[0]", 1),
        ("nested[{kind:'b'}].n", 7),
        ("{x:-3.75d}.x", -3),
        ("\"a.b\"", 5),
        ("x trailing", -3),
        ("x.", -3),
        ("many[]", 99),
        ("nested[0]", 99),
        ("missing", 99),
        ("", 99),
    ] {
        assert_eq!(
            evaluate::<ContextIntProvider>(
                json!({"type":"storage","storage":"demo:values","path":path,"fallback":99})
            ),
            Ok(expected),
            "{path}"
        );
    }
    for path in ["x[", "x[+1]", "x..y", "x{}{}", "\"unterminated"] {
        let value = json!({"type":"storage","storage":"demo:values","path":path});
        assert!(
            ContextIntProviders::direct_from_json(&value, &NbtValues).is_err(),
            "{path}"
        );
    }
    let value = json!({"type":"storage","storage":"demo:values","path":"x trailing","fallback":0});
    let int = ContextIntProviders::direct_from_json(&value, &NbtValues).unwrap();
    assert_eq!(
        int.to_json().unwrap(),
        json!({"type":"minecraft:storage","storage":"demo:values","path":"x"})
    );
}

#[test]
fn nbt_and_score_provider_shorthand_and_typed_dispatch() {
    let fixture = Fixture::default();
    let nbt = |value| NbtProviders::from_json(&value).unwrap();
    let score = |value| ScoreboardNameProviders::from_json(&value).unwrap();

    let entity = nbt(json!({"type":"minecraft:context","target":"this"}));
    assert_eq!(entity.to_json(), json!("this"));
    assert_eq!(entity.referenced_context_param(), Some("this_entity"));
    assert_eq!(
        entity.get(&fixture),
        Some(Tag::Compound(
            snbt::compound("{Health:20f,SelectedItem:{id:'minecraft:stick'}}").unwrap()
        ))
    );
    assert_eq!(
        nbt(json!("block_entity")).get(&fixture),
        Some(Tag::Compound(fixture.save_with_full_metadata()))
    );
    assert_eq!(nbt(json!("attacking_player")).get(&fixture), None);
    let storage = nbt(json!({"type":"storage","source":"demo:values"}));
    assert_eq!(
        storage.to_json(),
        json!({"type":"minecraft:storage","source":"demo:values"})
    );
    assert_eq!(
        storage.get(&fixture),
        Some(Tag::Compound(fixture.storage.clone()))
    );
    assert_eq!(
        nbt(json!({"type":"storage","source":"missing"})).get(&fixture),
        Some(Tag::Compound(Compound::default()))
    );
    assert!(NbtProviders::from_json(&json!({"type":"storage","storage":"demo:values"})).is_err());

    let named = score(json!({"type":"fixed","name":"Player"}));
    assert_eq!(named.get(&fixture), Some("Player"));
    assert_eq!(
        named.to_json(),
        json!({"type":"minecraft:fixed","name":"Player"})
    );
    let contextual = score(json!({"type":"context","target":"this"}));
    assert_eq!(contextual.to_json(), json!("this"));
    assert_eq!(contextual.get(&fixture), Some("Player"));
    assert_eq!(score(json!("target_entity")).get(&fixture), None);
    assert_eq!(
        score(json!("direct_attacker")).referenced_context_param(),
        Some("direct_attacking_entity")
    );
    assert!(ScoreboardNameProviders::from_json(&json!("block_entity")).is_err());
    assert!(
        ScoreboardNameProviders::from_json(
            &json!({"type":"context","target":{"type":"context","target":"this"}})
        )
        .is_err()
    );
}

#[test]
fn holder_resolution_tags_and_cross_type_cycles() {
    let mut registry = ProviderRegistry::default();
    let int = |value| ContextIntProviders::direct_from_json(&value, &NbtValues).unwrap();
    let float = |value| ContextFloatProviders::direct_from_json(&value, &NbtValues).unwrap();

    registry.ints.insert(
        "minecraft:a".into(),
        int(json!({"type":"from_float","input":"demo:b"})),
    );
    registry.floats.insert(
        "demo:b".into(),
        float(json!({"type":"from_int","input":"a"})),
    );
    registry.ints.insert("demo:ok".into(), int(json!(3)));
    registry.ints.insert(
        "demo:c".into(),
        int(json!({"type":"add","inputs":"#demo:loop"})),
    );
    registry.int_tags.insert(
        "demo:numbers".into(),
        vec!["demo:ok".into(), "demo:ok".into()],
    );
    registry
        .int_tags
        .insert("demo:loop".into(), vec!["demo:c".into()]);
    let reference = |value| ContextIntProviders::from_json(&value, &NbtValues).unwrap();

    let fixture = Fixture::default();
    let mut random = LegacyRandomSource::new(0);
    let mut eval = Evaluation::new(&mut random, &fixture, &registry);
    let mut validation = Validation::new(&registry);
    for key in ["a", "demo:c"] {
        let reference = reference(json!(key));
        assert!(matches!(
            reference.evaluate(&mut eval),
            Err(EvaluationError::RecursiveReference { .. })
        ));
        assert!(
            reference
                .validate(&mut validation)
                .unwrap_err()
                .to_string()
                .contains("recursive")
        );
    }
    let sum = int(json!({"type":"add","inputs":"#demo:numbers"}));
    assert_eq!(sum.to_json().unwrap()["inputs"], json!("#demo:numbers"));
    assert_eq!(sum.get_int(&mut eval), Ok(6));
    assert!(sum.validate(&mut validation).is_ok());
    assert!(
        int(json!({"type":"mul","inputs":[]}))
            .validate(&mut validation)
            .is_err()
    );
    assert_eq!(reference(json!("demo:ok")).get(&mut eval), Ok(3));
    assert_eq!(
        reference(json!("a")).to_json().unwrap(),
        json!("minecraft:a")
    );
    assert!(ContextIntProviders::direct_from_json(&json!("demo:ok"), &NbtValues).is_err());
    assert!(matches!(
        reference(json!("demo:absent")).evaluate(&mut eval),
        Err(EvaluationError::MissingReference { .. })
    ));
}

#[test]
fn resolvable_numbers_wire_and_vanilla_registration() {
    let fixture = Fixture::default();
    let registry = ProviderRegistry::vanilla();
    let mut random = LegacyRandomSource::new(0);
    let mut eval = Evaluation::new(&mut random, &fixture, &registry);

    let value = ResolvableInt::from_json(&json!("cooking/time_wool_carpets")).unwrap();
    assert_eq!(value.get(&mut eval, 100), Ok(33));
    let speed = ResolvableFloat::from_json(&json!("cooking/speed_default")).unwrap();
    assert_eq!(speed.get(&mut eval, 7.25), Ok(2.0));
    let uses = ResolvableInt::from_json(&json!("brewing/uses_default")).unwrap();
    assert_eq!(uses.get(&mut eval, 100), Ok(20));
    let missing = ResolvableFloat::from_json(&json!("demo:missing")).unwrap();
    assert_eq!(missing.get(&mut eval, 7.25), Ok(7.25));
    assert!(ResolvableInt::from_json(&json!({"type":"constant","value":3})).is_err());

    let mut bytes = Vec::new();
    speed.write(&mut bytes);
    let mut wire = bytes.as_slice();
    assert_eq!(
        ResolvableFloat::read(&mut wire).unwrap().to_json().unwrap(),
        json!("minecraft:cooking/speed_default")
    );
    assert!(wire.is_empty());
    let mut bytes = Vec::new();
    ResolvableInt::from_json(&json!(-2))
        .unwrap()
        .write(&mut bytes);
    ResolvableFloat::from_json(&json!(1.5))
        .unwrap()
        .write(&mut bytes);
    assert_eq!(bytes, [1, 255, 255, 255, 254, 1, 63, 192, 0, 0]);
    let mut wire = bytes.as_slice();
    assert_eq!(
        ResolvableInt::read(&mut wire).unwrap().get(&mut eval, 0),
        Ok(-2)
    );
    assert_eq!(
        ResolvableFloat::read(&mut wire)
            .unwrap()
            .get(&mut eval, 0.0),
        Ok(1.5)
    );
    assert!(wire.is_empty());
}

#[test]
fn enchantment_level_based_value_codecs() {
    for (value, expected) in [
        (json!(1.25), 1.25),
        (
            json!({"type":"linear","base":5,"per_level_above_first":2}),
            9.0,
        ),
        (json!({"type":"levels_squared","added":3}), 12.0),
        (
            json!({"type":"fraction","numerator":9,"denominator":2}),
            4.5,
        ),
        (
            json!({"type":"fraction","numerator":9,"denominator":0}),
            0.0,
        ),
        (json!({"type":"exponent","base":2,"power":3}), 8.0),
        (json!({"type":"clamped","value":9,"min":1,"max":3}), 3.0),
        (json!({"type":"lookup","values":[1,3,5],"fallback":7}), 5.0),
        (json!({"type":"lookup","values":[1,3],"fallback":7}), 7.0),
    ] {
        let value = LevelBasedValue::from_json(&value).unwrap();
        let encoded = value.to_json().unwrap();
        assert_eq!(
            LevelBasedValue::from_json(&encoded).unwrap().calculate(3),
            Ok(expected)
        );
    }
    assert!(LevelBasedValue::from_json(&json!({"type":"constant","value":3})).is_err());
    assert!(
        LevelBasedValue::from_json(&json!({"type":"clamped","value":9,"min":1,"max":1})).is_err()
    );
}

#[test]
fn distributions_consume_random_in_canvas_order() {
    let fixture = Fixture::default();
    let registry = ProviderRegistry::default();
    let mut expected = LegacyRandomSource::new(17);
    let mut actual = expected.clone();
    let mut eval = Evaluation::new(&mut actual, &fixture, &registry);

    let left = json!({"type":"uniform","min":100,"max":200});
    let modulus = json!({"type":"mod","left":left,"right":0});
    let provider = ContextFloatProviders::direct_from_json(&modulus, &NbtValues).unwrap();
    assert!(provider.evaluate(&mut eval).unwrap().is_nan());
    assert_eq!(eval.random.state(), expected.state());

    let reversed = json!({"type":"uniform","min":5,"max":2});
    let provider = ContextIntProviders::direct_from_json(&reversed, &NbtValues).unwrap();
    assert_eq!(provider.get_int(&mut eval), Ok(5));
    assert_eq!(eval.random.state(), expected.state());

    let compact = json!({"type":"weighted_list","distribution":[
        {"weight":70,"data":{"type":"uniform","min":10,"max":20}},
        {"weight":30,"data":8}
    ]});
    let provider = ContextIntProviders::direct_from_json(&compact, &NbtValues).unwrap();
    for _ in 0..16 {
        let value = if expected.next_bounded(100) < 70 {
            expected.next_int_inclusive(10, 20)
        } else {
            8
        };
        assert_eq!(provider.get_int(&mut eval), Ok(value));
        assert_eq!(eval.random.state(), expected.state());
    }

    let binomial = json!({"type":"binomial","n":3,"p":2});
    let provider = ContextIntProviders::direct_from_json(&binomial, &NbtValues).unwrap();
    assert_eq!(provider.get_int(&mut eval), Ok(3));
    for _ in 0..3 {
        expected.next_float();
    }
    assert_eq!(eval.random.state(), expected.state());
}
