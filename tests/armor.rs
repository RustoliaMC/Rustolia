use rustolia::armor::*;
use rustolia::menu::Inventory;
use rustolia::player_data::Item;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::sync::OnceLock;

fn tables() -> (&'static Armor, &'static RegistrySnapshot) {
    static DATA: OnceLock<(Armor, RegistrySnapshot)> = OnceLock::new();
    let (table, registry) = DATA.get_or_init(|| {
        let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
        (Armor::load(VANILLA_ARMOR, &registry).unwrap(), registry)
    });
    (table, registry)
}

fn kit(name: &str) -> Inventory {
    let mut inventory: Inventory = std::array::from_fn(|_| None);
    for (slot, piece) in
        inventory[36..40]
            .iter_mut()
            .zip(["boots", "leggings", "chestplate", "helmet"])
    {
        *slot = Some(Item::new(&format!("{name}_{piece}"), 1).unwrap());
    }
    inventory
}

#[test]
fn armor_defaults_and_equipment_break_events() {
    let stats = ArmorStats::default();
    assert_eq!(stats.absorb(0.5), 0.5);
    assert_eq!(stats.absorb(24.), 24.);
    assert_eq!(break_event(35), None);
    assert_eq!(break_event(40), None);
    for index in 36..40 {
        assert_eq!(
            break_packet(0x12345678, index).unwrap(),
            [0x12, 0x34, 0x56, 0x78, (88 - index) as u8]
        );
    }
    assert!(break_packet(1, 42).is_err());
}

#[test]
#[ignore = "requires vanilla registry and armor snapshots"]
fn ordinary_armor_attributes_and_fire_resistant_items() {
    let (table, r) = tables();
    assert_eq!(table.len(), 38);
    let mut n = kit("netherite");
    let old = n.clone();
    let stats = table.stats(&n, r).unwrap();
    assert_eq!(
        (stats.armor, stats.toughness, stats.knockback_resistance),
        (20, 12., 0.4)
    );
    let lava = table.hurt(&mut n, r, "lava", 4.).unwrap();
    assert!(lava.damage < 1.);
    assert_eq!(lava.exhaustion, 0.1);
    assert_eq!(n, old);
    assert!(lava.changed.is_empty());
    for name in [
        "fall",
        "ender_pearl",
        "minecraft:drown",
        "on_fire",
        "starve",
        "out_of_world",
        "in_wall",
    ] {
        let hit = table.hurt(&mut n, r, name, 2.).unwrap();
        assert_eq!(hit.damage, 2., "{name}");
        assert!(hit.changed.is_empty());
    }
    assert_eq!(n, old);
    let hit = table.hurt(&mut n, r, "cactus", 8.).unwrap();
    assert_eq!(hit.changed, [36, 37, 38, 39]);
    assert!(hit.broken.is_empty());
    assert!(n[36..40].iter().flatten().all(|i| i.damage() == 2));
    assert_eq!(table.stats(&n, r).unwrap(), stats);
}

#[test]
#[ignore = "requires vanilla registry and armor snapshots"]
fn pearl_uses_fall_protection_without_armor_wear() {
    let (table, r) = tables();
    let mut inventory = kit("diamond");
    for (slot, name) in [
        (36, "feather_falling"),
        (37, "protection"),
        (38, "projectile_protection"),
    ] {
        inventory[slot]
            .as_mut()
            .unwrap()
            .set_enchantment(name, 4, r)
            .unwrap();
    }
    let old = inventory.clone();
    let hit = table.hurt(&mut inventory, r, "ender_pearl", 5.).unwrap();
    // LivingEntity.handleEntityDamage stores a float delta, then the
    // double-valued Bukkit event adds it to the original damage.
    let reduced = 5f32 * (1. - 16. / 25.);
    let modifier = reduced - 5.;
    assert_eq!(hit.damage, (5. + f64::from(modifier)) as f32);
    assert_eq!(hit.exhaustion, 0.);
    assert_eq!(inventory, old);
}

#[test]
#[ignore = "requires vanilla registry and armor snapshots"]
fn break_uses_pre_damage_armor_and_helmet_gets_a_second_wear_pass() {
    let (table, r) = tables();
    let mut inventory = kit("iron");
    inventory[38] = Some(Item::new("elytra", 1).unwrap());
    let mut helmet = inventory[39].take().unwrap();
    let max = r
        .item_metadata(r.id("minecraft:item", &helmet.id).unwrap())
        .unwrap()
        .max_damage;
    helmet.set_damage(max - 2).unwrap();
    inventory[39] = Some(helmet);
    let stats = table.stats(&inventory, r).unwrap();
    assert_eq!(stats.armor, 9);
    let hit = table.hurt(&mut inventory, r, "falling_anvil", 4.).unwrap();
    assert_eq!(hit.damage, stats.absorb(3.));
    assert_eq!(hit.broken, [39]);
    assert_eq!(hit.changed, [39, 36, 37]);
    assert_eq!(inventory[38].as_ref().unwrap().damage(), 0);
    assert!(inventory[39].is_none());
    assert_eq!(table.stats(&inventory, r).unwrap().armor, 7);
    inventory[39] = Some(Item::new("carved_pumpkin", 1).unwrap());
    let hit = table.hurt(&mut inventory, r, "falling_block", 4.).unwrap();
    assert!(!hit.changed.contains(&39));
    assert_eq!(hit.damage, table.stats(&inventory, r).unwrap().absorb(3.));
}

#[test]
#[ignore = "requires vanilla registry and armor snapshots"]
fn unknown_damage_invalid_equipment_and_bad_tables_do_not_change_gear() {
    let (table, r) = tables();
    let mut n = kit("iron");
    let old = n.clone();
    for (cause, amount) in [
        ("minecraft:unknown", 1.),
        ("lava", -0.1),
        ("fall", f32::INFINITY),
        ("cactus", f32::NAN),
    ] {
        assert!(table.hurt(&mut n, r, cause, amount).is_err());
        assert_eq!(n, old);
    }
    assert_eq!(
        table.hurt(&mut n, r, "lava", 0.).unwrap(),
        ArmorHit::default()
    );
    n[39] = Some(Item::new("iron_boots", 1).unwrap());
    let old = n.clone();
    assert!(table.hurt(&mut n, r, "cactus", 4.).is_err());
    assert_eq!(n, old);
    let data = std::fs::read(VANILLA_ARMOR).unwrap();
    let mut raw: serde_json::Value = serde_json::from_slice(&data).unwrap();
    raw["causes"][0]["name"] = serde_json::json!("minecraft:other");
    assert!(Armor::from_bytes(&serde_json::to_vec(&raw).unwrap(), r).is_err());
    assert!(Armor::from_bytes(&data[..100], r).is_err());
}
