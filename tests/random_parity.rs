//! Direct comparison with the two Canvas streams and both counted wrappers.

use rustolia::random::*;
use std::process::Command;

fn sample(out: &mut Vec<i64>, random: &mut impl RandomSource, seed: i64) {
    out.extend([
        i64::from(random.next_int()),
        random.next_long(),
        i64::from(random.next_boolean()),
        i64::from(random.next_float().to_bits()),
        random.next_double().to_bits() as i64,
        random.triangle(-31., 1.25).to_bits() as i64,
        i64::from(random.triangle_float(5., 0.375).to_bits()),
        i64::from(random.next_int_between(-1000, 1000)),
        i64::from(random.next_int_inclusive(-7, 8)),
    ]);
    for bound in [1, 2, 17, 255, 256, 257, 123456789, i32::MAX] {
        out.push(i64::from(random.next_bounded(bound)));
    }
    for _ in 0..16 {
        out.push(i64::from(random.next_bounded(1073741825)));
    }
    for _ in 0..3 {
        out.push(random.next_gaussian().to_bits() as i64);
    }
    random.set_seed(!seed);
    out.push(random.next_gaussian().to_bits() as i64);
    random.consume_count(47);
    out.push(random.fork().next_long());
    let factory = random.fork_positional();
    out.extend([
        factory.at(-1576, -64, 40).next_long(),
        factory.at(i32::MAX, i32::MIN, -1234567).next_long(),
        factory.from_hash_of("minecraft:terrain").next_long(),
        factory.from_hash_of("π😀").next_long(),
        factory.from_seed(-123456789123456789).next_long(),
        random.next_long(),
    ]);
}

fn world(out: &mut Vec<i64>, source: impl RandomSource, seed: i64) {
    let mut random = WorldgenRandom::new(source);
    sample(out, &mut random, seed);
    out.push(i64::from(random.count()));
    for x in [0, -1, 156, i32::MIN, 30000000] {
        let z = !x;
        let decoration = random.set_decoration_seed(seed, x, z);
        out.push(decoration);
        out.push(random.next_long());
        random.set_feature_seed(decoration, x, z);
        out.push(i64::from(random.next_int()));
        random.set_large_feature_seed(seed, x, z);
        out.push(random.next_double().to_bits() as i64);
        random.set_large_feature_with_salt(seed, x, z, 10387320);
        out.push(random.next_long());
        out.push(i64::from(random.count()));
        out.push(seed_slime_chunk(x, z, seed, 987234911).next_long());
    }
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_random_and_worldgen_streams() {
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
        "parity/random/trace.gradle",
        ":canvas-server:rustoliaRandomTrace",
    ])
    .output()
    .expect("start Gradle wrapper");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let mut rows = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("TRACE "));
    for seed in [
        0,
        1,
        -1,
        i64::MAX,
        i64::MIN,
        -987654321098765432,
        0x123456789abcdef0,
    ] {
        let values = rows
            .next()
            .unwrap()
            .split_ascii_whitespace()
            .map(|v| v.parse::<i64>().unwrap())
            .collect::<Vec<_>>();
        let mut out = vec![seed];
        sample(&mut out, &mut LegacyRandomSource::new(seed), seed);
        for mut source in [
            XoroshiroRandomSource::new(seed),
            XoroshiroRandomSource::from_pair([seed as u64; 2]),
        ] {
            sample(&mut out, &mut source, seed);
            out.extend(source.state().seed.map(|x| x as i64));
        }
        world(&mut out, LegacyRandomSource::new(seed), seed);
        world(&mut out, XoroshiroRandomSource::new(seed), seed);
        assert_eq!(out.len(), values.len());
        for (index, (rust, java)) in out.iter().zip(&values).enumerate() {
            assert_eq!(rust, java, "seed {seed}, sample {index}");
        }
    }
    assert!(rows.next().is_none());
}
