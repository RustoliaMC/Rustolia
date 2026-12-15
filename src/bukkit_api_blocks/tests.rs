use std::collections::BTreeMap;

use super::{block as b, material as m};
use b::BlockFace::{self, *};
use b::{Keyed, SignSide};
use m::{Attachable, Colorable, Directional, Openable, PressureSensor, Redstone, TexturedMaterial};

struct OracleHash(u64);
impl OracleHash {
    fn new() -> Self {
        Self(0xcbf29ce484222325)
    }
    fn push(&mut self, value: i32) {
        self.0 = (self.0 ^ u64::from(value as u32)).wrapping_mul(0x100000001b3);
    }
    fn face(&mut self, face: Option<BlockFace>) {
        self.push(face.map_or(-1, |face| face as i32));
    }
}

#[test]
fn all_block_faces_match_pinned_paper() {
    let mut hash = OracleHash::new();
    for face in BlockFace::ALL {
        let offset = face.offset();
        assert_eq!(offset, [face.mod_x(), face.mod_y(), face.mod_z()]);
        assert_eq!(BlockFace::from_offset(offset), Some(face));
        for axis in offset {
            hash.push(axis);
        }
        hash.push(i32::from(face.is_cartesian()));
        hash.face(Some(face.opposite()));
        assert_eq!(face.opposite().offset(), offset.map(|axis| -axis));
        assert_eq!(face.opposite().opposite(), face);
        let direction = face.direction();
        let length_squared = direction.into_iter().map(|axis| axis * axis).sum::<f64>();
        assert!((length_squared - f64::from(face != SelfFace)).abs() < 1e-12);
    }
    assert_eq!(hash.0, 0xc4dd10e8b587cd14);
    assert_eq!(BlockFace::from_offset([i32::MIN, 1, i32::MAX]), None);
}

// The Java oracle ran each raw byte against all 19 facing setters and sampled
// the facing and attached-face getters before each group of mutations.
macro_rules! facing_oracle {
    ($name:ident, $type:ident, $material:ident, $hash:literal $(, $attach:ident)?) => {
        #[test]
        fn $name() {
            let mut hash = OracleHash::new();
            for byte in u8::MIN..=u8::MAX {
                let mut value = m::$type::new(m::Material::$material, byte);
                hash.face(value.facing());
                $(hash.face(value.$attach());)?
                for face in BlockFace::ALL {
                    value.set_data(byte);
                    value.set_facing_direction(face);
                    hash.push(i32::from(value.data()));
                }
            }
            assert_eq!(hash.0, $hash);
        }
    };
}
facing_oracle!(
    java_banner,
    Banner,
    LEGACY_BANNER,
    0x8274e6f690df0965,
    attached_face
);
facing_oracle!(
    java_wall_banner,
    Banner,
    LEGACY_WALL_BANNER,
    0x7a6fd28ff3f4d3f5,
    attached_face
);
facing_oracle!(java_bed, Bed, LEGACY_BED_BLOCK, 0x1a1c2ee994ce7825);
facing_oracle!(
    java_button,
    Button,
    LEGACY_STONE_BUTTON,
    0x3ce3601ba254ea25,
    attached_face
);
facing_oracle!(java_chest, Chest, LEGACY_CHEST, 0x399b03e5a5b39905);
facing_oracle!(
    java_cocoa_plant,
    CocoaPlant,
    LEGACY_COCOA,
    0xe26e09d4f8dff525,
    attached_face
);
facing_oracle!(
    java_comparator,
    Comparator,
    LEGACY_REDSTONE_COMPARATOR_OFF,
    0x1062f04bab94a925
);
facing_oracle!(java_diode, Diode, LEGACY_DIODE_BLOCK_ON, 0x00019dfe87f06f65);
facing_oracle!(
    java_directional_container,
    DirectionalContainer,
    LEGACY_CHEST,
    0x399b03e5a5b39905
);
facing_oracle!(
    java_dispenser,
    Dispenser,
    LEGACY_DISPENSER,
    0xedba8c0558fde5a5
);
facing_oracle!(java_door, Door, LEGACY_WOODEN_DOOR, 0x5db4c22ec37fdf25);
facing_oracle!(
    java_ender_chest,
    EnderChest,
    LEGACY_ENDER_CHEST,
    0x399b03e5a5b39905
);
facing_oracle!(java_furnace, Furnace, LEGACY_FURNACE, 0x399b03e5a5b39905);
facing_oracle!(
    java_furnace_and_dispenser,
    FurnaceAndDispenser,
    LEGACY_FURNACE,
    0x399b03e5a5b39905
);
facing_oracle!(java_gate, Gate, LEGACY_FENCE_GATE, 0x19e61d55ae885125);
facing_oracle!(java_hopper, Hopper, LEGACY_HOPPER, 0xce2d9416f88e4625);
facing_oracle!(
    java_ladder,
    Ladder,
    LEGACY_LADDER,
    0x200ceeeb69eac995,
    attached_face
);
facing_oracle!(
    java_lever,
    Lever,
    LEGACY_LEVER,
    0x9cbff933409e3825,
    attached_face
);
facing_oracle!(java_observer, Observer, LEGACY_OBSERVER, 0x3817259cdca61f25);
facing_oracle!(
    java_piston_base_material,
    PistonBaseMaterial,
    LEGACY_PISTON_BASE,
    0x4b901936c5184225
);
facing_oracle!(
    java_piston_extension_material,
    PistonExtensionMaterial,
    LEGACY_PISTON_EXTENSION,
    0xde3a23f2791a6025,
    attached_face
);
facing_oracle!(java_pumpkin, Pumpkin, LEGACY_PUMPKIN, 0x81db55c1b7424fa7);
facing_oracle!(
    java_redstone_torch,
    RedstoneTorch,
    LEGACY_REDSTONE_TORCH_ON,
    0x7b22ad4b8fb752d9,
    attached_face
);
facing_oracle!(
    java_sign,
    Sign,
    LEGACY_SIGN_POST,
    0x8274e6f690df0965,
    attached_face
);
facing_oracle!(
    java_wall_sign,
    Sign,
    LEGACY_WALL_SIGN,
    0x7a6fd28ff3f4d3f5,
    attached_face
);
facing_oracle!(java_skull, Skull, LEGACY_SKULL, 0xffcff4175f2b482d);
facing_oracle!(java_stairs, Stairs, LEGACY_WOOD_STAIRS, 0x86c40ab288495525);
facing_oracle!(
    java_torch,
    Torch,
    LEGACY_TORCH,
    0x7b22ad4b8fb752d9,
    attached_face
);
facing_oracle!(
    java_trap_door,
    TrapDoor,
    LEGACY_TRAP_DOOR,
    0x05e3c9da1b0b4325,
    attached_face
);
facing_oracle!(
    java_tripwire_hook,
    TripwireHook,
    LEGACY_TRIPWIRE_HOOK,
    0xe26e09d4f8dff525,
    attached_face
);

#[test]
fn all_rail_directions_match_pinned_paper() {
    let mut hash = OracleHash::new();
    macro_rules! check_rail {
        ($rail:expr, $byte:expr, $set:expr) => {{
            let mut rail = $rail;
            hash.face(Some(rail.direction()));
            hash.push(i32::from(rail.is_on_slope()));
            hash.push(i32::from(rail.is_curve()));
            for face in BlockFace::ALL {
                for slope in [false, true] {
                    rail.set_data($byte);
                    hash.push($set(&mut rail, face, slope));
                }
            }
        }};
    }
    for byte in u8::MIN..=u8::MAX {
        check_rail!(
            m::Rails::new(m::Material::LEGACY_RAILS, byte),
            byte,
            |rail: &mut m::Rails, face, slope| {
                rail.set_direction(face, slope);
                i32::from(rail.data())
            }
        );
        check_rail!(
            m::PoweredRail::new(m::Material::LEGACY_POWERED_RAIL, byte),
            byte,
            |rail: &mut m::PoweredRail, face, slope| rail
                .set_direction(face, slope)
                .map_or(-1, |()| i32::from(rail.data()))
        );
        check_rail!(
            m::DetectorRail::new(m::Material::LEGACY_DETECTOR_RAIL, byte),
            byte,
            |rail: &mut m::DetectorRail, face, slope| rail
                .set_direction(face, slope)
                .map_or(-1, |()| i32::from(rail.data()))
        );
    }
    assert_eq!(hash.0, 0xbdd3b1108d6073ec);
}

#[test]
fn every_concrete_material_codec_preserves_all_raw_bytes() {
    macro_rules! round_trip {
        ($($type:ident),+ $(,)?) => {$(
            for byte in u8::MIN..=u8::MAX {
                let raw = m::MaterialData::new(m::Material::LEGACY_AIR, byte);
                let mut typed = m::$type::from(raw.clone());
                assert_eq!(typed.as_material_data(), &raw);
                assert_eq!(typed.clone().to_item_stack(-2).durability, i16::from(byte as i8));
                assert_eq!(typed.to_item_stack(-2).amount, -2);
                typed.set_data(!byte);
                let back = m::MaterialData::from(typed);
                assert_eq!(back.data(), !byte);
                assert_eq!(back.item_type(), raw.item_type());
            }
        )+};
    }
    round_trip!(
        Banner,
        Bed,
        Button,
        Cake,
        Cauldron,
        Chest,
        Coal,
        CocoaPlant,
        Command,
        Comparator,
        Crops,
        DetectorRail,
        Diode,
        DirectionalContainer,
        Dispenser,
        Door,
        Dye,
        EnderChest,
        ExtendedRails,
        FlowerPot,
        Furnace,
        FurnaceAndDispenser,
        Gate,
        Hopper,
        Ladder,
        Leaves,
        Lever,
        LongGrass,
        MonsterEggs,
        Mushroom,
        NetherWarts,
        Observer,
        PistonBaseMaterial,
        PistonExtensionMaterial,
        PoweredRail,
        PressurePlate,
        Pumpkin,
        Rails,
        RedstoneTorch,
        RedstoneWire,
        Sandstone,
        Sapling,
        Sign,
        Skull,
        SmoothBrick,
        SpawnEgg,
        Stairs,
        Step,
        Torch,
        TrapDoor,
        Tree,
        Tripwire,
        TripwireHook,
        Vine,
        Wood,
        WoodenStep,
        Wool,
    );
}

#[test]
fn legacy_flags_preserve_papers_masks() {
    macro_rules! flag {
        ($value:expr, $getter:ident, $setter:ident, $keep:literal, $bit:literal) => {{
            let mut value = $value;
            for byte in u8::MIN..=u8::MAX {
                for enabled in [false, true] {
                    value.set_data(byte);
                    value.$setter(enabled);
                    assert_eq!(value.data(), byte & $keep | if enabled { $bit } else { 0 });
                    assert_eq!(value.$getter(), enabled);
                }
            }
        }};
    }
    flag!(m::Bed::default(), is_head_of_bed, set_head_of_bed, 247, 8);
    flag!(m::Button::default(), is_powered, set_powered, 247, 8);
    flag!(m::Command::default(), is_powered, set_powered, 254, 1);
    flag!(
        m::Comparator::default(),
        is_subtraction_mode,
        set_subtraction_mode,
        11,
        4
    );
    flag!(m::DetectorRail::default(), is_pressed, set_pressed, 247, 8);
    flag!(m::Door::default(), is_top_half, set_top_half, 247, 8);
    flag!(m::Door::default(), hinge, set_hinge, 254, 1);
    flag!(m::Door::default(), is_open, set_open, 251, 4);
    flag!(m::Gate::default(), is_open, set_open, 251, 4);
    flag!(m::Lever::default(), is_powered, set_powered, 247, 8);
    flag!(
        m::PistonBaseMaterial::new(m::Material::LEGACY_PISTON_BASE, 0),
        is_powered,
        set_powered,
        247,
        8
    );
    flag!(
        m::PistonExtensionMaterial::new(m::Material::LEGACY_PISTON_EXTENSION, 0),
        is_sticky,
        set_sticky,
        247,
        8
    );
    flag!(m::PoweredRail::default(), is_powered, set_powered, 247, 8);
    flag!(
        m::Sapling::default(),
        is_instant_growable,
        set_instant_growable,
        7,
        8
    );
    flag!(
        m::Stairs::new(m::Material::LEGACY_WOOD_STAIRS, 0),
        is_inverted,
        set_inverted,
        3,
        4
    );
    flag!(m::Step::default(), is_inverted, set_inverted, 7, 8);
    flag!(m::TrapDoor::default(), is_open, set_open, 251, 4);
    flag!(m::TrapDoor::default(), is_inverted, set_inverted, 7, 8);
    flag!(m::Tripwire::default(), is_activated, set_activated, 11, 4);
    flag!(
        m::Tripwire::default(),
        is_object_triggering,
        set_object_triggering,
        14,
        1
    );
    flag!(
        m::TripwireHook::default(),
        is_activated,
        set_activated,
        7,
        8
    );
    flag!(
        m::TripwireHook::default(),
        is_connected,
        set_connected,
        11,
        4
    );
    flag!(m::WoodenStep::default(), is_inverted, set_inverted, 7, 8);
}

#[test]
fn legacy_wood_and_colors_round_trip() {
    for color in m::DyeColor::ALL {
        let mut wool = m::Wool::default();
        let mut dye = m::Dye::default();
        wool.set_color(color);
        dye.set_color(color);
        assert_eq!(wool.data() + dye.data(), 15);
        assert_eq!(wool.color(), Some(color));
        assert_eq!(dye.color(), Some(color));
    }
    assert_eq!(m::Wool::new(m::Material::LEGACY_WOOL, 16).color(), None);
    assert_eq!(m::Dye::new(m::Material::LEGACY_INK_SACK, 255).color(), None);

    for species in m::TreeSpecies::ALL {
        let mut tree = m::Tree::with_species(m::Material::LEGACY_LOG, species).unwrap();
        for (requested, canonical, bits) in [
            (Down, Up, 0),
            (East, West, 4),
            (South, North, 8),
            (SelfFace, SelfFace, 12),
        ] {
            tree.set_direction(requested);
            assert_eq!(tree.direction(), canonical);
            assert_eq!(tree.data(), bits | species.data() & 3);
            assert_eq!(tree.species(), Ok(Some(species)));
        }
        let leaves = m::Leaves::with_species(m::Material::LEGACY_LEAVES_2, species).unwrap();
        assert_eq!(leaves.species(), Ok(Some(species)));
        let mut wood = m::Wood::default();
        wood.set_species(species).unwrap();
        assert_eq!(wood.data(), species.data());
    }
    let mut leaves = m::Leaves::new(m::Material::LEGACY_LEAVES, 0xff);
    leaves.set_decaying(true);
    assert_eq!(leaves.data(), 11);
    leaves.set_decayable(false);
    assert_eq!(leaves.data(), 7);
    assert_eq!(
        leaves.set_species(m::TreeSpecies::DarkOak),
        Err(m::MaterialError::IncompatibleSpecies(
            m::TreeSpecies::DarkOak
        ))
    );
    assert_eq!(leaves.data(), 7);
}

#[test]
fn legacy_variant_tables_round_trip() {
    for kind in m::CoalType::ALL {
        let mut value = m::Coal::default();
        value.set_coal_type(kind);
        assert_eq!(value.coal_type(), Some(kind));
    }
    for species in m::GrassSpecies::ALL {
        let mut value = m::LongGrass::default();
        value.set_species(species);
        assert_eq!(value.species(), Some(species));
    }
    for kind in m::SandstoneType::ALL {
        let mut value = m::Sandstone::default();
        value.set_sandstone_type(kind);
        assert_eq!(value.sandstone_type(), Some(kind));
    }
    for state in m::NetherWartsState::ALL {
        let mut value = m::NetherWarts::default();
        value.set_state(state);
        assert_eq!(value.state(), state);
    }
    for state in m::CropState::ALL {
        let mut value = m::Crops::new(m::Material::LEGACY_CROPS, 255);
        value.set_state(state).unwrap();
        assert_eq!(value.data(), 8 | state.data());
        assert_eq!(value.state(), Ok(state));

        let mut beetroot = m::Crops::new(m::Material::LEGACY_BEETROOT_BLOCK, 255);
        beetroot.set_state(state).unwrap();
        assert_eq!(beetroot.data(), 12 | state.data() >> 1);
        assert_eq!(
            beetroot.state(),
            Ok([
                m::CropState::Seeded,
                m::CropState::Small,
                m::CropState::Tall,
                m::CropState::Ripe
            ][usize::from(state.data() >> 1)])
        );
    }
    for entity in m::LegacyEntityType::ALL {
        let mut egg = m::SpawnEgg::default();
        egg.set_spawned_type(entity);
        let decoded = (entity.id() <= i8::MAX as u8).then_some(entity);
        assert_eq!(egg.spawned_type(), decoded);
    }
    for (index, material) in m::Step::TEXTURES.iter().enumerate() {
        let mut step = m::Step::new(m::Material::LEGACY_STEP, 8);
        step.set_material(material);
        assert_eq!(step.data(), 8 | index as u8);
        assert_eq!(step.material(), Some(material));
    }
    assert_eq!(
        m::SmoothBrick::new(m::Material::LEGACY_SMOOTH_BRICK, 127).material(),
        Some(&m::Material::LEGACY_STONE)
    );
    assert_eq!(
        m::MonsterEggs::new(m::Material::LEGACY_MONSTER_EGGS, 255).material(),
        None
    );

    use m::types::MushroomBlockTexture as Texture;
    let mut mushroom = m::Mushroom::new(m::Material::LEGACY_HUGE_MUSHROOM_1, 0);
    for texture in Texture::ALL {
        mushroom.set_block_texture(texture);
        assert_eq!(mushroom.block_texture(), Some(texture));
        if let Some(face) = texture.cap_face() {
            assert_eq!(Texture::from_cap_face(face), Some(texture));
        }
    }
    mushroom.set_stem();
    assert!(mushroom.painted_faces().is_empty());
    mushroom.set_face_painted(West, true).unwrap();
    assert_eq!(mushroom.block_texture(), Some(Texture::CapNorth));
    assert!(mushroom.is_face_painted(West));
    mushroom.set_face_painted(West, false).unwrap();
    assert_eq!(mushroom.block_texture(), Some(Texture::CapTop));
}

#[test]
fn remaining_material_properties_cover_signed_bytes_and_defaults() {
    let mut cake = m::Cake::default();
    cake.set_slices_eaten(2);
    assert_eq!(cake.slices_remaining(), 4);
    cake.set_slices_remaining(2);
    assert_eq!(cake.slices_eaten(), 4);
    cake.set_slices_eaten(6);
    assert_eq!(cake.slices_eaten(), 4);
    cake.set_slices_remaining(i32::MIN);
    assert_eq!(cake.data(), 6);
    let mut pot = m::FlowerPot::default();
    for input in [
        m::MaterialData::new(m::Material::LEGACY_RED_ROSE, 0),
        m::MaterialData::new(m::Material::LEGACY_YELLOW_FLOWER, 0),
        m::MaterialData::new(m::Material::LEGACY_LONG_GRASS, 2),
    ] {
        pot.set_contents(&input);
        assert_eq!(pot.contents(), Some(input));
    }
    pot.set_contents(&m::MaterialData::new(m::Material::LEGACY_SAPLING, 2));
    assert_eq!(
        pot.contents(),
        Some(m::MaterialData::new(m::Material::LEGACY_LOG, 2))
    );
    for byte in u8::MIN..=u8::MAX {
        let cauldron = m::Cauldron::new(m::Material::LEGACY_CAULDRON, byte);
        assert_eq!(cauldron.is_full(), (byte as i8) >= 3);
        assert_eq!(cauldron.is_empty(), (byte as i8) <= 0);
        let wire = m::RedstoneWire::new(m::Material::LEGACY_REDSTONE_WIRE, byte);
        assert_eq!(wire.is_powered(), (byte as i8) > 0);
        let plate = m::PressurePlate::new(m::Material::LEGACY_WOOD_PLATE, byte);
        assert_eq!(plate.is_pressed(), byte == 1);
        let diode = m::Diode::new(m::Material::LEGACY_DIODE_BLOCK_OFF, byte);
        assert_eq!(diode.delay(), (i32::from(byte as i8) >> 2) + 1);
    }

    let mut vine = m::Vine::from_faces([North, East, Down, SouthWest]);
    assert!(vine.is_on_face(NorthEast));
    assert!(!vine.is_on_face(SouthWest));
    assert!(vine.is_on_face(Up));
    assert!(vine.put_on_face(SouthWest).is_ok());
    assert_eq!(vine.data(), 15);
    assert!(vine.remove_from_face(NorthEast).is_ok());
    assert_eq!(vine.data(), 3);
    assert!(vine.remove_from_face(Down).is_err());
    let mut rails = m::ExtendedRails::new(m::Material::LEGACY_POWERED_RAIL, 8);
    rails.set_direction(West, true).unwrap();
    assert_eq!(rails.data(), 11);
    assert!(rails.is_on_slope());
    assert!(rails.set_direction(NorthEast, false).is_err());
    assert_eq!(rails.data(), 11);
    assert!(m::Diode::default().is_powered());
    assert!(!m::Comparator::default().is_powered());
    assert!(m::RedstoneTorch::default().is_powered());
}

#[test]
fn registries_and_banner_serialization() {
    let mut patterns = b::PatternType::vanilla_registry();
    assert_eq!(patterns.values().len(), 43);
    let mut identifiers = std::collections::BTreeSet::new();
    for pattern in patterns.values() {
        assert!(identifiers.insert(pattern.identifier()));
        assert_eq!(
            b::PatternType::by_identifier(pattern.identifier(), &patterns),
            Some(pattern)
        );
        let value = b::Pattern::new(m::DyeColor::Blue, pattern.clone());
        assert_eq!(
            b::Pattern::deserialize(&value.serialize(), &patterns),
            Ok(value)
        );
    }
    assert_eq!(b::PatternType::DIAGONAL_RIGHT.identifier(), "rud");
    assert_eq!(b::PatternType::DIAGONAL_UP_RIGHT.identifier(), "rd");
    assert_eq!(b::PatternType::GUSTER.identifier(), "gus");
    let custom = b::PatternType::new("server:nested/custom".parse().unwrap());
    patterns.insert(custom.clone());
    let entry = BTreeMap::from([
        ("color".into(), "SILVER".into()),
        ("pattern".into(), "server:nested/custom".into()),
    ]);
    assert_eq!(
        b::Pattern::deserialize(&entry, &patterns),
        Ok(b::Pattern::new(m::DyeColor::LightGray, custom))
    );
    assert_eq!(
        b::PatternType::value_of("MINECRAFT:GUSTER", &patterns),
        Some(&b::PatternType::GUSTER)
    );
    assert!("Minecraft:stone".parse::<b::NamespacedKey>().is_err());
    assert!("a:b:c".parse::<b::NamespacedKey>().is_err());
    assert_eq!(b::BlockType::vanilla_registry().values().len(), 1286);
    assert_eq!(
        b::BlockType::OAK_STAIRS.declared_data_interface(),
        Some("Stairs")
    );
    let registry = b::Biome::vanilla_registry();
    assert_eq!(registry.values().len(), 67);
    assert_eq!(
        b::Biome::value_of("plains", &registry),
        Some(b::Biome::PLAINS)
    );
    assert_eq!(
        b::Biome::value_of("CUSTOM", &registry)
            .unwrap()
            .registry_key(),
        None
    );
    assert_eq!(b::Biome::PLAINS.key().as_str(), "minecraft:plains");
    assert_eq!(b::Biome::PLAINS.translation_key(), "biome.minecraft.plains");
}

#[test]
fn block_key_offsets_and_piston_ids() {
    for position in [
        [0, 0, 0],
        [-67_108_864, -512, 67_108_863],
        [67_108_863, 511, -67_108_864],
    ] {
        assert_eq!(b::BlockKey::pack(position).unpack(), position);
    }
    let block = b::BlockLocation {
        world: 2,
        position: [1, 2, 3],
    };
    assert_eq!(block.relative(NorthNorthEast, 3).position, [4, 2, -3]);
    for face in BlockFace::ALL {
        assert_eq!(block.face(block.relative(face, 1)), Some(face));
    }
    assert_eq!(
        block.face(b::BlockLocation { world: 3, ..block }),
        Some(SelfFace)
    );
    for reaction in b::PistonMoveReaction::ALL {
        assert_eq!(
            b::PistonMoveReaction::from_id(reaction.id()),
            Some(reaction)
        );
    }
    assert_eq!(b::PistonMoveReaction::from_id(-1), None);
    assert_eq!(b::PistonMoveReaction::from_id(5), None);
    assert_eq!(b::Orientation::SouthUp.faces(), (South, Up));
}

#[test]
fn spawner_serialization_and_independent_rules() {
    use b::spawner::*;
    let mut rule = SpawnRule::new(1, 17, 2, 20).unwrap();
    assert_eq!(SpawnRule::deserialize(&rule.serialize()), Ok(rule));
    assert_eq!(
        SpawnRule::deserialize(&BTreeMap::new()),
        SpawnRule::new(0, 0, 0, 0)
    );
    assert_eq!(
        rule.set_min_block_light(18),
        Err(SpawnRuleError::ReversedRange)
    );
    assert_eq!(
        rule.set_max_sky_light(-1),
        Err(SpawnRuleError::NegativeLight)
    );

    let mut entry = SpawnerEntry::new(
        EntitySnapshot {
            entity_type: "pig".parse().unwrap(),
            data: BTreeMap::new(),
        },
        -1,
        Some(rule),
    )
    .with_equipment(Equipment::new(
        "server:equipment".parse().unwrap(),
        BTreeMap::from([(EquipmentSlot::Head, 0.5)]),
    ));
    rule.set_max_block_light(0).unwrap();
    assert_eq!(
        SpawnRule::deserialize(&rule.serialize()),
        Err(SpawnRuleError::ReversedRange)
    );
    assert_eq!(entry.spawn_rule.unwrap().max_block_light(), 17);
    entry.spawn_rule = Some(rule);
    assert_eq!(entry.spawn_rule.unwrap().max_block_light(), 0);
    assert_eq!(
        entry.equipment.unwrap().drop_chances[&EquipmentSlot::Head],
        0.5
    );
}

#[test]
fn sign_side_and_inventory_contracts() {
    #[derive(Default)]
    struct Text {
        lines: [b::Component; 4],
        color: Option<m::DyeColor>,
        glowing: bool,
    }
    impl Colorable for Text {
        fn color(&self) -> Option<m::DyeColor> {
            self.color
        }
        fn set_color(&mut self, color: m::DyeColor) {
            self.color = Some(color);
        }
    }
    impl SignSide for Text {
        fn lines(&self) -> &[b::Component; 4] {
            &self.lines
        }
        fn set_line(
            &mut self,
            index: usize,
            line: Option<b::Component>,
        ) -> Result<(), b::sign::LineIndexError> {
            *self
                .lines
                .get_mut(index)
                .ok_or(b::sign::LineIndexError(index))? = line.unwrap_or_default();
            Ok(())
        }
        fn legacy_lines(&self) -> [String; 4] {
            self.lines.clone().map(|line| line.0)
        }
        fn set_legacy_line(
            &mut self,
            index: usize,
            line: Option<&str>,
        ) -> Result<(), b::sign::LineIndexError> {
            self.set_line(index, line.map(|line| b::Component(line.into())))
        }
        fn is_glowing_text(&self) -> bool {
            self.glowing
        }
        fn set_glowing_text(&mut self, glowing: bool) {
            self.glowing = glowing;
        }
    }

    let mut text = Text::default();
    text.set_legacy_line(3, Some("front")).unwrap();
    text.set_glowing_text(true);
    text.set_color(m::DyeColor::Cyan);
    assert_eq!(text.line(3).unwrap().0, "front");
    assert_eq!(text.legacy_line(4), Err(b::sign::LineIndexError(4)));
    assert!(text.is_glowing_text());
    assert_eq!(text.color(), Some(m::DyeColor::Cyan));

    use b::Inventory;
    let mut captured = vec![None; 3];
    let live = captured.clone();
    captured.contents_mut()[1] = Some(b::ItemStack {
        material: m::Material::LEGACY_COAL,
        amount: 2,
        components: BTreeMap::new(),
    });
    assert!(live.contents()[1].is_none());
    assert_eq!(captured.contents()[1].as_ref().unwrap().amount, 2);
}

#[test]
fn block_contract_hierarchies_typecheck() {
    fn tile<T: b::TileState + ?Sized>() {}
    fn locked<T: b::LockableTileState + ?Sized>() {}
    fn container<T: b::Container<Inventory = Vec<Option<b::ItemStack>>> + ?Sized>() {}
    fn lidded<T: b::Lidded + ?Sized>() {}
    fn sign<T: b::Sign + ?Sized>() {}
    fn sensor<T: b::SculkSensor + ?Sized>() {}
    fn brushable<T: b::BrushableBlock + ?Sized>() {}

    tile::<dyn b::Bell>();
    tile::<dyn b::Bed>();
    tile::<dyn b::Comparator>();
    tile::<dyn b::DaylightDetector>();
    tile::<dyn b::EnchantingTable>();
    tile::<dyn b::EntityBlockStorage<Entity = b::EntityId>>();
    tile::<dyn b::Jigsaw>();
    tile::<dyn b::Skull>();
    tile::<dyn b::Structure>();
    tile::<dyn b::TestBlock>();
    tile::<dyn b::TestInstanceBlock>();
    tile::<dyn b::TrialSpawner>();
    tile::<dyn b::Vault>();
    tile::<dyn b::Banner>();
    tile::<dyn b::SculkShrieker>();
    tile::<dyn b::SculkCatalyst>();
    tile::<dyn b::Lectern<Inventory = Vec<Option<b::ItemStack>>>>();
    locked::<dyn b::Beacon>();
    container::<dyn b::BrewingStand<Inventory = Vec<Option<b::ItemStack>>>>();
    container::<dyn b::Furnace<Inventory = Vec<Option<b::ItemStack>>>>();
    container::<dyn b::Hopper<Inventory = Vec<Option<b::ItemStack>>>>();
    lidded::<dyn b::Chest<Inventory = Vec<Option<b::ItemStack>>>>();
    lidded::<dyn b::EnderChest>();
    sign::<dyn b::HangingSign>();
    sensor::<dyn b::CalibratedSculkSensor>();
    brushable::<dyn b::SuspiciousSand>();

    assert_eq!(b::BlockSupport::Rigid as u8, 2);
    assert_eq!(b::Mirror::LeftRight as u8, 1);
    assert_eq!(b::StructureRotation::Counterclockwise90 as u8, 3);
    assert_eq!(b::UsageMode::Data as u8, 3);
    assert_eq!(b::Side::Back as u8, 1);
}

#[test]
fn wood_species_masks_match_pinned_paper() {
    let mut oracle = OracleHash::new();
    for material in [
        m::Material::LEGACY_WOOD,
        m::Material::LEGACY_WOOD_DOUBLE_STEP,
        m::Material::LEGACY_LOG,
        m::Material::LEGACY_LOG_2,
        m::Material::LEGACY_LEAVES,
        m::Material::LEGACY_LEAVES_2,
        m::Material::LEGACY_SAPLING,
        m::Material::LEGACY_WOOD_STEP,
        m::Material::LEGACY_AIR,
    ] {
        for byte in u8::MIN..=u8::MAX {
            let mut wood = m::Wood::new(material.clone(), byte);
            oracle.push(wood.species().map_or(-2, |result| {
                result.map_or(-1, |species| i32::from(species.data()))
            }));
            for species in m::TreeSpecies::ALL {
                wood.set_data(byte);
                oracle.push(
                    wood.set_species(species)
                        .map_or(-2, |()| i32::from(wood.data())),
                );
            }
        }
    }
    assert_eq!(oracle.0, 0x66156f9090875cb5);
}

#[test]
fn color_and_egg_byte_maps_match_pinned_paper() {
    let mut oracle = OracleHash::new();
    for byte in u8::MIN..=u8::MAX {
        let mut wool = m::Wool::new(m::Material::LEGACY_WOOL, byte);
        let mut dye = m::Dye::new(m::Material::LEGACY_INK_SACK, byte);
        oracle.push(wool.color().map_or(-1, |color| i32::from(color.data())));
        oracle.push(dye.color().map_or(-1, |color| i32::from(color.data())));
        for color in m::DyeColor::ALL {
            wool.set_color(color);
            dye.set_color(color);
            oracle.push(i32::from(wool.data()));
            oracle.push(i32::from(dye.data()));
        }
        let egg = m::SpawnEgg::new(m::Material::LEGACY_MONSTER_EGG, byte);
        oracle.push(egg.spawned_type().map_or(-1, |kind| i32::from(kind.id())));
    }
    assert_eq!(oracle.0, 0xbd696030ccd27f9a);
}

#[test]
fn mushroom_paint_operations_match_pinned_paper() {
    let mut oracle = OracleHash::new();
    for byte in u8::MIN..=u8::MAX {
        let mut mushroom = m::Mushroom::new(m::Material::LEGACY_HUGE_MUSHROOM_1, byte);
        oracle.push(i32::from(mushroom.is_stem()));
        oracle.push(
            mushroom
                .block_texture()
                .map_or(-1, |texture| i32::from(texture.data())),
        );
        for face in BlockFace::ALL {
            mushroom.set_data(byte);
            oracle.push(i32::from(mushroom.is_face_painted(face)));
            for painted in [false, true] {
                mushroom.set_data(byte);
                oracle.push(
                    mushroom
                        .set_face_painted(face, painted)
                        .map_or(-1, |()| i32::from(mushroom.data())),
                );
            }
        }
    }
    assert_eq!(oracle.0, 0x7a5d7a4b5223bb0f);
}

#[test]
fn captured_state_defaults_forward_updates_and_separate_tile_data() {
    use b::{BlockState, TileState};

    #[derive(Clone)]
    struct Capture {
        location: b::Location,
        position: b::BlockPosition,
        data: b::BlockData,
        legacy: m::MaterialData,
        persistent: b::PersistentData,
        placed: bool,
        update: Option<(bool, bool)>,
    }

    impl b::Metadatable for Capture {
        fn metadata(&self, _key: &str) -> Vec<(&str, &b::Tag)> {
            Vec::new()
        }
        fn set_metadata(&mut self, _plugin: &str, _key: &str, _value: b::Tag) {}
        fn remove_metadata(&mut self, _plugin: &str, _key: &str) {}
    }

    impl BlockState for Capture {
        fn block(&self) -> Option<Box<dyn b::Block>> {
            None
        }
        fn material_data(&self) -> m::MaterialData {
            self.legacy.clone()
        }
        fn block_data(&self) -> b::BlockData {
            self.data.clone()
        }
        fn copy(&self, location: Option<b::Location>) -> Box<dyn BlockState> {
            let mut copy = self.clone();
            if let Some(location) = location {
                copy.location = location;
                copy.position = location
                    .position
                    .map(|coordinate| coordinate.floor() as i32);
            }
            copy.placed = false;
            Box::new(copy)
        }
        fn material(&self) -> m::Material {
            self.legacy.item_type().clone()
        }
        fn light_level(&self) -> Option<u8> {
            None
        }
        fn location(&self) -> b::Location {
            self.location
        }
        fn world(&self) -> Option<b::WorldId> {
            self.placed.then_some(self.location.world).flatten()
        }
        fn position(&self) -> b::BlockPosition {
            self.position
        }
        fn set_material_data(&mut self, data: m::MaterialData) {
            self.legacy = data;
        }
        fn set_block_data(&mut self, data: b::BlockData) {
            self.data = data;
        }
        fn set_type(&mut self, material: m::Material) {
            self.legacy = m::MaterialData::new(material, 0);
        }
        fn update_with(&mut self, force: bool, apply_physics: bool) -> bool {
            self.update = Some((force, apply_physics));
            true
        }
        fn raw_data(&self) -> u8 {
            self.legacy.data()
        }
        fn set_raw_data(&mut self, data: u8) {
            self.legacy.set_data(data);
        }
        fn is_placed(&self) -> bool {
            self.placed
        }
        fn is_collidable(&self) -> bool {
            true
        }
        fn drops(
            &self,
            _tool: Option<&b::ItemStack>,
            _entity: Option<b::EntityId>,
        ) -> Vec<b::ItemStack> {
            Vec::new()
        }
        fn is_suffocating(&self) -> bool {
            false
        }
    }
    impl TileState for Capture {
        fn persistent_data(&self) -> &b::PersistentData {
            &self.persistent
        }
        fn persistent_data_mut(&mut self) -> &mut b::PersistentData {
            &mut self.persistent
        }
        fn is_snapshot(&self) -> bool {
            true
        }
    }

    let locator = b::BlockLocation {
        world: 1,
        position: [-1, 64, 16],
    };
    let mut state = Capture {
        location: locator.location(),
        position: locator.position,
        data: b::BlockData {
            block_type: b::BlockType::CHEST,
            properties: BTreeMap::new(),
        },
        legacy: m::MaterialData::new(m::Material::LEGACY_CHEST, 2),
        persistent: BTreeMap::new(),
        placed: true,
        update: None,
    };

    assert_eq!(state.chunk(), Some([-1, 1]));
    assert!(state.is_snapshot());
    assert!(state.update());
    assert_eq!(state.update, Some((false, true)));

    let mut copy = state.copy(None);
    assert!(!copy.is_placed());
    assert_eq!(copy.chunk(), None);
    copy.set_raw_data(4);
    assert_eq!(state.raw_data(), 2);

    let mut edited = state.clone();
    edited
        .persistent_data_mut()
        .insert("plugin:label".parse().unwrap(), b::Tag::Int(3));
    assert!(state.persistent_data().is_empty());
    assert_eq!(edited.persistent_data().len(), 1);
}
