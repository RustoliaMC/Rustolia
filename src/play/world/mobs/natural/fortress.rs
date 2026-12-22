//! Resolve structure references before attaching chunks to the tick worker.
use super::*;

type Bounds = [i32; 6];

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(in crate::play::world) enum SpawnStructure {
    AncientCity,
    Fortress,
    Monument,
    Outpost,
    SwampHut,
    TrialChambers,
}

impl SpawnStructure {
    fn id(self) -> &'static str {
        match self {
            Self::AncientCity => "minecraft:ancient_city",
            Self::Fortress => "minecraft:fortress",
            Self::Monument => "minecraft:monument",
            Self::Outpost => "minecraft:pillager_outpost",
            Self::SwampHut => "minecraft:swamp_hut",
            Self::TrialChambers => "minecraft:trial_chambers",
        }
    }

    fn for_dimension(dimension: BuiltinDimension) -> &'static [Self] {
        match dimension {
            BuiltinDimension::Overworld => &[
                Self::AncientCity,
                Self::Monument,
                Self::Outpost,
                Self::SwampHut,
                Self::TrialChambers,
            ],
            BuiltinDimension::Nether => &[Self::Fortress],
            BuiltinDimension::End => &[],
        }
    }

    fn starts(self, chunk: &ChunkData) -> impl Iterator<Item = ChunkPos> {
        let pos = chunk.pos();
        chunk
            .structure_references(self.id())
            .iter()
            .copied()
            .map(ChunkPos::from_packed)
            .filter(move |start| pos.x.abs_diff(start.x) <= 8 && pos.z.abs_diff(start.z) <= 8)
    }
}

pub(in crate::play::world) struct SpawnBounds {
    pub kind: SpawnStructure,
    outer: Bounds,
    pieces: Vec<Bounds>,
}

impl SpawnBounds {
    fn new(kind: SpawnStructure, pieces: Vec<Bounds>) -> Option<Self> {
        let mut outer = *pieces.first()?;
        for piece in &pieces[1..] {
            for axis in 0..3 {
                outer[axis] = outer[axis].min(piece[axis]);
                outer[axis + 3] = outer[axis + 3].max(piece[axis + 3]);
            }
        }
        if matches!(kind, SpawnStructure::AncientCity | SpawnStructure::Outpost) {
            for axis in 0..3 {
                outer[axis] = outer[axis].saturating_sub(12);
                outer[axis + 3] = outer[axis + 3].saturating_add(12);
            }
        }
        Some(Self {
            kind,
            outer,
            pieces,
        })
    }

    pub fn contains(&self, point: [i32; 3], nether_bricks_below: bool) -> bool {
        let inside = |bb: &Bounds| (0..3).all(|i| (bb[i]..=bb[i + 3]).contains(&point[i]));
        inside(&self.outer)
            && match self.kind {
                SpawnStructure::Fortress if nether_bricks_below => true,
                SpawnStructure::Fortress
                | SpawnStructure::SwampHut
                | SpawnStructure::TrialChambers => self.pieces.iter().any(inside),
                _ => true,
            }
    }
}

pub(in crate::play::world) fn spawn_bounds(
    columns: HashMap<ChunkPos, Arc<ChunkData>>,
    dimension: BuiltinDimension,
    seed: Option<i64>,
    mut read_starts: impl FnMut(&mut HashMap<ChunkPos, Arc<ChunkData>>, &[ChunkPos]) -> io::Result<()>,
) -> io::Result<HashMap<ChunkPos, Vec<Arc<SpawnBounds>>>> {
    let kinds = SpawnStructure::for_dimension(dimension);
    let needed: std::collections::BTreeSet<_> = columns
        .values()
        .flat_map(|chunk| kinds.iter().flat_map(|kind| kind.starts(chunk)))
        .filter(|pos| !columns.contains_key(pos))
        .collect();
    let mut starts = HashMap::new();
    if !needed.is_empty() {
        read_starts(&mut starts, &needed.into_iter().collect::<Vec<_>>())?;
    }
    let mut seen = HashMap::new();
    let mut result = HashMap::<ChunkPos, Vec<Arc<SpawnBounds>>>::new();
    for (pos, chunk) in &columns {
        for &kind in kinds {
            // A chunk may contain its own start before references are generated.
            let local = (!chunk
                .structure_references(kind.id())
                .contains(&pos.packed()))
            .then_some(*pos);
            for start in kind.starts(chunk).chain(local) {
                let generated = match kind {
                    SpawnStructure::Fortress => chunk.has_generated_fortress_geometry(),
                    SpawnStructure::Monument => chunk.has_generated_monument_geometry(),
                    _ => false,
                };
                let cached = seen.entry((kind, start, generated)).or_insert_with(|| {
                    let pieces = match columns.get(&start).or_else(|| starts.get(&start)) {
                        Some(origin) => origin.structure_start_boxes(kind.id())?,
                        None if generated && kind == SpawnStructure::Monument => {
                            vec![crate::terrain::structure::monument_box(start)]
                        }
                        None if generated && kind == SpawnStructure::Fortress => {
                            crate::terrain::structure::fortress_boxes(seed?, start)
                        }
                        None => return None,
                    };
                    SpawnBounds::new(kind, pieces).map(Arc::new)
                });
                if let Some(bounds) = cached {
                    result.entry(*pos).or_default().push(bounds.clone());
                }
            }
        }
    }
    Ok(result)
}

#[test]
fn java_structure_references_resolve_without_rustolia_metadata() -> io::Result<()> {
    use crate::nbt::{Compound, Tag};

    let column = ChunkPos::new(-2, 4);
    let start = ChunkPos::new(-4, 5);
    let first = [-32, 50, 64, -25, 55, 69];
    let second = [-32, 50, 77, -25, 55, 81];
    let pieces = || {
        [first, second]
            .map(|bounds| {
                Tag::Compound(
                    [("BB", Tag::IntArray(bounds.to_vec()))]
                        .into_iter()
                        .collect(),
                )
            })
            .to_vec()
    };
    for (kind, dimension, inside_gap, bricks_inside_gap) in [
        (
            SpawnStructure::AncientCity,
            BuiltinDimension::Overworld,
            true,
            true,
        ),
        (
            SpawnStructure::Outpost,
            BuiltinDimension::Overworld,
            true,
            true,
        ),
        (
            SpawnStructure::Monument,
            BuiltinDimension::Overworld,
            true,
            true,
        ),
        (
            SpawnStructure::SwampHut,
            BuiltinDimension::Overworld,
            false,
            false,
        ),
        (
            SpawnStructure::TrialChambers,
            BuiltinDimension::Overworld,
            false,
            false,
        ),
        (
            SpawnStructure::Fortress,
            BuiltinDimension::Nether,
            false,
            true,
        ),
    ] {
        let id = kind.id();
        let chunk = |pos, structures: Compound| {
            let mut fields = crate::storage::flat_chunk(pos).to_nbt();
            fields.insert("structures", Tag::Compound(structures));
            Arc::new(ChunkData::from_nbt(fields).unwrap())
        };
        let references = [(
            id,
            Tag::LongArray(vec![start.packed(), ChunkPos::new(30, 30).packed()]),
        )]
        .into_iter()
        .collect();
        let local = chunk(
            column,
            [("References", Tag::Compound(references))]
                .into_iter()
                .collect(),
        );
        let origin = [
            ("id", Tag::String(id.into())),
            ("ChunkX", Tag::Int(start.x)),
            ("ChunkZ", Tag::Int(start.z)),
            ("Children", Tag::List(pieces())),
        ]
        .into_iter()
        .collect();
        let starts = [(id, Tag::Compound(origin))].into_iter().collect();
        let remote = chunk(
            start,
            [("starts", Tag::Compound(starts))].into_iter().collect(),
        );

        let result = spawn_bounds(
            HashMap::from([(column, local)]),
            dimension,
            None,
            |found, needed| {
                assert_eq!(needed, [start]);
                found.insert(start, remote.clone());
                Ok(())
            },
        )?;
        let resolved = &result[&column];
        assert_eq!(resolved.len(), 1);
        let bounds = &resolved[0];
        assert_eq!(bounds.kind, kind);
        assert!(bounds.contains([-30, 52, 66], false));
        assert_eq!(bounds.contains([-30, 52, 74], false), inside_gap);
        assert_eq!(bounds.contains([-30, 52, 74], true), bricks_inside_gap);
        assert_eq!(
            bounds.contains([-31, 42, 70], false),
            matches!(kind, SpawnStructure::AncientCity | SpawnStructure::Outpost)
        );
    }
    Ok(())
}

#[test]
fn activation_loads_a_distant_java_start_and_uses_its_spawn_override() -> io::Result<()> {
    use super::super::live_loot_tests::{COLUMN, world};
    use crate::nbt::{Compound, Tag};

    let root = tempfile::tempdir()?;
    let (world, executor, _roster) = world(root.path(), &[], PlaySettings::default())?;
    let structure = "minecraft:swamp_hut";
    let origin = ChunkPos::new(4, 0);
    let box_nbt = Tag::Compound(
        [
            ("id", Tag::String("minecraft:tesh".into())),
            ("BB", Tag::IntArray(vec![12, 64, 12, 18, 70, 19])),
        ]
        .into_iter()
        .collect(),
    );
    let start: Compound = [
        ("id", Tag::String(structure.into())),
        ("ChunkX", Tag::Int(origin.x)),
        ("ChunkZ", Tag::Int(origin.z)),
        ("Children", Tag::List(vec![box_nbt])),
    ]
    .into_iter()
    .collect();
    for (pos, structures) in [
        (
            origin,
            [(
                "starts",
                Tag::Compound([(structure, Tag::Compound(start))].into_iter().collect()),
            )],
        ),
        (
            COLUMN,
            [(
                "References",
                Tag::Compound(
                    [(structure, Tag::LongArray(vec![origin.packed()]))]
                        .into_iter()
                        .collect(),
                ),
            )],
        ),
    ] {
        let mut fields = crate::storage::flat_chunk(pos).to_nbt();
        fields.insert(
            "structures",
            Tag::Compound(structures.into_iter().collect()),
        );
        world
            .save
            .write(&ChunkData::from_nbt(fields).map_err(io::Error::other)?)?;
    }
    let (view, _) = world.watch(COLUMN)?;
    let sim = world.mobs.clone();
    world.call(COLUMN, move |chunks| {
        assert!(!chunks.contains_key(&origin));
        let chunk = chunks[&COLUMN].chunk.read().unwrap().clone();
        let mut pass = Pass {
            sim: sim.get().unwrap(),
            players: vec![],
            terrain: HashMap::from([(COLUMN, chunk.clone())]),
            light: sim.get().unwrap().owner_light(),
            habitat: Habitat::new(sim.get().unwrap()),
            bodies: vec![],
            charges: vec![],
        };
        let mut rng = crate::random::LegacyRandomSource::new(0);
        let bounds = &chunks[&COLUMN].spawn_bounds;
        for (category, expected) in [
            (Category::Monster, Kind::Witch),
            (Category::Creature, Kind::Cat),
        ] {
            let (group, _) = pass
                .table(category, &chunk, bounds, [14, 65, 14])
                .unwrap()
                .choose(&mut rng)
                .unwrap();
            assert_eq!(group.kind, Some(expected));
        }
    })?;
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}
