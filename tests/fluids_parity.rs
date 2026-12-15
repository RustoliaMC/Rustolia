use rustolia::chunk::ChunkData;
use rustolia::fluids::*;
use rustolia::nbt::{self, Limits, Tag};
use rustolia::random::LegacyRandomSource;
use rustolia::region::ChunkPos;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::collections::HashMap;
use std::fs;
use std::process::Command;

const POS: [i32; 3] = [-17, 65, 47];
struct Reader<'a>(&'a [u8]);
impl Reader<'_> {
    fn bytes<const N: usize>(&mut self) -> [u8; N] {
        let (head, tail) = self.0.split_at(N);
        self.0 = tail;
        head.try_into().unwrap()
    }
    fn int(&mut self) -> i32 {
        i32::from_be_bytes(self.bytes())
    }
    fn pos(&mut self) -> [i32; 3] {
        std::array::from_fn(|_| self.int())
    }
    fn flag(&mut self) -> bool {
        self.bytes::<1>() == [1]
    }
    fn tick(&mut self) -> FluidTick {
        let pos = self.pos();
        let kind = [
            FluidKind::Water,
            FluidKind::FlowingWater,
            FluidKind::Lava,
            FluidKind::FlowingLava,
        ][self.int() as usize];
        FluidTick {
            pos,
            kind,
            delay: self.int(),
            priority: self.int() as i8,
        }
    }
}

#[test]
#[ignore = "requires vanilla registry snapshot, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_liquid_ticks_flow_vectors_and_spread_orders() {
    let dir = tempfile::tempdir().unwrap();
    let mut chunk =
        ChunkData::new_flat(ChunkPos::new(-2, 2), 4, 1, &[], "minecraft:plains").unwrap();
    let mut queue = FluidTicks::default();
    for i in 0..140 {
        let kind = [
            FluidKind::Water,
            FluidKind::FlowingWater,
            FluidKind::Lava,
            FluidKind::FlowingLava,
        ][(i % 4) as usize];
        let tick = FluidTick {
            pos: [-17 - i % 7, 65 + i % 11, 47 - (i / 12) % 5],
            kind,
            delay: i % 13,
            priority: (i % 7 - 3) as i8,
        };
        queue.schedule(100, tick);
        assert!(!queue.schedule(
            100,
            FluidTick {
                delay: -20,
                priority: -3,
                ..tick
            }
        ));
    }
    queue.offset_ticks(-9);
    queue.save_chunk(&mut chunk, 101).unwrap();
    fs::write(
        dir.path().join("rust.nbt"),
        nbt::write_file(&chunk.to_nbt()).unwrap(),
    )
    .unwrap();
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
        "parity/fluids/trace.gradle",
        ":canvas-server:rustoliaFluidDump",
    ])
    .arg(format!("-PrustoliaFluidTrace={}", dir.path().display()))
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "fluid trace failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let fluids = Fluids::load(VANILLA_FLUIDS, &registry).unwrap();
    let bytes = fs::read(dir.path().join("trace")).unwrap();
    compare(&registry, &fluids, &bytes);
    currents(
        &registry,
        &fluids,
        &fs::read(dir.path().join("current")).unwrap(),
    );
    let java = nbt::read_file(
        &fs::read(dir.path().join("java.nbt")).unwrap(),
        Limits::default(),
    )
    .unwrap();
    assert_eq!(
        java.get("fluid_ticks"),
        Some(&Tag::List(chunk.fluid_ticks().unwrap().to_vec()))
    );
    let mut loaded = FluidTicks::default();
    loaded.load_chunk(&chunk, 415).unwrap();
    loaded.schedule(415, FluidTick::new([-17, 64, 47], FluidKind::Water, 0));
    let bytes = fs::read(dir.path().join("queue")).unwrap();
    let mut input = Reader(&bytes);
    for mut tick in loaded.drain_due(430, usize::MAX) {
        tick.delay += 15;
        assert_eq!(tick, input.tick());
    }
    assert!(input.0.is_empty());
    let walls = fs::read(dir.path().join("walls")).unwrap();
    let mut input = Reader(&walls);
    let water = fluids.source_block(FluidKind::Water);
    for (id, state) in registry.block_states().iter().enumerate() {
        for face in 0..6 {
            assert_eq!(
                fluids.can_pass_wall(water, id as u32, face),
                Some(input.flag()),
                "state {state:?}, face {face}"
            );
        }
    }
    assert!(input.0.is_empty());
}

fn compare(registry: &RegistrySnapshot, fluids: &Fluids, bytes: &[u8]) {
    let stone = registry.default_block_state("minecraft:stone").unwrap();
    let air = registry.default_block_state("minecraft:air").unwrap();
    let mut input = Reader(bytes);
    let count = input.int();
    assert_eq!(count, 180);
    for index in 0..count {
        let settings = FluidSettings {
            fast_lava: input.flag(),
            water_source_conversion: input.flag(),
            lava_source_conversion: input.flag(),
            ..Default::default()
        };
        let max_x = input.int();
        let mut blocks = HashMap::new();
        for _ in 0..input.int() {
            blocks.insert(input.pos(), input.int() as u32);
        }
        let flow = std::array::from_fn(|_| f64::from_be_bytes(input.bytes()));
        let mut changes = Vec::new();
        let mut ticks = Vec::new();
        let mut fizz = Vec::new();
        for _ in 0..input.int() {
            changes.push(FluidChange {
                pos: input.pos(),
                old: input.int() as u32,
                new: input.int() as u32,
            });
        }
        for _ in 0..input.int() {
            ticks.push(input.tick());
        }
        for _ in 0..input.int() {
            fizz.push(input.pos());
        }
        let view = |x, y, z| {
            (x <= max_x).then(|| {
                blocks
                    .get(&[x, y, z])
                    .copied()
                    .unwrap_or(if y < 65 { stone } else { air })
            })
        };
        let state = fluids.state(blocks[&POS]).unwrap();
        let tick = FluidTick::new(POS, state.kind, 0);
        let actual = fluids
            .tick(
                registry,
                &settings,
                tick,
                &mut LegacyRandomSource::new(900 + i64::from(index)),
                view,
            )
            .unwrap();
        assert_eq!(actual.changes, changes, "case {index} changes");
        assert_eq!(actual.ticks, ticks, "case {index} schedules");
        assert_eq!(actual.fizz, fizz, "case {index} fizz");
        assert_eq!(
            fluids.flow(registry, POS, view).unwrap(),
            flow,
            "case {index} flow"
        );
    }
    assert!(input.0.is_empty());
}

fn currents(registry: &RegistrySnapshot, fluids: &Fluids, bytes: &[u8]) {
    use rustolia::registry::CollisionBox;
    fn vector(input: &mut Reader<'_>) -> [f64; 3] {
        std::array::from_fn(|_| f64::from_be_bytes(input.bytes()))
    }
    let air = registry.default_block_state("minecraft:air").unwrap();
    let stone = registry.default_block_state("minecraft:stone").unwrap();
    let mut input = Reader(bytes);
    let count = input.int();
    assert_eq!(count, 180);
    let mut changed = 0;
    for i in 0..count {
        let limit = input.int();
        let fast_lava = input.flag();
        let mut blocks = HashMap::new();
        for _ in 0..input.int() {
            blocks.insert(input.pos(), input.int() as u32);
        }
        for k in 0..3 {
            let bounds = CollisionBox {
                min: vector(&mut input),
                max: vector(&mut input),
            };
            let body = FluidBody {
                bounds,
                eye_y: f64::from_be_bytes(input.bytes()),
            };
            let old = vector(&mut input);
            let current = fluids
                .contact(registry, body, |x, y, z| {
                    (x <= limit).then(|| {
                        *blocks
                            .get(&[x, y, z])
                            .unwrap_or(if y < 65 { &stone } else { &air })
                    })
                })
                .unwrap();
            assert_eq!(current.present(), input.flag(), "fluid at {i}/{k}");
            for kind in [FluidKind::Water, FluidKind::Lava] {
                assert_eq!(
                    current.depth(kind),
                    f64::from_be_bytes(input.bytes()),
                    "depth {i}/{k} {kind:?}"
                );
                assert_eq!(
                    current.eyes_inside(kind),
                    input.flag(),
                    "eyes at {i}/{k} {kind:?}"
                );
            }
            let next = current.push(old, k == 2, fast_lava);
            let expected = vector(&mut input);
            changed += usize::from(expected != old);
            for (a, b) in next.into_iter().zip(expected) {
                assert!(
                    (a - b).abs() < 1e-13,
                    "current {i}/{k} {next:?} vs {expected:?}"
                );
            }
        }
    }
    assert!(
        changed > 30,
        "expected moving fluids, got {changed} changes"
    );
    assert!(input.0.is_empty());
}
