//! Standalone MC 26.3 reference vectors for the server and its models.

const DAMAGE_IDS: [(&str, &str); 7] = [
    ("MACE_SMASH", "mace_smash"),
    ("FALLING_ANVIL", "falling_anvil"),
    ("FALLING_BLOCK", "falling_block"),
    ("SPEAR", "spear"),
    ("DRAGON_BREATH", "dragon_breath"),
    ("SULFUR_CUBE_HOT", "sulfur_cube_hot"),
    ("STALAGMITE", "stalagmite"),
];

// A minimal format-7 snapshot for parsers that require registered runtime IDs.
fn command_registry() -> crate::registry::RegistrySnapshot {
    use crate::protocol::{put_string, put_varint};
    use std::collections::BTreeMap;

    fn number(out: &mut Vec<u8>, value: u32) {
        out.extend(value.to_be_bytes());
    }

    fn text(out: &mut Vec<u8>, value: &str) {
        out.extend(u16::try_from(value.len()).unwrap().to_be_bytes());
        out.extend(value.as_bytes());
    }

    fn packet(out: &mut Vec<u8>, id: u32, payload: &[u8]) {
        number(out, id);
        number(out, u32::try_from(payload.len()).unwrap());
        out.extend(payload);
    }

    let mut tables: BTreeMap<String, &[&str]> = [
        ("minecraft:block".into(), &["minecraft:air"][..]),
        ("minecraft:fluid".into(), &["minecraft:empty"][..]),
        ("minecraft:item".into(), &["minecraft:stone"][..]),
        ("minecraft:dimension".into(), &["minecraft:overworld"][..]),
        (
            "minecraft:dimension_type".into(),
            &["minecraft:overworld"][..],
        ),
        ("minecraft:worldgen/biome".into(), &["minecraft:plains"][..]),
        ("minecraft:entity_type".into(), &["minecraft:pig"][..]),
        (
            "minecraft:damage_type".into(),
            &[
                "minecraft:mace_smash",
                "minecraft:falling_anvil",
                "minecraft:falling_block",
                "minecraft:spear",
                "minecraft:dragon_breath",
                "minecraft:sulfur_cube_hot",
                "minecraft:stalagmite",
            ][..],
        ),
    ]
    .into();
    let synced = [
        "minecraft:worldgen/biome".to_owned(),
        "minecraft:dimension_type".to_owned(),
    ]
    .into_iter()
    .chain((0..30).map(|index| format!("fixture:registry_{index}")))
    .collect::<Vec<_>>();
    for key in &synced {
        tables.entry(key.clone()).or_default();
    }

    let mut snapshot = b"RREG".to_vec();
    number(&mut snapshot, 7);
    number(&mut snapshot, crate::protocol::VERSION);
    number(&mut snapshot, crate::chunk::DATA_VERSION as u32);
    number(&mut snapshot, u32::try_from(tables.len()).unwrap());
    for (name, entries) in &tables {
        text(&mut snapshot, name);
        number(&mut snapshot, u32::try_from(entries.len()).unwrap());
        for entry in *entries {
            text(&mut snapshot, entry);
        }
    }
    for state in ["minecraft:air", "minecraft:empty"] {
        number(&mut snapshot, 1);
        text(&mut snapshot, state);
        snapshot.extend([1, 0]); // Default state, no properties.
    }
    for value in [1, 0, 1] {
        number(&mut snapshot, value); // One empty collision shape and one light shape.
    }
    snapshot.push(0); // The single light shape does not occlude itself.
    for value in [1, 17, 0] {
        number(&mut snapshot, value); // One block, air with skylight, empty fluid.
    }
    snapshot.extend([0; 21]); // Emission, opacity, collision, light faces, support.
    for factor in [0.6_f32, 1., 1., 0.] {
        number(&mut snapshot, factor.to_bits());
    }
    number(&mut snapshot, 1); // One item placement entry.
    number(&mut snapshot, u32::MAX);
    snapshot.push(64);
    number(&mut snapshot, 0); // Durability.
    snapshot.extend([1, 255]); // Enabled and no equipment slot.
    number(&mut snapshot, u32::MAX);
    snapshot.extend([0, 0]); // No crafting remainder or mining tool.

    number(&mut snapshot, 35);
    let mut known_packs = vec![1];
    put_string(&mut known_packs, "minecraft:vanilla");
    packet(&mut snapshot, 13, &known_packs);
    packet(&mut snapshot, 15, &[0]);
    for name in synced {
        let mut payload = Vec::new();
        put_string(&mut payload, &name);
        put_varint(&mut payload, tables[&name].len());
        for entry in tables[&name] {
            put_string(&mut payload, entry);
            payload.extend([1, 10, 0]); // Present, empty network compound.
        }
        packet(&mut snapshot, 7, &payload);
    }
    let mut tags = vec![2];
    for name in ["minecraft:block", "minecraft:item"] {
        put_string(&mut tags, name);
        tags.push(0);
    }
    packet(&mut snapshot, 14, &tags);
    let mut crc = flate2::Crc::new();
    crc.update(&snapshot);
    number(&mut snapshot, crc.sum());

    crate::registry::RegistrySnapshot::from_bytes(&snapshot).unwrap()
}

mod combat {
    use crate::bukkit_api_misc::damage::types;
    use crate::commands::{Command, CommandSet};
    use crate::living_combat::{
        CombatEntry, CombatTracker, DeathMessageType, FallLocation, can_mace_smash,
        damage_after_armor_absorb, damage_after_magic_absorb, knockback_after_resistance,
        mace_smash_bonus_damage,
    };
    use crate::mobs::Mob;

    #[test]
    fn armor_toughness_breach_and_magic_apply_in_order() {
        for (damage, armor, toughness, expected) in [
            (20., 20., 0., 12.),
            (20., 20., 8., 8.),
            (20., 20., 12., 7.2),
            (20., 30., 20., 4.),
            (100., 20., 8., 84.),
        ] {
            assert!((damage_after_armor_absorb(damage, armor, toughness) - expected).abs() < 1e-5);
        }

        // Full diamond, four Protection IV pieces, and a Breach IV attacker.
        let armor = damage_after_armor_absorb(20., 20., 8.);
        let breach = Mob::damage_after_breach(20., armor, 4);
        assert!((breach - 15.2).abs() < 1e-5);
        for (amplifier, epf, bypass_magic, bypass_effects, expected) in [
            (None, 16., false, false, 5.472),
            (Some(1), 16., false, false, 3.2832),
            (Some(1), 28., false, false, 1.824),
            (Some(1), 16., true, false, 9.12),
            (Some(1), 16., false, true, 15.2),
            (Some(4), 16., false, false, 0.),
        ] {
            let actual =
                damage_after_magic_absorb(breach, amplifier, epf, bypass_magic, bypass_effects);
            assert!((actual - expected).abs() < 1e-5, "{actual} vs {expected}");
        }
        assert_eq!(knockback_after_resistance(0.5, 0.25), 0.375);
        assert_eq!(knockback_after_resistance(0.5, 1.5), 0.);
    }

    #[test]
    fn mace_smash_scaling_across_both_breakpoints() {
        for (height, bonus) in [
            (0., 0.),
            (1.5, 6.),
            (2.5, 10.),
            (3., 12.),
            (3.5, 13.),
            (7.5, 21.),
            (8., 22.),
            (8.5, 22.5),
            (20., 34.),
        ] {
            assert_eq!(mace_smash_bonus_damage(height), bonus, "height {height}");
        }
        assert!(!can_mace_smash(1.5, false));
        assert!(can_mace_smash(f32::from_bits(1.5_f32.to_bits() + 1), false));
        assert!(!can_mace_smash(20., true));
    }

    #[test]
    fn distinct_damage_ids_and_vanilla_death_keys() {
        let registry = super::command_registry();
        for (variant, id) in super::DAMAGE_IDS {
            assert_eq!(
                types::NAMES
                    .iter()
                    .filter(|&&(name, _)| name == variant)
                    .count(),
                1
            );
            assert_eq!(
                types::NAMES.iter().filter(|&&(_, key)| key == id).count(),
                1
            );
            assert!(types::NAMES.contains(&(variant, id)));
            let input = format!("/damage @s 4 {id}");
            let Command::Harm(damage) =
                CommandSet::all().parse(&input, [0.; 3], &registry).unwrap()
            else {
                panic!("expected damage command");
            };
            assert_eq!(damage.kind, format!("minecraft:{id}"));
            assert_eq!(damage.amount, 4.);
        }

        for (message, expected) in [
            ("mace_smash", "death.attack.mace_smash"),
            ("anvil", "death.attack.anvil"),
            ("fallingBlock", "death.attack.fallingBlock"),
            ("spear", "death.attack.spear"),
            ("dragonBreath", "death.attack.dragonBreath"),
            ("hotFloor", "death.attack.hotFloor"),
            ("stalagmite", "death.attack.stalagmite"),
        ] {
            let mut tracker = CombatTracker::new();
            tracker.record_damage(
                CombatEntry {
                    message_id: message.into(),
                    ..CombatEntry::default()
                },
                false,
            );
            assert_eq!(tracker.death_message_key(None), expected);
            assert_eq!(
                tracker.death_message_key(Some("Alex")),
                format!("{expected}.player")
            );
        }

        let mut tracker = CombatTracker::new();
        tracker.record_damage(
            CombatEntry {
                message_id: "fall".into(),
                death_message_type: DeathMessageType::FallVariants,
                fall_location: Some(FallLocation::TwistingVines),
                is_fall: true,
                fall_distance: 8.,
                ..CombatEntry::default()
            },
            false,
        );
        assert_eq!(
            tracker.death_message_key(None),
            "death.fell.accident.twisting_vines"
        );
    }
}

mod blocks {
    use crate::anvil;
    use crate::blocks_extra::natural::{
        SnifferEggBlock, SnifferEggTick, SnifferHatchTimes, VegetationBlock,
    };
    use crate::chunk::BlockState;
    use crate::random::LegacyRandomSource;
    use crate::redstone::{music, piston, wall};
    use crate::registry::{self, terrain_registry};

    #[test]
    fn anvil_wear_preserves_horizontal_facing_until_breakage() {
        for facing in ["north", "south", "east", "west"] {
            let mut state = BlockState::new("minecraft:anvil").with_property("facing", facing);
            for next in ["minecraft:chipped_anvil", "minecraft:damaged_anvil"] {
                assert!(anvil::is_anvil(&state.name().to_string_lossy()));
                state = anvil::damaged(&state).unwrap();
                assert_eq!(*state.name(), next);
                assert_eq!(*state.property("facing").unwrap(), facing);
            }
            state = anvil::damaged(&state).unwrap();
            assert_eq!(state, BlockState::new("minecraft:air"));
            assert!(anvil::damaged(&state).is_none());
        }
        assert!(
            anvil::damaged(&BlockState::new("minecraft:anvil").with_property("facing", "up"))
                .is_none()
        );
    }

    #[test]
    fn sniffer_egg_hatches_in_three_stages_with_moss_halving_base_time() {
        let delays = |boosted| {
            let mut random = LegacyRandomSource::new(0);
            std::array::from_fn::<_, 3, _>(|_| {
                SnifferEggBlock::hatch_delay(boosted, SnifferHatchTimes::default(), &mut random)
            })
        };
        assert_eq!(delays(false), [8060, 8148, 8229]);
        assert_eq!(delays(true), [4060, 4148, 4229]);
        assert_eq!(SnifferEggBlock::placement_event(true, false), Some(3009));
        assert_eq!(SnifferEggBlock::placement_event(true, true), None);

        let pos = [-2, 64, 5];
        let mut random = LegacyRandomSource::new(0);
        let mut egg = SnifferEggBlock::Uncracked;
        for expected in [SnifferEggBlock::Cracked, SnifferEggBlock::Ready] {
            let SnifferEggTick::Grow { egg: next, .. } = egg.tick(pos, |_| true, &mut random)
            else {
                panic!("stage {} should grow", egg.hatch_level());
            };
            assert_eq!(next, expected);
            egg = next;
        }
        assert!(matches!(
            egg.tick(pos, |_| false, &mut random),
            SnifferEggTick::Retry
        ));
        let SnifferEggTick::Hatch { spawn_at, .. } = egg.tick(pos, |_| true, &mut random) else {
            panic!("ready egg should hatch");
        };
        assert_eq!(spawn_at, [-1.5, 64.5, 5.5]);
    }

    #[test]
    fn vegetation_survival_uses_the_substrate_below() {
        let plant = [3, 65, -4];
        let nylium = [3, 64, -4];
        assert!(VegetationBlock::can_survive(plant, |pos| pos == nylium));
        assert!(!VegetationBlock::can_survive(plant, |pos| pos == plant));
        assert!(!VegetationBlock::survives_update(false, Some(|| true)));
        assert!(VegetationBlock::survives_update(false, Some(|| false)));
    }

    #[test]
    fn wall_arms_and_post_depend_on_neighbors_and_cover() {
        let name = "minecraft:brick_wall";
        let registry = terrain_registry(&[name, "minecraft:honey_block"]);
        let shape = |cover: &str, arms: &[usize]| {
            wall::shape(&registry, name, true, None, |side| {
                registry.default_block_state(if side == 1 {
                    cover
                } else if arms.contains(&side) {
                    name
                } else {
                    "minecraft:air"
                })
            })
            .unwrap()
        };
        let properties = |state: BlockState| {
            ["north", "south", "west", "east", "up", "waterlogged"]
                .map(|key| state.property(key).unwrap().to_string_lossy())
        };
        assert_eq!(
            properties(shape("minecraft:air", &[2, 3])),
            ["low", "low", "none", "none", "false", "true"]
        );
        assert_eq!(
            properties(shape("minecraft:honey_block", &[3, 4])),
            ["none", "tall", "tall", "none", "true", "true"]
        );
    }

    #[test]
    fn piston_push_limit_and_unloaded_seam_obstruction_are_distinct() {
        let registry = terrain_registry(&["minecraft:stone"]);
        let air = registry.default_block_state("minecraft:air").unwrap();
        let stone = registry.default_block_state("minecraft:stone").unwrap();
        let border = crate::level::WorldBorder::default().at(0);
        let resolve = |length, available| {
            piston::Resolver {
                registry: &registry,
                read: &|[x, _, _]| {
                    (x <= available).then_some(if (1..=length).contains(&x) {
                        stone
                    } else {
                        air
                    })
                },
                border,
                border_limit: crate::level::WorldBorder::MAX_CENTER_COORDINATE as i32,
                height: -64..320,
                base: [0, 64, 0],
                facing: 5,
                extending: true,
            }
            .resolve()
        };
        let moved = (1..=12).map(|x| [x, 64, 0]).collect::<Vec<_>>();
        let plan = resolve(12, 13).unwrap();
        assert_eq!(plan.moved, moved);
        assert!(plan.broken.is_empty());
        assert!(matches!(resolve(13, 14), Err(piston::Obstacle::Blocked)));
        assert!(matches!(
            resolve(12, 12),
            Err(piston::Obstacle::Unavailable)
        ));
    }

    #[test]
    fn piston_head_identity_and_note_block_head_instruments() {
        let base = piston::body(true, 5, true);
        assert_eq!(*base.name(), "minecraft:sticky_piston");
        assert_eq!(*base.property("extended").unwrap(), "true");
        let tip = piston::head(true, 5, false);
        assert_eq!(*tip.property("short").unwrap(), "false");
        let head = registry::BlockState {
            name: tip.name().to_string_lossy(),
            properties: vec![
                ("facing".into(), "east".into()),
                ("type".into(), "sticky".into()),
            ],
        };
        assert!(piston::matches_head(&head, true, 5));
        assert!(!piston::matches_head(&head, false, 5));
        assert!(!piston::matches_head(&head, true, 4));

        for (instrument, ordinal, covered, sound) in [
            ("harp", 0, false, "minecraft:block.note_block.harp"),
            (
                "trumpet_oxidized",
                18,
                false,
                "minecraft:block.note_block.trumpet_oxidized",
            ),
            (
                "dragon",
                23,
                true,
                "minecraft:block.note_block.imitate.ender_dragon",
            ),
        ] {
            let note = registry::BlockState {
                name: music::NOTE.into(),
                properties: vec![("instrument".into(), instrument.into())],
            };
            assert_eq!(music::instrument(&note), ordinal);
            assert_eq!(music::sound(ordinal).as_deref(), Some(sound));
            assert_eq!(music::can_play(&note, || false), covered);
            assert!(music::can_play(&note, || true));
        }
    }
}

mod entities {
    use crate::auxiliary::{EntityPose, EntityRecord};
    use crate::entity_animals_variants::sniffer::{Event, Sniffer, State};
    use crate::entity_combat_vehicles::{
        BlockPos, Vec3,
        vehicle::minecart::{Minecart, MinecartSettings, NewMinecartBehavior, RailShape},
    };
    use crate::nbt::{self, Tag};
    use rustolia_entity_models::living_locomotion::{
        EffectiveGravity, Motion, Travel, Water, handle_on_climbable, slipperiness, travel_in_air,
        travel_in_lava, travel_in_water,
    };

    fn assert_velocity(actual: [f64; 3], expected: [f64; 3]) {
        for (actual, expected) in actual.into_iter().zip(expected) {
            assert!((actual - expected).abs() < 1e-12, "{actual} vs {expected}");
        }
    }

    #[test]
    fn locomotion_applies_media_drag_gravity_and_climb_constraints() {
        let travel = Travel {
            velocity: [0.5, 0.25, -0.5],
            ..Travel::default()
        };
        assert_velocity(travel_in_air(travel, Motion::free), [0.455, 0.1666, -0.455]);
        let grounded = Travel {
            ground: Some(slipperiness("minecraft:blue_ice")),
            ..travel
        };
        assert_velocity(
            travel_in_air(grounded, Motion::free),
            [0.449995, 0.1666, -0.449995],
        );
        assert_velocity(
            travel_in_water(travel, Water::default(), Motion::free),
            [0.4, 0.195, -0.4],
        );
        assert_velocity(
            travel_in_lava(travel, true, Motion::free),
            [0.25, 0.175, -0.25],
        );
        assert_velocity(
            travel_in_lava(travel, false, Motion::free),
            [0.25, 0.105, -0.25],
        );
        assert_velocity(
            handle_on_climbable([1., -2., -1.], false),
            [0.15, -0.15, -0.15],
        );
        assert_velocity(handle_on_climbable([1., -2., -1.], true), [0.15, 0., -0.15]);
        let gravity = EffectiveGravity {
            slow_falling: true,
            ..EffectiveGravity::default()
        };
        assert_eq!(gravity.at(-0.01), 0.01);
        assert_eq!(gravity.at(0.01), 0.08);
        let climbing = Travel {
            climbable: true,
            jumping: true,
            ..Travel::default()
        };
        assert_velocity(travel_in_air(climbing, Motion::free), [0., 0.1176, 0.]);
    }

    #[test]
    fn sniffer_search_dig_rise_and_reset() {
        let mut sniffer = Sniffer::default();
        let mut events = Vec::new();
        assert_eq!(sniffer.state(), State::Idling);
        for (state, id, tick, drop_tick) in [
            (State::Searching, 4, 10, 0),
            (State::Digging, 5, 50, 170),
            (State::Rising, 6, 210, 0),
        ] {
            events.clear();
            sniffer.transition_to(state, tick, &mut events);
            assert_eq!(sniffer.state(), state);
            assert_eq!(state.id(), id);
            assert_eq!(State::by_id(i32::from(id)), state);
            assert_eq!(sniffer.seed_drop_tick(), drop_tick);
            assert!(events.contains(&Event::RefreshDimensions));
            assert_eq!(
                events.contains(&Event::DiggingSound),
                state == State::Digging
            );
            assert_eq!(sniffer.is_searching(), state == State::Searching);
        }
        let site = [-4, 64, 9];
        sniffer.on_digging_complete(false, "minecraft:overworld", site);
        assert_eq!(sniffer.explored_positions().len(), 0);
        sniffer.on_digging_complete(true, "minecraft:overworld", site);
        assert_eq!(sniffer.explored_positions().next().unwrap().pos, site);
        sniffer.die(230, &mut events);
        assert_eq!(sniffer.state(), State::Idling);
    }

    #[test]
    fn dragon_phase_ten_retains_its_anchor_across_nbt_round_trips() {
        let pose = EntityPose {
            pos: [-1.5, 88., 0.5],
            motion: [2., -3., 4.],
            rotation: [405., 110.],
            grounded: true,
        };
        let mut fields = EntityRecord::create("minecraft:ender_dragon", [1; 16], pose).unwrap();
        for expected in [0, 10, 10] {
            fields.insert("DragonPhase", Tag::Int(expected));
            let bytes = nbt::write_file(&fields).unwrap();
            let saved = nbt::read_file(&bytes, nbt::Limits::default()).unwrap();
            let (record, phase) = EntityRecord::read_dragon(&saved).unwrap();
            assert_eq!(phase, expected);
            assert_eq!(record.pose.pos, pose.pos);
            if phase == 10 {
                assert_eq!(record.pose.motion, [0.; 3]);
                assert_eq!(record.pose.rotation, [45., 90.]);
                assert!(!record.pose.grounded);
            } else {
                assert_eq!(record.pose.motion, pose.motion);
            }
            fields = EntityRecord::create(&record.id, record.uuid, record.pose).unwrap();
        }
        for invalid in [Tag::Int(-1), Tag::Int(11), Tag::Byte(10)] {
            fields.insert("DragonPhase", invalid);
            assert!(EntityRecord::read_dragon(&fields).is_err());
        }
    }

    #[test]
    fn experimental_minecart_speed_cap_and_curve_projection() {
        let mut behavior = NewMinecartBehavior::new(Minecart {
            position: Vec3::new(4.5, 64., -2.5),
            velocity: Vec3::new(1., 0., -1.),
            settings: MinecartSettings {
                speed_rule: 40,
                ..MinecartSettings::default()
            },
            ..Minecart::default()
        });
        assert_eq!(behavior.max_speed(), 2.);
        behavior.cart.in_water = true;
        assert_eq!(behavior.max_speed(), 1.);
        behavior.cart.settings.max_speed_override = Some(0.75);
        assert_eq!(behavior.max_speed(), 0.375);
        behavior.cart.settings.max_speed_override = Some(f64::INFINITY);
        assert_eq!(behavior.max_speed(), 0.);

        behavior.adjust_to_rails(BlockPos(4, 64, -3), RailShape::NorthEast, false);
        let pos = behavior.cart.position;
        assert_velocity([pos.x, pos.y, pos.z], [4.75, 64.1, -2.75]);
        assert_eq!(behavior.cart.pitch, 0.);
        assert_eq!(behavior.lerp_steps.len(), 1);
        behavior.adjust_to_rails(BlockPos(4, 64, -3), RailShape::NorthEast, false);
        assert_eq!(behavior.cart.position, pos);
        assert_eq!(behavior.lerp_steps.len(), 1);
    }
}

mod items {
    use crate::item_behaviors_inventory::{ItemId, ItemStack};
    use crate::item_components_crafting::component::TypedEntityData;
    use crate::nbt::{Tag, snbt};
    use crate::player_data::Item;

    #[test]
    fn seven_spear_tiers_have_kinetic_weapon_components() {
        for (tier, durability) in [
            ("wooden", 59),
            ("stone", 131),
            ("copper", 190),
            ("iron", 250),
            ("golden", 32),
            ("diamond", 1561),
            ("netherite", 2031),
        ] {
            let name = format!("minecraft:{tier}_spear");
            let id = ItemId::by_name(&name).unwrap();
            let stack = ItemStack::new(id, 1);
            assert_eq!(stack.max_stack_size(), 1, "{name}");
            assert_eq!(stack.max_damage(), durability, "{name}");
            assert_eq!(stack.use_animation(), "spear", "{name}");
            assert!(id.item().component("kinetic_weapon").is_some(), "{name}");
        }
        assert!(ItemId::by_name("minecraft:gold_spear").is_none());
        let trident = ItemId::by_name("minecraft:trident").unwrap();
        assert!(trident.item().component("kinetic_weapon").is_none());
    }

    #[test]
    fn lunge_reference_effect_gates_hunger_and_scales_horizontal_impulse() {
        use crate::enchantment_system::{Enchantments, effects::EnchantmentEntityEffect};
        use crate::predicates::FoodPredicate;
        use serde_json::{Value, json};

        let vanilla: Value =
            serde_json::from_str(include_str!("enchantment_system/vanilla/enchantments.json"))
                .unwrap();
        let lunge = &vanilla[Enchantments::LUNGE];
        assert_eq!(lunge["max_level"], 3);
        let effects = &lunge["effects"]["minecraft:post_piercing_attack"][0];
        let requirements = effects["requirements"]["terms"].as_array().unwrap();
        assert_eq!(
            requirements[0]["term"]["predicate"]["minecraft:vehicle"],
            json!({})
        );
        assert_eq!(
            requirements[1]["predicate"]["minecraft:flags"]["is_fall_flying"],
            false
        );
        assert_eq!(
            requirements[2]["predicate"]["minecraft:flags"]["is_in_water"],
            false
        );
        let alternatives = requirements[3]["terms"].as_array().unwrap();
        assert_eq!(
            alternatives[1]["predicate"]["minecraft:type_specific/player"]["gamemode"],
            json!(["creative"]),
        );
        let food = FoodPredicate::from_json(
            &alternatives[2]["predicate"]["minecraft:type_specific/player"]["food"],
        )
        .unwrap();
        assert!(!food.matches(6, 5.));
        assert!(food.matches(7, 0.));

        let actions = effects["effect"]["effects"].as_array().unwrap();
        let EnchantmentEntityEffect::ApplyExhaustion(exhaustion) =
            serde_json::from_value(actions[1].clone()).unwrap()
        else {
            panic!("expected exhaustion effect")
        };
        let EnchantmentEntityEffect::ApplyImpulse(impulse) =
            serde_json::from_value(actions[2].clone()).unwrap()
        else {
            panic!("expected impulse effect")
        };
        assert_eq!(impulse.direction.to_array(), [0., 0., 1.]);
        assert_eq!(impulse.coordinate_scale.to_array(), [1., 0., 1.]);
        for (level, cost, magnitude) in [(1, 4., 0.458), (2, 8., 0.916), (3, 12., 1.374)] {
            assert_eq!(exhaustion.amount.calculate(level), cost);
            assert!((impulse.magnitude.calculate(level) - magnitude).abs() < 1e-6);
        }
    }

    #[test]
    fn spawn_egg_typed_entity_data_requires_identity_and_preserves_uuid() {
        use serde_json::json;

        let egg = ItemId::by_name("minecraft:cow_spawn_egg").unwrap();
        assert_eq!(egg.item().behavior, "SpawnEggItem");
        for invalid in [
            json!({"Age": -24000}),
            json!({"id": 4}),
            json!({"id": "Bad:Cow"}),
        ] {
            assert!(serde_json::from_value::<TypedEntityData>(invalid).is_err());
        }
        let data: TypedEntityData = serde_json::from_value(json!({
            "id": "minecraft:cow", "Age": -24000, "UUID": [9], "Extra": {"new": 2}
        }))
        .unwrap();
        assert_eq!(data.entity_type().as_str(), "minecraft:cow");
        assert!(!data.contains("id"));
        let mut target =
            snbt::compound(r#"{id:"minecraft:cow",UUID:[I;1,2,3,4],Extra:{old:1}}"#).unwrap();
        data.load_into_entity(&mut target);
        assert_eq!(
            target,
            snbt::compound(
                r#"{id:"minecraft:cow",UUID:[I;1,2,3,4],Age:-24000s,Extra:{old:1,new:2b}}"#,
            )
            .unwrap()
        );
    }

    #[test]
    fn sulfur_cube_bucket_accepts_payload_and_rejects_invalid_contents() {
        let id = ItemId::by_name(Item::SULFUR_BUCKET).unwrap();
        assert_eq!(ItemStack::new(id, 1).max_stack_size(), 1);
        let mut bucket = Item::new(Item::SULFUR_BUCKET, 1).unwrap();
        assert!(bucket.fish_kind().is_none());
        let valid = Tag::Compound(
            snbt::compound(r#"{Size:1,fuse:-1,Health:2f,content:{id:"minecraft:stone",count:1}}"#)
                .unwrap(),
        );
        assert!(bucket.add_fish_component(Item::BUCKET_DATA, valid.clone()));
        let cod = Item::new("minecraft:cod_bucket", 1).unwrap();
        assert!(!cod.valid_fish_component(Item::BUCKET_DATA, &valid));
        for invalid in [
            "{Size:127}",
            "{fuse:-2}",
            "{Health:0f}",
            "{NoAI:2b}",
            r#"{content:{id:"minecraft:stone",count:2}}"#,
            r#"{content:{id:"minecraft:sulfur_cube_bucket",count:1}}"#,
        ] {
            let data = Tag::Compound(snbt::compound(invalid).unwrap());
            assert!(
                !bucket.add_fish_component(Item::BUCKET_DATA, data),
                "{invalid}"
            );
            assert_eq!(bucket.components().get(Item::BUCKET_DATA), Some(&valid));
        }
    }
}

mod redstone {
    use crate::phys::{BlockPos, Direction};
    use crate::redstone::{Signals, comparator};
    use crate::registry::{BlockState, terrain_registry};
    use crate::world_subsystems::alternate_current::{Node, UpdateOrder, WireHandler, WireLevel};

    const SOURCE: BlockPos = [-1, 64, 0];
    const FIRST: BlockPos = [0, 64, 0];

    struct WireLine {
        power: [u8; 3],
        source: bool,
    }

    impl WireLine {
        fn cell([x, y, z]: BlockPos) -> Option<usize> {
            (y == 64 && z == 0 && (0..3).contains(&x)).then_some(x as usize)
        }
    }

    impl WireLevel for WireLine {
        fn node(&self, pos: BlockPos) -> Node {
            let wire_power = Self::cell(pos).map(|index| self.power[index]);
            let signal_source = pos == SOURCE && self.source;
            Node {
                pos,
                wire_power,
                signal_source,
                conductor: false,
                air: wire_power.is_none() && !signal_source,
            }
        }

        fn can_survive(&self, _: BlockPos) -> bool {
            true
        }

        fn weak_signal(&self, pos: BlockPos, _: Direction) -> u8 {
            if self.source && pos == SOURCE { 15 } else { 0 }
        }

        fn direct_signal(&self, pos: BlockPos, toward_source: Direction) -> u8 {
            self.weak_signal(pos, toward_source)
        }

        fn set_wire_state(&mut self, pos: BlockPos, power: u8, _: bool) -> bool {
            let old = &mut self.power[Self::cell(pos).unwrap()];
            std::mem::replace(old, power) != power
        }

        fn break_wire(&mut self, _: BlockPos) {
            panic!("the fixture supports every wire");
        }

        fn update_shape(&mut self, _: BlockPos, _: Direction, _: BlockPos, _: u8, _: bool) {}

        fn update_neighbor(&mut self, _: BlockPos, _: BlockPos) {}
    }

    #[test]
    fn alternate_current_attenuates_and_clears_wire_power() {
        for order in UpdateOrder::ALL {
            let mut network = WireHandler::new(order);
            let mut line = WireLine {
                power: [0; 3],
                source: true,
            };
            assert!(network.on_wire_updated(&mut line, FIRST, None));
            assert_eq!(line.power, [15, 14, 13], "{order:?}");
            line.source = false;
            assert!(network.on_wire_updated(&mut line, FIRST, None));
            assert_eq!(line.power, [0; 3], "{order:?}");
        }
    }

    #[test]
    fn stationary_command_block_operator_state_keeps_power_and_condition_separate() {
        use crate::chunk::{
            BlockState,
            operator::{Edit, update_tag},
        };
        use crate::nbt::Tag;
        use crate::protocol_game::{
            CommandBlockFlags, CommandBlockMode, ServerboundSetCommandBlockPacket,
        };
        use crate::region::ChunkPos;

        let mut chunk = crate::storage::flat_chunk(ChunkPos::new(0, 0));
        let pos = [3, 64, 5];
        let impulse = "minecraft:command_block";
        let initial = BlockState::new(impulse).with_property("facing", "west");
        chunk.set_block(pos[0], pos[1], pos[2], initial).unwrap();
        for (mode, name, automatic) in [
            (CommandBlockMode::Redstone, impulse, false),
            (
                CommandBlockMode::Sequence,
                "minecraft:chain_command_block",
                true,
            ),
        ] {
            let edit = Edit::CommandBlock(ServerboundSetCommandBlockPacket {
                pos,
                command: "say parity".into(),
                mode,
                flags: CommandBlockFlags {
                    track_output: true,
                    conditional: true,
                    automatic,
                },
            });
            let (_, state) = chunk.edit_operator_block(edit, None).unwrap().unwrap();
            assert_eq!(*state.name(), name);
            assert_eq!(*state.property("facing").unwrap(), "west");
            assert_eq!(*state.property("conditional").unwrap(), "true");
            let fields = chunk.tile_record(pos, impulse).unwrap();
            let (kind, Tag::Compound(packet)) = update_tag(&state, fields).unwrap() else {
                panic!("expected command block update");
            };
            assert_eq!(kind, impulse);
            assert_eq!(packet.get("auto"), Some(&Tag::Byte(i8::from(automatic))));
            assert_eq!(packet.get("powered"), Some(&Tag::Byte(0)));
            assert_eq!(packet.get("conditionMet"), Some(&Tag::Byte(0)));
            assert_eq!(packet.get("SuccessCount"), Some(&Tag::Int(0)));
        }
    }

    #[test]
    fn comparator_schedules_only_when_the_selected_mode_has_output() {
        let registry = terrain_registry(&["minecraft:barrel", "minecraft:redstone_block"]);
        let origin = [0, 64, 0];
        let rear = [1, 64, 0];
        let side = [0, 64, 1];
        for (rear_power, side_power, mode, scheduled) in [
            (0, false, "compare", false),
            (10, false, "compare", true),
            (10, true, "compare", false),
            (15, true, "compare", true),
            (15, true, "subtract", false),
            (10, false, "subtract", true),
        ] {
            let signals = Signals {
                registry: &registry,
                read: &|pos| {
                    registry.default_block_state(if pos == rear {
                        "minecraft:barrel"
                    } else if pos == side && side_power {
                        "minecraft:redstone_block"
                    } else {
                        "minecraft:air"
                    })
                },
                analog: &|pos| (pos == rear).then_some(rear_power),
                disabled: false,
            };
            let state = BlockState {
                name: "minecraft:comparator".into(),
                properties: vec![
                    ("facing".into(), "east".into()),
                    ("mode".into(), mode.into()),
                ],
            };
            assert_eq!(
                comparator::placement_schedule(&signals, origin, &state),
                scheduled.then_some((1, 0)),
                "{rear_power}, {side_power}, {mode}"
            );
        }
    }
}

mod commands {
    use crate::commands::{
        Command, CommandKind, CommandSet, DataPackCommand, PackPosition,
        execute::{Condition, Context, Heightmap, ItemsTarget, Run},
        item::{self, Modifier, Source},
    };
    use crate::datapack::{
        DataPackOverlay, PackDiagnosticKind, Placement, place_pack, tests::write_pack,
    };
    use crate::nbt::{Compound, snbt};
    use crate::registry::terrain_registry;

    #[test]
    fn execute_preserves_rare_conditions_and_positioned_over_in_order() {
        let registry = super::command_registry();
        let origin = [-0.25, 64., 12.];
        let parse = |input: &str| {
            let Command::Execute(command) =
                CommandSet::all().parse(input, origin, &registry).unwrap()
            else {
                panic!("expected execute command");
            };
            command
        };
        let command = parse(
            "/execute if loaded ~ ~-1 ~ if predicate demo:night \
                             positioned over motion_blocking_no_leaves run say ready",
        );
        let [
            Context::Check {
                unless: false,
                condition: Condition::Loaded(loaded),
            },
            Context::Check {
                unless: false,
                condition: Condition::Predicate(predicate),
            },
            Context::PositionedOver(Heightmap::MotionBlockingNoLeaves),
        ] = command.contexts.as_slice()
        else {
            panic!("unexpected contexts: {:?}", command.contexts);
        };
        assert_eq!(loaded.clone().resolve(origin).unwrap(), [-1, 63, 12]);
        assert_eq!(predicate, "demo:night");
        assert!(matches!(command.run, Run::Command { input, .. } if input == "say ready"));

        let biome = parse("/execute unless biome ~ ~ ~ plains");
        let [
            Context::Check {
                unless: true,
                condition: Condition::Biome(pos, test),
            },
        ] = biome.contexts.as_slice()
        else {
            panic!("expected biome check")
        };
        assert_eq!(pos.clone().resolve(origin).unwrap(), [-1, 64, 12]);
        assert_eq!(test.name.as_deref(), Some("minecraft:plains"));
        assert!(test.ids.is_empty());
        assert_eq!(biome.run, Run::Test);

        let items = parse("/execute if items entity @s weapon.* stone");
        let [
            Context::Check {
                unless: false,
                condition: Condition::Items(test),
            },
        ] = items.contexts.as_slice()
        else {
            panic!("expected items check")
        };
        assert_eq!(test.target, ItemsTarget::Entity("@s".into()));
        assert_eq!(test.slots.ids, [98, 99]);
        assert_eq!(test.item.as_deref(), Some("minecraft:stone"));
        assert_eq!(items.run, Run::Test);
        let summoned = parse("/execute positioned over world_surface summon pig run say ready");
        assert_eq!(
            summoned.contexts,
            [
                Context::PositionedOver(Heightmap::WorldSurface),
                Context::Summon("minecraft:pig".into()),
            ]
        );
        assert!(matches!(summoned.run, Run::Command { .. }));
        for invalid in [
            "execute if loaded ~ ~",
            "execute if biome ~ ~ ~ not_a_biome",
            "execute if predicate Bad:Id",
            "execute if items entity @s weapon.4 *",
            "execute positioned over world_surface_wg run say ready",
            "execute summon demo:missing run say ready",
        ] {
            assert!(
                CommandSet::all().parse(invalid, origin, &registry).is_err(),
                "{invalid}"
            );
        }
    }

    #[test]
    fn entity_data_merge_preserves_custom_nbt_and_rejects_identity_changes_atomically() {
        let registry = terrain_registry(&[]);
        let mut entity = snbt::compound("{UUID:[I;1,2,3,4],Extra:{Keep:1b,Change:2}}").unwrap();
        let apply = |patch, entity: &mut Compound| {
            let input = format!("/data merge entity @s {patch}");
            let Command::Data(request) =
                CommandSet::all().parse(&input, [0.; 3], &registry).unwrap()
            else {
                panic!("expected data merge");
            };
            request.apply(entity, Compound::new())
        };
        apply("{UUID:[I;1,2,3,4],Extra:{Change:3,Add:[4,5]}}", &mut entity).unwrap();
        assert_eq!(
            entity,
            snbt::compound("{UUID:[I;1,2,3,4],Extra:{Keep:1b,Change:3,Add:[4,5]}}").unwrap()
        );
        let before = entity.clone();
        for (patch, error) in [
            (
                r#"{Extra:{Change:999},id:"minecraft:pig"}"#,
                "Cannot change the id of an entity",
            ),
            (
                "{Extra:{Change:999},UUID:[I;4,3,2,1]}",
                "Cannot change the UUID of an entity",
            ),
        ] {
            assert_eq!(apply(patch, &mut entity).err().unwrap().to_string(), error);
            assert_eq!(entity, before);
        }
    }

    #[test]
    fn datapack_order_is_low_to_high_and_rejects_bad_placements_without_mutation() {
        let registry = terrain_registry(&[]);
        for (arguments, expected, index) in [
            ("first", PackPosition::First, 0),
            ("last", PackPosition::Last, 3),
            ("before base", PackPosition::Before("base".into()), 1),
            (
                "after file/base",
                PackPosition::After("file/base".into()),
                2,
            ),
        ] {
            let input = format!("/datapack enable file/new {arguments}");
            let Command::DataPack(DataPackCommand::Enable { name, position }) = CommandSet::all()
                .with(CommandKind::Reload)
                .parse(&input, [0.; 3], &registry)
                .unwrap()
            else {
                panic!("expected datapack enable");
            };
            assert_eq!(name, "file/new");
            assert_eq!(position, expected);
            let placement = match &position {
                PackPosition::First => Placement::First,
                PackPosition::Last => Placement::Last,
                PackPosition::Before(anchor) => Placement::Before(anchor),
                PackPosition::After(anchor) => Placement::After(anchor),
            };
            let mut enabled = ["vanilla", "file/base", "file/high"]
                .map(str::to_owned)
                .to_vec();
            place_pack(&mut enabled, "file/new", placement).unwrap();
            assert_eq!(enabled[index], "file/new");
            let before = enabled.clone();
            assert!(place_pack(&mut enabled, "file/new", Placement::Last).is_err());
            assert!(place_pack(&mut enabled, "file/other", Placement::Before("missing")).is_err());
            assert_eq!(enabled, before);
        }
    }

    #[test]
    fn item_modify_uses_pack_priority_and_broken_reload_fails_before_replacement() {
        let world = tempfile::tempdir().unwrap();
        let path = "demo/item_modifier/amount.json";
        let low = r#"{"function":"minecraft:set_count","count":3}"#;
        let high = r#"[{"function":"minecraft:set_count","count":7,"add":true},{"function":"minecraft:limit_count","limit":8}]"#;
        write_pack(world.path(), "low", None, &[(path, low)]).unwrap();
        write_pack(world.path(), "high", None, &[(path, high)]).unwrap();
        let mut enabled = ["vanilla", "file/low"].map(str::to_owned).to_vec();
        let registry = super::command_registry();
        let commands = CommandSet::all();
        let Command::Item(request) = commands
            .parse(
                "/item modify entity @s weapon.mainhand demo:amount",
                [0.; 3],
                &registry,
            )
            .unwrap()
        else {
            panic!("expected item modify");
        };
        let Source::Modify(modifiers) = request.source else {
            panic!("expected modifier source");
        };
        assert_eq!(request.slots.ids, [98]);
        assert_eq!(modifiers, [Modifier::Reference("demo:amount".into())]);
        let resolve = |overlay: &DataPackOverlay| {
            item::resolve_references(modifiers.clone(), |id| {
                item::modifier_tag(overlay.resource_json("minecraft:item_modifier", id)?)
            })
        };
        place_pack(&mut enabled, "file/high", Placement::Before("low")).unwrap();
        let low_wins = DataPackOverlay::discover(world.path(), &enabled, &[]).unwrap();
        low_wins.ensure_atomic().unwrap();
        assert_eq!(
            resolve(&low_wins.overlay).unwrap(),
            [Modifier::Count(3, false)]
        );

        let mut enabled = ["vanilla", "file/low"].map(str::to_owned).to_vec();
        place_pack(&mut enabled, "file/high", Placement::After("low")).unwrap();
        let discover =
            |packs: &[String]| DataPackOverlay::discover(world.path(), packs, &[]).unwrap();
        let active = discover(&enabled);
        active.ensure_atomic().unwrap();
        let expected = [Modifier::Count(7, true), Modifier::Limit(8, 8)];
        assert_eq!(resolve(&active.overlay).unwrap(), expected);
        let stone = crate::player_data::Item::new("minecraft:stone", 6).unwrap();
        assert_eq!(
            item::apply(Some(stone), &expected, &registry)
                .unwrap()
                .unwrap()
                .count,
            8,
        );

        assert!(matches!(
            commands
                .with(CommandKind::Reload)
                .parse("/reload", [0.; 3], &registry),
            Ok(Command::Reload)
        ));
        // Change a valid resource and add a malformed pack to the same reload.
        write_pack(world.path(), "high", None, &[(path, low)]).unwrap();
        write_pack(
            world.path(),
            "broken",
            None,
            &[("demo/tags/item/bad.json", "{not json")],
        )
        .unwrap();
        place_pack(&mut enabled, "file/broken", Placement::Last).unwrap();
        let candidate = discover(&enabled);
        assert_eq!(
            resolve(&candidate.overlay).unwrap(),
            [Modifier::Count(3, false)]
        );
        assert!(matches!(candidate.diagnostics.as_slice(), [diagnostic]
            if diagnostic.pack_id == "file/broken" && diagnostic.kind == PackDiagnosticKind::InvalidResource));
        let error = candidate.ensure_atomic().unwrap_err().to_string();
        assert!(
            error.contains("file/broken") && error.contains("keeping the previous"),
            "{error}"
        );
        assert_eq!(resolve(&active.overlay).unwrap(), expected);
    }
}

mod world_and_canvas {
    use crate::canvas_runtime::{
        spark::{
            plugin::{FoliaTickStatistics, TpsWindow},
            provider::FoliaServerConfigProvider,
        },
        world::region_bar::{RegionizedTpsBar, TpsSample},
    };
    use crate::config::CanvasConfig;
    use crate::tick::TickRate;
    use serde_json::json;

    #[test]
    fn canvas_server_defaults_and_operational_overrides_round_trip() {
        let defaults = CanvasConfig::from_yaml("", "").unwrap();
        let settings = defaults.server_settings();
        assert_eq!(settings.region_scheduler.default_tick_rate, 20.);
        assert!(!settings.networking.filter_velocity_packet);
        assert!(!settings.vanilla_fixes.mc261810);
        assert!(settings.autosave.autosave_players);

        let loaded = CanvasConfig::from_yaml(
            "region-scheduler: {default-tick-rate: 15}\n\
             networking: {filter-velocity-packet: true}\n\
             vanilla-fixes: {mc261810: true}\n\
             autosave: {autosave-players: false}\n\
             logs: {strip-ansi: true}\n",
            "",
        )
        .unwrap();
        let yaml = loaded.effective_server_yaml().unwrap();
        let restored = CanvasConfig::from_yaml(&yaml, "").unwrap();
        let settings = restored.server_settings();
        assert_eq!(settings, loaded.server_settings());
        assert_eq!(settings.region_scheduler.default_tick_rate, 15.);
        assert!(settings.networking.filter_velocity_packet);
        assert!(settings.vanilla_fixes.mc261810);
        assert!(!settings.autosave.autosave_players);
        let mut output = String::new();
        restored.format_console("\u{1b}[31mred\u{1b}[0m", &mut output);
        assert_eq!(output, "red");
    }

    #[test]
    fn spark_config_export_redacts_credentials_in_nested_maps_and_lists() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(
            root.path().join("bukkit.yml"),
            r#"
plugin:
  enabled: true
  signingSecret: marker-secret
  servers:
    - name: primary
      password: marker-password
      headers:
        api-key: marker-api-key
        timeout: 12
    - - annotation: visible
        ACCESS_TOKEN: marker-token
"#,
        )
        .unwrap();
        let provider = FoliaServerConfigProvider::default();
        let result = provider.get(root.path(), &[], |file, error| panic!("{file}: {error}"));
        assert_eq!(
            result["bukkit.yml"],
            json!({
                "plugin": {
                    "enabled": true,
                    "servers": [
                        {"name": "primary", "headers": {"timeout": 12}},
                        [{"annotation": "visible"}]
                    ]
                }
            })
        );
        let exported = serde_json::to_string(&result).unwrap();
        for hidden in ["secret", "password", "token", "api-key", "marker-"] {
            assert!(!exported.to_ascii_lowercase().contains(hidden), "{hidden}");
        }
    }

    #[test]
    fn region_statistics_keep_five_distinct_windows_and_mspt_quantiles() {
        let windows = TpsWindow::ALL;
        assert_eq!(
            windows.map(TpsWindow::history_seconds),
            [5, 15, 60, 300, 900]
        );
        let durations = |window| {
            let offset = window as i64 * 10;
            (1..=20).rev().map(|ms| (offset + ms) * 1_000_000).collect()
        };
        let region = FoliaTickStatistics::for_completed_ticks(
            20.,
            [Some(12.), Some(14.), Some(16.), Some(18.), None],
            durations,
        );
        let separate_region =
            FoliaTickStatistics::for_completed_ticks(20., [Some(8.); 5], |_| vec![100_000_000]);
        assert!(region.is_duration_supported());
        for (index, window) in windows.into_iter().enumerate() {
            let offset = index as f64 * 10.;
            let report = region.duration(window);
            assert_eq!(region.tps(window), [12., 14., 16., 18., 20.][index]);
            assert_eq!(report.sample_count(), 20);
            assert_eq!(
                [
                    report.min(),
                    report.median(),
                    report.percentile95th(),
                    report.max(),
                    report.mean()
                ],
                [
                    offset + 1.,
                    offset + 10.5,
                    offset + 19.,
                    offset + 20.,
                    offset + 10.5
                ],
            );
            assert_eq!(separate_region.tps(window), 8.);
            assert_eq!(separate_region.duration(window).median(), 100.);
        }
    }

    #[test]
    fn region_tps_display_formats_two_decimal_places_without_swapping_units() {
        let sample = TpsSample {
            tps: 19.5,
            average_tick_ns: 51_246_000.,
            utilisation: 0.8,
            players: 2,
            sprinting: false,
            rate: TickRate::new(20.).unwrap(),
        };
        let mut display = RegionizedTpsBar::new(0);
        let (title, _) =
            display.build_component(Some("TPS: <tps>, MSPT: <mspt>, players: <players>"), sample);
        assert_eq!(title.get_string(), "TPS: 19.50, MSPT: 51.25, players: 2");
    }
}
