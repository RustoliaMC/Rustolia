use super::animation::{BinaryAnimator, CubicBezier, EasingType, Keyframe};
use super::collections::*;
use super::filesystem as files;
use super::graph;
use super::hash_ops::{HashError, HashOps, Value, crc32c};
use super::io::*;
use super::math::*;
use super::support::*;
use super::text::{JsonValue, StrictJsonParser, string_util};
use super::thread::*;
use super::time::*;
use super::worldupdate::{DataFixKind, UpgradeStatus, UpgradeStatusTranslator};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

struct TestDirectory(PathBuf);
impl TestDirectory {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "util-core-tests-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for TestDirectory {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn hash_ops_matches_canvas_guava() {
    let key = Value::String("z😀".to_owned());
    let scalar = Value::Int(-42);
    let list = Value::List(vec![Value::Boolean(true), Value::Byte(-1), Value::Empty]);
    let map = Value::Map(vec![
        (key.clone(), scalar.clone()),
        (Value::String("a".to_owned()), list.clone()),
    ]);
    let fixtures = [
        (key, [0x0a, 0x69, 0xe8, 0xed]),
        (scalar, [0x49, 0x14, 0xa9, 0xcb]),
        (list, [0xc5, 0x8a, 0xec, 0x1b]),
        (map.clone(), [0xa3, 0x1b, 0x9e, 0x4d]),
        (Value::Ints(vec![0, -1, i32::MAX]), [0xa7, 0x6e, 0x22, 0xc3]),
        (
            Value::Float(f32::from_bits(0x7fc00001)),
            [0x90, 0x5c, 0x2d, 0x06],
        ),
    ];
    assert_eq!(crc32c(b"123456789").as_bytes(), [0x83, 0x92, 0x06, 0xe3]);
    for (value, bytes) in fixtures {
        assert_eq!(HashOps::hash(&value).unwrap().as_bytes(), bytes);
    }
    let Value::Map(mut entries) = map.clone() else {
        unreachable!()
    };
    entries.reverse();
    assert_eq!(HashOps::hash(&map), HashOps::hash(&Value::Map(entries)));
    assert_eq!(
        HashOps::hash(&Value::Utf16(vec![0xd83d, 0xde00])),
        HashOps::hash(&Value::String("😀".to_owned()))
    );
}

#[test]
fn hash_ops_limits_depth_and_checks_prefix() {
    let mut value = Value::Empty;
    for _ in 0..HashOps::MAX_DEPTH {
        value = Value::List(vec![value]);
    }
    assert!(HashOps::hash(&value).is_ok());
    assert_eq!(
        HashOps::hash(&Value::List(vec![value])),
        Err(HashError::DepthLimit)
    );
    let prefix = HashOps::list([]);
    assert_eq!(
        HashOps::merge_list(prefix, []),
        Err(HashError::NonEmptyPrefix)
    );
    assert_eq!(HashOps::merge_list(HashOps::empty(), []), Ok(prefix));
}

#[test]
fn histogram_tie_and_canvas_rectangle() {
    assert_eq!(max_histogram_rectangle(&[]), (0..0, 0));
    assert_eq!(max_histogram_rectangle(&[2, 1]), (0..1, 2));
    assert_eq!(max_histogram_rectangle(&[2, 1, 5, 6, 2, 3]), (2..4, 5));
    assert_eq!(
        get_largest_rectangle_around([0; 3], Axis::X, 2, Axis::Y, 2, |p| p[0].abs() + p[1].abs()
            <= 2),
        FoundRectangle {
            min_corner: [-1, -1, 0],
            axis1_size: 3,
            axis2_size: 3
        }
    );
    let single = get_largest_rectangle_around([7, 8, 9], Axis::Z, 3, Axis::X, 3, |_| false);
    assert_eq!(
        single,
        FoundRectangle {
            min_corner: [7, 8, 9],
            axis1_size: 1,
            axis2_size: 1
        }
    );
    let packed = pack_difference_in_position([1, 2, 3], [4, 0, 8], [10, 20, 30]).unwrap();
    assert_eq!(
        unpack_difference_in_position([1, 2, 3], packed, [10, 20, 30]),
        Some([4, 0, 8])
    );
    assert!(pack_difference_in_position([0; 3], [128, 0, 0], [127; 3]).is_none());
}

#[test]
fn canvas_lcg_lighting_angles_and_smoothing() {
    assert_eq!(lcg_next(-42, 1234), 5462942554127671280);
    assert_eq!(lcg_next(0, i64::MIN), i64::MIN);
    let center = light_coords::pack(3, 12);
    assert_eq!(center, 12582960);
    assert_eq!(
        light_coords::smooth_blend(0, 64, light_coords::pack(5, 4), center),
        10485820
    );
    assert_eq!(Brightness::unpack(center), Brightness { block: 3, sky: 12 });
    assert_eq!(Brightness::FULL_BRIGHT.pack(), light_coords::FULL_BRIGHT);
    let angle = SegmentedAnglePrecision::new(8).unwrap();
    assert_eq!(angle.from_degrees(-0.703125), 0);
    assert_eq!(angle.from_degrees(270.0), 192);
    assert_eq!(angle.to_degrees(128), -180.0);
    assert_eq!(angle.from_direction(Some(3)), 192);
    assert!(angle.is_same_axis(0, 128));
    assert!(SegmentedAnglePrecision::new(31).is_none());
    let mut smooth = SmoothDouble::default();
    assert_eq!(
        [
            smooth.get_new_delta_value(1.0, 0.5),
            smooth.get_new_delta_value(2.0, 0.25),
            smooth.get_new_delta_value(-3.0, 1.0)
        ],
        [0.25, 0.40625, 0.484375]
    );
    smooth.reset();
    assert_eq!(smooth.get_new_delta_value(1.0, 0.5), 0.25);
}

#[test]
fn every_named_easing_matches_canvas_float_bits() {
    let fixture = [
        "00000000 00000000 80000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 80000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 80000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000",
        "00000000 3e0c49ba bcccb853 3d41c780 3c1a7c00 3b288423 3aec60c1 3b256bd1 3c99c171 39b8b196 384a6c9e 3cbcdb00 bd778827 3ae49300 3c9cc153 3c288423 bb21d50c 3b55c851 3d19c171 3b38b196 3a4a6c9f 3d3ac2b0 3f07e7e4 3e1158dd 3f01550b 3eb6eb58 3fafb2a4 3f1cf4b2 3e82ada2 3ee400dc 3f057499 3e5a9bcf",
        "00000000 3f000000 bdb39ac0 3e700000 3e0930a4 3e000000 bc7ffff6 3d000000 3e800000 3d800000 3d000000 3e95f61a 3f000000 3f000000 3f000000 3f000000 3f000000 3f000000 3f000000 3f000000 3f000000 3f000000 3f8b39ac 3f440000 3f5db3d7 3f600000 3f820000 3f780000 3f400000 3f700000 3f780000 3f3504f3",
        "00000000 3f5ced91 3ef03032 3f5ba9c8 3efd55e8 3f248a52 bebeca90 3ec6169a 3f3ea92e 3f0dff90 3ef516cc 3f4952e9 3f87bc41 3f7f8db5 3f7b19f5 3f7d5def 3f8050eb 3f7f2a38 3f7663e9 3f7f474e 3f7fcd65 3f745285 3f8332e1 3f73e387 3f7d9610 3f7f577c 3f7f89d0 3f7f5a94 3f7b31f4 3f7fe8ea 3f7ffcd6 3f7a17d0",
    ];
    assert_eq!(EasingType::SIMPLE.len(), 32);
    for (x, row) in [0.0, 0.137, 0.5, 0.863].into_iter().zip(fixture) {
        for (&curve, expected) in EasingType::SIMPLE.iter().zip(row.split_whitespace()) {
            assert_eq!(
                curve.apply(x).to_bits(),
                u32::from_str_radix(expected, 16).unwrap(),
                "{curve:?} at {x}"
            );
            assert_eq!(EasingType::from_name(curve.name().unwrap()), Some(curve));
        }
    }
    for curve in EasingType::SIMPLE.iter().skip(1) {
        assert_eq!(curve.apply(1.0), 1.0, "{curve:?}");
    }
    let curve = CubicBezier::checked(0.42, 0.0, 0.58, 1.0).unwrap();
    assert_eq!(curve.apply(0.137).to_bits(), 0x3d19c36a);
    assert!(CubicBezier::checked(1.01, 0.0, 0.58, 1.0).is_none());
}

#[test]
fn binary_animation_interpolates_ticks() {
    let mut animator = BinaryAnimator::with_easing(2, EasingType::InQuad);
    animator.tick(true);
    assert_eq!(animator.factor(0.5), 0.0625);
    animator.tick(true);
    animator.tick(true);
    assert_eq!(animator.factor(0.5), 1.0);
    animator.tick(false);
    assert_eq!(animator.factor(0.5), 0.5625);
    assert_eq!(Keyframe::checked(0, "first").unwrap().value, "first");
    assert!(Keyframe::checked(-1, "invalid").is_none());
}

#[test]
fn id_map_strategies_match_canvas() {
    for (strategy, expected) in [
        (OutOfBoundsStrategy::Zero, [0, 0]),
        (OutOfBoundsStrategy::Wrap, [2, 1]),
        (OutOfBoundsStrategy::Clamp, [0, 2]),
    ] {
        let map = ByIdMap::continuous(vec![2, 0, 1], |x| *x, strategy).unwrap();
        assert_eq!([*map.get(-1), *map.get(4)], expected);
        assert_eq!(*map.get(1), 1);
    }
    assert!(matches!(
        ByIdMap::continuous(vec![0, 0], |x| *x, OutOfBoundsStrategy::Zero),
        Err(IdMapError::Duplicate(0))
    ));
    assert!(matches!(
        ByIdMap::continuous(vec![0, 2], |x| *x, OutOfBoundsStrategy::Zero),
        Err(IdMapError::NonContinuous(2))
    ));
    let map = ByIdMap::sparse(vec![-7, 13], |x| *x, 0).unwrap();
    assert_eq!(*map.get(i32::MIN), 0);
    assert_eq!(*map.get(-7), -7);
}

#[test]
fn identity_map_resizes_and_reuses_lowest_free_id() {
    let mut map = CrudeIncrementalIntIdentityHashBiMap::new(0).unwrap();
    let a = Arc::new("a");
    let b = Arc::new("a");
    map.add_mapping(Arc::clone(&a), 20).unwrap();
    assert_eq!(map.add(Arc::clone(&b)).unwrap(), 0);
    assert_eq!(map.get_id(&a), Some(20));
    assert_eq!(map.get_id(&b), Some(0));
    assert!(map.get_id(&Arc::new("a")).is_none());
    for i in 1..20 {
        assert_eq!(map.add(Arc::new("extra")).unwrap(), i);
    }
    assert_eq!(map.add(Arc::new("extra")).unwrap(), 21);
    assert!(map.add_mapping(Arc::new("too far"), usize::MAX).is_err());
    assert_eq!(map.iter().count(), 22);
    let mut copy = map.clone();
    copy.clear();
    assert_eq!(copy.add(Arc::clone(&b)).unwrap(), 0);
    assert_eq!(map.len(), 22);
}

#[test]
fn deque_wrap_and_reversed_view_are_index_safe() {
    let mut deque = ArrayListDeque::with_capacity(2);
    deque.push_back(1);
    deque.push_back(2);
    assert_eq!(deque.pop_front(), Some(1));
    deque.push_back(3);
    deque.push_front(0);
    assert_eq!(deque.capacity(), 3);
    assert_eq!(deque.insert(8, 5), Err(5));
    assert_eq!(deque.get(100), None);
    let mut reverse = deque.reversed();
    assert_eq!(reverse.front(), Some(&3));
    assert_eq!(reverse.set(1, 5), Ok(2));
    assert_eq!(reverse.set(9, 6), Err(6));
    assert_eq!(reverse.insert(3, 7), Ok(()));
    assert!(reverse.remove_first_occurrence(&3));
    assert_eq!(reverse.iter().copied().collect::<Vec<_>>(), [5, 0, 7]);
    assert_eq!(deque.iter().copied().collect::<Vec<_>>(), [7, 0, 5]);
}

#[test]
fn sorted_set_and_static_cache_check_bounds() {
    let mut set = SortedArraySet::with_comparator(0, |a: &(i32, &str), b| a.0.cmp(&b.0));
    assert_eq!(set.last(), None);
    assert!(set.add((3, "old")));
    assert!(set.add((1, "one")));
    assert_eq!(set.add_or_get((3, "new")).1, "old");
    assert_eq!(set.replace((3, "new")), Some((3, "old")));
    assert!(set.remove_if(|value| value.0 == 1));
    assert_eq!(set.first(), Some(&(3, "new")));
    let cache = StaticCache2D::create(4, -1, 1, |x, z| x * 10 + z).unwrap();
    assert_eq!(
        cache.iter().copied().collect::<Vec<_>>(),
        [28, 29, 30, 38, 39, 40, 48, 49, 50]
    );
    assert_eq!(cache.get(i32::MIN, 0), None);
    assert_eq!(
        cache.map(|&value, x, z| value + x - z).get(4, -1),
        Some(&44)
    );
    assert!(StaticCache2D::create(i32::MAX, 0, 1, |_, _| ()).is_none());
}

#[test]
fn priority_iteration_and_caches() {
    let mut priority = SequencedPriorityIterator::default();
    for (value, level) in [('c', 0), ('a', 2), ('b', 2), ('d', -4)] {
        priority.add(value, level);
    }
    assert_eq!(priority.collect::<Vec<_>>(), ['a', 'b', 'c', 'd']);
    let mut calls = 0;
    let mut cache = SingleKeyCache::new(|key: &i32| {
        calls += 1;
        key * 2
    });
    assert_eq!(*cache.get_value(2), 4);
    assert_eq!(*cache.get_value(2), 4);
    assert_eq!(*cache.get_value(3), 6);
    assert_eq!(*cache.get_value(2), 4);
    assert_eq!(calls, 3);
    let mut cache = EncoderCache::new(2);
    assert_eq!(cache.encode("a", |_| vec![1]), [1]);
    let mut result = cache.encode("a", |_| unreachable!());
    result.push(9);
    assert_eq!(cache.encode("a", |_| unreachable!()), [1]);
}

#[test]
fn graph_matches_canvas_order_and_detects_deep_cycles() {
    let edges = HashMap::from([("a", vec!["b"]), ("b", vec!["c"])]);
    let mut order = Vec::new();
    assert!(!graph::depth_first_search(
        &edges,
        &mut HashSet::new(),
        &mut HashSet::new(),
        |&node| order.push(node),
        &"a"
    ));
    assert_eq!(order, ["c", "b", "a"]);
    let cyclic: HashMap<_, _> = (0..10000).map(|i| (i, vec![(i + 1) % 10000])).collect();
    assert!(graph::depth_first_search(
        &cyclic,
        &mut HashSet::new(),
        &mut HashSet::new(),
        |_| panic!(),
        &0
    ));
}

#[test]
fn dependency_sorter_prefers_required_edges_like_canvas() {
    struct Entry {
        required: Vec<&'static str>,
        optional: Vec<&'static str>,
    }
    impl graph::DependencyEntry<&'static str> for Entry {
        fn required_dependencies(&self) -> impl IntoIterator<Item = &'static str> {
            self.required.iter().copied()
        }
        fn optional_dependencies(&self) -> impl IntoIterator<Item = &'static str> {
            self.optional.iter().copied()
        }
    }
    let mut sorter = graph::DependencySorter::default();
    sorter.add_entry(
        "a",
        Entry {
            required: vec!["b", "missing"],
            optional: vec![],
        },
    );
    sorter.add_entry(
        "b",
        Entry {
            required: vec![],
            optional: vec!["a", "b"],
        },
    );
    let mut order = Vec::new();
    sorter.order_by_dependencies(|&key, _| order.push(key));
    assert_eq!(order, ["b", "a"]);
}

const PNG_HEADER: [u8; 26] =
    *b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR\x00\x00\x00\x02\x00\x00\x00\x03\x08\x06";

#[test]
fn png_follows_canvas_stream_and_buffer_checks() {
    assert_eq!(
        PngInfo::from_bytes(&PNG_HEADER).unwrap(),
        PngInfo {
            width: 2,
            height: 3,
            bit_depth: 8,
            color_type: 6
        }
    );
    for end in 0..PNG_HEADER.len() {
        assert_eq!(
            PngInfo::from_bytes(&PNG_HEADER[..end]).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
    }
    assert!(PngInfo::validate_header(&PNG_HEADER).is_err());
    let mut header = [0; 33];
    header[..26].copy_from_slice(&PNG_HEADER);
    assert!(PngInfo::validate_header(&header).is_ok());
    for index in [1, 11, 15, 24, 25] {
        let mut corrupted = header;
        corrupted[index] = 255;
        assert!(PngInfo::validate_header(&corrupted).is_err(), "{index}");
    }
    header[16..20].copy_from_slice(&i32::MAX.to_be_bytes());
    header[24] = 16;
    assert!(PngInfo::validate_header(&header).is_err());
}

#[test]
fn buffered_input_data_output_and_csv() {
    let mut input = FastBufferedInputStream::with_capacity(4, &b"abcdefg"[..]);
    let mut ch = [0];
    input.read_exact(&mut ch).unwrap();
    assert_eq!(ch, [b'a']);
    assert_eq!(input.skip(90).unwrap(), 3);
    assert_eq!(input.skip(1).unwrap(), 1);
    let mut rest = Vec::new();
    input.read_to_end(&mut rest).unwrap();
    assert_eq!(rest, b"fg");
    let mut data = DelegateDataOutput::new(Vec::new());
    data.int(0x12345678).unwrap();
    data.utf("\0😀").unwrap();
    assert_eq!(
        data.parent,
        [
            0x12, 0x34, 0x56, 0x78, 0, 8, 0xc0, 0x80, 0xed, 0xa0, 0xbd, 0xed, 0xb8, 0x80
        ]
    );
    let mut csv = CsvBuilder::default()
        .add_column("key")
        .add_column("value")
        .build(Vec::new())
        .unwrap();
    assert!(csv.write_row(&[None]).is_err());
    csv.write_row(&[Some("a,\"b"), None]).unwrap();
    assert_eq!(csv.into_inner(), b"key,value\r\n\"a,\"\"b\",[null]\r\n");
}

#[test]
fn portable_file_paths_match_canvas_and_reject_traversal() {
    assert_eq!(files::sanitize_name("x.a\n\\z?"), "x_a__z_");
    assert!(!files::is_path_part_portable("com1.zip"));
    assert!(files::is_path_part_portable("com0.zip"));
    assert_eq!(
        files::decompose_path("a/b-c.json").unwrap(),
        ["a", "b-c.json"]
    );
    for bad in ["/a", "a/", "a//b", "a/../b", "a/./b", "a\\b", "a/A"] {
        assert!(files::decompose_path(bad).is_err(), "{bad}");
    }
    assert_eq!(
        files::normalize_resource_path("a/b/../c"),
        Some("a/c".to_owned())
    );
    assert_eq!(files::normalize_resource_path("a/../../c"), None);
    let directory = TestDirectory::new();
    assert_eq!(
        files::find_available_name(&directory.0, "con", ".zip").unwrap(),
        "_con_.zip"
    );
    std::fs::write(directory.0.join("test.zip"), "").unwrap();
    assert_eq!(
        files::find_available_name(&directory.0, "test", ".zip").unwrap(),
        "test (1).zip"
    );
    assert!(files::find_available_name(&directory.0, "test", "/../other").is_err());
    assert!(files::resolve_path(&directory.0, &["..", "other"]).is_err());
}

#[cfg(unix)]
#[test]
fn resource_resolution_rejects_existing_symlinks() {
    let directory = TestDirectory::new();
    std::os::unix::fs::symlink(std::env::temp_dir(), directory.0.join("link")).unwrap();
    assert!(files::resolve_path(&directory.0, &["link", "target"]).is_err());
}

#[test]
fn zipper_guards_names_and_publishes_archive() {
    let dir = TestDirectory::new();
    let archive = dir.0.join("test.zip");
    let mut zipper = files::FileZipper::new(&archive).unwrap();
    for bad in [
        "../escape",
        "a/../escape",
        "/absolute",
        "a//empty",
        "windows\\separators",
        "x:drive",
        "con",
    ] {
        assert!(zipper.add_text(Path::new(bad), "bad").is_err(), "{bad}");
    }
    zipper.add_text(Path::new("a/b.txt"), "first").unwrap();
    zipper.add_text(Path::new("a/b.txt"), "second").unwrap();
    assert!(zipper.add_text(Path::new("a"), "conflict").is_err());
    assert!(!archive.exists());
    zipper.finish().unwrap();
    let contents = std::fs::read(&archive).unwrap();
    let end = &contents[contents.len() - 22..];
    assert_eq!(&end[..4], b"PK\x05\x06");
    assert_eq!(&end[8..12], &[1, 0, 1, 0]);
    let start = u32::from_le_bytes(end[16..20].try_into().unwrap()) as usize;
    let central = &contents[start..];
    assert_eq!(&central[..4], b"PK\x01\x02");
    assert_eq!(&central[46..53], b"a/b.txt");
    let offset = u32::from_le_bytes(central[42..46].try_into().unwrap()) as usize;
    assert_eq!(&contents[offset + 37..offset + 43], b"second");
}

#[test]
fn gson_strict_behavior_and_minecraft_strings() {
    assert_eq!(StrictJsonParser::parse("").unwrap(), JsonValue::Null);
    assert_eq!(
        StrictJsonParser::parse("null trailing").unwrap(),
        JsonValue::Null
    );
    assert_eq!(StrictJsonParser::parse("null{}").unwrap(), JsonValue::Null);
    assert_eq!(
        StrictJsonParser::parse(r#"{ "x": 1, "x": 2 }"#).unwrap(),
        JsonValue::Object(vec![(vec![120], JsonValue::Number("2".to_owned()))])
    );
    assert_eq!(
        StrictJsonParser::parse(r#""\ud800""#).unwrap(),
        JsonValue::String(vec![0xd800])
    );
    for invalid in [
        "null// comment",
        "01",
        "'x'",
        "[1,]",
        "[NaN]",
        "true false",
        "\"\x01\"",
        "{x:1}",
        "-1e+",
    ] {
        assert!(StrictJsonParser::parse(invalid).is_err(), "{invalid:?}");
    }
    assert_eq!(string_util::strip_color("§ahello§r §x!"), "hello §x!");
    assert_eq!(string_util::line_count("a\r\nb\u{85}c\r"), 4);
    assert!(string_util::ends_with_new_line("last\u{2028}"));
    assert!(string_util::is_blank(Some("\u{1c}\u{a0}")));
    assert!(!string_util::is_blank(Some("\u{85}")));
    assert_eq!(
        string_util::truncate_utf16(&[0xd83d, 0xde00], 1, false),
        [0xd83d]
    );
    assert_eq!(string_util::filter_text("a\r\n§b", true), "a\nb");
}

fn manual_dispatch() -> (Dispatch, Arc<Mutex<VecDeque<Task>>>) {
    let queue = Arc::new(Mutex::new(VecDeque::new()));
    let target = Arc::clone(&queue);
    (
        Arc::new(move |task| {
            target.lock().unwrap().push_back(task);
            Ok(())
        }),
        queue,
    )
}

fn drain(queue: &Mutex<VecDeque<Task>>) {
    loop {
        let job = queue.lock().unwrap().pop_front();
        if let Some(job) = job {
            job();
        } else {
            break;
        }
    }
}

#[test]
fn executors_match_canvas_fifo_and_priority() {
    let (dispatch, queue) = manual_dispatch();
    let fifo = ConsecutiveExecutor::new("fifo", Arc::clone(&dispatch));
    let output = Arc::new(Mutex::new(Vec::new()));
    for value in ['a', 'b'] {
        let output = Arc::clone(&output);
        fifo.schedule(Box::new(move || output.lock().unwrap().push(value)))
            .unwrap();
    }
    assert_eq!(queue.lock().unwrap().len(), 1);
    assert!(fifo.has_work());
    drain(&queue);
    assert_eq!(*output.lock().unwrap(), ['a', 'b']);
    output.lock().unwrap().clear();
    let priority = PriorityConsecutiveExecutor::new("priority", 3, dispatch);
    for (level, value) in [(2, 'c'), (0, 'a'), (0, 'b')] {
        let output = Arc::clone(&output);
        priority
            .schedule_with_priority(level, Box::new(move || output.lock().unwrap().push(value)))
            .unwrap();
    }
    assert_eq!(
        priority.schedule_with_priority(3, Box::new(|| {})),
        Err(ScheduleError::InvalidPriority)
    );
    drain(&queue);
    assert_eq!(*output.lock().unwrap(), ['a', 'b', 'c']);
    assert!(!priority.has_work());
}

#[test]
fn concurrent_enqueues_and_panics_do_not_overlap_tasks() {
    let dispatch: Dispatch = Arc::new(|task| {
        task();
        Ok(())
    });
    let fifo = ConsecutiveExecutor::new("inline", dispatch);
    let active = AtomicUsize::new(0);
    let completed = Arc::new(AtomicUsize::new(0));
    let active = Arc::new(active);
    fifo.schedule(Box::new(|| panic!("expected panic")))
        .unwrap();
    thread::scope(|scope| {
        for _ in 0..8 {
            let fifo = fifo.clone();
            let active = Arc::clone(&active);
            let completed = Arc::clone(&completed);
            scope.spawn(move || {
                for _ in 0..250 {
                    let active = Arc::clone(&active);
                    let completed = Arc::clone(&completed);
                    fifo.schedule(Box::new(move || {
                        if active.fetch_add(1, Ordering::SeqCst) == 0 {
                            completed.fetch_add(1, Ordering::SeqCst);
                        }
                        active.fetch_sub(1, Ordering::SeqCst);
                    }))
                    .unwrap();
                }
            });
        }
    });
    assert_eq!(completed.load(Ordering::SeqCst), 2000);
    fifo.close();
    assert_eq!(fifo.schedule(Box::new(|| {})), Err(ScheduleError::Closed));
}

#[test]
fn event_loop_managed_block_and_reentrant_enqueue() {
    let owner = thread::current();
    let event_loop: Arc<ReentrantBlockableEventLoop> = Arc::new(ReentrantBlockableEventLoop::new(
        BlockableEventLoop::new("loop", owner, |task: Task| task(), |_| false),
    ));
    let (send, receive) = mpsc::channel();
    let inner = Arc::clone(&event_loop);
    event_loop.execute(Box::new(move || {
        inner.execute(Box::new(move || send.send(42).unwrap()));
        assert_eq!(inner.pending_tasks_count(), 1);
    }));
    assert!(!event_loop.poll_task());
    let mut result = None;
    event_loop.managed_block(|| {
        result = receive.try_recv().ok();
        result.is_some()
    });
    assert_eq!(result, Some(42));
}

#[test]
fn parallel_map_batches_filter_and_report_panics() {
    let (dispatch, queue) = manual_dispatch();
    let result = parallel_map_transform(
        (0..11).map(|i| (i, i * 2)).collect(),
        4,
        &dispatch,
        |k, value| (k % 2 == 0).then_some(value),
    );
    assert_eq!(queue.lock().unwrap().len(), 4);
    drain(&queue);
    assert_eq!(
        result.recv().unwrap().unwrap(),
        (0..11).step_by(2).map(|i| (i, i * 2)).collect()
    );
    let result =
        parallel_map_transform::<_, _, i32>(HashMap::from([(0, 1)]), 1, &dispatch, |_, _| {
            panic!("worker panicked")
        });
    drain(&queue);
    assert_eq!(result.recv().unwrap(), Err(TransformError::WorkerPanicked));
}

#[test]
fn future_chain_waits_for_previous_preparation_and_continues_after_error() {
    let dispatch: Dispatch = Arc::new(|task| {
        task();
        Ok(())
    });
    let chain = FutureChain::new(dispatch);
    let (first, wait_first) = mpsc::channel();
    let (second, wait_second) = mpsc::channel();
    let (third, wait_third) = mpsc::channel();
    let (send, receive) = mpsc::channel();
    let a = send.clone();
    chain
        .append(wait_first, move |value| a.send(value).unwrap())
        .unwrap();
    chain
        .append(wait_second, |_| {
            panic!("failed preparation should skip the task")
        })
        .unwrap();
    chain
        .append(wait_third, move |value| send.send(value).unwrap())
        .unwrap();
    third.send(Ok(3)).unwrap();
    second
        .send(Err::<i32, _>(PreparationError::Failed))
        .unwrap();
    first.send(Ok(1)).unwrap();
    assert_eq!(receive.recv_timeout(Duration::from_secs(2)).unwrap(), 1);
    assert_eq!(receive.recv_timeout(Duration::from_secs(2)).unwrap(), 3);
}

#[test]
fn timing_throttle_and_utility_contracts() {
    let throttler = TickThrottler::new(2, 3);
    assert!(throttler.is_increment_and_under_threshold());
    assert!(!throttler.is_increment_and_under_threshold());
    throttler.tick();
    throttler.tick();
    assert!(throttler.is_under_threshold());
    assert!(throttler.increment_and_check(50, 0));
    assert_eq!(throttler.count(), 2);
    assert_eq!(constant(-1000001).get(TimeUnit::Milliseconds), -1);
    assert_eq!(range_of_seconds(1, 3), Some(20..=60));
    assert_eq!(SpecialDates::day_at(0, -1), MonthDay { month: 12, day: 31 });
    assert_eq!(filename_formatted_date_time(0, 0), "1970-01-01_00.00.00");
    assert!(SpecialDates::is_extended_christmas(SpecialDates::CHRISTMAS));
    assert_eq!(util::offset_by_codepoints(&[1, 0xd83d, 0xde00, 2], 1, 1), 3);
    assert_eq!(util::escape_controls("a\0\n\\z"), "a\\x00\\n\\\\z");
    assert!(util::is_symmetrical(3, 1, &[1, 2, 1]));
    assert_eq!(
        UpgradeStatusTranslator::translate(UpgradeStatus::Finished, Some(DataFixKind::PoiChunk)),
        "optimizeWorld.stage.finished.poi"
    );
}

#[test]
fn placeholder_identity_and_builder_error_reset() {
    let mut lookup = PlaceholderLookupProvider::new(7);
    let key = RegistryKey {
        registry: "blocks",
        name: "stone",
    };
    assert!(!lookup.has_registered_placeholders());
    let holder = lookup.holder(key.clone());
    assert!(Arc::ptr_eq(&holder, &lookup.holder(key)));
    assert!(lookup.has_registered_placeholders());
    let swapped = lookup.swapper().swap_to(
        3,
        &11,
        |old, value| Ok::<_, ()>(old.context + value),
        |new, value| Ok(value + new),
    );
    assert_eq!(swapped, Ok(21));
    let mut builder = AbstractListBuilder::new(Vec::<i32>::new);
    builder
        .add(1, Vec::push)
        .add_result(Err("failed".to_owned()), Vec::push);
    assert_eq!(
        builder.build(Vec::new(), |values, _| Ok(values)),
        Err("failed".to_owned())
    );
    builder.add(2, Vec::push);
    assert_eq!(
        builder.build(Vec::new(), |values, _| Ok(values)),
        Ok(vec![2])
    );
    let mut errors = ExceptionCollector::default();
    errors.add("first");
    errors.add("suppressed");
    assert_eq!(
        errors.finish(),
        Err(CollectedException {
            first: "first",
            suppressed: vec!["suppressed"]
        })
    );
}

#[test]
fn download_checks_hash_size_and_reuses_cache() {
    #[derive(Default)]
    struct Hasher(u8);
    impl DownloadHasher for Hasher {
        fn update(&mut self, bytes: &[u8]) {
            for &byte in bytes {
                self.0 = self.0.wrapping_add(byte);
            }
        }
        fn finish(self) -> Vec<u8> {
            vec![self.0]
        }
    }
    #[derive(Default)]
    struct Progress(Vec<&'static str>);
    impl DownloadProgressListener for Progress {
        fn request_start(&mut self) {
            self.0.push("request");
        }
        fn download_start(&mut self, _: Option<u64>) {
            self.0.push("download");
        }
        fn downloaded_bytes(&mut self, _: u64) {
            self.0.push("bytes");
        }
        fn request_finished(&mut self, success: bool) {
            self.0.push(if success { "success" } else { "failed" });
        }
    }
    let directory = TestDirectory::new();
    let mut request = DownloadRequest {
        target_directory: &directory.0,
        url: "https://example.com/file",
        headers: &[],
        requested_hash: Some(&[6]),
        max_size: 3,
    };
    let response = |_: &DownloadRequest<'_>| {
        Ok(DownloadResponse {
            body: &[1, 2, 3][..],
            content_length: Some(3),
        })
    };
    let mut progress = Progress::default();
    assert_eq!(
        download_file(&request, response, Hasher::default, &mut progress, || false).unwrap(),
        directory.0.join("06")
    );
    assert_eq!(progress.0, ["request", "download", "bytes", "success"]);
    progress.0.clear();
    assert!(
        download_file::<&[u8], _>(
            &request,
            |_| panic!("cache hit should bypass transport"),
            Hasher::default,
            &mut progress,
            || false
        )
        .is_ok()
    );
    assert_eq!(progress.0, ["request", "success"]);
    request.requested_hash = Some(&[7]);
    assert!(download_file(&request, response, Hasher::default, &mut progress, || false).is_err());
    assert_eq!(std::fs::read_dir(&directory.0).unwrap().count(), 1);
    request.max_size = 2;
    assert!(download_file(&request, response, Hasher::default, &mut progress, || false).is_err());
    assert_eq!(progress.0.last(), Some(&"failed"));
}

#[test]
fn borrowed_compound_matches_java_nbt_ops() {
    use super::hash_ops::{HashValue, ValueRef};
    enum Tag {
        Byte(i8),
        IntArray(Vec<i32>),
        String(Vec<u16>),
        Compound(Vec<(Vec<u16>, Tag)>),
    }
    impl HashValue for Tag {
        fn hash_view(&self) -> ValueRef<'_, Self> {
            match self {
                Self::Byte(value) => ValueRef::Byte(*value),
                Self::IntArray(values) => ValueRef::Ints(values),
                Self::String(value) => ValueRef::Utf16(value),
                Self::Compound(entries) => ValueRef::Compound(Box::new(
                    entries.iter().map(|(key, value)| (key.as_slice(), value)),
                )),
            }
        }
    }
    let tag = Tag::Compound(
        [
            ("flag", Tag::Byte(1)),
            ("array", Tag::IntArray(vec![-1, 0, 1])),
            ("name", Tag::String("Ω😀".encode_utf16().collect())),
        ]
        .into_iter()
        .map(|(key, value)| (key.encode_utf16().collect(), value))
        .collect(),
    );
    assert_eq!(
        HashOps::hash(&tag).unwrap().as_bytes(),
        [0x01, 0x14, 0xff, 0x59]
    );
}

#[test]
fn rectangle_matches_canvas_across_128_asymmetric_cases() {
    let mut fixtures = 0i64;
    for seed in 0..128 {
        let found = get_largest_rectangle_around([0; 3], Axis::Z, 3, Axis::X, 3, |point| {
            let seed = seed + i64::from(point[0]) * 31 + i64::from(point[2]) * 97;
            lcg_next(seed, 17) as u64 >> 61 < 6
        });
        for value in [
            i64::from(found.min_corner[0]),
            i64::from(found.min_corner[2]),
            found.axis1_size as i64,
            found.axis2_size as i64,
        ] {
            fixtures = fixtures.wrapping_mul(257).wrapping_add(value);
        }
    }
    assert_eq!(fixtures, -4374667044878253521);
}

#[test]
fn double_rejection_leaves_consecutive_executor_recoverable() {
    let (worker, queue) = manual_dispatch();
    let attempts = AtomicUsize::new(0);
    let dispatch: Dispatch = Arc::new(move |task| {
        if attempts.fetch_add(1, Ordering::Relaxed) < 2 {
            Err(task)
        } else {
            worker(task)
        }
    });
    let executor = ConsecutiveExecutor::new("retry", dispatch);
    let (send, receive) = mpsc::channel();
    let first = send.clone();
    assert_eq!(
        executor.schedule(Box::new(move || first.send(1).unwrap())),
        Err(ScheduleError::Rejected)
    );
    assert!(!executor.has_work());
    assert_eq!(executor.size(), 1);
    executor
        .schedule(Box::new(move || send.send(2).unwrap()))
        .unwrap();
    drain(&queue);
    assert_eq!(receive.try_iter().collect::<Vec<_>>(), [1, 2]);
}

#[test]
fn worker_pools_drain_tasks_on_shutdown() {
    for pool in [
        WorkerPool::fixed("test-fixed-", 2).unwrap(),
        WorkerPool::cached("test-cached-", Duration::from_millis(1)),
    ] {
        let dispatch = pool.dispatch();
        let (send, receive) = mpsc::channel();
        for task in 0..12 {
            let send = send.clone();
            assert!(dispatch(Box::new(move || send.send(task).unwrap())).is_ok());
        }
        drop(send);
        assert!(pool.shutdown_and_wait(Duration::from_secs(2)));
        let mut tasks: Vec<_> = receive.try_iter().collect();
        tasks.sort_unstable();
        assert_eq!(tasks, (0..12).collect::<Vec<_>>());
        assert!(dispatch(Box::new(|| {})).is_err());
    }
}
