//! Compare float bits and random consumption with the patched Java samplers.
use rustolia::noise::*;
use rustolia::random::{LegacyRandomSource, RandomSource, WorldgenRandom, XoroshiroRandomSource};
use std::process::Command;

#[derive(Default)]
struct Trace(Vec<i64>);

impl Trace {
    fn write(&mut self, value: f32) {
        self.0.push(i64::from(value.to_bits() as i32));
    }

    fn sample(&mut self, noise: &impl Noise, perlin: Option<&PerlinNoise>) {
        for [x, y, z] in [
            [0., 0., 0.],
            [-0.125, -64., 0.125],
            [12.345, -567.891, 0.00001],
            [0.5, 0.5, 0.5],
            [-10., 40., -31.],
            [255.999, 256., -255.999],
            [16777216.25, 89.25, -16777216.75],
            [-29999999., 319., 29999999.],
            [-33554432., 0., 67108864.],
            [54.125, 54.125, 11.5],
        ] {
            self.write(noise.get_2d(x, z));
            self.write(noise.get(x, y, z));
            if let Some(perlin) = perlin {
                let mut derivatives = [0.125, 0., -0.25];
                self.write(perlin.noise_with_derivative(x, y, z, &mut derivatives));
                for d in derivatives {
                    self.write(d);
                }
            }
        }
        let volume = DensityVolume::new([4, 7, 3], [-1577, -63, 27], [4, 8, 3]).unwrap();
        let mut buffer = vec![0.125; volume.sample_count()];
        noise
            .add_to_volume(&mut buffer, volume, 0.03125, -0.44, 0.75)
            .unwrap();
        for value in buffer {
            self.write(value);
        }
    }

    fn normal(&mut self, source: &mut impl RandomSource, p: &NormalNoise, nether: bool) {
        for value in p.range() {
            self.write(value);
        }
        let noise = if nether {
            p.create_for_legacy_nether_biome(source).unwrap()
        } else {
            p.create(source)
        };
        self.sample(&noise, None);
    }

    fn run(mut source: impl RandomSource) -> Vec<i64> {
        use Normalization::*;
        let mut t = Self::default();
        let perlin = PerlinNoise::new(&mut source);
        t.sample(&perlin, Some(&perlin));
        t.sample(&SimplexNoise::new(&mut source), None);
        t.sample(
            &SimplexNoise::with_discarded_offset(&mut source, true),
            None,
        );
        let parity = NormalNoise::create_parity(-6, &[1., 0., 0.25, 1.5, 0.5]).unwrap();
        t.normal(&mut source, &parity, false);
        t.normal(&mut source, &parity, true);
        for (first, base, modifiers, mode, nether) in [
            (-2, 1., &[1.; 3][..], Enabled, true),
            (3, 0.875, &[1., 1., 0., 1.], Enabled, false),
            (-4, 1.5, &[1.; 6], Disabled, false),
            (-10, 1., &[0., 1., 0.25, 1., 1., 1., 1., 1.], Legacy, false),
        ] {
            t.normal(
                &mut source,
                &NormalNoise::new(first, base, modifiers, mode).unwrap(),
                nether,
            );
        }
        t.normal(
            &mut source,
            &NormalNoise::create_parity(-1, &[0., 0.]).unwrap(),
            false,
        );
        t.0.push(source.next_long());
        t.0
    }
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_gradient_and_normal_samples_match_raw_float_bits() {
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
        "parity/noise/trace.gradle",
        ":canvas-server:rustoliaNoiseTrace",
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
        -1,
        i64::MAX,
        i64::MIN,
        -987654321098765432,
        0x123456789abcdef0,
    ] {
        for (name, out) in [
            ("legacy", Trace::run(LegacyRandomSource::new(seed))),
            ("xoroshiro", Trace::run(XoroshiroRandomSource::new(seed))),
            (
                "worldgen",
                Trace::run(WorldgenRandom::new(XoroshiroRandomSource::new(seed))),
            ),
        ] {
            let values = rows
                .next()
                .unwrap()
                .split_ascii_whitespace()
                .map(|v| v.parse::<i64>().unwrap())
                .collect::<Vec<_>>();
            assert_eq!(out.len(), values.len());
            for (index, (rust, java)) in out.iter().zip(&values).enumerate() {
                assert_eq!(rust, java, "seed {seed}, {name}, sample {index}");
            }
        }
    }
    assert!(rows.next().is_none());
}
