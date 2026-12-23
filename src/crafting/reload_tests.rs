use super::*;
use crate::brewing::{Brewing, BrewingStand, VANILLA_BREWING};
use crate::furnace::{Furnace, VANILLA_FURNACES};
use crate::registry::VANILLA_SNAPSHOT;
use crate::stonecutter::{Stonecutters, VANILLA_STONECUTTER};
use serde_json::json;

fn pack(files: &[(&str, &str)]) -> io::Result<DataPackOverlay> {
    filtered_pack(None, files)
}

fn filtered_pack(filter: Option<Value>, files: &[(&str, &str)]) -> io::Result<DataPackOverlay> {
    let dir = tempfile::tempdir()?;
    crate::datapack::tests::write_pack(dir.path(), "reload", filter, files)?;
    let enabled = ["vanilla".to_owned(), "file/reload".to_owned()];
    let load = DataPackOverlay::discover(dir.path(), &enabled, &[])?;
    load.ensure_atomic()?;
    Ok(load.overlay)
}

fn grid(items: &[&str]) -> Vec<Option<Item>> {
    items.iter().map(|item| {
        (!item.is_empty()).then(|| Item::new(item, 1).unwrap())
    }).collect()
}

// The small in-memory registry has just one enabled item. These tests run
// without any exported snapshots or external server harness.
#[test]
fn retained_vanilla_pattern_resolves_a_new_nested_tag() -> io::Result<()> {
    let registry = crate::registry::component_test_registry();
    let overlay = pack(&[
        ("minecraft/tags/item/planks.json", r##"{"replace":true,"values":["#test:boards"]}"##),
        ("test/tags/item/boards.json", r#"{"values":["stone"]}"#),
    ])?;
    let parser = read::Parser {
        predicate: None,
        registry: &registry,
        overlay: Some(&overlay),
        tags: Default::default(),
    };
    let mut raw = overlay.recipe_json("stick").unwrap().clone();
    raw["result"] = json!({"id": "stone"});
    let rule = parser.recipe(&raw)?.unwrap();
    let slots = grid(&["stone", "", "stone", ""]);
    let input = Input::read(&slots, &registry)?;
    assert_eq!(rule.assemble(&input, &registry), Some(Item::new("stone", 1)?));
    Ok(())
}

#[test]
fn transmute_result_keeps_the_source_type_and_overrides_its_patch() -> io::Result<()> {
    let registry = crate::registry::component_test_registry();
    let overlay = pack(&[("minecraft/recipe/red_bundle.json", r#"{
        "type": "minecraft:crafting_transmute",
        "input": "stone", "material": "stone",
        "result": {"components": {"minecraft:repair_cost": 3}},
        "material_count": {"min": 1, "max": 3},
        "add_material_count_to_result": true
    }"#)])?;
    let parser = read::Parser {
        predicate: None,
        registry: &registry,
        overlay: Some(&overlay),
        tags: Default::default(),
    };
    let raw = overlay.recipe_json("red_bundle").unwrap();
    let rule = parser.recipe(raw)?.unwrap();
    assert_eq!(rule.counts(), 2..=4);
    let Rule::Transmute { result, .. } = rule else { panic!("expected transmute") };
    let mut source = Item::new("stone", 1)?;
    source.insert_patch_component("minecraft:repair_cost", Tag::Int(2));
    let output = result.apply(&source, 2)?;
    assert_eq!(output.id, source.id);
    assert_eq!(output.count, 3);
    assert_eq!(output.components().get("minecraft:repair_cost"), Some(&Tag::Int(3)));
    assert_eq!(source.components().get("minecraft:repair_cost"), Some(&Tag::Int(2)));
    Ok(())
}

#[test]
fn filtered_pack_replaces_repair_and_rebuilds_machine_properties() -> io::Result<()> {
    let registry = crate::registry::component_test_registry();
    let filter = json!({"block": [{"namespace":"minecraft", "path":"^(recipe|advancement)/.*"}]});
    let overlay = filtered_pack(Some(filter), &[
        ("minecraft/recipe/repair_item.json", r#"{"type":"crafting_special_repairitem"}"#),
        ("demo/recipe/camp.json", r#"{"type":"campfire_cooking","ingredient":"stone","result":"stone","cookingtime":17}"#),
        ("demo/recipe/brew.json", r#"{"type":"brewing","input":{"item":"stone"},"reagent":{"item":"stone"},"output":"stone"}"#),
    ])?;
    let active = ActiveRecipes::build(&overlay, &registry);
    assert_eq!(active.book.len(), 1);
    assert!(active.book.hint("minecraft:repair_item").is_some());
    assert!(active.book.hint("minecraft:stick").is_none());
    assert!(active.book.displays().is_empty());
    let item = Item::new("stone", 1)?;
    assert_eq!(active.cooking.campfire_recipe(&item).unwrap().ticks, 17);
    let id = registry.id(ITEMS, &item.id).unwrap();
    for key in ["minecraft:campfire_input", "minecraft:brewing_input", "minecraft:brewing_reagent"] {
        assert_eq!(active.properties[key], BTreeSet::from([id]));
    }
    assert!(active.properties["minecraft:furnace_input"].is_empty());
    Ok(())
}

#[test]
fn creative_fuel_patch_round_trips_and_rejects_trailing_data() -> io::Result<()> {
    use crate::furnace::{BREWING_FUEL, COOKING_FUEL, FuelComponent};
    use crate::protocol::put_varint;
    let registry = crate::registry::component_test_registry();
    for key in [COOKING_FUEL, BREWING_FUEL] {
        let mut payload = vec![1];
        payload.extend(37_i32.to_be_bytes());
        payload.push(1);
        payload.extend(2.5_f32.to_be_bytes());
        let mut packet = vec![1, 0];
        let id = registry.id("minecraft:data_component_type", key).unwrap();
        put_varint(&mut packet, id as usize);
        let mut expected = packet.clone();
        expected.extend(&payload);
        put_varint(&mut packet, payload.len());
        packet.extend(&payload);
        let mut stack = Item::new("stone", 1)?;
        assert!(menu::read_patch(&packet, &registry, &mut stack)?);
        assert!(matches!(stack.components().get(key), Some(Tag::Compound(_))));
        let mut encoded = Vec::new();
        menu::write_patch(&mut encoded, &registry, &stack)?;
        assert_eq!(encoded, expected);
        payload.push(0);
        assert!(FuelComponent::read_tag(key, &payload).is_err());
    }
    Ok(())
}

#[test]
fn provider_replacements_apply_to_prototypes_and_nonstandard_fuel() -> io::Result<()> {
    use crate::furnace::{BREWING_FUEL, COOKING_FUEL, FuelProviders};
    let overlay = pack(&[
        ("minecraft/context_int_provider/cooking/time_coal.json", "73"),
        ("demo/context_float_provider/boost.json", r#"{
            "type":"minecraft:conditional",
            "condition":{"type":"minecraft:match_block","blocks":"minecraft:brewing_stand"},
            "on_true":4.0,"on_false":2.0
        }"#),
    ])?;
    let providers = FuelProviders::load(&overlay);
    let coal = Item::new("coal", 1)?;
    let normal = FurnaceKind::Furnace.name();
    assert_eq!(
        providers.resolve(&coal, normal, COOKING_FUEL, Some((1600, 1.)), None, &[]),
        Some((73, 1.))
    );
    let mut removed = coal.clone();
    removed.insert_patch_component("!minecraft:cooking_fuel", Tag::Compound(Compound::new()));
    assert!(providers.resolve(&removed, normal, COOKING_FUEL, Some((1600, 1.)), None, &[]).is_none());
    let mut custom = Item::new("stone", 1)?;
    for (key, field) in [(COOKING_FUEL, "burn_time"), (BREWING_FUEL, "uses")] {
        let mut values = Compound::new();
        values.insert(field, Tag::Int(9));
        values.insert("speed_multiplier", Tag::String("demo:boost".into()));
        custom.insert_patch_component(key, Tag::Compound(values));
    }
    assert_eq!(
        providers.resolve(&custom, normal, COOKING_FUEL, None, None, &[]),
        Some((9, 2.))
    );
    assert_eq!(
        providers.resolve(&custom, crate::brewing::STAND, BREWING_FUEL, None, None, &[]),
        Some((9, 4.))
    );
    Ok(())
}

#[test]
#[ignore = "requires the pinned registry and crafting snapshots"]
fn retained_rules_follow_replaced_tags_and_forget_old_hints() -> io::Result<()> {
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let original = RecipeBook::load(VANILLA_RECIPES, &registry)?;
    let packs = pack(&[
        ("minecraft/tags/item/planks.json", r##"{"replace":true,"values":["#demo:wood"]}"##),
        ("demo/tags/item/wood.json", r#"{"values":["diamond"]}"#),
        ("minecraft/tags/item/oak_logs.json", r#"{"replace":true,"values":["amethyst_shard"]}"#),
        ("minecraft/tags/item/bundles.json", r#"{"replace":true,"values":["feather"]}"#),
    ])?;
    let registry = registry.with_datapacks(&packs)?;
    let book = original.with_datapacks(&packs, &registry);
    let logs = registry.tag_ids(ITEMS, "minecraft:logs_that_burn")?.unwrap();
    assert!(logs.contains(&registry.id(ITEMS, "minecraft:amethyst_shard").unwrap()));
    assert!(!logs.contains(&registry.id(ITEMS, "minecraft:oak_log").unwrap()));
    let check = |slots: &[&str]| {
        book.resolve(&grid(slots), &registry).unwrap().map(|craft| craft.recipe)
    };
    for (old, new, name) in [
        (["oak_planks", "", "oak_planks", ""], ["diamond", "", "diamond", ""], "minecraft:stick"),
        (["oak_log", "", "", ""], ["amethyst_shard", "", "", ""], "minecraft:oak_planks"),
        (["bundle", "red_dye", "", ""], ["feather", "red_dye", "", ""], "minecraft:red_bundle"),
    ] {
        assert_ne!(check(&old).as_deref(), Some(name));
        assert_eq!(check(&new).as_deref(), Some(name));
    }
    assert!(book.recipe_name(original.hint("minecraft:stick").unwrap()).is_none());
    let unlocks_stick = |item: &str| {
        book.unlocks().inventory(Some(item), 1).any(|key| key == "minecraft:stick")
    };
    assert!(unlocks_stick("minecraft:diamond"));
    assert!(!unlocks_stick("minecraft:oak_planks"));
    Ok(())
}

#[test]
#[ignore = "requires the pinned registry and crafting snapshots"]
fn every_special_serializer_survives_an_unchanged_replacement() -> io::Result<()> {
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let original = RecipeBook::load(VANILLA_RECIPES, &registry)?;
    let vanilla = DataPackOverlay::vanilla();
    let keys = [
        "black_banner_duplicate", "book_cloning", "decorated_pot", "firework_rocket",
        "firework_star", "firework_star_fade", "leather_boots_dyed", "map_cloning",
        "map_extending", "red_bundle", "repair_item", "shield_decoration", "tipped_arrow",
    ];
    let files = keys.map(|key| {
        let contents = vanilla.recipe_json(key).unwrap().to_string();
        (format!("minecraft/recipe/{key}.json"), contents)
    });
    let files = files.iter().map(|(name, json)| (name.as_str(), json.as_str())).collect::<Vec<_>>();
    let overlay = pack(&files)?;
    let active = original.with_datapacks(&overlay, &registry);
    for key in keys {
        let name = format!("minecraft:{key}");
        assert!(active.hint(&name).is_some(), "{name}");
        assert_eq!(active.displays_for(&name).len(), original.displays_for(&name).len(), "{name}");
    }
    let inputs = grid(&["bundle", "red_dye", "", ""]);
    assert_eq!(active.resolve(&inputs, &registry)?.unwrap().result, Item::new("red_bundle", 1)?);
    assert_eq!(active.displays_for("minecraft:map_cloning").len(), 8);
    assert_eq!(active.len(), original.len());
    Ok(())
}

#[test]
#[ignore = "requires the pinned recipe and registry snapshots"]
fn vanilla_rebuild_preserves_displays_and_all_nine_properties() -> io::Result<()> {
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let book = RecipeBook::load(VANILLA_RECIPES, &registry)?;
    let ovens = Furnaces::load(VANILLA_FURNACES, &registry)?;
    let stone = Stonecutters::load(VANILLA_STONECUTTER, &registry)?;
    let next = ActiveRecipes::build(&DataPackOverlay::vanilla(), &registry);
    let originals = book.displays().iter().chain(book.station_displays()).chain(ovens.displays());
    let rebuilt = next.book.displays().iter()
        .chain(next.book.station_displays())
        .chain(next.cooking.displays());
    assert_eq!(originals.clone().count(), rebuilt.count());
    for entry in originals {
        let id = entry.id;
        let new = next.book.display(id)
            .or_else(|| next.book.station_display(id))
            .or_else(|| next.cooking.display(id))
            .unwrap_or_else(|| panic!("missing display {id}"));
        assert_eq!(entry.recipe, new.recipe, "display {id}");
        assert_eq!(
            book_add(&[(entry, false)], true),
            book_add(&[(new, false)], true),
            "{}", entry.recipe,
        );
    }
    let rebuilt = stone.with_recipes(&next, &registry);
    assert!(stone.update_packet() == rebuilt.update_packet());
    assert_eq!(book.unlocks().recipe_count(), next.book.unlocks().recipe_count());
    Ok(())
}

#[test]
#[ignore = "requires the pinned recipe and registry snapshots"]
fn custom_station_and_grid_rules_share_ids_placement_and_properties() -> io::Result<()> {
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let overlay = pack(&[
        ("demo/recipe/mark.json", r#"{"type":"crafting_transmute","input":"paper","material":"feather","result":{"components":{"minecraft:repair_cost":3}}}"#),
        ("demo/recipe/grid.json", r##"{"type":"crafting_shaped","pattern":["A"],"key":{"A":"#demo:in"},"result":{"id":"stick"},"show_notification":false}"##),
        ("demo/tags/item/in.json", r#"{"values":["diamond"]}"#),
        ("minecraft/recipe/baked_potato.json", r#"{"type":"minecraft:smelting","ingredient":"diamond","result":{"id":"apple"},"cookingtime":27}"#),
        ("demo/recipe/cut.json", r#"{"type":"minecraft:stonecutting","ingredient":"emerald","result":{"id":"stone"}}"#),
        ("demo/recipe/upgrade.json", r#"{"type":"minecraft:smithing_transform","template":"paper","base":"bow","addition":"feather","result":{"id":"crossbow"}}"#),
    ])?;
    let registry = registry.with_datapacks(&overlay)?;
    let active = ActiveRecipes::build(&overlay, &registry);
    let smithing = crate::smithing::Smithing::load(crate::smithing::VANILLA_SMITHING, &registry)?
        .with_rules(active.smithing.clone());
    let result = smithing.resolve(
        &Item::new("paper", 1)?, &Item::new("bow", 1)?, &Item::new("feather", 1)?, &registry,
    )?;
    assert_eq!(result, Some(Item::new("crossbow", 1)?));
    let book = &active.book;
    let marked = book.resolve(&grid(&["paper", "feather", "", ""]), &registry)?.unwrap();
    assert_eq!(marked.recipe, "demo:mark");
    assert_eq!(marked.result.id, "minecraft:paper");
    assert_eq!(marked.result.components().get("minecraft:repair_cost"), Some(&Tag::Int(3)));
    let entry = &book.displays_for("demo:grid")[0];
    assert!(!entry.show_notification);
    assert_eq!(book.display(entry.id).unwrap().recipe, "demo:grid");
    let mut inventory = std::array::from_fn(|_| None);
    inventory[0] = Some(Item::new("diamond", 1)?);
    let slots = book.arrange(
        book.hint("demo:grid").unwrap(),
        false,
        &grid(&["", "", "", ""]),
        &mut inventory,
        0,
        &registry,
    )?.unwrap();
    assert_eq!(book.resolve(&slots, &registry)?.unwrap().recipe, "demo:grid");
    let mut ids = BTreeSet::new();
    for key in ["demo:cut", "demo:upgrade"] {
        let station = &book.station_displays_for(key)[0];
        assert_eq!(book.station_display(station.id).unwrap().recipe, key);
        assert!(ids.insert(station.id));
    }
    let oven = &active.cooking;
    let kind = FurnaceKind::Furnace;
    let display = &oven.displays_for("minecraft:baked_potato")[0];
    assert!(oven.supports_placement(kind, &display.recipe));
    assert!(ids.insert(display.id) && ids.insert(entry.id));
    assert_eq!(oven.recipe(kind, &Item::new("diamond", 1)?).unwrap().ticks, 27);
    assert!(oven.recipe(kind, &Item::new("potato", 1)?).is_none());
    let stone = Stonecutters::load(VANILLA_STONECUTTER, &registry)?.with_recipes(&active, &registry);
    assert_eq!(stone.options(&Item::new("emerald", 1)?)[0].recipe, "demo:cut");
    let mut packet = stone.update_packet();
    use crate::protocol::{read_string, varint};
    let mut sets = BTreeMap::new();
    for _ in 0..varint(&mut packet, 5)? {
        let key = read_string(&mut packet, 32767)?;
        let mut members = BTreeSet::new();
        for _ in 0..varint(&mut packet, 5)? {
            members.insert(registry.name(ITEMS, varint(&mut packet, 5)?).unwrap());
        }
        sets.insert(key, members);
    }
    assert_eq!(sets.len(), 9);
    assert!(sets["minecraft:furnace_input"].contains("minecraft:diamond"));
    assert!(!sets["minecraft:furnace_input"].contains("minecraft:potato"));
    assert!(sets["minecraft:smithing_base"].contains("minecraft:bow"));
    Ok(())
}

#[test]
#[ignore = "requires the pinned registry and machine snapshots"]
fn stack_fuels_override_remove_and_resolve_by_machine() -> io::Result<()> {
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let ovens = Furnaces::load(VANILLA_FURNACES, &registry)?;
    let brewing = Brewing::load(VANILLA_BREWING, &registry)?;
    let fuel = |name: &str, components: Value| {
        recipe_result(&json!({"id": name, "components": components}), &registry)
    };
    let normal = FurnaceKind::Furnace;
    let coal = fuel("coal", json!({
        "minecraft:cooking_fuel": {"burn_time": 37, "speed_multiplier": 4.0}
    }))?;
    let mut furnace = Furnace::new(normal);
    let inputs = [Some(Item::new("potato", 1)?), Some(coal), None];
    furnace.set_slots(&inputs, &ovens, &registry)?;
    assert!(furnace.tick(&ovens).lit_changed);
    assert_eq!(furnace.data(), [37, 37, 1, 50]);
    let saved = furnace.to_nbt([1, 64, 1], &registry)?;
    assert!(Furnace::from_nbt(&saved, &registry)?.compatible_copy(&ovens));
    let custom = fuel("diamond", json!({
        "minecraft:cooking_fuel": {
            "burn_time": "cooking/time_coal", "speed_multiplier": "cooking/speed_default"
        }
    }))?;
    assert!(furnace.can_place(1, &custom, &ovens));
    for (kind, ticks, speed) in [
        (normal, 1600, 1.),
        (FurnaceKind::BlastFurnace, 800, 2.),
        (FurnaceKind::Smoker, 800, 2.),
    ] {
        let value = ovens.fuel(kind, &custom).unwrap();
        assert_eq!((value.ticks, value.speed), (ticks, speed));
    }
    let coal = fuel("coal", json!({"!minecraft:cooking_fuel": {}}))?;
    let blaze = fuel("blaze_powder", json!({"!minecraft:brewing_fuel": {}}))?;
    assert!(ovens.fuel(normal, &coal).is_none());
    assert!(!brewing.is_fuel(&blaze));
    let mut potion = Item::new("potion", 1)?;
    potion.set_potion("awkward", &registry)?;
    for item in ["blaze_powder", "diamond"] {
        let charge = fuel(item, json!({
            "minecraft:brewing_fuel": {"uses": 7, "speed_multiplier": 2.0}
        }))?;
        let mut stand = BrewingStand::default();
        let slots = [Some(potion.clone()), None, None, Some(Item::new("sugar", 1)?), Some(charge)];
        stand.set_slots(&slots, &brewing, &registry)?;
        assert!(stand.tick(&brewing).changed);
        assert_eq!(stand.data(), [200, 6, 200, 7]);
        assert!(stand.slots()[4].is_none());
        let saved = stand.to_nbt([1, 64, 1], &registry)?;
        assert!(BrewingStand::from_nbt(&saved, &registry)?.compatible_copy(&brewing));
    }
    Ok(())
}

#[test]
fn runtime_exact_choices_gate_each_non_grid_recipe_matcher() -> io::Result<()> {
    use serde_json::json;
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let overlay = pack(&[])?;
    let patched = json!({"id": "minecraft:paper", "components": {"minecraft:repair_cost": 3}});
    let exact = json!({"rustolia_exact": [patched]});
    let input = datapack::recipe_result(&patched, &registry)?;
    let plain = Item::new("paper", 1)?;
    let rows = [
        ("smelt", json!({"type":"minecraft:smelting", "ingredient":exact, "result":{"id":"diamond"}})),
        ("campfire", json!({"type":"minecraft:campfire_cooking", "ingredient":exact, "result":{"id":"diamond"}})),
        ("cut", json!({"type":"minecraft:stonecutting", "ingredient":exact, "result":{"id":"diamond"}})),
        ("smith", json!({"type":"minecraft:smithing_transform", "template":"stick", "base":exact, "addition":"iron_ingot", "result":{"id":"diamond"}})),
        ("brew", json!({"type":"minecraft:brewing", "input":{"item":exact}, "reagent":{"item":"iron_ingot"}, "output":{"id":"diamond"}})),
    ].into_iter().map(|(name, value)| {
        (crate::data_core::Identifier::parse(&format!("test:{name}")).unwrap(), value)
    }).collect::<Vec<_>>();
    for (key, recipe) in &rows {
        ActiveRecipes::validate_runtime(&overlay, &registry, key, recipe, None)?;
    }
    let active = ActiveRecipes::with_definitions(&overlay, &registry, rows.iter().map(|(k, v)| (k, v)), None);
    let smith = crate::smithing::Smithing::load(crate::smithing::VANILLA_SMITHING, &registry)?
        .with_rules(active.smithing.clone());
    let stone = Stonecutters::load(VANILLA_STONECUTTER, &registry)?.with_recipes(&active, &registry);
    let stone = Arc::new(stone);
    let brew = crate::brewing::Brewing::load(crate::brewing::VANILLA_BREWING, &registry)?
        .with_rules(active.brewing, Default::default(), &overlay, Arc::new(registry.clone()));
    let template = Item::new("stick", 1)?;
    let ingot = Item::new("iron_ingot", 1)?;
    for (stack, matches) in [(&plain, false), (&input, true)] {
        assert_eq!(active.cooking.recipe(FurnaceKind::Furnace, stack).is_some(), matches);
        assert_eq!(active.cooking.campfire_recipe(stack).is_some(), matches);
        let mut cutter = crate::menu::Menu::stonecutter(1, stone.clone())?;
        let mut inventory = std::array::from_fn(|_| None);
        inventory[9] = Some(stack.clone());
        let click = crate::menu::Click::new(
            1, i32::from(cutter.state_id()), 2, 0, crate::menu::ContainerInput::QuickMove,
        );
        cutter.click(&mut inventory, &click, false, &registry)?;
        assert_eq!(cutter.select_stonecutter(0), matches);
        assert_eq!(smith.resolve(&template, stack, &ingot, &registry)?.is_some(), matches);
        assert_eq!(brew.resolve(stack, &ingot).is_some(), matches);
    }
    Ok(())
}
