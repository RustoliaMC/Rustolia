//! Export and verify all vanilla registries from the pinned Canvas runtime.

use rustolia::chunk::BlockState;
use rustolia::chunk_wire::ChunkIds;
use rustolia::registry::{CollisionBox, RegistrySnapshot, VANILLA_SNAPSHOT};
use std::io::ErrorKind;
use std::process::Command;

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn vanilla_runtime_ids_and_configuration_packets() {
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
        "parity/registry/dump.gradle",
        ":canvas-server:rustoliaRegistryDump",
    ])
    .output()
    .expect("start Gradle wrapper");
    assert!(
        output.status.success(),
        "Canvas registry export failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let snapshot = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    assert_eq!(snapshot.protocol_version(), 777);
    assert_eq!(snapshot.data_version(), 5023);
    assert_eq!(snapshot.registries().len(), 155);
    for (key, entries) in snapshot.registries() {
        for (id, name) in entries.iter().enumerate() {
            assert_eq!(snapshot.id(key, name), Some(id as u32));
            assert_eq!(snapshot.name(key, id as u32), Some(name.as_str()));
        }
        assert_eq!(snapshot.name(key, entries.len() as u32), None);
        assert_eq!(snapshot.id(key, "rustolia:absent"), None);
    }
    assert_eq!(
        snapshot.entries("minecraft:worldgen/biome").unwrap().len(),
        67
    );
    assert_eq!(snapshot.entries("minecraft:item").unwrap().len(), 1658);
    let item_id = |id: &str| {
        snapshot
            .id("minecraft:item", &format!("minecraft:{id}"))
            .unwrap()
    };
    let meta = |id: &str| *snapshot.item_metadata(item_id(id)).unwrap();
    for i in 0..1658 {
        let item = snapshot.item_metadata(i).unwrap();
        assert!((1..=99).contains(&item.max_stack_size));
        if item.max_damage > 0 {
            assert_eq!(item.max_stack_size, 1);
        }
    }
    assert_eq!(snapshot.item_metadata(1658), None);
    assert_eq!(meta("ender_pearl").max_stack_size, 16);
    assert_eq!(meta("stone").max_stack_size, 64);
    assert_eq!(meta("iron_pickaxe").max_damage, 250);
    assert_eq!(
        meta("milk_bucket").crafting_remainder,
        Some((item_id("bucket"), 1))
    );
    assert_eq!(meta("iron_helmet").equipment_slot, Some(5));
    assert_eq!(
        snapshot.id("minecraft:dimension_type", "minecraft:overworld"),
        Some(0)
    );
    assert_eq!(snapshot.name("minecraft:block", 0), Some("minecraft:air"));
    assert_eq!(snapshot.id("minecraft:block", "air"), None);
    assert!(snapshot.entries("minecraft:loot_table").is_some());
    assert_eq!(snapshot.block_states().len(), 35_723);
    assert_eq!(snapshot.fluid_states().len(), 37);
    let trace = format!("TRACE block predicates {}", metadata_trace(&snapshot));
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .any(|line| line == trace),
        "{trace}"
    );
    check_block_metadata(&snapshot);
    let mut tools = 0;
    let mut mining = flate2::Crc::new();
    for item in 0..1658 {
        let Some(tool) = snapshot.mining_tool(item) else {
            continue;
        };
        tools += 1;
        for id in 0..snapshot.entries("minecraft:block").unwrap().len() {
            let result = tool.evaluate(id as u32);
            mining.update(&result.speed.to_be_bytes());
            mining.update(&[result.correct_for_drops as u8]);
        }
    }
    assert!(tools > 10);
    let comparison = format!("TRACE mining {tools} {}", mining.sum());
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .any(|line| line == comparison),
        "{comparison}"
    );
    for (id, state) in snapshot.block_states().iter().enumerate() {
        let mut properties = state.pairs().collect::<Vec<_>>();
        properties.reverse();
        assert_eq!(
            snapshot.block_state_id(&state.name, &properties),
            Some(id as u32)
        );
        let default = snapshot.default_block_state(&state.name).unwrap();
        assert_eq!(snapshot.block_state(default).unwrap().name, state.name);
    }
    for (id, state) in snapshot.fluid_states().iter().enumerate() {
        let properties = state.pairs().collect::<Vec<_>>();
        assert_eq!(
            snapshot.fluid_state_id(&state.name, &properties),
            Some(id as u32)
        );
        let default = snapshot.default_fluid_state(&state.name).unwrap();
        assert_eq!(snapshot.fluid_state(default).unwrap().name, state.name);
    }
    let oak = "minecraft:oak_log";
    assert_eq!(snapshot.default_block_state(oak), Some(140));
    assert_eq!(snapshot.block_state_id(oak, &[("axis", "y")]), Some(140));
    assert_eq!(snapshot.block_state_id(oak, &[("axis", "unknown")]), None);
    assert_eq!(snapshot.block_state_id(oak, &[]), None);
    assert_eq!(
        snapshot.block_state_id(oak, &[("axis", "x"), ("axis", "y")]),
        None
    );
    let packets = snapshot.configuration_packets();
    assert_eq!(packets.len(), 35);
    assert_eq!(packets[0].id, 13);
    assert_eq!(packets[0].payload, b"\x01\x11minecraft:vanilla");
    assert_eq!(packets[1].id, 15);
    assert_eq!(packets[1].payload, [0]);
    assert!(packets[2..34].iter().all(|p| p.id == 7));
    assert_eq!(packets[34].id, 14);
    assert!(!packets[34].payload.is_empty());

    check_displays(&snapshot, &String::from_utf8_lossy(&output.stdout));
}

fn checksum(bytes: &mut [u8]) {
    let split = bytes.len() - 4;
    let mut check = flate2::Crc::new();
    check.update(&bytes[..split]);
    bytes[split..].copy_from_slice(&check.sum().to_be_bytes());
}

fn check_displays(snapshot: &RegistrySnapshot, output: &str) {
    let mut crc = flate2::Crc::new();
    let mut size = 8;
    for id in 0..1658 {
        let (component, english) = snapshot.item_display(id).unwrap();
        let bytes = rustolia::nbt::write_network(&component).unwrap();
        crc.update(english.as_bytes());
        crc.update(&bytes);
        size += 8 + english.len() + bytes.len();
    }
    assert_eq!(snapshot.item_display(1658), None);
    let trace = format!("TRACE item displays 1658 {}", crc.sum());
    assert!(output.lines().any(|line| line == trace), "{trace}");

    let mut bytes = std::fs::read(VANILLA_SNAPSHOT).unwrap();
    let start = bytes
        .windows(4)
        .rposition(|window| window == b"IDSP")
        .unwrap();
    assert!(start + size <= bytes.len() - 4);
    let action = bytes[start..start + size]
        .windows(9)
        .position(|s| s == b"show_item")
        .unwrap();
    bytes[start + action] = b'x';
    checksum(&mut bytes);
    let error = RegistrySnapshot::from_bytes(&bytes).err().unwrap();
    assert!(error.to_string().contains("item display component"));

    // A v9 snapshot ends after the blast-properties table and omits v10 sound data.
    let mut v9 = std::fs::read(VANILLA_SNAPSHOT).unwrap();
    let blast_end = start + size + 4 + snapshot.block_states().len() * 5;
    v9.truncate(blast_end + 4);
    v9[4..8].copy_from_slice(&9u32.to_be_bytes());
    checksum(&mut v9);
    let previous = RegistrySnapshot::from_bytes(&v9).unwrap();
    assert_eq!(previous.item_display(0), snapshot.item_display(0));
    assert_eq!(
        previous.configuration_packets(),
        snapshot.configuration_packets()
    );

    // Format 7 rejects snapshots carrying the Format 9+ solid-render flag bit.
    bytes.truncate(start + 4);
    bytes[4..8].copy_from_slice(&7u32.to_be_bytes());
    checksum(&mut bytes);
    let error = RegistrySnapshot::from_bytes(&bytes).err().unwrap();
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    assert!(error.to_string().contains("unknown block flags"));

    // Repair the checksum after a bad member ID to exercise packet validation.
    v9[start - 1] = 0xff;
    checksum(&mut v9);
    assert_eq!(
        RegistrySnapshot::from_bytes(&v9).err().unwrap().kind(),
        ErrorKind::InvalidData
    );
}

// Compare height predicates, lava ignition, light values, collision bounds and
// six pairs of adjacent light faces per state against Java's direct calls.
fn metadata_trace(snapshot: &RegistrySnapshot) -> u32 {
    let count = snapshot.block_states().len() as u32;
    let mut crc = flate2::Crc::new();
    for id in 0..count {
        let m = snapshot.block_metadata(id).unwrap();
        crc.update(&[
            m.is_air as u8,
            m.has_fluid as u8,
            m.motion_blocking as u8,
            m.motion_blocking_no_leaves as u8,
            m.has_block_entity as u8,
            m.suffocating as u8,
            m.redstone_conductor as u8,
            m.ignited_by_lava as u8,
            m.replaceable as u8,
            m.dynamic_shape as u8,
            m.propagates_skylight_down as u8,
            m.emission,
            m.opacity,
        ]);
        let boxes = snapshot.collision_boxes(id).unwrap();
        crc.update(&(boxes.len() as u32).to_be_bytes());
        for bounds in boxes {
            for coord in bounds.min.into_iter().chain(bounds.max) {
                crc.update(&coord.to_be_bytes());
            }
        }
        for face in 0..6 {
            let other = (id * 31 + u32::from(face)) % count;
            crc.update(&[snapshot.light_blocked(id, other, face).unwrap() as u8]);
        }
    }
    crc.sum()
}

fn check_block_metadata(registry: &RegistrySnapshot) {
    let block = |name: &str| registry.default_block_state(name).unwrap();
    let item = |name: &str| registry.id("minecraft:item", name).unwrap();
    let air = block("minecraft:air");
    let stone = block("minecraft:stone");
    assert_eq!(registry.collision_boxes(air), Some(&[][..]));
    assert_eq!(
        registry.collision_boxes(stone),
        Some(
            &[CollisionBox {
                min: [0.; 3],
                max: [1.; 3]
            }][..]
        )
    );
    assert_eq!(
        registry.placement_state(item("minecraft:stone")),
        Some(stone)
    );
    assert_eq!(
        registry.placement_state(item("minecraft:wheat_seeds")),
        Some(block("minecraft:wheat"))
    );
    assert_eq!(
        registry.placement_state(item("minecraft:water_bucket")),
        None
    );
    let get = |name: &str| registry.block_metadata(block(name)).unwrap();
    assert_eq!(get("minecraft:torch").emission, 14);
    assert_eq!(get("minecraft:stone").opacity, 15);
    assert_eq!(get("minecraft:stone").sturdy_faces, 0x3f);
    assert!(get("minecraft:glass").propagates_skylight_down);
    assert!(get("minecraft:stone").redstone_conductor);
    assert!(get("minecraft:oak_planks").ignited_by_lava);
    assert!(!get("minecraft:crimson_planks").ignited_by_lava);
    assert!(get("minecraft:glass").full_collision);
    assert!(!get("minecraft:glass").redstone_conductor);
    assert!(get("minecraft:chest").has_block_entity);
    assert!(get("minecraft:powder_snow").dynamic_shape);
    assert_eq!(get("minecraft:oak_fence").collision[0].max[1], 1.5);
    assert_eq!(get("minecraft:ice").friction, 0.98);
    assert_eq!(get("minecraft:honey_block").jump_factor, 0.5);
    assert!(registry.is_air(&BlockState::new("minecraft:void_air")));
    assert!(!registry.blocks_motion(&BlockState::new("minecraft:torch")));
    assert!(!registry.blocks_motion_no_leaves(&BlockState::new("minecraft:oak_leaves")));
    let kelp = BlockState::new("minecraft:kelp");
    assert!(registry.has_fluid(&kelp));
    assert!(!registry.blocks_motion(&kelp));
    assert!(registry.chunk_metadata(&kelp).unwrap().motion_blocking);
    let leaves = BlockState::new("minecraft:oak_leaves")
        .with_property("waterlogged", "true")
        .with_property("persistent", "false")
        .with_property("distance", "7");
    let wet_leaves = registry.chunk_metadata(&leaves).unwrap();
    assert!(wet_leaves.motion_blocking_no_leaves);
    assert!(wet_leaves.ignited_by_lava);
    let bottom = block("minecraft:oak_slab");
    let top = registry
        .block_state_id(
            "minecraft:oak_slab",
            &[("type", "top"), ("waterlogged", "false")],
        )
        .unwrap();
    assert_eq!(registry.light_blocked(bottom, air, 0), Some(true));
    assert_eq!(registry.light_blocked(bottom, air, 1), Some(false));
    assert_eq!(registry.light_blocked(bottom, bottom, 5), Some(false));
    assert_eq!(registry.light_blocked(bottom, top, 5), Some(true));
    assert_eq!(registry.light_blocked(bottom, top, 6), None);
    assert_eq!(registry.block_metadata(u32::MAX), None);
    assert_eq!(registry.light_blocked(air, u32::MAX, 5), None);
    assert_eq!(registry.placement_state(u32::MAX), None);
}
