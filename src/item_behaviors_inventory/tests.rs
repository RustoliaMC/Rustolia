use super::*;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

fn stack(id: ItemId, count: u32) -> ItemStack {
    ItemStack::new(id, count)
}

#[test]
fn built_in_registry_has_contiguous_protocol_ids_and_block_aliases() {
    assert_eq!(Items::all().len(), 1658);
    for (index, item) in Items::all().iter().enumerate() {
        assert_eq!(usize::from(item.id.protocol_id()), index);
        assert_eq!(Items::by_id(index as i32).id, item.id);
        assert_eq!(Items::by_name(&item.canonical_name()).unwrap().id, item.id);
        assert!(item.max_stack_size <= Item::ABSOLUTE_MAX_STACK_SIZE);
        for block in &item.block_names {
            assert_eq!(Items::by_block(block).id, item.id);
        }
    }
    assert_eq!(Items::by_id(-1).id, ItemId::AIR);
    assert_eq!(Items::by_id(1658).id, ItemId::AIR);
    assert_eq!(Items::by_block("minecraft:water").id, ItemId::AIR);
    assert_eq!(
        Items::by_block("minecraft:oak_wall_sign").id,
        ItemId::OAK_SIGN
    );
    assert_eq!(
        Items::by_name("poplar_planks").unwrap().id,
        ItemId::POPLAR_PLANKS
    );
    assert_eq!(Items::by_name("copper_pickaxe").unwrap().max_damage, 190);
    assert_eq!(Items::by_name("cake").unwrap().crafting_remainder, None);
    assert_eq!(
        Items::by_name("milk_bucket").unwrap().crafting_remainder,
        Some(ItemId::BUCKET)
    );
    assert!(AirItem::stack().is_empty());
    assert_eq!(
        AirItem::item().component("item_name"),
        Some("{\"translate\":\"block.minecraft.air\"}")
    );
    assert_eq!(
        ItemId::POTION
            .item()
            .default_instance()
            .component("potion_contents"),
        Some("{\"potion\":\"minecraft:water\"}")
    );
    assert_eq!(
        ItemId::TIPPED_ARROW
            .item()
            .default_instance()
            .component("potion_contents"),
        Some("{\"potion\":\"minecraft:poison\"}")
    );
    assert_eq!(stack(ItemId::APPLE, 1).base_use(), BaseItemUse::Consume);
    assert_eq!(stack(ItemId::BOW, 1).use_duration(), 72_000);
    assert_eq!(stack(ItemId::CROSSBOW, 1).use_animation(), "crossbow");
}

#[test]
fn dye_colors_match_all_canvas_palettes() {
    let expected = [
        (16383998, 15790320, 16777215, 8),
        (16351261, 15435844, 16738335, 15),
        (13061821, 12801229, 16711935, 16),
        (3847130, 6719955, 10141901, 17),
        (16701501, 14602026, 16776960, 18),
        (8439583, 4312372, 12582656, 19),
        (15961002, 14188952, 16738740, 20),
        (4673362, 4408131, 8421504, 21),
        (10329495, 11250603, 13882323, 22),
        (1481884, 2651799, 65535, 23),
        (8991416, 8073150, 10494192, 24),
        (3949738, 2437522, 255, 25),
        (8606770, 5320730, 9127187, 26),
        (6192150, 3887386, 65280, 27),
        (11546150, 11743532, 16711680, 28),
        (1908001, 1973019, 0, 29),
    ];
    for (index, (diffuse, firework, text, map)) in expected.into_iter().enumerate() {
        let dye = DyeColor::by_id(index as i32);
        assert_eq!(usize::from(dye.id()), index);
        assert_eq!(DyeColor::by_name(dye.name()), Some(dye));
        assert_eq!(DyeColor::by_firework_color(firework), Some(dye));
        assert_eq!(dye.texture_diffuse_color(), 0xff00_0000 | diffuse);
        assert_eq!(dye.text_color(), 0xff00_0000 | text);
        assert_eq!(dye.palette().map_color_id, map);
        assert_eq!(dye.palette().terracotta_map_color_id, 36 + index as u8);
    }
    assert_eq!(DyeColor::by_id(-1), DyeColor::White);
    assert_eq!(DyeColor::by_id(16), DyeColor::White);
    assert_eq!(DyeColor::by_firework_color(0), None);
}

#[test]
fn named_enums_and_instrument_validate_inputs() {
    assert_eq!(Rarity::by_name("epic").unwrap().color(), "light_purple");
    assert_eq!(Rarity::by_id(i32::MAX), Rarity::Common);
    assert_eq!(SwingAnimationType::by_id(2), SwingAnimationType::Stab);
    assert_eq!(SwingAnimationType::by_name("hit"), None);
    assert_eq!(ItemDisplayContext::by_id(9), ItemDisplayContext::OnShelf);
    assert_eq!(ItemDisplayContext::by_id(-1), ItemDisplayContext::None);
    assert!(ItemDisplayContext::FirstPersonRightHand.first_person());
    assert!(ItemDisplayContext::ThirdPersonLeftHand.left_hand());
    const { assert!(!TooltipFlag::NORMAL.advanced) };
    assert!(TooltipFlag::ADVANCED.as_creative().creative);
    let instrument = |duration, range| {
        Instrument::new(
            "minecraft:item.goat_horn.sound.0".into(),
            duration,
            range,
            0,
            "Ponder".into(),
        )
    };
    assert!(instrument(7.0, 256.0).is_some());
    assert!(instrument(f32::NAN, 256.0).is_none());
    assert!(instrument(7.0, 0.0).is_none());
}

#[test]
fn tool_tiers_and_rule_order_match_canvas() {
    let tiers = [
        (ToolMaterial::WOOD, 59, 2.0, 0.0, 15),
        (ToolMaterial::STONE, 131, 4.0, 1.0, 5),
        (ToolMaterial::COPPER, 190, 5.0, 1.0, 13),
        (ToolMaterial::IRON, 250, 6.0, 2.0, 14),
        (ToolMaterial::DIAMOND, 1561, 8.0, 3.0, 10),
        (ToolMaterial::GOLD, 32, 12.0, 0.0, 22),
        (ToolMaterial::NETHERITE, 2031, 9.0, 4.0, 15),
    ];
    for (tier, durability, speed, attack, enchantment) in tiers {
        assert_eq!(
            (
                tier.durability,
                tier.speed,
                tier.attack_damage_bonus,
                tier.enchantment_value
            ),
            (durability, speed, attack, enchantment)
        );
        let tool = tier.tool("minecraft:mineable/pickaxe", 1.0, -2.8, 0.0);
        assert_eq!(tool.rules[0].correct_for_drops, Some(false));
        assert_eq!(tool.rules[1].speed, Some(speed));
        assert_eq!(tool.attack_damage, attack + 1.0);
        assert_eq!(tool.damage_per_attack, 2);
        let sword = tier.sword(3.0, -2.4);
        assert_eq!(sword.rules[0].block, "minecraft:cobweb");
        assert_eq!(sword.rules[1].speed, Some(f32::MAX));
        assert!(!sword.can_destroy_in_creative);
    }
    assert_eq!(
        ToolMaterial::COPPER.repair_items,
        "minecraft:copper_tool_materials"
    );
}

#[test]
fn stack_template_applies_template_patch_last_and_validates_stack() {
    let mut template_patch = ComponentPatch::new();
    template_patch.set("minecraft:max_stack_size", "12");
    let template = ItemStackTemplate::new(ItemId::STONE, 12, template_patch).unwrap();
    let mut extra = ComponentPatch::new();
    extra.set("max_stack_size", "2");
    extra.set("custom_name", "\"Test\"");
    let item = template.apply(12, &extra);
    assert_eq!(item.max_stack_size(), 12);
    assert_eq!(item.component("minecraft:custom_name"), Some("\"Test\""));
    assert!(template.with_count(13).unwrap().create().is_empty());
    assert_eq!(template.with_count(0), Err(TemplateError::Empty));
    assert_eq!(
        ItemStackTemplate::from_encoded(ItemId::STONE, 100, ComponentPatch::new()),
        Err(TemplateError::CountOutsideCodecRange)
    );
    assert_eq!(
        ItemStackTemplate::from_stack(&ItemStack::EMPTY),
        Err(TemplateError::Empty)
    );
    assert_eq!(item.count(), 12);
}

#[test]
fn ordered_set_compares_item_and_effective_components() {
    let first = stack(ItemId::STONE, 2);
    let second = stack(ItemId::DIRT, 1);
    let mut same = first.copy_with_count(17);
    same.patch_mut().set("minecraft:max_stack_size", "64");
    let mut different = first.clone();
    different.patch_mut().remove("item_name");

    let mut set = ItemStackLinkedSet::default();
    assert!(set.insert(first.clone()));
    assert!(set.insert(second.clone()));
    assert!(!set.insert(same));
    assert!(set.insert(different.clone()));
    assert_eq!(set.as_slice(), &[first, second, different]);
}

#[test]
fn providers_find_cycle_restart_and_use_fallback() {
    let stone = stack(ItemId::STONE, 1);
    let dirt = stack(ItemId::DIRT, 1);
    let mut provider =
        ArrayItemProvider::new(vec![ItemStack::EMPTY, stone.clone()]).or_else_provide(dirt.clone());
    assert!(provider.find_next_non_empty());
    assert_eq!(provider.peek(), Some(&stone));
    assert_eq!(provider.next(), Some(stone.clone()));
    assert_eq!(provider.next(), Some(dirt.clone()));
    assert_eq!(provider.next(), Some(dirt.clone()));
    provider.restart();
    assert_eq!(provider.next(), Some(ItemStack::EMPTY));

    let mut cycled = ArrayItemProvider::cycle(vec![stone.clone(), dirt.clone()]);
    assert_eq!(cycled.next(), Some(stone.clone()));
    assert!(cycled.find_next(&mut |stack| stack.item_id() == ItemId::STONE));
    assert_eq!(cycled.next(), Some(stone));
    assert_eq!(cycled.next(), Some(dirt));
    assert!(!ArrayItemProvider::cycle(Vec::new()).has_next());
}

#[test]
fn adventure_mode_checks_block_properties_and_entity_data() {
    let properties = BTreeMap::from([("facing".into(), "east".into())]);
    let entity_data = BTreeMap::from([("custom_name".into(), "Example".into())]);
    let rule = BlockPredicate {
        blocks: Some(vec!["minecraft:chest".into(), "minecraft:barrel".into()]),
        properties: properties.clone(),
        entity_data: Some(entity_data.clone()),
    };
    let predicate = AdventureModePredicate::new(vec![rule.clone(), rule]).unwrap();
    assert_eq!(
        predicate.tooltip(),
        AdventureTooltip::Blocks(vec!["minecraft:chest", "minecraft:barrel"])
    );
    let view = BlockInWorld {
        block: "minecraft:chest",
        properties: &properties,
        entity_data: Some(&entity_data),
    };
    assert!(predicate.test(&view));
    assert!(!predicate.test(&BlockInWorld {
        entity_data: None,
        ..view
    }));
    assert_eq!(
        AdventureModePredicate::new(vec![BlockPredicate::default()])
            .unwrap()
            .tooltip(),
        AdventureTooltip::Unknown
    );
}

#[test]
fn creative_tabs_match_bootstrap_layout_permissions_and_search() {
    let regular = CreativeModeTabs::vanilla(false);
    let operator = CreativeModeTabs::vanilla(true);
    assert_eq!(regular.all_tabs().len(), 14);
    assert_eq!(regular.tabs().count(), 13);
    assert_eq!(operator.tabs().count(), 14);
    assert_eq!(regular.default_tab().unwrap().icon, ItemId::BRICKS);
    assert_eq!(operator.search_tab().unwrap().display_items().len(), 2034);
    assert_eq!(
        regular.by_name("op_blocks").unwrap().display_items().len(),
        0
    );
    assert!(
        !regular
            .search_tab()
            .unwrap()
            .contains(&stack(ItemId::DEBUG_STICK, 1))
    );
    assert!(
        operator
            .search_tab()
            .unwrap()
            .contains(&stack(ItemId::DEBUG_STICK, 1))
    );
    assert!(!regular.by_name("inventory").unwrap().can_scroll);
    let mut tab = CreativeModeTab::category("test", TabRow::Top, 0, "test", ItemId::STONE);
    assert_eq!(
        tab.add(stack(ItemId::STONE, 2), TabVisibility::ParentOnly, |_| true),
        Err(CreativeTabError::StackSize)
    );
    tab.add(stack(ItemId::STONE, 1), TabVisibility::ParentOnly, |_| true)
        .unwrap();
    assert!(!tab.contains(&stack(ItemId::STONE, 1)));
    assert_eq!(
        tab.add(
            stack(ItemId::STONE, 1),
            TabVisibility::ParentAndSearch,
            |_| true
        ),
        Err(CreativeTabError::DuplicateStack)
    );
}

#[test]
fn mace_handles_thresholds_canvas_config_and_invalid_distances() {
    for (distance, bonus) in [
        (0.0, 0.0),
        (1.5, 6.0),
        (3.0, 12.0),
        (4.0, 14.0),
        (8.0, 22.0),
        (10.0, 24.0),
    ] {
        assert_eq!(MaceItem::smash_bonus(distance), bonus);
    }
    for distance in [-1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(MaceItem::smash_bonus(distance), 0.0);
        assert!(!MaceItem::can_smash_attack(distance, false));
    }
    assert!(!MaceItem::can_smash_attack(1.5, false));
    assert!(!MaceItem::can_smash_attack(10.0, true));
    assert_eq!(
        MaceItem::attack_damage_bonus(10.0, false, false, Some(4.0), 0.5),
        16.0
    );
    assert_eq!(
        MaceItem::attack_damage_bonus(10.0, false, true, None, 0.0),
        4.0
    );
}

#[test]
fn bow_and_crossbow_guard_charge_inputs_and_port_draw_and_spread() {
    assert_eq!(BowItem::get_power_for_time(10), 1.25 / 3.0);
    assert_eq!(BowItem::get_power_for_time(20), 1.0);
    assert_eq!(BowItem::get_power_for_time(i32::MIN), 0.0);
    assert!(BowItem::release(2).is_none());
    assert_eq!(BowItem::release(20).unwrap().speed, 3.0);
    assert_eq!(
        (0..=5)
            .map(CrossbowItem::get_charge_duration)
            .collect::<Vec<_>>(),
        [25, 20, 15, 10, 5, 0]
    );
    assert_eq!(CrossbowItem::charge_duration_from_seconds(0.499), 9);
    assert_eq!(CrossbowItem::charge_duration_from_seconds(f32::INFINITY), 0);
    assert_eq!(CrossbowItem::charge_duration_from_seconds(f32::NAN), 0);
    assert_eq!(CrossbowItem::power_for_time(0, 0), 0.0);
    assert_eq!(CrossbowItem::power_for_time(1, 0), 1.0);

    let mut weapon = CrossbowItem::default();
    let mut ammo = stack(ItemId::ARROW, 2);
    assert_eq!(weapon.use_action(true), CrossbowUse::Charge);
    assert_eq!(
        weapon.load_tick(5, 0, &mut ammo, 3, 1),
        [CrossbowLoadingSound::Start]
    );
    assert_eq!(
        weapon.load_tick(13, 0, &mut ammo, 3, 1),
        [CrossbowLoadingSound::Middle]
    );
    assert_eq!(
        weapon.load_tick(25, 0, &mut ammo, 3, 1),
        [CrossbowLoadingSound::End]
    );
    assert_eq!(ammo.count(), 1);
    assert!(weapon.release(25, 25));
    assert_eq!(weapon.use_action(false), CrossbowUse::Fire);
    let shots = weapon.take_projectiles();
    assert!(!weapon.is_charged());
    assert_eq!(shots.len(), 3);
    assert!(shots[0].component("intangible_projectile").is_none());
    assert!(shots[1].component("intangible_projectile").is_some());
    assert_eq!(
        ProjectileWeaponItem::spread(&shots, 10.0),
        [(0, 0.0), (1, -10.0), (2, 10.0)]
    );
    assert_eq!(
        ProjectileWeaponItem::spread(&shots[..2], 10.0),
        [(0, 10.0), (1, -10.0)]
    );
    let rocket = stack(ItemId::FIREWORK_ROCKET, 1);
    assert!(ProjectileWeaponItem::Crossbow.supports(&rocket, true));
    assert!(!ProjectileWeaponItem::Crossbow.supports(&rocket, false));
    assert_eq!(
        CrossbowItem::shooting_power(std::slice::from_ref(&rocket)),
        1.6
    );
    assert_eq!(CrossbowItem::durability_use(&rocket), 3);
}

#[test]
fn wind_charge_matches_throw_and_dispenser_settings() {
    let item = stack(ItemId::WIND_CHARGE, 3);
    let wind = ProjectileItem::for_item(item.item()).unwrap();
    let throw = wind.throw_config().unwrap();
    assert_eq!(throw.cooldown_ticks, 10);
    assert_eq!(
        throw.velocity(0.0, 0.0, [0.5, 2.0, 0.25], true, true, || 0.5),
        [0.5, 0.0, 1.75]
    );
    assert_eq!(wind.dispense_config().unwrap().event, Some(1051));
    let spawn = wind
        .dispense(&item, [1.0, 2.0, 3.0], Direction::East, || 0.5)
        .unwrap();
    assert_eq!(spawn.kind, ProjectileKind::WindCharge);
    assert_eq!(spawn.position, [2.0, 2.0, 3.0]);
    assert_eq!(spawn.velocity, [1.0, 0.0, 0.0]);
    assert_eq!(spawn.payload.count(), 1);
    let values = [1.0, 0.0, 0.5, 0.5, 0.0, 1.0];
    let mut rng = values.into_iter();
    let velocity = WindChargeItem::dispensed_velocity(Direction::Up, || rng.next().unwrap());
    assert_eq!(velocity, [0.11485000000000001, 1.0, -0.11485000000000001]);
    assert_eq!(ProjectileItem::EnderpearlItem.dispense_config(), None);
    assert_eq!(
        ProjectileItem::SplashPotionItem.throw_config(),
        Some(ThrowablePotionItem::THROW)
    );
}

#[test]
fn debug_stick_remembers_property_per_block_and_cycles_both_ways() {
    let mut stick = DebugStickItem::default();
    let mut properties = [
        DebugProperty {
            name: "axis".into(),
            values: vec!["x".into(), "y".into(), "z".into()],
            value: "z".into(),
        },
        DebugProperty {
            name: "waterlogged".into(),
            values: vec!["true".into(), "false".into()],
            value: "false".into(),
        },
    ];
    let id = "minecraft:test";
    let allowed = DebugStickPermissions {
        game_master: true,
        ..DebugStickPermissions::default()
    };
    assert_eq!(
        stick.interact(
            id,
            &mut properties,
            false,
            false,
            DebugStickPermissions::default()
        ),
        DebugStickOutcome::Denied
    );
    assert_eq!(
        stick.interact(id, &mut [], true, false, allowed),
        DebugStickOutcome::NoProperties
    );
    assert_eq!(
        stick.interact(id, &mut properties, true, false, allowed),
        DebugStickOutcome::Updated {
            property: "axis".into(),
            value: "x".into()
        }
    );
    stick.interact(id, &mut properties, false, true, allowed);
    assert_eq!(stick.selected_property(id), Some("waterlogged"));
    assert_eq!(stick.selected_property("minecraft:other"), None);
    stick.interact(id, &mut properties, true, true, allowed);
    assert_eq!(properties[1].value, "true");
    stick.interact(id, &mut properties, false, false, allowed);
    assert_eq!(stick.selected_property(id), Some("axis"));
}

#[test]
fn slot_collections_limit_selected_slots_and_count_successful_writes() {
    let first = Rc::new(OwnedSlot::new(stack(ItemId::STONE, 1), |_| false));
    let second = Rc::new(OwnedSlot::new(ItemStack::EMPTY, |_| true));
    let third = Rc::new(OwnedSlot::new(stack(ItemId::DIRT, 1), |_| true));
    let slots = SlotCollection::concat(vec![
        SlotCollection::of(vec![first.clone(), second.clone()]),
        SlotCollection::of(vec![third.clone()]),
    ]);
    assert_eq!(slots.size(), 3);
    let tracked = Rc::new(Cell::new(0));
    let mut items = ArrayItemProvider::new(vec![stack(ItemId::APPLE, 2), stack(ItemId::APPLE, 5)]);
    let selected = SlotSelector::non_empty().tracking(tracked.clone()).limit(1);
    assert_eq!(slots.replace_slot_items(&mut items, selected), 0);
    assert_eq!(tracked.get(), 1);
    assert_eq!(items.peek().unwrap().count(), 5);
    assert_eq!(third.get().item_id(), ItemId::DIRT);
    assert_eq!(
        slots
            .clone()
            .filter(ItemStack::is_empty)
            .replace_slot_items(&mut items, SlotSelector::default()),
        1
    );
    assert_eq!(second.get().count(), 5);

    let mut modifier = CountingModifier::new(|old: ItemStack| old.copy_with_count(old.count() + 1));
    slots.modify_slots(SlotSelector::default().limit(0), |slot| {
        modifier.accept(slot)
    });
    assert_eq!(modifier.updated_count(), 0);
    slots.modify_slots(SlotSelector::default(), |slot| modifier.accept(slot));
    assert_eq!(modifier.updated_count(), 2);

    let child = Rc::new(OwnedSlot::new(stack(ItemId::BOW, 1), |_| true));
    let source = TransformedSlotSource {
        source: |_: &()| slots.clone(),
        transform: |slots: SlotCollection<'static>| slots.limit(1),
    };
    assert_eq!(source.provide(&()).size(), 1);
    let mapped = slots.flat_map(move |_| SlotCollection::of(vec![child.clone()]));
    assert_eq!(mapped.item_copies().count(), 3);
}

#[test]
fn combiner_requires_contiguous_indexes_and_result() {
    let builder = ItemCombinerMenuSlotDefinition::builder;
    assert!(matches!(
        builder().build(),
        Err(SlotDefinitionError::MissingInput)
    ));
    assert!(matches!(
        builder().with_slot(0, 1, 2, |_| true).build(),
        Err(SlotDefinitionError::MissingResult)
    ));
    assert!(matches!(
        builder()
            .with_slot(1, 1, 2, |_| true)
            .with_result_slot(1, 0, 0)
            .build(),
        Err(SlotDefinitionError::NonContiguousInput {
            expected: 0,
            actual: 1
        })
    ));
    assert!(matches!(
        builder()
            .with_slot(0, 1, 2, |_| true)
            .with_result_slot(2, 0, 0)
            .build(),
        Err(SlotDefinitionError::ResultIndex {
            expected: 1,
            actual: 2
        })
    ));
    let definition = builder()
        .with_slot(0, 10, 20, |stack| stack.item_id() == ItemId::STONE)
        .with_result_slot(1, 30, 40)
        .build()
        .unwrap();
    assert!(
        definition
            .slot(0)
            .unwrap()
            .may_place(&stack(ItemId::STONE, 1))
    );
    assert!(definition.slot(1).is_none());
    assert_eq!(definition.result_slot_index(), 1);
    assert!(!definition.result_slot().may_place(&stack(ItemId::STONE, 1)));
}

#[test]
fn transient_grid_preserves_dimensions_and_only_notifies_canvas_mutations() {
    assert!(TransientCraftingContainer::new(usize::MAX, 2).is_none());
    let mut grid = TransientCraftingContainer::new(3, 2).unwrap();
    let changes = Cell::new(0);
    let changed = |_: &TransientCraftingContainer| changes.set(changes.get() + 1);
    assert_eq!(grid.slot_index(2, 1), Some(5));
    assert_eq!(grid.slot_index(3, 0), None);
    assert!(grid.set_item(5, stack(ItemId::STONE, 4), changed));
    assert!(!grid.set_item(6, stack(ItemId::STONE, 4), changed));
    assert_eq!(grid.remove_item(5, 0, changed), ItemStack::EMPTY);
    assert_eq!(grid.remove_item(5, 2, changed).count(), 2);
    assert_eq!(changes.get(), 2);
    assert!(grid.get_item(usize::MAX).is_empty());

    let positioned = grid.as_positioned_craft_input();
    assert_eq!((positioned.left, positioned.top), (2, 1));
    assert_eq!((positioned.input.width, positioned.input.height), (1, 1));
    let mut counts = StackedContents::default();
    grid.fill_stacked_contents(&mut counts);
    assert_eq!(counts.count(ItemId::STONE), 2);

    assert_eq!(grid.remove_item_no_update(5).count(), 2);
    grid.clear_content();
    assert_eq!(grid.items().len(), 6);
    assert!(grid.is_empty());
    assert_eq!(changes.get(), 2);
}

#[test]
fn menus_track_recipes_data_and_level_access() {
    let mut menu = AbstractCraftingMenu::new(3, 2).unwrap();
    let recipe = CraftingRecipeUse {
        id: "minecraft:test".into(),
        special: false,
    };
    assert!(!menu.try_set_used_recipe(recipe.clone(), true, |_| false));
    assert!(menu.try_set_used_recipe(recipe.clone(), true, |_| true));
    let events = RefCell::new(Vec::new());
    menu.award_used_recipes(
        &[],
        |recipe, _| events.borrow_mut().push(recipe.id.clone()),
        |_| events.borrow_mut().push("award".into()),
    );
    assert_eq!(events.into_inner(), ["minecraft:test", "award"]);
    assert!(menu.used_recipe().is_none());
    assert_eq!(menu.grid_positions(10, 12).last(), Some((5, 46, 30)));
    let world = ContainerLevelAccess::create("overworld", [0, 64, 0]);
    assert_eq!(world.evaluate(|_, pos| pos[1]), Some(64));
    assert_eq!(
        ContainerLevelAccess::<&str>::Null.evaluate(|_, _| unreachable!()),
        None::<()>
    );
    let mut data = SimpleContainerData::new(2).unwrap();
    assert_eq!(data.get(0), Some(0));
    assert!(data.set(1, 44));
    assert!(!data.set(2, 44));
    assert_eq!(data.get(1), Some(44));
}

#[test]
fn equipment_and_shulker_slots_enforce_placement_and_pickup() {
    let armor = ArmorSlot {
        slot: EquipmentSlot::Head,
        index: 0,
        x: 0,
        y: 0,
        empty_icon: None,
    };
    let helmet = stack(ItemId::COPPER_HELMET, 1);
    assert!(armor.may_place(&helmet, |_| true, |_| true));
    assert!(!armor.may_place(&helmet, |_| false, |_| true));
    assert!(!armor.may_place(&helmet, |_| true, |_| false));
    assert!(!armor.may_place(&stack(ItemId::COPPER_BOOTS, 1), |_| true, |_| true));
    assert!(!armor.may_pickup(&helmet, false, true, true));
    assert!(armor.may_pickup(&helmet, true, true, true));
    assert!(!armor.may_pickup(&helmet, true, true, false));
    let mut contents = [ItemStack::EMPTY];
    assert!(
        armor.set_by_player(&mut contents, helmet.clone(), |slot, before, after| {
            assert_eq!(slot, EquipmentSlot::Head);
            assert!(before.is_empty());
            assert_eq!(after, &helmet);
        })
    );
    assert_eq!(contents, [helmet]);
    let shulker = ShulkerBoxSlot {
        index: 0,
        x: 0,
        y: 0,
    };
    assert!(!shulker.may_place(&stack(ItemId::RED_SHULKER_BOX, 1)));
    assert!(shulker.may_place(&stack(ItemId::BUNDLE, 1)));
}

#[test]
fn bundle_tooltip_preserves_order_counts_and_selection() {
    let stone = ItemStackTemplate::from_stack(&stack(ItemId::STONE, 4)).unwrap();
    let apple = ItemStackTemplate::from_stack(&stack(ItemId::APPLE, 1)).unwrap();
    let bundle = BundleContents::new(vec![stone.clone(), apple.clone()], Some(1)).unwrap();
    let tooltip = BundleTooltip { contents: bundle };
    let _: &dyn TooltipComponent = &tooltip;
    assert_eq!(tooltip.contents.items(), &[stone.clone(), apple.clone()]);
    assert_eq!(tooltip.contents.selected_item(), Some(&apple));
    assert_eq!(tooltip.contents.number_of_items_to_show(), 2);
    assert_eq!(
        BundleContents::new(vec![stone.clone(); 13], None)
            .unwrap()
            .number_of_items_to_show(),
        8
    );
    assert!(BundleContents::new(vec![stone; 257], None).is_none());
    assert!(BundleContents::new(Vec::new(), Some(0)).is_none());
}

#[test]
fn world_actions_keep_canvas_offsets_costs_and_replacement_rules() {
    assert_eq!(BannerItem::color(ItemId::CYAN_BANNER), Some(DyeColor::Cyan));
    assert_eq!(
        DyeItem::color(&stack(ItemId::BLUE_DYE, 1)),
        Some(DyeColor::Blue)
    );
    assert_eq!(
        MinecartItem::spawn_position([4, 3, 2], true),
        [4.5, 3.5625, 2.5]
    );
    assert_eq!(
        EndCrystalItem::placement("minecraft:bedrock", [3, 4, 5], true, false),
        Some([3.5, 5.0, 5.5])
    );
    assert_eq!(EnderEyeItem::portal_blocks([0, 2, 0]).count(), 9);
    assert_eq!(
        FireworkRocketItem::placement_pos([0.0; 3], Direction::North),
        [0.0, 0.0, -0.15]
    );
    assert_eq!(
        ScaffoldingBlockItem::placement([0, 64, 0], true, 0, Direction::East, |[x, _, _]| Some(
            if x < 7 {
                ScaffoldingCell::Scaffolding
            } else {
                ScaffoldingCell::Replaceable
            }
        )),
        Some([7, 64, 0])
    );
    assert_eq!(
        HoneycombItem::waxed_block("minecraft:oxidized_copper_grate").as_deref(),
        Some("minecraft:waxed_oxidized_copper_grate")
    );
    assert_eq!(HoneycombItem::waxed_block("minecraft:iron_block"), None);
    assert_eq!(
        FoodOnAStickItem::Carrot.boost_damage("minecraft:pig", true, true, || true),
        Some(7)
    );
    assert_eq!(
        PlayerHeadItem::display_name(Some("Steve")),
        ("block.minecraft.player_head.named", Some("Steve"))
    );
    assert_eq!(
        SmithingTemplateItem::NetheriteUpgrade.base_icons().count(),
        11
    );
}

#[test]
fn cancelled_launches_and_loads_keep_ammo_and_free_loads_still_charge() {
    let origin = ThrowOrigin {
        position: [0.0, 65.62, 0.0],
        pitch: 0.0,
        yaw: 0.0,
        motion: [0.0; 3],
        on_ground: true,
        inherit_velocity: true,
    };
    let mut wind_charges = stack(ItemId::WIND_CHARGE, 2);
    let wind = ProjectileItem::WindChargeItem;
    assert_eq!(
        wind.launch(&mut wind_charges, origin, false, || 0.5, |_| None),
        InteractionResult::Fail
    );
    assert_eq!(wind_charges.count(), 2);
    assert_eq!(
        wind.launch(
            &mut wind_charges,
            origin,
            false,
            || 0.5,
            |spawn| {
                assert_eq!(spawn.velocity, [0.0, 0.0, 1.5]);
                assert_eq!(spawn.position, origin.position);
                Some(true)
            }
        ),
        InteractionResult::Success
    );
    assert_eq!(wind_charges.count(), 1);

    let mut arrow = stack(ItemId::ARROW, 1);
    let mut crossbow = CrossbowItem::default();
    crossbow.load_tick_with_event(10, 3, &mut arrow, 1, 1, || None);
    assert!(!crossbow.is_charged());
    let sounds = crossbow.load_tick_with_event(10, 3, &mut arrow, 1, 1, || Some(false));
    assert!(sounds.is_empty());
    assert_eq!(arrow.count(), 1);
    assert!(crossbow.is_charged());
    assert!(
        crossbow.take_projectiles()[0]
            .component("intangible_projectile")
            .is_some()
    );
}

#[test]
fn crossbow_trajectory_and_mace_impact_match_game_rules() {
    let shot =
        CrossbowItem::shot_velocity([0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 10.0, 3.15, 1.0, || 0.5);
    assert!((shot[0] - 0.54699).abs() < 0.0001);
    assert_eq!(shot[1], 0.0);
    assert!(shot[2] > 3.0);
    let muted = MaceItem::impact([0.0, 12.0, 0.0], None, true, 6.0, false, SmashEvent::Deny);
    assert!(muted.is_none());
    let impact = MaceItem::impact(
        [0.0, 12.0, 0.0],
        Some([0.0, 11.0, 0.0]),
        true,
        6.0,
        false,
        SmashEvent::Default,
    )
    .unwrap();
    assert_eq!(impact.sound, "minecraft:item.mace.smash_ground_heavy");
    assert_eq!(impact.impact_position, [0.0, 11.0, 0.0]);
    assert!(impact.reset_fall_distance);
}

#[test]
fn creative_search_matches_canvas_order_and_component_variants() {
    for (permissions, expected_len, expected_digest) in [
        (false, 2000, 0x60cf_3db1_963e_ea22_u64),
        (true, 2034, 0xf1ae_5b5a_5da8_074f_u64),
    ] {
        let tabs = CreativeModeTabs::vanilla(permissions);
        let search = tabs.search_tab().unwrap().display_items();
        assert_eq!(search.len(), expected_len);
        let mut digest = 0xcbf2_9ce4_8422_2325_u64;
        let mut extend = |bytes: &[u8]| {
            for byte in bytes {
                digest = (digest ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3);
            }
        };
        for stack in search {
            extend(&stack.item_id().protocol_id().to_le_bytes());
            for (key, value) in stack.patch().entries() {
                extend(key.as_bytes());
                extend(b"=");
                extend(value.unwrap_or("{}").as_bytes());
            }
            extend(b"\n");
        }
        assert_eq!(digest, expected_digest);
    }
}
