//! Replay ObserverTrace.java in one owner dispatch per signal setting. No
//! automatic tick can interleave with the trace's explicit block ticks.
use super::*;
use std::fmt::Write;

const AT: Pos = [48, 100, 48];

fn pos(text: &str) -> Pos {
    let mut fields = text.split(',');
    [(); 3].map(|_| fields.next().unwrap().parse().unwrap())
}

fn key([x, y, z]: Pos) -> String {
    format!("{x},{y},{z}")
}

fn trace() -> String {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("observer.txt");
    let gradle = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    };
    let output = std::process::Command::new(gradle)
        .args([
            "--quiet",
            "--no-configuration-cache",
            "--console=plain",
            "-I",
            "parity/redstone/Observer.gradle",
            ":canvas-server:rustoliaObserver",
        ])
        .arg(format!("-PrustoliaTrace={}", path.display()))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(path).unwrap()
}

fn pending(chunks: &Chunks, keys: &[ChunkPos]) -> String {
    let mut saved = Vec::new();
    for &cell in keys {
        let loaded = &chunks[&cell];
        let data = loaded.chunk.read().unwrap();
        for (i, entry) in data.block_ticks().unwrap().iter().enumerate() {
            let tick = ticks::Tick::read(cell, entry).unwrap();
            assert_eq!(tick.priority, 0);
            saved.push((loaded.circuit.orders[i], tick));
        }
    }
    saved.sort_unstable_by_key(|&(order, _)| order);
    let mut out = String::new();
    for (_, tick) in saved {
        let name = tick.name.strip_prefix("minecraft:").unwrap();
        write!(out, "{}:{name}:{} ", key(tick.pos), tick.delay).unwrap();
    }
    out
}

#[derive(Default)]
struct Votes {
    veto: i32,
    events: Vec<String>,
}

fn replay(disabled: bool, lines: String) {
    let votes = Arc::new(Mutex::new(Votes::default()));
    let listener = votes.clone();
    let events: RedstoneEvents = Arc::new(move |event| {
        assert!(event.owner.owns(chunk(event.pos)));
        let mut votes = listener.lock().unwrap();
        let (old, next) = (event.old_current, event.new_current);
        let decision = if event.pos == AT && next == votes.veto {
            7
        } else {
            next
        };
        votes
            .events
            .push(format!("{}:{old}:{next}:{decision}", key(event.pos)));
        decision
    });
    let tmp = tempfile::tempdir().unwrap();
    let (world, executor) = with_events(tmp.path(), disabled, Some(events));
    let (_view, _) = world.watch(CENTER).unwrap();
    let circuit = world.circuit.clone();
    let ground = world.ground.clone();
    let result = world
        .call(CENTER, move |chunks| {
            // Surface a failed comparison on the test thread without unwinding
            // through the executor and obscuring the differing trace row.
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let sim = circuit.get().unwrap();
                let items = ground.get().unwrap();
                let keys = [
                    ChunkPos::new(2, 2),
                    ChunkPos::new(2, 3),
                    ChunkPos::new(3, 2),
                    ChunkPos::new(3, 3),
                ];
                let empty = keys.map(|k| chunks[&k].chunk.read().unwrap().clone());
                let mut probes = Vec::new();
                let mut cases = 0;
                let mut frames = 0;
                let mut total = 0;
                for (n, line) in lines.lines().enumerate() {
                    if let Some(initial) = line.strip_prefix("case ") {
                        cases += 1;
                        for (k, data) in keys.into_iter().zip(&empty) {
                            let loaded = chunks.get_mut(&k).unwrap();
                            loaded.replace(data.clone());
                            loaded.circuit = Queue::default();
                        }
                        probes.clear();
                        let mut fields = initial.split_whitespace();
                        votes.lock().unwrap().veto = fields.next().unwrap().parse().unwrap();
                        for cell in fields {
                            let (p, id) = cell.split_once(':').unwrap();
                            let at @ [x, y, z] = pos(p);
                            let mut data = chunks[&chunk(at)].chunk.write().unwrap();
                            Arc::make_mut(&mut data)
                                .set_block(x, y, z, sim.state(id.parse().unwrap()))
                                .unwrap();
                            probes.push(at);
                        }
                        continue;
                    }
                    let (action, expected) = line.split_once('|').unwrap();
                    if action == "tick" {
                        sim.run_active(chunks, items, keys.to_vec(), Vec::new())
                            .unwrap();
                    } else if let Some(p) = action.strip_prefix("shape ") {
                        sim.apply(chunks, items, &[Action::Shape(pos(p))], None)
                            .unwrap();
                    } else {
                        let id = action.strip_prefix("edit ").unwrap().parse().unwrap();
                        let old = sim.read(chunks, AT);
                        let [x, y, z] = AT;
                        Arc::make_mut(&mut chunks[&chunk(AT)].chunk.write().unwrap())
                            .set_block(x, y, z, sim.state(id))
                            .unwrap();
                        sim.notify(chunks, items, AT, old).unwrap();
                    }
                    frames += 1;
                    let mut actual = String::new();
                    for &cell in &probes {
                        write!(actual, "{} ", sim.read(chunks, cell).unwrap()).unwrap();
                    }
                    let events = std::mem::take(&mut votes.lock().unwrap().events);
                    total += events.len();
                    write!(actual, "|{}|{}", pending(chunks, &keys), events.join(" ")).unwrap();
                    assert_eq!(
                        actual,
                        expected,
                        "disabled={disabled} case={cases} row={} {action}",
                        n + 1
                    );
                }
                assert_eq!(
                    (cases, frames, total),
                    (49, 1223, if disabled { 192 } else { 300 })
                );
            }))
        })
        .unwrap();
    executor.shutdown().unwrap();
    if let Err(error) = result {
        std::panic::resume_unwind(error);
    }
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas and the vanilla registry snapshot"]
fn observer_placement_chains_pulses_and_vetoes_match_canvas() {
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let data = trace();
    let mut groups = data.split("disabled ");
    let mut count = 0;
    for row in groups.next().unwrap().lines() {
        let mut fields = row.strip_prefix("place ").unwrap().split_whitespace();
        let rotation = [(); 2].map(|_| fields.next().unwrap().parse().unwrap());
        let placed = crate::redstone::placement::observer(rotation);
        assert_eq!(
            registry.block_id(&placed),
            Some(fields.next().unwrap().parse().unwrap()),
            "rotation {rotation:?}"
        );
        count += 1;
    }
    assert_eq!(count, 637);
    for disabled in [false, true] {
        let (flag, lines) = groups.next().unwrap().split_once('\n').unwrap();
        assert_eq!(flag.trim(), disabled.to_string());
        replay(disabled, lines.to_owned());
    }
    assert_eq!(groups.next(), None);
}
