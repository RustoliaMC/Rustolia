use rustolia::brewing::{Brewing, BrewingStand, STAND, VANILLA_BREWING};
use rustolia::chunk::{BlockState, ChunkData};
use rustolia::menu::{self, Click, ContainerInput, Menu};
use rustolia::nbt::{Compound, Tag};
use rustolia::player_data::{Item, PlayerData, PlayerPose};
use rustolia::region::ChunkPos;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::sync::{Arc, OnceLock};

fn tables() -> (&'static RegistrySnapshot, Arc<Brewing>) {
    static DATA: OnceLock<(RegistrySnapshot, Arc<Brewing>)> = OnceLock::new();
    let (r, t) = DATA.get_or_init(|| {
        let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
        let tables = Brewing::load(VANILLA_BREWING, &registry).unwrap();
        (registry, Arc::new(tables))
    });
    (r, t.clone())
}

fn stack(name: &str, count: u8) -> Option<Item> {
    Some(Item::new(name, count).unwrap())
}
fn potion(form: &str, potion: &str) -> Option<Item> {
    let mut item = Item::new(form, 1).unwrap();
    item.set_potion(potion, tables().0).unwrap();
    Some(item)
}
fn stand(input: Option<Item>, reagent: Option<Item>) -> BrewingStand {
    let (r, t) = tables();
    let mut stand = BrewingStand::default();
    stand
        .set_slots(
            &[input, None, None, reagent, stack("blaze_powder", 1)],
            &t,
            r,
        )
        .unwrap();
    stand
}

#[test]
#[ignore = "requires vanilla registry and brewing snapshots"]
fn cancelling_mid_batch_spends_one_charge_and_another_for_the_restart() {
    let (r, t) = tables();
    let mut stand = stand(potion("potion", "awkward"), stack("magma_cream", 2));
    assert_eq!(stand.data(), [0; 4]);
    stand.tick(&t);
    assert_eq!(stand.data(), [400, 19, 400, 20]);
    for _ in 0..8 {
        stand.tick(&t);
    }
    let mut slots = stand.slots().clone();
    slots[3] = stack("sugar", 1);
    stand.set_slots(&slots, &t, r).unwrap();
    assert!(!stand.tick(&t).completed);
    assert_eq!(stand.data(), [0, 19, 400, 20]);
    stand.tick(&t);
    assert_eq!(stand.data(), [400, 18, 400, 20]);
    for _ in 0..399 {
        assert!(!stand.tick(&t).completed);
    }
    assert_eq!(stand.data()[0], 1);
    // The last tick rechecks the current recipe before the interruption branch.
    slots[3] = stack("magma_cream", 1);
    stand.set_slots(&slots, &t, r).unwrap();
    assert!(stand.tick(&t).completed);
    assert_eq!(stand.slots()[0], potion("potion", "fire_resistance"));
    assert!(stand.slots()[3].is_none());
    assert!(stand.tick(&t).sleeping);
}

#[test]
#[ignore = "requires vanilla registry and brewing snapshots"]
fn dragon_breath_returns_one_bottle_and_preserves_unmatched_inputs() {
    let (r, t) = tables();
    for count in [1, 2] {
        let mut stand = stand(
            potion("splash_potion", "strength"),
            stack("dragon_breath", count),
        );
        let mut slots = stand.slots().clone();
        slots[1] = potion("potion", "healing");
        slots[2] = stack("glass_bottle", 1);
        stand.set_slots(&slots, &t, r).unwrap();
        for _ in 0..400 {
            assert!(!stand.tick(&t).completed);
        }
        let step = stand.tick(&t);
        assert!(step.completed);
        assert_eq!(stand.slots()[0], potion("lingering_potion", "strength"));
        assert_eq!(stand.slots()[1..3], slots[1..3]);
        if count == 1 {
            assert_eq!(stand.slots()[3], stack("glass_bottle", 1));
            assert!(step.dropped.is_empty());
        } else {
            assert_eq!(stand.slots()[3], stack("dragon_breath", 1));
            assert_eq!(step.dropped, vec![Item::new("glass_bottle", 1).unwrap()]);
        }
    }
}

fn chunk(change: impl FnOnce(&mut Compound)) -> ChunkData {
    let mut chunk =
        ChunkData::new_flat(ChunkPos::new(-2, 2), -2, 1, &[], "minecraft:plains").unwrap();
    chunk
        .set_block(
            -17,
            -18,
            33,
            BlockState::new(STAND)
                .with_property("has_bottle_0", "true")
                .with_property("has_bottle_1", "false")
                .with_property("has_bottle_2", "false"),
        )
        .unwrap();
    let value = stand(potion("potion", "water"), stack("nether_wart", 1));
    chunk
        .set_brewing_stand(-17, -18, 33, &value, tables().0)
        .unwrap();
    let mut fields = chunk.into_nbt();
    let Some(Tag::List(entries)) = fields.get_mut("block_entities") else {
        panic!()
    };
    let Tag::Compound(entity) = &mut entries[0] else {
        panic!()
    };
    change(entity);
    ChunkData::from_nbt(fields).unwrap()
}

#[test]
#[ignore = "requires vanilla registry and brewing snapshots"]
fn saves_retain_foreign_fields_and_protect_locked_or_malformed_entities() {
    let (r, t) = tables();
    let mut c = chunk(|fields| {
        fields.insert("plugin", Tag::Long(1234));
        fields.insert("CustomName", Tag::String("Custom stand".into()));
    });
    let mut stand = c.brewing_stand(-17, -18, 33, r).unwrap();
    stand.tick(&t);
    c.set_brewing_stand(-17, -18, 33, &stand, r).unwrap();
    assert_eq!(c.brewing_stand(-17, -18, 33, r).unwrap(), stand);
    assert!(c.remove_brewing_stand(-17, -18, 33, r).is_err());
    let Tag::Compound(entity) = &c.block_entities().unwrap()[0] else {
        panic!()
    };
    assert_eq!(entity.get("plugin"), Some(&Tag::Long(1234)));
    assert_eq!(
        entity.get("CustomName"),
        Some(&Tag::String("Custom stand".into()))
    );
    for (name, tag) in [
        ("Lock", Tag::String("key".into())),
        ("keepPacked", Tag::Byte(1)),
        ("Fuel", Tag::Int(-1)),
        ("speed_multiplier", Tag::Float(f32::NAN.to_bits())),
        ("Items", Tag::List(vec![Tag::Int(0)])),
        ("CustomName", Tag::Int(1)),
    ] {
        let mut c = chunk(|f| {
            f.insert(name, tag);
        });
        assert!(c.brewing_stand(-17, -18, 33, r).is_err());
        assert!(c.set_brewing_stand(-17, -18, 33, &stand, r).is_err());
    }
    let mut valid = chunk(|_| {});
    assert!(valid.remove_brewing_stand(-17, -18, 33, r).is_ok());
    assert!(valid.block_entities().unwrap().is_empty());
}

#[test]
#[ignore = "requires vanilla registry and brewing snapshots"]
fn stand_slots_accept_only_their_ingredients_and_never_settle_into_the_player_on_close() {
    let (r, t) = tables();
    let mut stand = BrewingStand::default();
    for (slot, name, count) in [
        (0, "glass_bottle", 2),
        (1, "blaze_powder", 1),
        (3, "potion", 1),
        (4, "nether_wart", 1),
    ] {
        let mut slots = stand.slots().clone();
        slots[slot] = stack(name, count);
        assert!(stand.set_slots(&slots, &t, r).is_err());
        assert!(stand.slots().iter().all(Option::is_none));
    }
    let mut menu = Menu::brewing(14, &stand, t).unwrap();
    let mut inventory = std::array::from_fn(|_| None);
    inventory[9] = stack("glass_bottle", 5);
    let click = Click::new(14, -1, 5, 0, ContainerInput::QuickMove);
    menu.click(&mut inventory, &click, false, r).unwrap();
    assert_eq!(inventory[9], stack("glass_bottle", 2));
    assert_eq!(&menu.container()[..3], vec![stack("glass_bottle", 1); 3]);
    assert!(menu.close(&mut inventory, r).unwrap().is_empty());
    assert_eq!(inventory.iter().flatten().count(), 1);
    assert_eq!(menu.container().iter().flatten().count(), 3);
    assert!(menu.brewing_data_packet(4, 0).is_err());
}

#[test]
#[ignore = "requires vanilla registry and brewing snapshots"]
fn registered_potion_references_are_checked_before_creative_patches_commit() {
    let r = tables().0;
    let id = u8::try_from(
        r.id("minecraft:data_component_type", "minecraft:potion_contents")
            .unwrap(),
    )
    .unwrap();
    assert!(id < 128);
    let mut item = Item::new("potion", 1).unwrap();
    for bytes in [
        [1, 0, id, 5, 1, 127, 0, 0, 0],
        [1, 0, id, 5, 1, 1, 1, 0, 0],
        [1, 0, id, 5, 1, 1, 0, 1, 0],
        [1, 0, id, 5, 1, 1, 0, 0, 1],
    ] {
        assert!(!menu::read_patch(&bytes, r, &mut item).unwrap());
        assert!(item.potion().is_none());
    }
    item.set_potion("healing", r).unwrap();
    assert!(item.set_potion("absent", r).is_err());
    assert_eq!(item.potion().as_deref(), Some("minecraft:healing"));
}

#[test]
fn custom_effects_remain_opaque() {
    let uuid = [4; 16];
    let mut profile = PlayerData::new_creative("LocalPlayer", uuid, PlayerPose::default()).unwrap();
    profile.set_stack(0, stack("potion", 1)).unwrap();
    let mut data = profile.into_nbt();
    let Some(Tag::List(entries)) = data.get_mut("Inventory") else {
        panic!()
    };
    let Tag::Compound(stack) = &mut entries[0] else {
        panic!()
    };
    let mut potion = Compound::new();
    potion.insert("potion", Tag::String("minecraft:water".into()));
    potion.insert(
        "custom_effects",
        Tag::List(vec![Tag::Compound(Compound::new())]),
    );
    let mut components = Compound::new();
    components.insert("minecraft:potion_contents", Tag::Compound(potion));
    stack.insert("components", Tag::Compound(components));
    let loaded = PlayerData::from_nbt(data.clone(), uuid).unwrap();
    let held = loaded.inventory(0).unwrap().as_ref().unwrap();
    assert!(held.potion().is_none());
    assert!(!menu::supported(held));
    assert_eq!(loaded.into_nbt(), data);
}

#[test]
#[ignore = "requires vanilla registry and brewing snapshots"]
fn invalid_fuel_and_registry_rows_are_rejected() {
    let r = tables().0;
    let raw: serde_json::Value =
        serde_json::from_slice(&std::fs::read(VANILLA_BREWING).unwrap()).unwrap();
    for (path, replacement) in [
        ("/protocol", serde_json::json!(1)),
        ("/fuels/0/speed", serde_json::json!(0.0)),
        ("/mixes/0/recipe", raw["mixes"][1]["recipe"].clone()),
        ("/mixes/0/potion", serde_json::json!("minecraft:missing")),
        (
            "/potions/minecraft:healing/0/effect",
            serde_json::json!("minecraft:missing"),
        ),
    ] {
        let mut copy = raw.clone();
        *copy.pointer_mut(path).unwrap() = replacement;
        assert!(Brewing::from_bytes(&serde_json::to_vec(&copy).unwrap(), r).is_err());
    }
}
