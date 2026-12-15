use rustolia::consumption::chorus::*;
use rustolia::random::{LegacyRandomSource, RandomSource};
use rustolia::registry::{CollisionBox, RegistrySnapshot, VANILLA_SNAPSHOT};
use std::{fs, process::Command};

struct Trace<'a>(&'a [u8]);
impl Trace<'_> {
    fn read<const N: usize>(&mut self) -> [u8; N] {
        let (v, next) = self.0.split_at(N);
        self.0 = next;
        v.try_into().unwrap()
    }
    fn int(&mut self) -> i32 {
        i32::from_be_bytes(self.read())
    }
    fn packet(&mut self, id: u32, body: &[u8]) {
        let len = self.int() as usize;
        let (packet, tail) = self.0.split_at(len);
        self.0 = tail;
        assert_eq!(u32::from(packet[0]), id);
        assert_eq!(&packet[1..], body, "packet {id}");
    }
}

#[test]
#[ignore = "requires a registry snapshot, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_chorus_fruit_candidates_collisions_cooldown_and_packets() {
    let dir = tempfile::tempdir().unwrap();
    let trace = dir.path().join("trace");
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
        "parity/chorus/trace.gradle",
        ":canvas-server:rustoliaChorusTrace",
    ])
    .arg(format!("-PrustoliaChorusTrace={}", trace.display()))
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let bytes = fs::read(trace).unwrap();
    let mut t = Trace(&bytes);
    let r = &RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let rules = Chorus::new(r).unwrap();
    t.packet(COOLDOWN, &cooldown_packet(COOLDOWN_TICKS));
    for remaining in (0..=COOLDOWN_TICKS).rev() {
        assert_eq!(t.int(), i32::from(remaining));
    }
    t.packet(COOLDOWN, &cooldown_packet(0));
    let [grass, stone, air, water] = ["grass_block", "stone", "air", "water"]
        .map(|name| r.default_block_state(&format!("minecraft:{name}")).unwrap());
    for scenario in 0..6 {
        for i in 0..32 {
            let mut random = LegacyRandomSource::new(777 + 3871 * i);
            let origin = [-10.25, if scenario == 5 { 320. } else { 64.5 }, 10.75];
            let result = rules.destination(
                r,
                origin,
                &mut random,
                CollisionBox::standing,
                |_, _| scenario != 3,
                |[x, y, z]| {
                    Some(if y < 64 {
                        grass
                    } else if scenario == 1 && x >= -10 {
                        stone
                    } else if scenario == 2 && z >= 10 || scenario == 4 {
                        water
                    } else {
                        air
                    })
                },
            );
            assert_eq!(
                result.is_some(),
                t.read::<1>()[0] != 0,
                "scenario {scenario} row {i}"
            );
            assert_eq!(
                random.next_int(),
                t.int(),
                "RNG scenario {scenario} row {i}"
            );
            if let Some(actual) = result {
                let expected = std::array::from_fn(|_| f64::from_be_bytes(t.read()));
                assert_eq!(actual, expected, "scenario {scenario} row {i}");
                t.packet(
                    LEVEL_EVENT,
                    &particles_packet(
                        origin.map(|n| n.floor() as i32),
                        actual.map(|n| n.floor() as i32),
                    ),
                );
                t.packet(SOUND, &rules.sound_packet(actual, -12345678));
            }
        }
    }
    assert!(t.0.is_empty());
}
