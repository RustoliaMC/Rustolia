use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use crate::phys::{Aabb, Direction, Vec3};

use super::clock::*;
use super::core::{Cursor3D, CursorBoundary, FrontAndTop};
use super::gizmos::*;
use super::math::{Axis, Matrix, Matrix4, MatrixUtil};
use super::octahedral::OctahedralGroup as Group;
use super::registries::codec::{HolderCodec, RegistryCodecs};
use super::registries::*;
use super::transform::{BlockMath, TransformComponents, Transformation};

fn assert_matrix<const N: usize>(a: Matrix<N>, b: Matrix<N>, tolerance: f32) {
    for (actual, expected) in a.0.iter().flatten().zip(b.0.iter().flatten()) {
        assert!(
            (actual - expected).abs() <= tolerance,
            "{actual} != {expected}\n{a:?}\n{b:?}"
        );
    }
}

#[test]
fn octahedral_cayley_table_and_front_and_top() {
    let permutations: BTreeSet<_> = Group::ALL
        .into_iter()
        .map(|g| Direction::ALL.map(|d| g.rotate(d)))
        .collect();
    assert_eq!(permutations.len(), 48);
    assert_eq!(
        Group::BLOCK_ROT_Y_90.rotate(Direction::North),
        Direction::East
    );
    assert_eq!(Group::ROT_120_NNN.rotate_vector([1, 2, 3]), [2, 3, 1]);
    for a in Group::ALL {
        assert_eq!(Group::from_name(a.serialized_name()), Some(a));
        assert_eq!(a.compose(a.inverse()), Group::IDENTITY);
        assert_eq!(a.inverse().compose(a), Group::IDENTITY);
        for facing in FrontAndTop::ALL {
            let front = a.rotate(facing.front());
            let top = a.rotate(facing.top());
            let result = a.rotate_front_and_top(facing);
            if front.axis() == crate::phys::Axis::Y || top == Direction::Up {
                let result = result.unwrap();
                assert_eq!((result.front(), result.top()), (front, top));
                assert_eq!(a.inverse().rotate_front_and_top(result), Some(facing));
            } else {
                assert!(result.is_none());
            }
        }
        for b in Group::ALL {
            assert_matrix(
                a.compose(b).transformation(),
                a.transformation() * b.transformation(),
                0.,
            );
            for direction in Direction::ALL {
                assert_eq!(
                    a.compose(b).rotate(direction),
                    a.rotate(b.rotate(direction))
                );
            }
            for c in Group::ALL {
                assert_eq!(a.compose(b).compose(c), a.compose(b.compose(c)));
            }
        }
    }
}

#[test]
fn transformation_svd_and_polar_round_trip() {
    for scale in [[2.0, 3.0, 4.0], [2.0, 3.0, -4.0], [0., 0., 0.]] {
        let source = Transformation::from_components(TransformComponents {
            translation: [1., 2., 3.],
            left_rotation: Axis::of([1., 3., 5.]).rotation(0.8),
            scale,
            right_rotation: Axis::of([4., 1., -2.]).rotation(1.2),
        });
        let matrix = source.matrix();
        let decomposed = Transformation::from_matrix(matrix.mul_component_wise(3.));
        let reconstructed = Transformation::from_components(*decomposed.components());
        assert_matrix(reconstructed.matrix(), matrix, 0.002);
        let (rotation, stretch) = MatrixUtil::polar_decompose(matrix.linear());
        assert_matrix(rotation * stretch, matrix.linear(), 0.002);
        assert_matrix(stretch, stretch.transpose(), 1e-5);
        if scale.into_iter().all(|value| value != 0.) {
            assert_matrix(
                source.compose(&source.inverse().unwrap()).matrix(),
                Matrix4::IDENTITY,
                2e-6,
            );
        }
    }
    let rank_deficient = Matrix([
        [-0.21392575, 0.4636305, 1.6055242],
        [-0.45375726, 0.6281909, -1.3419329],
        [-1.3662406, 2.260093, 0.8863612],
    ]);
    let (orthogonal, stretch) = MatrixUtil::polar_decompose(rank_deficient);
    assert_matrix(orthogonal * stretch, rank_deficient, 1e-6);
    assert_matrix(orthogonal.transpose() * orthogonal, Matrix::IDENTITY, 1e-6);
    assert_matrix(stretch, stretch.transpose(), 0.0);
    let halfway = Transformation::identity().slerp(
        &Transformation::from_components(TransformComponents {
            translation: [2., 4., 6.],
            left_rotation: Axis::YP.rotation_degrees(90.),
            ..Default::default()
        }),
        0.5,
    );
    assert_eq!(halfway.translation(), [1., 2., 3.]);
    let normal = halfway.matrix().transform_direction([0., 0., 1.]);
    assert!((normal[0] - 0.5_f32.sqrt()).abs() < 1e-6);
    let value = serde_json::json!([1, 0, 0, 2, 0, 1, 0, 3, 0, 0, 1, 4, 0, 0, 0, 1]);
    assert_eq!(
        Transformation::decode_extended(value)
            .unwrap()
            .translation(),
        [2., 3., 4.]
    );
}

#[test]
fn givens_svd_matches_canvas_java() {
    // Generated with Canvas MatrixUtil.svdDecompose and JOML 1.10.9.
    let fixtures = [
        (
            Matrix([
                [1.5, -2.0, 0.25, 7.0],
                [3.0, 0.75, -1.5, -5.0],
                [-2.0, 1.25, 2.5, 4.0],
                [0.0, 0.0, 0.0, 2.0],
            ]),
            [
                0x40600000, 0xc0200000, 0x40000000, 0x3e7ca7af, 0xbe9d7616, 0x3eca3d1f, 0x3f546bcb,
                0x3f38370a, 0x3f95c91d, 0x401769ed, 0x3e0c6cf1, 0x3ee74b79, 0xbd066685, 0x3f6184c8,
            ],
        ),
        (
            Matrix([
                [-0.21392575, 0.4636305, 1.6055242, 1.0],
                [-0.45375726, 0.6281909, -1.3419329, 2.0],
                [-1.3662406, 2.260093, 0.8863612, 3.0],
                [0.0, 0.0, 0.0, 1.0],
            ]),
            [
                0x3f800000, 0x40000000, 0x40400000, 0xbed4b212, 0xbf2c4f92, 0x3e657382, 0xbf11c163,
                0x3254fa80, 0x3fbd480e, 0x40000002, 0xbe70bdca, 0xbdb270a7, 0xbe85d36f, 0x3f6e9e63,
            ],
        ),
    ];
    for (matrix, expected) in fixtures {
        let (translation, left, scale, right) = MatrixUtil::svd_decompose(matrix);
        let actual: Vec<_> = translation
            .into_iter()
            .chain(left.0)
            .chain(scale)
            .chain(right.0)
            .map(f32::to_bits)
            .collect();
        assert_eq!(actual, expected);
    }
}

#[test]
fn block_math_and_cursor_boundaries() {
    for face in Direction::ALL {
        let local = BlockMath::local_to_global(face);
        let expected = face.step().map(|step| step as f32);
        let actual = local.matrix().transform_direction([0., 0., 1.]);
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 1e-6)
        );
        assert_matrix(
            BlockMath::global_to_local(face).compose(&local).matrix(),
            Matrix4::IDENTITY,
            1e-6,
        );
        let action =
            Transformation::from_matrix(Matrix4::from_linear(Group::ROT_90_Z_POS.transformation()));
        let local_action = BlockMath::get_face_transformation(&action, face);
        let to = Group::ROT_90_Z_POS.rotate(face);
        assert_matrix(
            BlockMath::local_to_global(to)
                .compose(&local_action)
                .matrix(),
            action.compose(&local).matrix(),
            1e-6,
        );
        assert_matrix(
            BlockMath::block_corner_to_center(&BlockMath::block_center_to_corner(&action)).matrix(),
            action.matrix(),
            1e-6,
        );
    }
    let items: Vec<_> = Cursor3D::new([-1, -1, -1], [1, 1, 1]).collect();
    let mut counts = [0; 4];
    for &(_, boundary) in &items {
        counts[boundary as usize] += 1;
    }
    assert_eq!(counts, [1, 6, 12, 8]);
    assert_eq!(items[0], ([-1, -1, -1], CursorBoundary::Corner));
    assert_eq!(items[1].0, [0, -1, -1]);
    assert_eq!(items[13], ([0, 0, 0], CursorBoundary::Inside));
    assert_eq!(
        Cursor3D::new([0, 0, 0], [0, 0, 0]).next(),
        Some(([0, 0, 0], CursorBoundary::Corner))
    );
}

#[test]
fn id_mapper_and_defaulted_registry() {
    let mut mapper = IdMapper::new();
    let first = Arc::new(String::from("a"));
    let second = Arc::new(String::from("a"));
    mapper.add_mapping(first.clone(), 5);
    assert_eq!(mapper.get_id(&second), -1);
    assert_eq!(mapper.add(second.clone()), 6);
    mapper.add_mapping(first.clone(), 1);
    assert_eq!(mapper.get_id(&first), 1);
    assert_eq!(mapper.len(), 2);
    assert_eq!(mapper.iter().count(), 3);
    assert!(Arc::ptr_eq(mapper.by_id(5).unwrap(), &first));
    assert!(!mapper.contains(0));

    let mut defaulted =
        DefaultedMappedRegistry::new("fallback", "minecraft:test", Lifecycle::Stable);
    defaulted
        .register("minecraft:other", 5, RegistrationInfo::BUILT_IN)
        .unwrap();
    assert!(defaulted.freeze().is_err());
    let forward = defaulted
        .create_registration_lookup()
        .unwrap()
        .get_or_throw("minecraft:fallback")
        .unwrap();
    assert!(!forward.is_bound());
    let fallback = defaulted
        .register("minecraft:fallback", 9, RegistrationInfo::BUILT_IN)
        .unwrap();
    assert!(forward.same_holder(&fallback));
    defaulted.freeze().unwrap();
    assert_eq!(**defaulted.by_id(-1).unwrap(), 9);
    assert_eq!(defaulted.get_id(None), 1);
    assert_eq!(defaulted.get_key(&Arc::new(5)), "minecraft:fallback");
    assert!(defaulted.get_optional(Some("minecraft:missing")).is_none());
    assert!(defaulted.any().unwrap().same_holder(&fallback));
}

#[test]
fn registry_builder_patch_bootstrap_and_codecs() {
    let context = LookupProvider::default();
    let mut base = RegistrySetBuilder::new();
    base.add("minecraft:example", |ctx| {
        let forward = ctx
            .lookup("minecraft:example")?
            .get_or_throw("minecraft:forward")?;
        assert!(!forward.is_bound());
        let bound = ctx.register("minecraft:forward", 4)?;
        assert!(bound.same_holder(&forward));
        assert!(!bound.is_bound());
        ctx.register("minecraft:replaced", 6)?;
        Ok(())
    });
    let base = base.build(&context).unwrap();
    assert_eq!(
        **base
            .get_or_throw("minecraft:example", "minecraft:forward")
            .unwrap()
            .value()
            .unwrap(),
        4
    );
    let mut patch = RegistrySetBuilder::new();
    patch.add("minecraft:example", |ctx| {
        ctx.lookup("minecraft:example")?
            .get_or_throw("minecraft:forward")?;
        ctx.register("minecraft:replaced", 8)?;
        Ok(())
    });
    let mut cloners = ClonerFactory::default();
    cloners.add_codec(
        "minecraft:example",
        Cloner::new(
            |value, source| {
                assert!(source.lookup("minecraft:example").is_some());
                Ok(serde_json::json!(value))
            },
            |value, target| {
                assert!(target.lookup("minecraft:example").is_some());
                Ok(value.as_i64().unwrap() as i32)
            },
        ),
    );
    let patched = patch.build_patch(&context, &base, &cloners).unwrap();
    assert!(
        patched
            .patches
            .get("minecraft:example", "minecraft:forward")
            .is_none()
    );
    let factory = RegistryCodecs::holder("minecraft:example");
    let input = serde_json::json!("replaced");
    let holder = factory.decode(&input, Some(&patched.full)).unwrap();
    assert!(!holder.is_bound());
    assert_eq!(**holder.value().unwrap(), 8);
    assert_eq!(
        factory.encode(&holder, Some(&patched.full)).unwrap(),
        serde_json::json!("minecraft:replaced")
    );
    assert!(factory.encode(&holder, Some(&base)).is_err());
    let inherited = patched
        .full
        .get_or_throw("minecraft:example", "minecraft:forward")
        .unwrap();
    assert_eq!(**inherited.value().unwrap(), 4);
    assert!(
        !inherited.same_holder(
            &base
                .get_or_throw("minecraft:example", "minecraft:forward")
                .unwrap()
        )
    );

    let mut missing = RegistrySetBuilder::<i32>::new();
    missing.add("minecraft:test", |ctx| {
        ctx.lookup("minecraft:test")?
            .get_or_throw("minecraft:absent")?;
        Ok(())
    });
    assert!(missing.build(&LookupProvider::default()).is_err());
}

#[derive(Default)]
struct Primitives {
    lines: Vec<(Vec3, Vec3, u32, f32)>,
    points: Vec<(Vec3, u32, f32)>,
    fans: Vec<Vec<Vec3>>,
    quads: Vec<[Vec3; 4]>,
    text: Vec<(String, TextStyle)>,
}

impl GizmoPrimitives for Primitives {
    fn add_point(&mut self, pos: Vec3, color: u32, size: f32) {
        self.points.push((pos, color, size));
    }
    fn add_line(&mut self, start: Vec3, end: Vec3, color: u32, width: f32) {
        self.lines.push((start, end, color, width));
    }
    fn add_triangle_fan(&mut self, points: &[Vec3], _: u32) {
        self.fans.push(points.to_vec());
    }
    fn add_quad(&mut self, corners: [Vec3; 4], _: u32) {
        self.quads.push(corners);
    }
    fn add_text(&mut self, _: Vec3, text: &str, style: TextStyle) {
        self.text.push((text.into(), style));
    }
}

#[test]
fn all_gizmos_emit_and_collector_scopes_restore() {
    let collector = Rc::new(SimpleGizmoCollector::default());
    let _scope = Gizmos::with_collector(collector.clone());
    {
        let _scope = Gizmos::with_collector(Rc::new(NoopCollector));
        Gizmos::point(Vec3::ZERO, u32::MAX, 1.);
    }
    let style = GizmoStyle::stroke_and_fill(u32::MAX, 2.0, 0xff00_00ff);
    Gizmos::line(Vec3::ZERO, Vec3::X_AXIS, u32::MAX);
    Gizmos::arrow(Vec3::ZERO, Vec3::Z_AXIS, u32::MAX);
    Gizmos::point(Vec3::Y_AXIS, u32::MAX, 2.);
    Gizmos::circle(Vec3::ZERO, 1., style);
    Gizmos::face_rect(Vec3::ZERO, Vec3::splat(1.), Direction::West, style);
    Gizmos::colored_cuboid(Aabb::from_block([0; 3]), style, true);
    Gizmos::billboard_text("clock", Vec3::ZERO, TextStyle::white_and_centered())
        .set_always_on_top()
        .persist_at(100, 20)
        .fade_out();

    let instances = collector.drain_at(110);
    assert_eq!(instances.len(), 7);
    let mut sink = Primitives::default();
    for instance in &instances {
        instance
            .gizmo()
            .emit(&mut sink, instance.alpha_multiplier(110));
    }
    assert_eq!(sink.lines.len(), 1 + 5 + 20 + 4 + 12);
    assert_eq!(sink.points.len(), 1);
    assert_eq!(sink.fans[0].len(), 21);
    assert_eq!(sink.fans[0][0], sink.fans[0][20]);
    assert_eq!(sink.quads.len(), 7);
    assert_eq!(sink.text[0].1.color, 0x7fff_ffff);
    assert!(instances[6].is_always_on_top());
    collector.add_temporary_gizmos([instances[0].clone()]);
    assert_eq!(collector.drain_at(121).len(), 2);
    assert!(collector.drain_at(122).is_empty());
}

#[derive(Default)]
struct TestHost {
    updates: Vec<ClockNetworkState>,
    invalidations: usize,
}

impl ClockHost for TestHost {
    fn advance_time(&self) -> bool {
        true
    }
    fn game_time(&self) -> i64 {
        55
    }
    fn broadcast_clock_update(
        &mut self,
        game_time: i64,
        clock: &str,
        state: &dyn Fn(Option<PlayerClock<'_>>) -> ClockNetworkState,
    ) {
        assert_eq!(game_time, 55);
        assert_eq!(clock, WorldClocks::OVERWORLD);
        self.updates.push(state(None));
    }
    fn invalidate_environment_tick_cache(&mut self) {
        self.invalidations += 1;
    }
}

#[test]
fn clocks_pack_tick_sync_and_schedule() {
    let mut registry = MappedRegistry::new(Registries::WORLD_CLOCK, Lifecycle::Stable);
    WorldClocks::bootstrap(&mut registry).unwrap();
    let overworld = registry.get(WorldClocks::OVERWORLD).unwrap();
    let mut bytes = Vec::new();
    WorldClock::write_stream(&overworld, &registry, &mut bytes).unwrap();
    assert_eq!(bytes, [0]);
    assert!(
        WorldClock::read_stream(&mut bytes.as_slice(), &registry)
            .unwrap()
            .same_holder(&overworld)
    );
    let packed = PackedClockStates::decode(
        serde_json::json!({
            "overworld": {"total_ticks":999,"partial_tick":0.25,"rate":0.5}
        }),
        &registry,
    )
    .unwrap();
    let mut manager = ServerClockManager::vanilla(packed).unwrap();
    manager.tick(false);
    assert!(!manager.is_dirty());
    manager.tick(true);
    assert_eq!(
        manager
            .instance(WorldClocks::OVERWORLD)
            .unwrap()
            .partial_tick(),
        0.75
    );
    manager.tick(true);
    let clock = manager.instance(WorldClocks::OVERWORLD).unwrap();
    assert_eq!(clock.total_ticks(), 1000);
    assert_eq!(clock.partial_tick(), 0.25);
    assert!(
        manager
            .is_at_time_marker(WorldClocks::OVERWORLD, ClockTimeMarkers::DAY)
            .unwrap()
    );
    let mut host = TestHost::default();
    assert_eq!(
        manager
            .move_to_time_marker(WorldClocks::OVERWORLD, ClockTimeMarkers::DAY, &mut host)
            .unwrap(),
        MoveResult::NotMoved
    );
    let next = manager
        .resolve_timer_move(WorldClocks::OVERWORLD, ClockTimeMarkers::DAY)
        .unwrap()
        .unwrap();
    assert_eq!(next.target_time, 25000);
    assert_eq!(
        manager
            .move_to_time_marker(WorldClocks::OVERWORLD, ClockTimeMarkers::NIGHT, &mut host)
            .unwrap(),
        MoveResult::Moved
    );
    manager
        .set_paused(WorldClocks::OVERWORLD, true, &mut host)
        .unwrap();
    assert_eq!(host.invalidations, 3);
    assert_eq!(host.updates[2].rate, 0.);
    let sync = manager.create_full_sync(
        55,
        true,
        Some(PlayerClock {
            default_clock: WorldClocks::OVERWORLD,
            player_time: -1,
            relative_time: false,
        }),
    );
    let wire = sync.updates[WorldClocks::OVERWORLD];
    bytes.clear();
    wire.write_stream(&mut bytes);
    assert_eq!(bytes.len(), 18);
    assert_eq!(
        &bytes[..10],
        &[255, 255, 255, 255, 255, 255, 255, 255, 255, 1]
    );
    assert_eq!(
        ClockNetworkState::read_stream(&mut bytes.as_slice()).unwrap(),
        wire
    );
    bytes.clear();
    sync.write_stream(&mut bytes, &registry).unwrap();
    assert_eq!(
        ClockSync::read_stream(&mut bytes.as_slice(), &registry).unwrap(),
        sync
    );
    let packed = manager.pack_state();
    let nbt = packed.encode_nbt(&registry).unwrap();
    assert_eq!(
        PackedClockStates::decode_nbt(&nbt, &registry).unwrap(),
        packed
    );
    let json = packed.encode(&registry).unwrap();
    assert_eq!(
        json[WorldClocks::THE_END],
        serde_json::json!({"total_ticks":2})
    );
    assert_eq!(PackedClockStates::decode(json, &registry).unwrap(), packed);
    assert!(
        PackedClockStates::decode(
            serde_json::json!({"overworld":{"total_ticks":1,"rate":0.}}),
            &registry
        )
        .is_err()
    );
    assert_eq!(
        manager
            .command_time_markers(WorldClocks::OVERWORLD)
            .unwrap()
            .count(),
        4
    );
    assert_eq!(
        ClockTimeMarkers::overworld_day()
            .find(|(key, _)| *key == ClockTimeMarkers::DAY)
            .unwrap()
            .1
            .repetition_count(25000),
        2
    );
}
