use super::LEGACY_STRUCTURES;
use crate::filefix::access::{DataType, FileRelation, FileResourceTypes, MissingSeverity, integer};
use crate::filefix::{FileFix, ProgressStatus, ProgressType};
use crate::nbt::{Compound, Tag};
use crate::region::ChunkPos;
use crate::storage::RegionPos;
use std::collections::{BTreeMap, HashMap};

pub const OVERWORLD: [&str; 5] = ["Monument", "Stronghold", "Mineshaft", "Temple", "Mansion"];
pub const NETHER: [&str; 1] = ["Fortress"];
pub const END: [&str; 1] = ["EndCity"];
pub const STRUCTURE_RANGE: i32 = 8;

#[derive(Debug, Default)]
pub struct LegacyStructureData {
    pub starts: BTreeMap<String, Tag>,
    pub indexes: BTreeMap<String, Vec<i64>>,
}

pub fn legacy_structure() -> FileFix {
    let mut fix = FileFix::new(LEGACY_STRUCTURES, Vec::new());
    fix.add_content_fix(|files| {
        let level = files
            .get_file_access(
                FileResourceTypes::level_dat(),
                FileRelation::Origin.for_file("level.dat"),
            )
            .unwrap();
        let dimensions = [
            (
                "minecraft:overworld",
                OVERWORLD.as_slice(),
                FileRelation::OldOverworld,
            ),
            (
                "minecraft:the_nether",
                NETHER.as_slice(),
                FileRelation::OldNether,
            ),
            ("minecraft:the_end", END.as_slice(), FileRelation::OldEnd),
        ]
        .map(|(dimension, structures, relation)| {
            let files_to_read: Vec<_> = structures
                .iter()
                .map(|id| {
                    files
                        .get_file_access(
                            FileResourceTypes::saved_data(
                                "saved_data/structure_feature_indices",
                                MissingSeverity::Minor,
                            ),
                            FileRelation::Data.for_file(format!("{id}.dat")),
                        )
                        .unwrap()
                })
                .collect();
            let chunks = files
                .get_file_access(
                    FileResourceTypes::chunk(DataType::Chunk),
                    relation.resolve(FileRelation::Region),
                )
                .unwrap();
            (dimension, files_to_read, chunks)
        });

        move |fs, base, fixer, progress| {
            let Some(level) = level.get_only_file(fs, base)?.read(fs, fixer)? else {
                return Ok(());
            };
            progress.kind = ProgressType::LegacyStructures;
            progress.status = ProgressStatus::Counting;
            let mut data = Vec::with_capacity(dimensions.len());
            for (dimension, sources, chunks) in &dimensions {
                let mut structures = HashMap::new();
                for source in sources {
                    if let Some(tag) = source.get_only_file(fs, base)?.read(fs, fixer)? {
                        extract_legacy_structure_data(tag, &mut structures);
                    }
                }
                progress.total_operations += structures.len();
                data.push((dimension, chunks.get_only_file(fs, base)?, structures));
            }
            progress.status = ProgressStatus::Upgrading;

            for (&dimension, chunks, mut structures) in data {
                let generator = match (dimension, string(level.get("generatorName")).as_deref()) {
                    ("minecraft:overworld", Some("flat")) => "minecraft:flat",
                    ("minecraft:overworld", Some("debug_all_block_states")) => "minecraft:debug",
                    _ => "minecraft:noise",
                };
                let context: Compound = [
                    ("dimension", Tag::String(dimension.into())),
                    ("level_identifier", Tag::String(dimension.into())),
                    ("generator", Tag::String(generator.into())),
                ]
                .into_iter()
                .collect();
                let mut positions: Vec<_> = structures
                    .keys()
                    .map(|&(x, z)| ChunkPos::new(x, z))
                    .collect();
                positions.sort_by_key(|p| (pack(p.x >> 5, p.z >> 5), pack(p.x, p.z)));
                for group in positions.chunk_by(|a, b| RegionPos::from(*a) == RegionPos::from(*b)) {
                    progress.check_canceled()?;
                    chunks.update_region(
                        fs,
                        fixer,
                        group[0].into(),
                        &context,
                        !progress.suppress_below_zero_generation,
                        |position, tag| {
                            progress.check_canceled()?;
                            progress.finished_operations += 1;
                            let legacy = structures
                                .remove(&(position.x, position.z))
                                .expect("structure data for scheduled chunk");
                            Ok(tag.map(|tag| store_legacy_structure_data(tag, legacy)))
                        },
                        group,
                    )?;
                }
            }
            Ok(())
        }
    });
    fix
}

fn string(tag: Option<&Tag>) -> Option<String> {
    match tag {
        Some(Tag::String(s)) => Some(s.to_string_lossy()),
        _ => None,
    }
}

fn pack(x: i32, z: i32) -> i64 {
    (i64::from(z) << 32) | i64::from(x as u32)
}

fn extract_legacy_structure_data(data: Tag, output: &mut HashMap<(i32, i32), LegacyStructureData>) {
    let Tag::Compound(data) = data else { return };
    let Some(Tag::Compound(features)) = data.get("Features") else {
        return;
    };
    for (_, feature) in features.iter() {
        let Tag::Compound(mut start) = feature.clone() else {
            continue;
        };
        let x = integer(start.get("ChunkX"), 0);
        let z = integer(start.get("ChunkZ"), 0);
        if let Some(Tag::List(children)) = start.get("Children")
            && let Some(Tag::Compound(first)) = children.first()
        {
            let renamed = match string(first.get("id")).as_deref() {
                Some("Iglu") => Some("Igloo"),
                Some("TeDP") => Some("Desert_Pyramid"),
                Some("TeJP") => Some("Jungle_Pyramid"),
                Some("TeSH") => Some("Swamp_Hut"),
                _ => None,
            };
            if let Some(id) = renamed {
                start.insert("id", Tag::String(id.into()));
            }
        }
        if let Some(id) = string(start.get("id")) {
            let packed = pack(x, z);
            output
                .entry((x, z))
                .or_default()
                .starts
                .insert(id.clone(), Tag::Compound(start));
            for nx in x.wrapping_sub(STRUCTURE_RANGE)..=x.wrapping_add(STRUCTURE_RANGE) {
                for nz in z.wrapping_sub(STRUCTURE_RANGE)..=z.wrapping_add(STRUCTURE_RANGE) {
                    output
                        .entry((nx, nz))
                        .or_default()
                        .indexes
                        .entry(id.clone())
                        .or_default()
                        .push(packed);
                }
            }
        }
    }
}

fn nested(parent: &mut Compound, key: &str) -> Compound {
    match parent.remove(key) {
        Some(Tag::Compound(tag)) => tag,
        _ => Compound::new(),
    }
}

fn store_legacy_structure_data(mut chunk: Compound, legacy: LegacyStructureData) -> Compound {
    let mut level = nested(&mut chunk, "Level");
    let mut structures = nested(&mut level, "Structures");
    let mut starts = nested(&mut structures, "Starts");
    let mut references = nested(&mut structures, "References");
    for (id, tag) in legacy.starts {
        starts.insert(id, tag);
    }
    for (id, indexes) in legacy.indexes {
        references.insert(id, Tag::LongArray(indexes));
    }
    structures.insert("Starts", Tag::Compound(starts));
    structures.insert("References", Tag::Compound(references));
    level.insert("Structures", Tag::Compound(structures));
    chunk.insert("Level", Tag::Compound(level));
    chunk
}
