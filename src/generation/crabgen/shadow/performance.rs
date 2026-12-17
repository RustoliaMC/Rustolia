//! C07 single-worker stage costs, independent of live request and tick metrics.
//! Use the same 26.3 reports, registry and pilot capture as the shadow checks.

use super::*;
use crabgen_engine::QuartChunk;
use std::{
    hint::black_box,
    time::{Duration, Instant},
};

const SEED: i64 = 12345;
const TRIAL: ChunkPos = ChunkPos::new(1022, 1029);
const AT: Position = Position(TRIAL.x, TRIAL.z);
const WARMUP: usize = 3;
const SAMPLES: usize = 41;

#[derive(Default)]
struct Samples(Vec<Duration>);

impl Samples {
    fn measure<T>(&mut self, operation: impl FnOnce() -> T) -> T {
        let start = Instant::now();
        let result = black_box(operation());
        let elapsed = start.elapsed();
        self.0.push(elapsed);
        result
    }

    // Nearest-rank percentiles. Throughput includes just the timed stage,
    // excluding validation, fixture I/O, other stages and output destruction.
    fn report(mut self, label: &str, warmup: usize, count: usize) {
        let samples = &mut self.0[warmup..];
        assert_eq!(samples.len(), count);
        samples.sort_unstable();
        let total = samples.iter().sum::<Duration>().as_secs_f64();
        let micros = |p: usize| samples[(count * p).div_ceil(100) - 1].as_secs_f64() * 1e6;
        let rate = if total > 0.0 {
            format!("{:.2}", count as f64 / total)
        } else {
            "below-clock-resolution".to_owned()
        };
        eprintln!(
            "C07 {label} n={count} warmup={warmup} median_us={:.3} p95_us={:.3} calls_per_s={rate}",
            micros(50),
            micros(95),
        );
    }
}

fn measure_structures(provider: &Provider) -> io::Result<References> {
    // This window includes empty owners. Report it separately from the
    // repeated, known-positive chamber owner to expose the workload mix.
    let mut starts = Samples::default();
    let mut owners = Vec::with_capacity(289);
    for at in AT.start_window().map_err(invalid)? {
        let owner = starts
            .measure(|| provider.world.structure_starts(at))
            .map_err(invalid)?;
        assert_eq!(owner.position(), at);
        owners.push(owner);
    }
    let accepted: usize = owners.iter().map(|owner| owner.starts().len()).sum();
    assert!(accepted > 0);
    eprintln!("C07 owners={} accepted_starts={accepted}", owners.len());
    starts.report("starts_mixed_owners", 0, 289);

    let borrowed: Vec<_> = owners.iter().collect();
    let mut positive = Samples::default();
    let mut links = Samples::default();
    let mut cached = Samples::default();
    // Populate the actual host owner cache before measuring its reuse.
    let expected = provider.references(AT)?.expect("enabled structures");
    assert_eq!(expected.position(), AT);
    assert_eq!(
        expected.entries()["minecraft:trial_chambers"],
        [TRIAL.packed()]
    );
    for _ in 0..WARMUP + SAMPLES {
        let owner = positive
            .measure(|| provider.world.structure_starts(AT))
            .map_err(invalid)?;
        assert!(!owner.starts().is_empty());
        let direct = links
            .measure(|| {
                provider
                    .world
                    .structure_references_if_invariant(AT, &borrowed)
            })
            .map_err(invalid)?;
        let via_host = cached
            .measure(|| provider.references(AT))?
            .expect("enabled structures");
        assert_eq!(direct.position(), AT);
        assert_eq!(direct.entries(), expected.entries());
        assert_eq!(via_host.entries(), expected.entries());
    }
    assert_eq!(provider.completed_owners.load(Relaxed), 289);
    positive.report("starts_chamber_owner", WARMUP, SAMPLES);
    links.report("references_supplied_owners", WARMUP, SAMPLES);
    cached.report("references_including_warm_host_lookups", WARMUP, SAMPLES);
    Ok(expected)
}

fn check_volume(actual: &CarvedVolume, expected: &CarvedVolume) {
    assert_eq!(actual.cells.states.len(), VOLUME);
    assert_eq!(actual.cells.updates.len(), VOLUME);
    assert_eq!(actual.biomes.len(), 24);
    assert!(actual.cells.states == expected.cells.states);
    assert!(actual.cells.updates == expected.cells.updates);
    assert!(actual.biomes == expected.biomes);
}

fn measure_terrain(
    request: &mut Request<'_>,
    references: Option<&References>,
    baseline: &Inputs,
) -> io::Result<()> {
    let positions = AT.biome_window().map_err(invalid)?;
    let mut biomes = Samples::default();
    let mut terrain = Samples::default();
    let mut conversion = Samples::default();
    let mut copy = Samples::default();
    for _ in 0..WARMUP + SAMPLES {
        let mut neighbors = Vec::with_capacity(9);
        for at in positions {
            let quarts = biomes
                .measure(|| request.worker.biomes(at))
                .map_err(invalid)?;
            assert_eq!(quarts.position(), at);
            assert_eq!(quarts.sections().len(), 24);
            neighbors.push(quarts);
        }
        let neighbors: [QuartChunk; 9] = neighbors.try_into().unwrap();
        let inputs = neighbors.each_ref();
        let raw = terrain
            .measure(|| match references {
                Some(links) => request.worker.terrain_with_references(AT, inputs, links),
                None => request.worker.terrain(AT, inputs),
            })
            .map_err(invalid)?;
        let mapped = conversion.measure(|| request.convert_terrain(TRIAL, raw))?;
        // Match ore::replay_window's initial allocation from a shared Arc.
        // Keep the original strong reference alive so this is a real copy.
        let retained = Arc::clone(&mapped.volume);
        let private = copy.measure(|| Arc::unwrap_or_clone(retained));
        check_volume(&mapped.volume, &baseline.volume);
        check_volume(&private, &baseline.volume);
        assert_eq!(mapped.floor, baseline.floor);
        assert_eq!(mapped.marks, baseline.marks);
    }
    biomes.report("biomes_per_quart_chunk", WARMUP * 9, SAMPLES * 9);
    terrain.report("terrain_supplied_inputs", WARMUP, SAMPLES);
    conversion.report("adapter_convert_terrain", WARMUP, SAMPLES);
    copy.report("private_carved_volume_copy", WARMUP, SAMPLES);
    Ok(())
}

#[test]
#[ignore = "requires the 26.3 registry, reports, pilot.bin and companion tables"]
fn host_stage_costs_with_and_without_structures() -> io::Result<()> {
    let controls = Controls::load();
    for structures in [false, true] {
        let provider = Provider::open(
            &controls.data,
            &controls.registry,
            SEED,
            1 + u128::from(structures),
            structures,
        )?;
        eprintln!(
            "C07 version={VERSION} seed={SEED} target={TRIAL:?} structures={structures} workers=1"
        );
        let mut request = provider.worker();
        let references = if structures {
            Some(measure_structures(&provider)?)
        } else {
            assert!(provider.references(AT)?.is_none());
            let mut raw = capture(&controls.root, "pilot", 0);
            assert_eq!(
                controls.check(&mut raw, &mut request, SEED, ChunkPos::new(1024, 1024)),
                11
            );
            assert_eq!(raw.read(&mut [0])?, 0);
            eprintln!("C07 structure starts and references disabled");
            None
        };
        let baseline = request.carve(TRIAL)?;
        assert!(
            baseline
                .floor
                .ocean
                .iter()
                .chain(&baseline.floor.surface)
                .all(|y| (-64..=320).contains(y))
        );
        assert!(
            baseline
                .volume
                .cells
                .states
                .windows(2)
                .any(|s| s[0] != s[1])
        );
        measure_terrain(&mut request, references.as_ref(), &baseline)?;
    }
    Ok(())
}
