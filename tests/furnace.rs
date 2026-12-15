use rustolia::chunk::{BlockState, ChunkData};
use rustolia::furnace::{Furnace, FurnaceKind, Furnaces, VANILLA_FURNACES};
use rustolia::menu::{Click, ContainerInput, Inventory, Menu};
use rustolia::nbt::{Compound, Tag};
use rustolia::player_data::Item;
use rustolia::random::LegacyRandomSource;
use rustolia::region::ChunkPos;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::sync::{Arc, OnceLock};

fn registry() -> &'static RegistrySnapshot {
    static DATA: OnceLock<RegistrySnapshot> = OnceLock::new();
    DATA.get_or_init(|| RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap())
}
fn tables() -> &'static Arc<Furnaces> {
    static DATA: OnceLock<Arc<Furnaces>> = OnceLock::new();
    DATA.get_or_init(|| Arc::new(Furnaces::load(VANILLA_FURNACES, registry()).unwrap()))
}
fn stack(id: &str, n: u8) -> Option<Item> {
    Some(Item::new(id, n).unwrap())
}
fn furnace(kind: FurnaceKind, input: &str, fuel: &str, n: u8) -> Furnace {
    let mut entity = Furnace::new(kind);
    entity
        .set_slots(
            &[stack(input, n), stack(fuel, 1), None],
            tables(),
            registry(),
        )
        .unwrap();
    entity
}
fn set(entity: &mut Furnace, slot: usize, item: Option<Item>) {
    let mut slots = entity.slots().clone();
    slots[slot] = item;
    entity.set_slots(&slots, tables(), registry()).unwrap();
}

#[test]
fn sided_slots_and_paper_multiplier_limits() {
    assert_eq!(Furnace::slots_for_face(0), &[2, 1]);
    assert_eq!(Furnace::slots_for_face(1), &[0]);
    for face in 2..=5 {
        assert_eq!(Furnace::slots_for_face(face), &[1]);
    }
    assert!(Furnace::slots_for_face(6).is_empty());
    let mut entity = Furnace::new(FurnaceKind::Furnace);
    for multiplier in [-1., 201., f64::NAN, f64::INFINITY] {
        assert!(entity.set_cook_speed_multiplier(multiplier).is_err());
    }
    for multiplier in [0., 0.5, 1., 200.] {
        entity.set_cook_speed_multiplier(multiplier).unwrap();
    }
}

#[test]
#[ignore = "requires vanilla registry and furnace snapshots"]
fn fuel_context_cook_speed_and_output_award() {
    for (kind, recipes, ticks, speed) in [
        (FurnaceKind::Furnace, 73, 4001, 1.),
        (FurnaceKind::BlastFurnace, 25, 2000, 2.),
        (FurnaceKind::Smoker, 9, 2000, 2.),
    ] {
        let block = stack("dried_kelp_block", 1).unwrap();
        assert_eq!(tables().recipe_count(kind), recipes);
        assert_eq!(tables().fuel_count(kind), 347);
        let fuel = tables().fuel(kind, &block).unwrap();
        assert_eq!((fuel.ticks, fuel.speed), (ticks, speed));
    }
    let mut entity = furnace(FurnaceKind::BlastFurnace, "raw_iron", "coal", 2);
    assert_eq!(entity.data(), [0, 0, 0, 200]);
    let start = entity.tick(tables());
    assert!(start.lit_changed && start.slots_changed && !start.cooked);
    assert_eq!(entity.data(), [800, 800, 1, 100]);
    entity.adjust_cook_speed(0., tables()).unwrap();
    assert_eq!(entity.data()[3], i32::MAX);
    entity.adjust_cook_speed(1.7, tables()).unwrap();
    assert_eq!(entity.data()[3], 59);
    for _ in 1..59 {
        entity.tick(tables());
    }
    assert_eq!(entity.slots()[2], stack("iron_ingot", 1));
    assert_eq!(entity.recipes_used().values().copied().sum::<i32>(), 1);
    let mut random = LegacyRandomSource::new(0);
    let xp = entity.take_experience(tables(), &mut random);
    assert!(matches!(xp, 0 | 1));
    assert!(entity.recipes_used().is_empty());
    assert_eq!(entity.take_experience(tables(), &mut random), 0);
}

#[test]
#[ignore = "requires vanilla registry and furnace snapshots"]
fn wet_sponge_and_blocked_output_do_not_lose_bucket_or_ingredient() {
    let mut entity = furnace(FurnaceKind::Furnace, "wet_sponge", "lava_bucket", 1);
    set(&mut entity, 2, stack("dirt", 1));
    assert!(entity.tick(tables()).sleeping);
    assert_eq!(entity.slots()[1], stack("lava_bucket", 1));
    set(&mut entity, 2, None);
    entity.tick(tables());
    assert_eq!(entity.slots()[1], stack("bucket", 1));
    assert!(entity.can_take_through(1, 0));
    assert!(!entity.can_place(1, &stack("bucket", 1).unwrap(), tables()));
    for _ in 1..200 {
        entity.tick(tables());
    }
    assert_eq!(
        entity.slots(),
        &[None, stack("water_bucket", 1), stack("sponge", 1)]
    );
    assert!(entity.can_take_through(1, 0));
    assert!(!entity.can_take_through(0, 0));
    assert_eq!(entity.data(), [19801, 20000, 0, 200]);
}

#[test]
#[ignore = "requires vanilla registry and furnace snapshots"]
fn cooldown_wakes_and_only_new_ingredients_reset_progress() {
    let mut entity = furnace(FurnaceKind::Furnace, "sand", "stick", 1);
    for _ in 0..100 {
        entity.tick(tables());
    }
    set(&mut entity, 0, stack("sand", 2));
    assert_eq!(entity.data(), [1, 100, 100, 200]);
    assert!(entity.tick(tables()).lit_changed);
    assert_eq!(entity.data(), [0, 100, 98, 200]);
    for _ in 0..48 {
        assert!(!entity.tick(tables()).sleeping);
    }
    assert!(entity.tick(tables()).sleeping);
    set(&mut entity, 1, stack("coal", 1));
    assert!(entity.tick(tables()).lit_changed);
    set(&mut entity, 0, stack("cobblestone", 1));
    assert_eq!(entity.data(), [1600, 1600, 0, 200]);
    let before = entity.clone();
    assert!(
        entity
            .set_slots(&[stack("sand", 66), None, None], tables(), registry())
            .is_err()
    );
    assert_eq!(entity, before);
}

#[test]
#[ignore = "requires vanilla registry and furnace snapshots"]
fn menu_keeps_shared_slots_and_reports_result_takes() {
    let mut entity = furnace(FurnaceKind::Furnace, "sand", "stick", 1);
    set(&mut entity, 2, stack("glass", 12));
    let mut menu = Menu::furnace(21, &entity, tables().clone()).unwrap();
    assert!(menu.is_furnace() && !menu.is_workbench());
    assert_eq!(menu.slot_count(), 39);
    assert_eq!(menu.container(), entity.slots());
    assert!(menu.crafting().is_empty());
    assert_eq!(menu.player_index(3), Some(9));
    assert_eq!(menu.player_index(30), Some(0));
    assert!(menu.furnace_data_packet(4, 0).is_err());
    let mut inv: Inventory = std::array::from_fn(|_| None);
    let take = Click::new(21, 0, 2, 1, ContainerInput::Pickup);
    let changes = menu.click(&mut inv, &take, false, registry()).unwrap();
    assert_eq!(changes.furnace_taken, 6);
    assert_eq!(menu.cursor(), stack("glass", 6).as_ref());
    assert!(menu.close(&mut inv, registry()).unwrap().is_empty());
    assert_eq!(
        menu.container(),
        [stack("sand", 1), stack("stick", 1), stack("glass", 6)]
    );
    assert_eq!(inv[0], stack("glass", 6));
}

fn chunk(change: impl FnOnce(&mut Compound)) -> ChunkData {
    let entity = furnace(FurnaceKind::Smoker, "beef", "coal", 3);
    let mut chunk =
        ChunkData::new_flat(ChunkPos::new(-2, 2), -2, 1, &[], "minecraft:plains").unwrap();
    chunk
        .set_block(-17, -18, 33, BlockState::new("minecraft:smoker"))
        .unwrap();
    chunk
        .set_furnace(-17, -18, 33, &entity, registry())
        .unwrap();
    let mut fields = chunk.into_nbt();
    let Some(Tag::List(items)) = fields.get_mut("block_entities") else {
        panic!()
    };
    let Tag::Compound(root) = &mut items[0] else {
        panic!()
    };
    change(root);
    ChunkData::from_nbt(fields).unwrap()
}

#[test]
#[ignore = "requires vanilla registry and furnace snapshots"]
fn chunk_roundtrip_preserves_unknown_nbt_and_protects_locked_furnaces() {
    let mut storage = chunk(|fields| {
        fields.insert("plugin", Tag::Long(-42));
    });
    let mut entity = storage.furnace(-17, -18, 33, registry()).unwrap();
    for _ in 0..201 {
        entity.tick(tables());
    }
    storage
        .set_furnace(-17, -18, 33, &entity, registry())
        .unwrap();
    assert_eq!(storage.furnace(-17, -18, 33, registry()).unwrap(), entity);
    let Tag::Compound(root) = &storage.block_entities().unwrap()[0] else {
        panic!()
    };
    assert_eq!(root.get("plugin"), Some(&Tag::Long(-42)));
    assert!(storage.remove_furnace(-17, -18, 33, registry()).is_err());
    for (key, value) in [
        ("id", Tag::String("minecraft:furnace".into())),
        ("lock", Tag::Compound(Compound::new())),
        ("Items", Tag::List(vec![Tag::Int(3)])),
        ("lit_total_time", Tag::Int(-50)),
        ("speed_multiplier", Tag::Float(f32::NAN.to_bits())),
    ] {
        let mut bad = chunk(|fields| {
            fields.insert(key, value);
        });
        let before = bad.to_nbt();
        assert!(bad.furnace(-17, -18, 33, registry()).is_err());
        assert!(bad.set_furnace(-17, -18, 33, &entity, registry()).is_err());
        assert!(bad.remove_furnace(-17, -18, 33, registry()).is_err());
        assert_eq!(before, bad.to_nbt());
    }
    let mut plain = chunk(|_| {});
    assert_eq!(
        plain
            .remove_furnace(-17, -18, 33, registry())
            .unwrap()
            .kind(),
        FurnaceKind::Smoker
    );
    assert!(plain.block_entities().unwrap().is_empty());
}
