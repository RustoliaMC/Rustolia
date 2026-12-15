//! The file-fix registrations in Canvas's DataFixers, in registration order.

mod legacy;
pub use legacy::{LegacyStructureData, legacy_structure};

use super::access::{
    DataType, FileRelation, FileResourceTypes, MissingSeverity, as_compound, data_version, field,
    integer, numeric, update,
};
use super::operations::{FileFixOperations as Op, Move, RegexMove};
use super::{Builder, FileFix, FileFixerUpper, ProgressType};
use crate::chunk::DATA_VERSION;
use crate::nbt::{Compound, Tag};

const LEGACY_STRUCTURES: i32 = 1493;
const WORLD_LAYOUT: i32 = 4772;
const GENERATED_STRUCTURES: i32 = 4773;
const HARDCORE_SPECTATORS: i32 = 4899;

pub fn canvas_file_fixer() -> FileFixerUpper {
    let mut builder = Builder::new(DATA_VERSION);
    for schema in [
        LEGACY_STRUCTURES,
        WORLD_LAYOUT,
        GENERATED_STRUCTURES,
        HARDCORE_SPECTATORS,
    ] {
        builder.add_schema(schema);
    }
    for fix in [
        legacy_structure(),
        resource_pack_location(),
        dimension_storage(),
        player_storage(),
        level_dat_to_saved_data(),
        remove_obsolete_files(),
        generated_structures_rename(),
        reenable_spectators_generate_chunks_in_hardcore_worlds(),
    ] {
        builder
            .add_fixer(fix)
            .expect("Canvas file-fix registration");
    }
    builder.build()
}

pub fn resource_pack_location() -> FileFix {
    FileFix::new(
        WORLD_LAYOUT,
        vec![Op::move_file(
            "resources.zip",
            "resourcepacks/resources.zip",
        )],
    )
}

pub fn dimension_storage() -> FileFix {
    FileFix::new(
        WORLD_LAYOUT,
        vec![
            Op::apply_in_folders(
                FileRelation::DimensionsData,
                vec![
                    Op::move_file("chunks.dat", "minecraft/chunk_tickets.dat"),
                    Op::move_file("raids.dat", "minecraft/raids.dat"),
                    Op::move_file("world_border.dat", "minecraft/world_border.dat"),
                ],
            ),
            Op::group_move(
                [
                    ("data", "dimensions/minecraft/overworld/data/minecraft"),
                    (
                        "DIM-1/data",
                        "dimensions/minecraft/the_nether/data/minecraft",
                    ),
                    ("DIM1/data", "dimensions/minecraft/the_end/data/minecraft"),
                ],
                vec![
                    Move::new("chunks.dat", "chunk_tickets.dat"),
                    Op::move_simple("raids.dat"),
                    Move::new("raids_end.dat", "raids.dat"),
                    Op::move_simple("world_border.dat"),
                ],
            ),
            Op::delete("DIM1/data"),
            Op::delete("DIM-1/data"),
            Op::apply_in_folders(
                FileRelation::Data,
                vec![
                    Op::move_file("scoreboard.dat", "minecraft/scoreboard.dat"),
                    Op::move_file("stopwatches.dat", "minecraft/stopwatches.dat"),
                    Op::move_regex(RegexMove::command_storage()),
                    Op::move_file("idcounts.dat", "minecraft/maps/last_id.dat"),
                    Op::move_regex(RegexMove::maps()),
                    Op::move_file("random_sequences.dat", "minecraft/random_sequences.dat"),
                ],
            ),
            Op::group_move(
                [
                    ("", "dimensions/minecraft/overworld"),
                    ("DIM-1", "dimensions/minecraft/the_nether"),
                    ("DIM1", "dimensions/minecraft/the_end"),
                ],
                ["region", "entities", "poi"].map(Op::move_simple).into(),
            ),
            Op::delete("DIM-1"),
            Op::delete("DIM1"),
        ],
    )
}

pub fn player_storage() -> FileFix {
    FileFix::new(
        WORLD_LAYOUT,
        vec![
            Op::move_file("advancements", "players/advancements"),
            Op::move_file("playerdata", "players/data"),
            Op::move_file("stats", "players/stats"),
        ],
    )
}

pub fn remove_obsolete_files() -> FileFix {
    let mut operations = [
        "data/villages.dat",
        "data/villages_end.dat",
        "data/villages_nether.dat",
        "data/advancements",
        "data/functions",
    ]
    .into_iter()
    .map(Op::delete)
    .collect::<Vec<_>>();
    for structure in legacy::OVERWORLD
        .into_iter()
        .chain(["Village"])
        .chain(legacy::NETHER)
        .chain(legacy::END)
    {
        operations.push(Op::delete(format!("data/{structure}.dat")));
        operations.push(Op::delete(format!("data/{structure}_index.dat")));
    }
    FileFix::new(WORLD_LAYOUT, operations)
}

pub fn generated_structures_rename() -> FileFix {
    FileFix::new(
        GENERATED_STRUCTURES,
        vec![Op::apply_in_folders(
            FileRelation::GeneratedNamespaces,
            vec![Op::move_file("structures", "structure")],
        )],
    )
}

pub fn level_dat_to_saved_data() -> FileFix {
    let mut fix = FileFix::new(WORLD_LAYOUT, Vec::new());
    fix.add_content_fix(|files| {
        let level = files
            .get_file_access(
                FileResourceTypes::level_dat(),
                FileRelation::Origin.for_file("level.dat"),
            )
            .unwrap();
        let player = files
            .get_file_access(
                FileResourceTypes::player_data(),
                FileRelation::PlayerData.for_file("00000000-0000-0000-0000-000000000000.dat"),
            )
            .unwrap();
        let saved = |name, relation| {
            files
                .get_file_access(
                    FileResourceTypes::saved_data(name, MissingSeverity::Neutral),
                    relation,
                )
                .expect("file access registration")
        };
        let global = |name, file| saved(name, FileRelation::Data.for_file(file));
        let dragon = saved(
            "saved_data/ender_dragon_fight",
            FileRelation::for_data_file_in_dimension("the_end", "minecraft/ender_dragon_fight.dat"),
        );
        let fields = [
            (
                "wandering_trader_migration_data",
                global(
                    "saved_data/wandering_trader",
                    "minecraft/wandering_trader.dat",
                ),
            ),
            (
                "CustomBossEvents",
                global(
                    "saved_data/custom_boss_events",
                    "minecraft/custom_boss_events.dat",
                ),
            ),
            (
                "weather_data",
                global("saved_data/weather", "minecraft/weather.dat"),
            ),
            (
                "scheduled_events",
                global(
                    "saved_data/scheduled_events",
                    "minecraft/scheduled_events.dat",
                ),
            ),
        ];
        let borders = [("overworld", 1.0), ("the_nether", 8.0), ("the_end", 1.0)].map(
            |(dimension, scale)| {
                (
                    saved(
                        "saved_data/world_border",
                        FileRelation::for_data_file_in_dimension(
                            dimension,
                            "minecraft/world_border.dat",
                        ),
                    ),
                    scale,
                )
            },
        );
        let rules = global("saved_data/game_rules", "minecraft/game_rules.dat");
        let generation = global(
            "saved_data/world_gen_settings",
            "minecraft/world_gen_settings.dat",
        );
        let clocks = global("saved_data/world_clocks", "minecraft/world_clocks.dat");
        move |fs, base, fixer, progress| {
            progress.kind = ProgressType::Files;
            let level = level.get_only_file(fs, base)?;
            let Some(mut data) = level.read(fs, fixer)? else {
                return Ok(());
            };
            if let Some(tag) = data.remove("dragon_fight") {
                dragon.get_only_file(fs, base)?.write(fs, tag)?;
            }
            if let Some(tag) = data.remove("Player") {
                let from = data_version(&as_compound(tag.clone())?);
                let mut player_data =
                    as_compound(update(fixer, DataType::Player, tag, from, WORLD_LAYOUT)?)?;
                let uuid = match player_data.remove("UUID") {
                    Some(uuid) => uuid,
                    None => {
                        player.get_only_file(fs, base)?.write(fs, player_data)?;
                        Tag::IntArray(vec![0; 4])
                    }
                };
                data.insert("singleplayer_uuid", uuid);
            }
            for (key, file) in &fields {
                if let Some(tag) = data.remove(key) {
                    file.get_only_file(fs, base)?.write(fs, tag)?;
                }
            }
            if let Some(border) = data.remove("world_border") {
                for (file, scale) in &borders {
                    let mut tag = border.clone();
                    if let Tag::Compound(values) = &mut tag {
                        for key in ["center_x", "center_z"] {
                            if let Some(old) = values.get_mut(key) {
                                *old = Tag::Double(
                                    (numeric(Some(old)).unwrap_or_default() / scale).to_bits(),
                                );
                            }
                        }
                    }
                    file.get_only_file(fs, base)?.write(fs, tag)?;
                }
            }
            if let Some(tag) = data.remove("game_rules") {
                rules.get_only_file(fs, base)?.write(fs, tag)?;
            }
            if let Some(tag) = data.remove("world_gen_settings") {
                let tag = update(
                    fixer,
                    DataType::WorldGenSettings,
                    tag,
                    data_version(&data),
                    WORLD_LAYOUT,
                )?;
                generation.get_only_file(fs, base)?.write(fs, tag)?;
            }
            if let Some(tag) = data.remove("world_clocks") {
                clocks.get_only_file(fs, base)?.write(fs, tag)?;
            }
            Ok(level.write(fs, data)?)
        }
    });
    fix
}

pub fn reenable_spectators_generate_chunks_in_hardcore_worlds() -> FileFix {
    let mut fix = FileFix::new(HARDCORE_SPECTATORS, Vec::new());
    fix.add_content_fix(|files| {
        let level = files
            .get_file_access(
                FileResourceTypes::level_dat(),
                FileRelation::Origin.for_file("level.dat"),
            )
            .unwrap();
        let rules = files
            .get_file_access(
                FileResourceTypes::saved_data("saved_data/game_rules", MissingSeverity::Neutral),
                FileRelation::Data.for_file("minecraft/game_rules.dat"),
            )
            .unwrap();
        move |fs, base, fixer, progress| {
            progress.kind = ProgressType::Files;
            let Some(level) = level.get_only_file(fs, base)?.read(fs, fixer)? else {
                return Ok(());
            };
            let difficulty: Compound = field(&level, "difficulty_settings");
            if level.get("singleplayer_uuid").is_some()
                && integer(difficulty.get("hardcore"), 0) as i8 != 0
            {
                let rules = rules.get_only_file(fs, base)?;
                if let Some(mut tag) = rules.read(fs, fixer)? {
                    if let Tag::Compound(fields) = &mut tag
                        && let Some(rule) = fields.get_mut("minecraft:spectators_generate_chunks")
                    {
                        *rule = Tag::Byte(1);
                    }
                    rules.write(fs, tag)?;
                }
            }
            Ok(())
        }
    });
    fix
}
