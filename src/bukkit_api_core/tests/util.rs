use std::{collections::BTreeMap, io};

use super::super::{
    ChatColor, Location,
    util::{
        io::{BukkitObjectCodec, BukkitObjectInputStream, BukkitObjectOutputStream, Wrapper},
        noise::{
            JavaRandom, NoiseGenerator, PerlinNoiseGenerator, PerlinOctaveGenerator,
            SimplexNoiseGenerator, SimplexOctaveGenerator,
        },
        permissions::{DefaultPermissions, PermissionDefault},
        *,
    },
};

fn close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-13,
        "{actual:.17} != {expected:.17}"
    );
}

#[test]
fn number_conversions_match_java_cast_and_rounding() {
    use NumberConversions as N;
    assert_eq!(N::floor(-1.0), -1);
    assert_eq!(N::floor(-1.01), -2);
    assert_eq!(N::ceil(-1.01), -1);
    assert_eq!(N::ceil(1.01), 2);
    assert_eq!(N::round(-1.5), -1);
    assert_eq!(N::floor(f64::NEG_INFINITY), i32::MAX);
    assert_eq!(N::ceil(f64::INFINITY), i32::MIN);
    assert!(!N::is_finite(f64::NAN));
    assert_eq!(N::square(-3.0), 9.0);
    assert_eq!(N::parse_or_zero::<i32>(Some("bad")), 0);
}

#[test]
fn vector_geometry_matches_canvas_reference() {
    let vector = Vector::new(1.0, 2.0, 3.0);
    let axis = Vector::new(1.0, -2.0, 1.0);
    assert_eq!(vector.dot(axis), 0.0);
    assert_eq!(vector.cross(axis), Vector::new(8.0, 2.0, -4.0));
    assert_eq!(vector.angle(axis), std::f32::consts::FRAC_PI_2);
    let rotated = vector.rotate_around_axis(axis, 0.7).unwrap();
    for (actual, expected) in rotated.components().into_iter().zip([
        -1.3391639687264791,
        1.003682835566235,
        3.3465296398589492,
    ]) {
        close(actual, expected);
    }
    assert!(vector.normalize().unwrap().is_normalized());
    assert_eq!(Vector::ZERO.normalize(), None);
    assert_eq!(vector.rotate_around_axis(Vector::ZERO, 1.0), None);
    assert!(vector.is_in_aabb(Vector::ZERO, vector));
    assert!(vector.is_in_sphere(Vector::ZERO, 4.0));
    assert_eq!(vector.midpoint(Vector::ZERO), vector * 0.5);
    assert_eq!(Vector::deserialize(&vector.serialize()), vector);
    assert_eq!(Vector::deserialize(&BTreeMap::new()), Vector::ZERO);
    let negative = BlockVector::new(-0.2, 1.2, 0.0);
    assert_eq!(negative.coordinates(), [-1, 1, 0]);
    assert_eq!(negative, BlockVector::new(0.2, 1.8, 0.9));
}

#[test]
fn bounding_box_geometry_uses_half_open_volume() {
    let a = BoundingBox::from_block([0, 0, 0]);
    let b = BoundingBox::from_block([1, 0, 0]);
    assert!(a.contains(Vector::ZERO));
    assert!(!a.contains(Vector::new(1.0, 0.0, 0.0)));
    assert!(a.contains_box(a));
    assert_eq!(a.intersection(b), None);
    assert_eq!(a.union(b).volume(), 2.0);
    let expanded = a
        .expand_directional(Vector::new(1.0, 0.0, -0.5), 2.0)
        .unwrap();
    assert_eq!(expanded.min(), Vector::new(0.0, 0.0, -1.0));
    assert_eq!(expanded.max(), Vector::new(3.0, 1.0, 1.0));
    assert_eq!(expanded.intersection(b), Some(b));
    let collapsed = a.expand_uniform(Vector::new(-3.0, 0.0, 0.0)).unwrap();
    assert_eq!(collapsed.min().x, 0.5);
    assert_eq!(collapsed.max().x, 0.5);
    assert_eq!(
        BoundingBox::deserialize(&expanded.serialize()),
        Some(expanded)
    );
    let voxels = vec![a, b];
    assert!(voxels.overlaps(expanded));
    assert!(!voxels.overlaps(BoundingBox::from_block([2, 0, 0])));
}

#[test]
fn slab_trace_matches_java_axis_order_and_boundary_arithmetic() {
    let bounds = BoundingBox::from_block([0, 0, 0]);
    let east = Vector::new(1.0, 0.0, 0.0);
    let start = Vector::new(-2.0, 0.5, 0.5);
    assert!(bounds.ray_trace(start, Vector::ZERO, 3.0).is_none());
    assert!(bounds.ray_trace(start, east, 1.99).is_none());
    assert!(bounds.ray_trace(start, east, -1.0).is_none());
    let hit = bounds.ray_trace(start, east, 2.0).unwrap();
    assert_eq!(hit.hit_face, Some(BlockFace::West));
    assert_eq!(hit.hit_position, Vector::new(0.0, 0.5, 0.5));
    let hit = bounds
        .ray_trace(Vector::new(0.5, 0.5, 0.5), east, 0.1)
        .unwrap();
    assert_eq!(hit.hit_face, Some(BlockFace::East));
    assert_eq!(hit.hit_position, Vector::new(1.0, 0.5, 0.5));
    let upward = Vector::new(-0.0, 1.0, 0.0);
    let hit = bounds
        .ray_trace(Vector::new(0.0, -2.0, 0.5), upward, 2.2)
        .unwrap();
    assert_eq!(hit.hit_face, Some(BlockFace::West));
    assert!(hit.hit_position.components().into_iter().all(f64::is_nan));
    let hit = bounds
        .ray_trace(Vector::new(1.0, -2.0, 0.5), upward, 2.2)
        .unwrap();
    assert_eq!(hit.hit_face, Some(BlockFace::Down));
    assert_eq!(hit.hit_position, Vector::new(1.0, 0.0, 0.5));
}

#[test]
fn legacy_chat_codes_match_canvas() {
    assert_eq!(
        ChatColor::translate_alternate_color_codes('&', "&Ctest &X&F&a &u"),
        "§ctest §x§f§a &u"
    );
    assert_eq!(ChatColor::strip_color("§Ctest §x§F§a &u §q"), "test  &u §q");
    assert_eq!(ChatColor::by_char('C'), None);
    assert_eq!(ChatColor::last_colors("§bworld§l§n"), "§b§l§n");
    assert_eq!(
        ChatColor::last_colors("§x§1§2§3§4§5§6§ltext"),
        "§x§1§2§3§4§5§6§l"
    );
    assert_eq!(ChatColor::last_colors("§bworld§l§r"), "§r");
}

#[test]
fn paginator_matches_java_width_and_color_rules() {
    for (input, expected) in [
        ("one two three", vec!["one", "two", "three"]),
        (
            "§cHello there world",
            vec!["§cHel", "§clo", "§cthere", "§cworld"],
        ),
        ("a\nb", vec!["a", "b"]),
        ("abcd\nz", vec!["abcd", "", "z"]),
        ("abcdef gh", vec!["abcde", "f", "gh"]),
        ("§Aone two", vec!["nullo", "ne", "two"]),
        ("😀😀😀a😀", vec!["😀😀😀a😀"]),
        ("abcde😀fghij", vec!["abcde", "😀fghij"]),
        (
            "§x§1§2§3§4§5§6§lhi\nend",
            vec!["null§", "1§2§3", "§3§4§5§", "§56§lhi", "§5§l", "§5§lend"],
        ),
    ] {
        assert_eq!(
            ChatPaginator::word_wrap(Some(input), 5),
            expected,
            "{input}"
        );
    }
    assert_eq!(ChatPaginator::word_wrap(None, 5), [""]);
    let page = ChatPaginator::paginate_with_size(Some("one two three"), 7, 5, 2).unwrap();
    assert_eq!((page.page_number, page.total_pages), (2, 2));
    assert_eq!(page.lines, ["three"]);
    assert!(ChatPaginator::paginate_with_size(None, 0, 5, 2).is_none());
}

#[test]
fn noise_matches_the_seeded_canvas_generators() {
    let perlin = PerlinNoiseGenerator::new(42);
    let simplex = SimplexNoiseGenerator::new(42);
    close(perlin.noise(0.125, -0.25, 10.5), -0.07197456345688069);
    close(simplex.noise_2d(0.125, -0.25), 0.033090679869701295);
    close(simplex.noise(0.125, -0.25, 10.5), -0.28991932373860696);
    close(
        simplex.noise_4d(0.125, -0.25, 10.5, 3.75),
        -0.06903830532678756,
    );
    let mut octaves = SimplexOctaveGenerator::seeded(42, 3);
    octaves.set_scale(0.5);
    close(
        octaves.noise_4d([0.125, -0.25, 10.5, 3.75], 2.0, 0.5, true),
        -0.12774180528469245,
    );
    let perlin_octaves = PerlinOctaveGenerator::seeded(42, 1);
    close(
        perlin_octaves.noise([0.125, -0.25, 10.5], 2.0, 0.5, false),
        perlin.noise(0.125, -0.25, 10.5),
    );
    close(
        perlin.fractal([0.125, -0.25, 10.5], 1, 2.0, 0.5, true),
        perlin.noise(0.125, -0.25, 10.5),
    );
    assert_eq!(super::super::util::noise::floor(-1.0), -2);
    let mut random = JavaRandom::new(0);
    assert_eq!(random.next_long(), -4962768465676381896);
    assert_eq!(random.next_int(0), None);
}

#[test]
fn fixed_point_block_iterator_and_match_helpers() {
    let start = Vector::new(0.2, 0.2, 0.2);
    let blocks: Vec<_> = BlockIterator::new(start, Vector::new(1.0, 0.0, 0.0), 0.0, 2)
        .unwrap()
        .collect();
    assert_eq!(blocks, [[0, 0, 0], [1, 0, 0], [2, 0, 0]]);
    let diagonal: Vec<_> = BlockIterator::new(start, Vector::new(1.0, 1.0, 1.0), 0.0, 3)
        .unwrap()
        .collect();
    assert_eq!(
        diagonal,
        [
            [0, 0, 0],
            [1, 0, 0],
            [1, 0, 1],
            [1, 1, 1],
            [2, 1, 1],
            [2, 1, 2],
            [2, 2, 2]
        ]
    );
    assert!(BlockIterator::new(start, Vector::ZERO, 0.0, 0).is_none());
    let mut matches = vec!["existing"];
    StringUtil::copy_partial_matches("ali", ["Alice", "Bob", "ALICE"], &mut matches);
    assert_eq!(matches, ["existing", "Alice", "ALICE"]);
}

#[test]
fn adapters_and_transformation_values() {
    let mut collector = Vec::new();
    (|value| collector.push(value)).accept(42);
    assert_eq!(collector, [42]);
    let biome = BiomeSearchResult {
        biome: "plains",
        location: Location::default(),
    };
    let structure = StructureSearchResult {
        structure: "village",
        location: biome.location,
    };
    assert_eq!(structure.structure, "village");
    assert!(CachedServerIcon::default().is_empty());
    let state = TransformationState {
        original: 4,
        world: 5,
    };
    let mut blocks =
        |_: &(), _: [i32; 3], current: i32, state: &TransformationState<i32>| current + state.world;
    assert_eq!(blocks.transform(&(), [0; 3], 1, &state), 6);
    let mut entity = 1;
    let mut entities = |_: &(), _: [i32; 3], entity: &mut i32, spawn: bool| {
        *entity += 1;
        spawn
    };
    assert!(entities.transform(&(), [0; 3], &mut entity, true));
    assert_eq!(entity, 2);
    assert_eq!(
        EulerAngle::ZERO.with_y(1.0) + EulerAngle::new(2.0, 0.0, 3.0),
        EulerAngle::new(2.0, 1.0, 3.0)
    );
    assert_eq!(
        Transformation::default().right_rotation,
        Quaternion::IDENTITY
    );
    assert_eq!(
        Quaternion::from_axis_angle([0.0, 1.0, 0.0], 0.0),
        Quaternion::IDENTITY
    );
}

#[test]
fn stream_wrapper_round_trip_and_permission_tree() {
    struct Codec;
    impl BukkitObjectCodec for Codec {
        type Object = i32;
        fn wrap(&self, value: &i32) -> io::Result<Wrapper> {
            Ok(Wrapper::new(
                "int",
                [("value".into(), (*value).into())].into_iter().collect(),
            ))
        }
        fn unwrap(&self, value: Wrapper) -> io::Result<i32> {
            assert_eq!(value.alias, "int");
            Ok(value.values["value"].as_i64().unwrap() as i32)
        }
    }
    let mut output = BukkitObjectOutputStream::new(Vec::new());
    output.write_object(&4, &Codec).unwrap();
    output.write_object(&-9, &Codec).unwrap();
    let bytes = output.into_inner();
    let mut input = BukkitObjectInputStream::new(bytes.as_slice());
    assert_eq!(input.read_object(&Codec).unwrap(), Some(4));
    assert_eq!(input.read_object(&Codec).unwrap(), Some(-9));
    assert_eq!(input.read_object(&Codec).unwrap(), None);

    let mut permissions = DefaultPermissions::default();
    permissions.register_core_permissions();
    assert!(permissions.get("craftbukkit").unwrap().children["bukkit.command"]);
    assert!(permissions.get("bukkit.broadcast").unwrap().children["bukkit.broadcast.user"]);
    assert_eq!(
        permissions.get("BUKKIT.COMMAND.RELOAD").unwrap().default,
        PermissionDefault::Op
    );
    assert_eq!(
        permissions.get("bukkit.command.help").unwrap().default,
        PermissionDefault::True
    );
}
