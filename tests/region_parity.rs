//! Compare topology at every serial operation against the patched Canvas class.
//! Run ./gradlew applyAllPatches first, then cargo test --test region_parity -- --ignored.

use rustolia::data::{DataKey, RegionData};
use rustolia::region::{ChunkPos, RegionChange, RegionId, RegionState, Regionizer};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

fn state_name(state: RegionState) -> &'static str {
    match state {
        RegionState::Ready => "READY",
        RegionState::Ticking => "TICKING",
        RegionState::Transient => "TRANSIENT",
        RegionState::Dead => "DEAD",
    }
}

// Synthetic clocks let us exercise both release orders without starting workers.
struct Payload {
    handles: HashMap<RegionId, (i64, RegionData)>,
    deadlines: DataKey<Vec<(ChunkPos, i64)>>,
}

impl Payload {
    fn new() -> Self {
        Self {
            handles: HashMap::new(),
            deadlines: DataKey::new(
                |_| Vec::<(ChunkPos, i64)>::new(),
                |from, to, offset| {
                    for (pos, due) in from {
                        to.push((pos, due.wrapping_add(offset)));
                    }
                },
                |from, children| {
                    for (pos, due) in from {
                        if let Some(child) = children.at(pos) {
                            child.push((pos, due));
                        }
                    }
                },
            ),
        }
    }

    fn apply(&mut self, map: &Regionizer, changes: Vec<RegionChange>) {
        for change in changes {
            match change {
                RegionChange::Created(id) => {
                    self.handles.insert(id, (0, RegionData::new(id)));
                }
                RegionChange::Inactive(_) => {}
                RegionChange::Merged { from, into } => {
                    let (old_tick, source) = self.handles.remove(&from).unwrap();
                    let (tick, target) = self.handles.get_mut(&into).unwrap();
                    target.merge(source, tick.wrapping_sub(old_tick));
                }
                RegionChange::Split { from, into } => {
                    let (tick, parent) = self.handles.remove(&from).unwrap();
                    for (id, child) in parent.split(map, &into) {
                        self.handles.insert(id, (tick, child));
                    }
                }
                RegionChange::Destroyed(id) => {
                    self.handles.remove(&id).unwrap();
                }
            }
        }
        assert_eq!(map.region_ids().len(), self.handles.len());
    }

    fn snapshot(&self, id: RegionId) -> String {
        let (tick, data) = &self.handles[&id];
        let mut items: Vec<_> = data
            .get(&self.deadlines)
            .into_iter()
            .flatten()
            .map(|(pos, due)| format!("{},{}={due}", pos.x, pos.z))
            .collect();
        items.sort_unstable();
        format!("/{tick}/[{}]", items.join(", "))
    }
}

// Region IDs, merge survivor choice and map iteration order are not API invariants.
// Sorting by contents preserves each region's exact partition, including empty buffers.
fn snapshot(map: &Regionizer, payload: Option<&Payload>) -> String {
    let mut regions = Vec::new();
    for id in map.region_ids() {
        let mut chunks: Vec<_> = map.chunks(id).map(ChunkPos::packed).collect();
        let mut sections: Vec<_> = map.section_keys(id).collect();
        for &key in &sections {
            let p = ChunkPos::from_packed(key);
            let origin = ChunkPos::new(p.x << map.section_shift(), p.z << map.section_shift());
            assert_eq!(map.owner(origin), Some(id), "owner of {origin:?}");
        }
        chunks.sort_unstable();
        sections.sort_unstable();
        let center = map
            .center_chunk(id)
            .map_or_else(|| "-".to_string(), |c| c.packed().to_string());
        let dead = map.dead_section_fraction(id).unwrap().to_bits();
        let state = state_name(map.state(id));
        let data = payload.map_or_else(String::new, |payload| payload.snapshot(id));
        regions.push(format!(
            "{chunks:?}/{sections:?}/{center}/{dead}/{state}{data}"
        ));
    }
    regions.sort_unstable();
    format!("[{}]", regions.join("|"))
}

enum Step {
    Grid(i32),
    DataGrid(i32),
    Seed(i32, i32, i64, i64),
    Load(i32, i32),
    Unload(i32, i32),
    Begin(i32, i32),
    Finish(i32, i32),
    Release,
}

impl Step {
    fn apply(self, map: &mut Regionizer, payload: &mut Option<Payload>) -> (String, String) {
        let mut result = String::new();
        let mut changes = Vec::new();
        let command = match self {
            Self::Grid(shift) => {
                *map = Regionizer::new(shift);
                *payload = None;
                format!("grid {shift}")
            }
            Self::DataGrid(shift) => {
                *map = Regionizer::new(shift);
                *payload = Some(Payload::new());
                format!("data {shift}")
            }
            Self::Seed(x, z, tick, delay) => {
                let pos = ChunkPos::new(x, z);
                let payload = payload.as_mut().unwrap();
                let (clock, data) = payload.handles.get_mut(&map.owner(pos).unwrap()).unwrap();
                *clock = tick;
                data.get_or_create(&payload.deadlines)
                    .push((pos, tick.wrapping_add(delay)));
                format!("seed {x} {z} {tick} {delay}")
            }
            Self::Load(x, z) => {
                changes = map.add_chunk(ChunkPos::new(x, z)).unwrap();
                format!("load {x} {z}")
            }
            Self::Unload(x, z) => {
                map.remove_chunk(ChunkPos::new(x, z)).unwrap();
                format!("unload {x} {z}")
            }
            Self::Begin(x, z) => {
                let id = map.owner(ChunkPos::new(x, z)).unwrap();
                result = format!("{} ", map.begin_tick(id).unwrap());
                format!("begin {x} {z}")
            }
            Self::Finish(x, z) => {
                let id = map.owner(ChunkPos::new(x, z)).unwrap();
                assert_eq!(map.state(id), RegionState::Ticking);
                changes = map.end_tick(id).unwrap();
                // A handle can now be transient or already retired by a split.
                let state = map.state(id);
                result = format!("{} {} ", state == RegionState::Ready, state_name(state));
                format!("finish {x} {z}")
            }
            Self::Release => {
                for id in map.region_ids().collect::<Vec<_>>() {
                    changes.extend(map.end_tick(id).unwrap());
                }
                "release".to_string()
            }
        };
        if let Some(payload) = payload {
            payload.apply(map, changes);
        }
        result.push_str(&snapshot(map, payload.as_ref()));
        (command, result)
    }
}

fn steps() -> Vec<Step> {
    use Step::*;
    let mut steps = vec![
        // Bridge two distant regions, remove the bridge, split, then retire.
        Grid(4),
        Load(0, 0),
        Load(96, 0),
        Load(48, 0),
        Unload(48, 0),
        Release,
        Unload(0, 0),
        Unload(96, 0),
        Release,
        // Negative coordinates and two chunks in one section. Revive before cleanup.
        Load(-1, -1),
        Load(-16, -16),
        Unload(-1, -1),
        Unload(-16, -16),
        Load(-1, -1),
        Release,
        // Four-way bridge near the minimum section threshold.
        Grid(2),
        Load(-20, -20),
        Load(-20, 20),
        Load(20, -20),
        Load(20, 20),
        Load(0, 0),
        Unload(0, 0),
        Release,
        Load(24, 20),
        Release,
        // A single chunk with the largest default buffer.
        Grid(0),
        Load(0, 0),
        Unload(0, 0),
        Release,
    ];

    // Both owners are ticking. The bridge must wait for both before ticking.
    for (first, last) in [(0, 96), (96, 0)] {
        steps.extend([
            Grid(4),
            Load(0, 0),
            Load(96, 0),
            Begin(0, 0),
            Begin(96, 0),
            Begin(0, 0), // already ticking
            Load(48, 0),
            Begin(48, 0), // transient bridge
            Finish(first, 0),
            Begin(first, 0), // still waiting for the other owner
            Finish(last, 0),
            Begin(48, 0),
            Finish(first, 0),
            Unload(48, 0),
            Release,
        ]);
    }
    steps.extend([
        // Only one side ticks. The previously ready neighbour must deactivate.
        Grid(4),
        Load(0, 0),
        Load(96, 0),
        Begin(0, 0),
        Load(48, 0),
        Begin(96, 0),
        Finish(0, 0),
        // Expanding an existing buffer creates a transient with no chunks.
        Grid(4),
        Load(0, 0),
        Begin(0, 0),
        Load(16, 0),
        Begin(32, 0),
        Unload(16, 0),
        Finish(0, 0),
        // A bridge removed before release forces a split below the size threshold.
        Grid(3),
        Load(0, 0),
        Load(48, 0),
        Begin(0, 0),
        Begin(48, 0),
        Load(24, 0),
        Unload(24, 0),
        Finish(0, 0),
        Finish(48, 0),
        Begin(0, 0),
        Begin(48, 0),
        Finish(0, 0),
        Finish(48, 0),
        // The middle region absorbs two bridges, then forwards two dependencies.
        Grid(4),
        Load(0, 0),
        Load(96, 0),
        Load(192, 0),
        Begin(0, 0),
        Begin(96, 0),
        Begin(192, 0),
        Load(48, 0),
        Load(144, 0),
        Finish(96, 0),
        Begin(48, 0),
        Finish(0, 0),
        Finish(192, 0),
        // The last live chunk disappears during a tick.
        Grid(4),
        Load(-16, -16),
        Begin(-16, -16),
        Unload(-16, -16),
        Finish(-16, -16),
    ]);

    // Reproducible mixed loads, removals and releases on both sides of zero.
    let mut seed = 0x93af_1bcd_u32;
    for shift in [2, 3, 4, 5] {
        steps.push(Grid(shift));
        let mut loaded = BTreeSet::new();
        for i in 0..120 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let x = ((seed >> 16) % 9) as i32 * 24 - 97;
            let z = ((seed >> 24) % 7) as i32 * 24 - 72;
            steps.push(if loaded.insert((x, z)) {
                Load(x, z)
            } else {
                loaded.remove(&(x, z));
                Unload(x, z)
            });
            if i % 5 == 4 {
                steps.push(Release);
            }
        }
        steps.extend(loaded.into_iter().map(|(x, z)| Unload(x, z)));
        steps.push(Release);
    }
    steps
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn serial_topology_matches_canvas() {
    compare_trace("regions.txt", steps());
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn region_data_matches_canvas() {
    use Step::*;
    let mut steps = vec![
        // Either ready owner can survive. Equal clocks keep snapshots comparable.
        DataGrid(4),
        Load(-1, -1),
        Load(95, -1),
        Seed(-1, -1, 9, 15),
        Seed(-32, -1, 9, 11), // empty west buffer
        Seed(95, -1, 9, 9),
        Load(47, -1),
        Seed(47, -1, 9, 23),
        Unload(47, -1),
        Release,
    ];
    for (first, last) in [(-1, 95), (95, -1)] {
        steps.extend([
            DataGrid(4),
            Load(-1, -1),
            Load(95, -1),
            Seed(-1, -1, 21, 7),
            Seed(-32, -1, 21, 12),
            Seed(95, -1, 5, 41),
            Begin(-1, -1),
            Begin(95, -1),
            Load(47, -1),
            Seed(47, -1, 0, 17),
            Finish(first, -1), // first owner absorbs bridge and waits
            Unload(47, -1),
            Finish(last, -1), // merge and split on the same release
            Unload(-1, -1),
            Release,
        ]);
    }
    compare_trace("region-data.txt", steps);
}

fn compare_trace(name: &str, steps: Vec<Step>) {
    let mut map = Regionizer::default();
    let mut payload = None;
    let mut trace = String::new();
    let mut expected = Vec::new();
    for step in steps {
        let (command, result) = step.apply(&mut map, &mut payload);
        trace.push_str(&command);
        trace.push('\n');
        expected.push(result);
    }

    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::write(&file, &trace).unwrap();
    // Both tests build the same Gradle outputs.
    static GRADLE: Mutex<()> = Mutex::new(());
    let guard = GRADLE.lock().unwrap();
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
        "parity/regions/trace.gradle",
        ":canvas-server:rustoliaRegionTrace",
    ])
    .arg(format!("-PrustoliaTrace={}", file.display()))
    .output()
    .expect("start Gradle wrapper");
    drop(guard);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "Canvas driver failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let actual: Vec<_> = stdout
        .lines()
        .filter_map(|s| s.strip_prefix("TRACE "))
        .collect();
    assert_eq!(actual.len(), expected.len(), "one Canvas snapshot per step");
    for (i, command) in trace.lines().enumerate() {
        assert_eq!(
            expected[i],
            actual[i],
            "step {} ({command}) in {}",
            i + 1,
            file.display()
        );
    }
}
