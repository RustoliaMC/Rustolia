//! Optional codec benchmark built outside the Rustolia workspace.
//! Both libraries receive identical, uncompressed, named Java NBT bytes.
use pumpkin_nbt::{Nbt, deserializer::NbtReadHelperJava};
use rustolia::{
    nbt::{self, Limits},
    player_data::{PlayerData, PlayerPose},
    region::ChunkPos,
    storage,
};
use std::{hint::black_box, io::Cursor, time::Instant};

fn pumpkin(bytes: &[u8]) -> Nbt {
    let mut cursor = Cursor::new(bytes);
    let root = Nbt::read(&mut NbtReadHelperJava::new(&mut cursor)).unwrap();
    assert_eq!(cursor.position(), bytes.len() as u64);
    root
}

fn rustolia(bytes: &[u8]) -> nbt::Compound {
    nbt::read_file(bytes, Limits::uncompressed()).unwrap()
}

fn elapsed<T>(iterations: usize, mut work: impl FnMut() -> T) -> f64 {
    let start = Instant::now();
    for _ in 0..iterations {
        black_box(work());
    }
    start.elapsed().as_secs_f64() * 1e6 / iterations as f64
}

fn run(label: &str, bytes: Vec<u8>, iterations: usize) {
    let expected = rustolia(&bytes);
    let encoded = pumpkin(&bytes).write();
    // Compound order may differ. Check cross-decoding before timing.
    assert_eq!(expected, rustolia(&encoded));
    assert_eq!(
        rustolia(&pumpkin(&nbt::write_file(&expected).unwrap()).write()),
        expected
    );
    for roundtrip in [false, true] {
        let mut times = [vec![], vec![]];
        for round in 0..12 {
            for index in [round % 2, 1 - round % 2] {
                let time = match (index, roundtrip) {
                    (0, false) => elapsed(iterations, || rustolia(black_box(&bytes))),
                    (1, false) => elapsed(iterations, || pumpkin(black_box(&bytes))),
                    (0, true) => elapsed(iterations, || {
                        nbt::write_file(&rustolia(black_box(&bytes))).unwrap()
                    }),
                    (1, true) => elapsed(iterations, || pumpkin(black_box(&bytes)).write()),
                    _ => unreachable!(),
                };
                if round >= 2 {
                    times[index].push(time);
                }
            }
        }
        let [a, b] = times.map(|mut measurements| {
            measurements.sort_by(f64::total_cmp);
            (measurements[4] + measurements[5]) / 2.
        });
        println!(
            "{label},{},{},{iterations},{a:.3},{b:.3}",
            bytes.len(),
            if roundtrip { "roundtrip" } else { "decode" }
        );
    }
}

fn main() {
    let mut player = PlayerData::new_creative(
        "Benchmark",
        [42; 16],
        PlayerPose {
            pos: [40.5, 64., 40.5],
            grounded: true,
            ..Default::default()
        },
    )
    .unwrap();
    for i in 0..36 {
        player
            .set_inventory(i, Some("minecraft:stone"), (i + 1) as u8)
            .unwrap();
    }
    println!("fixture,bytes,operation,iterations,rustolia_us,pumpkin_us");
    run("inventory", nbt::write_file(player.as_nbt()).unwrap(), 2000);
    let wide: nbt::Compound = (0..256)
        .map(|i| (format!("field_{i}"), nbt::Tag::Int(i)))
        .collect();
    run("wide", nbt::write_file(&wide).unwrap(), 650);
    let mut chunk = storage::flat_chunk(ChunkPos::new(2, 2));
    run("flat", nbt::write_file(&chunk.to_nbt()).unwrap(), 500);
    for y in -5..=20 {
        chunk
            .set_section_light(
                y,
                Some(vec![0; 2048]),
                Some(vec![if y >= 4 { 255 } else { 0 }; 2048]),
            )
            .unwrap();
    }
    run("lit", nbt::write_file(&chunk.to_nbt()).unwrap(), 350);
}
