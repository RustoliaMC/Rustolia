use super::*;
use decoration::{Mannequin, MannequinData, MannequinDescription};
use player::*;
use schedule::Activity;

fn point(x: f64) -> Vec3 {
    Vec3::new(x, 0.0, 0.0)
}

#[test]
fn pose_ids_and_arm_names() {
    let poses = [
        "standing",
        "fall_flying",
        "sleeping",
        "swimming",
        "spin_attack",
        "crouching",
        "long_jumping",
        "dying",
        "croaking",
        "using_tongue",
        "sitting",
        "roaring",
        "sniffing",
        "emerging",
        "digging",
        "sliding",
        "shooting",
        "inhaling",
    ];
    assert_eq!(
        Pose::ALL.iter().map(|pose| pose.name()).collect::<Vec<_>>(),
        poses
    );
    for (id, name) in poses.into_iter().enumerate() {
        assert_eq!(Pose::from_id(id as i32).name(), name);
        assert_eq!(Pose::by_name(name).unwrap().id() as usize, id);
    }
    assert_eq!(Pose::from_id(-1), Pose::Standing);
    assert_eq!(Pose::from_id(18), Pose::Standing);
    assert_eq!(HumanoidArm::from_id(1).opposite(), HumanoidArm::Left);
    assert_eq!(HumanoidArm::from_id(4).caption(), "options.mainHand.left");
}

#[test]
fn relative_flags_round_trip() {
    assert_eq!(Relative::ALL.pack(), 511);
    assert_eq!(Relative::ROTATION.pack(), 24);
    assert_eq!(Relative::DELTA.pack(), 480);
    assert_eq!(Relative::position(true, false, true).pack(), 5);
    assert_eq!(Relative::direction(false, true, true).pack(), 192);
    assert_eq!(Relative::rotation(true, false), Relative::Y_ROT);
    for bits in 0..=511 {
        let flags = Relative::unpack(bits);
        assert_eq!(flags.pack(), bits);
        assert_eq!(Relative::from_wire(flags.to_wire()), flags);
    }
    assert_eq!(Relative::from_wire([255; 4]), Relative::ALL);
}

#[test]
fn crackiness_boundaries_and_drop_chance_validation() {
    use CrackinessLevel::*;
    for (kind, limits) in [
        (Crackiness::GOLEM, [0.75_f32, 0.5, 0.25]),
        (Crackiness::WOLF_ARMOR, [0.95, 0.69, 0.32]),
    ] {
        let [low, medium, high] = limits;
        assert_eq!(
            [low, medium, high].map(|x| kind.by_fraction(x)),
            [None, Low, Medium]
        );
        assert_eq!(
            [low, medium, high].map(|x| kind.by_fraction(x.next_down())),
            [Low, Medium, High]
        );
        assert_eq!(kind.by_fraction(f32::NAN), None);
        assert_eq!(kind.by_item_damage(Option::None), None);
    }
    assert_eq!(Crackiness::GOLEM.by_damage(51, 100), Medium);
    let slot = EquipmentSlot::Head;
    let default = DropChances::default();
    assert_eq!(default.by_equipment(slot), 0.085);
    for value in [f32::NAN, -0.01, f32::NEG_INFINITY] {
        assert!(default.clone().with_equipment_chance(slot, value).is_err());
    }
    assert!(
        !default
            .clone()
            .with_equipment_chance(slot, 1.0)
            .unwrap()
            .is_preserved(slot)
    );
    let guaranteed = default.clone().with_guaranteed_drop(slot);
    assert_eq!(guaranteed.overrides().collect::<Vec<_>>(), [(slot, 2.0)]);
    assert!(guaranteed.is_preserved(slot));
    assert_eq!(guaranteed.with_equipment_chance(slot, 0.085), Ok(default));
    assert_eq!(
        EquipmentTable::uniform("loot", 0.25).uniform_chance(),
        Some(0.25)
    );
}

#[test]
fn entity_attachments_scale_rotate_average_and_clamp() {
    use EntityAttachment::*;
    let attachments = EntityAttachments::builder()
        .attach(Passenger, Vec3::new(1.0, 2.0, 0.0))
        .attach(Passenger, Vec3::new(3.0, 4.0, 0.0))
        .build(1.0, 4.0);
    assert_eq!(attachments.average(NameTag), Vec3::new(0.0, 4.0, 0.0));
    assert_eq!(attachments.average(WardenChest), Vec3::new(0.0, 2.0, 0.0));
    assert_eq!(attachments.average(Vehicle), Vec3::ZERO);
    assert_eq!(attachments.average(Passenger), Vec3::new(2.0, 3.0, 0.0));
    assert_eq!(attachments.get(Passenger, -1, 0.0), None);
    assert_eq!(attachments.get_clamped(Passenger, 99, 0.0).x, 3.0);
    let rotated = attachments
        .scale(2.0, 1.0, 1.0)
        .get(Passenger, 0, 90.0)
        .unwrap();
    assert!(rotated.x.abs() < 1.0e-6);
    assert_eq!(rotated.y, 2.0);
    assert_eq!(rotated.z, 2.0);
}

#[test]
fn animation_clocks_smoothing_and_elytra() {
    let mut animation = AnimationState::default();
    assert!(!animation.is_started());
    animation.animate_when(true, 10);
    animation.animate_when(true, 12);
    animation.fast_forward(4, 0.5);
    assert_eq!(animation.time_in_millis(12.5), 225);
    animation.animate_when(false, 13);
    assert!(!animation.is_started());

    let mut walk = WalkAnimationState::default();
    walk.update(2.0, 0.75, 2.0);
    assert_eq!(walk.speed(), 1.5);
    assert_eq!(walk.interpolated_speed(1.0), 1.0);
    assert_eq!(walk.interpolated_position(0.5), 1.5);
    walk.stop();
    assert!(!walk.is_moving());

    let mut wings = ElytraAnimationState::default();
    wings.tick(true, false, Vec3::new(0.0, -1.0, 0.0));
    assert_eq!(wings.rotation(0.0), [0.0; 3]);
    let [x, y, z] = wings.rotation(1.0);
    assert!((x - std::f32::consts::PI / 40.0).abs() < 1.0e-6);
    assert_eq!(y, 0.0);
    assert_eq!(x, -z);
    wings.tick(false, true, Vec3::ZERO);
    assert!(wings.rotation(1.0)[1] > 0.0);
}

#[derive(Default)]
struct Entity {
    state: PositionAndRotation,
    started: usize,
    snapped: usize,
    collision_at: Option<Vec3>,
}

impl InterpolationEntity for Entity {
    fn position_and_rotation(&self) -> PositionAndRotation {
        self.state
    }
    fn set_position_and_rotation(&mut self, value: PositionAndRotation) {
        self.state = value;
    }
    fn snap_to(&mut self, value: PositionAndRotation) {
        self.state = value;
        self.snapped += 1;
    }
    fn no_collision_at(&self, position: Vec3) -> bool {
        self.collision_at != Some(position)
    }
    fn on_interpolation_start(&mut self, _: PositionAndRotation) {
        self.started += 1;
    }
}

#[test]
fn linear_interpolation_wraps_yaw_and_preserves_active_target() {
    let mut entity = Entity {
        state: PositionAndRotation::new(Vec3::ZERO, 170.0, 10.0),
        ..Entity::default()
    };
    let mut handler = LinearInterpolationHandler::default();
    assert!(handler.interpolate_to(
        &mut entity,
        Some(PositionPath::Linear(point(9.0))),
        Some((-160.0, 40.0))
    ));
    handler.interpolate_to(&mut entity, None, None);
    assert_eq!(entity.started, 1);
    handler.interpolate(&mut entity);
    assert_eq!(
        entity.state,
        PositionAndRotation::new(point(3.0), 180.0, 20.0)
    );
    handler.interpolate(&mut entity);
    handler.interpolate(&mut entity);
    assert_eq!(
        entity.state,
        PositionAndRotation::new(point(9.0), 200.0, 40.0)
    );
    assert_eq!(handler.target(), None);
}

#[test]
fn linear_interpolation_handles_prediction_collision_and_zero_steps() {
    let mut entity = Entity::default();
    let mut handler = LinearInterpolationHandler::with_steps(2);
    handler.interpolate_to(&mut entity, Some(PositionPath::Linear(point(4.0))), None);
    handler.interpolate(&mut entity);
    entity.state.position = point(3.0);
    entity.collision_at = Some(point(5.0));
    handler.interpolate(&mut entity);
    assert_eq!(entity.state.position, point(4.0));

    handler.set_interpolation_length(0);
    handler.interpolate_to(
        &mut entity,
        Some(PositionPath::Linear(point(20.0))),
        Some((1.0, 2.0)),
    );
    assert_eq!(
        entity.state,
        PositionAndRotation::new(point(20.0), 1.0, 2.0)
    );
    assert_eq!(entity.snapped, 1);
    assert!(!handler.has_active_interpolation());

    let mut server = LinearInterpolationHandler::create(false, 2);
    assert!(!server.interpolate_to(&mut entity, Some(PositionPath::Linear(point(2.0))), None));
    assert_eq!(entity.state.position, point(20.0));
}

#[test]
fn stepped_interpolation_samples_tick_offsets_and_predicted_movement() {
    let mut entity = Entity::default();
    let mut handler = SteppedInterpolationHandler::with_update_interval(4);
    let path = PositionPath::stepped(vec![
        PositionStep {
            position: point(4.0),
            tick_offset: 2,
        },
        PositionStep {
            position: point(6.0),
            tick_offset: 2,
        },
    ])
    .unwrap();
    handler.interpolate_to(&mut entity, Some(path), Some((60.0, 20.0)));
    handler.interpolate(&mut entity);
    assert_eq!(
        entity.state,
        PositionAndRotation::new(point(2.0), 15.0, 5.0)
    );

    entity.state.position = point(3.0);
    handler.apply_predicted_movement(&entity, point(1.0));
    handler.interpolate(&mut entity);
    assert_eq!(
        entity.state,
        PositionAndRotation::new(point(5.0), 30.0, 10.0)
    );
    handler.interpolate(&mut entity);
    assert_eq!(
        entity.state,
        PositionAndRotation::new(point(6.0), 45.0, 15.0)
    );
    handler.interpolate(&mut entity);
    assert_eq!(
        entity.state,
        PositionAndRotation::new(point(7.0), 60.0, 20.0)
    );
    assert!(!handler.has_active_interpolation());
}

#[test]
fn stepped_interpolation_accepts_zero_time_and_zero_interval() {
    assert!(PositionPath::stepped(Vec::new()).is_none());
    let path = PositionPath::stepped(vec![PositionStep {
        position: point(8.0),
        tick_offset: 0,
    }])
    .unwrap();
    let mut entity = Entity::default();
    let mut handler = SteppedInterpolationHandler::with_update_interval(3);
    handler.interpolate_to(&mut entity, Some(path.clone()), Some((180.0, 40.0)));
    handler.interpolate(&mut entity);
    assert_eq!(
        entity.state,
        PositionAndRotation::new(point(8.0), 180.0, 40.0)
    );
    assert!(!handler.has_active_interpolation());

    let mut snap = SteppedInterpolationHandler::with_update_interval(0);
    snap.interpolate_to(&mut entity, Some(path), Some((30.0, 0.0)));
    assert_eq!(entity.snapped, 1);
    assert_eq!(entity.state.y_rot, 30.0);
}

#[test]
fn stepped_tracker_collects_offsets_and_shifts_older_steps() {
    let mut tracker = SteppedInterpolationTracker::default();
    let mut sync = false;
    tracker.update_tracking(point(0.0), &mut sync);
    assert_eq!(
        tracker.position_path(point(0.0)),
        PositionPath::Linear(point(0.0))
    );
    sync = true;
    tracker.update_tracking(point(1.0), &mut sync);
    assert!(!sync);
    tracker.record_predicted_movement(point(3.0));
    tracker.update_tracking(point(5.0), &mut sync);
    tracker.update_tracking(point(6.0), &mut sync);
    let PositionPath::Stepped(path) = tracker.position_path(point(6.0)) else {
        panic!("expected tracked steps")
    };
    assert_eq!(
        path.steps(),
        [
            PositionStep {
                position: point(4.0),
                tick_offset: 1
            },
            PositionStep {
                position: point(6.0),
                tick_offset: 2
            },
        ]
    );
    tracker.clear();
    assert_eq!(
        tracker.position_path(point(6.0)),
        PositionPath::Linear(point(6.0))
    );
}

#[test]
fn position_paths_use_canvas_wire_shape_and_guard_bad_counts() {
    let linear = PositionPath::Linear(Vec3::new(1.0, -2.0, 3.0));
    let mut wire = Vec::new();
    linear.encode(&mut wire).unwrap();
    assert_eq!(wire.len(), 25);
    assert_eq!(&wire[..9], &[0, 0x3f, 0xf0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(PositionPath::decode(&mut wire.as_slice()), Ok(linear));

    let stepped = PositionPath::stepped(vec![PositionStep {
        position: point(6.0),
        tick_offset: 128,
    }])
    .unwrap();
    wire.clear();
    stepped.encode(&mut wire).unwrap();
    assert_eq!(&wire[..3], &[1, 1, 0x40]);
    assert_eq!(&wire[26..], &[0x80, 1]);
    assert_eq!(PositionPath::decode(&mut wire.as_slice()), Ok(stepped));
    assert_eq!(
        PositionPath::decode(&mut &[1, 0][..]),
        Err(PositionPathWireError::InvalidStepCount)
    );
    assert_eq!(
        PositionPath::decode(&mut &[1, 0xff, 0xff, 0xff, 0xff, 7][..]),
        Err(PositionPathWireError::Truncated)
    );
}

#[test]
fn recipe_picker_reassigns_an_item_and_outputs_in_ingredient_order() {
    let mut contents = StackedContents::default();
    contents.account('a', 2);
    contents.account('b', 1);
    let accepts: [fn(&char) -> bool; 3] =
        [|c| *c == 'a' || *c == 'b', |c| *c == 'a', |c| *c == 'a'];
    let mut output = Vec::new();
    assert!(contents.try_pick(&accepts, 1, Some(&mut |item| output.push(*item))));
    assert_eq!(output, ['b', 'a', 'a']);
    output.clear();
    assert!(!contents.try_pick(&accepts, 2, Some(&mut |item| output.push(*item))));
    assert!(output.is_empty());
    assert_eq!(contents.amount(&'a'), 2);
    assert_eq!(contents.amount(&'b'), 1);
    assert_eq!(contents.try_pick_all(&accepts, i32::MAX, None), 1);
    assert!(contents.try_pick(&accepts, 0, None));

    contents.account('c', i32::MAX);
    let c: [fn(&char) -> bool; 1] = [|c| *c == 'c'];
    assert_eq!(contents.try_pick_all(&c, i32::MAX, None), i32::MAX);
}

#[test]
fn recipe_picker_matches_exhaustive_small_assignments() {
    fn brute_force(masks: &[u8], counts: &mut [i32; 3], amount: i32) -> bool {
        let Some((&mask, rest)) = masks.split_first() else {
            return true;
        };
        for item in 0..3 {
            if mask & (1 << item) != 0 && counts[item] >= amount {
                counts[item] -= amount;
                let works = brute_force(rest, counts, amount);
                counts[item] += amount;
                if works {
                    return true;
                }
            }
        }
        false
    }

    struct Mask(u8);
    impl IngredientInfo<usize> for Mask {
        fn accepts_item(&self, item: &usize) -> bool {
            self.0 & (1 << item) != 0
        }
    }

    for a in 0..=3 {
        for b in 0..=3 {
            for c in 0..=3 {
                let counts = [a, b, c];
                let mut contents = StackedContents::default();
                for (item, count) in counts.into_iter().enumerate() {
                    contents.account(item, count);
                }
                for graph in 0..512 {
                    let masks = [
                        graph as u8 & 7,
                        (graph >> 3) as u8 & 7,
                        (graph >> 6) as u8 & 7,
                    ];
                    let ingredients = masks.map(Mask);
                    let max = (1..=3)
                        .rev()
                        .find(|&amount| brute_force(&masks, &mut counts.clone(), amount))
                        .unwrap_or(0);
                    assert_eq!(
                        contents.try_pick_all(&ingredients, 3, None),
                        max,
                        "masks {masks:?} counts {counts:?}"
                    );
                    for amount in 1..=3 {
                        assert_eq!(contents.try_pick(&ingredients, amount, None), amount <= max);
                    }
                }
            }
        }
    }
}

#[derive(Clone)]
struct Stack {
    item: u8,
    count: i32,
    name: bool,
    components: u8,
}
impl CraftingStack for Stack {
    type Item = u8;
    type Components = u8;
    fn item(&self) -> &u8 {
        &self.item
    }
    fn components(&self) -> &u8 {
        &self.components
    }
    fn count(&self) -> i32 {
        self.count
    }
    fn max_stack_size(&self) -> i32 {
        16
    }
    fn components_patch_is_empty(&self) -> bool {
        self.components == 0
    }
    fn is_damaged(&self) -> bool {
        false
    }
    fn is_enchanted(&self) -> bool {
        false
    }
    fn has_custom_name(&self) -> bool {
        self.name
    }
}

#[test]
fn item_contents_reserve_exact_choices_and_apply_stack_limits() {
    let exact = Stack {
        item: 1,
        count: 90,
        name: true,
        components: 2,
    };
    let ordinary = Stack {
        item: 1,
        count: 20,
        name: false,
        components: 0,
    };
    let mut contents = StackedItemContents::default();
    contents.account_simple_stack(&exact);
    contents.account_simple_stack(&ordinary);
    let ingredients: [fn(&StackKey<Stack>) -> bool; 2] = [
        |key| {
            matches!(
                key,
                ItemOrExact::Exact {
                    item: 1,
                    components: 2,
                    ..
                }
            )
        },
        |key| key.accepts_regular(|&item| item == 1),
    ];
    assert!(!contents.can_craft(Some(&ingredients), 1, None));
    contents.initialize_extras(std::slice::from_ref(&exact), vec![], &[]);
    contents.account_simple_stack(&exact);
    assert!(contents.can_craft(Some(&ingredients), 16, None));
    assert_eq!(contents.biggest_craftable_stack(&ingredients, 90, None), 16);
    contents.reset_extras();
    assert!(!contents.can_craft(Some(&ingredients), 1, None));
    assert!(contents.can_craft(Some(&ingredients[1..]), 16, None));
}

#[test]
fn input_player_models_chat_equipment_and_key_refresh() {
    use std::time::{Duration, SystemTime};
    for flags in 0..=255 {
        assert_eq!(Input::from_flags(flags).flags(), flags & 127);
    }
    assert_eq!(Input::EMPTY.flags(), 0);
    assert_eq!(PlayerModelPart::Hat.mask(), 64);
    assert_eq!(
        PlayerModelPart::LeftPantsLeg.caption(),
        "options.modelPart.left_pants_leg"
    );
    assert_eq!(
        PlayerModelType::by_legacy_services_name(Some("slim")),
        PlayerModelType::Slim
    );
    assert!(!PlayerModelType::by_legacy_services_name(Some("wide")).slim_flag());
    assert_eq!(ChatVisiblity::from_id(-1), ChatVisiblity::Hidden);
    assert_eq!(
        ChatVisiblity::from_id(4).caption(),
        "options.chat.visibility.system"
    );

    let mut gear = PlayerEquipment::default();
    gear.hotbar_mut()[1] = Some("sword");
    assert!(gear.is_empty());
    assert!(gear.select(1));
    assert_eq!(
        gear.set(EquipmentSlot::MainHand, Some("axe")),
        Some("sword")
    );
    assert_eq!(gear.hotbar()[1], Some("axe"));
    assert!(!gear.select(9));
    assert_eq!(gear.get(EquipmentSlot::MainHand), Some(&"axe"));

    let pair = ProfileKeyPair {
        private_key: (),
        public_key: (),
        refreshed_after: SystemTime::UNIX_EPOCH,
    };
    assert!(!pair.due_refresh_at(SystemTime::UNIX_EPOCH));
    assert!(pair.due_refresh_at(SystemTime::UNIX_EPOCH + Duration::from_nanos(1)));
}

#[test]
fn display_retargets_from_the_last_rendered_progress() {
    let mut display = TextDisplay::<String>::new(TextDisplayContent::default());
    let original = TextDisplayContent {
        text: "first".into(),
        text_opacity: -1,
        background: 0x4000_0000,
        ..TextDisplayContent::default()
    };
    display.set_content(original.clone());
    display.tick(true, 10, false);
    assert_eq!(display.render_state(0.0).unwrap().1, original);

    let mut data = display.data().clone();
    data.transformation.translation = [8.0, 0.0, 0.0];
    data.interpolation_duration = 4;
    data.shadow_radius = 2.0;
    data.billboard = BillboardConstraints::Center;
    display.set_data(data.clone());
    display.set_content(TextDisplayContent {
        text: "second".into(),
        text_opacity: 126,
        background: 0xc0ff_0000,
        ..original.clone()
    });
    display.set_interpolation_delay(2);
    display.tick(true, 20, false);
    assert_eq!(display.calculate_interpolation_progress(21, 0.0), 0.0);
    let progress = display.calculate_interpolation_progress(23, 0.0);
    let (state, text) = display.render_state(progress).unwrap();
    assert_eq!(progress, 0.25);
    assert_eq!(state.transformation.translation, [2.0, 0.0, 0.0]);
    assert_eq!(state.shadow_radius, 0.5);
    assert_eq!(state.billboard, BillboardConstraints::Center);
    assert_eq!(text.text, "second");
    assert_eq!(text.text_opacity, 30);
    assert_eq!(text.background, 0x603f_0000);

    data.transformation.translation = [10.0, 0.0, 0.0];
    display.set_data(data);
    display.set_interpolation_delay(0);
    display.tick(true, 24, false);
    assert_eq!(
        display
            .render_state(0.0)
            .unwrap()
            .0
            .transformation
            .translation,
        [2.0, 0.0, 0.0]
    );
    assert_eq!(
        display
            .render_state(1.0)
            .unwrap()
            .0
            .transformation
            .translation,
        [10.0, 0.0, 0.0]
    );
}

#[test]
fn display_flags_culling_and_invalid_durations() {
    assert_eq!(
        BillboardConstraints::from_id(3),
        BillboardConstraints::Center
    );
    assert_eq!(
        BillboardConstraints::from_id(9),
        BillboardConstraints::Fixed
    );
    let flags = TextFlags::new(true, true, true, TextAlign::Right);
    assert_eq!(flags.0, 23);
    assert_eq!(
        TextFlags(flags.0 | TextFlags::ALIGN_LEFT).alignment(),
        TextAlign::Left
    );

    let mut display = ItemDisplay::<String>::new(ItemDisplayContent::default());
    assert!(!display.affected_by_culling());
    let data = DisplayData {
        width: 2.0,
        height: 3.0,
        teleport_duration: i32::MAX,
        interpolation_duration: -1,
        ..DisplayData::default()
    };
    display.load_data(data, i32::MAX);
    display.tick(true, 1, false);
    assert_eq!(display.data().teleport_duration, 59);
    assert_eq!(display.calculate_interpolation_progress(i32::MIN, 0.9), 1.0);
    assert!(display.affected_by_culling());
    assert!(!display.should_render_at_squared_distance(4096.0, 1.0));
    assert_eq!(
        display
            .interpolated_bounding_box(point(4.0), point(2.0), 0.5)
            .min,
        Vec3::new(2.0, 0.0, -1.0)
    );
    assert!(display.slot(1).is_none());
    assert!(display.slot_access(0).unwrap().set(Some("item".into())));
    display.tick(true, 2, false);
    assert_eq!(
        display.render_state(1.0).unwrap().1.item.as_deref(),
        Some("item")
    );
    assert_eq!(
        Brightness::unpack(Brightness::FULL_BRIGHT.pack()),
        Brightness::FULL_BRIGHT
    );

    let mut block = BlockDisplay::new(BlockDisplayContent { block_state: "air" });
    block.set_content(BlockDisplayContent {
        block_state: "stone",
    });
    block.tick(true, 1, false);
    assert_eq!(block.render_state(0.0).unwrap().1.block_state, "stone");
}

#[test]
fn mannequin_persists_hidden_layers_pose_and_visible_description() {
    let mut mannequin = Mannequin::<&str, &str>::new("empty");
    assert_eq!(mannequin.avatar.model_parts, 127);
    assert_eq!(
        mannequin.description(),
        Some(&MannequinDescription::DefaultLabel)
    );
    assert_eq!(Avatar::<()>::dimensions(Pose::Crouching).eye_height, 1.27);
    assert!(Avatar::<()>::dimensions(Pose::Sleeping).fixed);

    mannequin.apply_profile_component("custom");
    mannequin.set_hidden_layers([
        PlayerModelPart::Cape,
        PlayerModelPart::Hat,
        PlayerModelPart::Cape,
    ]);
    mannequin.set_pose(Pose::Swimming).unwrap();
    assert!(mannequin.set_pose(Pose::Shooting).is_err());
    mannequin.set_description(MannequinDescription::Custom("display"));
    mannequin.set_hide_description(true);
    mannequin.immovable = true;

    let saved = mannequin.save();
    assert_eq!(saved.profile, Some("custom"));
    assert_eq!(saved.pose, Pose::Swimming);
    assert_eq!(
        saved.hidden_layers,
        [PlayerModelPart::Cape, PlayerModelPart::Hat]
    );
    assert_eq!(saved.description, None);
    assert!(saved.hide_description && mannequin.is_immobile(false));
    assert!(!mannequin.is_effective_ai(true));
    mannequin.set_hide_description(false);
    assert_eq!(
        mannequin.description(),
        Some(&MannequinDescription::Custom("display"))
    );
    mannequin.load(MannequinData {
        pose: Pose::Digging,
        ..saved
    });
    assert_eq!(mannequin.pose(), Pose::Standing);
    assert_eq!(mannequin.description(), None);
}

#[test]
fn interaction_records_server_actions_and_marker_rejects_tracking() {
    let mut interaction = Interaction {
        response: true,
        ..Interaction::default()
    };
    let player = [1; 16];
    assert_eq!(
        interaction.interact(player, 10, true),
        InteractionResult::Success
    );
    assert_eq!(interaction.target(), None);
    assert_eq!(
        interaction.interact(player, 11, false),
        InteractionResult::Consume
    );
    assert_eq!(interaction.interaction.unwrap().timestamp, 11);
    assert!(
        interaction.skip_attack_interaction(Some(player), 11, true, |_| panic!("event cancelled"))
    );
    assert_eq!(interaction.last_attacker(), None);
    assert!(
        !interaction.skip_attack_interaction(Some(player), 12, false, |action| assert_eq!(
            action.timestamp,
            12
        ))
    );
    assert_eq!(interaction.last_attacker(), Some(player));
    assert_eq!(Marker.add_entity_packet(), Err(MarkerError::CannotBeSent));
    assert!(!Marker.can_add_passenger());
}

#[test]
fn registry_ids_sulfur_archetypes_and_activities_match_canvas() {
    assert_eq!(EntityTypeIds::ALL.len(), 161);
    for (index, id) in EntityTypeIds::ALL.iter().copied().enumerate() {
        assert_eq!(EntityTypeIds::from_id(index as i32), Some(id));
        assert_eq!(EntityTypeIds::from_key(id.key()), Some(id));
    }
    assert_eq!(EntityTypeIds::MANNEQUIN.key(), "minecraft:mannequin");
    assert_eq!(EntityTypeIds::SULFUR_CUBE.key(), "minecraft:sulfur_cube");
    assert_eq!(
        EntityTypeIds::POPLAR_CHEST_BOAT.key(),
        "minecraft:poplar_chest_boat"
    );
    assert_eq!(
        EntityTypeIds::from_id(160),
        Some(EntityTypeIds::FISHING_BOBBER)
    );
    assert_eq!(Activity::ALL.len(), 26);
    assert_eq!(Activity::by_id(8), Some(Activity::PreRaid));
    assert_eq!(Activity::by_name("lay_spawn").unwrap().id(), 20);
    assert_eq!(Activity::Dig.to_string(), "dig");
    assert_eq!(Activity::Dig.java_hash(), 99458);

    let archetypes: Vec<_> = SulfurCubeArchetypes::bootstrap().collect();
    assert_eq!(archetypes.len(), 12);
    assert_eq!(archetypes[8].0, SulfurCubeArchetypes::Sticky);
    let light = SulfurCubeArchetypes::Light.archetype();
    assert!(light.buoyant);
    assert_eq!(light.knockback_modifiers.vertical_power, 0.18);
    assert_eq!(
        light.attribute_modifiers[4].amount,
        f64::from(1.8_f32) - 1.0
    );
    assert_eq!(
        light.attribute_modifiers[4].modifier_id,
        "minecraft:light_mul_air_drag_modifier"
    );
    let explosive = SulfurCubeArchetypes::Explosive
        .archetype()
        .explosion
        .unwrap();
    assert_eq!(
        (explosive.power, explosive.causes_fire, explosive.fuse.get()),
        (3, false, 120)
    );
    let hot = SulfurCubeArchetypes::Hot
        .archetype()
        .contact_damage
        .unwrap();
    assert_eq!(
        (
            hot.damage_type.as_str(),
            hot.amount,
            hot.attribute_to_source
        ),
        ("minecraft:sulfur_cube_hot", 1.0, false)
    );
}

#[test]
fn spawn_placements_apply_boundary_fluid_and_peaceful_rules() {
    struct Level;
    impl SpawnLevel for Level {
        fn within_border(&self, pos: BlockPos) -> bool {
            pos.x >= 0
        }
        fn block(&self, pos: BlockPos) -> SpawnBlock {
            let fluid = match (pos.x, pos.y) {
                (2, 0) => SpawnFluid::Water,
                (3, 0) => SpawnFluid::Lava,
                _ => SpawnFluid::Empty,
            };
            SpawnBlock {
                fluid,
                pathfindable_land: pos.y < 0,
                redstone_conductor: pos.x == 4,
                ..SpawnBlock::default()
            }
        }
        fn valid_spawn_surface(&self, pos: BlockPos, _: EntityTypeIds) -> bool {
            pos.y < 0
        }
        fn dangerous_block(&self, pos: BlockPos, _: EntityTypeIds) -> bool {
            pos.x == 1
        }
    }
    assert_eq!(SPAWN_REGISTRATIONS.len(), 83);
    assert!(SpawnPlacements::is_spawn_position_ok(
        EntityTypeIds::SHEEP,
        &Level,
        BlockPos::default()
    ));
    assert!(!SpawnPlacements::is_spawn_position_ok(
        EntityTypeIds::SULFUR_CUBE,
        &Level,
        BlockPos::new(1, 0, 0)
    ));
    assert!(SpawnPlacements::is_spawn_position_ok(
        EntityTypeIds::SALMON,
        &Level,
        BlockPos::new(2, 0, 0)
    ));
    assert!(SpawnPlacements::is_spawn_position_ok(
        EntityTypeIds::STRIDER,
        &Level,
        BlockPos::new(3, 0, 0)
    ));
    assert!(!SpawnPlacements::is_spawn_position_ok(
        EntityTypeIds::COD,
        &Level,
        BlockPos::new(-1, 0, 0)
    ));
    assert_eq!(
        SpawnPlacements::heightmap(Some(EntityTypeIds::PARROT)),
        Heightmap::MotionBlocking
    );
    assert_eq!(
        SpawnPlacementTypes::OnGround.adjust_spawn_position(&Level, BlockPos::default()),
        BlockPos::new(0, -1, 0)
    );
    assert!(EntitySpawnReason::TrialSpawner.ignores_light_requirements());
    assert!(EntitySpawnReason::Spawner.is_spawner());
    assert!(!SpawnPlacements::check_spawn_rules(
        EntityTypeIds::ZOMBIE,
        true,
        EntitySpawnReason::Natural,
        BlockPos::default(),
        |_, _, _, _| panic!("peaceful rejects before the rule")
    ));
    assert!(SpawnPlacements::check_spawn_rules(
        EntityTypeIds::SULFUR_CUBE,
        false,
        EntitySpawnReason::Natural,
        BlockPos::default(),
        |rule, _, _, _| rule == "SulfurCube::checkSulfurCubeSpawnRules"
    ));
    let interval = UpdateInterval::periodic(3);
    assert!(interval.test(6));
    assert_eq!(interval.next_interval(6), 9);
    assert_eq!(UpdateInterval::periodic(0), UpdateInterval::NEVER);
}

#[test]
fn selectors_slots_and_spawn_processors_use_entity_rules() {
    let owner = EntitySelection {
        collision_rule: CollisionRule::PushOtherTeams,
        ..EntitySelection::default()
    };
    let other = EntitySelection {
        pushable: true,
        ..EntitySelection::default()
    };
    let mut context = PushContext {
        client_side: false,
        same_team: true,
        player_collisions: true,
        can_collide_with_each_other: true,
    };
    assert!(EntitySelector::pushable_by(&owner, &other, context));
    context.same_team = false;
    assert!(!EntitySelector::pushable_by(&owner, &other, context));
    assert!(!EntitySelector::not_riding(1, 3, |id| (id < 4).then_some(id + 1)));
    assert!(EntitySelector::not_riding(1, 7, |id| Some(3 - id)));
    assert!(EntitySelector::is_insomniac(0, 1));

    let mut value = 2;
    let mut slot = Slot::validated(&mut value, |item: &i32| *item > 0);
    assert!(!slot.set(0));
    assert_eq!(slot.get(), 2);
    assert!(slot.set(3));
    let mut post = (|number: &mut i32| *number *= 2).and_then(|number: &mut i32| *number += 1);
    post.apply(&mut value);
    assert_eq!(keep_entity.process(value), Some(7));
}

#[test]
fn inside_block_collector_orders_and_deduplicates_per_step() {
    use InsideBlockEffectType::*;
    struct Subject {
        alive: bool,
        frozen: i32,
        trace: Vec<&'static str>,
    }
    impl InsideBlockEntity for Subject {
        fn is_alive(&self) -> bool {
            self.alive
        }
        fn set_in_powder_snow(&mut self) {
            self.trace.push("snow");
        }
        fn can_freeze(&self) -> bool {
            true
        }
        fn freeze_locked(&self) -> bool {
            false
        }
        fn ticks_frozen(&self) -> i32 {
            self.frozen
        }
        fn required_freeze_ticks(&self) -> i32 {
            2
        }
        fn set_ticks_frozen(&mut self, ticks: i32) {
            self.frozen = ticks;
        }
        fn clear_freeze(&mut self) {
            self.frozen = 0;
            self.trace.push("clear");
        }
        fn fire_ignite(&mut self) {
            self.trace.push("fire");
        }
        fn lava_ignite(&mut self, pos: BlockPos) {
            assert_eq!(pos.x, 2);
            self.trace.push("lava");
        }
        fn clear_fire(&mut self) {
            self.trace.push("extinguish");
        }
    }

    let mut effects = StepBasedCollector::<Subject>::default();
    assert_eq!(effects.apply(Freeze), Err(MissingBlockPosition));
    effects.advance_step(1, BlockPos::new(1, 0, 0));
    effects.apply(Freeze).unwrap();
    effects.apply(ClearFreeze).unwrap();
    effects.apply(LavaIgnite).unwrap();
    effects.run_before(Freeze, Box::new(|entity| entity.trace.push("before")));
    effects.run_after(Freeze, Box::new(|entity| entity.trace.push("after")));
    effects.advance_step(1, BlockPos::new(2, 0, 0));
    effects.apply(Freeze).unwrap();
    effects.apply(LavaIgnite).unwrap();

    effects.advance_step(2, BlockPos::default());
    effects.apply(FireIgnite).unwrap();
    effects.apply(Extinguish).unwrap();
    let mut entity = Subject {
        alive: true,
        frozen: 2,
        trace: Vec::new(),
    };
    effects.apply_and_clear(&mut entity);
    effects.apply_and_clear(&mut entity);
    assert_eq!(
        entity.trace,
        [
            "before",
            "snow",
            "after",
            "clear",
            "lava",
            "fire",
            "extinguish"
        ]
    );
    assert_eq!(entity.frozen, 0);

    for step in 0..5 {
        effects.advance_step(step, BlockPos::default());
        effects.run_before(
            FireIgnite,
            Box::new(move |entity| {
                if step == 0 {
                    entity.alive = false;
                }
                entity.trace.push("step");
            }),
        );
    }
    entity.trace.clear();
    effects.apply_and_clear(&mut entity);
    assert_eq!(entity.trace, ["step"; 4]);
}

#[test]
fn fluid_interaction_tracks_camera_height_current_and_loaded_chunks() {
    struct Pool {
        loaded: bool,
    }
    impl FluidInteractionLevel<u8, &'static str> for Pool {
        fn full_chunk_loaded(&self, _: i32, _: i32) -> bool {
            self.loaded
        }
        fn section_has_fluid(&self, _: i32, y: i32, _: i32) -> bool {
            y == 0
        }
        fn fluid_at(&self, pos: BlockPos) -> Option<FluidCell<u8>> {
            let fluid = u8::try_from(pos.x).ok()?;
            Some(FluidCell {
                fluid,
                height: [0.25, 1.0].get(usize::from(fluid)).copied()?,
                camera_height: 0.5,
                flow: point(1.0),
                lava: fluid == 1,
            })
        }
        fn matches_tag(&self, fluid: &u8, tag: &&str) -> bool {
            matches!((fluid, *tag), (0, "water") | (1, "lava"))
        }
    }

    let entity = FluidEntitySample {
        interaction_box: Some(Aabb {
            min: Vec3::ZERO,
            max: Vec3::new(2.0, 1.0, 1.0),
        }),
        bounding_box_min_y: 0.0,
        eye_block_x: 0,
        eye_y: 0.375,
        eye_block_z: 0,
    };
    let mut interaction = EntityFluidInteraction::new(["water", "lava"]);
    let loaded = Pool { loaded: true };
    let mut contact = None;
    assert!(interaction.update(&loaded, entity, false, |pos| contact = Some(pos)));
    assert_eq!(contact, Some(BlockPos::new(1, 0, 0)));
    assert_eq!(interaction.fluid_height(&loaded, &"water"), 0.25);
    assert!(interaction.is_eye_in_fluid(&loaded, &"water"));
    assert!(!interaction.is_eye_in_fluid(&loaded, &"lava"));
    assert_eq!(
        interaction.current_impulse(&"water", true, point(1.0), 1.0),
        point(0.25)
    );
    assert_eq!(
        interaction.current_impulse(&"water", false, Vec3::ZERO, 0.001),
        point(0.0045000000000000005)
    );
    assert!(interaction.update(&loaded, entity, true, |_| panic!("ignore current")));
    assert_eq!(
        interaction.current_impulse(&"lava", false, Vec3::ZERO, 1.0),
        Vec3::ZERO
    );
    assert!(
        !interaction.update(&Pool { loaded: false }, entity, false, |_| panic!(
            "unloaded area"
        ))
    );
    assert!(!interaction.is_in_fluid(&loaded, &"water"));
}

#[test]
fn merchant_and_villager_data_hooks_update_the_intended_state() {
    use npc::*;

    #[derive(Default)]
    struct Offer(u32);
    impl MerchantOffer for Offer {
        fn increase_uses(&mut self) {
            self.0 += 1;
        }
    }

    let mut merchant = ClientSideMerchant::new(12_u32);
    merchant.set_trading_player(Some(20));
    merchant.override_offers(vec![Offer::default()]);
    merchant.override_xp(7);
    assert_eq!(*merchant.trading_player(), 12);
    assert_eq!(merchant.villager_xp(), 7);
    assert!(merchant.still_valid(&12, |a, b| a == b));
    assert!(merchant.notify_trade_at(0));
    assert!(!merchant.notify_trade_at(1));
    assert_eq!(merchant.offers()[0].0, 1);
    assert!(merchant.show_progress_bar());

    struct Villager {
        data: &'static str,
        finalized: bool,
    }
    impl VillagerDataHolder for Villager {
        type Data = &'static str;
        type VillagerType = &'static str;
        fn villager_data(&self) -> &&'static str {
            &self.data
        }
        fn set_villager_data(&mut self, data: &'static str) {
            self.data = data;
        }
        fn villager_data_finalized(&self) -> bool {
            self.finalized
        }
        fn set_villager_data_finalized(&mut self, finalized: bool) {
            self.finalized = finalized;
        }
    }

    let mut villager = Villager {
        data: "plains",
        finalized: false,
    };
    villager.finalize_villager_type(BlockPos::default(), |_| "desert", |_, kind| kind);
    villager.finalize_villager_type(
        BlockPos::default(),
        |_| panic!("already finalized"),
        |_, kind| kind,
    );
    assert_eq!(villager.data, "desert");
}

#[test]
fn inventory_carrier_predicts_remainder_and_respects_pickup_cancellation() {
    use npc::*;

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Items(i32);
    impl CarrierStack for Items {
        fn count(&self) -> i32 {
            self.0
        }
        fn set_count(&mut self, count: i32) {
            self.0 = count;
        }
    }

    #[derive(Clone)]
    struct Inventory(i32);
    impl CarrierInventory<Items> for Inventory {
        fn can_add_item(&self, _: &Items) -> bool {
            self.0 < 10
        }
        fn add_item(&mut self, item: &Items) -> Items {
            let accepted = (10 - self.0).min(item.0);
            self.0 += accepted;
            Items(item.0 - accepted)
        }
        fn from_item_list(&mut self, items: Vec<Items>) {
            self.0 = items.iter().map(|item| item.0).sum();
        }
        fn store_as_item_list(&self) -> Vec<Items> {
            vec![Items(self.0)]
        }
    }
    impl InventoryCarrier for Inventory {
        type Stack = Items;
        type Inventory = Self;
        fn inventory(&self) -> &Self {
            self
        }
        fn inventory_mut(&mut self) -> &mut Self {
            self
        }
    }

    #[derive(Default)]
    struct Events {
        cancel: bool,
        predicted: i32,
        picked_up: bool,
        took: i32,
    }
    impl InventoryPickupEvents<Items> for Events {
        fn wants_to_pick_up(&mut self, _: &Items) -> bool {
            true
        }
        fn pickup_cancelled(&mut self, _: &CarriedItemEntity<Items>, remaining: i32) -> bool {
            self.predicted = remaining;
            self.cancel
        }
        fn on_item_pickup(&mut self, _: &CarriedItemEntity<Items>) {
            self.picked_up = true;
        }
        fn take(&mut self, _: &CarriedItemEntity<Items>, count: i32) {
            self.took = count;
        }
    }

    let mut carrier = Inventory(8);
    let mut item = CarriedItemEntity {
        stack: Items(5),
        discarded: false,
    };
    let mut events = Events {
        cancel: true,
        ..Events::default()
    };
    carrier.pick_up_item(&mut item, &mut events);
    assert_eq!((carrier.0, item.stack.0, events.predicted), (8, 5, 3));
    assert!(!events.picked_up);
    events.cancel = false;
    carrier.pick_up_item(&mut item, &mut events);
    assert_eq!((carrier.0, item.stack.0, events.took), (10, 3, 2));
    assert!(!item.discarded);
    carrier.read_inventory_from_tag(Some(vec![Items(0)]));
    carrier.pick_up_item(&mut item, &mut events);
    assert!(item.discarded);
    assert_eq!(carrier.write_inventory_to_tag(), [Items(3)]);
}

#[test]
fn text_display_persistence_resolves_server_text_and_refreshes_line_cache() {
    let mut display = TextDisplay::<String>::new(TextDisplayContent::default());
    let data = TextDisplayData {
        text: Some("first".into()),
        text_opacity: -5,
        shadow: true,
        alignment: TextAlign::Left,
        ..TextDisplayData::default()
    };
    assert_eq!(
        display
            .cache_display(|_, _| panic!("no render state"))
            .width,
        0
    );
    display
        .load_text_data(data.clone(), true, |text| Ok::<_, ()>(text.to_uppercase()))
        .unwrap();
    display.tick(true, 0, false);
    let split = |text: &String, width: i32| CachedInfo {
        lines: vec![CachedLine {
            contents: text.clone(),
            width,
        }],
        width,
    };
    assert_eq!(display.cache_display(split).lines[0].contents, "FIRST");
    assert_eq!(
        display.cache_display(|_, _| panic!("already cached")).width,
        200
    );
    assert_eq!(
        display.save_text_data(),
        TextDisplayData {
            text: Some("FIRST".into()),
            ..data.clone()
        }
    );

    display
        .load_text_data(data, false, |_| -> Result<String, ()> {
            panic!("client does not resolve")
        })
        .unwrap();
    display.tick(true, 1, false);
    assert_eq!(display.cache_display(split).lines[0].contents, "");
}
