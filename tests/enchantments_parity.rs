use rustolia::crafting::{RecipeBook, VANILLA_RECIPES};
use rustolia::menu::{self, Click, Inventory, Menu};
use rustolia::nbt::{self, Limits};
use rustolia::player_data::{Item, PlayerData, PlayerPose};
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::fs;
use std::process::Command;

fn next<'a>(data: &mut &'a [u8]) -> &'a [u8] {
    let size = u32::from_be_bytes(data[..4].try_into().unwrap()) as usize;
    let (result, tail) = data[4..].split_at(size);
    *data = tail;
    result
}

fn stacks(r: &RegistrySnapshot) -> [Item; 5] {
    let mut first = Item::new("diamond_pickaxe", 1).unwrap();
    first.set_damage(1510).unwrap();
    first.set_enchantment("unbreaking", 3, r).unwrap();
    first.set_enchantment("vanishing_curse", 1, r).unwrap();
    first.set_enchantment("efficiency", 5, r).unwrap();
    let repair = r
        .id("minecraft:data_component_type", "minecraft:repair_cost")
        .unwrap();
    assert!(repair < 128);
    assert!(menu::read_patch(&[1, 0, repair as u8, 2, 130, 1], r, &mut first).unwrap());
    let mut second = Item::new("diamond_pickaxe", 1).unwrap();
    second.set_damage(1461).unwrap();
    second.set_enchantment("vanishing_curse", 3, r).unwrap();
    second.set_enchantment("binding_curse", 1, r).unwrap();
    let book = RecipeBook::load(VANILLA_RECIPES, r).unwrap();
    let grid = [Some(first.clone()), Some(second.clone()), None, None];
    let repaired = book.resolve(&grid, r).unwrap().unwrap().result;
    let mut book = Item::new("enchanted_book", 1).unwrap();
    for (index, key) in r
        .entries("minecraft:enchantment")
        .unwrap()
        .iter()
        .enumerate()
        .rev()
    {
        book.set_stored_enchantment(key, 255 - index as u8, r)
            .unwrap();
    }
    let mut helmet = Item::new("diamond_helmet", 1).unwrap();
    helmet.set_enchantment("respiration", 3, r).unwrap();
    helmet.set_enchantment("protection", 4, r).unwrap();
    [first, second, repaired, book, helmet]
}

#[test]
#[ignore = "requires vanilla registry and crafting snapshots, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_item_codecs_repair_and_client_predictions() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let r = &RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let stacks = stacks(r);
    let mut wire = vec![];
    for stack in &stacks {
        menu::write_stack(&mut wire, r, Some(stack)).unwrap();
    }
    fs::write(dir.join("wire"), wire).unwrap();
    let output = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "-I",
        "parity/enchantments/trace.gradle",
        ":canvas-server:rustoliaEnchantmentTrace",
    ])
    .arg(format!("-PrustoliaEnchantmentTrace={}", dir.display()))
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "enchantment trace failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let nbt = fs::read(dir.join("java.nbt")).unwrap();
    let saved = nbt::read_file(&nbt, Limits::default()).unwrap();
    const ID: [u8; 16] = 0xfedcba98_7654_4abc_8def_001122334455_u128.to_be_bytes();
    let mut root = PlayerData::new_creative("LocalPlayer", ID, PlayerPose::default())
        .unwrap()
        .into_nbt();
    root.insert("Inventory", saved.get("Inventory").unwrap().clone());
    let data = PlayerData::from_nbt(root, ID).unwrap();
    let trace = fs::read(dir.join("trace")).unwrap();
    let mut trace = &trace[..];
    for (index, stack) in stacks.into_iter().enumerate() {
        assert_eq!(data.inventory(index).unwrap().as_ref(), Some(&stack));
        let mut wire = vec![];
        menu::write_stack(&mut wire, r, Some(&stack)).unwrap();
        assert_eq!(wire, next(&mut trace), "normal stack {index}");
        let mut parsed = Item::new(&stack.id, stack.count).unwrap();
        assert!(menu::read_patch(next(&mut trace), r, &mut parsed).unwrap());
        assert_eq!(stack, parsed, "creative patch {index}");
        let click = Click::decode(next(&mut trace), r).unwrap();
        let mut menu = Menu::inventory();
        let mut inventory: Inventory = std::array::from_fn(|_| None);
        inventory[0] = Some(stack.clone());
        let changed = menu.click(&mut inventory, &click, false, r).unwrap();
        assert!(changed.corrections.is_empty());
        assert!(!changed.correct_cursor, "predicted stack {index}");
        assert_eq!(menu.cursor(), Some(&stack));
    }
    assert!(trace.is_empty());
    effects(&fs::read(dir.join("effects")).unwrap(), r);
}

fn effects(bytes: &[u8], r: &RegistrySnapshot) {
    use rustolia::enchantments::{Passives, mend, tool_wear};
    use rustolia::random::{LegacyRandomSource, RandomSource};
    fn take<const N: usize>(bytes: &mut &[u8]) -> [u8; N] {
        let (b, tail) = bytes.split_at(N);
        *bytes = tail;
        b.try_into().unwrap()
    }
    fn int(bytes: &mut &[u8]) -> i32 {
        i32::from_be_bytes(take(bytes))
    }
    let mut bytes = bytes;
    let mut random = LegacyRandomSource::new(93821);
    let slots = [3, 40, 36, 37, 38, 39];
    let names = [
        "diamond_pickaxe",
        "shield",
        "iron_boots",
        "iron_leggings",
        "iron_chestplate",
        "iron_helmet",
    ];
    for n in [0, 1, 2, 3, 4, 5, 32, 255] {
        let mut inventory: Inventory = std::array::from_fn(|_| None);
        for (slot, name) in slots.into_iter().zip(names) {
            let mut item = Item::new(name, 1).unwrap();
            for key in [
                "fire_protection",
                "blast_protection",
                "respiration",
                "aqua_affinity",
                "depth_strider",
                "swift_sneak",
                "efficiency",
                "unbreaking",
            ] {
                item.set_enchantment(key, n, r).unwrap();
            }
            inventory[slot] = Some(item);
        }
        let p = Passives::from_inventory(&inventory, 3);
        assert_eq!(p.packet(2089, r).unwrap(), next(&mut bytes), "level {n}");
        for value in [
            p.burning_time(),
            p.explosion_knockback_resistance(),
            f64::from(p.respiration),
            p.submerged_mining_speed(),
            p.water_movement_efficiency(),
            p.sneaking_speed(),
            f64::from(p.mining_speed(8., false)) - 8.,
        ] {
            assert_eq!(
                value,
                f64::from_be_bytes(take(&mut bytes)),
                "passive level {n}"
            );
        }
        for i in 0..160 {
            assert_eq!(
                p.decrease_air_supply(70 - i, &mut random),
                int(&mut bytes),
                "air {i} level {n}"
            );
        }
        for water in [false, true] {
            for base in [1., 8.] {
                assert_eq!(
                    p.mining_speed(base, water),
                    f32::from_be_bytes(take(&mut bytes)),
                    "mining {base} level {n}"
                );
            }
        }
        let tool = inventory[3].as_ref().unwrap();
        for damage in [1, 2, 3, 5, 12, 127, 128, 129, 130, 200, 1024, 10000] {
            assert_eq!(
                tool_wear(tool, damage, &mut random) as i32,
                int(&mut bytes),
                "damage {damage} level {n}"
            );
        }
        assert_eq!(random.next_int(), int(&mut bytes), "stream after level {n}");
    }
    for n in 0..42 {
        let mut inventory: Inventory = std::array::from_fn(|_| None);
        for (i, (slot, name)) in slots.into_iter().zip(names).enumerate() {
            let mut item = Item::new(name, 1).unwrap();
            if n & (1 << i) == 0 {
                item.set_enchantment("mending", 1, r).unwrap();
            }
            item.set_damage(((n * 7 + i * 11) % 16) as u32).unwrap();
            inventory[slot] = Some(item);
        }
        let xp = 1 + (n * 13) % 32;
        let result = mend(&mut inventory, 3, xp as i32, r, &mut random).unwrap();
        assert_eq!(result.remaining, int(&mut bytes), "mending {n}");
        let changed: Vec<_> = (0..int(&mut bytes))
            .map(|_| slots[int(&mut bytes) as usize])
            .collect();
        assert_eq!(result.changed, changed, "repair order {n}");
        for slot in slots {
            assert_eq!(
                inventory[slot].as_ref().unwrap().damage(),
                int(&mut bytes) as u32,
                "slot {slot} in repair {n}"
            );
        }
        assert_eq!(
            random.next_int(),
            int(&mut bytes),
            "stream after repair {n}"
        );
    }
    assert!(bytes.is_empty());
}
