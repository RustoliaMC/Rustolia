use super::{
    HolderSet, Identifier, ItemStack, ItemTemplate, alchemy,
    component::*,
    consume_effects::*,
    context::*,
    crafting::{self, display::*, *},
    equipment::{self, ArmorType, EquipResult, EquipmentSlot, Equippable, Sound, SwapRules},
    trading,
    wire::{RegistryCodec, StreamCodec},
};
use crate::nbt::Tag;
use serde::de::DeserializeOwned;
use serde_json::json;
use std::{cell::Cell, collections::BTreeSet};

fn parse<T: DeserializeOwned>(source: &str) -> T {
    serde_json::from_str(source).unwrap()
}

fn id(name: &str) -> Identifier {
    Identifier::parse(name).unwrap()
}

fn stack(name: &str) -> ItemStack {
    Some(ItemTemplate::new(id(name)))
}

fn grid(name: &str) -> CraftingInput {
    CraftingInput::new(1, 1, vec![stack(name)]).unwrap()
}

fn ingredient(name: &str) -> Ingredient {
    Ingredient::try_from(HolderSet::Direct(vec![id(name)])).unwrap()
}

struct Registries;
const TABLES: &[(&str, &[&str])] = &[
    (
        "minecraft:item",
        &[
            "minecraft:air",
            "minecraft:stick",
            "minecraft:stone",
            "minecraft:crafting_table",
            "minecraft:campfire",
            "minecraft:blaze_powder",
            "minecraft:potion",
            "minecraft:glass_bottle",
        ],
    ),
    (
        "minecraft:data_component_type",
        &["minecraft:dye", "minecraft:attack_range"],
    ),
    ("minecraft:mob_effect", &["minecraft:speed"]),
    (
        "minecraft:potion",
        &["minecraft:water", "minecraft:swiftness"],
    ),
    (
        "minecraft:sound_event",
        &[
            "minecraft:item.armor.equip_generic",
            "minecraft:item.shears.snip",
        ],
    ),
    (
        "minecraft:entity_type",
        &["minecraft:player", "minecraft:pig"],
    ),
    ("minecraft:trim_pattern", &["minecraft:sentry"]),
    ("minecraft:damage_type", &["minecraft:arrow"]),
    ("minecraft:attribute", &["minecraft:attack_damage"]),
];
impl RegistryCodec for Registries {
    fn id(&self, kind: &str, key: &Identifier) -> Option<i32> {
        TABLES
            .iter()
            .find(|(name, _)| *name == kind)?
            .1
            .iter()
            .position(|name| *name == key.as_str())
            .map(|index| index as i32)
    }
    fn name(&self, kind: &str, index: i32) -> Option<Identifier> {
        let name = TABLES
            .iter()
            .find(|(name, _)| *name == kind)?
            .1
            .get(usize::try_from(index).ok()?)?;
        Some(id(name))
    }
}

#[test]
fn attack_range_defaults_bounds_and_wire_order() {
    let range: AttackRange = parse("{}");
    assert_eq!(range, AttackRange::default());
    assert_eq!(range.effective(Attacker::CreativePlayer), (0.0, 5.0));
    assert!(range.is_in_range(Attacker::Player, 3.2_f64.powi(2), 0.0));
    assert!(!range.is_in_range(Attacker::Player, 3.4_f64.powi(2), 0.0));
    assert_eq!(serde_json::to_value(range).unwrap(), json!({}));
    let wire: Vec<_> = [0.0_f32, 3.0, 0.0, 5.0, 0.3, 1.0]
        .into_iter()
        .flat_map(f32::to_be_bytes)
        .collect();
    assert_eq!(range.encode(&()).unwrap(), wire);
    assert_eq!(AttackRange::decode(&wire, &()).unwrap(), range);
    for bad in [
        r#"{"min_reach":-1}"#,
        r#"{"max_creative_reach":65}"#,
        r#"{"hitbox_margin":1.01}"#,
        r#"{"mob_factor":2.01}"#,
    ] {
        assert!(serde_json::from_str::<AttackRange>(bad).is_err(), "{bad}");
    }
}

#[test]
fn shield_limits_angle_damage_and_disable_time() {
    let shield: BlocksAttacks = parse(
        r##"{"block_delay_seconds":0.125,"disable_cooldown_scale":0.5,"damage_reductions":[{"type":"#projectiles","base":1,"factor":0.5},{"horizontal_blocking_angle":20,"base":0,"factor":1}]}"##,
    );
    let source = id("arrow");
    let tags = |tag: &Identifier| {
        if tag.as_str() == "minecraft:projectiles" {
            vec![source.clone()]
        } else {
            vec![]
        }
    };
    assert_eq!(shield.block_delay_ticks(), 3);
    assert_eq!(shield.disable_blocking_for_ticks(5.0), 50);
    assert_eq!(shield.disable_blocking_for_ticks(-1.0), 0);
    assert_eq!(shield.resolve_blocked_damage(&source, 8.0, 0.0, &tags), 8.0);
    assert_eq!(shield.resolve_blocked_damage(&source, 8.0, 1.0, &tags), 5.0);
    assert_eq!(shield.resolve_blocked_damage(&source, 8.0, 2.0, &tags), 0.0);
    assert_eq!(shield.item_damage.apply(0.99), 0);
    assert_eq!(shield.item_damage.apply(3.99), 3);
    let encoded = shield.encode(&Registries).unwrap();
    assert_eq!(
        BlocksAttacks::decode(&encoded, &Registries).unwrap(),
        shield
    );
    assert!(
        serde_json::from_value::<BlocksAttacks>(
            json!({"damage_reductions":[{"horizontal_blocking_angle":0,"base":0,"factor":1}]})
        )
        .is_err()
    );
}

#[test]
fn kinetic_conditions_and_piercing_defaults() {
    let weapon: KineticWeapon = parse(
        r#"{"delay_ticks":3,"damage_conditions":{"max_duration_ticks":4,"min_relative_speed":2},"knockback_conditions":{"max_duration_ticks":9,"min_speed":4},"damage_multiplier":1.25}"#,
    );
    assert_eq!(weapon.compute_damage_use_duration(), 7);
    assert_eq!(weapon.contact_cooldown_ticks, 10);
    assert!(weapon.stab(2, 8.0, 0.0, true, 5.0).is_none());
    let stab = weapon.stab(7, 6.0, 3.0, true, 5.0).unwrap();
    assert_eq!(
        stab,
        Stab {
            damage: 8.0,
            deals_damage: true,
            knockback: true,
            dismount: false
        }
    );
    assert!(!weapon.stab(8, 6.0, 3.0, true, 5.0).unwrap().deals_damage);
    assert_eq!(
        KineticWeapon::motion(false, [0.0; 3], Some([0.5, 0.0, 1.0])),
        [10.0, 0.0, 20.0]
    );
    let bytes = weapon.encode(&()).unwrap();
    assert_eq!(KineticWeapon::decode(&bytes, &()).unwrap(), weapon);
    let piercing: PiercingWeapon = parse("{}");
    assert_eq!(piercing.encode(&()).unwrap(), [1, 0, 0, 0]);
    assert!(!PiercingWeapon::can_hit_entity(
        false, true, false, true, true, true
    ));
    assert!(PiercingWeapon::can_hit_entity(
        false, true, true, false, false, true
    ));
    assert_eq!(SwingAnimation::default().encode(&()).unwrap(), [1, 6]);
}

#[test]
fn attributes_apply_in_component_order_and_filter_slots() {
    let modifiers: ItemAttributeModifiers = parse(
        r#"[
        {"type":"attack_damage","id":"first","amount":0.5,"operation":"add_multiplied_total","slot":"hand"},
        {"type":"attack_damage","id":"second","amount":0.3,"operation":"add_multiplied_base"},
        {"type":"attack_damage","id":"feet","amount":12,"operation":"add_value","slot":"feet"}
    ]"#,
    );
    assert_eq!(
        modifiers.compute(&id("attack_damage"), 10.0, EquipmentSlot::Offhand),
        18.0
    );
    assert_eq!(
        modifiers.compute(&id("attack_damage"), 10.0, EquipmentSlot::Feet),
        25.0
    );
    assert_eq!(modifiers.for_group(EquipmentSlotGroup::Hand).count(), 1);
    assert_eq!(modifiers.for_slot(EquipmentSlot::Mainhand).count(), 2);
    let edited = modifiers.with_modifier_added(AttributeEntry {
        amount: 20.0,
        ..modifiers.0[0].clone()
    });
    assert_eq!(edited.0.last().unwrap().id, id("first"));
    let bytes = modifiers.encode(&Registries).unwrap();
    assert_eq!(
        ItemAttributeModifiers::decode(&bytes, &Registries).unwrap(),
        modifiers
    );
}

#[test]
fn fuel_visibility_and_model_data_codecs() {
    let fuel: BrewingFuel = parse(r#"{"uses":20,"speed_multiplier":"minecraft:range"}"#);
    let mut bytes = vec![1, 0, 0, 0, 20, 0, 15];
    bytes.extend(b"minecraft:range");
    assert_eq!(fuel.encode(&()).unwrap(), bytes);
    assert_eq!(BrewingFuel::decode(&bytes, &()).unwrap(), fuel);
    assert_eq!(fuel.speed_multiplier.resolve(1.0, |_| Some(1.5)), 1.5);
    let model: CustomModelData = parse(r#"{"colors":[[1,0,0],16711680],"flags":[true]}"#);
    assert_eq!(model.color(0), Some(0xffff0000_u32 as i32));
    assert_eq!(model.color(1), Some(16711680));
    assert_eq!(model.flag(usize::MAX), None);
    assert_eq!(
        CustomModelData::decode(&model.encode(&()).unwrap(), &()).unwrap(),
        model
    );
    assert!(
        serde_json::from_value::<MobVisibility>(
            json!({"targeting_entity_types":"player","visibility":10.01})
        )
        .is_err()
    );
    let visibility: MobVisibility = parse(r#"{"targeting_entity_types":"player","visibility":0}"#);
    assert_eq!(visibility.encode(&Registries).unwrap(), [2, 0, 0, 0, 0, 0]);
}

#[test]
fn custom_and_typed_entity_data_preserve_nbt_and_entity_identity() {
    let custom: CustomData = parse(r#""{tags:[{value:1b},{value:2b}],nested:{count:5}}""#);
    let partial: CustomData = parse(r#""{tags:[{value:2b}],nested:{count:5}}""#);
    let too_many: CustomData = parse(r#""{tags:[{value:1b},{value:1b},{value:1b}]}""#);
    assert!(custom.matched_by(partial.tag()));
    assert!(!custom.matched_by(too_many.tag()));
    assert!(serde_json::from_str::<CustomData>(r#""{x:[}""#).is_err());
    let bytes = custom.encode(&()).unwrap();
    assert_eq!(CustomData::decode(&bytes, &()).unwrap(), custom);
    assert!(CustomData::decode(&bytes[..bytes.len() - 1], &()).is_err());
    let typed: TypedEntityData = parse(r#"{"id":"pig","UUID":[9],"nested":{"new":2}}"#);
    assert_eq!(typed.entity_type(), &id("pig"));
    assert!(!typed.contains("id"));
    let mut target = crate::nbt::snbt::compound("{UUID:[I;1,2,3,4],nested:{old:1b}}").unwrap();
    typed.load_into_entity(&mut target);
    assert_eq!(target.get("UUID"), Some(&Tag::IntArray(vec![1, 2, 3, 4])));
    let expected: CustomData = parse(r#""{nested:{old:1b,new:2b}}""#);
    assert!(CustomData::new(target).matched_by(expected.tag()));
    assert!(serde_json::from_value::<TypedEntityData>(json!({"Health":20})).is_err());
}

#[test]
fn lodestone_does_not_invalidate_unloaded_or_other_dimension() {
    let mut tracker: LodestoneTracker =
        parse(r#"{"target":{"dimension":"overworld","pos":[-3,64,-9]}}"#);
    let bytes = tracker.encode(&()).unwrap();
    assert_eq!(LodestoneTracker::decode(&bytes, &()).unwrap(), tracker);
    let bounds = |_| true;
    tracker.tick(&id("the_nether"), bounds, |_| {
        panic!("cross-dimension lookup")
    });
    tracker.tick(&id("overworld"), bounds, |_| None);
    assert!(tracker.target.is_some());
    tracker.tick(&id("overworld"), bounds, |_| Some(false));
    assert!(tracker.target.is_none());
    assert!(tracker.tracked);
}

#[test]
fn charged_projectiles_bound_and_container_slot_selection() {
    let original: ChargedProjectiles = parse(r#"["stick","stone"]"#);
    assert_eq!(
        serde_json::to_value(&original).unwrap(),
        json!([{"id":"minecraft:stick"},{"id":"minecraft:stone"}])
    );
    assert!(!original.contains(&id("blaze_powder")));
    let excessive = json!(vec!["stick"; ChargedProjectiles::MAX_SIZE + 1]);
    assert!(serde_json::from_value::<ChargedProjectiles>(excessive).is_err());
    assert!(ChargedProjectiles::decode(&[0x81, 0x08], &Registries).is_err());

    let mut slots = original.as_mutable();
    assert!(!slots.slots_mut().set(usize::MAX, None));
    slots.slots_mut().set(0, None);
    let mut supplied = [stack("stone"), None, stack("stick")]
        .into_iter()
        .peekable();
    assert_eq!(slots.replace_slot_items(&mut supplied, Option::is_none), 2);
    assert_eq!(
        slots
            .to_charged_projectiles()
            .unwrap()
            .items()
            .iter()
            .map(|item| item.id.as_str())
            .collect::<Vec<_>>(),
        ["minecraft:stone", "minecraft:stone", "minecraft:stick"]
    );
    assert_eq!(original.size(), 2);
    let mut inputs = [stack("stick")].into_iter().peekable();
    assert_eq!(
        slots
            .slots_mut()
            .replace_slot_items(&mut inputs, &mut |_| false),
        0
    );
    assert_eq!(inputs.next(), Some(stack("stick")));
}

#[test]
fn tooltip_filters_and_preserves_order() {
    let tooltip: TooltipDisplay =
        parse(r#"{"hidden_components":["dye","attack_range","minecraft:dye"]}"#);
    assert_eq!(tooltip.hidden_components, [id("dye"), id("attack_range")]);
    assert!(!tooltip.shows(&id("dye")));
    let changed = tooltip
        .with_hidden(id("dye"), false)
        .with_hidden(id("dye"), true);
    assert_eq!(changed.hidden_components, [id("attack_range"), id("dye")]);
    assert_eq!(changed.encode(&Registries).unwrap(), [0, 2, 1, 0]);
}

#[test]
fn consume_effect_default_dispatch_and_payloads() {
    let effect: ConsumeEffect = parse(r#"{"type":"teleport_randomly"}"#);
    assert_eq!(
        effect,
        ConsumeEffect::TeleportRandomly {
            diameter: 16.0,
            directional_particles: true
        }
    );
    assert_eq!(effect.encode(&()).unwrap(), [3, 0x41, 0x80, 0, 0, 1]);
    assert_eq!(
        ConsumeEffect::decode(&[2], &()).unwrap(),
        ConsumeEffect::ClearAllEffects
    );
    let apply: ConsumeEffect =
        parse(r#"{"type":"apply_effects","effects":[{"id":"speed","duration":10}]}"#);
    assert_eq!(
        apply.encode(&Registries).unwrap(),
        [0, 1, 0, 0, 10, 0, 1, 1, 0, 0x3f, 0x80, 0, 0]
    );
    assert!(
        serde_json::from_value::<ConsumeEffect>(json!({"type":"teleport_randomly","diameter":0.0}))
            .is_err()
    );
    assert!(
        serde_json::from_value::<ConsumeEffect>(
            json!({"type":"apply_effects","effects":[{"id":"speed","amplifier":256}]})
        )
        .is_err()
    );
}

#[test]
fn shaped_pattern_shrink_preserves_inner_spaces_and_mirror_matches() {
    let rows = ["   ", " AB", "   "].map(str::to_owned);
    assert_eq!(ShapedRecipePattern::shrink(&rows).unwrap(), ["AB"]);
    let recipe: ShapedRecipePattern =
        parse(r#"{"key":{"A":"stick","B":"stone"},"pattern":[" A ","   "," AB"]}"#);
    assert_eq!((recipe.width(), recipe.height()), (2, 3));
    assert!(!recipe.symmetrical());
    let mirrored = CraftingInput::new(
        3,
        3,
        vec![
            None,
            None,
            stack("stick"),
            None,
            None,
            None,
            None,
            stack("stone"),
            stack("stick"),
        ],
    )
    .unwrap();
    assert!(recipe.matches(&mirrored, &()));
    assert!(!recipe.matches(&grid("stick"), &()));
    assert!(mirrored.get(usize::MAX, 0).is_none());
    let info = recipe.placement_info(&());
    assert_eq!(info.slots_to_ingredient_index(), [0, -1, -1, -1, 1, 2]);
    assert_eq!(
        info.ingredients(),
        [
            ingredient("stick"),
            ingredient("stick"),
            ingredient("stone")
        ]
    );
}

#[test]
fn shaped_pattern_rejects_invalid_data_and_wire_dimensions() {
    for text in [
        r#"{"key":{},"pattern":["   "]}"#,
        r#"{"key":{},"pattern":[]}"#,
        r#"{"key":{"X":"stick"},"pattern":["Y"]}"#,
        r#"{"key":{"X":"stick","Y":"stone"},"pattern":["X"]}"#,
        r#"{"key":{"X":"stick"},"pattern":["X","XX"]}"#,
        r#"{"key":{"X":"stick"},"pattern":["XXXX"]}"#,
        r#"{"key":{"X":"stone","X":"stick"},"pattern":["X"]}"#,
        r#"{"key":{" ":"stick"},"pattern":[" "]}"#,
        r#"{"key":{"💎":"stick"},"pattern":["💎"]}"#,
    ] {
        assert!(
            serde_json::from_str::<ShapedRecipePattern>(text).is_err(),
            "{text}"
        );
    }
    let pattern: ShapedRecipePattern = parse(r#"{"key":{"X":"stick"},"pattern":["X X"]}"#);
    assert!(pattern.symmetrical());
    let bytes = [3, 1, 3, 2, 1, 1, 2, 1];
    assert_eq!(pattern.encode(&Registries).unwrap(), bytes);
    let pattern = ShapedRecipePattern::decode(&bytes, &Registries).unwrap();
    assert!(serde_json::to_value(&pattern).is_err());
    assert!(ShapedRecipePattern::decode(&[4, 1, 0], &Registries).is_err());
    assert!(CraftingInput::new(usize::MAX, 2, Vec::new()).is_err());
}

fn recipe(name: &str, ingredient: &str) -> RecipeHolder<ShapedRecipe> {
    let value = json!({"key":{"X":ingredient},"pattern":["X"],"result":"stone"});
    RecipeHolder::new(id(name), serde_json::from_value(value).unwrap())
}

#[test]
fn recipe_map_order_runtime_flags_and_lookup() {
    let mut recipes = RecipeMap::create([recipe("a", "stick"), recipe("b", "stick")]).unwrap();
    assert!(recipes.add_recipe(recipe("a", "stone")).is_err());
    recipes.add_recipe(recipe("c", "stone")).unwrap();
    assert!(recipes.by_key(&id("c")).unwrap().runtime_added);
    assert_eq!(recipes.values().len(), 3);
    let matches = recipes
        .get_recipes_for(RecipeType::Crafting, &grid("stick"), &())
        .map(|holder| holder.id.clone())
        .collect::<Vec<_>>();
    assert_eq!(matches, [id("a"), id("b")]);
    assert!(recipes.remove_recipe(&id("a")));
    assert!(!recipes.remove_recipe(&id("a")));
    assert_eq!(recipes.by_type(RecipeType::Crafting)[0].id, id("b"));
    assert_eq!(
        recipes
            .get_recipes_for(RecipeType::Crafting, &CraftingInput::default(), &())
            .count(),
        0
    );
}

struct CountMatches(Cell<usize>);
impl RecipeContext for CountMatches {
    fn item_tag(&self, id: &Identifier) -> Vec<Identifier> {
        self.0.set(self.0.get() + 1);
        match id.as_str() {
            "minecraft:sticks" => vec![super::tests::id("stick")],
            "minecraft:stones" => vec![super::tests::id("stone")],
            _ => vec![],
        }
    }
}
#[test]
fn recipe_cache_counts_misses_and_evicts_least_recently_used() {
    let mut recipes = RecipeMap::create([recipe("a", "#sticks"), recipe("b", "#stones")]).unwrap();
    let context = CountMatches(Cell::default());
    let mut cache = RecipeCache::new(2);
    assert_eq!(
        cache.get(&recipes, &grid("stick"), &context).unwrap().id,
        id("a")
    );
    assert!(cache.get(&recipes, &grid("campfire"), &context).is_none());
    let lookups = context.0.get();
    assert!(cache.get(&recipes, &grid("campfire"), &context).is_none());
    assert_eq!(context.0.get(), lookups);
    let mut many = stack("stick").unwrap();
    many.count = 32;
    let many = CraftingInput::new(1, 1, vec![Some(many)]).unwrap();
    assert_eq!(cache.get(&recipes, &many, &context).unwrap().id, id("a"));
    assert_eq!(context.0.get(), lookups);
    assert_eq!(
        cache.get(&recipes, &grid("stone"), &context).unwrap().id,
        id("b")
    );
    assert_eq!(cache.len(), 2);
    let lookups = context.0.get();
    assert!(cache.get(&recipes, &grid("campfire"), &context).is_none());
    assert!(context.0.get() > lookups);
    recipes.remove_recipe(&id("b"));
    assert!(cache.get(&recipes, &grid("stone"), &context).is_none());
    let mut zero = RecipeCache::new(0);
    assert!(zero.get(&recipes, &grid("stick"), &context).is_some());
    assert!(zero.is_empty());
}

struct DisplayContext;
impl RecipeContext for DisplayContext {
    fn item_tag(&self, _: &Identifier) -> Vec<Identifier> {
        vec![id("stick"), id("stone")]
    }
}
impl SlotDisplayContext for DisplayContext {
    fn cooking_fuels(&self) -> Vec<Identifier> {
        vec![id("blaze_powder")]
    }
    fn potions(&self) -> Vec<Identifier> {
        vec![id("water"), id("awkward")]
    }
}
#[test]
fn slot_display_resolves_composites_potions_and_remainders() {
    let display: SlotDisplay = parse(
        r##"{"type":"composite","contents":[{"type":"empty"},{"type":"any_fuel"},{"type":"tag","tag":"#materials"},{"type":"with_any_potion","contents":{"type":"item","item":"potion"}}]}"##,
    );
    let items = display.resolve_for_stacks(&DisplayContext);
    assert_eq!(
        items
            .iter()
            .map(|item| item.id.as_str())
            .collect::<Vec<_>>(),
        [
            "minecraft:blaze_powder",
            "minecraft:stick",
            "minecraft:stone",
            "minecraft:potion",
            "minecraft:potion"
        ]
    );
    assert_eq!(
        items[4].components["minecraft:potion_contents"],
        json!({"potion":"minecraft:awkward"})
    );

    struct Factory;
    impl DisplayContentsFactory<(ItemTemplate, usize)> for Factory {
        fn for_stack(&self, stack: ItemTemplate) -> Option<(ItemTemplate, usize)> {
            Some((stack, 0))
        }
        fn supports_remainders(&self) -> bool {
            true
        }
        fn add_remainder(
            &self,
            (stack, _): (ItemTemplate, usize),
            remainders: &[(ItemTemplate, usize)],
        ) -> (ItemTemplate, usize) {
            (stack, remainders.len())
        }
    }
    let display: SlotDisplay = parse(
        r#"{"type":"with_remainder","input":{"type":"item","item":"potion"},"remainder":{"type":"item","item":"glass_bottle"}}"#,
    );
    assert_eq!(
        display.resolve(&DisplayContext, &Factory),
        [(stack("potion").unwrap(), 1)]
    );
    assert_eq!(
        display.resolve_for_stacks(&DisplayContext),
        [stack("potion").unwrap()]
    );
}

#[test]
fn display_wire_dispatch_matches_golden_bytes() {
    let display: RecipeDisplay = parse(
        r#"{"type":"crafting_shaped","width":2,"height":1,"ingredients":[{"type":"empty"},{"type":"item","item":"stick"}],"result":{"type":"item_stack","item":{"id":"stone","count":2}},"crafting_station":{"type":"item","item":"crafting_table"}}"#,
    );
    let wire = [1, 2, 1, 2, 0, 4, 1, 5, 2, 2, 0, 0, 4, 3];
    assert_eq!(display.encode(&Registries).unwrap(), wire);
    assert_eq!(RecipeDisplay::decode(&wire, &Registries).unwrap(), display);
    assert_eq!(
        serde_json::to_value(&display).unwrap()["type"],
        "minecraft:crafting_shaped"
    );
    let entry = RecipeDisplayEntry {
        id: RecipeDisplayId(5),
        display,
        group: Some(0),
        category: RecipeBookCategory::CraftingMisc,
        crafting_requirements: Some(vec![ingredient("stick")]),
    };
    let mut entry_wire = vec![5];
    entry_wire.extend(wire);
    entry_wire.extend([1, 3, 1, 1, 2, 1]);
    assert_eq!(entry.encode(&Registries).unwrap(), entry_wire);
    assert_eq!(
        RecipeDisplayEntry::decode(&entry_wire, &Registries).unwrap(),
        entry
    );
    assert_eq!(entry.result_items(&())[0].count, 2);
}

#[test]
fn component_patch_dispatch_and_truncation() {
    let item: ItemTemplate =
        parse(r#"{"id":"stone","components":{"minecraft:attack_range":{},"!minecraft:dye":{}}}"#);
    let mut bytes = vec![2, 1, 1, 1, 1];
    bytes.extend(AttackRange::default().encode(&()).unwrap());
    bytes.push(0);
    assert_eq!(item.encode(&Registries).unwrap(), bytes);
    assert_eq!(ItemTemplate::decode(&bytes, &Registries).unwrap(), item);
    assert!(ItemTemplate::decode(&bytes[..bytes.len() - 1], &Registries).is_err());
    assert!(SlotDisplay::decode(&[2; 128], &Registries).is_err());
    assert!(SlotDisplay::decode(&[11], &Registries).is_err());
    assert!(RecipeDisplay::decode(&[5], &Registries).is_err());
}

#[test]
fn campfire_stream_uses_fixed_int_cook_time() {
    let recipe: CampfireCookingRecipe =
        parse(r#"{"ingredient":"stick","result":"stone","cookingtime":600}"#);
    let bytes = [1, 2, 0, 2, 1, 2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 2, 88];
    assert_eq!(recipe.encode(&Registries).unwrap(), bytes);
    assert_eq!(
        CampfireCookingRecipe::decode(&bytes, &Registries).unwrap(),
        recipe
    );
    assert_eq!(
        recipe.displays()[0]
            .crafting_station()
            .resolve_for_first_stack(&()),
        stack("campfire")
    );
}

#[test]
fn block_place_context_uses_clicked_or_relative_position() {
    let use_on = UseOnContext {
        player: Some(PlayerView {
            yaw: 0.0,
            pitch: -30.0,
            direction: Direction::South,
            secondary_use: true,
        }),
        hand: Hand::Off,
        item: stack("stone"),
        hit: HitResult {
            position: [2, 3, 4],
            location: [2.5, 3.5, 4.0],
            face: Direction::North,
            inside: false,
        },
    };
    let place = BlockPlaceContext::new(use_on, |position, context| {
        assert_eq!(context.clicked_pos(), position);
        false
    });
    assert_eq!(place.clicked_pos(), [2, 3, 3]);
    assert_eq!(
        place.nearest_looking_vertical_direction(),
        Some(Direction::Up)
    );
    assert_eq!(
        place.nearest_looking_directions().unwrap()[0],
        Direction::South
    );
    assert!(place.can_place(|position, _| position == [2, 3, 3]));
    let moved = place.at([4, 6, 8], Direction::East, |_, _| true);
    assert_eq!(moved.use_on.click_location(), [5.0, 6.5, 8.5]);
    assert_eq!(moved.clicked_pos(), [4, 6, 8]);
    assert!(moved.replacing_clicked_on_block());
}

#[test]
fn directional_context_rotations_and_order() {
    use Direction::*;
    let place = DirectionalPlaceContext::new([1, 2, 3], East, stack("stone"), West);
    assert_eq!(place.use_on.click_location(), [1.5, 2.0, 3.5]);
    assert_eq!(place.horizontal_direction(), East);
    assert_eq!(place.rotation(), 270.0);
    assert_eq!(
        place.nearest_looking_directions(),
        [Down, East, South, Up, North, West]
    );
    assert!(place.can_place(|pos, _| pos == [1, 2, 3]));
    let up = DirectionalPlaceContext::new([0; 3], Up, stack("stone"), Down);
    assert_eq!(up.horizontal_direction(), North);
    assert_eq!(up.rotation(), -90.0);
    assert!(!up.secondary_use());
}

#[test]
fn equippable_defaults_and_armor_durability() {
    let equip: Equippable = parse(r#"{"slot":"head"}"#);
    assert_eq!(equip, Equippable::new(EquipmentSlot::Head));
    assert_eq!(
        equip.encode(&Registries).unwrap(),
        [4, 1, 0, 0, 0, 1, 1, 1, 0, 0, 2]
    );
    assert_eq!(
        Equippable::decode(&equip.encode(&Registries).unwrap(), &Registries).unwrap(),
        equip
    );
    assert_eq!(ArmorType::Helmet.durability(15), 165);
    assert_eq!(ArmorType::Boots.durability(15), 195);
    assert_eq!(ArmorType::Leggings.slot(), EquipmentSlot::Legs);
    assert_eq!(ArmorType::Body.slot(), EquipmentSlot::Body);
    assert_eq!(Equippable::saddle().asset_id, Some(id("saddle")));
    let harness = Equippable::harness(equipment::assets::DyeColor::Red);
    assert_eq!(
        harness.equip_sound,
        Sound::Reference(id("entity.happy_ghast.equip"))
    );
    assert_eq!(harness.asset_id, Some(id("red_harness")));
}

#[test]
fn equipment_swap_handles_count_creative_and_cancellation() {
    let equip = Equippable::new(EquipmentSlot::Head);
    let mut hand = stack("stone");
    let mut equipped = stack("stick");
    let rules = SwapRules {
        can_use_slot: true,
        entity_allowed: true,
        ..Default::default()
    };
    assert_eq!(
        equip.swap(&mut hand, &mut equipped, rules, |_, _| false),
        EquipResult::Fail
    );
    assert_eq!(hand, stack("stone"));
    assert_eq!(equipped, stack("stick"));
    hand.as_mut().unwrap().count = 2;
    assert_eq!(
        equip.swap(&mut hand, &mut equipped, rules, |_, _| true),
        EquipResult::Success {
            displaced_to_inventory: stack("stick")
        }
    );
    assert_eq!(hand, stack("stone"));
    assert_eq!(equipped, stack("stone"));
    let mut empty = None;
    let creative = SwapRules {
        creative: true,
        ..rules
    };
    equip.swap(&mut hand, &mut empty, creative, |_, _| true);
    assert_eq!(empty, hand);
}

#[test]
fn registry_tables_have_canvas_keys_and_bootstrap_counts() {
    assert_eq!(alchemy::IDS.len(), 46);
    assert_eq!(alchemy::LONG_TURTLE_MASTER, "minecraft:long_turtle_master");
    assert_eq!(alchemy::IDS.last(), Some(&"minecraft:infested"));
    assert_eq!(equipment::trim::materials::IDS.len(), 11);
    assert_eq!(
        equipment::trim::materials::bootstrap().last().unwrap(),
        (
            "minecraft:resin",
            16545810,
            "minecraft:trim/resin".into(),
            "trim_material.minecraft.resin".into()
        )
    );
    assert_eq!(equipment::trim::patterns::IDS.len(), 18);
    assert_eq!(
        equipment::trim::patterns::bootstrap().last().unwrap(),
        (
            "minecraft:bolt",
            "minecraft:bolt",
            "trim_pattern.minecraft.bolt".into(),
            false
        )
    );
    assert_eq!(trading::sets::IDS.len(), 68);
    let sets: Vec<_> = trading::sets::bootstrap().collect();
    assert_eq!(sets[1].amount, 5);
    let master = sets
        .iter()
        .find(|set| set.id == trading::sets::LIBRARIAN_LEVEL_5)
        .unwrap();
    assert_eq!(master.amount, 3);
    assert_eq!(
        master.random_sequence,
        "minecraft:trade_set/librarian/level_5"
    );
    let trades = trading::rebalance::bootstrap().unwrap();
    assert_eq!(trades.len(), 80);
    assert_eq!(
        trades.keys().map(String::as_str).collect::<BTreeSet<_>>(),
        trading::rebalance::IDS.iter().copied().collect()
    );
    assert!(trades.contains_key("minecraft:armorer/2/emerald_chainmail_chainmail_group_2"));
    assert_eq!(crafting::recipe_serializers::IDS.len(), 22);
    assert_eq!(slot_displays::IDS[8], "minecraft:smithing_trim");
    assert_eq!(recipe_displays::IDS[1], "minecraft:crafting_shaped");
    for color in equipment::assets::DyeColor::ALL {
        assert!(equipment::assets::contains(&color.carpet()));
        assert!(equipment::assets::contains(&color.harness()));
    }
}

#[test]
fn brewing_checks_potion_holder_and_effect_collection() {
    let recipe: BrewingRecipe = parse(
        r#"{
        "input":{"item":"potion","potion_contents":{
            "potions":["swiftness"],"effects":{"contains":[{"speed":{"duration":{"min":50},"visible":true}}],"size":1}
        }},
        "reagent":{"item":"blaze_powder"},
        "output":{"id":"potion","components":{"potion_contents":{"potion":"water"}}}
    }"#,
    );

    let input: ItemTemplate = parse(
        r#"{"id":"potion","components":{"potion_contents":{
        "potion":"swiftness","custom_effects":[{"id":"speed","duration":60}]
    }}}"#,
    );
    let mut input = BrewingInput {
        input: Some(input),
        reagent: stack("blaze_powder"),
    };
    assert!(recipe.matches(&input, &()));
    assert_eq!(
        recipe.assemble(&input, &()).unwrap().components["minecraft:potion_contents"],
        json!({"potion":"water"})
    );
    let wire = recipe.input.encode(&Registries).unwrap();
    assert_eq!(
        PotionIngredient::decode(&wire, &Registries).unwrap(),
        recipe.input
    );
    input
        .input
        .as_mut()
        .unwrap()
        .components
        .insert("!minecraft:potion_contents".into(), json!({}));
    assert!(!recipe.matches(&input, &()));
}

#[test]
fn persistent_only_components_use_nbt_wire_payloads() {
    let decorations: MapDecorations =
        parse(r#"{"home":{"type":"red_marker","x":1,"z":2,"rotation":15}}"#);
    let payload = decorations.encode(&()).unwrap();
    assert_eq!(payload[0], 10);
    let tag = crate::nbt::read_network(&payload, Default::default()).unwrap();
    let Tag::Compound(root) = tag else {
        panic!("expected map decoration compound");
    };
    let Some(Tag::Compound(entry)) = root.get("home") else {
        panic!("expected map decoration entry");
    };
    assert_eq!(entry.get("x"), Some(&Tag::Double(1.0_f64.to_bits())));
    assert_eq!(entry.get("rotation"), Some(&Tag::Float(15.0_f32.to_bits())));
    assert_eq!(MapDecorations::decode(&payload, &()).unwrap(), decorations);

    let loot: SeededContainerLoot =
        parse(r#"{"loot_table":"chests/simple_dungeon","seed":9223372036854775807}"#);
    assert_eq!(
        SeededContainerLoot::decode(&loot.encode(&()).unwrap(), &()).unwrap(),
        loot
    );
    let stick: DebugStickState = parse(r#"{"oak_log":"axis"}"#);
    assert!(
        stick
            .validate(|block, name| block == &id("oak_log") && name == "axis")
            .is_ok()
    );
    assert_eq!(
        DebugStickState::decode(&stick.encode(&()).unwrap(), &()).unwrap(),
        stick
    );
}

#[test]
fn consume_effect_can_cancel_teleport_and_calls_feedback_only_on_success() {
    struct User {
        result: TeleportResult,
        attempts: usize,
        feedback: bool,
    }
    impl ConsumeEffectContext for User {
        fn random_float(&mut self) -> f32 {
            0.0
        }
        fn random_double(&mut self) -> f64 {
            1.0
        }
        fn add_effect(&mut self, _: &EffectInstance) -> bool {
            false
        }
        fn effect_tag(&self, _: &Identifier) -> Vec<Identifier> {
            Vec::new()
        }
        fn remove_effect(&mut self, _: &Identifier) -> bool {
            false
        }
        fn clear_effects(&mut self) -> bool {
            false
        }
        fn play_sound(&mut self, _: &Sound) {}
        fn position(&self) -> Vec3 {
            [10.0, 1.0, -2.0]
        }
        fn teleport_height(&self) -> (f64, f64) {
            (0.0, 4.0)
        }
        fn dismount(&mut self) {}
        fn try_teleport(&mut self, position: Vec3) -> TeleportResult {
            assert_eq!(position, [18.0, 4.0, 6.0]);
            self.attempts += 1;
            self.result
        }
        fn teleported(&mut self, old_pos: Vec3, directional_particles: bool) {
            assert_eq!(old_pos, [10.0, 1.0, -2.0]);
            assert!(directional_particles);
            self.feedback = true;
        }
    }
    let effect: ConsumeEffect = parse(r#"{"type":"teleport_randomly"}"#);
    let mut user = User {
        result: TeleportResult::Failed,
        attempts: 0,
        feedback: false,
    };
    assert!(!effect.apply(&mut user));
    assert_eq!(user.attempts, 16);
    assert!(!user.feedback);
    user.result = TeleportResult::Cancelled;
    assert!(!effect.apply(&mut user));
    assert_eq!(user.attempts, 17);
    assert!(!user.feedback);
    user.result = TeleportResult::Succeeded;
    assert!(effect.apply(&mut user));
    assert_eq!(user.attempts, 18);
    assert!(user.feedback);
}
