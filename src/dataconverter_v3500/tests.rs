use super::*;
use DataTypeId::*;

#[test]
fn assembled_canvas_registration_manifest() {
    let registry = VersionRegistry::new();
    let mut rows = include_str!("registrations.tsv")
        .lines()
        .filter(|line| !line.starts_with('#'));
    let versions: Vec<_> = rows
        .next()
        .unwrap()
        .split_whitespace()
        .map(|s| s.parse::<i32>().unwrap())
        .collect();
    assert_eq!(versions.len(), 99);
    assert_eq!(registry.versions(), versions);
    let mut actual: Vec<_> = registry
        .registrations()
        .iter()
        .map(|entry| {
            format!(
                "{}\t{}\t{:?}\t{:?}\t{}",
                entry.version.data_version,
                entry.version.step,
                entry.kind,
                entry.data_type,
                entry.id.unwrap_or("-")
            )
        })
        .collect();
    actual.sort_unstable();
    let mut expected: Vec<_> = rows.collect();
    expected.sort_unstable();
    assert_eq!(expected.len(), 237);
    assert_eq!(actual, expected);
}

#[test]
fn assembled_canvas_nbt_goldens() {
    let registry = VersionRegistry::new();
    let mut mismatches = Vec::new();
    for (index, line) in include_str!("golden.tsv")
        .lines()
        .enumerate()
        .filter(|(_, s)| !s.starts_with('#'))
    {
        let parts: Vec<_> = line.split('\t').collect();
        let [kind, from, to, input, expected] = parts.as_slice() else {
            panic!("invalid fixture at line {}", index + 1);
        };
        let kind = match *kind {
            "ItemStack" => ItemStack,
            "Entity" => Entity,
            "TileEntity" => TileEntity,
            "Chunk" => Chunk,
            "Player" => Player,
            "Level" => Level,
            "LightweightLevel" => LightweightLevel,
            "SavedDataTickets" => SavedDataTickets,
            "SavedDataRaids" => SavedDataRaids,
            "Options" => Options,
            "TextComponent" => TextComponent,
            "Particle" => Particle,
            "Hotbar" => Hotbar,
            "SavedDataRandomSequences" => SavedDataRandomSequences,
            "SavedDataScoreboard" => SavedDataScoreboard,
            "SavedDataMapData" => SavedDataMapData,
            "VillagerTrade" => VillagerTrade,
            "BlockState" => BlockState,
            "Advancements" => Advancements,
            "SavedDataWorldBorder" => SavedDataWorldBorder,
            "WorldGenSettings" => WorldGenSettings,
            "Recipe" => Recipe,
            "ItemName" => ItemName,
            "BlockName" => BlockName,
            "FlatBlockState" => FlatBlockState,
            unknown => panic!("unknown type {unknown}"),
        };
        let input =
            parse::snbt(input).unwrap_or_else(|| panic!("invalid fixture input {}", index + 1));
        let expected =
            parse::snbt(expected).unwrap_or_else(|| panic!("invalid fixture output {}", index + 1));
        let extract = |mut tag: MapTag| {
            if matches!(
                kind,
                Particle | TextComponent | Recipe | ItemName | BlockName | FlatBlockState
            ) {
                if let Some(value) = tag.remove("__value") {
                    return value;
                }
            }
            NbtValue::from(tag)
        };
        let mut actual = extract(input);
        let expected = extract(expected);
        registry.update(
            kind,
            &mut actual,
            from.parse().unwrap(),
            to.parse().unwrap(),
        );
        if actual != expected {
            mismatches.push(format!(
                "line {}: {kind:?} {from} → {to}\nactual   {actual:?}\nexpected {expected:?}",
                index + 1
            ));
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n\n"));
}

#[test]
fn version_limits_are_exclusive_at_source_and_inclusive_at_target() {
    let registry = VersionRegistry::new();
    let mut value = NbtValue::from(compound!("id": "minecraft:arrow", "Count": 1i8));
    registry.update_steps(
        ItemStack,
        &mut value,
        Version::new(3818, 3),
        Version::new(3818, 4),
    );
    assert_eq!(
        value.as_map().unwrap().get("Count"),
        Some(&NbtValue::Byte(1))
    );
    registry.update_steps(
        ItemStack,
        &mut value,
        Version::new(3818, 4),
        Version::new(3818, 5),
    );
    assert_eq!(
        value.as_map().unwrap().get("count"),
        Some(&NbtValue::Int(1))
    );
    registry.update(ItemStack, &mut value, 5000, 4990);
    assert_eq!(value, compound!("id": "minecraft:arrow", "count": 1).into());
}

#[test]
fn malformed_tags_are_safe_for_every_operation() {
    let registry = VersionRegistry::new();
    let fields = [
        "Attributes",
        "ArmorItems",
        "CustomName",
        "Inventory",
        "Passengers",
        "Properties",
        "Status",
        "components",
        "data",
        "equipment",
        "minecraft:food",
        "minecraft:pot_decorations",
        "sections",
        "tag",
        "block_entities",
        "ArmorDropChances",
        "Items",
        "spawn_data",
        "sherds",
        "minecraft:tooltip_display",
    ];
    for entry in registry.registrations() {
        let ctx = Context::new(&registry, Version::end(3563), Version::end(5023));
        let mut value = NbtValue::End;
        entry.apply(&mut value, ctx);
        let mut empty = MapTag::new().into();
        entry.apply(&mut empty, ctx);
        for wrong in [
            NbtValue::IntArray(vec![]),
            NbtValue::from(0.5f64),
            NbtValue::from("malformed"),
            NbtValue::from(vec![
                NbtValue::from("malformed"),
                NbtValue::from(MapTag::new()),
            ]),
        ] {
            let map: MapTag = fields
                .iter()
                .map(|k| ((*k).into(), wrong.clone()))
                .collect();
            entry.apply(&mut map.into(), ctx);
        }
    }
}

#[test]
fn chunk_bed_removal_exposes_event_data() {
    use std::cell::RefCell;

    let registry = VersionRegistry::new();
    let events = RefCell::new(Vec::new());
    let mut chunk = NbtValue::from(compound!(
        "__context": compound!("level_identifier": "minecraft:overworld"),
        "block_entities": vec![
            NbtValue::from(compound!("id": "minecraft:bed", "x": 5, "y": 64, "z": -6,
                "PublicBukkitValues": compound!("example:key": 4i8))),
            NbtValue::from(compound!("id": "minecraft:bed", "x": 5)),
            NbtValue::from(compound!("id": "minecraft:chest")),
        ],
    ));
    registry.update_with_block_entity_removals(
        Chunk,
        &mut chunk,
        Version::end(4884),
        Version::end(4885),
        &|event| {
            events.borrow_mut().push((
                event.level_identifier.to_owned(),
                event.id.to_owned(),
                event.position,
                event.persistent_data.cloned(),
            ))
        },
    );
    assert_eq!(
        events.into_inner(),
        vec![(
            "minecraft:overworld".to_owned(),
            "minecraft:bed".to_owned(),
            [5, 64, -6],
            Some(compound!("example:key": 4i8))
        )]
    );
    assert_eq!(
        chunk.as_map().unwrap().list("block_entities"),
        &[NbtValue::from(compound!("id": "minecraft:chest"))]
    );
}
