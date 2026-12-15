use super::*;
use std::collections::BTreeSet;

fn key(name: &str) -> Key {
    Key::new(name).unwrap()
}

fn material(name: &str) -> Material {
    Material::new(name).unwrap()
}

fn stack(name: &str, amount: i32) -> ItemStack {
    ItemStack::new(material(name), amount).unwrap()
}

fn choice(name: &str) -> RecipeChoice {
    RecipeChoice::material(material(name)).unwrap()
}

fn player_inventory() -> Inventory {
    Inventory::with_size(InventoryType::Player, 41, 36).unwrap()
}

#[test]
fn all_97_descriptors_match_the_pinned_manifest() {
    assert_eq!(CANVAS_REVISION, "0cb80d2cc5bbbf1d3c9eb4cbd5052cc912f0437f");
    assert_eq!(PAPER_REVISION, "1f0289c0fb4ee09305f07053638e58b2a015975c");
    let mut previous = "";
    let mut groups = [0; 4];
    let mut fingerprint = 0xcbf29ce484222325_u64;
    for descriptor in SOURCES {
        assert!(previous < descriptor.java_path, "{}", descriptor.java_path);
        assert!(descriptor.java_path.ends_with(".java"));
        assert_eq!(descriptor.sha256.len(), 64);
        assert!(
            descriptor
                .sha256
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
        );
        previous = descriptor.java_path;
        groups[match descriptor
            .java_path
            .split_once('/')
            .map(|(directory, _)| directory)
        {
            None => 0,
            Some("meta") => 1,
            Some("view") => 2,
            Some("recipe") => 3,
            unexpected => panic!("unexpected package {unexpected:?}"),
        }] += 1;
        let row = format!(
            "{}\t{}\t{}\n",
            descriptor.java_path, descriptor.sha256, descriptor.rust_module
        );
        for byte in row.bytes() {
            fingerprint = (fingerprint ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
    }
    assert_eq!(groups, [42, 39, 13, 3]);
    assert_eq!(fingerprint, 0x602d0642634a9258);
}

#[test]
fn equipment_matches_every_paper_group_and_slot() {
    let masks = [
        0xff, 0x01, 0x02, 0x03, 0x04, 0x08, 0x10, 0x20, 0x7c, 0x40, 0x80,
    ];
    let examples = [0, 0, 1, 0, 2, 3, 4, 5, 4, 6, 7];
    for ((group, mask), example) in EquipmentSlotGroup::ALL.into_iter().zip(masks).zip(examples) {
        assert_eq!(group.example(), EquipmentSlot::ALL[example]);
        assert_eq!(
            EquipmentSlotGroup::by_name(&group.name().to_uppercase()),
            Some(group)
        );
        for (index, slot) in EquipmentSlot::ALL.into_iter().enumerate() {
            assert_eq!(
                group.test(slot),
                mask & (1 << index) != 0,
                "{group} {slot:?}"
            );
        }
    }
    assert_eq!(EquipmentSlotGroup::by_name("main_hand"), None);
    assert_eq!(
        EquipmentSlot::Hand.opposite_hand(),
        Some(EquipmentSlot::OffHand)
    );
    assert_eq!(
        EquipmentSlot::OffHand.opposite_hand(),
        Some(EquipmentSlot::Hand)
    );
    assert_eq!(EquipmentSlot::Body.opposite_hand(), None);
    assert!(EquipmentSlot::Body.is_armor());
    assert!(!EquipmentSlot::Saddle.is_armor());
}

#[test]
fn item_flags_rarities_and_categories() {
    assert_eq!(
        ItemFlag::ALL
            .iter()
            .map(|flag| flag.name())
            .collect::<Vec<_>>(),
        [
            "HIDE_ENCHANTS",
            "HIDE_ATTRIBUTES",
            "HIDE_UNBREAKABLE",
            "HIDE_DESTROYS",
            "HIDE_PLACED_ON",
            "HIDE_ADDITIONAL_TOOLTIP",
            "HIDE_DYE",
            "HIDE_ARMOR_TRIM",
            "HIDE_STORED_ENCHANTS",
        ]
    );
    assert_eq!(
        ItemRarity::ALL
            .iter()
            .map(|rarity| rarity.color())
            .collect::<Vec<_>>(),
        [0xffffff, 0xffff55, 0x55ffff, 0xff55ff]
    );
    assert_eq!(CreativeCategory::ALL.len(), 9);
    assert_eq!(
        CreativeCategory::Transportation.name(),
        "itemGroup.transportation"
    );
}

#[test]
fn item_type_registry_and_stack_amounts() {
    let types: Vec<_> = ItemType::all().collect();
    assert_eq!(types.len(), 1658);
    assert!(types.windows(2).all(|pair| pair[0].key() < pair[1].key()));
    assert!(material("water").is_block());
    assert!(!material("water").is_item());
    assert!(material("apple").item_type().unwrap().is_edible());
    assert!(material("music_disc_13").item_type().unwrap().is_record());
    assert_eq!(
        material("waxed_exposed_copper_golem_statue")
            .item_type()
            .unwrap()
            .meta_kind(),
        MetaKind::BlockState
    );
    assert_eq!(
        material("diamond_sword").item_type().unwrap().max_damage(),
        1561
    );
    assert!(ItemStack::of(material("stone"), 0).is_err());
    let mut item = stack("stone", 100);
    assert_eq!(item.amount(), 100);
    item.add(1);
    assert_eq!(item.amount(), 64);
    item.subtract(100);
    assert_eq!(item.amount(), 0);
    assert!(item.is_empty());
    assert_eq!(item.material(), Material::air());
    item.set_amount(2);
    assert_eq!(item.amount(), 2);
    assert_eq!(item.material(), material("stone"));
    let mut air = ItemStack::empty();
    air.add(5);
    assert_eq!(air.amount(), 0);
}

#[test]
fn item_similarity_and_meta_snapshots() {
    let mut original = stack("diamond_sword", 1);
    let mut different = original.with_quantity(5);
    assert!(original.is_similar(&different));
    assert_ne!(original, different);
    assert!(
        different
            .edit_meta(|meta| meta.custom_name = Some("Example".into()))
            .unwrap()
    );
    assert!(!original.is_similar(&different));
    let mut cloned_meta = different.meta().unwrap();
    cloned_meta.set_max_stack_size(Some(45)).unwrap();
    assert_eq!(different.max_stack_size(), 1);
    different.set_meta(Some(&cloned_meta)).unwrap();
    assert_eq!(different.max_stack_size(), 45);
    original.set_durability(i16::MAX).unwrap();
    assert_eq!(original.durability(), 1561);
    original.set_durability(-1).unwrap();
    assert_eq!(original.durability(), 0);
    assert_eq!(
        ItemStack::from_snapshot(&different.snapshot()).unwrap(),
        different
    );
}

struct TestStackCodec;
impl ItemStackCodec for TestStackCodec {
    fn encode_components(&self, stack: &ItemStack) -> InventoryResult<SerializedComponents> {
        Ok(stack.components().clone())
    }
    fn decode_components(
        &self,
        _stack: &ItemStack,
        components: SerializedComponents,
    ) -> InventoryResult<DecodedItemComponents> {
        Ok(DecodedItemComponents {
            meta: None,
            remaining: components,
        })
    }
    fn decode_legacy(&self, values: &Configuration) -> InventoryResult<ItemStack> {
        if matches!(values.get("type"), Some(ConfigurationValue::Text(name)) if name == "STONE") {
            Ok(stack("stone", 1))
        } else {
            Err(InventoryError::InvalidSerialization)
        }
    }
    fn upgrade(
        &self,
        id: &str,
        components: SerializedComponents,
        _from: i32,
        _to: i32,
    ) -> InventoryResult<(Material, SerializedComponents)> {
        Ok((Material::new(id)?, components))
    }
}

#[test]
fn item_configuration_schema_and_legacy_dispatch() {
    use ConfigurationValue::{Integer, Map, Text};
    let mut original = stack("stone", 1);
    original.set_component_snbt(key("repair_cost"), Some("3".into()));
    let map = original.serialize(1, &TestStackCodec).unwrap();
    assert_eq!(map.get("id"), Some(&Text("minecraft:stone".into())));
    assert_eq!(map.get("count"), Some(&Integer(1)));
    assert_eq!(map.get("schema_version"), Some(&Integer(1)));
    assert_eq!(map.get("DataVersion"), Some(&Integer(1)));
    assert!(
        matches!(map.get("components"), Some(Map(components)) if components.get("minecraft:repair_cost") == Some(&Text("3".into())))
    );
    assert_eq!(
        ItemStack::deserialize(&map, 1, &TestStackCodec).unwrap(),
        original
    );
    let empty = ItemStack::empty().serialize(1, &TestStackCodec).unwrap();
    assert_eq!(empty.len(), 3);
    assert_eq!(
        ItemStack::deserialize(&empty, 1, &TestStackCodec).unwrap(),
        ItemStack::empty()
    );
    assert!(stack("stone", 100).serialize(1, &TestStackCodec).is_err());
    let mut invalid = map;
    invalid.insert("count".into(), Integer(100));
    assert!(ItemStack::deserialize(&invalid, 1, &TestStackCodec).is_err());
    let legacy = Configuration::from([("type".into(), Text("STONE".into()))]);
    assert_eq!(
        ItemStack::deserialize(&legacy, 1, &TestStackCodec).unwrap(),
        stack("stone", 1)
    );
}

#[test]
fn material_exact_item_type_predicate_and_empty_choices() {
    let material_choice =
        MaterialChoice::new(vec![material("diamond_sword"), material("iron_sword")]).unwrap();
    let mut sword = stack("diamond_sword", 1);
    sword
        .edit_meta(|meta| meta.custom_name = Some("Blade".into()))
        .unwrap();
    let exact = ExactChoice::new(vec![sword.clone()]).unwrap();
    assert!(exact.test(&sword.with_quantity(5)));
    assert!(!exact.test(&stack("diamond_sword", 1)));
    assert!(material_choice.test(&sword));
    assert!(!material_choice.test(&stack("stone", 1)));
    assert_eq!(material_choice.example().unwrap().durability(), 1561);
    assert!(MaterialChoice::new(vec![material("water")]).is_err());
    assert!(MaterialChoice::new(vec![material("air")]).is_err());
    assert!(ExactChoice::new(vec![stack("stone", 1).with_quantity(0)]).is_err());
    assert!(ExactChoice::new(Vec::new()).is_err());
    let ty = material("diamond_sword").item_type().unwrap();
    let types = ItemTypeRecipeChoiceImpl::new([ty.clone(), ty]).unwrap();
    assert_eq!(types.item_types().len(), 1);
    assert!(types.test(&sword));
    let predicate =
        PredicateRecipeChoiceImpl::new(|stack| stack.amount() > 3, sword.clone()).unwrap();
    assert!(predicate.test(&sword.with_quantity(4)));
    assert!(!predicate.test(&sword));
    assert!(RecipeChoice::Empty.validate(true).is_ok());
    assert!(RecipeChoice::Empty.validate(false).is_err());
    assert!(!RecipeChoice::Empty.test(&sword));
    assert!(RecipeChoice::Empty.example().is_err());
}

#[test]
fn shaped_recipe_validates_dimensions_and_keeps_surviving_ingredients() {
    let mut recipe = ShapedRecipe::new(key("recipe"), stack("diamond", 1)).unwrap();
    for invalid in [
        &[][..],
        &[""][..],
        &["ABCD"][..],
        &["A", "AA"][..],
        &["A", "A", "A", "A"][..],
        &["😀😀"][..],
    ] {
        assert_eq!(recipe.shape(invalid), Err(InventoryError::InvalidShape));
    }
    recipe.shape(&["A A", " B "]).unwrap();
    assert_eq!(
        recipe.choice_map().keys().copied().collect::<Vec<_>>(),
        [65, 66]
    );
    assert_eq!(recipe.ingredient_map().unwrap().get(&65), Some(&None));
    assert!(recipe.set_ingredient(' ', choice("stone")).is_err());
    assert!(recipe.set_ingredient('C', choice("stone")).is_err());
    assert!(recipe.set_ingredient('A', RecipeChoice::Empty).is_err());
    recipe.set_ingredient('A', choice("stone")).unwrap();
    recipe.shape(&["AC"]).unwrap();
    assert_eq!(
        recipe.choice_map(),
        &[(65, Some(choice("stone"))), (67, None)].into()
    );
    assert!(recipe.shape(&["A", "BC"]).is_err());
    assert_eq!(recipe.rows(), ["AC"]);
    recipe.shape(&["😀X"]).unwrap();
    assert_eq!(recipe.choice_map().len(), 3);
    assert!(recipe.set_ingredient('😀', choice("stone")).is_err());
    recipe.set_ingredient_unit(0xd83d, choice("stone")).unwrap();
    assert!(ShapedRecipe::new(key("invalid"), ItemStack::empty()).is_err());
}

#[test]
fn shapeless_recipe_limits_and_removes_matching_choices() {
    let mut recipe = ShapelessRecipe::new(key("recipe"), stack("diamond", 1)).unwrap();
    recipe.add_stack(stack("stone", 3)).unwrap();
    recipe.add_material(6, material("iron_ingot")).unwrap();
    assert_eq!(recipe.choices().len(), 9);
    assert!(recipe.add_choice(choice("stone")).is_err());
    recipe.remove_stack(2, &stack("stone", 1));
    assert_eq!(recipe.choices().len(), 7);
    assert!(recipe.remove_choice(&choice("iron_ingot")));
    assert!(recipe.add_choice(RecipeChoice::Empty).is_err());
    assert!(recipe.add_material(-1, material("air")).is_ok());
    assert_eq!(recipe.choices().len(), 6);
}

#[test]
fn cooking_brewing_stonecutting_and_smithing_contracts() {
    let id = key("recipe");
    let result = stack("stone", 1);
    let input = choice("cobblestone");
    let mut furnace =
        FurnaceRecipe::new(id.clone(), result.clone(), input.clone(), 0.1, -1).unwrap();
    assert_eq!(furnace.0.cooking_time(), -1);
    assert!(furnace.0.set_cooking_time(-1).is_err());
    furnace.0.set_cooking_time(200).unwrap();
    assert!(furnace.0.set_input(RecipeChoice::Empty).is_err());
    assert_eq!(furnace.0.category, CookingBookCategory::Misc);
    assert_eq!(furnace.result(), result);
    assert_eq!(
        BlastingRecipe::new(id.clone(), result.clone(), input.clone(), 0.0, 50)
            .unwrap()
            .key(),
        &id
    );
    assert!(SmokingRecipe::new(id.clone(), result.clone(), input.clone(), 0.0, 50).is_ok());
    assert!(CampfireRecipe::new(id.clone(), result.clone(), input.clone(), 0.0, 50).is_ok());
    let brew = BrewingRecipe::new(
        id.clone(),
        ItemStack::empty(),
        RecipeChoice::Empty,
        RecipeChoice::Empty,
    );
    assert!(brew.result().is_empty());
    let mut cutting = StonecuttingRecipe::new(id.clone(), result.clone(), input.clone()).unwrap();
    cutting.set_group("ignored");
    assert_eq!(cutting.group(), "");
    assert!(cutting.set_input(RecipeChoice::Empty).is_err());
    let smithing = SmithingRecipe::new(id.clone(), result.clone(), None, None, false).unwrap();
    assert!(matches!(smithing.base, RecipeChoice::Empty));
    let transform = SmithingTransformRecipe::new(smithing, None);
    assert!(!transform.smithing.copy_data_components);
    let pattern =
        SmithingTrimRecipe::infer_pattern(&choice("spire_armor_trim_smithing_template")).unwrap();
    assert_eq!(pattern.key(), &key("spire"));
    assert_eq!(
        SmithingTrimRecipe::infer_pattern(&RecipeChoice::Empty)
            .unwrap()
            .key(),
        &key("bolt")
    );
    let trim = SmithingTrimRecipe::new(id.clone(), None, None, None, pattern, true);
    let transmute = TransmuteRecipe::new(id, material("stone"), input.clone(), input).unwrap();
    fn complex(recipe: &impl ComplexRecipe) -> ItemStack {
        recipe.result()
    }
    assert!(complex(&trim).is_empty());
    assert_eq!(complex(&transmute), result);
    assert_eq!(transmute.crafting.category, CraftingBookCategory::Misc);
}

#[test]
fn merchant_ingredients_prices_and_indexing() {
    let mut trade = MerchantRecipe::new(stack("diamond", 1), 4).unwrap();
    trade
        .set_ingredients(vec![stack("emerald", 10), stack("stone", 1)])
        .unwrap();
    assert!(trade.add_ingredient(stack("stone", 1)).is_err());
    assert!(trade.set_ingredients(vec![ItemStack::empty()]).is_err());
    assert_eq!(trade.ingredients().len(), 2);
    trade.demand = 3;
    trade.price_multiplier = 0.2;
    trade.special_price = -2;
    assert_eq!(trade.adjusted_ingredient().unwrap().amount(), 14);
    trade.special_price = -100;
    assert_eq!(trade.adjusted_ingredient().unwrap().amount(), 1);
    trade.special_price = 100;
    assert_eq!(trade.adjusted_ingredient().unwrap().amount(), 64);
    let mut merchant = Merchant::default();
    merchant.set_recipes(vec![trade.clone()]);
    assert_eq!(merchant.recipe(0), Some(&trade));
    assert_eq!(merchant.recipe(1), None);
    assert!(merchant.set_recipe(1, trade).is_err());
    merchant.set_trader(Some(key("player")));
    assert!(merchant.is_trading());
}

#[test]
fn item_meta_bounds_and_metadata_projection() {
    let mut meta = ItemMeta::new(MetaKind::Item);
    assert!(meta.set_max_stack_size(Some(0)).is_err());
    meta.set_max_stack_size(Some(99)).unwrap();
    assert!(meta.set_max_stack_size(Some(100)).is_err());
    assert_eq!(meta.max_stack_size(), Some(99));
    assert!(meta.set_enchantable(Some(0)).is_err());
    assert!(meta.set_lore(Some(vec![String::new(); 257])).is_err());
    meta.set_lore(Some(vec![String::new(); 256])).unwrap();
    assert_eq!(meta.lore().unwrap().len(), 256);
    meta.damageable.set_max_damage(Some(200)).unwrap();
    meta.damageable.set_damage(0).unwrap();
    assert!(meta.damageable.has_damage_value());
    assert!(!meta.damageable.has_damage());
    assert!(meta.damageable.set_damage(201).is_err());
    assert!(meta.damageable.set_damage(-1).is_err());
    meta.damageable.reset_damage();
    assert!(!meta.damageable.has_damage_value());
    let custom = ItemMeta::new(MetaKind::Potion);
    assert!(custom.project(MetaKind::Banner).is_err());
    assert_eq!(custom.convert(MetaKind::Banner).kind(), MetaKind::Banner);
    assert_eq!(
        meta.project(MetaKind::Banner).unwrap().max_stack_size(),
        Some(99)
    );
}

#[test]
fn component_snapshots_keep_values_and_enforce_bounds() {
    let mut meta = ItemMeta::default();
    let mut food = meta.food_snapshot();
    assert!(food.set_nutrition(-1).is_err());
    food.set_nutrition(3).unwrap();
    food.can_always_eat = true;
    assert!(meta.food.is_none());
    meta.food = Some(food.clone());
    food.set_nutrition(4).unwrap();
    assert_eq!(meta.food_snapshot().nutrition(), 3);
    let mut tool = meta.tool_snapshot();
    assert_eq!(tool.damage_per_block(), 0);
    assert!(tool.set_damage_per_block(-1).is_err());
    assert!(
        tool.add_rule(RegistrySet::Entries(vec![material("stick")]), None, None)
            .is_err()
    );
    let rule = tool
        .add_rule(
            RegistrySet::Entries(vec![material("stone")]),
            Some(2.0),
            Some(true),
        )
        .unwrap();
    assert!(tool.remove_rule(&rule));
    assert!(!tool.remove_rule(&rule));
    let mut cooldown = meta.cooldown_snapshot();
    assert!(cooldown.set_seconds(0.0).is_err());
    assert!(cooldown.set_seconds(f32::NAN).is_err());
    cooldown.set_seconds(2.5).unwrap();
    assert_eq!(cooldown.seconds(), 2.5);
    let mut equippable = meta.equippable_snapshot();
    assert_eq!(equippable.slot, EquipmentSlot::Head);
    equippable.allowed_entities = Some(RegistrySet::Tag(key("undead")));
    assert!(equippable.swappable);
    assert_eq!(meta.jukebox_snapshot().song_key, key("13"));
    let mut jukebox = JukeboxPlayableComponent {
        song_key: key("custom:song"),
    };
    jukebox.set_show_in_tooltip(false);
    assert!(jukebox.show_in_tooltip());
    meta.set_legacy_model_data(Some(23));
    let mut snapshot = meta.custom_model_data_snapshot();
    snapshot.floats[0] = 50.0;
    assert_eq!(meta.legacy_model_data(), Some(23));
}

#[test]
fn special_metas_keep_typed_data_and_handle_invalid_indices() {
    let mut potion = PotionMeta::default();
    let speed = PotionEffect {
        effect: key("speed"),
        duration: 100,
        amplifier: 1,
        ambient: false,
        particles: true,
        icon: true,
    };
    assert!(potion.effects.add(speed.clone(), false));
    assert!(!potion.effects.add(speed.clone(), true));
    let mut stew = SuspiciousStewMeta::default();
    assert!(stew.add(speed, false));
    assert!(stew.remove(&key("speed")));
    let mut banner = BannerMeta::default();
    let pattern = BannerPattern {
        pattern: key("stripe_bottom"),
        color: DyeColor::Red,
    };
    assert!(banner.set_pattern(0, pattern.clone()).is_err());
    banner.patterns.push(pattern.clone());
    assert_eq!(banner.remove_pattern(0), Some(pattern));
    assert!(banner.remove_pattern(0).is_none());
    let mut pages = WritableBookMeta::default();
    assert!(pages.set_page(0, "invalid".into()).is_err());
    pages.add_pages(std::iter::repeat("😀".repeat(600)));
    assert_eq!(pages.pages().len(), 100);
    assert_eq!(pages.page(1).unwrap().encode_utf16().count(), 1024);
    assert_eq!(pages.page(101), None);
    let mut book = BookMeta::default();
    book.pages = pages;
    assert!(book.set_title(Some("valid".into())));
    assert!(!book.set_title(Some("x".repeat(33))));
    assert_eq!(book.title(), Some("valid"));
    let mut bottle = OminousBottleMeta::default();
    bottle.set_amplifier(4).unwrap();
    assert!(bottle.set_amplifier(5).is_err());
    let mut crossbow = CrossbowMeta::default();
    assert!(crossbow.add_projectile(ItemStack::empty()).is_err());
    crossbow.add_projectile(stack("spectral_arrow", 1)).unwrap();
    assert_eq!(crossbow.projectiles().len(), 1);
    let effect = FireworkEffect {
        shape: FireworkShape::Burst,
        colors: vec![0xffffff],
        fade_colors: Vec::new(),
        flicker: true,
        trail: false,
    };
    let mut firework = FireworkMeta::default();
    firework
        .add_effects(std::iter::repeat_n(effect.clone(), 256))
        .unwrap();
    assert!(firework.add_effect(effect).is_err());
    assert_eq!(firework.effects().len(), 256);
    firework.set_power(255).unwrap();
    assert!(firework.set_power(256).is_err());
    assert!(firework.remove_effect(256).is_none());
}

#[test]
fn armor_trim_uses_registry_identity() {
    let iron = TrimMaterial::vanilla("minecraft:iron").unwrap();
    let bolt = TrimPattern::vanilla("minecraft:bolt").unwrap();
    let trim = ArmorTrim {
        material: iron.clone(),
        pattern: bolt.clone(),
    };
    assert_eq!(
        trim,
        ArmorTrim {
            material: iron,
            pattern: TrimPattern::vanilla("minecraft:bolt").unwrap()
        }
    );
    let inline = TrimPattern::create(key("bolt"), bolt.description(), bolt.translation_key());
    assert_ne!(trim.pattern, inline);
    assert_eq!(TrimPattern::vanilla_entries().count(), 18);
    assert_eq!(TrimMaterial::vanilla_entries().count(), 11);
    let armor = ArmorMeta { trim: Some(trim) };
    let mut meta = ItemMeta::new(MetaKind::Armor);
    meta.specialized = SpecializedMeta::Armor(armor.clone());
    let leather = meta.project(MetaKind::ColorableArmor).unwrap();
    assert!(
        matches!(leather.specialized, SpecializedMeta::ColorableArmor(value) if value.armor == armor)
    );
}

#[test]
fn typed_tags_and_enchantment_storage() {
    let mut tags = ItemTagAdapterContext.new_tag_container();
    let index = key("example:index");
    tags.set(index.clone(), &INTEGER, 42).unwrap();
    assert!(tags.has(&index, &INTEGER));
    assert!(!tags.has(&index, &LONG));
    assert_eq!(tags.get(&index, &INTEGER).unwrap(), Some(42));
    assert_eq!(tags.get(&index, &STRING).unwrap(), None);
    assert!(tags.remove(&index));
    assert!(tags.is_empty());
    let enchant = Enchantment {
        key: key("sharpness"),
        min_level: 1,
        max_level: 5,
        conflicts: BTreeSet::from([key("smite")]),
    };
    let mut stored = EnchantmentStorageMeta::default();
    assert!(!stored.add(&enchant, 6, false));
    assert!(stored.add(&enchant, 6, true));
    assert_eq!(stored.level(&enchant.key), 6);
    assert!(stored.remove(&enchant.key));
}

#[test]
fn inventory_storage_bulk_operations_and_typed_slots() {
    let mut inv = Inventory::with_size(InventoryType::Player, 5, 4).unwrap();
    inv.set_item(4, Some(stack("stone", 4))).unwrap();
    inv.set_item(0, Some(stack("stone", 60))).unwrap();
    let leftover = inv.add_items([stack("stone", 210)]);
    assert_eq!(leftover[&0].amount(), 14);
    assert_eq!(inv.storage_contents().iter().flatten().count(), 4);
    assert_eq!(inv.item(4).unwrap().amount(), 4);
    assert!(inv.contains_amount(InventoryQuery::Material(&material("stone")), 256));
    assert!(inv.contains_amount(InventoryQuery::Stack(&stack("stone", 64)), 4));
    assert!(inv.contains_at_least(&stack("stone", 10), 100));
    let leftovers = inv.remove_items([stack("stone", 259)]);
    assert_eq!(leftovers[&0].amount(), 3);
    assert!(inv.remove_items_any_slot([stack("stone", 4)]).is_empty());
    assert!(inv.is_empty());
    inv.set_max_stack_size(0).unwrap();
    assert_eq!(inv.add_items([stack("stone", 55)])[&0].amount(), 55);
    assert!(inv.set_item(usize::MAX, None).is_err());
    let mut smithing = SmithingInventory::new(InventoryType::Smithing).unwrap();
    smithing
        .slots
        .set_mineral(Some(stack("gold_ingot", 1)))
        .unwrap();
    assert_eq!(smithing.as_ref().item(2), smithing.slots.mineral());
    let mut crafting = CraftingInventory::new(InventoryType::Crafting).unwrap();
    crafting.set_matrix(vec![Some(stack("stick", 1))]).unwrap();
    assert_eq!(crafting.matrix().len(), 4);
    assert_eq!(crafting.as_ref().item(1), crafting.matrix()[0].as_ref());
    let mut beacon = BeaconInventory::try_from(Inventory::new(InventoryType::Beacon)).unwrap();
    beacon.set_payment(Some(stack("emerald", 1))).unwrap();
    assert_eq!(beacon.payment().unwrap().material(), material("emerald"));
    assert!(GrindstoneInventory::try_from(Inventory::new(InventoryType::Stonecutter)).is_err());
    let mut horse = Horse(Inventory::new(InventoryType::Mount));
    horse.set_saddle(Some(stack("saddle", 1))).unwrap();
    horse.set_armor(Some(stack("iron_horse_armor", 1))).unwrap();
    assert_eq!(horse.saddle().unwrap().material(), material("saddle"));
    assert_eq!(
        horse.armor().unwrap().material(),
        material("iron_horse_armor")
    );
}

#[test]
fn view_slot_type_matrix_and_conversion() {
    use SlotType::*;
    let cases: &[(InventoryType, &[SlotType])] = &[
        (InventoryType::Furnace, &[Crafting, Fuel, Result]),
        (InventoryType::BlastFurnace, &[Crafting, Fuel, Result]),
        (InventoryType::Smoker, &[Crafting, Fuel, Result]),
        (
            InventoryType::Brewing,
            &[Crafting, Crafting, Crafting, Fuel, Crafting],
        ),
        (InventoryType::Enchanting, &[Crafting, Crafting]),
        (
            InventoryType::Crafting,
            &[Result, Crafting, Crafting, Crafting, Crafting],
        ),
        (
            InventoryType::Workbench,
            &[
                Result, Crafting, Crafting, Crafting, Crafting, Crafting, Crafting, Crafting,
                Crafting, Crafting,
            ],
        ),
        (InventoryType::Beacon, &[Crafting]),
        (InventoryType::Anvil, &[Crafting, Crafting, Result]),
        (InventoryType::Cartography, &[Crafting, Crafting, Result]),
        (InventoryType::Grindstone, &[Crafting, Crafting, Result]),
        (InventoryType::Merchant, &[Crafting, Crafting, Result]),
        (InventoryType::Stonecutter, &[Crafting, Result]),
        (InventoryType::Loom, &[Crafting, Crafting, Crafting, Result]),
        (
            InventoryType::Smithing,
            &[Crafting, Crafting, Crafting, Result],
        ),
        (
            InventoryType::SmithingNew,
            &[Crafting, Crafting, Crafting, Result],
        ),
        (InventoryType::Hopper, &[Container; 5]),
    ];
    for (kind, expected) in cases {
        let view = InventoryView::new(
            Inventory::new(*kind),
            player_inventory(),
            key("player"),
            "Title",
        );
        assert_eq!(
            (0..expected.len() as i32)
                .map(|raw| view.slot_type(raw))
                .collect::<Vec<_>>(),
            *expected
        );
        assert_eq!(view.slot_type(-2), Outside);
        assert_eq!(view.route(OUTSIDE_SLOT), Ok(SlotRoute::Outside));
        assert_eq!(view.route(-1), Ok(SlotRoute::Outside));
        assert_eq!(view.route(-2), Err(InventoryError::InvalidSlot(-2)));
    }
    let mut view = InventoryView::new(
        Inventory::new(InventoryType::Crafting),
        player_inventory(),
        key("player"),
        "Title",
    );
    for (raw, local) in [
        (5, 39),
        (6, 38),
        (7, 37),
        (8, 36),
        (9, 9),
        (35, 35),
        (36, 0),
        (44, 8),
        (45, 40),
    ] {
        assert_eq!(view.route(raw), Ok(SlotRoute::Bottom(local)));
    }
    assert_eq!(view.slot_type(8), Armor);
    assert_eq!(view.slot_type(9), Container);
    assert_eq!(view.slot_type(36), Quickbar);
    view.set_creative(true);
    assert_eq!(view.kind(), InventoryType::Creative);
    assert_eq!(view.route(8), Ok(SlotRoute::Bottom(36)));
    assert_eq!(view.slot_type(8), Container);
    assert_eq!(view.route(46), Err(InventoryError::InvalidSlot(46)));
    let mut chest = InventoryView::new(
        Inventory::new(InventoryType::Chest),
        player_inventory(),
        key("player"),
        "Title",
    );
    assert_eq!(chest.route(27), Ok(SlotRoute::Bottom(9)));
    assert_eq!(chest.route(54), Ok(SlotRoute::Bottom(0)));
    assert_eq!(chest.slot_type(53), Container);
    assert_eq!(chest.slot_type(54), Quickbar);
    assert_eq!(
        chest
            .set_item(OUTSIDE_SLOT, Some(stack("stone", 1)))
            .unwrap(),
        SlotWrite::Outside(Some(stack("stone", 1)))
    );
    chest.open();
    assert!(chest.top().viewers().contains(&key("player")));
    chest.close();
    assert!(chest.top().viewers().is_empty());
}

#[test]
fn menu_catalog_and_all_typed_views() {
    let expected = [
        "generic_9x1",
        "generic_9x2",
        "generic_9x3",
        "generic_9x4",
        "generic_9x5",
        "generic_9x6",
        "generic_3x3",
        "crafter_3x3",
        "anvil",
        "beacon",
        "blast_furnace",
        "brewing_stand",
        "crafting",
        "enchantment",
        "furnace",
        "grindstone",
        "hopper",
        "lectern",
        "loom",
        "merchant",
        "shulker_box",
        "smithing",
        "smoker",
        "cartography_table",
        "stonecutter",
    ];
    assert_eq!(MenuType::ALL.len(), expected.len());
    let mut typed = 0;
    for (&menu, name) in MenuType::ALL.iter().zip(expected) {
        assert_eq!(menu.key(), format!("minecraft:{name}"));
        assert_eq!(MenuType::by_key(menu.key()), Some(menu));
        assert_eq!(menu.typed(menu.view_kind()), Ok(menu));
        let view = menu
            .create(key("player"), player_inventory(), None)
            .unwrap();
        let (kind, top) = match &view {
            MenuView::Standard(view) => (ViewKind::Standard, view.top()),
            MenuView::Anvil(view) => (ViewKind::Anvil, view.top().as_ref()),
            MenuView::Beacon(view) => (ViewKind::Beacon, view.top().as_ref()),
            MenuView::BrewingStand(view) => (ViewKind::BrewingStand, view.top().as_ref()),
            MenuView::Crafter(view) => (ViewKind::Crafter, view.top().as_ref()),
            MenuView::Enchantment(view) => (ViewKind::Enchantment, view.top().as_ref()),
            MenuView::Furnace(view) => (ViewKind::Furnace, view.top().as_ref()),
            MenuView::Lectern(view) => (ViewKind::Lectern, view.top().as_ref()),
            MenuView::Loom(view) => (ViewKind::Loom, view.top().as_ref()),
            MenuView::Merchant(view) => (ViewKind::Merchant, view.top().as_ref()),
            MenuView::Stonecutter(view) => (ViewKind::Stonecutter, view.top().as_ref()),
        };
        typed += usize::from(kind != ViewKind::Standard);
        assert_eq!(menu.view_kind(), kind);
        assert_eq!(top.kind(), menu.inventory_type());
        assert_eq!(top.size(), menu.top_size());
    }
    assert_eq!(typed, 12);
}

#[test]
fn builders_are_copyable_and_crafter_routes_its_separate_result_slot() {
    let MenuBuilder::Location(mut builder) = MenuType::Crafter3x3.builder() else {
        panic!("location builder");
    };
    let original = builder.clone();
    let location = Location {
        world: key("overworld"),
        x: 3.0,
        y: 4.0,
        z: 5.0,
        yaw: 0.0,
        pitch: 0.0,
    };
    builder
        .title(Some("Custom".into()))
        .location(location.clone())
        .check_reachable(true);
    let MenuView::Crafter(mut view) = builder.build(key("player"), player_inventory()).unwrap()
    else {
        panic!("crafter view");
    };
    assert_eq!(view.inventory.title(), "Custom");
    assert_eq!(view.inventory.original_title(), "Custom");
    assert_eq!(view.top().as_ref().location, Some(location));
    assert!(view.inventory.check_reachable);
    assert_ne!(builder, original);
    assert_eq!(view.inventory.route(9), Ok(SlotRoute::Bottom(9)));
    assert_eq!(view.inventory.route(36), Ok(SlotRoute::Bottom(0)));
    assert_eq!(view.inventory.route(45), Ok(SlotRoute::Top(9)));
    assert_eq!(view.inventory.slot_type(45), SlotType::Result);
    assert_eq!(view.inventory.slot_type(36), SlotType::Quickbar);
    view.inventory
        .set_item(45, Some(stack("stone", 1)))
        .unwrap();
    assert_eq!(view.top().result(), view.inventory.item(45).unwrap());
    assert!(view.state.set_slot_disabled(9, true).is_err());
    view.state.set_slot_disabled(8, true).unwrap();
    assert!(view.state.is_slot_disabled(8));
    assert!(!view.state.is_slot_disabled(99));
}

#[test]
fn typed_view_properties_enforce_paper_bounds() {
    let mut brewing = BrewingState::default();
    assert!(brewing.set_fuel_level(0).is_err());
    assert!(brewing.set_brewing_ticks(-1).is_err());
    assert!(brewing.set_recipe_brew_time(0).is_err());
    brewing.set_recipe_brew_time(100).unwrap();
    assert_eq!(brewing.recipe_brew_time(), 100);
    let mut enchanting = EnchantmentState::default();
    assert!(enchanting.set_offers(vec![None; 2]).is_err());
    enchanting.set_offers(vec![None; 3]).unwrap();
    let mut furnace = FurnaceState::default();
    furnace.set_cook_time(13, 26);
    furnace.set_burn_time(50, 0);
    assert_eq!(furnace.cook_time(), 0.5);
    assert_eq!(furnace.burn_time(), 0.25);
    assert!(furnace.is_burning());
    let mut lectern = LecternState::default();
    assert!(lectern.set_page(-1).is_err());
    lectern.set_page(0).unwrap();
    assert_eq!(lectern.page(), 0);
    assert_eq!(ViewProperty::EnchantLevel3.id(), 9);
    assert_eq!(
        ViewProperty::SecondaryEffect.inventory_type(),
        InventoryType::Beacon
    );
    let MenuBuilder::Merchant(mut builder) = MenuType::Merchant.builder() else {
        panic!("merchant builder");
    };
    let mut merchant = Merchant::default();
    merchant.set_recipes(vec![MerchantRecipe::new(stack("emerald", 1), 1).unwrap()]);
    builder
        .merchant(merchant)
        .title(Some("Trading".into()))
        .check_reachable(true);
    let MenuView::Merchant(mut view) = builder.build(key("player"), player_inventory()).unwrap()
    else {
        panic!("merchant view");
    };
    assert!(!view.update_recipes());
    view.inventory.open();
    assert!(view.update_recipes());
    assert_eq!(view.visible_recipes().len(), 1);
    assert!(view.inventory.set_title("Other").is_err());
}

#[test]
fn component_configuration_uses_paper_field_names_and_registry_sets() {
    use ConfigurationValue::{Boolean, Float, Integer, List, Map, Text};
    let mut food = FoodComponent::default();
    food.set_nutrition(6).unwrap();
    food.saturation = 2.0;
    assert_eq!(
        food.serialize_configuration(),
        Configuration::from([
            ("nutrition".into(), Integer(6)),
            ("saturation".into(), Float(2.0)),
            ("can-always-eat".into(), Boolean(false)),
        ])
    );
    let mut tool = ToolComponent::default();
    let rule = tool
        .add_rule(RegistrySet::Tag(key("mineable/pickaxe")), Some(5.0), None)
        .unwrap();
    assert_eq!(
        rule.serialize_configuration().get("blocks"),
        Some(&Text("#minecraft:mineable/pickaxe".into()))
    );
    assert_eq!(
        tool.serialize_configuration().get("rules"),
        Some(&List(vec![Map(rule.serialize_configuration())]))
    );
    let equip = EquippableComponent {
        allowed_entities: Some(RegistrySet::Entries(vec![key("pig")])),
        ..EquippableComponent::default()
    };
    assert_eq!(
        equip.serialize_configuration().get("allowed-entities"),
        Some(&List(vec![Text("minecraft:pig".into())]))
    );
    assert_eq!(
        UseCooldownComponent::default()
            .serialize_configuration()
            .get("seconds"),
        Some(&Float(1.0))
    );
    assert_eq!(
        JukeboxPlayableComponent::default()
            .serialize_configuration()
            .get("song"),
        Some(&Text("minecraft:13".into()))
    );
    assert_eq!(
        CustomModelDataComponent::default()
            .serialize_configuration()
            .len(),
        4
    );
}

#[test]
fn item_flags_project_to_paper_tooltip_components() {
    let mut meta = ItemMeta::default();
    meta.hidden_components.insert(key("potion_contents"));
    assert!(!meta.has_flag(ItemFlag::HideAdditionalTooltip));
    meta.remove_flag(ItemFlag::HideAdditionalTooltip);
    assert!(meta.hidden_components.contains(&key("potion_contents")));
    meta.add_flag(ItemFlag::HideAdditionalTooltip);
    meta.add_flag(ItemFlag::HideArmorTrim);
    assert_eq!(
        meta.flags().collect::<Vec<_>>(),
        [ItemFlag::HideAdditionalTooltip, ItemFlag::HideArmorTrim]
    );
    assert_eq!(meta.hidden_components.len(), 19);
    meta.remove_flag(ItemFlag::HideAdditionalTooltip);
    assert_eq!(meta.hidden_components, BTreeSet::from([key("trim")]));
}
