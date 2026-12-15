use super::{
    Dynamic as D, FixError, FixOptions, Node, UuidSource, dynamic::namespaced, misc, state, tables,
};

pub(super) const COLORS: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

pub(super) fn ominous_banner(tag: &mut D) {
    if !tag.id_is("minecraft:banner") {
        return;
    }
    if let Some(name) = tag.get("CustomName").and_then(D::as_str)
        && translation(name).as_deref() == Some("block.minecraft.ominous_banner")
    {
        tag.set(
            "components",
            D::compound([
                ("minecraft:item_name", name.into()),
                ("minecraft:hide_additional_tooltip", D::compound([])),
            ]),
        );
        tag.remove("CustomName");
    }
}

fn translation(mut json: &str) -> Option<String> {
    fn trivia(mut input: &str) -> Option<&str> {
        loop {
            input = input.trim_start_matches([' ', '\t', '\n', '\r', '\x0c']);
            if let Some(rest) = input.strip_prefix("/*") {
                input = rest.split_once("*/")?.1;
            } else if let Some(rest) = input.strip_prefix("//").or_else(|| input.strip_prefix('#'))
            {
                input = rest.find(['\n', '\r']).map_or("", |end| &rest[end..]);
            } else {
                return Some(input);
            }
        }
    }

    fn token(input: &mut &str) -> Option<String> {
        *input = trivia(input)?;
        let first = input.chars().next()?;
        if first != '"' && first != '\'' {
            let end = input
                .find(|c: char| " \t\n\r\x0c{}[],:;=/\\#".contains(c))
                .unwrap_or(input.len());
            if end == 0 {
                return None;
            }
            let (value, rest) = input.split_at(end);
            *input = rest;
            return Some(value.into());
        }
        *input = &input[1..];
        let mut result = String::new();
        while let Some(ch) = input.chars().next() {
            *input = &input[ch.len_utf8()..];
            if ch == first {
                return Some(result);
            }
            if ch != '\\' {
                result.push(ch);
                continue;
            }
            let escaped = input.chars().next()?;
            *input = &input[escaped.len_utf8()..];
            result.push(match escaped {
                'u' => {
                    let digits = input.get(..4)?;
                    *input = input.get(4..)?;
                    char::from_u32(u32::from_str_radix(digits, 16).ok()?).unwrap_or('\u{fffd}')
                }
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                'b' => '\u{8}',
                'f' => '\u{c}',
                '"' | '\'' | '/' | '\n' | '\\' => escaped,
                _ => return None,
            });
        }
        None
    }

    fn member(input: &mut &str) -> Option<String> {
        let name = token(input)?;
        let separator = trivia(input)?;
        *input = trivia(
            separator
                .strip_prefix(':')
                .or_else(|| separator.strip_prefix("=>"))
                .or_else(|| separator.strip_prefix('='))?,
        )?;
        Some(name)
    }

    fn skip(input: &mut &str, depth: u16) -> Option<()> {
        if depth == 256 {
            return None;
        }
        *input = trivia(input)?;
        let (end, object) = match input.chars().next()? {
            '{' => ('}', true),
            '[' => (']', false),
            _ => {
                token(input)?;
                return Some(());
            }
        };
        *input = trivia(&input[1..])?;
        if let Some(rest) = input.strip_prefix(end) {
            *input = rest;
            return Some(());
        }
        loop {
            if object {
                member(input)?;
                skip(input, depth + 1)?;
            } else if !input.starts_with([',', ';', ']']) {
                skip(input, depth + 1)?;
            }
            *input = trivia(input)?;
            if let Some(rest) = input.strip_prefix(end) {
                *input = rest;
                return Some(());
            }
            *input = trivia(input.strip_prefix([',', ';'])?)?;
        }
    }

    json = trivia(json)?;
    if let Some(rest) = json.strip_prefix(")]}'\n") {
        json = trivia(rest)?;
    }
    json = trivia(json.strip_prefix('{')?)?;
    let mut translated = None;
    loop {
        let key = member(&mut json)?;
        if key == "translate" && !json.starts_with(['[', '{']) {
            translated = Some(token(&mut json)?);
        } else {
            skip(&mut json, 0)?;
            if key == "translate" {
                translated = None;
            }
        }
        json = trivia(json)?;
        if let Some(rest) = json.strip_prefix('}') {
            return trivia(rest)?.is_empty().then_some(translated).flatten();
        }
        json = trivia(json.strip_prefix([',', ';'])?)?;
    }
}

pub(super) fn banner_patterns(tag: &mut D) {
    if !tag.id_is("minecraft:banner") {
        return;
    }
    tag.rename_with("Patterns", "patterns", |patterns| {
        if patterns.as_list().is_none() {
            *patterns = D::List(Vec::new());
        }
        patterns.each(|layer| {
            layer.rename_with("Pattern", "pattern", |v| {
                misc::rename_value(v, tables::BANNER_PATTERNS)
            });
            let color = COLORS
                .get(layer.int("Color", 0) as usize)
                .copied()
                .unwrap_or("white");
            layer.set("color", color.into());
            layer.remove("Color");
        });
    });
}

pub(super) fn bed_item(tag: &mut D) {
    if tag.id_is("minecraft:bed") && tag.int("Damage", 0) == 0 {
        tag.set("Damage", D::Short(14));
    }
}

pub(super) fn beehive(tag: &mut D) {
    if !tag.id_is("minecraft:beehive") {
        return;
    }
    if let Some(mut bees @ D::List(_)) = tag.remove("Bees") {
        bees.each(|bee| {
            bee.rename_fields(&[
                ("EntityData", "entity_data"),
                ("TicksInHive", "ticks_in_hive"),
                ("MinOccupationTicks", "min_ticks_in_hive"),
            ]);
        });
        tag.set("bees", bees);
    }
}

pub(super) fn banner_color(tag: &mut D) {
    if !tag.id_is("minecraft:banner") {
        return;
    }
    let invert =
        |color: &mut D| *color = D::Int(15i32.wrapping_sub(color.as_i32().unwrap_or_default()));
    tag.update("Base", invert);
    tag.update("Patterns", |patterns| {
        patterns.each(|p| p.update("Color", invert))
    });
}

pub(super) fn piston_state(tag: &mut D) {
    if !tag.id_is("minecraft:piston") {
        return;
    }
    let id = (tag.int("blockId", 0) << 4) | (tag.int("blockData", 0) & 15);
    tag.remove("blockId");
    tag.remove("blockData");
    tag.set("blockState", state::legacy_block_state(id));
}

pub(super) fn custom_name(tag: &mut D) {
    let supported = [
        "beacon",
        "banner",
        "brewing_stand",
        "chest",
        "trapped_chest",
        "dispenser",
        "dropper",
        "enchanting_table",
        "furnace",
        "hopper",
        "shulker_box",
    ];
    let id = tag.get("id").and_then(D::as_str);
    if id.is_some_and(|id| !supported.contains(&id.strip_prefix("minecraft:").unwrap_or(id))) {
        return;
    }
    let name = tag.string("CustomName");
    if name.is_empty() {
        tag.remove("CustomName");
    } else {
        tag.set("CustomName", misc::text_component(name));
    }
}

pub(super) fn furnace(tag: &mut D, options: &FixOptions<'_>) -> Result<(), FixError> {
    let applies = options.choice.map_or_else(
        || {
            [
                "minecraft:furnace",
                "minecraft:smoker",
                "minecraft:blast_furnace",
            ]
            .iter()
            .any(|id| tag.id_is(id))
        },
        |id| tag.id_is(id),
    );
    if applies {
        tag.rename_fields(&[
            ("CookTime", "cooking_time_spent"),
            ("CookTimeTotal", "cooking_total_time"),
            ("BurnTime", "lit_time_remaining"),
        ]);
        if let Some(lit) = tag.get("lit_time_remaining").cloned() {
            tag.set("lit_total_time", lit);
        }
    }
    Ok(())
}

pub(super) fn block_entity_id(node: Node, tag: &mut D) {
    if node == Node::ItemStack {
        let item_id = namespaced(tag.string("id"));
        let expected = tables::ITEM_BLOCK_ENTITIES
            .iter()
            .find_map(|&(item, entity)| (item == item_id).then_some(entity));
        tag.update("tag", |tag| {
            tag.update("BlockEntityTag", |entity| {
                if let Some(expected) = expected {
                    entity.set("id", expected.into());
                } else {
                    misc::rename_id(entity, tables::BLOCK_ENTITIES);
                }
            })
        });
    } else {
        misc::rename_id(tag, tables::BLOCK_ENTITIES);
    }
}

pub(super) fn jukebox(tag: &mut D) {
    if !tag.id_is("minecraft:jukebox") {
        return;
    }
    let record = tag.int("Record", 0);
    if let Ok(index) = tables::JUKEBOX_ITEMS.binary_search_by_key(&record, |&(id, _)| id) {
        let (_, item) = tables::JUKEBOX_ITEMS[index];
        tag.set(
            "RecordItem",
            D::compound([("id", item.into()), ("Count", D::Byte(1))]),
        );
    }
}

pub(super) fn keep_packed(tag: &mut D) {
    if tag.id_is("DUMMY") {
        tag.set("keepPacked", true.into());
    }
}

pub(super) fn block_entity_rename(tag: &mut D, options: &FixOptions<'_>) -> Result<(), FixError> {
    let pairs = if options.renames.is_empty() {
        &[("minecraft:suspicious_sand", "minecraft:brushable_block")][..]
    } else {
        options.renames
    };
    misc::rename_id(tag, pairs);
    Ok(())
}

pub(super) fn shulker_color(tag: &mut D) {
    if tag.id_is("minecraft:shulker_box") {
        tag.remove("Color");
    }
}

const SIGN_FIELDS: [&str; 10] = [
    "Text1",
    "Text2",
    "Text3",
    "Text4",
    "FilteredText1",
    "FilteredText2",
    "FilteredText3",
    "FilteredText4",
    "Color",
    "GlowingText",
];

fn is_sign(tag: &D, options: &FixOptions<'_>) -> bool {
    options.choice.map_or_else(
        || tag.id_is("minecraft:sign") || tag.id_is("minecraft:hanging_sign"),
        |choice| tag.id_is(choice),
    )
}

pub(super) fn double_sign(tag: &mut D, options: &FixOptions<'_>) -> Result<(), FixError> {
    if !is_sign(tag, options) {
        return Ok(());
    }
    let empty = misc::text_component("");
    let lines: Vec<_> = SIGN_FIELDS[..4]
        .iter()
        .map(|field| tag.get(field).cloned().unwrap_or_else(|| empty.clone()))
        .collect();
    let mut front = D::compound([
        ("messages", D::List(lines.clone())),
        (
            "color",
            tag.get("Color").cloned().unwrap_or_else(|| "black".into()),
        ),
        (
            "has_glowing_text",
            tag.get("GlowingText")
                .cloned()
                .unwrap_or_else(|| false.into()),
        ),
    ]);
    if SIGN_FIELDS[4..8]
        .iter()
        .any(|field| tag.get(field).is_some())
    {
        front.set(
            "filtered_messages",
            D::List(
                SIGN_FIELDS[4..8]
                    .iter()
                    .zip(lines)
                    .map(|(field, fallback)| tag.get(field).cloned().unwrap_or(fallback))
                    .collect(),
            ),
        );
    }
    tag.set("front_text", front);
    tag.set(
        "back_text",
        D::compound([
            ("messages", D::List(vec![empty; 4])),
            ("color", "black".into()),
            ("has_glowing_text", false.into()),
        ]),
    );
    tag.set("is_waxed", false.into());
    tag.set("_filtered_correct", true.into());
    for field in SIGN_FIELDS {
        tag.remove(field);
    }
    Ok(())
}

pub(super) fn clean_sign(tag: &mut D, options: &FixOptions<'_>) -> Result<(), FixError> {
    if !is_sign(tag, options) {
        return Ok(());
    }
    if tag.boolean("_filtered_correct", false) {
        tag.remove("_filtered_correct");
        return Ok(());
    }
    let empty = misc::text_component("");
    for field in ["front_text", "back_text"] {
        tag.update(field, |text| {
            let Some(D::List(mut filtered)) = text.get("filtered_messages").cloned() else {
                return;
            };
            let lines = text.list("messages");
            for (index, line) in filtered.iter_mut().enumerate() {
                if *line == empty {
                    *line = lines.get(index).unwrap_or(&empty).clone();
                }
            }
            if filtered == lines {
                text.remove("filtered_messages");
            } else {
                text.set("filtered_messages", D::List(filtered));
            }
        });
    }
    for field in SIGN_FIELDS {
        tag.remove(field);
    }
    Ok(())
}

pub(super) fn block_uuid(tag: &mut D) {
    if tag.id_is("minecraft:conduit") {
        misc::replace_uuid(tag, UuidSource::NestedMostLeast, "target_uuid", "Target");
    } else if tag.id_is("minecraft:skull") {
        tag.rename_with("Owner", "SkullOwner", |owner| {
            misc::replace_uuid(owner, UuidSource::String, "Id", "Id")
        });
    }
}

pub(super) fn block_name(tag: &mut D) {
    if let Some(name) = tag.as_str() {
        *tag = state::upgrade_name(&namespaced(name)).into();
    } else if let Some(id) = tag.as_i32() {
        *tag = state::legacy_block_name(id).into();
    }
}

pub(super) fn state_data(node: Node, tag: &mut D) {
    if node == Node::BlockName {
        block_name(tag);
    } else if let Some(id) = tag.as_i32() {
        *tag = state::legacy_block_state(id);
    } else {
        state::upgrade_tag(tag);
    }
}

pub(super) fn state_fields(tag: &mut D) {
    tag.rename_fields(&[("Name", "id"), ("Properties", "properties")]);
}

fn position(tag: &mut D) {
    if let [Some(x), Some(y), Some(z)] = ["X", "Y", "Z"].map(|key| tag.get(key).and_then(D::as_i32))
    {
        *tag = D::IntArray(vec![x, y, z]);
    }
}

pub(super) fn positions(node: Node, tag: &mut D) {
    let fields: &[(&str, &str)] = match node {
        Node::Entity => {
            tag.rename_with("Leash", "leash", position);
            match tag.string("id").trim_start_matches("minecraft:") {
                "bee" => &[("HivePos", "hive_pos"), ("FlowerPos", "flower_pos")],
                "end_crystal" => &[("BeamTarget", "beam_target")],
                "wandering_trader" => &[("WanderTarget", "wander_target")],
                "witch" | "ravager" | "pillager" | "illusioner" | "evoker" | "vindicator" => {
                    &[("PatrolTarget", "patrol_target")]
                }
                _ => &[],
            }
        }
        Node::BlockEntity if tag.id_is("minecraft:beehive") => &[("FlowerPos", "flower_pos")],
        Node::BlockEntity if tag.id_is("minecraft:end_gateway") => &[("ExitPortal", "exit_portal")],
        Node::ItemStack if tag.id_is("minecraft:compass") => {
            tag.update("tag", |tag| tag.update("LodestonePos", position));
            &[]
        }
        Node::MapData => {
            tag.update("data", |data| {
                data.update("frames", |frames| {
                    frames.each(|frame| {
                        frame.rename_with("Pos", "pos", position);
                        frame.rename_fields(&[("Rotation", "rotation"), ("EntityId", "entity_id")]);
                    })
                });
                data.update("banners", |banners| {
                    banners.each(|banner| {
                        banner.rename_fields(&[
                            ("Pos", "pos"),
                            ("Color", "color"),
                            ("Name", "name"),
                        ])
                    })
                });
            });
            &[]
        }
        _ => &[],
    };
    for &(old, new) in fields {
        tag.rename_with(old, new, position);
    }
}

pub(super) fn cauldron(tag: &mut D) {
    if tag.string("Name") != "minecraft:cauldron" {
        return;
    }
    if tag
        .get("Properties")
        .and_then(|p| p.get("level"))
        .and_then(D::as_str)
        .unwrap_or("0")
        == "0"
    {
        tag.remove("Properties");
    } else {
        tag.set("Name", "minecraft:water_cauldron".into());
    }
}

pub(super) fn lock(tag: &mut D) {
    if let Some(D::String(value)) = tag.remove("Lock")
        && !value.is_empty()
    {
        let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
        tag.set(
            "lock",
            D::compound([(
                "components",
                D::compound([("minecraft:custom_name", format!("\"{escaped}\"").into())]),
            )]),
        );
    }
}

pub(super) fn pot_fields(tag: &mut D) {
    if tag.id_is("minecraft:decorated_pot") {
        tag.rename("shards", "sherds");
    }
}

pub(super) fn brushable(tag: &mut D) {
    if tag.id_is("minecraft:brushable_block") {
        tag.rename_fields(&[
            ("loot_table", "LootTable"),
            ("loot_table_seed", "LootTableSeed"),
        ]);
    }
}
