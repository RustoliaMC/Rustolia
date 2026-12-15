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
