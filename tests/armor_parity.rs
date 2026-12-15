use rustolia::armor::*;
use rustolia::brewing::Effect;
use rustolia::effects::{ActiveEffects, Kind};
use rustolia::menu::Inventory;
use rustolia::player_data::Item;
use rustolia::random::{LegacyRandomSource, RandomSource};
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::fs;
use std::process::Command;

struct Reader<'a>(&'a [u8]);
impl Reader<'_> {
    fn int(&mut self) -> i32 {
        let (bytes, tail) = self.0.split_at(4);
        self.0 = tail;
        i32::from_be_bytes(bytes.try_into().unwrap())
    }
    fn float(&mut self) -> f32 {
        f32::from_bits(self.int() as u32)
    }
    fn packet(&mut self, id: u32, body: &[u8]) {
        let size = self.int() as usize;
        let (raw, tail) = self.0.split_at(size);
        self.0 = tail;
        let mut actual = 0;
        for (n, b) in raw.iter().copied().enumerate() {
            actual |= u32::from(b & 127) << (n * 7);
            if b < 128 {
                assert_eq!(actual, id);
                assert_eq!(&raw[n + 1..], body, "packet {id}");
                return;
            }
        }
        panic!("incomplete packet");
    }
}

#[test]
#[ignore = "requires vanilla registry snapshot, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_damage_modifiers_equipment_wear_and_attribute_packets() {
    const ID: i32 = 16387;
    let dir = tempfile::tempdir().unwrap();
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
        "parity/armor/trace.gradle",
        ":canvas-server:rustoliaArmorDump",
    ])
    .arg(format!("-PrustoliaArmorTrace={}", dir.path().display()))
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "armor trace failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let table = Armor::load(VANILLA_ARMOR, &registry).unwrap();
    let bytes = fs::read(dir.path().join("trace")).unwrap();
    let mut input = Reader(&bytes);
    for i in 36..40 {
        input.packet(ENTITY_EVENT, &break_packet(ID, i).unwrap());
    }
    let mut cases = 0;
    while !input.0.is_empty() {
        let variant = input.int();
        let resistance = input.int();
        let absorption = input.float();
        let mut effects = ActiveEffects::default();
        for (kind, level) in [
            (Kind::Resistance, resistance),
            (Kind::Absorption, if absorption > 0. { 4 } else { 0 }),
        ] {
            if level > 0 {
                effects
                    .drink(&[Effect {
                        effect: kind.name().into(),
                        duration: 200,
                        amplifier: (level - 1) as u8,
                        ambient: false,
                        visible: true,
                        icon: true,
                        instant: false,
                    }])
                    .unwrap();
            }
        }
        if absorption > 0. {
            effects.absorb(16. - absorption);
        }
        let mut random = LegacyRandomSource::new(i64::from(input.int()));
        let name = registry
            .name("minecraft:damage_type", input.int() as u32)
            .unwrap();
        let amount = input.float();
        let mut inventory: Inventory = std::array::from_fn(|_| None);
        for (i, item) in inventory[36..40].iter_mut().enumerate() {
            let id = input.int();
            let damage = input.int();
            if id >= 0 {
                let mut gear =
                    Item::new(registry.name("minecraft:item", id as u32).unwrap(), 1).unwrap();
                gear.set_damage(damage as u32).unwrap();
                if variant == 6 {
                    assert_eq!(name, "minecraft:ender_pearl");
                    if let Some(key) =
                        ["feather_falling", "protection", "projectile_protection"].get(i)
                    {
                        gear.set_enchantment(key, 4, &registry).unwrap();
                    }
                } else if variant != 0 {
                    let level = if variant == 5 { 255 } else { i as u8 + 1 };
                    gear.set_enchantment("unbreaking", level, &registry)
                        .unwrap();
                    if matches!(variant, 1 | 3 | 5) {
                        gear.set_enchantment(
                            "protection",
                            if variant == 5 { 255 } else { 4 },
                            &registry,
                        )
                        .unwrap();
                    }
                    if matches!(variant, 2 | 3) {
                        let key = [
                            "feather_falling",
                            "fire_protection",
                            "projectile_protection",
                            "blast_protection",
                        ][i];
                        gear.set_enchantment(key, 4, &registry).unwrap();
                        if i == 0 {
                            gear.set_enchantment("frost_walker", 1, &registry).unwrap();
                        }
                    }
                }
                *item = Some(gear);
            }
        }
        let stats = table.stats(&inventory, &registry).unwrap();
        assert_eq!(stats.armor, input.int());
        assert_eq!(stats.toughness, input.float());
        assert_eq!(stats.knockback_resistance, input.float());
        input.packet(UPDATE_ATTRIBUTES, &stats.packet(ID, &registry).unwrap());
        let old = inventory.clone();
        let immune = input.0[0] != 0;
        input.0 = &input.0[1..];
        assert_eq!(
            table.immune(&inventory, &registry, name).unwrap(),
            immune,
            "immunity for case {cases} {name}"
        );
        let hit = table
            .hurt_with_effects(
                &mut inventory,
                &registry,
                name,
                amount,
                &mut effects,
                &mut random,
            )
            .unwrap();
        assert_eq!(
            hit.damage,
            input.float(),
            "case {cases} {name} for {amount}"
        );
        assert_eq!(hit.exhaustion, input.float());
        assert_eq!(
            effects.absorption(),
            input.float(),
            "absorption in case {cases}"
        );
        assert_eq!(
            random.next_int(),
            input.int(),
            "stream for case {cases} {name}"
        );
        for i in 36..40 {
            let damage = inventory[i]
                .as_ref()
                .map_or(-1, |item| item.damage() as i32);
            assert_eq!(
                damage,
                input.int(),
                "case {cases} {name} {amount} in slot {i}"
            );
            assert_eq!(hit.changed.contains(&i), old[i] != inventory[i]);
            assert_eq!(
                hit.broken.contains(&i),
                old[i].is_some() && inventory[i].is_none()
            );
        }
        cases += 1;
    }
    assert_eq!(cases, 1084);
}
