use super::{effects::*, providers::*, *};
use crate::{
    components::{
        NbtValues,
        predicates::{EmptyContext, PredicateContext},
    },
    phys::{BlockPos, Vec3},
    player_data::Item,
    random::{LegacyRandomSource, RandomSource},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[test]
fn level_based_values() {
    let examples = [
        (json!(2.5), 4, 2.5),
        (
            json!({"type":"linear", "base":4, "per_level_above_first":2}),
            3,
            8.0,
        ),
        (
            json!({"type":"clamped", "value":2, "min":3, "max":5}),
            3,
            3.0,
        ),
        (
            json!({"type":"fraction", "numerator":2, "denominator":4}),
            3,
            0.5,
        ),
        (
            json!({"type":"fraction", "numerator":2, "denominator":0}),
            3,
            0.0,
        ),
        (json!({"type":"exponent", "base":2, "power":3}), 4, 8.0),
        (json!({"type":"levels_squared", "added":1.0}), 4, 17.0),
        (
            json!({"type":"lookup", "values":[2, 4], "fallback":8}),
            2,
            4.0,
        ),
        (
            json!({"type":"lookup", "values":[2, 4], "fallback":{"type":"levels_squared", "added":0}}),
            3,
            9.0,
        ),
    ];
    assert_eq!(LevelBasedValue::TYPE_IDS.len(), 6);
    for (json, level, result) in examples {
        let value = LevelBasedValue::from_json(&json).unwrap();
        assert_eq!(value.calculate(level), result);
        assert_eq!(LevelBasedValue::from_json(&value.to_json()).unwrap(), value);
    }
    assert!(LevelBasedValue::from_json(&json!({"type":"constant","value":1})).is_err());
    assert!(
        LevelBasedValue::from_json(&json!({"type":"clamped","value":0,"min":1,"max":1})).is_err()
    );
}

#[test]
fn vanilla_definitions_round_trip() {
    let raw: Value = serde_json::from_str(include_str!("vanilla/enchantments.json")).unwrap();
    let registry = Enchantments::bootstrap(&NbtValues).unwrap();
    assert_eq!(registry.iter().count(), Enchantments::KEYS.len());
    assert_eq!(Enchantments::KEYS.len(), 43);
    assert_eq!(EnchantmentEffectComponents::TYPE_IDS.len(), 31);
    for id in Enchantments::KEYS {
        let actual = registry.get(id).unwrap().to_json().unwrap();
        assert_json(&raw[id], &actual, id);
        let redecoded = Enchantment::from_json(&actual, &NbtValues).unwrap();
        assert_eq!(actual, redecoded.to_json().unwrap(), "{id}");
        assert_eq!(
            redecoded.effects.to_component_map().unwrap().len(),
            redecoded.effects.iter().count()
        );
    }
}

fn assert_json(expected: &Value, actual: &Value, path: &str) {
    match (expected, actual) {
        (Value::Number(a), Value::Number(b)) => assert_eq!(a.as_f64(), b.as_f64(), "{path}"),
        (Value::Object(a), Value::Object(b)) => {
            assert_eq!(a.len(), b.len(), "{path}");
            for (key, value) in a {
                assert_json(
                    value,
                    b.get(key).unwrap_or_else(|| panic!("{path}.{key} missing")),
                    &format!("{path}.{key}"),
                );
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            assert_eq!(a.len(), b.len(), "{path}");
            for (index, (a, b)) in a.iter().zip(b).enumerate() {
                assert_json(a, b, &format!("{path}[{index}]"));
            }
        }
        _ => assert_eq!(expected, actual, "{path}"),
    }
}

#[test]
fn value_effects_and_rng_order() {
    let mut random = LegacyRandomSource::new(42);
    let json = json!({"type":"all_of","effects":[
        {"type":"add","value":2},
        {"type":"multiply","factor":3},
        {"type":"set","value":{"type":"linear","base":2,"per_level_above_first":1}},
        {"type":"exponential","base":2,"exponent":3},
        {"type":"remove_binomial","chance":0.0}
    ]});
    let all = EnchantmentValueEffect::from_json(&json).unwrap();
    assert_eq!(all.process(2, &mut random, 10.0), 24.0);
    let must_be = LegacyRandomSource::new(42);
    let mut expected = must_be.clone();
    for _ in 0..24 {
        expected.next_float();
    }
    assert_eq!(random.next_int(), expected.next_int());
    let encoded = all.to_json();
    assert_eq!(
        EnchantmentValueEffect::from_json(&encoded)
            .unwrap()
            .to_json(),
        encoded
    );
    for (id, key, result) in [
        ("add", "value", 12.0),
        ("multiply", "factor", 20.0),
        ("set", "value", 2.0),
    ] {
        let effect = EnchantmentValueEffect::from_json(&json!({"type":id,key:2})).unwrap();
        assert_eq!(effect.process(1, &mut random, 10.0), result);
    }
    let remove = RemoveBinomial {
        chance: LevelBasedValue::Constant(0.5),
    };
    let mut actual = must_be.clone();
    let mut expected = must_be.clone();
    let removed = (0..4).filter(|_| expected.next_float() < 0.5).count();
    assert_eq!(remove.process(1, &mut actual, 3.5), 3.5 - removed as f32);
    assert_eq!(actual.next_int(), expected.next_int());
    let removed = (128.0 + expected.next_gaussian() * 8.0 + 0.5).floor() as f32;
    assert_eq!(remove.process(1, &mut actual, 256.0), 256.0 - removed);
    assert_eq!(actual.next_int(), expected.next_int());
}

struct TestWorld {
    random: LegacyRandomSource,
    world_random: LegacyRandomSource,
    actions: Vec<String>,
    blocks: Vec<BlockPos>,
    attributes: Vec<(String, f64, bool)>,
}

impl EffectRuntime for TestWorld {
    type Random = LegacyRandomSource;
    type Holders = EmptyContext;
    fn holders(&self) -> &Self::Holders {
        &EmptyContext
    }
    fn entity(&self, id: u64) -> EffectEntity {
        EffectEntity {
            id,
            position: Vec3::new(0.5, 4.0, 0.5),
            living: true,
            player: true,
            server_player: true,
            silent: false,
            width: 1.0,
            height: 2.0,
            movement: Vec3::new(0.25, 0.0, 0.5),
        }
    }
    fn entity_random(&mut self, _: u64) -> &mut Self::Random {
        &mut self.random
    }
    fn world_random(&mut self) -> &mut Self::Random {
        &mut self.world_random
    }
    fn rotate_by_look(&self, _: u64, dir: Vec3) -> Vec3 {
        Vec3::new(dir.z, dir.y, -dir.x)
    }
    fn action(&mut self, _: u64, action: EntityAction<'_>) {
        let name = match action {
            EntityAction::ApplyMobEffect {
                effect: "minecraft:speed",
                ticks: 40,
                amplifier: 1,
            } => "mob",
            EntityAction::ApplyExhaustion(2.0) => "exhaustion",
            EntityAction::ApplyImpulse {
                delta,
                send_motion_packet: true,
                sync_velocity: false,
                grace_ticks: 10,
            } if delta.to_array() == [2.0, 0.0, 0.0] => "impulse",
            EntityAction::Damage {
                damage_type: "minecraft:thorns",
                amount: 2.0,
                owner: Some(5),
            } => "damage",
            EntityAction::Ignite {
                seconds: 3.0,
                owner: Some(5),
            } => "ignite",
            EntityAction::Explode {
                radius: 0.0,
                knockback: Some(2.0),
                source: Some(1),
                ..
            } => "explode",
            EntityAction::PlaySound {
                sound: SoundEvent::Reference(sound),
                volume: 1.0,
                pitch: 1.5,
                ..
            } if sound == "minecraft:b" => "sound",
            EntityAction::RunFunction {
                function: "example:effect",
                ..
            } => "function",
            EntityAction::SpawnParticles {
                position,
                velocity,
                speed: 0.0,
                ..
            } if position.to_array() == [0.5, 5.0, 0.5]
                && velocity.to_array() == [0.5, 0.0, 1.0] =>
            {
                "particles"
            }
            EntityAction::SummonEntity {
                entity_type: "minecraft:lightning_bolt",
                owner: Some(5),
                join_team: true,
                trident: true,
                ..
            } => "summon",
            _ => panic!("unexpected action {action:?}"),
        };
        self.actions.push(name.to_owned());
    }
    fn is_damageable(&self, _: &EnchantedItemInUse<'_>) -> bool {
        true
    }
    fn change_item_damage(&mut self, item: &mut EnchantedItemInUse<'_>, amount: i32) {
        assert_eq!(amount, -2);
        (item.on_break)(item.item);
        self.actions.push("item_damage".to_owned());
    }
    fn block_matches(&self, pos: BlockPos, _: &Value) -> bool {
        pos[0] >= 0
    }
    fn form_block(&mut self, _: u64, pos: BlockPos, _: &Value) -> bool {
        self.blocks.push(pos);
        true
    }
    fn set_block_properties(&mut self, pos: BlockPos, props: &BTreeMap<String, String>) -> bool {
        assert_eq!(props["lit"], "true");
        assert_eq!(pos, [0, 3, 0]);
        self.actions.push("properties".into());
        true
    }
    fn game_event(&mut self, _: u64, _: BlockPos, event: &str) {
        self.actions.push(event.into());
    }
    fn attribute(&mut self, _: u64, modifier: AttributeModifier<'_>, add: bool) {
        self.attributes.push((modifier.id, modifier.amount, add));
    }
}

#[test]
fn entity_and_location_effect_codecs_and_execution() {
    let effects = json!([
        {"type":"apply_mob_effect","to_apply":"speed","min_duration":2,"max_duration":2,"min_amplifier":1,"max_amplifier":1},
        {"type":"apply_exhaustion","amount":2},
        {"type":"apply_impulse","direction":[0,0,1],"coordinate_scale":[1,0,1],"magnitude":2},
        {"type":"change_item_damage","amount":-2},
        {"type":"damage_entity","damage_type":"thorns","min_damage":2,"max_damage":2},
        {"type":"ignite","duration":3},
        {"type":"explode","radius":-1,"attribute_to_user":true,"knockback_multiplier":2,"block_interaction":"trigger",
            "sound":{"sound_id":"test","range":8},"small_particle":{"type":"smoke"},"large_particle":{"type":"explosion"},
            "block_particles":[{"particle":{"type":"smoke"},"speed":0.5,"weight":0}]},
        {"type":"play_sound","sound":["a","b"],"pitch":1.5,"volume":1},
        {"type":"run_function","function":"example:effect"},
        {"type":"replace_block","offset":[0,-1,0],"block_state":{"id":"ice"},"trigger_game_event":"block_place"},
        {"type":"replace_disk","radius":1,"height":2,"predicate":{"type":"true"},"block_state":"example:provider"},
        {"type":"set_block_properties","properties":{"lit":"true"},"offset":[0,-1,0],"trigger_game_event":"block_change"},
        {"type":"spawn_particles","particle":{"type":"soul"},"horizontal_position":{"type":"entity_position"},
            "vertical_position":{"type":"entity_position","offset":1.0},"horizontal_velocity":{"movement_scale":2},"vertical_velocity":{}},
        {"type":"summon_entity","entity":"lightning_bolt","join_team":true}
    ]);
    let root = json!({"type":"all_of","effects":effects});
    let entity = EnchantmentEntityEffect::from_json(&root).unwrap();
    let encoded = entity.to_json();
    assert_eq!(
        EnchantmentEntityEffect::from_json(&encoded)
            .unwrap()
            .to_json(),
        encoded
    );
    assert_eq!(
        EnchantmentEntityEffect::TYPE_IDS.len(),
        effects.as_array().unwrap().len() + 1
    );
    assert_eq!(
        EnchantmentLocationBasedEffect::TYPE_IDS.len(),
        EnchantmentEntityEffect::TYPE_IDS.len() + 1
    );

    let mut stack = Item::new("trident", 1).unwrap();
    let mut broke = false;
    let mut on_break = |_: &Item| broke = true;
    let mut item = EnchantedItemInUse {
        item: &mut stack,
        slot: Some(EquipmentSlot::Mainhand),
        owner: Some(5),
        on_break: &mut on_break,
    };
    let mut world = TestWorld {
        random: LegacyRandomSource::new(0),
        world_random: LegacyRandomSource::new(1),
        actions: vec![],
        blocks: vec![],
        attributes: vec![],
    };
    let position = world.entity(1).position;
    entity.apply(2, &mut item, 1, position, &mut world);
    assert_eq!(
        world.actions,
        [
            "mob",
            "exhaustion",
            "impulse",
            "item_damage",
            "damage",
            "ignite",
            "explode",
            "sound",
            "function",
            "minecraft:block_place",
            "properties",
            "minecraft:block_change",
            "particles",
            "summon"
        ]
    );
    assert_eq!(world.blocks, [[0, 3, 0], [0, 4, 0]]);

    let attribute = json!({"type":"attribute","id":"test","attribute":"movement_speed","amount":0.25,"operation":"add_value"});
    assert!(EnchantmentEntityEffect::from_json(&attribute).is_err());
    let location = EnchantmentLocationBasedEffect::from_json(
        &json!({"type":"all_of","effects":[attribute, {"type":"ignite","duration":3}]}),
    )
    .unwrap();
    let encoded = location.to_json();
    assert_eq!(
        EnchantmentLocationBasedEffect::from_json(&encoded)
            .unwrap()
            .to_json(),
        encoded
    );
    let action_count = world.actions.len();
    location.on_changed_block(2, &mut item, 1, position, true, &mut world);
    location.on_changed_block(2, &mut item, 1, position, false, &mut world);
    location.on_deactivated(2, EquipmentSlot::Mainhand, 1, &mut world);
    assert_eq!(&world.actions[action_count..], ["ignite", "ignite"]);
    assert_eq!(
        world.attributes,
        [
            ("minecraft:test/mainhand".into(), 0.25, true),
            ("minecraft:test/mainhand".into(), 0.25, false)
        ]
    );
    assert!(broke);
    assert!(
        EnchantmentEntityEffect::from_json(
            &json!({"type":"play_sound","sound":"test","pitch":2.1,"volume":1})
        )
        .is_err()
    );
}

struct TestTags;
impl PredicateContext for TestTags {
    fn in_tag(&self, registry: &str, tag: &str, value: &str) -> bool {
        self.members(registry, tag).iter().any(|id| id == value)
    }
}
impl HolderLookup for TestTags {
    fn members(&self, _: &str, tag: &str) -> Vec<String> {
        let entries: &[&str] = match tag {
            "minecraft:exclusive_set/damage" => &["minecraft:sharpness", "minecraft:smite"],
            "minecraft:enchantable/sharp_weapon" | "minecraft:enchantable/melee_weapon" => {
                &["minecraft:diamond_sword"]
            }
            "minecraft:tooltip_order" => &["minecraft:sharpness"],
            _ => &[],
        };
        entries.iter().map(|id| (*id).to_owned()).collect()
    }
}

#[test]
fn item_enchantments_and_cost_selection() {
    let registry = Enchantments::bootstrap(&NbtValues).unwrap();
    let tags = TestTags;
    let book = Item::new("book", 1).unwrap();
    let sword = Item::new("diamond_sword", 1).unwrap();
    let mut entries =
        ItemEnchantments::from_json(&json!({"sharpness":4, "looting":2}), &NbtValues).unwrap();
    entries.set("sharpness", 300).unwrap();
    entries.upgrade("looting", 1).unwrap();
    assert_eq!(entries.level("sharpness"), 255);
    assert_eq!(entries.level("looting"), 2);
    assert_eq!(
        entries.iter().map(|(id, _)| id).collect::<Vec<_>>(),
        ["minecraft:looting", "minecraft:sharpness"]
    );
    assert_eq!(entries.tooltip(&registry, &tags).len(), 2);
    assert_eq!(
        ItemEnchantments::from_nbt(&crate::nbt::Tag::Compound(entries.to_nbt())).unwrap(),
        entries
    );
    assert!(ItemEnchantments::from_json(&json!({"sharpness":0}), &NbtValues).is_err());
    entries.remove_if(|id| id.ends_with("looting"));
    assert_eq!(entries.len(), 1);

    let select = |ids: &[&'static str]| {
        ids.iter()
            .map(|&id| (id, registry.get(id).unwrap()))
            .collect::<Vec<_>>()
    };
    let sharp = Enchantments::SHARPNESS;
    let smite = Enchantments::SMITE;
    assert!(!EnchantmentHelper::is_compatible(
        [sharp],
        smite,
        &registry,
        &tags
    ));
    assert!(!EnchantmentHelper::is_compatible(
        [sharp],
        sharp,
        &registry,
        &tags
    ));
    assert!(EnchantmentHelper::is_compatible(
        [sharp],
        Enchantments::MENDING,
        &registry,
        &tags
    ));
    assert_eq!(
        EnchantmentHelper::available_results(30, &sword, select(&[sharp]), &tags)[0].level,
        3
    );
    assert!(EnchantmentHelper::available_results(30, &sword, select(&[smite]), &tags).is_empty());
    let mut random = LegacyRandomSource::new(1);
    let enchantable = Some(Enchantable::new(10).unwrap());
    assert_eq!(
        EnchantmentHelper::get_enchantment_cost(&mut random, 2, 99, enchantable),
        30
    );
    let selected = EnchantmentHelper::select_enchantment(
        &mut random,
        &book,
        enchantable,
        30,
        select(&[sharp, smite]),
        &tags,
    );
    assert_eq!(selected.len(), 1);
    let enchanted = EnchantmentHelper::create_book(&selected[0]).unwrap();
    assert_eq!(
        enchanted.stored_enchantment(&selected[0].enchantment),
        selected[0].level as u8
    );
    assert_eq!(enchanted.enchantment(&selected[0].enchantment), 0);
}

#[test]
fn providers_roll_upgrades() {
    let registry = Enchantments::bootstrap(&NbtValues).unwrap();
    let tags = EmptyContext;
    let item = Item::new("book", 1).unwrap();
    let mut random = LegacyRandomSource::new(17);
    let enchantable = Some(Enchantable::new(1).unwrap());
    let samples = [
        (
            json!({"type":"single","enchantment":"sharpness","level":200}),
            0.0,
            5,
        ),
        (
            json!({"type":"by_cost","enchantments":"sharpness","cost":1}),
            0.0,
            1,
        ),
        (
            json!({"type":"by_cost_with_difficulty","enchantments":"sharpness","min_cost":1,"max_cost_span":40}),
            0.0,
            1,
        ),
        (
            json!({"type":"by_cost_with_difficulty","enchantments":"sharpness","min_cost":45,"max_cost_span":0}),
            1.0,
            5,
        ),
    ];
    for (json, difficulty, expected) in samples {
        let provider = EnchantmentProvider::from_json(&json).unwrap();
        let encoded = provider.to_json();
        assert_eq!(
            EnchantmentProvider::from_json(&encoded).unwrap().to_json(),
            encoded
        );
        let mut levels = ItemEnchantments::default();
        provider
            .enchant(
                &item,
                &mut levels,
                enchantable,
                &mut random,
                difficulty,
                &registry,
                &tags,
            )
            .unwrap();
        assert_eq!(levels.level("sharpness"), expected);
    }
    assert_eq!(EnchantmentProviderTypes::IDS.len(), 3);
    assert!(EnchantmentProvider::from_json(&json!({"type":"by_cost_with_difficulty","enchantments":[],"min_cost":0,"max_cost_span":0})).is_err());
    let vanilla = VanillaEnchantmentProviders::bootstrap(&NbtValues).unwrap();
    assert_eq!(vanilla.len(), 7);
    let (_, enderman) = vanilla
        .iter()
        .find(|(id, _)| id == VanillaEnchantmentProviders::ENDERMAN_LOOT_DROP)
        .unwrap();
    let mut levels = ItemEnchantments::default();
    enderman
        .enchant(&item, &mut levels, None, &mut random, 1.0, &registry, &tags)
        .unwrap();
    assert_eq!(levels.level("silk_touch"), 1);
}

#[test]
fn every_component_codec_dispatches() {
    use EnchantmentEffectComponents as Keys;
    let entity = json!([{"effect":{"type":"minecraft:ignite","duration":1.0}}]);
    let value = json!([{"effect":{"type":"minecraft:add","value":1.0}}]);
    for &id in Keys::TYPE_IDS {
        let entry = match id {
            Keys::ATTRIBUTES => {
                json!([{"id":"minecraft:test","attribute":"minecraft:armor","amount":1.0,"operation":"add_value"}])
            }
            Keys::DAMAGE_IMMUNITY => json!([{"effect":{}}]),
            Keys::POST_ATTACK => {
                json!([{"enchanted":"attacker","affected":"victim","effect":{"type":"minecraft:ignite","duration":1.0}}])
            }
            Keys::EQUIPMENT_DROPS => {
                json!([{"enchanted":"victim","effect":{"type":"minecraft:add","value":1.0}}])
            }
            Keys::TRIDENT_SOUND => json!(["minecraft:test"]),
            Keys::CROSSBOW_CHARGING_SOUNDS => {
                json!([{"start":"minecraft:test","mid":"minecraft:middle"}])
            }
            Keys::CROSSBOW_CHARGE_TIME | Keys::TRIDENT_SPIN_ATTACK_STRENGTH => {
                value[0]["effect"].clone()
            }
            Keys::PREVENT_ARMOR_CHANGE | Keys::PREVENT_EQUIPMENT_DROP => json!({}),
            Keys::LOCATION_CHANGED
            | Keys::PROJECTILE_SPAWNED
            | Keys::POST_PIERCING_ATTACK
            | Keys::HIT_BLOCK
            | Keys::TICK => entity.clone(),
            _ => value.clone(),
        };
        let json = json!({id:entry});
        let decoded = Keys::from_json(&json, &NbtValues).unwrap();
        assert_json(&json, &decoded.to_json(), id);
    }
    let invalid = json!({"item_damage":[{"effect":{"type":"set","value":0},"requirements":{"type":"enchantment_active_check","active":true}}]});
    assert!(Keys::from_json(&invalid, &NbtValues).is_err());
    let invalid = json!({"equipment_drops":[{"enchanted":"damaging_entity","effect":{"type":"add","value":1}}]});
    assert!(Keys::from_json(&invalid, &NbtValues).is_err());
}

use crate::{
    environment_attributes::{AttributeValue, EnvironmentAttribute},
    predicates::{
        damage::DamageSourceView,
        entity::{EntityContext, EntityView},
        world::{BlockEntityView, PropertyDomain, StateKind, WorldView},
    },
    registry::BlockState,
    triggers::loot::{LootCondition, LootContext, LootRuntime},
};

struct PredicateLevel {
    air: BlockState,
    predicate: EffectRequirements,
}

impl WorldView for PredicateLevel {
    fn advancement_dimension(&self) -> &str {
        "minecraft:overworld"
    }
    fn is_loaded(&self, _: BlockPos) -> bool {
        true
    }
    fn block_state(&self, _: BlockPos) -> &BlockState {
        &self.air
    }
    fn fluid_state(&self, _: BlockPos) -> &BlockState {
        &self.air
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

impl LootRuntime for PredicateLevel {
    fn condition(&self, _: &str) -> Option<&LootCondition> {
        None
    }
    fn condition_tag(&self, _: &str) -> Option<&[String]> {
        None
    }
    fn next_float(&self) -> f32 {
        0.25
    }
    fn weather(&self) -> (bool, bool) {
        (true, true)
    }
    fn clock_ticks(&self, _: &str) -> Option<i64> {
        None
    }
    fn score(&self, _: &dyn EntityView, _: &str) -> Option<i32> {
        None
    }
    fn attribute(&self, _: &EnvironmentAttribute, _: &LootContext<'_>) -> AttributeValue {
        unreachable!()
    }
    fn int_provider(&self, _: &Value, _: &LootContext<'_>) -> Option<i32> {
        None
    }
    fn float_provider(&self, _: &Value, _: &LootContext<'_>) -> Option<f32> {
        None
    }
}

impl EnchantmentLootRuntime for PredicateLevel {
    fn enchantment_requirement(&self, id: &str) -> Option<&EffectRequirements> {
        (id == "minecraft:check").then_some(&self.predicate)
    }
}

#[test]
fn conditional_effects_use_enchantment_context() {
    let level = PredicateLevel {
        air: BlockState {
            name: "minecraft:air".into(),
            properties: vec![],
        },
        predicate: EffectRequirements::from_json(
            &json!({"type":"damage_source_properties","predicate":{"is_direct":true}}),
            &NbtValues,
        )
        .unwrap(),
    };
    let requirements = EffectRequirements::from_json(&json!({
        "type":"all_of",
        "terms":[
            {"type":"any_of","terms":"minecraft:check"},
            {"type":"weather_check","thundering":true},
            {"type":"enchantment_active_check","active":false},
            {"type":"random_chance","chance":{"type":"enchantment_level","amount":{"type":"linear","base":0.15,"per_level_above_first":0.15}}}
        ]
    }), &NbtValues).unwrap();
    let mut context = EnchantmentLootContext {
        loot: LootContext {
            context: EntityContext {
                world: &level,
                components: &EmptyContext,
                origin: Some([0.0; 3]),
            },
            entity: None,
            block: None,
            block_entity: None,
            tool: None,
        },
        runtime: &level,
        level: 2,
        damage: Some(DamageSourceView {
            damage_type: "minecraft:thorns",
            direct_entity: None,
            source_entity: None,
            is_direct: true,
        }),
        active: Some(false),
    };
    assert!(requirements.matches(&context));
    context.level = 1;
    assert!(!requirements.matches(&context));
    context.level = 2;
    context.active = None;
    assert!(!requirements.matches(&context));
    context.active = Some(false);
    context.damage.as_mut().unwrap().is_direct = false;
    assert!(!requirements.matches(&context));
}

#[test]
fn datapack_enchantment_effect_components_evaluate_from_active_snapshot() -> std::io::Result<()> {
    use crate::{
        datapack::{DataPackOverlay, tests::write_pack},
        enchantments::{Passives, mend, tool_wear_with_registry},
        registry::{RegistrySnapshot, VANILLA_SNAPSHOT},
    };
    use EnchantmentEffectComponents as Components;

    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let world = tempfile::tempdir()?;
    let add = |value| json!([{"effect":{"type":"minecraft:add","value":value}}]);
    let definition = json!({
        "description":{"text":"Pack effects"},
        "supported_items":"minecraft:diamond_sword",
        "weight":7,"max_level":2,"anvil_cost":4,
        "min_cost":{"base":1,"per_level_above_first":2},
        "max_cost":{"base":30,"per_level_above_first":2},
        "slots":["mainhand"],
        "effects":{
            "minecraft:damage":add(json!({"type":"linear","base":1.5,"per_level_above_first":2.5})),
            "minecraft:damage_protection":add(json!(2)),
            "minecraft:armor_effectiveness":add(json!(-0.5)),
            "minecraft:knockback":add(json!(1)),
            "minecraft:item_damage":add(json!(-1)),
            "minecraft:block_experience":add(json!(3)),
            "minecraft:mob_experience":add(json!(4)),
            "minecraft:repair_with_xp":[{
                "effect":{"type":"multiply","factor":4},
                "requirements":{"type":"match_tool","predicate":{"items":"minecraft:diamond_sword"}}
            }],
            "minecraft:tick":[{"effect":{"type":"apply_exhaustion","amount":2}}],
            "minecraft:post_attack":[{"enchanted":"attacker","affected":"victim","effect":{"type":"apply_exhaustion","amount":2}}],
            "minecraft:attributes":[{"id":"example:boost","attribute":"minecraft:attack_damage","amount":1.5,"operation":"add_value"}],
            "minecraft:prevent_equipment_drop":{},
            "minecraft:prevent_armor_change":{},
        }
    });
    write_pack(
        world.path(),
        "effects",
        None,
        &[("example/enchantment/effects.json", &definition.to_string())],
    )?;
    let pack = DataPackOverlay::discover(world.path(), &[], &[])?;
    pack.ensure_atomic()?;
    let registry = registry.with_datapacks(&pack.overlay)?;
    let definitions = registry.enchantment_definitions()?;
    assert!(definitions.get(Enchantments::SHARPNESS).is_some());
    let custom = definitions.get("example:effects").unwrap();
    assert_eq!(custom.definition.anvil_cost, 4);
    assert_eq!(custom.max_cost(2), 32);
    assert_eq!(custom.description.get_string(), "Pack effects");
    for key in [
        Components::PREVENT_EQUIPMENT_DROP,
        Components::PREVENT_ARMOR_CHANGE,
    ] {
        assert!(matches!(
            custom.effects.get(key),
            Some(EffectComponent::Unit)
        ));
    }

    let level = PredicateLevel {
        air: BlockState {
            name: "minecraft:air".into(),
            properties: vec![],
        },
        predicate: EffectRequirements::from_json(
            &json!({"type":"random_chance","chance":1}),
            &NbtValues,
        )?,
    };
    let context = || EnchantmentLootContext {
        loot: LootContext {
            context: EntityContext {
                world: &level,
                components: &EmptyContext,
                origin: Some([0.; 3]),
            },
            entity: None,
            block: None,
            block_entity: None,
            tool: None,
        },
        runtime: &level,
        level: 2,
        damage: None,
        active: None,
    };
    let mut item = Item::new("minecraft:diamond_sword", 1)?;
    item.set_enchantment("example:effects", 2, &registry)?;
    let mut book = Item::new("enchanted_book", 1)?;
    book.set_stored_enchantment("example:effects", 2, &registry)?;
    for key in [
        Components::PREVENT_EQUIPMENT_DROP,
        Components::PREVENT_ARMOR_CHANGE,
    ] {
        assert!(EnchantmentHelper::has_item_effect(
            &item,
            None,
            &definitions,
            key
        )?);
        assert!(!EnchantmentHelper::has_item_effect(
            &item,
            Some(EquipmentSlot::Offhand),
            &definitions,
            key
        )?);
        assert!(!EnchantmentHelper::has_item_effect(
            &book,
            None,
            &definitions,
            key
        )?);
    }
    let mut random = LegacyRandomSource::new(9);
    for (component, expected) in [
        (Components::DAMAGE, 14.),
        (Components::DAMAGE_PROTECTION, 12.),
        (Components::ARMOR_EFFECTIVENESS, 9.5),
        (Components::KNOCKBACK, 11.),
        (Components::ITEM_DAMAGE, 9.),
        (Components::BLOCK_EXPERIENCE, 13.),
        (Components::MOB_EXPERIENCE, 14.),
    ] {
        assert_eq!(
            EnchantmentHelper::modify_item_value(
                &item,
                Some(EquipmentSlot::Mainhand),
                &definitions,
                component,
                context(),
                &mut random,
                10.,
            )?,
            expected
        );
    }
    assert_eq!(
        EnchantmentHelper::modify_item_value(
            &item,
            Some(EquipmentSlot::Offhand),
            &definitions,
            Components::DAMAGE,
            context(),
            &mut random,
            10.,
        )?,
        10.
    );
    assert_eq!(
        tool_wear_with_registry(&item, 2, &registry, &mut random)?,
        1
    );
    item.set_damage(5)?;
    let mut inventory = std::array::from_fn(|_| None);
    inventory[40] = Some(item.clone());
    inventory[1] = Some(book);
    let mut modifiers = Vec::new();
    assert!(
        mend(&mut inventory, 0, 3, &registry, &mut random)?
            .changed
            .is_empty()
    );
    inventory[0] = Some(item.clone());
    Passives::for_each_modifier(&inventory, 0, &definitions, |modifier| {
        modifiers.push((modifier.id, modifier.attribute.to_owned(), modifier.amount));
    })?;
    assert_eq!(
        modifiers,
        [(
            "example:boost/mainhand".to_owned(),
            "minecraft:attack_damage".to_owned(),
            1.5
        )]
    );
    let repaired = mend(&mut inventory, 0, 3, &registry, &mut random)?;
    assert_eq!(repaired.changed, [0]);
    assert_eq!(repaired.remaining, 2);
    assert_eq!(inventory[0].as_ref().unwrap().damage(), 0);
    assert_eq!(inventory[40].as_ref().unwrap().damage(), 5);
    let mut active = EnchantedItemInUse {
        item: &mut item,
        slot: Some(EquipmentSlot::Mainhand),
        owner: Some(1),
        on_break: &mut |_| {},
    };
    let mut effects = TestWorld {
        random: LegacyRandomSource::new(1),
        world_random: LegacyRandomSource::new(2),
        actions: Vec::new(),
        blocks: Vec::new(),
        attributes: Vec::new(),
    };
    custom.apply_entity_effects(
        Components::TICK,
        &context(),
        &mut active,
        1,
        Vec3::ZERO,
        &mut effects,
    );
    custom.post_attack(
        EnchantmentTarget::Attacker,
        &context(),
        &mut active,
        |_| Some(2),
        &mut effects,
    );
    assert_eq!(effects.actions, ["exhaustion", "exhaustion"]);
    Ok(())
}

#[test]
fn equipped_datapack_attributes_stack_by_slot_and_reset_without_saving() -> std::io::Result<()> {
    use crate::attributes::{Attributes, Key, Native};
    use crate::datapack::{DataPackOverlay, tests::write_pack};
    use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};

    let dir = tempfile::tempdir()?;
    let definition = json!({
        "description":{"text":"Reach"}, "supported_items":"minecraft:stick",
        "weight":1,"max_level":2,"anvil_cost":1,
        "min_cost":{"base":1,"per_level_above_first":1},
        "max_cost":{"base":20,"per_level_above_first":1},
        "slots":["hand"],
        "effects":{"minecraft:attributes":[
            {"id":"probe:reach","attribute":"minecraft:entity_interaction_range",
             "amount":{"type":"linear","base":1,"per_level_above_first":1},"operation":"add_value"},
            {"id":"probe:base","attribute":"minecraft:entity_interaction_range","amount":0.25,"operation":"add_multiplied_base"},
            {"id":"probe:total","attribute":"minecraft:entity_interaction_range","amount":0.5,"operation":"add_multiplied_total"}
        ]}
    });
    write_pack(
        dir.path(),
        "reach",
        None,
        &[("probe/enchantment/reach.json", &definition.to_string())],
    )?;
    let pack = DataPackOverlay::discover(dir.path(), &[], &[])?;
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?.with_datapacks(&pack.overlay)?;
    let definitions = registry.enchantment_definitions()?;
    let mut stick = Item::new("stick", 1)?;
    stick.set_enchantment("probe:reach", 2, &registry)?;
    let mut items = std::array::from_fn(|_| None);
    for i in [0, 1, 39, 40] {
        items[i] = Some(stick.clone());
    }
    let mut attributes = Attributes::default();
    let key = Key::EntityRange;
    let native = Native::new(3.);
    attributes.equip_enchantments(&items, 0, &definitions)?;
    assert_eq!(attributes.value(key, &native), (3. + 4.) * 1.5 * 1.5 * 1.5);
    assert_eq!(attributes.names(key, &native).len(), 6);
    assert_eq!(
        attributes.amount(key, &native, "probe:reach/offhand"),
        Some(2.)
    );
    let mut saved = crate::nbt::Compound::new();
    attributes.save(&mut saved);
    assert!(saved.is_empty());
    attributes.set(key, 5.);
    attributes.equip_enchantments(&items, 2, &definitions)?;
    assert_eq!(attributes.value(key, &native), 7. * 1.25 * 1.5);
    items[40] = None;
    attributes.equip_enchantments(&items, 2, &definitions)?;
    assert_eq!(attributes.value(key, &native), 5.);
    assert!(attributes.names(key, &native).is_empty());
    assert!(
        attributes
            .packet(1, &registry, |_| Native::new(3.))?
            .unwrap()
            .ends_with(&[0])
    );
    Ok(())
}
