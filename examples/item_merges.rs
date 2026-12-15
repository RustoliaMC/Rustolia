//! Compare one due item merge pass to the former all-pairs loop.
//! Run with cargo run --locked --release --example item_merges.
use rustolia::drops::{DropSettings, GroundItem, merge_neighbors};
use rustolia::player_data::Item;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::hint::black_box;
use std::time::Instant;

type Batch = Vec<(GroundItem, bool)>;

fn original(items: &mut [(GroundItem, bool)], registry: &RegistrySnapshot) {
    let settings = DropSettings::default();
    items.sort_by_key(|(item, _)| item.id());
    for i in 0..items.len() {
        let (before, rest) = items.split_at_mut(i);
        let ((item, due), after) = rest.split_first_mut().unwrap();
        if !*due || item.is_removed() {
            continue;
        }
        for (other, _) in before.iter_mut().chain(after) {
            item.try_merge(other, &settings, registry).unwrap();
            if item.is_removed() {
                break;
            }
        }
    }
}

fn fixture(registry: &RegistrySnapshot, count: i32, spacing: f64) -> Batch {
    (0..count)
        .rev()
        .map(|i| {
            let pos = [
                f64::from(i % 32) * spacing - 32.,
                64.,
                f64::from(i / 32) * spacing - 32.,
            ];
            let drop = GroundItem::new(
                i + 1,
                i128::from(i + 1).to_be_bytes(),
                Item::new("minecraft:stone", 1).unwrap(),
                pos,
                [0.; 3],
                registry,
            )
            .unwrap();
            (drop, true)
        })
        .collect()
}

fn main() {
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    println!("layout,items,survivors,scan_us,indexed_us");
    for (case, spacing) in [("pile", 0.), ("close", 0.5), ("spread", 2.)] {
        for count in [32, 256, 1024] {
            let input = fixture(&registry, count, spacing);
            let mut times = [[0.; 11]; 2];
            let mut expected = None;
            for round in 0..13 {
                for mode in [round % 2, 1 - round % 2] {
                    let mut items = input.clone();
                    let start = Instant::now();
                    if mode == 0 {
                        original(&mut items, &registry);
                    } else {
                        merge_neighbors(
                            &mut items,
                            &DropSettings::default(),
                            &registry,
                            |_| unreachable!(),
                        )
                        .unwrap();
                    }
                    black_box(&items);
                    let us = start.elapsed().as_secs_f64() * 1e6;
                    if round >= 2 {
                        times[mode][round - 2] = us;
                    }
                    let result = items
                        .iter()
                        .filter_map(|(drop, _)| Some((drop.id(), drop.item()?.count)))
                        .collect::<Vec<_>>();
                    assert_eq!(expected.get_or_insert_with(|| result.clone()), &result);
                }
            }
            let [scan, indexed] = times.map(|mut t| {
                t.sort_by(f64::total_cmp);
                t[5]
            });
            println!(
                "{case},{count},{},{scan:.2},{indexed:.2}",
                expected.unwrap().len()
            );
        }
    }
}
