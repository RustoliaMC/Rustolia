//! The 1.20.5 conversion from legacy item tags to item components.

use super::super::{
    component,
    hooks::correct_namespace,
    types::{ListType, MapType, ObjectType, Value},
};

const BLOCK_BOOLEANS: &[&str] = &[
    "attached",
    "bottom",
    "conditional",
    "disarmed",
    "drag",
    "enabled",
    "extended",
    "eye",
    "falling",
    "hanging",
    "has_bottle_0",
    "has_bottle_1",
    "has_bottle_2",
    "has_record",
    "has_book",
    "inverted",
    "in_wall",
    "lit",
    "locked",
    "occupied",
    "open",
    "persistent",
    "powered",
    "short",
    "signal_fire",
    "snowy",
    "triggered",
    "unstable",
    "waterlogged",
    "berries",
    "bloom",
    "shrieking",
    "can_summon",
    "up",
    "down",
    "north",
    "east",
    "south",
    "west",
    "slot_0_occupied",
    "slot_1_occupied",
    "slot_2_occupied",
    "slot_3_occupied",
    "slot_4_occupied",
    "slot_5_occupied",
    "cracked",
    "crafting",
];

const DECORATIONS: &[&str] = &[
    "player",
    "frame",
    "red_marker",
    "blue_marker",
    "target_x",
    "target_point",
    "player_off_map",
    "player_off_limits",
    "mansion",
    "monument",
    "banner_white",
    "banner_orange",
    "banner_magenta",
    "banner_light_blue",
    "banner_yellow",
    "banner_lime",
    "banner_pink",
    "banner_gray",
    "banner_light_gray",
    "banner_cyan",
    "banner_purple",
    "banner_blue",
    "banner_brown",
    "banner_green",
    "banner_red",
    "banner_black",
    "red_x",
    "village_desert",
    "village_plains",
    "village_savanna",
    "village_snowy",
    "village_taiga",
    "jungle_temple",
    "swamp_hut",
];

const COLORS: &[&str] = &[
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

const HIDE_ENCHANTMENTS: i32 = 1;
const HIDE_MODIFIERS: i32 = 2;
const HIDE_UNBREAKABLE: i32 = 4;
const HIDE_CAN_DESTROY: i32 = 8;
const HIDE_CAN_PLACE: i32 = 16;
const HIDE_ADDITIONAL: i32 = 32;
const HIDE_DYE: i32 = 64;
const HIDE_UPGRADES: i32 = 128;

fn map<const N: usize>(fields: [(&str, Value); N]) -> MapType {
    fields.into_iter().collect()
}

fn take(map: &mut MapType, key: &str) -> Option<Value> {
    if matches!(map.get(key), None | Some(Value::Null)) {
        None
    } else {
        map.remove(key)
    }
}

fn take_map(map: &mut MapType, key: &str) -> Option<MapType> {
    if let Some(Value::Map(value)) = map.remove(key) {
        Some(value)
    } else {
        None
    }
}

fn take_list(map: &mut MapType, key: &str) -> Option<ListType> {
    if let Some(Value::List(value)) = map.remove(key) {
        Some(value)
    } else {
        None
    }
}

fn take_string(map: &mut MapType, key: &str) -> Option<String> {
    map.remove(key)?.as_string()
}

fn take_int(map: &mut MapType, key: &str) -> i32 {
    let value = map.integer(key).unwrap_or_default();
    map.remove(key);
    value
}

fn move_field(src: &mut MapType, from: &str, dst: &mut MapType, to: &str) {
    if let Some(value) = take(src, from) {
        dst.insert(to, value);
    }
}

fn put_map(dst: &mut MapType, key: &str, value: MapType) {
    dst.insert(key, Value::Map(value));
}

fn hide(map: &mut MapType, hidden: bool) {
    if hidden {
        map.insert("show_in_tooltip", Value::Boolean(false));
    }
}

fn numeric_string(value: &Value) -> Option<String> {
    Some(match value {
        Value::Byte(n) => n.to_string(),
        Value::Short(n) => n.to_string(),
        Value::Int(n) => n.to_string(),
        Value::Long(n) => n.to_string(),
        Value::Float(n) => format!("{:?}", f32::from_bits(*n)),
        Value::Double(n) => format!("{:?}", f64::from_bits(*n)),
        Value::JsonNumber(n) => n.to_string(),
        _ => return None,
    })
}

fn convert_properties(properties: MapType) -> MapType {
    properties
        .into_entries()
        .map(|(key, value)| {
            let value = if let Some(number) = numeric_string(&value) {
                if BLOCK_BOOLEANS.contains(&key.to_string_lossy().as_str()) {
                    value.as_bool().unwrap_or(false).to_string().into()
                } else {
                    number.into()
                }
            } else {
                value
            };
            (key, value)
        })
        .collect()
}

fn tile_entity(mut tile: MapType, components: &mut MapType) {
    move_field(&mut tile, "Lock", components, "minecraft:lock");
    if let Some(table) = take(&mut tile, "LootTable") {
        let mut loot = map([("loot_table", table)]);
        let seed = tile
            .remove("LootTableSeed")
            .and_then(|value| match value {
                Value::Long(n) => Some(n),
                Value::JsonNumber(n) => n.as_i64().or_else(|| n.as_f64().map(|n| n as i64)),
                value => value.as_f64().map(|n| n as i64),
            })
            .unwrap_or_default();
        if seed != 0 {
            loot.insert("seed", Value::Long(seed));
        }
        put_map(components, "minecraft:container_loot", loot);
    }
    let id = tile.string("id").unwrap_or_default();
    match correct_namespace(&id).as_ref() {
        "minecraft:skull" => move_field(
            &mut tile,
            "note_block_sound",
            components,
            "minecraft:note_block_sound",
        ),
        "minecraft:decorated_pot" => {
            move_field(&mut tile, "sherds", components, "minecraft:pot_decorations");
            if let Some(item) = take(&mut tile, "item") {
                components.insert(
                    "minecraft:container",
                    Value::List(vec![Value::Map(map([
                        ("slot", Value::Int(0)),
                        ("item", item),
                    ]))]),
                );
            }
        }
        "minecraft:banner" => {
            move_field(
                &mut tile,
                "patterns",
                components,
                "minecraft:banner_patterns",
            );
            if let Some(color) = tile.integer("Base") {
                tile.remove("Base");
                components.insert(
                    "minecraft:base_color",
                    COLORS
                        .get(color as usize)
                        .copied()
                        .unwrap_or("white")
                        .into(),
                );
            }
        }
        "minecraft:shulker_box"
        | "minecraft:chest"
        | "minecraft:trapped_chest"
        | "minecraft:furnace"
        | "minecraft:ender_chest"
        | "minecraft:dispenser"
        | "minecraft:dropper"
        | "minecraft:brewing_stand"
        | "minecraft:hopper"
        | "minecraft:barrel"
        | "minecraft:smoker"
        | "minecraft:blast_furnace"
        | "minecraft:campfire"
        | "minecraft:chiseled_bookshelf"
        | "minecraft:crafter" => {
            if let Some(items) = take_list(&mut tile, "Items") {
                let items: Vec<_> = items
                    .into_iter()
                    .filter_map(|entry| {
                        let Value::Map(mut item) = entry else {
                            return None;
                        };
                        let slot = take_int(&mut item, "Slot") & 255;
                        Some(Value::Map(map([
                            ("slot", Value::Int(slot)),
                            ("item", Value::Map(item)),
                        ])))
                    })
                    .collect();
                if !items.is_empty() {
                    components.insert("minecraft:container", Value::List(items));
                }
            }
        }
        "minecraft:beehive" => move_field(&mut tile, "bees", components, "minecraft:bees"),
        _ => {}
    }
    if !tile.is_empty() && (tile.len() != 1 || tile.get("id").is_none()) {
        put_map(components, "minecraft:block_entity_data", tile);
    }
}

fn enchantments(
    tag: &mut MapType,
    components: &mut MapType,
    source: &str,
    target: &str,
    hidden: bool,
) {
    let enchants =
        take_list(tag, source).filter(|list| list.iter().all(|value| value.as_map().is_some()));
    let mut levels = MapType::new();
    if let Some(list) = enchants {
        if list.is_empty() {
            components.insert("minecraft:enchantment_glint_override", Value::Boolean(true));
        }
        for enchant in list.iter().filter_map(Value::as_map) {
            if let (Some(id), Some(level)) = (
                enchant.string("id"),
                enchant.get("lvl").and_then(Value::as_i32),
            ) && level > 0
            {
                levels.insert(id, Value::Int(level.min(255)));
            }
        }
    }
    if hidden || !levels.is_empty() {
        let mut enchant = map([("levels", Value::Map(levels))]);
        hide(&mut enchant, hidden);
        put_map(components, target, enchant);
    }
}

fn display(tag: &mut MapType, components: &mut MapType, id: &str, flags: i32) {
    let mut display = tag.map("display").cloned();
    let mut color = None;
    if let Some(display) = &mut display {
        if let Some(name) =
            take_string(display, "Name").filter(|name| component::is_valid_json(name))
        {
            components.insert("minecraft:custom_name", name.into());
        }
        if let Some(lore) = take_list(display, "Lore")
            .filter(|list| list.iter().all(|value| value.as_string().is_some()))
        {
            let lore = lore
                .into_iter()
                .filter(|value| {
                    value
                        .as_string()
                        .is_some_and(|text| component::is_valid_json(&text))
                })
                .collect();
            components.insert("minecraft:lore", Value::List(lore));
        }
        color = display.integer("color");
        if color.is_some() {
            display.remove("color");
        }
        if let Some(name) = take(display, "LocName").and_then(|name| name.as_string()) {
            components.insert("minecraft:item_name", component::translatable(&name).into());
        }
        if id == "minecraft:filled_map" {
            move_field(display, "MapColor", components, "minecraft:map_color");
        }
    }
    if color.is_some() || flags & HIDE_DYE != 0 {
        let mut dye = map([("rgb", Value::Int(color.unwrap_or(0xa06540)))]);
        hide(&mut dye, flags & HIDE_DYE != 0);
        put_map(components, "minecraft:dyed_color", dye);
    }
    if let Some(display) = display {
        if display.is_empty() {
            tag.remove("display");
        } else {
            put_map(tag, "display", display);
        }
    }
}

pub fn convert_block_state_predicate(value: &str) -> MapType {
    let end = value.find(['[', '{']).unwrap_or(value.len());
    let mut result = map([("blocks", value[..end].trim().into())]);
    if let Some((_, properties)) = value.split_once('[')
        && let Some((properties, _)) = properties.split_once(']')
    {
        let state = properties
            .split(',')
            .filter_map(|property| property.split_once('='))
            .map(|(key, value)| (key.trim(), value.into()))
            .collect();
        put_map(&mut result, "state", state);
    }
    if let Some(start) = value.find('{')
        && let Some(end) = value[start..].find('}')
    {
        result.insert("nbt", value[start..=start + end].into());
    }
    result
}

fn predicates(
    tag: &mut MapType,
    components: &mut MapType,
    source: &str,
    target: &str,
    hidden: bool,
) {
    if let Some(list) = take_list(tag, source) {
        let values = list
            .into_iter()
            .map(|value| {
                value.as_string().map_or(value, |value| {
                    Value::Map(convert_block_state_predicate(&value))
                })
            })
            .collect();
        let mut result = map([("predicates", Value::List(values))]);
        hide(&mut result, hidden);
        put_map(components, target, result);
    }
}

fn attributes(tag: &mut MapType, components: &mut MapType, hidden: bool) {
    let Some(list) = take_list(tag, "AttributeModifiers").filter(|list| !list.is_empty()) else {
        return;
    };
    let modifiers = list
        .into_iter()
        .map(|value| {
            let input = value.as_map();
            let operation = match input
                .and_then(|input| input.integer("Operation"))
                .unwrap_or_default()
            {
                1 => "add_multiplied_base",
                2 => "add_multiplied_total",
                _ => "add_value",
            };
            let mut modifier = map([
                ("name", "".into()),
                ("amount", Value::double(0.0)),
                ("operation", operation.into()),
            ]);
            if let Some(input) = input {
                for (old, new) in [
                    ("AttributeName", "type"),
                    ("Slot", "slot"),
                    ("UUID", "uuid"),
                    ("Name", "name"),
                    ("Amount", "amount"),
                ] {
                    if let Some(value) = input.get(old).filter(|value| **value != Value::Null) {
                        modifier.insert(new, value.clone());
                    }
                }
            }
            Value::Map(modifier)
        })
        .collect();
    let mut wrapper = map([("modifiers", Value::List(modifiers))]);
    hide(&mut wrapper, hidden);
    put_map(components, "minecraft:attribute_modifiers", wrapper);
}

fn filled_map(tag: &mut MapType, components: &mut MapType) {
    move_field(tag, "map", components, "minecraft:map_id");
    let mut output = MapType::new();
    for decoration in take_list(tag, "Decorations").into_iter().flatten() {
        let decoration = decoration.as_map();
        let id = decoration
            .and_then(|map| map.string("id"))
            .unwrap_or_default();
        if output.get(&id).is_some() {
            continue;
        }
        let number = |key| {
            decoration
                .and_then(|map| map.number(key))
                .unwrap_or_default()
        };
        let kind = decoration
            .and_then(|map| map.integer("type"))
            .unwrap_or_default();
        let kind = DECORATIONS.get(kind as usize).copied().unwrap_or("player");
        put_map(
            &mut output,
            &id,
            map([
                ("type", kind.into()),
                ("x", Value::double(number("x"))),
                ("z", Value::double(number("z"))),
                ("rotation", Value::float(number("rot") as f32)),
            ]),
        );
    }
    if !output.is_empty() {
        put_map(components, "minecraft:map_decorations", output);
    }
}

fn potion(tag: &mut MapType, components: &mut MapType) {
    let mut contents = MapType::new();
    if let Some(potion) = take_string(tag, "Potion").filter(|potion| potion != "minecraft:empty") {
        contents.insert("potion", potion.into());
    }
    move_field(tag, "CustomPotionColor", &mut contents, "custom_color");
    move_field(
        tag,
        "custom_potion_effects",
        &mut contents,
        "custom_effects",
    );
    if !contents.is_empty() {
        put_map(components, "minecraft:potion_contents", contents);
    }
}

fn filtered_text(raw: String, filtered: Option<String>) -> MapType {
    let mut result = map([("raw", raw.into())]);
    if let Some(filtered) = filtered {
        result.insert("filtered", filtered.into());
    }
    result
}

fn book(tag: &mut MapType, components: &mut MapType, written: bool) {
    let pages = take_list(tag, "pages").unwrap_or_default();
    let filtered = take_map(tag, "filtered_pages").unwrap_or_default();
    let mut content = MapType::new();
    if !pages.is_empty() {
        let pages = pages
            .into_iter()
            .enumerate()
            .map(|(index, page)| {
                Value::Map(filtered_text(
                    page.as_string().unwrap_or_default(),
                    filtered.string(&index.to_string()),
                ))
            })
            .collect();
        content.insert("pages", Value::List(pages));
    }
    if written {
        let title = take_string(tag, "title").unwrap_or_default();
        let filtered = take_string(tag, "filtered_title");
        put_map(&mut content, "title", filtered_text(title, filtered));
        content.insert(
            "author",
            take_string(tag, "author").unwrap_or_default().into(),
        );
        move_field(tag, "resolved", &mut content, "resolved");
        move_field(tag, "generation", &mut content, "generation");
        put_map(components, "minecraft:written_book_content", content);
    } else if !content.is_empty() {
        put_map(components, "minecraft:writable_book_content", content);
    }
}

fn bucket(tag: &mut MapType, components: &mut MapType) {
    let mut bucket = MapType::new();
    for key in [
        "NoAI",
        "Silent",
        "NoGravity",
        "Glowing",
        "Invulnerable",
        "Health",
        "Age",
        "Variant",
        "HuntingCooldown",
        "BucketVariantTag",
    ] {
        move_field(tag, key, &mut bucket, key);
    }
    if !bucket.is_empty() {
        put_map(components, "minecraft:bucket_entity_data", bucket);
    }
}

fn compass(tag: &mut MapType, components: &mut MapType) {
    let (pos, dimension) = (take(tag, "LodestonePos"), take(tag, "LodestoneDimension"));
    if pos.is_none() && dimension.is_none() {
        return;
    }
    let mut tracker = MapType::new();
    if let (Some(pos), Some(dimension)) = (pos, dimension) {
        put_map(
            &mut tracker,
            "target",
            map([("pos", pos), ("dimension", dimension)]),
        );
    }
    if !tag
        .remove("LodestoneTracked")
        .and_then(|value| value.as_bool())
        .unwrap_or(true)
    {
        tracker.insert("tracked", Value::Boolean(false));
    }
    put_map(components, "minecraft:lodestone_tracker", tracker);
}

const EXPLOSION_FIELDS: &[(&str, &str)] = &[
    ("Colors", "colors"),
    ("FadeColors", "fade_colors"),
    ("Trail", "has_trail"),
    ("Flicker", "has_twinkle"),
];

fn firework_explosion(explosion: &mut MapType) {
    for &(old, new) in EXPLOSION_FIELDS {
        explosion.rename(old, new);
    }
    let shape = match take_int(explosion, "Type") {
        1 => "large_ball",
        2 => "star",
        3 => "creeper",
        4 => "burst",
        _ => "small_ball",
    };
    explosion.insert("shape", shape.into());
}

fn firework_rocket(tag: &mut MapType, components: &mut MapType) {
    let Some(value) = tag
        .get_mut("Fireworks")
        .filter(|value| **value != Value::Null)
    else {
        return;
    };
    let mut explosions = Vec::new();
    let mut flight = 0;
    if let Some(legacy) = value.as_map_mut() {
        flight = take_int(legacy, "Flight") as i8;
        explosions = take_list(legacy, "Explosions").unwrap_or_default();
        for explosion in explosions.iter_mut().filter_map(Value::as_map_mut) {
            firework_explosion(explosion);
        }
        if legacy.is_empty() {
            tag.remove("Fireworks");
        }
    }
    put_map(
        components,
        "minecraft:fireworks",
        map([
            ("flight_duration", Value::Byte(flight)),
            ("explosions", Value::List(explosions)),
        ]),
    );
}

fn firework_star(tag: &mut MapType, components: &mut MapType) {
    let Some(value) = tag
        .get_mut("Explosion")
        .filter(|value| **value != Value::Null)
    else {
        return;
    };
    let mut output = value.clone();
    if let Some(explosion) = output.as_map_mut() {
        firework_explosion(explosion);
    }
    components.insert("minecraft:firework_explosion", output);
    if let Some(value) = value.as_map_mut() {
        value.remove("Type");
        for &(old, _) in EXPLOSION_FIELDS {
            value.remove(old);
        }
        if value.is_empty() {
            tag.remove("Explosion");
        }
    }
}

fn valid_player_name(name: &str) -> bool {
    name.len() <= 16 && name.bytes().all(|ch| (0x21..0x7f).contains(&ch))
}

pub fn convert_profile(input: &Value) -> MapType {
    if let Some(name) = input.as_string() {
        return if valid_player_name(&name) {
            map([("name", name.into())])
        } else {
            MapType::new()
        };
    }
    let mut profile = MapType::new();
    let input = input.as_map();
    let name = input.and_then(|map| map.string("Name")).unwrap_or_default();
    if valid_player_name(&name) {
        profile.insert("name", name.into());
    }
    if let Some(id) = input
        .and_then(|map| map.get("Id"))
        .filter(|value| **value != Value::Null)
    {
        profile.insert("id", id.clone());
    }
    if let Some(properties) = input
        .and_then(|map| map.map("Properties"))
        .filter(|map| !map.is_empty())
    {
        let mut output = Vec::new();
        for (key, values) in properties.iter() {
            for value in values.as_list().into_iter().flatten() {
                let entry = value.as_map();
                let mut property = map([
                    ("name", Value::String(key.clone())),
                    (
                        "value",
                        entry
                            .and_then(|map| map.string("Value"))
                            .unwrap_or_default()
                            .into(),
                    ),
                ]);
                if let Some(signature) = entry.and_then(|map| map.string("Signature")) {
                    property.insert("signature", signature.into());
                }
                output.push(Value::Map(property));
            }
        }
        profile.insert("properties", Value::List(output));
    }
    profile
}

pub fn convert_item(input: &MapType) -> MapType {
    if !input.has_type("id", ObjectType::String) || !input.has_type("Count", ObjectType::Number) {
        return input.clone();
    }
    let Some(id) = input.string("id") else {
        return input.clone();
    };
    let count = input.integer("Count").unwrap_or_default();
    let mut root = input.clone();
    let mut tag = take_map(&mut root, "tag").unwrap_or_default();
    root.remove("id");
    root.remove("Count");
    let mut components = MapType::new();
    for (old, new) in [
        ("Damage", "minecraft:damage"),
        ("RepairCost", "minecraft:repair_cost"),
    ] {
        let value = take_int(&mut tag, old);
        if value != 0 {
            components.insert(new, Value::Int(value));
        }
    }
    move_field(
        &mut tag,
        "CustomModelData",
        &mut components,
        "minecraft:custom_model_data",
    );
    if let Some(props) = take_map(&mut tag, "BlockStateTag") {
        put_map(
            &mut components,
            "minecraft:block_state",
            convert_properties(props),
        );
    }
    move_field(
        &mut tag,
        "EntityTag",
        &mut components,
        "minecraft:entity_data",
    );
    if let Some(tile) = take_map(&mut tag, "BlockEntityTag") {
        tile_entity(tile, &mut components);
    }
    let flags = take_int(&mut tag, "HideFlags");
    if take_int(&mut tag, "Unbreakable") != 0 {
        let mut unbreakable = MapType::new();
        hide(&mut unbreakable, flags & HIDE_UNBREAKABLE != 0);
        put_map(&mut components, "minecraft:unbreakable", unbreakable);
    }
    enchantments(
        &mut tag,
        &mut components,
        "Enchantments",
        "minecraft:enchantments",
        flags & HIDE_ENCHANTMENTS != 0,
    );
    display(&mut tag, &mut components, &id, flags);
    predicates(
        &mut tag,
        &mut components,
        "CanDestroy",
        "minecraft:can_break",
        flags & HIDE_CAN_DESTROY != 0,
    );
    predicates(
        &mut tag,
        &mut components,
        "CanPlaceOn",
        "minecraft:can_place_on",
        flags & HIDE_CAN_PLACE != 0,
    );
    attributes(&mut tag, &mut components, flags & HIDE_MODIFIERS != 0);
    if let Some(mut trim) = take(&mut tag, "Trim") {
        if let Some(trim) = trim.as_map_mut() {
            hide(trim, flags & HIDE_UPGRADES != 0);
        }
        components.insert("minecraft:trim", trim);
    }
    if flags & HIDE_ADDITIONAL != 0 {
        put_map(
            &mut components,
            "minecraft:hide_additional_tooltip",
            MapType::new(),
        );
    }

    match id.as_str() {
        "minecraft:enchanted_book" => enchantments(
            &mut tag,
            &mut components,
            "StoredEnchantments",
            "minecraft:stored_enchantments",
            flags & HIDE_ADDITIONAL != 0,
        ),
        "minecraft:crossbow" => {
            take(&mut tag, "Charged");
            migrate_non_empty(
                &mut tag,
                &mut components,
                "ChargedProjectiles",
                "minecraft:charged_projectiles",
            );
        }
        "minecraft:bundle" => migrate_non_empty(
            &mut tag,
            &mut components,
            "Items",
            "minecraft:bundle_contents",
        ),
        "minecraft:filled_map" => filled_map(&mut tag, &mut components),
        "minecraft:potion"
        | "minecraft:splash_potion"
        | "minecraft:lingering_potion"
        | "minecraft:tipped_arrow" => potion(&mut tag, &mut components),
        "minecraft:writable_book" => book(&mut tag, &mut components, false),
        "minecraft:written_book" => book(&mut tag, &mut components, true),
        "minecraft:suspicious_stew" => move_field(
            &mut tag,
            "effects",
            &mut components,
            "minecraft:suspicious_stew_effects",
        ),
        "minecraft:debug_stick" => move_field(
            &mut tag,
            "DebugProperty",
            &mut components,
            "minecraft:debug_stick_state",
        ),
        "minecraft:pufferfish_bucket"
        | "minecraft:salmon_bucket"
        | "minecraft:cod_bucket"
        | "minecraft:tropical_fish_bucket"
        | "minecraft:axolotl_bucket"
        | "minecraft:tadpole_bucket" => bucket(&mut tag, &mut components),
        "minecraft:goat_horn" => move_field(
            &mut tag,
            "instrument",
            &mut components,
            "minecraft:instrument",
        ),
        "minecraft:knowledge_book" => {
            move_field(&mut tag, "Recipes", &mut components, "minecraft:recipes")
        }
        "minecraft:compass" => compass(&mut tag, &mut components),
        "minecraft:firework_rocket" => firework_rocket(&mut tag, &mut components),
        "minecraft:firework_star" => firework_star(&mut tag, &mut components),
        "minecraft:player_head" => {
            if let Some(owner) = take(&mut tag, "SkullOwner") {
                put_map(
                    &mut components,
                    "minecraft:profile",
                    convert_profile(&owner),
                );
            }
        }
        _ => {}
    }
    if !tag.is_empty() {
        put_map(&mut components, "minecraft:custom_data", tag);
    }
    let mut output = input.format().empty_map();
    output.insert("id", id.into());
    output.insert("count", Value::Int(count));
    if !components.is_empty() {
        put_map(&mut output, "components", components);
    }
    for (key, value) in root.into_entries() {
        if output.get_key(&key).is_none() {
            output.insert(key, value);
        }
    }
    output
}

fn migrate_non_empty(tag: &mut MapType, components: &mut MapType, old: &str, new: &str) {
    if let Some(value) = take(tag, old).filter(|value| !value.as_list().is_some_and(Vec::is_empty))
    {
        components.insert(new, value);
    }
}
