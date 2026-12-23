use super::*;
use crate::registry::{BlockState, Family, Table};

fn single_state(name: &str) -> States {
    let mut states = States::default();
    states.entries.push(BlockState {
        name: name.into(),
        properties: Vec::new(),
    });
    states.families.insert(
        name.into(),
        Family {
            base: Some(0),
            ids: vec![0],
        },
    );
    states
}

pub(crate) fn terrain_registry(solid: &[&str]) -> RegistrySnapshot {
    let mut blocks = single_state("minecraft:air");
    for &name in solid {
        let id = blocks.entries.len() as u32;
        blocks.entries.push(BlockState {
            name: name.into(),
            properties: Vec::new(),
        });
        blocks.families.insert(
            name.into(),
            Family {
                base: Some(id),
                ids: vec![id],
            },
        );
    }
    let fluids = single_state("minecraft:empty");
    let mut bytes = unit_shape();
    bytes.extend(1u32.to_be_bytes()); // One light occlusion shape.
    bytes.push(0);
    bytes.extend((blocks.entries.len() as u32).to_be_bytes());
    for is_air in [true].into_iter().chain(solid.iter().map(|_| false)) {
        let flags = if is_air {
            (1u32 << 4) | 1
        } else {
            (1 << 17) | (1 << 3) | (1 << 2)
        };
        bytes.extend(flags.to_be_bytes());
        bytes.extend(0u32.to_be_bytes()); // Empty fluid state.
        bytes.extend([0, if is_air { 0 } else { 15 }]);
        bytes.extend([0; 19]); // Collision, light shapes and support.
        for factor in [0.6f32, 1., 1., 1.] {
            bytes.extend(factor.to_be_bytes());
        }
    }
    bytes.extend(0u32.to_be_bytes()); // No block item data.
    let metadata = Reader(&bytes).metadata(&blocks, &fluids, 0, false).unwrap();
    let biome = "minecraft:plains";
    RegistrySnapshot {
        protocol: crate::protocol::VERSION,
        data_version: crate::chunk::DATA_VERSION as u32,
        tables: Arc::new(
            [(
                "minecraft:worldgen/biome".into(),
                Table {
                    entries: vec![biome.into()],
                    ids: [(biome.into(), 0)].into(),
                },
            )]
            .into(),
        ),
        stat_names: Default::default(),
        damage_types: Default::default(),
        damage_tags: Default::default(),
        blocks,
        fluids,
        metadata,
        tools: Vec::new(),
        packets: Vec::new(),
        songs: Default::default(),
        displays: Vec::new(),
    }
}

impl RegistrySnapshot {
    pub(crate) fn test_block_shape(&mut self, id: u32, shape: &[CollisionBox]) {
        self.metadata.states[id as usize].collision = Arc::from(shape);
    }

    pub(crate) fn test_block_property(&mut self, id: u32, name: &str, value: &str) {
        self.blocks.entries[id as usize]
            .properties
            .push((name.into(), value.into()));
    }
}

pub(crate) fn heightmap_registry() -> RegistrySnapshot {
    let mut registry = terrain_registry(&[
        "minecraft:stone",
        "minecraft:oak_leaves",
        "minecraft:water",
        "minecraft:barrel",
        "minecraft:torch",
    ]);
    registry.fluids.entries.push(BlockState {
        name: "minecraft:water".into(),
        properties: Vec::new(),
    });
    let leaves = &mut registry.metadata.states[2];
    leaves.blocks_motion_no_leaves = false;
    leaves.motion_blocking_no_leaves = false;
    let water = &mut registry.metadata.states[3];
    water.fluid_state = 1;
    water.has_fluid = true;
    water.blocks_motion = false;
    water.blocks_motion_no_leaves = false;
    registry.metadata.states[4].has_block_entity = true;
    let torch = &mut registry.metadata.states[5];
    torch.blocks_motion = false;
    torch.blocks_motion_no_leaves = false;
    torch.motion_blocking = false;
    torch.motion_blocking_no_leaves = false;
    for (key, name) in [
        ("minecraft:item", "minecraft:stone"),
        ("minecraft:block_entity_type", "minecraft:barrel"),
    ] {
        Arc::get_mut(&mut registry.tables).unwrap().insert(
            key.into(),
            Table {
                entries: vec![name.into()],
                ids: [(name.into(), 0)].into(),
            },
        );
    }
    registry.metadata.items.push(ItemMetadata {
        max_stack_size: 64,
        max_damage: 0,
        enabled: true,
        equipment_slot: None,
        crafting_remainder: None,
    });
    registry
}

fn unit_shape() -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend(1u32.to_be_bytes());
    bytes.extend(1u32.to_be_bytes());
    for c in [0_f64, 0., 0., 1., 1., 1.] {
        bytes.extend(c.to_be_bytes());
    }
    bytes
}

#[test]
fn collision_geometry_is_bounded_and_nonempty() {
    let mut bytes = unit_shape();
    assert_eq!(
        Reader(&bytes).collision_shapes(1).unwrap()[0][0].max,
        [1.; 3]
    );
    for value in [1., 1.5, -2., f64::NAN, f64::INFINITY] {
        bytes[8..16].copy_from_slice(&value.to_be_bytes());
        assert!(Reader(&bytes).collision_shapes(1).is_err());
    }
    bytes[4..8].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(Reader(&bytes).collision_shapes(1).is_err());
}

#[test]
fn block_metadata_rejects_truncation_and_invalid_references() {
    let blocks = single_state("minecraft:stone");
    let fluids = single_state("minecraft:empty");
    let parse = |data: &[u8]| Reader(data).metadata(&blocks, &fluids, 1, false);
    let mut bytes = unit_shape();
    bytes.extend(1u32.to_be_bytes());
    let matrix = bytes.len();
    bytes.push(0);
    bytes.extend(1u32.to_be_bytes());
    let row = bytes.len();
    bytes.extend([0; 45]);
    bytes.extend(1u32.to_be_bytes());
    bytes.extend(0u32.to_be_bytes());
    let item = bytes.len();
    bytes.extend([64, 0, 0, 0, 0, 1, 255, 255, 255, 255, 255, 0]);
    assert_eq!(parse(&bytes).unwrap().placement, vec![Some(0)]);
    assert!(!parse(&bytes).unwrap().states[0].ignited_by_lava);
    bytes[row..row + 4].copy_from_slice(&(1u32 << 18).to_be_bytes());
    assert!(parse(&bytes).unwrap().states[0].ignited_by_lava);
    for end in 0..bytes.len() {
        assert!(parse(&bytes[..end]).is_err());
    }
    for (at, value) in [
        (matrix, 2),
        (row + 1, 8),   // first reserved flag, bit 19
        (row + 3, 2),   // nonempty fluid flag with empty fluid
        (row + 7, 1),   // fluid reference
        (row + 8, 16),  // light emission
        (row + 9, 16),  // opacity
        (row + 13, 1),  // collision reference
        (row + 15, 1),  // light face reference
        (row + 26, 64), // unknown support face
        (item - 1, 1),  // item placement state
        (item, 0),
        (item, 100),
        (item + 5, 2),
        (item + 6, 8),
        (item + 11, 1),
    ] {
        let mut corrupted = bytes.clone();
        corrupted[at] = value;
        assert!(parse(&corrupted).is_err(), "at byte {at}");
    }
    bytes[row + 29..row + 33].copy_from_slice(&f32::NAN.to_be_bytes());
    assert!(parse(&bytes).is_err());
}

impl RegistrySnapshot {
    pub(crate) fn test_table(&mut self, key: &str, names: &[&str]) {
        Arc::make_mut(&mut self.tables).insert(
            key.into(),
            Table {
                entries: names.iter().map(|&name| name.into()).collect(),
                ids: names
                    .iter()
                    .enumerate()
                    .map(|(id, &name)| (name.into(), id as u32))
                    .collect(),
            },
        );
    }

    pub(crate) fn test_items(&mut self, items: &[(&str, u8, u32)]) {
        self.test_table(
            "minecraft:item",
            &items.iter().map(|item| item.0).collect::<Vec<_>>(),
        );
        self.metadata.items = items
            .iter()
            .map(|&(_, max_stack_size, max_damage)| ItemMetadata {
                max_stack_size,
                max_damage,
                enabled: true,
                equipment_slot: None,
                crafting_remainder: None,
            })
            .collect();
    }

    pub(crate) fn test_block_entity(&mut self, state: u32) {
        self.metadata.states[state as usize].has_block_entity = true;
    }

    pub(crate) fn test_block_variant(&mut self, base: u32, property: &str, value: &str) -> u32 {
        let id = self.blocks.entries.len() as u32;
        let mut state = self.blocks.entries[base as usize].clone();
        state.properties.retain(|(key, _)| key != property);
        state.properties.push((property.into(), value.into()));
        state.properties.sort_unstable();
        let family = self.blocks.families.get_mut(&state.name).unwrap();
        self.blocks.entries.push(state);
        family.ids.push(id);
        family.ids.sort_unstable_by(|&a, &b| {
            self.blocks.entries[a as usize]
                .properties
                .cmp(&self.blocks.entries[b as usize].properties)
        });
        self.metadata
            .states
            .push(self.metadata.states[base as usize].clone());
        id
    }

    pub(crate) fn test_water_source(&mut self, state: u32) {
        let fluid = if let Some(fluid) = self.default_fluid_state("minecraft:water") {
            fluid
        } else {
            let fluid = self.fluids.entries.len() as u32;
            self.fluids.entries.push(BlockState {
                name: "minecraft:water".into(),
                properties: vec![("falling".into(), "false".into())],
            });
            self.fluids.families.insert(
                "minecraft:water".into(),
                Family {
                    base: Some(fluid),
                    ids: vec![fluid],
                },
            );
            fluid
        };
        self.metadata.states[state as usize].fluid_state = fluid;
        self.metadata.states[state as usize].has_fluid = true;
    }

    pub(crate) fn test_packet(&mut self, id: u32, payload: Vec<u8>) {
        self.packets
            .push(crate::registry::ConfigPacket { id, payload });
    }
}
