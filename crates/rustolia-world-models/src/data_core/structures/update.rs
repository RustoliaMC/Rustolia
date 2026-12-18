use crate::nbt::{Compound, Tag};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use super::{
    StructureFilter, as_compound, as_list, data_version, list, number,
    palette::{coordinates, yxz},
    read_text, snbt_to_structure, string, string_value, structure_to_snbt,
};
use crate::data_core::{
    Identifier,
    cache::walk_files,
    invalid,
    main::DATA_VERSION,
    output::{atomic_write, checked_path},
    vanilla,
};

/// A host data-fix implementation can supply migrations from historical save formats.
pub trait StructureDataFix {
    fn update(&self, tag: Compound, from: i32, to: i32) -> io::Result<Compound>;
}

impl<F: Fn(Compound, i32, i32) -> io::Result<Compound>> StructureDataFix for F {
    fn update(&self, tag: Compound, from: i32, to: i32) -> io::Result<Compound> {
        self(tag, from, to)
    }
}

#[derive(Default)]
pub struct StructureUpdater {
    fixer: Option<Box<dyn StructureDataFix>>,
}

impl StructureUpdater {
    pub fn with_fixer(fixer: impl StructureDataFix + 'static) -> Self {
        Self {
            fixer: Some(Box::new(fixer)),
        }
    }

    pub fn migrate(&self, mut tag: Compound) -> io::Result<Compound> {
        let version = data_version(&tag, 500);
        if version > DATA_VERSION {
            return Err(invalid(format!(
                "unsupported future structure version {version}"
            )));
        }
        if version < DATA_VERSION {
            if let Some(fixer) = &self.fixer {
                tag = fixer.update(tag, version, DATA_VERSION)?;
            } else {
                if version < 4997 {
                    return Err(invalid(format!(
                        "structure version {version} requires a historical structure data fixer"
                    )));
                }
                if version < 5006 {
                    rename_palettes(&mut tag);
                }
                for key in ["blocks", "entities"] {
                    if let Some(Tag::List(values)) = tag.get_mut(key) {
                        for value in values {
                            fix_nested(value, version);
                        }
                    }
                }
            }
            tag.insert("DataVersion", Tag::Int(DATA_VERSION));
        }
        Ok(tag)
    }

    pub fn update(&self, tag: Compound) -> io::Result<Compound> {
        normalize(self.migrate(tag)?)
    }
}

impl StructureFilter for StructureUpdater {
    fn apply(&self, name: &str, tag: Compound) -> io::Result<Compound> {
        if name.starts_with("data/minecraft/structure/") {
            self.update(tag)
        } else {
            Ok(tag)
        }
    }
}

fn rename_palettes(tag: &mut Compound) {
    fn rename(list: &mut [Tag]) {
        for state in list {
            if let Tag::Compound(state) = state {
                if let Some(id) = state.remove("Name") {
                    state.insert("id", id);
                }
                if let Some(properties) = state.remove("Properties") {
                    state.insert("properties", properties);
                }
            }
        }
    }
    if let Some(Tag::List(palette)) = tag.get_mut("palette") {
        rename(palette);
    }
    if let Some(Tag::List(palettes)) = tag.get_mut("palettes") {
        for palette in palettes {
            if let Tag::List(palette) = palette {
                rename(palette);
            }
        }
    }
}

fn fix_nested(tag: &mut Tag, version: i32) {
    match tag {
        Tag::List(list) => list.iter_mut().for_each(|tag| fix_nested(tag, version)),
        Tag::Compound(value) => {
            let id = value
                .get("id")
                .and_then(|id| string_value(id).ok())
                .unwrap_or_default();
            if version < 5002
                && matches!(
                    id.as_str(),
                    "minecraft:sign" | "minecraft:hanging_sign" | "sign" | "hanging_sign"
                )
            {
                value.insert("allow_op_features", Tag::Byte(1));
            }
            if version < 5006
                && value.get("Properties").is_some()
                && let Some(name) = value.remove("Name")
            {
                value.insert("id", name);
                if let Some(properties) = value.remove("Properties") {
                    value.insert("properties", properties);
                }
            }
            if let Some(Tag::Compound(components)) = value.get_mut("components") {
                if version < 5007
                    && let Some(swing) = components.remove("minecraft:swing_animation")
                {
                    components.insert("minecraft:attack_animation", swing.clone());
                    components.insert("minecraft:interact_animation", swing);
                }
                let updated_id =
                    fix_map_components(components, id.trim_start_matches("minecraft:"), version);
                if version < 5008 {
                    components.remove("minecraft:map_color");
                }
                if version < 5014 {
                    components.remove("minecraft:block_transformer");
                }
                if let Some(updated) = updated_id {
                    value.insert("id", string(updated));
                }
            }
            let keys: Vec<_> = value.iter().map(|(key, _)| key.clone()).collect();
            for key in keys {
                if let Some(value) = value.get_mut_utf16(key.as_utf16()) {
                    fix_nested(value, version);
                }
            }
        }
        _ => {}
    }
}

fn fix_map_components(components: &mut Compound, id: &str, version: i32) -> Option<&'static str> {
    let translation = |components: &Compound| {
        components
            .get("minecraft:item_name")
            .and_then(|tag| as_compound(tag).ok())
            .and_then(|tag| tag.get("translate"))
            .and_then(|tag| string_value(tag).ok())
    };
    if version < 5016
        && id == "map"
        && translation(components).as_deref() == Some("filled_map.buried_treasure")
        && let Some(Tag::Compound(name)) = components.get_mut("minecraft:item_name")
    {
        name.insert("translate", string("item.minecraft.buried_treasure_map"));
    }
    if version < 5008 && id == "filled_map" {
        let decoration = components
            .get("minecraft:map_decorations")
            .and_then(|tag| as_compound(tag).ok())?
            .get("+")
            .and_then(|tag| as_compound(tag).ok())?
            .get("type")
            .and_then(|tag| string_value(tag).ok())?;
        let (id, name) = match decoration.trim_start_matches("minecraft:") {
            "mansion" => ("minecraft:woodland_mansion_map", "filled_map.mansion"),
            "monument" => ("minecraft:ocean_monument_map", "filled_map.monument"),
            "trial_chambers" => (
                "minecraft:buried_trial_chambers_map",
                "filled_map.trial_chambers",
            ),
            "jungle_temple" => ("minecraft:jungle_pyramid_map", "filled_map.explorer_jungle"),
            "swamp_hut" => ("minecraft:swamp_hut_map", "filled_map.explorer_swamp"),
            "village_desert" => ("minecraft:desert_village_map", "filled_map.village_desert"),
            "village_plains" => ("minecraft:plains_village_map", "filled_map.village_plains"),
            "village_savanna" => (
                "minecraft:savanna_village_map",
                "filled_map.village_savanna",
            ),
            "village_snowy" => ("minecraft:snowy_village_map", "filled_map.village_snowy"),
            "village_taiga" => ("minecraft:taiga_village_map", "filled_map.village_taiga"),
            "red_x" => (
                "minecraft:buried_treasure_map",
                "filled_map.buried_treasure",
            ),
            _ => return None,
        };
        if translation(components).as_deref() == Some(name) {
            components.remove("minecraft:item_name");
        }
        return Some(id);
    }
    if version < 5012 {
        return match id {
            "ocean_explorer_map" => Some("minecraft:ocean_monument_map"),
            "swamp_explorer_map" => Some("minecraft:swamp_hut_map"),
            "trial_explorer_map" => Some("minecraft:buried_trial_chambers_map"),
            "woodland_explorer_map" => Some("minecraft:woodland_mansion_map"),
            "jungle_explorer_map" => Some("minecraft:jungle_pyramid_map"),
            _ => None,
        };
    }
    None
}

struct State {
    key: u32,
    full: bool,
    tag: Tag,
}

fn air() -> State {
    State {
        key: 0,
        full: false,
        tag: Tag::Compound([("id", string("minecraft:air"))].into_iter().collect()),
    }
}

fn block_state(tag: &Tag) -> io::Result<State> {
    static BLOCKS: LazyLock<Value> = LazyLock::new(|| {
        serde_json::from_str(&vanilla::REPORTS["vanilla/Block List"]["reports/blocks.json"])
            .expect("valid Canvas block states")
    });
    const FULL: &[u8] = include_bytes!("../data/full_block_states.bits");
    let compound = as_compound(tag)?;
    let Some(id) = compound.get("id") else {
        return Ok(air());
    };
    let id = Identifier::parse(&string_value(id)?)?.to_string();
    let Some(states) = BLOCKS.get(&id).and_then(|block| block["states"].as_array()) else {
        return Ok(air());
    };
    let default = states
        .iter()
        .find(|state| state["default"] == true)
        .expect("default Canvas state");
    let matching = if let Some(Tag::Compound(values)) = compound.get("properties") {
        let mut properties = default["properties"]
            .as_object()
            .cloned()
            .unwrap_or_default();
        for (key, value) in values.iter() {
            let key = key.to_string_lossy();
            let value = string_value(value)?;
            if BLOCKS[&id]["properties"][&key]
                .as_array()
                .is_some_and(|allowed| allowed.iter().any(|entry| entry == &value))
            {
                properties.insert(key, Value::String(value));
            }
        }
        states
            .iter()
            .find(|state| state["properties"].as_object() == Some(&properties))
            .unwrap_or(default)
    } else {
        default
    };
    let key = matching["id"].as_u64().expect("Canvas state id") as u32;
    let full = FULL
        .get(key as usize / 8)
        .is_some_and(|byte| byte & (1 << (key % 8)) != 0);
    let mut result: Compound = [("id", string(id))].into_iter().collect();
    if let Some(properties) = matching["properties"].as_object() {
        result.insert(
            "properties",
            Tag::Compound(
                properties
                    .iter()
                    .map(|(key, value)| {
                        (
                            key.as_str(),
                            string(value.as_str().expect("Canvas state value")),
                        )
                    })
                    .collect(),
            ),
        );
    }
    Ok(State {
        key,
        full,
        tag: Tag::Compound(result),
    })
}

fn position(values: Option<[f64; 3]>, double: bool) -> Tag {
    Tag::List(
        values
            .unwrap_or_default()
            .into_iter()
            .map(|v| {
                if double {
                    Tag::Double(v.to_bits())
                } else {
                    Tag::Int(v as i32)
                }
            })
            .collect(),
    )
}

fn normalize(tag: Compound) -> io::Result<Compound> {
    let empty = air();
    let raw_palettes = match tag.get("palettes") {
        Some(palettes) => as_list(palettes)?
            .iter()
            .map(as_list)
            .collect::<io::Result<Vec<_>>>()?,
        None => vec![list(&tag, "palette")?],
    };
    let mut loaded = Vec::new();
    let blocks = list(&tag, "blocks")?;
    for palette in raw_palettes {
        let states = palette
            .iter()
            .map(block_state)
            .collect::<io::Result<Vec<_>>>()?;
        let mut entries: Vec<_> = blocks
            .iter()
            .filter_map(|block| as_compound(block).ok())
            .map(|block| {
                let index = block.get("state").and_then(number).unwrap_or_default() as usize;
                let state = states.get(index).unwrap_or(&empty);
                let nbt = block
                    .get("nbt")
                    .filter(|tag| matches!(tag, Tag::Compound(_)));
                let class = if nbt.is_some() {
                    2
                } else {
                    u8::from(!state.full)
                };
                (
                    class,
                    coordinates(block, "pos").unwrap_or_default(),
                    state.key,
                    state.tag.clone(),
                    nbt,
                )
            })
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| yxz(Some(a.1), Some(b.1))));
        loaded.push(entries);
    }
    let mut normalized = Compound::new();
    let mut new_blocks = Vec::new();
    let mut new_palettes = Vec::new();
    if let Some(main) = loaded.first() {
        let mut ids = BTreeMap::new();
        new_palettes.resize_with(loaded.len(), Vec::new);
        for (i, (_, pos, key, state, nbt)) in main.iter().enumerate() {
            let next = ids.len();
            let index = *ids.entry(*key).or_insert(next);
            if index == next {
                new_palettes[0].push(state.clone());
            }
            for (palette, blocks) in new_palettes.iter_mut().zip(&loaded).skip(1) {
                let state = blocks[i].3.clone();
                if index == palette.len() {
                    palette.push(state);
                } else {
                    palette[index] = state;
                }
            }
            let mut block: Compound = [
                ("pos", position(Some(*pos), false)),
                ("state", Tag::Int(index as i32)),
            ]
            .into_iter()
            .collect();
            if let Some(nbt) = nbt {
                block.insert("nbt", (*nbt).clone());
            }
            new_blocks.push(Tag::Compound(block));
        }
    }
    normalized.insert("blocks", Tag::List(new_blocks));
    if new_palettes.len() > 1 {
        normalized.insert(
            "palettes",
            Tag::List(new_palettes.into_iter().map(Tag::List).collect()),
        );
    } else {
        normalized.insert("palette", Tag::List(new_palettes.pop().unwrap_or_default()));
    }
    let entities = list(&tag, "entities")?
        .iter()
        .filter_map(|entity| {
            let entity = as_compound(entity).ok()?;
            let nbt = entity
                .get("nbt")
                .filter(|nbt| matches!(nbt, Tag::Compound(_)))?
                .clone();
            Some(Tag::Compound(
                [
                    ("pos", position(coordinates(entity, "pos"), true)),
                    ("blockPos", position(coordinates(entity, "blockPos"), false)),
                    ("nbt", nbt),
                ]
                .into_iter()
                .collect(),
            ))
        })
        .collect();
    normalized.insert("entities", Tag::List(entities));
    normalized.insert("size", position(coordinates(&tag, "size"), false));
    if let Some(value @ Tag::Compound(tags)) = tag.get("BukkitValues")
        && !tags.is_empty()
    {
        normalized.insert("BukkitValues", value.clone());
    }
    normalized.insert("DataVersion", Tag::Int(DATA_VERSION));
    Ok(normalized)
}

#[derive(Default)]
pub struct SnbtDatafixer {
    pub updater: StructureUpdater,
}

impl SnbtDatafixer {
    pub fn update_directories(&self, inputs: &[PathBuf]) -> io::Result<usize> {
        let mut changed = 0;
        for input in inputs {
            let root = input.canonicalize()?;
            for path in walk_files(&root)? {
                if path.extension().and_then(|extension| extension.to_str()) != Some("snbt") {
                    continue;
                }
                let path = checked_path(&root, &path, false)?;
                let before = read_text(&path)?;
                let after = structure_to_snbt(self.updater.update(snbt_to_structure(&before)?)?)?;
                if before != after {
                    atomic_write(Path::new(&path), after.as_bytes())?;
                    changed += 1;
                }
            }
        }
        Ok(changed)
    }
}
