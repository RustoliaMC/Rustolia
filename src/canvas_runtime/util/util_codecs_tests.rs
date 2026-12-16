use super::codecs::*;
use super::{
    CpuInfoReport, PositionalRandom, PositionalRandomFactory, StringSuggestionProvider, Util,
};
use crate::canvas_vendor_api::brigadier::{StringRange, Suggestions};
use crate::nbt_tags_server::resources::Identifier;
use crate::util_core::time::TimeUnit;
use std::cell::Cell;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::mpsc;
use std::time::Duration;

#[test]
fn uuid_codec_uses_java_group_parsing_and_canonical_encoding() {
    for (input, output) in [
        (
            "A0B1C2D3-E4F5-6071-8293-A4B5C6D7E8F9",
            "a0b1c2d3-e4f5-6071-8293-a4b5c6d7e8f9",
        ),
        ("1-2-3-4-5", "00000001-0002-0003-0004-000000000005"),
        (
            "+Ｆ-٢-10003-10004-1000000000005",
            "0000000f-0002-0003-0004-000000000005",
        ),
        (
            "7fffffffffffffff-0-0-0-0",
            "ffffffff-0000-0000-0000-000000000000",
        ),
    ] {
        let uuid = UUID_CODEC.decode(input.to_owned()).unwrap();
        assert_eq!(UUID_CODEC.encode(&uuid).unwrap(), output);
    }

    for (input, message) in [
        (
            "0000000000000000000000000000000000000",
            "UUID string too large",
        ),
        ("1-2-3-4", "Invalid UUID string: 1-2-3-4"),
        ("1-2-3-4-5-6", "Invalid UUID string: 1-2-3-4-5-6"),
        ("1--3-4-5", r#"For input string: "" under radix 16"#),
        ("1-2-+-4-5", r#"Error at index 1 in: "+""#),
        ("1-2-3-4-aG", r#"Error at index 1 in: "aG""#),
        (
            "8000000000000000-0-0-0-0",
            r#"Error at index 15 in: "8000000000000000""#,
        ),
        ("𝟙-2-3-4-5", r#"Error at index 0 in: "𝟙""#),
    ] {
        let error = UUID_CODEC.decode(input.to_owned()).unwrap_err();
        assert_eq!(error.message, message);
        assert_eq!(error.partial, None);
    }
}

#[test]
fn atomic_scalar_and_array_codecs_encode_the_current_value() {
    let integer = ATOMIC_INTEGER.decode(i32::MIN).unwrap();
    assert_eq!(ATOMIC_INTEGER.encode(&integer).unwrap(), i32::MIN);
    integer.store(i32::MAX, SeqCst);
    assert_eq!(ATOMIC_INTEGER.encode(&integer).unwrap(), i32::MAX);

    let long = ATOMIC_LONG.decode(i64::MAX).unwrap();
    assert_eq!(ATOMIC_LONG.encode(&long).unwrap(), i64::MAX);
    long.store(i64::MIN, SeqCst);
    assert_eq!(ATOMIC_LONG.encode(&long).unwrap(), i64::MIN);

    let boolean = ATOMIC_BOOLEAN.decode(false).unwrap();
    assert!(!ATOMIC_BOOLEAN.encode(&boolean).unwrap());
    boolean.store(true, SeqCst);
    assert!(ATOMIC_BOOLEAN.encode(&boolean).unwrap());

    let nan = 0x7ff8_0000_0000_0042;
    let double = ATOMIC_DOUBLE.decode(f64::from_bits(nan)).unwrap();
    assert_eq!(ATOMIC_DOUBLE.encode(&double).unwrap().to_bits(), nan);
    double.store(-0.0);
    assert_eq!(
        ATOMIC_DOUBLE.encode(&double).unwrap().to_bits(),
        (-0.0_f64).to_bits()
    );

    let ints = ATOMIC_INTEGER_ARRAY.decode(vec![7, 7, -2]).unwrap();
    ints[1].store(i32::MAX, SeqCst);
    assert_eq!(
        ATOMIC_INTEGER_ARRAY.encode(&ints).unwrap(),
        [7, i32::MAX, -2]
    );
    let longs = ATOMIC_LONG_ARRAY.decode(vec![i64::MAX, 3, 3]).unwrap();
    longs[0].store(i64::MIN, SeqCst);
    assert_eq!(ATOMIC_LONG_ARRAY.encode(&longs).unwrap(), [i64::MIN, 3, 3]);
    assert!(
        ATOMIC_LONG_ARRAY
            .encode(&ATOMIC_LONG_ARRAY.decode(vec![]).unwrap())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn aabb_codec_validates_length_and_normalizes_like_minecraft() {
    let coordinates = vec![4.0, 9.0, 1.0, -4.0, 2.0, 1.0];
    let aabb = AABB_CODEC.decode(coordinates.clone()).unwrap();
    assert_eq!(
        AABB_CODEC.encode(&aabb).unwrap(),
        [-4.0, 2.0, 1.0, 4.0, 9.0, 1.0]
    );

    let short = Aabb::decode(&coordinates[..5]).unwrap_err();
    assert_eq!(short.message, "Input is not a list of 6 elements");
    assert_eq!(short.partial, None);
    let extra = AABB_CODEC
        .decode([coordinates, vec![99.0]].concat())
        .unwrap_err();
    assert_eq!(extra.message, short.message);
    assert_eq!(extra.partial, Some(aabb));

    let first_nan = f64::from_bits(0x7ff8_0000_0000_0123);
    let last_nan = f64::from_bits(0x7ff8_0000_0000_0456);
    let bounds = Aabb::decode(&[
        0.0,
        first_nan,
        f64::INFINITY,
        -0.0,
        last_nan,
        f64::NEG_INFINITY,
    ])
    .unwrap();
    assert_eq!(bounds.min[0].to_bits(), (-0.0_f64).to_bits());
    assert_eq!(bounds.max[0].to_bits(), 0.0_f64.to_bits());
    assert_eq!(bounds.min[1].to_bits(), first_nan.to_bits());
    assert_eq!(bounds.max[1].to_bits(), first_nan.to_bits());
    assert_eq!(bounds.min[2], f64::NEG_INFINITY);
    assert_eq!(bounds.max[2], f64::INFINITY);
}

struct ListCodec;

impl ValueCodec for ListCodec {
    type Wire = Vec<String>;
    type Value = Vec<i32>;

    fn decode(&self, wire: Self::Wire) -> CodecResult<Self::Value> {
        let mut parsed = Vec::new();
        for item in wire {
            match item.parse() {
                Ok(value) => parsed.push(value),
                Err(_) => {
                    return Err(CodecError {
                        message: "bad integer".into(),
                        partial: Some(parsed),
                    });
                }
            }
        }
        Ok(parsed)
    }

    fn encode(&self, values: &Self::Value) -> CodecResult<Self::Wire> {
        if values.contains(&0) {
            return Err(CodecError::new("zero is reserved"));
        }
        Ok(values.iter().map(i32::to_string).collect())
    }
}

#[test]
fn wrapper_codecs_delegate_errors_and_encode_live_snapshots() {
    let list_codec = copy_on_write_array_list_codec(ListCodec);
    let list = list_codec
        .decode(vec!["2".into(), "-1".into(), "2".into()])
        .unwrap();
    let snapshot = list.snapshot();
    list.update(|items| {
        items.remove(1);
        items.push(9);
    });
    assert_eq!(&*snapshot, &[2, -1, 2]);
    assert_eq!(list_codec.encode(&list).unwrap(), ["2", "2", "9"]);
    let error = list_codec
        .decode(vec!["1".into(), "oops".into()])
        .unwrap_err();
    assert_eq!(error.message, "bad integer");
    assert_eq!(&*error.partial.unwrap().snapshot(), &[1]);
    list.update(|items| items.push(0));
    assert_eq!(
        list_codec.encode(&list).unwrap_err().message,
        "zero is reserved"
    );

    let reference_codec = atomic_reference_codec(ListCodec);
    let reference = reference_codec.decode(vec![]).unwrap();
    let old = reference.get();
    reference.set(vec![8]);
    assert!(old.is_empty());
    assert_eq!(reference_codec.encode(&reference).unwrap(), ["8"]);
    let error = reference_codec
        .decode(vec!["5".into(), "?".into()])
        .unwrap_err();
    assert_eq!(error.message, "bad integer");
    assert_eq!(&*error.partial.unwrap().get(), &[5]);
    reference.set(vec![0]);
    assert_eq!(
        reference_codec.encode(&reference).unwrap_err().message,
        "zero is reserved"
    );
}

#[test]
fn suggestions_follow_canvas_boundaries_deduplication_and_case_order() {
    let provider = StringSuggestionProvider::new([
        "Not-Alpha",
        "one.Alpine",
        "Alpaca",
        "two/ALPHA",
        "two/ALPHA",
        "Alpha",
        "pre__alpha",
        "Al",
        "palace",
        "",
    ]);
    assert_eq!(
        provider.suggestions("Al"),
        ["Alpaca", "Alpha", "one.Alpine", "pre__alpha", "two/ALPHA"]
    );
    assert_eq!(
        provider.suggestions(""),
        [
            "Al",
            "Alpaca",
            "Alpha",
            "Not-Alpha",
            "one.Alpine",
            "palace",
            "pre__alpha",
            "two/ALPHA"
        ]
    );
    assert_eq!(
        provider.suggestions("ALPHA"),
        ["Alpha", "pre__alpha", "two/ALPHA"]
    );
    assert!(provider.suggestions("pha").is_empty());
    assert!(
        StringSuggestionProvider::default()
            .suggestions("")
            .is_empty()
    );

    let unicode = StringSuggestionProvider::new(["Σ", "ς", "İ", "Ω", "Z", "i"]);
    assert_eq!(unicode.suggestions("σ"), ["Σ"]);
    assert_eq!(unicode.suggestions("i"), ["İ"]);
    assert_eq!(unicode.suggestions(""), ["İ", "i", "Z", "Σ", "ς", "Ω"]);
}

#[test]
fn suggestions_use_utf16_ranges_and_brigadiers_empty_result() {
    let provider = StringSuggestionProvider::new(["alpha", "scope.Alias"]);
    let result = provider.get_suggestions("😀 al", 3).unwrap();
    assert_eq!(result.range, StringRange::new(3, 5));
    assert_eq!(result.values[0].apply("😀 al").as_deref(), Some("😀 alpha"));
    assert_eq!(
        result.values[1].apply("😀 al").as_deref(),
        Some("😀 scope.Alias")
    );
    assert_eq!(
        provider.get_suggestions("😀 zz", 3),
        Some(Suggestions::default())
    );
    assert_eq!(
        provider.get_suggestions("😀 al", 1),
        Some(Suggestions::default())
    );
    assert!(provider.get_suggestions("😀 al", 6).is_none());
}

fn host_file(root: &Path, path: &str, contents: &str) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, contents).unwrap();
}

#[test]
fn cpu_report_matches_topology_cache_precedence_and_fallbacks() {
    let sys = tempfile::tempdir().unwrap();
    for (path, contents) in [
        ("cpu0/topology/core_id", " \t+٧\r99"),
        ("cpu0/topology/physical_package_id", "-2\n3"),
        ("cpu0/cache/index0/type", "Unified"),
        ("cpu0/cache/index0/level", " 3 "),
        ("cpu0/cache/index0/id", "99\nignored"),
        ("cpu0/cache/index1/type", "Data"),
        ("cpu0/cache/index1/id", " \nignored"),
        ("cpu0/cache/index2/type", "Instruction"),
        ("cpu0/cache/index2/id", ""),
        ("cpu0/cache/index3/type", "Unified"),
        ("cpu0/cache/index3/level", "2"),
        ("cpu0/cache/index3/id", "004"),
        ("cpu0/cache/index4/type", "Unified"),
        ("cpu0/cache/index4/level", "2"),
        ("cpu0/cache/index4/id", "unused"),
        ("cpu1/topology/core_id", "2147483648\n"),
        ("cpu1/topology/physical_package_id", "oops"),
        ("cpu1/cache/index7/type", "Data"),
        ("cpu1/cache/index8/type", "Instruction"),
    ] {
        host_file(sys.path(), path, contents);
    }
    assert_eq!(
        CpuInfoReport::format_report(
            "model_name: wrong\rmodel name\t: Socket: Example CPU  \rmodel name: ignored",
            sys.path(),
            3,
        ),
        concat!(
            "CPU Model: Example CPU  \n",
            "====================================\n",
            "CPU   CORE   SOCKET  L1d:L1i:L2:L3\n",
            "0     7      -2      :2:004:99\n",
            "1     1      0       7:?:?:?\n",
            "2     2      0       ?:?:?:?\n",
        )
    );
}

#[test]
fn cpu_report_uses_first_model_line_even_without_a_colon() {
    let sys = tempfile::tempdir().unwrap();
    let cpuinfo = sys.path().join("cpuinfo");
    let error =
        CpuInfoReport::gather_from(false, &cpuinfo, sys.path(), || unreachable!()).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    assert_eq!(error.to_string(), "not supported in non-linux environments");
    let error =
        CpuInfoReport::gather_from(true, &cpuinfo, sys.path(), || unreachable!()).unwrap_err();
    assert_eq!(error.to_string(), "Couldn't read /proc/cpuinfo");
    for (source, model) in [
        ("processor: 4\n model name: ignored\n", ""),
        (
            "model name with no separator\nmodel name: later",
            "model name with no separator",
        ),
    ] {
        fs::write(&cpuinfo, source).unwrap();
        assert_eq!(
            CpuInfoReport::gather_from(true, &cpuinfo, sys.path(), || 0).unwrap(),
            format!(
                "CPU Model: {model}\n====================================\nCPU   CORE   SOCKET  L1d:L1i:L2:L3\n"
            )
        );
    }
}

#[test]
fn util_duration_formats_boundaries_rounding_and_plurality() {
    for (nanos, whole, decimal) in [
        (-120_000, "-120000ns", "-120000.00ns"),
        (999, "999ns", "999.00ns"),
        (1_000, "0ms", "0.00ms"),
        (5_000, "0ms", "0.01ms"),
        (1_005_000, "1ms", "1.01ms"),
        (999_999_999, "999ms", "1000.00ms"),
        (1_005_000_000, "1s", "1.01s"),
        (59_999_999_999, "59s", "60.00s"),
        (60_000_000_000, "1 minute", "1.00 minute"),
        (60_000_000_001, "1 minute", "1.00 minutes"),
        (3_599_999_999_999, "59 minutes", "60.00 minutes"),
        (3_600_000_000_000, "1 hour", "1.00 hour"),
        (86_400_000_000_000, "1 day", "1.00 day"),
        (172_800_000_000_000, "2 days", "2.00 days"),
    ] {
        assert_eq!(Util::format_nanos_to_largest_whole_unit(nanos), whole);
        assert_eq!(Util::format_nanos_to_largest_decimal_unit(nanos), decimal);
    }
    assert_eq!(
        Util::format_nanos_to_largest_decimal_unit(i64::MIN),
        "-9223372036854776000.00ns"
    );
    assert_eq!(Util::format_target_time(3, 3), "in 0ns");
    assert_eq!(Util::format_target_time(5, 1), "4ns ago");
    assert_eq!(
        Util::format_target_time(0, i64::MIN),
        "-9223372036854775808ns ago"
    );
    assert_eq!(Util::format_target_time(i64::MAX, i64::MIN), "in 1ns");
}

#[test]
fn util_world_names_and_java_string_rules() {
    let overworld = Identifier::parse("minecraft:a/b/c").unwrap();
    assert_eq!(Util::get_level_name(&overworld), "a_b_c");
    assert_eq!(
        Util::get_world_name(":the_nether").as_deref(),
        Some("the_nether")
    );
    assert_eq!(
        Util::get_world_name("custom:a/b").as_deref(),
        Some("custom_a_b")
    );
    assert_eq!(Util::get_world_name("bad:upperCase"), None);
    assert_eq!(Util::world_name("Minecraft:the_end"), "the_end");

    assert_eq!(Util::capitalize(""), "");
    assert_eq!(Util::capitalize("éclair"), "Éclair");
    assert_eq!(Util::capitalize("ßeta"), "ßeta");
    assert_eq!(Util::capitalize("𐐨x"), "𐐨x");
    assert_eq!(Util::capitalize("ᾀx"), "ᾈx");
    assert_eq!(Util::snake_to_camel_case(""), "");
    assert_eq!(
        Util::snake_to_camel_case("ONE__sECOND_éCLAIR__"),
        "oneSECONDÉCLAIR"
    );
    assert_eq!(Util::snake_to_camel_case("_two"), "Two");
    assert!(std::panic::catch_unwind(|| Util::snake_to_camel_case("___")).is_err());
}

#[test]
fn util_gradient_preserves_per_utf16_child_colors_and_parent_style() {
    let red = [255, 0, 0];
    let blue = [0, 0, 255];
    let white = [255; 3];
    let gradient =
        Util::gradient_component("a😀b", false, |bold| *bold = true, &[red, blue]).unwrap();
    assert!(gradient.style);
    assert_eq!(
        gradient.children,
        [
            (u16::from(b'a'), red),
            (0xd83d, [191, 0, 64]),
            (0xde00, [128, 0, 128]),
            (u16::from(b'b'), [64, 0, 191]),
        ]
    );
    assert_eq!(
        Util::gradient("abcd", &[red, blue, white]).unwrap(),
        [('a', red), ('b', [128, 0, 128]), ('c', blue), ('d', blue)]
    );
    assert_eq!(
        Util::gradient("x", &[red, blue, white]).unwrap(),
        [('x', [0; 3])]
    );
    assert_eq!(
        Util::gradient("", &[red]).unwrap_err(),
        "Gradients must have at least two colors!"
    );
    assert!(Util::gradient("", &[red, blue]).unwrap().is_empty());
}

#[test]
fn util_directory_cleanup_selects_only_direct_regular_files() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    host_file(dir.path(), "drop.txt", "remove");
    host_file(dir.path(), "keep.txt", "keep");
    host_file(dir.path(), "sub/drop.txt", "nested");
    let mut seen = Vec::new();
    Util::remove_directory_contents_if(dir.path(), |path| {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let remove = name.starts_with("drop");
        seen.push(name);
        remove
    })?;
    seen.sort();
    assert_eq!(seen, ["drop.txt", "keep.txt"]);
    assert!(!dir.path().join("drop.txt").exists());
    assert!(dir.path().join("keep.txt").is_file());
    assert!(dir.path().join("sub/drop.txt").is_file());
    let error =
        Util::remove_directory_contents_if(&dir.path().join("keep.txt"), |_| true).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(error.to_string(), "File provided was not a directory");

    let error = Util::remove_directory_contents_if(dir.path(), |path| {
        fs::remove_file(path).unwrap();
        true
    })
    .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert_eq!(error.to_string(), "Couldn't clear directory contents");
    let cause = error.get_ref().unwrap().source().unwrap();
    assert_eq!(
        cause.downcast_ref::<io::Error>().unwrap().kind(),
        io::ErrorKind::NotFound
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn util_directory_cleanup_follows_file_links_but_leaves_directory_links() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    host_file(base, "target/file.txt", "keep");
    std::os::unix::fs::symlink(base.join("target"), base.join("directory-link"))?;
    std::os::unix::fs::symlink(base.join("target/file.txt"), base.join("file-link"))?;
    std::os::unix::fs::symlink(base.join("missing"), base.join("broken-link"))?;
    Util::remove_directory_contents_if(&base.join("directory-link"), |_| panic!("walked a link"))?;
    Util::remove_directory_contents_if(base, |_| true)?;
    assert!(base.join("target/file.txt").is_file());
    assert!(base.join("directory-link").symlink_metadata().is_ok());
    assert!(base.join("broken-link").symlink_metadata().is_ok());
    assert!(base.join("file-link").symlink_metadata().is_err());
    Ok(())
}

#[test]
fn util_schedule_flags_and_future_adapters() {
    let handle = String::from("task");
    let copy = handle.clone();
    assert!(Util::ensure_schedule_handle_identity(Some(&handle), Some(&handle), "wrong").is_ok());
    assert!(Util::ensure_schedule_handle_identity::<String>(None, None, "wrong").is_ok());
    assert_eq!(
        Util::ensure_schedule_handle_identity(Some(&handle), Some(&copy), "wrong")
            .unwrap_err()
            .0,
        "wrong"
    );
    assert!(Util::ensure_schedule_handle(5, Some(5), "reason").is_ok());
    assert!(Util::ensure_schedule_handle(5, None, "reason").is_err());
    for (value, expected) in [
        (None, false),
        (Some(""), true),
        (Some("TrUe"), true),
        (Some(" true"), false),
        (Some("false"), false),
        (Some("1"), false),
    ] {
        assert_eq!(Util::is_flag_enabled(value), expected);
    }

    assert!(Util::wait_for_completion(|| true, TimeUnit::Days, i64::MIN));
    assert!(!Util::wait_for_completion(|| false, TimeUnit::Seconds, -1));
    let polled = Cell::new(0);
    let is_done = || {
        polled.set(polled.get() + 1);
        polled.get() >= 2
    };
    assert_eq!(
        Util::join_completion(is_done, || Err::<(), _>("failed")),
        Err("failed")
    );
    assert_eq!(polled.get(), 2);

    let (sender, receiver) = mpsc::channel();
    assert_eq!(
        Util::wait_for(&receiver, Duration::ZERO),
        Err(mpsc::RecvTimeoutError::Timeout)
    );
    sender.send(42).unwrap();
    assert_eq!(Util::join_future(&receiver), Ok(42));
}

#[test]
fn util_random_factory_defaults_and_derivation_use_canvas_seed_rules() {
    let legacy = PositionalRandomFactory::Legacy { seed: -77 };
    let xoroshiro = PositionalRandomFactory::Xoroshiro {
        seed_lo: 42,
        seed_hi: -9,
    };
    let mut legacy_rng = Util::get_random(legacy);
    let mut xoroshiro_rng = Util::get_random(xoroshiro);
    assert_eq!(
        legacy_rng,
        PositionalRandom::Legacy {
            state: 0x0005_deec_e66d
        }
    );
    assert_eq!(
        xoroshiro_rng,
        PositionalRandom::Xoroshiro {
            seed_lo: 0x9e37_79b9_7f4a_7c15_u64 as i64,
            seed_hi: 0x6a09_e667_f3bc_c909,
        }
    );
    let pos = (i32::MAX, -70, i32::MIN);
    let seed = crate::random::position_seed(pos.0, pos.1, pos.2);
    Util::derive(legacy, &mut legacy_rng, pos.0, pos.1, pos.2).unwrap();
    assert_eq!(
        legacy_rng,
        PositionalRandom::Legacy {
            state: ((seed ^ -77) as u64 ^ 0x0005_deec_e66d) & ((1 << 48) - 1)
        }
    );
    Util::derive(xoroshiro, &mut xoroshiro_rng, pos.0, pos.1, pos.2).unwrap();
    assert_eq!(
        xoroshiro_rng,
        PositionalRandom::Xoroshiro {
            seed_lo: seed ^ 42,
            seed_hi: -9
        }
    );
    assert!(Util::derive(legacy, &mut xoroshiro_rng, 0, 0, 0).is_err());
}

#[test]
fn util_wait_uses_wrapping_deadline_and_caps_each_park() {
    let clock = Cell::new(i64::MAX - 100);
    let parks = std::cell::RefCell::new(Vec::new());
    assert!(!Util::wait_for_completion_with(
        || false,
        TimeUnit::Microseconds,
        1_500,
        || clock.get(),
        |duration| {
            parks.borrow_mut().push(duration);
            clock.set(clock.get().wrapping_add(duration.as_nanos() as i64));
        },
    ));
    assert_eq!(
        parks.into_inner(),
        [Duration::from_millis(1), Duration::from_micros(500)]
    );

    let completed = Cell::new(false);
    assert!(Util::wait_for_completion_with(
        || completed.get(),
        TimeUnit::Seconds,
        1,
        || 0,
        |_| completed.set(true),
    ));
}

#[test]
fn util_gradient_phase_applies_before_utf16_children_and_matches_java_reversal() {
    let red = [255, 0, 0];
    let blue = [0, 0, 255];
    let colors = [red, blue];
    let gradient = Util::gradient_component_with_phase(
        "abcd",
        false,
        Some(|style: &mut bool| *style = true),
        &colors,
        0.5,
    )
    .unwrap();
    assert!(gradient.style);
    assert_eq!(
        gradient
            .children
            .into_iter()
            .map(|(_, color)| color)
            .collect::<Vec<_>>(),
        [[128, 0, 128], [64, 0, 191], blue, [64, 0, 191]]
    );
    let gradient =
        Util::gradient_component_with_phase("abcd", (), None::<fn(&mut ())>, &colors, -0.5)
            .unwrap();
    assert_eq!(
        gradient
            .children
            .into_iter()
            .map(|(_, color)| color)
            .collect::<Vec<_>>(),
        [[128, 0, 128], [191, 0, 64], red, [191, 0, 64]]
    );
    assert_eq!(
        Util::gradient_component_with_phase("x", (), None::<fn(&mut ())>, &colors, 1.5)
            .unwrap_err(),
        "Phase must be in range [-1, 1]"
    );
}

#[test]
fn util_adapts_java_integer_digits_locale_and_property_lookup() {
    for (raw, value) in [
        ("-2147483648", Some(i32::MIN)),
        ("+2147483647", Some(i32::MAX)),
        ("2147483648", None),
        ("-2147483649", None),
        ("+Ｆ", None),
        ("-٢", Some(-2)),
        ("１２", Some(12)),
        ("𝟙", None),
        ("-0", Some(0)),
        (" 1", None),
    ] {
        assert_eq!(super::parse_java_int(raw), value);
    }
    assert_eq!(
        Util::snake_to_camel_case_with("I_SECOND", |first| {
            assert_eq!(first, "I");
            "ı".into()
        }),
        "ıSECOND"
    );
    assert!(Util::is_flag_enabled_with(
        "Canvas.option",
        |flag| -> Option<String> {
            assert_eq!(flag, "Canvas.option");
            Some(String::new())
        }
    ));
    assert!(!Util::is_flag_enabled_with(
        "absent",
        |_| -> Option<String> { None }
    ));
    assert_eq!(Util::BUILD_PROJECT, "canvas");
}
