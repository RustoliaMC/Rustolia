use super::*;

fn material(name: &str) -> Material {
    Material::new(name).unwrap()
}

fn item(name: &str, amount: i32) -> CraftItemStack {
    CraftItemStack::new(material(name), amount)
}

fn key(name: &str) -> RecipeKey {
    RecipeKey::new(&format!("tests:{name}")).unwrap()
}

fn choice(name: &str) -> CraftRecipeChoice {
    CraftRecipeChoice::materials([material(name)]).unwrap()
}

#[test]
fn source_manifest_is_complete_and_ordered() {
    assert_eq!(SOURCES.len(), 103);
    assert!(
        SOURCES
            .windows(2)
            .all(|pair| pair[0].java_path < pair[1].java_path)
    );
    assert!(SOURCES.iter().all(|source| {
        source.java_path.ends_with(".java")
            && source.sha256.len() == 64
            && source.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
    }));
}

#[test]
fn inventory_defaults_match_paper_sizes() {
    let sizes: Vec<_> = InventoryType::ALL
        .iter()
        .map(|kind| kind.default_size())
        .collect();
    assert_eq!(
        sizes,
        [
            27, 9, 9, 3, 10, 5, 2, 5, 43, 9, 3, 27, 3, 4, 1, 5, 27, 27, 3, 1, 3, 4, 3, 3, 2, 1, 6,
            3, 1, 1, 9, 4
        ]
    );
    let mut store = InventoryStore::default();
    assert_eq!(store.create(InventoryType::Crafter).size(&store), Ok(10));
    assert_eq!(
        store
            .create_custom(InventoryType::Crafter, None, None)
            .unwrap()
            .0
            .size(&store),
        Ok(9)
    );
    assert_eq!(
        store.create_chest(10, None),
        Err(InventoryError::InvalidSize(10))
    );
    assert_eq!(
        store.create_custom(InventoryType::Merchant, None, None),
        Err(InventoryError::NotCreatable)
    );
}

#[test]
fn view_routes_standard_player_crafting_and_crafter_slots() {
    let mut store = InventoryStore::default();
    let player = store.create(InventoryType::Player);
    let top = store.create(InventoryType::Chest);
    let view = CraftInventoryView::new(&mut store, 7, top, player, None).unwrap();
    assert_eq!(view.count_slots(&store), Ok(70));
    assert_eq!(view.menu_slot_count(&store), Ok(63));
    assert_eq!(view.route_slot(&store, 26), Ok(SlotRoute::Top(26)));
    assert_eq!(view.route_slot(&store, 27), Ok(SlotRoute::Bottom(9)));
    assert_eq!(view.route_slot(&store, 53), Ok(SlotRoute::Bottom(35)));
    assert_eq!(view.route_slot(&store, 54), Ok(SlotRoute::Bottom(0)));
    assert_eq!(view.route_slot(&store, 62), Ok(SlotRoute::Bottom(8)));
    assert_eq!(
        view.get_item(&store, 63),
        Err(InventoryError::InvalidSlot(63))
    );
    assert_eq!(
        view.route_slot(&store, OUTSIDE_SLOT),
        Ok(SlotRoute::Outside)
    );
    assert_eq!(view.route_slot(&store, -1), Ok(SlotRoute::Outside));
    assert_eq!(
        view.route_slot(&store, -2),
        Err(InventoryError::InvalidSlot(-2))
    );
    assert_eq!(
        view.set_item(&mut store, OUTSIDE_SLOT, Some(item("diamond", 1))),
        Ok(SlotWrite::Outside(Some(item("diamond", 1))))
    );
    view.set_item(&mut store, 54, Some(item("diamond", 3)))
        .unwrap();
    assert_eq!(player.get_item(&store, 0), Ok(Some(item("diamond", 3))));
    let crafting = store.create(InventoryType::Crafting);
    let view = CraftInventoryView::new(&mut store, 7, crafting, player, None).unwrap();
    for (raw, actual) in [
        (5, 39),
        (8, 36),
        (9, 9),
        (35, 35),
        (36, 0),
        (44, 8),
        (45, 40),
    ] {
        assert_eq!(view.route_slot(&store, raw), Ok(SlotRoute::Bottom(actual)));
    }
    assert_eq!(view.slot_type(&store, 5), Ok(SlotType::Armor));
    view.set_creative(&mut store, true).unwrap();
    assert_eq!(view.kind(&store), Ok(InventoryType::Creative));
    assert_eq!(view.route_slot(&store, 45), Ok(SlotRoute::Bottom(40)));
    let crafter = store.create(InventoryType::Crafter);
    let view = CraftInventoryView::new(&mut store, 7, crafter, player, None).unwrap();
    for raw in 0..=45 {
        let route = match raw {
            0..=8 => SlotRoute::Top(raw as usize),
            9..=35 => SlotRoute::Bottom(raw as usize),
            36..=44 => SlotRoute::Bottom((raw - 36) as usize),
            _ => SlotRoute::Top(9),
        };
        assert_eq!(view.route_slot(&store, raw), Ok(route));
    }
    assert_eq!(view.slot_type(&store, 45), Ok(SlotType::Result));
    view.set_item(&mut store, 45, Some(item("diamond", 1)))
        .unwrap();
    assert_eq!(crafter.get_item(&store, 9), Ok(Some(item("diamond", 1))));
}

#[test]
fn lectern_has_one_native_menu_slot() {
    let mut store = InventoryStore::default();
    let player = store.create(InventoryType::Player);
    let lectern = store.create(InventoryType::Lectern);
    let view = CraftInventoryView::new(&mut store, 8, lectern, player, None).unwrap();
    assert_eq!(view.count_slots(&store), Ok(44));
    assert_eq!(view.menu_slot_count(&store), Ok(1));
    assert_eq!(
        view.get_item(&store, 1),
        Err(InventoryError::InvalidSlot(1))
    );
    let lectern = CraftLecternView::from_view(&store, view).unwrap();
    lectern.properties_mut(&mut store).unwrap().page = 3;
    assert_eq!(lectern.properties(&store).unwrap().page, 3);
}

#[test]
fn double_chest_and_iterator_share_backing_slots() {
    let mut store = InventoryStore::default();
    let left = store.create(InventoryType::Chest);
    let right = store.create(InventoryType::Chest);
    let chest = store.create_double_chest(left, right).unwrap();
    let mut cursor = chest.handle.iter(&store, 27).unwrap();
    right
        .set_item(&mut store, 0, Some(item("paper", 3)))
        .unwrap();
    assert_eq!(cursor.next(&store), Ok(Some(Some(item("paper", 3)))));
    cursor.set(&mut store, Some(item("paper", 5))).unwrap();
    assert_eq!(right.get_item(&store, 0), Ok(Some(item("paper", 5))));
    assert_eq!(cursor.previous(&store), Ok(Some(Some(item("paper", 5)))));
    assert_eq!(
        chest.handle.set_contents(&mut store, vec![None; 55]),
        Err(InventoryError::InvalidSize(55))
    );
    assert_eq!(right.get_item(&store, 0), Ok(Some(item("paper", 5))));
    store.remove(left).unwrap();
    assert_eq!(
        chest.handle.size(&store),
        Err(InventoryError::MissingInventory)
    );
    assert_eq!(right.get_item(&store, 0), Ok(Some(item("paper", 5))));
}

#[test]
fn stack_insertion_and_removal_observe_storage_and_item_limits() {
    let mut store = InventoryStore::default();
    let handle = store.create(InventoryType::Player);
    let player = CraftInventoryPlayer::from_handle(&store, handle).unwrap();
    player.set_held_slot(&mut store, 8).unwrap();
    assert_eq!(
        player.set_held_slot(&mut store, 9),
        Err(InventoryError::InvalidSlot(9))
    );
    player
        .set_equipment(&mut store, EquipmentSlot::OffHand, Some(item("diamond", 4)))
        .unwrap();
    handle.set_max_stack_size(&mut store, 32).unwrap();
    let unstackables = item("diamond_sword", 2);
    assert!(
        handle
            .add_items(&mut store, &[unstackables])
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        handle.get_item(&store, 0),
        Ok(Some(item("diamond_sword", 1)))
    );
    assert_eq!(
        handle.get_item(&store, 1),
        Ok(Some(item("diamond_sword", 1)))
    );
    assert_eq!(handle.count_material(&store, &material("diamond")), Ok(0));
    assert_eq!(
        handle
            .remove_items(&mut store, &[item("diamond", 5)], true)
            .unwrap()
            .get(&0),
        Some(&item("diamond", 1))
    );
    assert_eq!(player.offhand(&store), Ok(None));
}

#[test]
fn view_lifecycle_keeps_cursor_and_viewers_consistent() {
    let mut store = InventoryStore::default();
    let player = store.create(InventoryType::Player);
    let view = CraftStandardInventoryViewBuilder::new(InventoryType::Chest)
        .title(Some("Original".into()))
        .build(&mut store, 9, player)
        .unwrap();
    let other = CraftStandardInventoryViewBuilder::new(InventoryType::Hopper)
        .build(&mut store, 9, player)
        .unwrap();
    let top = view.top(&store).unwrap();
    view.open(&mut store, true).unwrap();
    view.open(&mut store, true).unwrap();
    assert_eq!(top.viewers(&store).unwrap().collect::<Vec<_>>(), [9]);
    view.set_cursor(&mut store, Some(item("book", 1))).unwrap();
    assert_eq!(other.cursor(&store), Ok(Some(item("book", 1))));
    view.set_title(&mut store, "Renamed".into()).unwrap();
    assert_eq!(view.original_title(&store), Ok("Original"));
    assert_eq!(view.title(&store), Ok("Renamed"));
    other.open(&mut store, true).unwrap();
    assert_eq!(top.viewers(&store).unwrap().count(), 0);
    assert_eq!(player.viewers(&store).unwrap().count(), 1);
    store.remove(other.top(&store).unwrap()).unwrap();
    assert_eq!(other.top(&store), Err(InventoryError::MissingView));
    assert_eq!(player.viewers(&store).unwrap().count(), 0);
}

#[test]
fn stack_normalization_and_factory_applicability() {
    for name in ["air", "cave_air", "void_air", "water"] {
        assert_eq!(item(name, 8), CraftItemStack::default());
    }
    assert_eq!(item("stone", -1), CraftItemStack::default());
    assert_eq!(CraftItemFactory.get_item_meta(&material("air")), None);
    assert_eq!(
        CraftItemFactory
            .get_item_meta(&material("water"))
            .unwrap()
            .kind(),
        MetaKind::Item
    );
    let expected = [
        ("chest", MetaKind::BlockState),
        ("waxed_oxidized_copper_chest", MetaKind::BlockState),
        ("abandoned_camp_map", MetaKind::Map),
        ("filled_map", MetaKind::Map),
        ("map", MetaKind::Item),
        ("leather_boots", MetaKind::ColorableArmor),
        ("leather_horse_armor", MetaKind::LeatherArmor),
        ("turtle_helmet", MetaKind::Armor),
        ("cod_bucket", MetaKind::EntityTag),
        ("ominous_bottle", MetaKind::OminousBottle),
        ("firework_star", MetaKind::FireworkEffect),
        ("zombie_spawn_egg", MetaKind::SpawnEgg),
        ("white_bundle", MetaKind::Bundle),
        ("shield", MetaKind::Shield),
    ];
    for (name, kind) in expected {
        let material = material(name);
        let meta = CraftItemFactory.get_item_meta(&material).unwrap();
        assert_eq!(meta.kind(), kind, "{name}");
        assert!(CraftItemFactory.is_applicable(Some(&meta), &material));
        assert!(!CraftItemFactory.is_applicable(Some(&meta), &Material::air()));
    }

    let leather = CraftMetaLeatherArmor::default();
    assert!(CraftItemFactory.is_applicable(Some(&leather), &material("leather_boots")));
    let mut potion = CraftMetaPotion::default();
    potion.set_display_name(Some("Tonic".into()));
    let mut apples = item("apple", 2);
    assert_eq!(
        apples.set_item_meta(Some(&potion)),
        Err(InventoryError::InapplicableMeta)
    );
    assert_eq!(apples, item("apple", 2));
    apples.set_material(Material::air());
    assert!(apples.is_empty());
    apples.set_material(material("apple"));
    assert_eq!(apples.amount(), 1);
}

#[test]
fn meta_clone_equality_unknown_components_and_serialization() {
    for &kind in MetaKind::ALL {
        let mut meta = CraftMetaItem::new(kind);
        assert!(CraftItemFactory.equals(Some(&meta), None));
        assert_eq!(meta, meta.clone());
        assert_eq!(
            SerializableMeta::serialize(&meta).get("meta-type"),
            Some(&kind.serialized_type().into())
        );
        meta.set_display_name(Some("A stack".into()));
        meta.set_component("plugin:extra", ComponentValue::Bytes(vec![0, 255]));
        meta.set_change("repair_cost", ComponentChange::Remove);
        let mut clone = meta.clone();
        clone.set_display_name(Some("Changed clone".into()));
        assert_ne!(meta, clone);
        assert!(!CraftItemFactory.equals(Some(&meta), None));
        assert_eq!(
            SerializableMeta::deserialize(SerializableMeta::serialize(&meta)),
            Ok(meta)
        );
    }
    let mut armor = CraftMetaArmor::default();
    let trim_material = CraftTrimMaterial {
        key: "minecraft:gold".into(),
        description: "Gold".into(),
    };
    let pattern = CraftTrimPattern {
        key: "minecraft:sentry".into(),
        asset_id: "minecraft:sentry".into(),
        description: "Sentry".into(),
        decal: false,
    };
    armor.set_trim(&trim_material, &pattern);
    let colorable = CraftItemFactory
        .as_meta_for(&armor, &material("leather_helmet"))
        .unwrap();
    assert_eq!(*armor, colorable);
    let mut shield = CraftMetaShield::default();
    shield.set_component(
        "banner_patterns",
        ComponentValue::List(vec!["stripe".into()]),
    );
    let mut banner = CraftMetaBanner::default();
    banner.set_component(
        "banner_patterns",
        ComponentValue::List(vec!["stripe".into()]),
    );
    assert_ne!(*shield, *banner);
}

#[test]
fn meta_snapshots_and_component_snapshots_are_detached() {
    let mut stack = item("potion", 1);
    let mut meta = stack.item_meta().unwrap();
    let mut food = CraftFoodComponent {
        nutrition: 4,
        saturation: 0.3,
        can_always_eat: true,
    };
    let potion_fields = MetaMap::from([
        ("potion".into(), "minecraft:water".into()),
        ("custom_color".into(), 1234.into()),
    ]);
    meta.set_component("potion_contents", ComponentValue::Map(potion_fields));
    meta.set_typed_component(Some(&food));
    food.nutrition = 19;
    assert_eq!(food.nutrition, 19);
    assert_eq!(
        meta.typed_component::<CraftFoodComponent>()
            .unwrap()
            .unwrap()
            .nutrition,
        4
    );
    assert!(!stack.has_item_meta());
    stack.set_item_meta(Some(&meta)).unwrap();
    let mut copy = stack.clone();
    meta.set_display_name(Some("Changed".into()));
    assert_eq!(stack.item_meta().unwrap().display_name(), None);
    assert_eq!(
        SerializableMeta::deserialize(SerializableMeta::serialize(&meta)),
        Ok(meta)
    );
    copy.set_item_meta(None).unwrap();
    assert!(stack.has_item_meta());
    assert!(!copy.has_item_meta());
    stack
        .set_item_meta(Some(&CraftMetaBanner::default()))
        .unwrap();
    assert!(!stack.has_item_meta());
}

#[test]
fn all_component_wrappers_round_trip_configuration_values() {
    fn check<T: ItemMetaComponent + PartialEq + std::fmt::Debug>(component: T) {
        let mut meta = CraftMetaItem::default();
        meta.set_typed_component(Some(&component));
        let restored = SerializableMeta::deserialize(SerializableMeta::serialize(&meta)).unwrap();
        assert_eq!(restored.typed_component::<T>().unwrap(), Some(component));
    }
    check(CraftCustomModelDataComponent {
        floats: vec![1.25],
        flags: vec![false],
        strings: vec!["example".into()],
        colors: vec![0x123456],
    });
    check(CraftEquippableComponent {
        allowed_entities: Some(HolderSet::Tag("minecraft:skeletons".into())),
        ..Default::default()
    });
    check(CraftFoodComponent::default());
    check(CraftJukeboxComponent {
        song: "minecraft:mall".into(),
    });
    check(CraftToolComponent {
        rules: vec![CraftToolRule {
            blocks: HolderSet::Keys(vec!["minecraft:stone".into()]),
            speed: Some(2.0),
            correct_for_drops: Some(true),
        }],
        ..Default::default()
    });
    check(CraftUseCooldownComponent {
        seconds: 3.5,
        cooldown_group: Some("tests:cooldown".into()),
    });
}

#[test]
fn shaped_recipe_validates_utf16_dimensions_and_filters_undefined_slots() {
    let mut recipe = CraftShapedRecipe::new(key("shape"), item("torch", 4)).unwrap();
    let samples: [&[&str]; 10] = [
        &[],
        &[""],
        &["X"],
        &["XXXX"],
        &["XX", "X"],
        &["X", "X", "X", "X"],
        &["   "],
        &["🙂X"],
        &["🙂XX"],
        &[" X ", " YY"],
    ];
    let expected = [
        false, false, true, false, false, false, true, true, false, true,
    ];
    for (sample, accept) in samples.into_iter().zip(expected) {
        assert_eq!(recipe.shape(sample).is_ok(), accept, "{sample:?}");
    }
    assert_eq!(recipe.rows(), [" X ", " YY"]);
    assert_eq!(recipe.pattern().unwrap_err(), InventoryError::InvalidShape);
    assert_eq!(
        recipe.set_ingredient(' ', choice("stick")).unwrap_err(),
        InventoryError::UndefinedIngredient(' ')
    );
    recipe.set_ingredient('X', choice("coal")).unwrap();
    recipe.set_ingredient('Y', choice("stick")).unwrap();
    let pattern = recipe.pattern().unwrap();
    assert_eq!((pattern.width(), pattern.height()), (2, 2));
    let empty = CraftItemStack::default();
    let mirrored = [
        empty.clone(),
        item("coal", 2),
        item("stick", 1),
        item("stick", 1),
    ];
    assert!(pattern.matches(2, 2, &mirrored));
    assert!(!pattern.matches(4, 1, &mirrored));
    recipe.shape(&["Z"]).unwrap();
    recipe.shape(&["X"]).unwrap();
    assert!(recipe.pattern().is_err());
}

#[test]
fn shapeless_matching_resolves_overlapping_choices() {
    let mut recipe = CraftShapelessRecipe::new(key("shapeless"), item("torch", 4)).unwrap();
    recipe
        .add_ingredient(
            CraftRecipeChoice::materials([material("stick"), material("coal")]).unwrap(),
        )
        .unwrap();
    recipe.add_ingredient(choice("stick")).unwrap();
    assert!(recipe.matches(&[item("stick", 4), item("coal", 1)]));
    assert!(!recipe.matches(&[item("coal", 1), item("coal", 1)]));
    let recipe_key = recipe.key.clone();
    let mut registry = RecipeRegistry::default();
    registry.register(CraftRecipe::Shapeless(recipe)).unwrap();
    let mut iter = registry.iter_mut();
    assert_eq!(iter.next().unwrap().key(), &recipe_key);
    assert!(iter.remove_current().is_some());
    assert!(iter.next().is_none());
    assert!(registry.get(&recipe_key).is_none());
}

#[test]
fn cooking_stonecutting_brewing_and_smithing_builders() {
    let furnace = CraftFurnaceRecipe::new(
        key("smelt"),
        item("iron_ingot", 1),
        choice("raw_iron"),
        0.7,
        200,
    )
    .unwrap();
    assert_eq!(furnace.data().kind, CookingKind::Furnace);
    assert!(furnace.data().input.matches(&item("raw_iron", 1)));
    assert!(
        CraftStonecuttingRecipe::new(key("stone"), item("stone_slab", 2), choice("stone")).is_ok()
    );
    assert!(
        CraftBrewingRecipe::new(
            key("brew"),
            item("potion", 1),
            choice("potion"),
            choice("nether_wart")
        )
        .is_ok()
    );
    let smithing = CraftSmithingTransformRecipe::new(
        key("upgrade"),
        item("netherite_chestplate", 1),
        SmithingIngredients {
            template: choice("netherite_upgrade_smithing_template"),
            base: choice("diamond_chestplate"),
            addition: choice("netherite_ingot"),
        },
        true,
    )
    .unwrap();
    let mut base = item("diamond_chestplate", 1);
    let mut meta = base.item_meta().unwrap();
    meta.set_display_name(Some("Armor".into()));
    base.set_item_meta(Some(&meta)).unwrap();
    let result = smithing.assemble(&base);
    assert_eq!(result.material(), &material("netherite_chestplate"));
    assert_eq!(result.item_meta().unwrap().display_name(), Some("Armor"));
}

#[test]
fn merchant_offer_matches_patch_and_commits_both_payments() {
    let mut recipe = CraftMerchantRecipe::new(item("diamond", 1), 1).unwrap();
    assert_eq!(recipe.validate(), Err(InventoryError::EmptyIngredient));
    let mut cost = item("emerald", 5);
    let mut meta = cost.item_meta().unwrap();
    meta.set_display_name(Some("Required".into()));
    cost.set_item_meta(Some(&meta)).unwrap();
    recipe.demand = 2;
    recipe.price_multiplier = 0.2;
    recipe.special_price = -1;
    recipe.villager_experience = 10;
    recipe
        .set_ingredients(vec![cost.clone(), item("paper", 2)])
        .unwrap();
    assert_eq!(recipe.adjusted_ingredient().unwrap().amount(), 6);
    let mut first = item("emerald", 8);
    let mut second = item("paper", 3);
    assert_eq!(
        recipe.trade(&mut first, &mut second),
        Err(InventoryError::InvalidTrade)
    );
    assert_eq!((first.amount(), second.amount(), recipe.uses), (8, 3, 0));
    first.set_item_meta(Some(&meta)).unwrap();
    let result = recipe.trade(&mut first, &mut second).unwrap();
    assert_eq!((first.amount(), second.amount(), recipe.uses), (2, 1, 1));
    assert_eq!(result.item, item("diamond", 1));
    assert_eq!(result.villager_experience, 10);
    assert!(recipe.is_out_of_stock());
}

#[test]
fn merchant_view_releases_trader_when_inventory_is_removed() {
    let mut store = InventoryStore::default();
    let first = store.create(InventoryType::Player);
    let second = store.create(InventoryType::Player);
    let merchant = CraftMerchantCustom::new(&mut store, Some("Shop".into())).0;
    let builder = CraftMerchantInventoryViewBuilder::new(merchant);
    let first = builder.build(&mut store, 1, first).unwrap().view();
    let second = builder.build(&mut store, 2, second).unwrap().view();
    first.open(&mut store, true).unwrap();
    assert_eq!(merchant.trader(&store), Ok(Some(1)));
    assert_eq!(
        second.open(&mut store, true),
        Err(InventoryError::AlreadyTrading)
    );
    store.remove(first.top(&store).unwrap()).unwrap();
    assert_eq!(merchant.trader(&store), Ok(None));
    second.open(&mut store, true).unwrap();
    assert_eq!(merchant.trader(&store), Ok(Some(2)));
    assert_eq!(second.close(&mut store), Ok(true));
    assert_eq!(merchant.trader(&store), Ok(None));
}

#[test]
fn block_state_metadata_reprojects_only_for_the_same_material() {
    let chest = material("chest");
    let barrel = material("barrel");
    let mut meta = CraftItemFactory.get_item_meta(&chest).unwrap();
    meta.set_component("container", ComponentValue::List(vec!["diamond".into()]));
    meta.set_display_name(Some("Storage".into()));
    let same = CraftItemFactory.as_meta_for(&meta, &chest).unwrap();
    assert_eq!(same, meta);
    let other = CraftItemFactory.as_meta_for(&meta, &barrel).unwrap();
    assert_eq!(other.component("container"), None);
    assert_eq!(other.display_name(), Some("Storage"));
    let configuration = SerializableMeta::serialize(&meta);
    assert_eq!(configuration.get("blockMaterial"), Some(&"CHEST".into()));
    assert_eq!(
        SerializableMeta::deserialize(configuration)
            .unwrap()
            .material(),
        Some(&chest)
    );
}

#[test]
fn typed_projection_validates_book_firework_and_bottle_limits() {
    let mut book = CraftMetaBook::default();
    book.set_pages((0..101).map(|_| "x".repeat(1025)));
    assert_eq!(book.pages().count(), 100);
    assert_eq!(book.pages().next().unwrap().len(), 1024);
    let signed = CraftItemFactory
        .as_meta_for(&book, &material("written_book"))
        .unwrap();
    let mut signed = CraftMetaBookSigned::try_from(signed).unwrap();
    assert_eq!(signed.pages().count(), 100);
    assert_eq!(
        signed.set_title(Some("x".repeat(33))),
        Err(InventoryError::InvalidComponent)
    );
    signed.set_title(Some("Title".into())).unwrap();
    assert_eq!(
        SerializableMeta::deserialize(SerializableMeta::serialize(&signed)),
        Ok(signed.into_meta())
    );
    let mut firework = CraftMetaFirework::default();
    firework.set_power(255).unwrap();
    assert_eq!(
        firework.set_power(256),
        Err(InventoryError::InvalidComponent)
    );
    assert_eq!(firework.power(), Some(255));
    assert_eq!(
        firework.set_effects(vec![true.into(); 257]),
        Err(InventoryError::InvalidComponent)
    );
    let mut bottle = CraftMetaOminousBottle::default();
    assert_eq!(bottle.amplifier(), None);
    bottle.set_amplifier(4).unwrap();
    assert_eq!(
        bottle.set_amplifier(5),
        Err(InventoryError::InvalidComponent)
    );
    assert_eq!(bottle.amplifier(), Some(4));
}

#[test]
fn location_builder_reuses_the_crafter_grid_and_owns_its_result() {
    let mut store = InventoryStore::default();
    let location = Location {
        world: 1,
        x: 0,
        y: 64,
        z: 0,
    };
    let block = store
        .create_block(InventoryType::Crafter, location)
        .unwrap();
    assert_eq!(
        store.create_block(InventoryType::Crafter, location),
        Ok(block)
    );
    assert_eq!(
        store.create_block(InventoryType::Chest, location),
        Err(InventoryError::WrongInventoryType)
    );
    assert_eq!(block.inventory.size(&store), Ok(9));
    let player = store.create(InventoryType::Player);
    let view = CraftBlockEntityInventoryViewBuilder::new(InventoryType::Crafter)
        .location(location)
        .build(&mut store, 1, player)
        .unwrap();
    assert_eq!(view.top(&store).unwrap().size(&store), Ok(10));
    view.set_item(&mut store, 0, Some(item("coal", 1))).unwrap();
    view.set_item(&mut store, 45, Some(item("torch", 4)))
        .unwrap();
    assert_eq!(
        block.inventory.get_item(&store, 0),
        Ok(Some(item("coal", 1)))
    );
    assert_eq!(view.get_item(&store, 45), Ok(Some(item("torch", 4))));
    store.remove(block.inventory).unwrap();
    assert_eq!(view.top(&store), Err(InventoryError::MissingView));
}
