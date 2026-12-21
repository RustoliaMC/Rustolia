use super::{Anvils, EnchantCommand, Error, Item, RegistrySnapshot, apply};
use crate::nbt::{self, Limits, Tag};
use crate::registry::VANILLA_SNAPSHOT;
use std::{fs, io, process::Command};

#[test]
#[ignore = "requires JDK 25, assembled Canvas and the vanilla registry snapshot"]
fn enchant_command_results_and_saved_stacks_match_canvas() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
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
        "parity/enchantments/command.gradle",
        ":canvas-server:rustoliaEnchantCommand",
    ])
    .arg(format!("-PrustoliaTrace={}", dir.path().display()))
    .output()?;
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let tables = Anvils::load(dir.path().join("anvil.json"), &registry)?;
    let bytes = fs::read(dir.path().join("commands.nbt"))?;
    let trace = nbt::read_file(&bytes, Limits::default()).unwrap();
    let Some(Tag::List(rows)) = trace.get("cases") else {
        panic!("missing Java command trace");
    };
    assert_eq!(rows.len(), 32);
    let mut combinations = 0_u8;
    for (i, row) in rows.iter().enumerate() {
        let Tag::Compound(row) = row else {
            panic!("invalid row {i}")
        };
        let (
            Some(Tag::String(id)),
            Some(&Tag::Int(level)),
            Some(&Tag::Int(flags)),
            Some(Tag::String(expected)),
        ) = (
            row.get("id"),
            row.get("level"),
            row.get("flags"),
            row.get("result"),
        )
        else {
            panic!("missing inputs for row {i}")
        };
        let settings = EnchantCommand {
            uncap_max_level: flags & 1 != 0,
            allow_enchants_on_unsupported_items: flags & 2 != 0,
            allow_enchanting_with_incompatible_enchants: flags & 4 != 0,
        };
        combinations |= 1 << flags;
        let mut held = match row.get("before") {
            None => None,
            Some(Tag::Compound(stack)) => Some(Item::parse(stack)?),
            _ => panic!("invalid held item in row {i}"),
        };
        let id = id.to_string_lossy();
        let outcome = match apply(&tables, &registry, &settings, held.as_mut(), &id, level) {
            Ok(()) => "success".to_owned(),
            Err(Error::Itemless) => "itemless".to_owned(),
            Err(Error::Incompatible(name)) => format!("incompatible {name}"),
            Err(Error::Level(max)) => format!("level {max}"),
            Err(Error::Invalid) => panic!("unsupported Java stack in row {i}"),
        };
        assert_eq!(outcome, expected.to_string_lossy(), "row {i} {id} {level}");
        let saved = held.map(|stack| stack.compound(None));
        assert_eq!(saved.as_ref(), row.get("after"), "row {i} {id} {level}");
    }
    assert_eq!(combinations, u8::MAX);
    Ok(())
}

#[test]
fn datapack_enchant_command_checks_custom_levels_items_and_exclusive_sets() -> io::Result<()> {
    use crate::{
        anvil::VANILLA_ANVIL,
        commands::{Command, CommandSet},
        datapack::{DataPackOverlay, tests::write_pack},
        enchanting::{Enchanting, VANILLA_ENCHANTING},
        enchantments::REGISTRY,
    };
    use serde_json::json;

    let base = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let tables = Anvils::load(VANILLA_ANVIL, &base)?;
    let root = tempfile::tempdir()?;
    let enchantment = json!({
        "description": {"text":"Honed"},
        "supported_items": ["minecraft:diamond_sword", "minecraft:enchanted_book"],
        "primary_items": "minecraft:diamond_sword",
        "weight": 3,
        "max_level": 3,
        "min_cost": {"base":1,"per_level_above_first":2},
        "max_cost": {"base":30,"per_level_above_first":2},
        "anvil_cost": 2,
        "slots": ["mainhand"],
        "exclusive_set": ["minecraft:sharpness"],
        "effects": {"minecraft:damage":[{"effect":{"type":"minecraft:add","value":2.5}}]},
    });
    write_pack(
        root.path(),
        "honed",
        None,
        &[
            ("example/enchantment/honed.json", &enchantment.to_string()),
            (
                "minecraft/tags/enchantment/in_enchanting_table.json",
                r#"{"replace":true,"values":["example:honed"]}"#,
            ),
        ],
    )?;
    let load = DataPackOverlay::discover(root.path(), &[], &[])?;
    load.ensure_atomic()?;
    let registry = base.with_datapacks(&load.overlay)?;
    assert_eq!(
        registry.id(REGISTRY, "minecraft:sharpness"),
        base.id(REGISTRY, "minecraft:sharpness")
    );
    let Command::Enchant {
        enchantment: id,
        level,
        ..
    } = CommandSet::all()
        .parse("enchant @s example:honed 3", [0.; 3], &registry)
        .unwrap()
    else {
        panic!("Expected an enchant command");
    };
    let mut sword = Item::new("minecraft:diamond_sword", 1)?;
    let mut book = Item::new("minecraft:enchanted_book", 1)?;
    let mut axe = Item::new("minecraft:diamond_axe", 1)?;
    let enchanting = Enchanting::load(VANILLA_ENCHANTING, &base)?;
    let offers = enchanting.offers(&sword, 17, 0, &registry)?;
    let custom = registry.id(REGISTRY, &id).unwrap();
    assert!(
        offers
            .iter()
            .flat_map(|offer| &offer.enchantments)
            .any(|offer| offer.id == custom)
    );
    assert!(
        enchanting
            .offers(&axe, 17, 0, &registry)?
            .iter()
            .all(|offer| offer.enchantments.is_empty())
    );
    let settings = EnchantCommand::default();
    assert_eq!(
        apply(&tables, &registry, &settings, None, &id, 4),
        Err(Error::Level(3))
    );
    assert!(matches!(
        apply(&tables, &registry, &settings, Some(&mut axe), &id, level),
        Err(Error::Incompatible(_))
    ));
    apply(&tables, &registry, &settings, Some(&mut sword), &id, level).unwrap();
    assert_eq!(sword.enchantment(&id), 3);
    assert!(matches!(
        apply(
            &tables,
            &registry,
            &settings,
            Some(&mut sword),
            "sharpness",
            1
        ),
        Err(Error::Incompatible(_))
    ));
    let mut sword = Item::new("minecraft:diamond_sword", 1)?;
    sword.set_enchantment("sharpness", 1, &registry)?;
    assert!(matches!(
        apply(&tables, &registry, &settings, Some(&mut sword), &id, level),
        Err(Error::Incompatible(_))
    ));
    apply(&tables, &registry, &settings, Some(&mut book), &id, 2).unwrap();
    assert_eq!(book.stored_enchantment(&id), 2);
    assert_eq!(book.enchantment(&id), 0);
    Ok(())
}
