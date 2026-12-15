//! Compare exact bytes, decoded values and Java allocation quotas with Canvas.

use rustolia::nbt::*;
use std::process::Command;

fn fixture() -> (NbtString, Compound) {
    let text = NbtString::from_utf16(&[
        0, 65, 0x7f, 0x80, 0x7ff, 0x800, 0xd83d, 0xde80, 0xd800, 46, 0xdfff,
    ]);
    let wrapper = Tag::Compound([("", Tag::Int(42))].into_iter().collect());
    let mixed = Tag::List(vec![
        Tag::String(text.clone()),
        Tag::Int(7),
        Tag::Compound(Compound::new()),
        wrapper.clone(),
    ]);
    let mut root = Compound::new();
    root.insert("byte", Tag::Byte(i8::MIN));
    root.insert("short", Tag::Short(i16::MIN));
    root.insert("int", Tag::Int(i32::MIN));
    root.insert("long", Tag::Long(i64::MIN));
    root.insert("float", Tag::Float(1.25_f32.to_bits()));
    root.insert("double", Tag::Double(f64::NEG_INFINITY.to_bits()));
    root.insert("bytes", Tag::ByteArray(vec![128, 255, 0, 1, 127]));
    root.insert("text", Tag::String(text.clone()));
    root.insert("list", mixed);
    root.insert("same", Tag::List(vec![Tag::Int(0), Tag::Int(i32::MAX)]));
    root.insert(text.clone(), wrapper);
    root.insert("ints", Tag::IntArray(vec![i32::MIN, 0, i32::MAX]));
    root.insert("longs", Tag::LongArray(vec![i64::MIN, 0, i64::MAX]));
    (text, root)
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn binary_nbt_matches_canvas() {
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
        "parity/nbt/trace.gradle",
        ":canvas-server:rustoliaNbtTrace",
    ])
    .output()
    .expect("start Gradle wrapper");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "Canvas NBT trace failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let (name, root) = fixture();
    let mut seen = Vec::new();
    for line in stdout
        .lines()
        .filter_map(|line| line.strip_prefix("TRACE "))
    {
        let mut fields = line.split_whitespace();
        let case = fields.next().unwrap();
        let quota = fields.next().unwrap().parse::<u64>().unwrap();
        let bytes = fields
            .next()
            .unwrap()
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect::<Vec<_>>();
        let expected = match case {
            "end" => Tag::End,
            "empty" => Tag::List(Vec::new()),
            "negativeZero" => Tag::Float(0x80000000),
            "nan" => Tag::Double(0x7ff8123456789abc),
            "root" | "named" | "file" => Tag::Compound(root.clone()),
            _ => panic!("unknown case {case}"),
        };
        let encoded = match case {
            "file" => write_file(&root),
            "named" => write_named(&name, &expected),
            _ => write_network(&expected),
        };
        assert_eq!(encoded.unwrap(), bytes, "{case}");

        let decode = |max_bytes| {
            let limits = Limits {
                max_bytes,
                ..Limits::default()
            };
            match case {
                "file" => read_file(&bytes, limits).map(Tag::Compound),
                "named" => read_named(&bytes, limits).map(|(actual, tag)| {
                    assert_eq!(actual, name);
                    tag
                }),
                _ => read_network(&bytes, limits),
            }
        };
        assert_eq!(decode(quota).unwrap(), expected, "{case}");
        if quota > 0 {
            assert_eq!(
                decode(quota - 1),
                Err(Error::QuotaExceeded { limit: quota - 1 }),
                "{case}"
            );
        }
        seen.push(case);
    }
    assert_eq!(
        seen,
        [
            "end",
            "empty",
            "negativeZero",
            "nan",
            "root",
            "named",
            "file"
        ]
    );
}
