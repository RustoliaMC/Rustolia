pub(in crate::play) mod biome;

use super::{
    World,
    team::{self, Arg, Reply, string, translation},
};
use crate::nbt::{Compound, Tag};

pub(in crate::play) fn execute(world: &World, name: &str, origin: [i32; 3]) -> Reply {
    let Some(targets) = crate::commands::locate::targets(name) else {
        return team::argument_error(
            "commands.locate.structure.invalid",
            vec![string(name)],
            format!(r#"There is no structure with type "{name}""#),
        );
    };
    let (found, pos) = match world.locate_structure(targets, origin) {
        Ok(Some(result)) => result,
        Ok(None) => {
            return team::argument_error(
                "commands.locate.structure.not_found",
                vec![string(name)],
                format!(r#"Could not find a structure of type "{name}" nearby"#),
            );
        }
        Err(error) => return team::failure(error.to_string()),
    };
    success(name, found, origin, pos, false)
}

fn success(name: &str, found: &str, origin: [i32; 3], pos: [i32; 3], include_y: bool) -> Reply {
    let key = if include_y {
        "commands.locate.biome.success"
    } else {
        "commands.locate.structure.success"
    };
    success_at(name, found, origin, pos, key, include_y)
}

fn success_at(
    name: &str,
    found: &str,
    origin: [i32; 3],
    [x, y, z]: [i32; 3],
    key: &str,
    include_y: bool,
) -> Reply {
    let label = if name.starts_with('#') {
        format!("{name} ({found})")
    } else {
        name.to_owned()
    };
    let dx = f64::from(x.wrapping_sub(origin[0]));
    let dz = f64::from(z.wrapping_sub(origin[2]));
    let distance = if key == "commands.locate.biome.success" {
        let dy = f64::from(y.wrapping_sub(origin[1]));
        ((dx * dx + dy * dy + dz * dz) as f32).sqrt().floor() as i32
    } else {
        (dx.hypot(dz) as f32).floor() as i32
    };
    let y = if include_y {
        y.to_string()
    } else {
        "~".to_owned()
    };
    let coordinates = translation(
        "chat.coordinates",
        vec![Tag::Int(x), string(&y), Tag::Int(z)],
    );
    let mut link = translation("chat.square_brackets", vec![Tag::Compound(coordinates)]);
    link.insert("color", string("green"));
    let mut click = Compound::new();
    click.insert("action", string("suggest_command"));
    click.insert("command", string(&format!("/tp @s {x} {y} {z}")));
    link.insert("click_event", Tag::Compound(click));
    let mut hover = Compound::new();
    hover.insert("action", string("show_text"));
    hover.insert(
        "value",
        Tag::Compound(translation("chat.coordinates.tooltip", vec![])),
    );
    link.insert("hover_event", Tag::Compound(hover));
    team::translated(
        key,
        "The nearest %s is at %s (%s blocks away)",
        [
            Arg(string(&label), label),
            Arg(Tag::Compound(link), format!("[{x}, {y}, {z}]")),
            Arg(Tag::Int(distance), distance.to_string()),
        ],
    )
}

fn poi_type(state: &crate::chunk::BlockState, kinds: &[&str]) -> Option<&'static str> {
    let name = state.name().to_string_lossy();
    let name = name.strip_prefix("minecraft:")?;
    crate::commands::locate::POI_BLOCKS
        .iter()
        .find_map(|&(kind, block)| {
            let matches = match kind {
                "home" => {
                    name.ends_with(block)
                        && state.property("part").is_some_and(|part| *part == "head")
                }
                "leatherworker" => name == block || name.ends_with("_cauldron"),
                _ => name == block,
            };
            (matches && kinds.contains(&kind)).then_some(kind)
        })
}

pub(in crate::play) fn poi(
    world: &World,
    registry: &crate::registry::RegistrySnapshot,
    name: &str,
    origin: [i32; 3],
) -> Reply {
    let Some(kinds) = crate::commands::locate::poi_types(name, registry) else {
        return team::argument_error(
            "commands.locate.poi.invalid",
            vec![string(name)],
            format!("Unknown point of interest {name}"),
        );
    };
    const RADIUS: i32 = 256;
    use crate::region::ChunkPos;
    let [x, _, z] = origin;
    let access = world.access();
    let mut columns = Vec::new();
    for cz in (z.saturating_sub(RADIUS) >> 4)..=(z.saturating_add(RADIUS) >> 4) {
        for cx in (x.saturating_sub(RADIUS) >> 4)..=(x.saturating_add(RADIUS) >> 4) {
            if access.is_chunk_loaded(cx, cz) {
                let dx = i64::from(x.abs_diff(x.clamp(cx << 4, (cx << 4) + 15)));
                let dz = i64::from(z.abs_diff(z.clamp(cz << 4, (cz << 4) + 15)));
                columns.push((dx * dx + dz * dz, ChunkPos::new(cx, cz)));
            }
        }
    }
    columns.sort_unstable_by_key(|(distance, _)| *distance);
    let mut nearest = None;
    let mut scanned = std::collections::HashMap::new();
    for (distance, key) in columns {
        if kinds.is_empty()
            || distance > i64::from(RADIUS).pow(2)
            || nearest.is_some_and(|(best, _, _)| distance > best)
        {
            break;
        }
        // Reuse the resident 5x5 snapshots when all columns are present.
        // A sparse edge only needs the individual previously loaded column.
        let chunk = if let Some(chunk) = scanned.remove(&key) {
            Some(chunk)
        } else if let Ok(chunks) = world.terrain_snapshots(key) {
            scanned.extend(chunks.into_iter().map(|chunk| (chunk.pos(), chunk)));
            scanned.remove(&key)
        } else if access.is_chunk_loaded(key.x, key.z) {
            world.spread_chunk(key).ok().flatten()
        } else {
            None
        };
        if let Some(chunk) = chunk {
            nearest = nearest_poi(&chunk, &kinds, origin, RADIUS, nearest);
        }
    }
    let Some((_, pos, found)) = nearest else {
        return team::argument_error(
            "commands.locate.poi.not_found",
            vec![string(name)],
            format!("Could not find a point of interest of type {name} nearby"),
        );
    };
    success_at(
        name,
        &format!("minecraft:{found}"),
        origin,
        pos,
        "commands.locate.poi.success",
        true,
    )
}

type PoiHit = (i64, [i32; 3], &'static str);

fn nearest_poi(
    chunk: &crate::chunk::ChunkData,
    kinds: &[&str],
    origin: [i32; 3],
    radius: i32,
    mut nearest: Option<PoiHit>,
) -> Option<PoiHit> {
    let key = chunk.pos();
    for section in chunk.sections() {
        let Some(palette) = section.block_palette() else {
            continue;
        };
        let matching: Vec<_> = palette.iter().map(|state| poi_type(state, kinds)).collect();
        if matching.iter().all(Option::is_none) {
            continue;
        }
        for index in 0..4096 {
            let Some(kind) = section
                .block_index(index)
                .and_then(|slot| matching.get(slot))
                .copied()
                .flatten()
            else {
                continue;
            };
            let pos = [
                (key.x << 4) + (index & 15) as i32,
                i32::from(section.y()) * 16 + (index >> 8) as i32,
                (key.z << 4) + ((index >> 4) & 15) as i32,
            ];
            let [dx, dy, dz] = std::array::from_fn(|i| i64::from(pos[i]) - i64::from(origin[i]));
            if dx * dx + dz * dz > i64::from(radius).pow(2) {
                continue;
            }
            let hit = (dx * dx + dy * dy + dz * dz, pos, kind);
            if nearest.is_none_or(|old| hit < old) {
                nearest = Some(hit);
            }
        }
    }
    nearest
}

#[test]
fn poi_predicate_counts_bed_heads_workstations_and_portals() {
    use crate::chunk::BlockState;
    let bed = BlockState::new("minecraft:red_bed");
    assert_eq!(
        poi_type(&bed.clone().with_property("part", "head"), &["home"]),
        Some("home")
    );
    assert_eq!(
        poi_type(&bed.with_property("part", "foot"), &["home"]),
        None
    );
    for (block, kind) in [
        ("minecraft:bell", "meeting"),
        ("minecraft:nether_portal", "nether_portal"),
        ("minecraft:lectern", "librarian"),
        ("minecraft:water_cauldron", "leatherworker"),
    ] {
        let state = BlockState::new(block);
        assert_eq!(poi_type(&state, &[kind]), Some(kind));
        assert_eq!(poi_type(&state, &["home"]), None);
    }
}

#[test]
fn nearest_poi_skips_unmatched_palettes_and_keeps_block_coordinates() {
    use crate::{
        chunk::{BlockState, ChunkData},
        region::ChunkPos,
    };
    let mut chunk =
        ChunkData::new_flat(ChunkPos::new(-1, 2), 3, 2, &[], "minecraft:plains").unwrap();
    chunk
        .set_block(-14, 50, 37, BlockState::new("minecraft:lectern"))
        .unwrap();
    chunk
        .set_block(-10, 53, 33, BlockState::new("minecraft:bell"))
        .unwrap();
    chunk
        .set_block(-9, 50, 34, BlockState::new("minecraft:bell"))
        .unwrap();
    let origin = [-10, 50, 34];
    assert_eq!(
        nearest_poi(&chunk, &["meeting"], origin, 16, None),
        Some((1, [-9, 50, 34], "meeting"))
    );
    assert_eq!(nearest_poi(&chunk, &["librarian"], origin, 2, None), None);
    assert_eq!(
        nearest_poi(&chunk, &["librarian"], origin, 16, None),
        Some((25, [-14, 50, 37], "librarian"))
    );
}
