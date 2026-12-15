use super::{
    LootContextParamSets as Sets, LootParams, LootRegistry, LootStack, LootTable, LootWorld,
    entries::{ComposableEntryContainer, LootPoolEntryContainer},
    functions::{ListOperation, LootItemFunction},
    manipulators::ContainerComponentManipulators as Containers,
    params::{LootContextParams as Key, LootParam},
    validation::{LootDataType, ValidationContextSource},
};
use crate::{
    chat::ComponentSerialization,
    components::{DataComponentMap, NbtValues, predicates::EmptyContext},
    nbt::{Compound, Tag, snbt},
    predicates::{
        entity::EntityContext,
        world::{BlockEntityView, BlockPos, Position, PropertyDomain, StateKind, WorldView},
    },
    random::LegacyRandomSource,
    registry::BlockState,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

struct World {
    state: BlockState,
    storage: Compound,
    prototypes: BTreeMap<String, DataComponentMap>,
}

impl Default for World {
    fn default() -> Self {
        Self {
            state: BlockState { name: "minecraft:oak_log".into(), properties: vec![("axis".into(), "x".into())] },
            storage: snbt::compound(r#"{items:[{name:"oak",count:2},{name:"birch",count:4}],details:{from_storage:1b}}"#).unwrap(),
            prototypes: BTreeMap::new(),
        }
    }
}

impl LootWorld for World {
    fn entity_context(&self, origin: Option<Position>) -> EntityContext<'_> {
        EntityContext {
            world: self,
            components: &EmptyContext,
            origin,
        }
    }

    fn storage(&self, id: &str) -> Option<&Compound> {
        (id == "test:storage").then_some(&self.storage)
    }
    fn item_components(&self, id: &str) -> DataComponentMap {
        self.prototypes.get(id).cloned().unwrap_or_default()
    }
    fn smelt(&self, item: &LootStack) -> Option<LootStack> {
        (item.id == "minecraft:raw_iron").then(|| LootStack::new("minecraft:iron_ingot", 2))
    }
}

impl WorldView for World {
    fn advancement_dimension(&self) -> &str {
        "minecraft:overworld"
    }
    fn is_loaded(&self, _: BlockPos) -> bool {
        true
    }
    fn block_state(&self, _: BlockPos) -> &BlockState {
        &self.state
    }
    fn fluid_state(&self, _: BlockPos) -> &BlockState {
        &self.state
    }
    fn block_entity(&self, _: BlockPos) -> Option<&dyn BlockEntityView> {
        None
    }
    fn biome(&self, _: BlockPos) -> &str {
        "minecraft:plains"
    }
    fn has_structure_piece(
        &self,
        _: BlockPos,
        _: &crate::components::predicates::HolderSet,
    ) -> bool {
        false
    }
    fn is_smokey(&self, _: BlockPos) -> bool {
        false
    }
    fn raw_brightness(&self, _: BlockPos) -> i32 {
        15
    }
    fn can_see_sky(&self, _: BlockPos) -> bool {
        true
    }
    fn property_domain(&self, _: StateKind, _: &BlockState, _: &str) -> Option<PropertyDomain<'_>> {
        None
    }
}

fn entry(value: Value) -> LootPoolEntryContainer {
    LootPoolEntryContainer::from_json(&value, &NbtValues).unwrap()
}

fn table(value: Value) -> LootTable {
    LootTable::from_json(&value, &NbtValues).unwrap()
}

fn function(value: Value) -> LootItemFunction {
    LootItemFunction::from_json(&value, &NbtValues).unwrap()
}

fn one_entry(entry: Value) -> LootTable {
    table(json!({"type":"minecraft:empty","pools":[{"rolls":1,"entries":[entry]}]}))
}

fn names(stacks: &[LootStack]) -> Vec<&str> {
    stacks.iter().map(|stack| stack.id.as_str()).collect()
}

#[test]
fn parameter_sets_match_canvas() {
    assert_eq!(Sets::VALUES.len(), 31);
    assert_eq!(Sets::ALL_PARAMS.required.len(), 16);
    for set in Sets::VALUES {
        assert_eq!(Sets::get(set.id).unwrap(), *set);
        assert!(set.required.iter().all(|key| !set.optional.contains(key)));
        assert!(
            set.required
                .iter()
                .chain(set.optional)
                .all(|key| Sets::ALL_PARAMS.allows(*key))
        );
        assert!(set.validate(set.required.iter().copied()).is_ok());
        for missing in set.required {
            assert!(
                set.validate(
                    set.required
                        .iter()
                        .copied()
                        .filter(|value| value != missing)
                )
                .is_err()
            );
        }
        assert!(
            set.validate(set.required.iter().chain(set.optional).copied())
                .is_ok()
        );
    }
    assert!(Sets::EMPTY.validate([Key::Origin]).is_err());
    assert!(Sets::get("minecraft:unknown").is_err());
    assert!(Sets::get("custom:chest").is_err());
    assert_eq!(
        Sets::get("command_compute_entity").unwrap().required,
        &[Key::Origin, Key::TargetEntity]
    );
    assert_eq!(
        Sets::BLOCK_INTERACT.optional,
        &[Key::BlockEntity, Key::InteractingEntity, Key::Tool]
    );
}

#[test]
fn list_operations_follow_section_and_size_rules() {
    for (definition, expected) in [
        (json!({"mode":"replace_all"}), vec![4, 5]),
        (
            json!({"mode":"replace_section","offset":1,"size":1}),
            vec![1, 4, 5, 3],
        ),
        (json!({"mode":"replace_section","offset":1}), vec![1, 4, 5]),
        (json!({"mode":"insert","offset":1}), vec![1, 4, 5, 2, 3]),
        (json!({"mode":"append"}), vec![1, 2, 3, 4, 5]),
        (json!({"mode":"insert","offset":4}), vec![1, 2, 3]),
    ] {
        assert_eq!(
            ListOperation::from_json(&definition, 5)
                .unwrap()
                .apply(&[1, 2, 3], &[4, 5], 5),
            expected
        );
    }
    assert_eq!(ListOperation::Append.apply(&[1, 2], &[3], 2), [1, 2]);
    assert_eq!(ListOperation::ReplaceAll.apply(&[1], &[2, 3], 1), [2, 3]);
    assert!(ListOperation::from_json(&json!({"mode":"replace_section","size":6}), 5).is_err());
    assert!(ListOperation::from_json(&json!({"mode":"insert","offset":-1}), 5).is_err());
}

#[test]
fn container_component_manipulators_keep_each_layout() {
    let world = World::default();
    let contents = vec![
        LootStack::new("minecraft:apple", 5),
        LootStack::new("minecraft:air", 0),
        LootStack::new("minecraft:stick", 4),
    ];
    for &component in Containers::ALL {
        let mut stack = LootStack::new("minecraft:chest", 1);
        component
            .modify_items(&mut stack, &world, |_| {
                panic!("missing component should not call modifier")
            })
            .unwrap();
        assert!(stack.components.is_empty());
        component
            .set_contents(&mut stack, contents.clone(), &world)
            .unwrap();
        let slots = component.slots(&stack, &world).unwrap();
        let expected: &[&str] = match component {
            Containers::CONTAINER => &["minecraft:apple", "minecraft:air", "minecraft:stick"],
            Containers::BUNDLE_CONTENTS => &["minecraft:stick", "minecraft:apple"],
            _ => &["minecraft:apple", "minecraft:stick"],
        };
        assert_eq!(names(&slots), expected);
        component
            .modify_items(&mut stack, &world, |mut item| {
                item.count += 1;
                Ok(item)
            })
            .unwrap();
        let slots = component.slots(&stack, &world).unwrap();
        assert_eq!(slots.iter().map(|item| item.count).sum::<i32>(), 11);
    }
    let mut container = LootStack::new("minecraft:chest", 1);
    let filled = Containers::CONTAINER
        .replace_slot_items(
            &mut container,
            &world,
            contents.clone(),
            LootStack::is_empty,
        )
        .unwrap();
    assert_eq!(filled, 3);
    assert_eq!(Containers::CONTAINER.size(&container, &world).unwrap(), 3);
    Containers::CONTAINER
        .modify_slots(&mut container, &world, LootStack::is_empty, |_| {
            Ok(LootStack::new("minecraft:diamond", 1))
        })
        .unwrap();
    assert_eq!(
        names(&Containers::CONTAINER.slots(&container, &world).unwrap()),
        ["minecraft:apple", "minecraft:diamond", "minecraft:stick"]
    );
    let mut stack = LootStack::new("minecraft:bundle", 1);
    Containers::BUNDLE_CONTENTS
        .set_contents(
            &mut stack,
            vec![
                LootStack::new("minecraft:apple", 63),
                LootStack::new("minecraft:stick", 3),
            ],
            &world,
        )
        .unwrap();
    assert_eq!(
        Containers::BUNDLE_CONTENTS.slots(&stack, &world).unwrap()[0].count,
        1
    );
}

#[test]
fn all_entry_kinds_and_composition() {
    let world = World::default();
    let mut registry = LootRegistry::vanilla().unwrap();
    registry
        .tags
        .entry("minecraft:item".into())
        .or_default()
        .insert(
            "test:fruit".into(),
            vec!["minecraft:apple".into(), "minecraft:melon_slice".into()],
        );
    registry.tables.insert(
        "test:leaf".into(),
        one_entry(json!({"type":"item","name":"diamond"})),
    );
    let container = [
        LootStack::new("minecraft:emerald", 2),
        LootStack::new("minecraft:air", 0),
    ];
    let params = LootParams::builder(&world, &registry)
        .with(LootParam::BlockEntity(&TestBlockEntity))
        .with(LootParam::BlockState(&world.state))
        .with(LootParam::Origin([0.0; 3]))
        .with(LootParam::Container(&container))
        .with_dynamic_drop(
            "test:dynamic",
            Box::new(|out| out.push(LootStack::new("minecraft:gold_ingot", 3))),
        )
        .unwrap()
        .build(Sets::CONTAINER_PROCESS)
        .unwrap();
    let item = json!({"type":"item","name":"stick"});
    let fail =
        json!({"type":"item","name":"book","condition":{"type":"random_chance","chance":0.0}});
    for (data, success, expected) in [
        (item.clone(), true, vec!["minecraft:stick"]),
        (json!({"type":"empty"}), true, vec![]),
        (
            json!({"type":"tag","items":"#test:fruit","expand":false}),
            true,
            vec!["minecraft:apple", "minecraft:melon_slice"],
        ),
        (
            json!({"type":"tag","items":"#test:fruit","expand":true}),
            true,
            vec!["minecraft:apple", "minecraft:melon_slice"],
        ),
        (
            json!({"type":"dynamic","name":"test:dynamic"}),
            true,
            vec!["minecraft:gold_ingot"],
        ),
        (
            json!({"type":"loot_table","value":"test:leaf","expand":true}),
            true,
            vec!["minecraft:diamond"],
        ),
        (
            json!({"type":"slots","slot_source":{"type":"slot_range","slots":"container.*"}}),
            true,
            vec!["minecraft:emerald"],
        ),
        (
            json!({"type":"alternatives","children":[fail,item,{"type":"item","name":"carrot"}]}),
            true,
            vec!["minecraft:stick"],
        ),
        (
            json!({"type":"group","children":[item,fail,{"type":"item","name":"carrot"}]}),
            true,
            vec!["minecraft:stick", "minecraft:carrot"],
        ),
        (json!({"type":"group","children":[fail]}), false, vec![]),
        (
            json!({"type":"sequence","children":[item,fail,{"type":"item","name":"carrot"}]}),
            false,
            vec!["minecraft:stick"],
        ),
        (json!({"type":"sequence"}), true, vec![]),
    ] {
        let (matched, stacks) = entry(data)
            .collect(&params, &mut LegacyRandomSource::new(7))
            .unwrap();
        assert_eq!((matched, names(&stacks)), (success, expected));
    }
}

struct TestBlockEntity;
impl BlockEntityView for TestBlockEntity {
    fn save_with_full_metadata(&self) -> Compound {
        Compound::new()
    }
    fn components(&self) -> &dyn crate::components::DataComponentGetter {
        static MAP: std::sync::OnceLock<DataComponentMap> = std::sync::OnceLock::new();
        MAP.get_or_init(DataComponentMap::default)
    }
}

#[test]
fn cycle_guard_retains_other_drops_and_validation_paths() {
    let world = World::default();
    let mut registry = LootRegistry::default();
    registry.tables.insert(
        "test:a".into(),
        one_entry(json!({
            "type":"loot_table",
            "value":["test:b","test:b"]
        })),
    );
    registry.tables.insert("test:b".into(), one_entry(json!({
        "type":"group","children":[{"type":"loot_table","value":"test:a"},{"type":"item","name":"stick"}]
    })));
    let params = LootParams::builder(&world, &registry)
        .build(Sets::EMPTY)
        .unwrap();
    let stacks = registry
        .generate("test:a", &params, &mut LegacyRandomSource::new(7))
        .unwrap();
    assert_eq!(names(&stacks), ["minecraft:stick", "minecraft:stick"]);
    let direct = registry.tables["test:a"]
        .generate(&params, &mut LegacyRandomSource::new(7))
        .unwrap();
    assert_eq!(direct, stacks);
    let problems = LootDataType::Table.run_validation(
        &ValidationContextSource {
            registry: &registry,
        },
        "test:a",
    );
    assert!(
        problems
            .iter()
            .any(|problem| problem.message.contains("recursive")
                && problem.path.contains("children"))
    );
}

#[test]
fn function_pipeline_applies_conditions_components_and_copy_operations() {
    let mut world = World::default();
    let mut prototype = DataComponentMap::builder();
    prototype.set("minecraft:max_damage", Some(Tag::Int(100)));
    prototype.set("minecraft:damage", Some(Tag::Int(10)));
    world
        .prototypes
        .insert("minecraft:iron_sword".into(), prototype.build().unwrap());
    let registry = LootRegistry::vanilla().unwrap();
    let params = LootParams::builder(&world, &registry)
        .with(LootParam::BlockState(&world.state))
        .with(LootParam::Origin([0.0; 3]))
        .with(LootParam::Tool(crate::predicates::item::ItemView::empty()))
        .build(Sets::BLOCK)
        .unwrap();
    let data = json!([
        {"type":"set_count","count":73},
        {"type":"limit_count","limit":{"max":12}},
        {"type":"set_damage","damage":0.25},
        {"type":"set_enchantments","enchantments":{"sharpness":3}},
        {"type":"set_custom_data","tag":"{label:\"keep\",nested:{original:2}}"},
        {"type":"copy_custom_data","source":{"type":"storage","source":"test:storage"},"ops":[
            {"op":"replace","source":"items[-1].name","target":"last"},
            {"op":"append","source":"items[].count","target":"counts"},
            {"op":"merge","source":"details","target":"nested"}
        ]},
        {"type":"copy_state","block":"oak_log","properties":["axis","unknown"]},
        {"type":"set_lore","mode":"append","lore":[{"text":"Test"}]},
        {"type":"set_components","components":{"minecraft:repair_cost":2}},
        {"type":"set_ominous_bottle_amplifier","amplifier":10},
        {"type":"discard","condition":{"type":"random_chance","chance":0.0}}
    ]);
    let result = function(data)
        .apply(
            LootStack::new("minecraft:iron_sword", 1),
            &params,
            &mut LegacyRandomSource::new(99),
        )
        .unwrap();
    assert_eq!(result.count, 12);
    let get = |key| result.components.entry(key).and_then(|entry| entry.value());
    assert_eq!(get("minecraft:damage"), Some(&Tag::Int(75)));
    assert_eq!(get("minecraft:repair_cost"), Some(&Tag::Int(2)));
    assert_eq!(
        get("minecraft:ominous_bottle_amplifier"),
        Some(&Tag::Int(4))
    );
    assert_eq!(
        get("minecraft:custom_data"),
        Some(&Tag::Compound(
            snbt::compound(
                r#"{label:"keep",nested:{original:2,from_storage:1b},last:"birch",counts:[2,4]}"#
            )
            .unwrap()
        ))
    );
    assert_eq!(
        get("minecraft:block_state"),
        Some(&Tag::Compound(snbt::compound(r#"{axis:"x"}"#).unwrap()))
    );
    let Some(Tag::List(lore)) = get("minecraft:lore") else {
        panic!("missing lore");
    };
    assert_eq!(
        ComponentSerialization::from_nbt(&lore[0])
            .unwrap()
            .get_string(),
        "Test"
    );
}

#[test]
fn container_contents_and_smelt_functions() {
    let world = World::default();
    let registry = LootRegistry::default();
    let params = LootParams::builder(&world, &registry)
        .build(Sets::EMPTY)
        .unwrap();
    let functions = function(json!([
        {"type":"set_contents","component":"container","entries":[{"type":"item","name":"raw_iron","modifier":{"type":"set_count","count":4}}]},
        {"type":"modify_contents","component":"container","modifier":{"type":"furnace_smelt"}}
    ]));
    let result = functions
        .apply(
            LootStack::new("minecraft:chest", 1),
            &params,
            &mut LegacyRandomSource::new(5),
        )
        .unwrap();
    assert_eq!(
        Containers::CONTAINER.slots(&result, &world).unwrap(),
        [LootStack::new("minecraft:iron_ingot", 8)]
    );
}

#[test]
fn vanilla_loot_tables_decode_when_sources_are_available() {
    let vanilla = std::env::var_os("RUSTOLIA_VANILLA_LOOT_TABLES")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("canvas-server/src/minecraft/resources/data/minecraft/loot_table")
        });
    if !vanilla.is_dir() {
        assert!(
            std::env::var_os("RUSTOLIA_VANILLA_LOOT_TABLES").is_none(),
            "missing fixture directory {}",
            vanilla.display()
        );
        return;
    }

    fn visit(path: &Path, files: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                visit(&entry.path(), files);
            } else if entry.path().extension().is_some_and(|ext| ext == "json") {
                files.push(entry.path());
            }
        }
    }
    let mut files = Vec::new();
    visit(&vanilla, &mut files);
    assert!(!files.is_empty());
    let count = files.len();
    let mut errors = Vec::new();
    for file in files {
        let json = serde_json::from_str::<Value>(&fs::read_to_string(&file).unwrap()).unwrap();
        match LootTable::from_json(&json, &NbtValues) {
            Ok(table) => assert_eq!(table.to_json(), &json),
            Err(error) => errors.push(format!(
                "{}: {error}",
                file.strip_prefix(&vanilla).unwrap().display()
            )),
        }
    }
    assert!(
        errors.is_empty(),
        "{} of {count} tables failed:\n{}",
        errors.len(),
        errors
            .iter()
            .take(25)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    eprintln!("Decoded {count} vanilla loot tables");
}

#[test]
fn int_limit_and_enchantment_selection() {
    let mut world = World::default();
    let mut prototype = DataComponentMap::builder();
    prototype.set("minecraft:enchantable", Some(Tag::Int(10)));
    prototype.set(
        "minecraft:enchantments",
        Some(Tag::Compound(Compound::new())),
    );
    world
        .prototypes
        .insert("minecraft:iron_sword".into(), prototype.build().unwrap());
    let mut registry = LootRegistry::vanilla().unwrap();
    registry.enchantments.insert(
        "minecraft:sharpness".into(),
        super::enchanting::LootEnchantment::from_json(
            &json!({
                "supported_items":"minecraft:iron_sword",
                "weight":10,
                "max_level":1,
                "min_cost":{"base":1,"per_level_above_first":0},
                "max_cost":{"base":100,"per_level_above_first":0},
                "slots":["mainhand"]
            }),
            &NbtValues,
        )
        .unwrap(),
    );
    let params = LootParams::builder(&world, &registry)
        .build(Sets::EMPTY)
        .unwrap();
    let random = &mut LegacyRandomSource::new(2);
    let result = function(json!([
        {"type":"limit_count","limit":{"min":10,"max":3}},
        {"type":"enchant_with_levels","levels":15,"options":"minecraft:sharpness"}
    ]))
    .apply(LootStack::new("minecraft:iron_sword", 1), &params, random)
    .unwrap();
    assert_eq!(result.count, 3);
    assert_eq!(
        result
            .components
            .entry("minecraft:enchantments")
            .and_then(|entry| entry.value()),
        Some(&Tag::Compound(
            snbt::compound(r#"{"minecraft:sharpness":1}"#).unwrap()
        ))
    );
    let result = function(json!({"type":"enchant_randomly","options":"minecraft:sharpness"}))
        .apply(LootStack::new("minecraft:book", 7), &params, random)
        .unwrap();
    assert_eq!(
        (result.id.as_str(), result.count),
        ("minecraft:enchanted_book", 1)
    );
    assert!(
        result
            .components
            .entry("minecraft:stored_enchantments")
            .is_some()
    );
}
